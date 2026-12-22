//! `Feed`: the data folder's server data, held once for the whole window. Pages read it from here
//! and never call the services themselves. Each read runs off the main thread and again on the
//! events that change it, and a newer read replaces an older one, so an older answer never lands
//! after it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::join_all;
use gpui_kit::{Context, SharedString, Task};
use gs_base::clock;
use gs_base::events::{Event, EventKind};
use gs_base::tasks;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_core::spaces::sync_overview::SpaceSyncStatus;

use super::Read;
use super::agent_models::{AgentModels, ModelsCache};
use super::deadlines::{Deadline, Deadlines};
use super::feed_read::{failed, progress_read, read_sound_settings, space_progress, spaces_with_found};
use super::files_ops::{NotesFolder, notes_folder};
use super::progress::SpaceProgress;
use super::spaces::Space;
use super::ticks::{Ticks, failed_words};
use crate::bridge;
use crate::derive::search::LessonSummary;
use crate::derive::space_page::{Held, Listed, empty_page, landing};
use crate::pages::Place;
use crate::sound::SoundSettings;

/// The events after which some read is out of date.
const CHANGES: &[EventKind] = &[
	EventKind::SpacesChanged,
	EventKind::RecordChanged,
	EventKind::ChatsChanged,
	EventKind::FilesAdded,
	EventKind::FilesRemoved,
	EventKind::FolderTreeChanged,
	EventKind::ProposalsChanged,
	EventKind::VaultNotesChanged,
	EventKind::MocksChanged,
	EventKind::GraphChanged,
	EventKind::AgentHealth,
];

/// Per-domain version counters so pages invalidate only when the slice of `Feed` they read changes.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct FeedVersions {
	pub(crate) spaces: u64,
	pub(crate) deadlines: u64,
	pub(crate) progress: u64,
	pub(crate) lessons: u64,
	pub(crate) teacher: u64,
	pub(crate) models: u64,
	pub(crate) sync: u64,
}

/// What the feed holds, as the pages read it.
pub(crate) struct Snapshot {
	pub(crate) spaces: Read<Vec<Space>>,
	pub(crate) deadlines: Read<Deadlines>,
	/// Each open space's progress, by space id.
	pub(crate) progress: HashMap<SharedString, Read<SpaceProgress>>,
	/// The teacher's name, as the learner set it.
	pub(crate) teacher: Read<SharedString>,
	/// Settings -> General's sound switches (`sounds` and `startupSound`).
	pub(crate) sounds: SoundSettings,
	/// Every lesson's summary, newest activity first.
	pub(crate) lessons: Read<Vec<LessonSummary>>,
	/// The active agent's cached models and sticky defaults.
	pub(crate) models: AgentModels,
}

impl Snapshot {
	/// Nothing read yet, every read begun at `since`.
	pub(crate) fn waiting(since: Instant) -> Snapshot {
		Snapshot {
			spaces: Read::Waiting { since },
			deadlines: Read::Waiting { since },
			progress: HashMap::new(),
			teacher: Read::Waiting { since },
			sounds: SoundSettings::default(),
			lessons: Read::Waiting { since },
			models: AgentModels::default(),
		}
	}

	/// The teacher's name; the services' usual one while it is read, so no line names nobody.
	pub(crate) fn teacher_name(&self) -> SharedString {
		self.teacher.ready().cloned().unwrap_or_else(|| DEFAULT_TEACHER_NAME.into())
	}

	/// True while a chat is in no space, one from before every chat had a space.
	pub(crate) fn has_unsorted_chats(&self) -> bool {
		self.lessons.ready().is_some_and(|lessons| lessons.iter().any(|lesson| lesson.space_id.is_none()))
	}

	/// The name of the space's file `file_id`; its id while the space's files are being read.
	pub(crate) fn space_file_name(&self, space_id: &SharedString, file_id: &SharedString) -> SharedString {
		let files = self.progress.get(space_id).and_then(|read| read.ready()).map(|progress| progress.space_files.as_slice()).unwrap_or_default();
		files.iter().find(|file| &file.id == file_id).map_or_else(|| file_id.clone(), |file| file.name.clone())
	}

	/// True when `space_id` has a linked folder or any study files; the bar offers to add a folder only
	/// to a space with neither.
	pub(crate) fn space_has_folder_or_files(&self, space_id: &SharedString) -> bool {
		let has_space_files = self
			.spaces
			.ready()
			.and_then(|spaces| spaces.iter().find(|s| &s.id == space_id))
			.is_some_and(|s| s.linked_folder.is_some() || s.file_count > 0);
		let has_progress_files = self
			.progress
			.get(space_id)
			.and_then(Read::ready)
			.is_some_and(|p| p.files > 0 || !p.space_files.is_empty());
		has_space_files || has_progress_files
	}

	/// What `space_id`'s sidebar lists; what is not read yet counts as nothing.
	pub(crate) fn space_listed(&self, space_id: &SharedString) -> Listed {
		let unread = SpaceProgress::default();
		let progress = self.progress.get(space_id).and_then(Read::ready).unwrap_or(&unread);
		Listed::of(space_id, progress, self.lessons.ready().map(Vec::as_slice).unwrap_or(&[]))
	}

	/// Where opening `space_id` lands (`space_page::landing`), with the chat or mock `removed` left
	/// out; what is not read yet keeps it on its page.
	pub(crate) fn space_landing(&self, space_id: &SharedString, removed: Option<&str>) -> Place {
		landing(space_id, self.progress.get(space_id).and_then(Read::ready).zip(self.lessons.ready().map(Vec::as_slice)), removed)
	}

	/// True when `space_id` holds nothing, as its page's one question says. What is not read yet
	/// counts as nothing, as on the page, so a space just made is empty from its first frame.
	pub(crate) fn space_is_empty(&self, space_id: &SharedString) -> bool {
		let unread = SpaceProgress::default();
		let progress = self.progress.get(space_id).and_then(Read::ready).unwrap_or(&unread);
		let open: Vec<&Deadline> = self.deadlines.ready().map(|deadlines| deadlines.open.iter().filter(|deadline| &deadline.space_id == space_id).collect()).unwrap_or_default();
		let chats = self.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		empty_page(&open, &Held::of(space_id, progress, chats))
	}
}

pub(crate) struct Feed {
	/// None for a fixed feed in a test.
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) data: Snapshot,
	/// The deadlines as last read, before the ticks are laid over them.
	read_deadlines: Option<Deadlines>,
	/// How many reads of the deadlines have begun, which the ticks are settled by.
	deadline_reads: u64,
	ticks: Ticks,
	/// Each tick's save while it is out, by the deadline's id or the outline's key.
	saving: HashMap<SharedString, Task<()>>,
	reading_spaces: Task<()>,
	/// How many reads of the spaces have begun, and the number of the one that last landed.
	spaces_reads: u64,
	spaces_landed: u64,
	/// Read number an explicit `reread_spaces` caller is waiting on; wakes observers even if unchanged.
	spaces_notify_through: u64,
	/// True once the initial spaces load has seeded `read_progress`.
	progress_seeded: bool,
	pub(super) versions: FeedVersions,
	pub(super) models_cache: ModelsCache,
	reading_deadlines: Task<()>,
	reading_teacher: Task<()>,
	reading_lessons: Task<()>,
	reading_progress_batch: Task<()>,
	reading_progress: HashMap<SharedString, Task<()>>,
	progress_seq: u64,
	space_seq: HashMap<SharedString, u64>,
	pub(super) sync_overview: Vec<SpaceSyncStatus>,
	pub(super) reading_sync: Task<()>,
	_changes: Task<()>,
}

impl Feed {
	pub(crate) fn new(app: Arc<gs_services::App>, cx: &mut Context<Self>) -> Feed {
		let _changes = bridge::on_event(&app.events, CHANGES, cx, |feed, event, cx| feed.changed(&event, cx));
		let initial = Snapshot::waiting(cx.background_executor().now());
		let mut feed = Feed::holding(Some(app), initial, _changes);
		feed.read_spaces(false, cx);
		feed.read_deadlines(cx);
		feed.read_teacher(cx);
		feed.read_lessons(cx);
		feed.read_sync(cx);
		feed.sync_agent_models(cx);
		feed
	}

	/// A feed that holds `data` and reads nothing.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn fixed(data: Snapshot) -> Feed {
		Feed::holding(None, data, Task::ready(()))
	}

	/// Changes what a fixed feed holds, as a reread of the records would, so every page built from
	/// them is built again.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn change(&mut self, change: impl FnOnce(&mut Snapshot), cx: &mut Context<Self>) {
		change(&mut self.data);
		let versions = &mut self.versions;
		for version in [&mut versions.spaces, &mut versions.deadlines, &mut versions.progress, &mut versions.lessons, &mut versions.teacher] {
			bump(version);
		}
		cx.notify();
	}

	fn holding(app: Option<Arc<gs_services::App>>, data: Snapshot, changes: Task<()>) -> Feed {
		let read_deadlines = data.deadlines.ready().cloned();
		let idle = || Task::ready(());
		Feed {
			app,
			data,
			read_deadlines,
			deadline_reads: 0,
			ticks: Ticks::default(),
			saving: HashMap::new(),
			reading_spaces: idle(),
			spaces_reads: 0,
			spaces_landed: 0,
			spaces_notify_through: 0,
			progress_seeded: false,
			versions: FeedVersions::default(),
			models_cache: ModelsCache::idle(),
			reading_deadlines: idle(),
			reading_teacher: idle(),
			reading_lessons: idle(),
			reading_progress_batch: idle(),
			reading_progress: HashMap::new(),
			progress_seq: 0,
			space_seq: HashMap::new(),
			sync_overview: Vec::new(),
			reading_sync: idle(),
			_changes: changes,
		}
	}

	pub(crate) fn data(&self) -> &Snapshot {
		&self.data
	}

	pub(crate) fn versions(&self) -> FeedVersions {
		self.versions
	}

	pub(super) fn bump_models(&mut self, cx: &mut Context<Self>) {
		bump(&mut self.versions.models);
		cx.notify();
	}

	pub(super) fn bump_sync(&mut self, cx: &mut Context<Self>) {
		bump(&mut self.versions.sync);
		cx.notify();
	}

	/// "Mark done", or with `done` false "Undo": shown at once, and saved as the deadline's own
	/// save. Returns `false` when a save for `id` is already in flight. A fixed feed holds it, as
	/// it saves nothing.
	pub(crate) fn set_done(&mut self, id: &SharedString, done: bool, cx: &mut Context<Self>) -> bool {
		let found = self.read_deadlines.as_ref().and_then(|read| read.find(id));
		let (space, words) = (found.map(|deadline| deadline.space_id.to_string()), failed_words(found, done));
		// One save at a time for a deadline: a second would take the first one's place unanswered.
		if self.saving.contains_key(id) || !self.ticks.set_done(id, done.then(clock::now_ms)) {
			return false;
		}
		self.lay_ticks(cx);
		let deadline = id.to_string();
		self.save(
			id,
			words,
			cx,
			space.map(|space| {
				move |app: &Arc<gs_services::App>| {
					crate::records::deadlines_page::update_deadline_now(app, &space, &deadline, &gs_json::json!({ "done": done }))
						.map(|_| ())
						.map_err(|err| err.message)
				}
			}),
		);
		true
	}

	/// Takes the last tick save failure, with its space's color index when known, so the frame can
	/// raise a notice for it once.
	pub(crate) fn take_tick_failure(&mut self) -> Option<(Option<usize>, SharedString)> {
		let (id, words) = self.ticks.take_failure()?;
		let space_id = self.read_deadlines.as_ref().and_then(|read| {
			read.find(&id)
				.map(|deadline| &deadline.space_id)
				.or_else(|| read.outlines.iter().find(|outline| outline.key == id).map(|outline| &outline.space_id))
		});
		let color = space_id.and_then(|space_id| self.data.spaces.ready()?.iter().find(|space| &space.id == space_id).map(|space| space.color_index));
		Some((color, words))
	}

	/// An outline's or corner gap's answer, which waves it off: it goes, and the services keep it.
	pub(crate) fn wave(&mut self, key: &SharedString, cx: &mut Context<Self>) {
		let space = self.read_deadlines.as_ref().and_then(|read| {
			read.gaps
				.iter()
				.find(|gap| gap.key.as_str() == key.as_ref())
				.map(|gap| gap.space_id.clone())
				.or_else(|| read.outlines.iter().find(|outline| outline.key == *key).map(|outline| outline.space_id.to_string()))
		});
		if !self.ticks.wave(key) {
			return;
		}
		self.lay_ticks(cx);
		let gap = key.to_string();
		self.save(key, "Couldn't save that. Try again.".into(), cx, space.map(|space| move |app: &Arc<gs_services::App>| gs_services::spaces::gaps::answer_gap(app, &space, &gap).map_err(|stop| format!("{stop:?}"))));
	}

	/// Marks an overdue deadline as answered "Not yet" in memory (used by fixed frames and
	/// optimistic overlays before the reload lands).
	pub(crate) fn mark_not_yet_local(&mut self, id: &SharedString, cx: &mut Context<Self>) {
		if self.ticks.mark_not_yet(id) {
			self.ticks.saved(id, self.deadline_reads);
			self.lay_ticks(cx);
		}
	}

	/// Reads the deadlines, gaps and overdue-asked list again immediately.
	pub(crate) fn reload_deadlines(&mut self, cx: &mut Context<Self>) {
		self.read_deadlines(cx);
	}

	/// Saves the tick of `id` with `work`, then reads the deadlines again; a save that fails takes
	/// the tick back and leaves `failed` to say so, as does a tick with no space to save it in (no
	/// work). A fixed feed has no services, and holds the tick as saved.
	fn save<W>(&mut self, id: &SharedString, failed: SharedString, cx: &mut Context<Self>, work: Option<W>)
	where
		W: FnOnce(&Arc<gs_services::App>) -> Result<(), String> + Send + 'static,
	{
		let Some(app) = self.app.clone() else {
			self.ticks.saved(id, self.deadline_reads);
			return;
		};
		let Some(work) = work else {
			eprintln!("[feed] couldn't save the tick of {id}: it is in no space the deadlines' read lists");
			self.ticks.failed(id, failed);
			self.lay_ticks(cx);
			return;
		};
		let key = id.clone();
		let task = bridge::read(cx, "save a tick", move || work(&app), move |feed, saved, cx| {
			feed.saving.remove(&key);
			match saved.and_then(|saved| saved) {
				Ok(()) => {
					feed.ticks.saved(&key, feed.deadline_reads);
					feed.read_deadlines(cx);
				}
				Err(why) => {
					eprintln!("[feed] couldn't save the tick of {key}: {why}");
					feed.ticks.failed(&key, failed);
					feed.lay_ticks(cx);
				}
			}
			cx.notify();
		});
		self.saving.insert(id.clone(), task);
	}

	fn lay_ticks(&mut self, cx: &mut Context<Self>) {
		if let Some(read) = &self.read_deadlines {
			self.data.deadlines = Read::Ready(self.ticks.over(read));
			bump(&mut self.versions.deadlines);
			cx.notify();
		}
	}

	/// Reads again every read that failed, which waits meanwhile. A read that has its answer keeps
	/// showing it until the new one lands.
	pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
		let since = cx.background_executor().now();
		if matches!(self.data.spaces, Read::Failed(_)) {
			self.data.spaces = Read::Waiting { since };
			bump(&mut self.versions.spaces);
			self.read_spaces(false, cx);
		}
		if matches!(self.data.deadlines, Read::Failed(_)) {
			self.data.deadlines = Read::Waiting { since };
			bump(&mut self.versions.deadlines);
			self.read_deadlines(cx);
		}
		if matches!(self.data.lessons, Read::Failed(_)) {
			self.data.lessons = Read::Waiting { since };
			bump(&mut self.versions.lessons);
			self.read_lessons(cx);
		}
		let mut progress_failed = false;
		for read in self.data.progress.values_mut().filter(|read| matches!(read, Read::Failed(_))) {
			*read = Read::Waiting { since };
			progress_failed = true;
		}
		if progress_failed {
			bump(&mut self.versions.progress);
			self.read_progress(cx);
		}
		cx.notify();
	}

	fn changed(&mut self, event: &Event, cx: &mut Context<Self>) {
		let space_id = event.payload["spaceId"].as_str().filter(|id| !id.is_empty()).map(|id| SharedString::from(id.to_owned()));
		match event.kind {
			// A new list of spaces refreshes progress when it lands.
			EventKind::SpacesChanged => {
				self.read_day(cx);
				self.read_lessons(cx);
			}
			// Chat-scoped record updates only affect lessons and the owning space's progress;
			// unscoped record updates also cover settings (teacher name, sounds).
			EventKind::RecordChanged => {
				if let Some(chat_id) = event.payload["chatId"].as_str().filter(|id| !id.is_empty()) {
					self.read_lessons(cx);
					let listed = self.data.lessons.ready().and_then(|list| list.iter().find(|item| item.id.as_ref() == chat_id));
					match listed.map(|summary| summary.space_id.clone()) {
						Some(Some(space)) => self.read_space_progress(space, cx),
						// No page shows the progress of a chat in no space.
						Some(None) => {}
						None => self.read_progress(cx),
					}
				} else {
					self.read_spaces(false, cx);
					self.read_deadlines(cx);
					self.read_teacher(cx);
					self.read_lessons(cx);
					self.read_sync(cx);
				}
			}
			EventKind::ChatsChanged => {
				self.read_lessons(cx);
				match space_id {
					Some(space) => self.read_space_progress(space, cx),
					None => self.read_progress(cx),
				}
			}
			EventKind::FilesAdded | EventKind::FilesRemoved => {
				match space_id {
					Some(space) => self.read_space_progress(space, cx),
					None => self.read_progress(cx),
				}
				self.read_sync(cx);
			}
			EventKind::FolderTreeChanged | EventKind::ProposalsChanged => {
				self.read_sync(cx);
			}
			EventKind::VaultNotesChanged | EventKind::MocksChanged | EventKind::GraphChanged => match space_id {
				Some(space) => self.read_space_progress(space, cx),
				None => self.read_progress(cx),
			},
			EventKind::AgentHealth => self.sync_agent_models(cx),
			_ => self.read_progress(cx),
		}
	}

	/// Reads again what counts from the learner's day: the spaces, with every open one's progress,
	/// the deadlines and what each space syncs.
	pub(crate) fn read_day(&mut self, cx: &mut Context<Self>) {
		self.read_spaces(true, cx);
		self.read_deadlines(cx);
		self.read_sync(cx);
	}

	/// Reads the spaces again, and gives the number of that read, which `spaces_landed` reaches once
	/// it or a later read has landed. None for a fixed feed, which reads nothing.
	pub(crate) fn reread_spaces(&mut self, cx: &mut Context<Self>) -> Option<u64> {
		self.app.as_ref()?;
		self.read_spaces(false, cx);
		self.spaces_notify_through = self.spaces_notify_through.max(self.spaces_reads);
		Some(self.spaces_reads)
	}

	pub(crate) fn spaces_landed(&self) -> u64 {
		self.spaces_landed
	}

	pub(super) fn read_spaces(&mut self, refresh_progress: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.spaces_reads += 1;
		let number = self.spaces_reads;
		self.reading_spaces = bridge::read(cx, "spaces", move || spaces_with_found(&app), move |feed, read, cx| {
			feed.spaces_landed = number;
			let prev_open: Option<Vec<SharedString>> = feed.data.spaces.ready().map(|spaces| spaces.iter().filter(|s| !s.closed).map(|s| s.id.clone()).collect());
			let spaces_changed = match (&feed.data.spaces, &read) {
				(Read::Ready(prev), Ok(next)) => prev != next,
				_ => true,
			};
			feed.data.spaces = read.map_or_else(|why| failed("the spaces", why), Read::Ready);
			let next_open: Option<Vec<SharedString>> = feed.data.spaces.ready().map(|spaces| spaces.iter().filter(|s| !s.closed).map(|s| s.id.clone()).collect());
			let open_changed = prev_open != next_open;
			if spaces_changed {
				bump(&mut feed.versions.spaces);
			}
			let should_read_progress = !feed.progress_seeded || refresh_progress || open_changed;
			if should_read_progress && feed.data.spaces.ready().is_some() {
				feed.progress_seeded = true;
				feed.read_progress(cx);
			}
			let waiting_settled = feed.spaces_notify_through > 0 && number >= feed.spaces_notify_through;
			if waiting_settled {
				feed.spaces_notify_through = 0;
			}
			if spaces_changed || open_changed || waiting_settled {
				cx.notify();
			}
		});
	}

	fn read_deadlines(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.deadline_reads += 1;
		let number = self.deadline_reads;
		let work = move || {
			let now = clock::now_ms();
			let snap = gs_services::spaces::deadlines_snapshot(&app, now);
			let asked = gs_services::spaces::deadline_requests::overdue_asked(&app);
			Deadlines::from_lists(&snap.open, &snap.done_today, &snap.gaps).with_overdue_asked(asked)
		};
		self.reading_deadlines = bridge::read(cx, "deadlines", work, move |feed, read, cx| {
			match read {
				Ok(lists) => {
					feed.read_deadlines = Some(lists);
					feed.ticks.settle(number);
					feed.lay_ticks(cx);
				}
				Err(err) => {
					feed.data.deadlines = failed("the deadlines", err);
					bump(&mut feed.versions.deadlines);
					cx.notify();
				}
			}
		});
	}

	/// The services give the usual name and default switches when the settings cannot be read.
	fn read_teacher(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let work = move || (SharedString::from(gs_services::app::teacher_name(&app)), read_sound_settings(&app));
		self.reading_teacher = bridge::read(cx, "teacher", work, |feed, read, cx| {
			match read {
				Ok((teacher, sounds)) => {
					let changed = feed.data.teacher.ready() != Some(&teacher) || feed.data.sounds != sounds;
					feed.data.teacher = Read::Ready(teacher);
					feed.data.sounds = sounds;
					if changed {
						bump(&mut feed.versions.teacher);
						cx.notify();
					}
				}
				Err(why) => {
					feed.data.teacher = failed("the teacher's name", why);
					bump(&mut feed.versions.teacher);
					cx.notify();
				}
			}
		});
	}

	/// Reads every session's summary from `list_chats()`.
	pub(crate) fn read_lessons(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.reading_lessons = bridge::read(
			cx,
			"lessons",
			move || app.stores.chats.list_chats().iter().filter_map(LessonSummary::from_summary).collect::<Vec<_>>(),
			|feed, read, cx| {
				let changed = match (&feed.data.lessons, &read) {
					(Read::Ready(prev), Ok(next)) => prev != next,
					_ => true,
				};
				feed.data.lessons = read.map_or_else(|why| failed("the lessons", why), Read::Ready);
				if changed {
					bump(&mut feed.versions.lessons);
					cx.notify();
				}
			},
		);
	}

	/// Reads only one open space's progress, ignoring closed or unknown space ids.
	fn read_space_progress(&mut self, id: SharedString, cx: &mut Context<Self>) {
		let (Some(app), Read::Ready(spaces)) = (self.app.clone(), &self.data.spaces) else { return };
		if !spaces.iter().any(|space| !space.closed && space.id == id) {
			return;
		}
		self.progress_seq += 1;
		let seq = self.progress_seq;
		self.space_seq.insert(id.clone(), seq);
		let since = cx.background_executor().now();
		self.data.progress.entry(id.clone()).or_insert(Read::Waiting { since });
		let key = id.clone();
		let task = bridge::read(cx, "progress", move || space_progress(&app, &key, &notes_folder(&app, "feed")), {
			let id = id.clone();
			move |feed, read, cx| {
				if feed.space_seq.get(&id).copied() != Some(seq) {
					return;
				}
				feed.data.progress.insert(id.clone(), progress_read(&format!("the progress of space {id}"), read));
				bump(&mut feed.versions.progress);
				cx.notify();
			}
		});
		self.reading_progress.insert(id, task);
	}

	/// Reads each open space's progress concurrently, landing the whole batch in one notification
	/// so `Frame` repaints once instead of once a space.
	fn read_progress(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Read::Ready(spaces)) = (self.app.clone(), &self.data.spaces) else { return };
		let open: Vec<SharedString> = spaces.iter().filter(|space| !space.closed).map(|space| space.id.clone()).collect();
		self.data.progress.retain(|id, _| open.contains(id));
		self.space_seq.retain(|id, _| open.contains(id));
		self.reading_progress.clear();
		self.progress_seq += 1;
		let batch_seq = self.progress_seq;
		let since = cx.background_executor().now();
		for id in &open {
			self.space_seq.insert(id.clone(), batch_seq);
			self.data.progress.entry(id.clone()).or_insert(Read::Waiting { since });
		}
		let batch = async move {
			// One read of the notes folder serves every open space: it scans the folder.
			let notes = if open.is_empty() {
				NotesFolder::default()
			} else {
				let notes_app = app.clone();
				tasks::spawn_blocking("progress", move || notes_folder(&notes_app, "feed")).await.unwrap_or_else(|err| {
					eprintln!("[feed] couldn't read the notes folder: {err}");
					NotesFolder::default()
				})
			};
			let space_tasks = open.into_iter().map(|id| {
				let app = app.clone();
				let key = id.clone();
				let notes = notes.clone();
				async move {
					let read = tasks::spawn_blocking("progress", move || space_progress(&app, &key, &notes)).await.map_err(|err| format!("[progress] {err}"));
					(id, read)
				}
			});
			join_all(space_tasks).await
		};
		self.reading_progress_batch = bridge::run(cx, "progress-batch", batch, move |feed, read, cx| {
			let mut updated = false;
			match read {
				Ok(spaces_res) => {
					for (id, space_res) in spaces_res {
						if feed.space_seq.get(&id).copied() == Some(batch_seq) {
							feed.data.progress.insert(id.clone(), progress_read(&format!("the progress of space {id}"), space_res));
							updated = true;
						}
					}
				}
				// The batch itself failed: each space it was reading says so.
				Err(err) => {
					for (id, read) in feed.data.progress.iter_mut().filter(|(id, _)| feed.space_seq.get(*id).copied() == Some(batch_seq)) {
						*read = failed(&format!("the progress of space {id}"), err.clone());
						updated = true;
					}
				}
			}
			if updated {
				bump(&mut feed.versions.progress);
				cx.notify();
			}
		});
	}
}

pub(super) fn bump(version: &mut u64) {
	*version = version.wrapping_add(1);
}

#[cfg(test)]
pub(crate) mod tests {
	use std::path::PathBuf;
	use std::sync::LazyLock;

	use gpui_kit::{AppContext as _, TestAppContext};
	use gs_base::config::Paths;
	use gs_base::ids;
	use gs_json::json;

	use super::*;

	/// One runtime for every test here, since `gs_base::tasks` keeps the first runtime it is given.
	pub(crate) static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
		let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
		runtime.block_on(async { gs_base::tasks::set_runtime() });
		runtime
	});

	/// A data folder of its own under the temp folder, removed when the test ends.
	pub(crate) struct Scratch(PathBuf);

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	/// The services on a scratch data folder, with the tests' runtime running. Keep the `Scratch`
	/// until the last task that writes there has ended.
	pub(crate) fn scratch_app() -> (Scratch, Arc<gs_services::App>) {
		scratch_app_on(None)
	}

	/// A `scratch_app` with a window: the receiver gets each message the services send the shell.
	#[cfg(unix)]
	pub(crate) fn scratch_app_with_window() -> (Scratch, Arc<gs_services::App>, tokio::sync::mpsc::UnboundedReceiver<gs_shell_rpc::ToShell>) {
		let (link, shell) = gs_shell_rpc::ShellLink::channel();
		let (root, app) = scratch_app_on(Some(link));
		(root, app, shell)
	}

	fn scratch_app_on(shell: Option<gs_shell_rpc::ShellLink>) -> (Scratch, Arc<gs_services::App>) {
		LazyLock::force(&RUNTIME);
		let root = Scratch(std::env::temp_dir().join(format!("gs-app-{}", ids::uuid())));
		let [data, home, tmp, res] = ["data", "home", "tmp", "res"].map(|name| root.0.join(name));
		for dir in [&data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		let app = gs_services::App::new(Paths::new(data, home, tmp, res), shell);
		(root, app)
	}

	fn app_with_spaces(names: &[&str]) -> (Scratch, Arc<gs_services::App>) {
		let (root, app) = scratch_app();
		for name in names {
			app.stores.spaces.create_space(&json!({ "name": *name })).unwrap();
		}
		(root, app)
	}

	fn listed(feed: &Feed) -> Option<usize> {
		feed.data().spaces.ready().map(Vec::len)
	}

	#[gpui_kit::test]
	async fn a_space_made_elsewhere_shows_without_asking(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus"]);
		// The services answer from tokio's threads, which wake this test's executor from outside it.
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		cx.condition(&feed, |feed, _| listed(feed) == Some(1)).await;
		app.stores.spaces.create_space(&json!({ "name": "Spanish" })).unwrap();
		cx.condition(&feed, |feed, _| listed(feed) == Some(2)).await;
	}

	/// A change to a chat in no space reads no progress: no page shows the progress of a chat in
	/// no space, and a released learner may have a year of them.
	#[gpui_kit::test]
	async fn a_change_to_a_chat_in_no_space_reads_no_progress(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus"]);
		let loose = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let listed = |feed: &Feed| feed.data().lessons.ready().is_some_and(|list| list.iter().any(|lesson| lesson.id.as_ref() == loose));
		cx.condition(&feed, |feed, _| listed(feed) && feed.data().progress.len() == 1 && feed.data().progress.values().all(|read| read.ready().is_some())).await;
		let before = feed.read_with(cx, |feed, _| feed.progress_seq);
		let change = Event { kind: EventKind::RecordChanged, payload: json!({ "chatId": loose }) };
		feed.update(cx, |feed, cx| feed.changed(&change, cx));
		assert_eq!(feed.read_with(cx, |feed, _| feed.progress_seq), before, "a change to a chat in no space read progress");
	}

	#[gpui_kit::test]
	async fn each_open_space_has_its_progress_read(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app, cx));
		cx.condition(&feed, |feed, _| feed.data().progress.len() == 2 && feed.data().progress.values().all(|read| read.ready().is_some())).await;
		cx.condition(&feed, |feed, _| feed.data().deadlines.ready().is_some_and(|deadlines| deadlines.open.is_empty())).await;
		// A learner who never named the teacher has the usual name.
		cx.condition(&feed, |feed, _| feed.data().teacher.ready().is_some_and(|name| name == "Teacher")).await;
		// Batch progress load lands all spaces in one version bump rather than N + 1.
		assert_eq!(feed.read_with(cx, |feed, _| feed.versions().progress), 1);
	}

	#[gpui_kit::test]
	async fn chat_record_changed_skips_spaces_deadlines_and_teacher(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		let spaces = app.stores.spaces.list_spaces();
		let space_id = spaces[0]["id"].str_or_empty().to_owned();
		let chat = app.stores.chats.create_chat("Limits", Some("study"), Some(&space_id), None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		cx.condition(&feed, |feed, _| {
			feed.data().progress.len() == 2
				&& feed.data().progress.values().all(|read| read.ready().is_some())
				&& feed.data().deadlines.ready().is_some()
				&& feed.data().teacher.ready().is_some()
				&& feed.data().lessons.ready().is_some_and(|l| l.len() == 1)
		})
		.await;
		let before = feed.read_with(cx, |feed, _| feed.versions());
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
		cx.condition(&feed, |feed, _| feed.versions().progress > before.progress).await;
		let after = feed.read_with(cx, |feed, _| feed.versions());
		assert_eq!(after.spaces, before.spaces);
		assert_eq!(after.deadlines, before.deadlines);
		assert_eq!(after.teacher, before.teacher);
	}

	#[gpui_kit::test]
	async fn files_added_scopes_progress_reload_to_one_space(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		let spaces = app.stores.spaces.list_spaces();
		let first_id = spaces[0]["id"].str_or_empty().to_owned();
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		// Every first load is in before the count is taken, so none of them lands after it.
		cx.condition(&feed, |feed, _| {
			feed.data().progress.len() == 2
				&& feed.data().progress.values().all(|read| read.ready().is_some())
				&& feed.data().deadlines.ready().is_some()
				&& feed.data().lessons.ready().is_some()
		})
		.await;
		let before = feed.read_with(cx, |feed, _| feed.versions());
		app.events.emit(EventKind::FilesAdded, json!({ "spaceId": first_id, "files": [] }));
		cx.condition(&feed, |feed, _| feed.versions().progress == before.progress + 1).await;
		let after = feed.read_with(cx, |feed, _| feed.versions());
		assert_eq!(after.spaces, before.spaces);
		assert_eq!(after.deadlines, before.deadlines);
		assert_eq!(after.lessons, before.lessons);
	}

	#[gpui_kit::test]
	async fn a_deleted_fact_leaves_the_progress_the_feed_holds(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus"]);
		let space_id = app.stores.spaces.list_spaces()[0]["id"].str_or_empty().to_owned();
		let graph = app.paths.spaces.join(&space_id).join("graph");
		std::fs::create_dir_all(&graph).unwrap();
		let fact = r#"{"id":"n_a","name":"Limit","statement":"A limit holds.","aliases":[],"createdAt":"2026-01-01T00:00:00.000Z","provenance":[]}"#;
		gs_base::fsx::write_text_atomic(&graph.join("nodes.jsonl"), &format!("{fact}\n")).unwrap();
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let facts = |feed: &Feed| feed.data().progress.values().next().and_then(|read| read.ready()).map(|progress| progress.graph_topics.graph.facts.len());
		cx.condition(&feed, |feed, _| facts(feed) == Some(1)).await;
		gs_services::graph::graph::delete_graph_nodes(&app, &[("n_a".to_owned(), Some(space_id))]);
		cx.condition(&feed, |feed, _| facts(feed) == Some(0)).await;
	}
}
