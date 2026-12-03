//! `Feed`: the data folder's server data, held once for the whole window. Pages read it from here
//! and never call the services themselves. Each read runs off the main thread and again on the
//! events that change it, and a newer read replaces an older one, so an older answer never lands
//! after it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Task};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_core::spaces::new_files::is_recent;
use gs_core::spaces::space_record::summarize;
use gs_core::spaces::today_note::local_day;

use super::Read;
use super::deadlines::Deadlines;
use super::progress::SpaceProgress;
use super::spaces::Space;
use super::ticks::Ticks;
use crate::bridge;
use crate::derive::search::LessonSummary;
use crate::motion::moment::Moment;
use crate::sound::SoundSettings;

/// The events after which some read is out of date.
const CHANGES: &[EventKind] = &[EventKind::SpacesChanged, EventKind::RecordChanged, EventKind::ChatsChanged, EventKind::FilesAdded, EventKind::FilesRemoved, EventKind::VaultNotesChanged];

/// What the feed holds, as the pages read it.
pub(crate) struct Snapshot {
	pub(crate) spaces: Read<Vec<Space>>,
	pub(crate) deadlines: Read<Deadlines>,
	/// Each open space's progress, by space id.
	pub(crate) progress: HashMap<SharedString, Read<SpaceProgress>>,
	/// The lessons with no space, whose answers count on Home too.
	pub(crate) no_space: Read<SpaceProgress>,
	/// The teacher's name, as the learner set it.
	pub(crate) teacher: Read<SharedString>,
	/// Settings -> General's sound switches (`sounds` and `startupSound`).
	pub(crate) sounds: SoundSettings,
	/// Every lesson's summary, newest activity first, as `GET /api/chats` returns it.
	pub(crate) lessons: Read<Vec<LessonSummary>>,
}

impl Snapshot {
	/// Nothing read yet, every read begun at `since`.
	pub(crate) fn waiting(since: Instant) -> Snapshot {
		Snapshot { spaces: Read::Waiting { since }, deadlines: Read::Waiting { since }, progress: HashMap::new(), no_space: Read::Waiting { since }, teacher: Read::Waiting { since }, sounds: SoundSettings::default(), lessons: Read::Waiting { since } }
	}

	/// The teacher's name; the services' usual one while it is read, so no line names nobody.
	pub(crate) fn teacher_name(&self) -> SharedString {
		self.teacher.ready().cloned().unwrap_or_else(|| DEFAULT_TEACHER_NAME.into())
	}
}

/// What a deadline's move came to.
pub(crate) enum Moved {
	/// Moved, from this day.
	From(String),
	/// It is on that day already.
	Already,
	/// It is not open, or a save of it is still out.
	Refused,
}

pub(crate) struct Feed {
	/// None for a fixed feed in a test.
	app: Option<Arc<gs_services::App>>,
	data: Snapshot,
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
	reading_deadlines: Task<()>,
	reading_teacher: Task<()>,
	reading_lessons: Task<()>,
	reading_progress: HashMap<SharedString, Task<()>>,
	reading_no_space: Task<()>,
	_changes: Task<()>,
}

impl Feed {
	pub(crate) fn new(app: Arc<gs_services::App>, cx: &mut Context<Self>) -> Feed {
		let _changes = bridge::on_event(&app.events, CHANGES, cx, |feed, event, cx| feed.changed(event.kind, cx));
		let initial = Snapshot::waiting(cx.background_executor().now());
		let mut feed = Feed::holding(Some(app), initial, _changes);
		feed.read_spaces(cx);
		feed.read_deadlines(cx);
		feed.read_teacher(cx);
		feed.read_lessons(cx);
		feed
	}

	/// A feed that holds `data` and reads nothing.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn fixed(data: Snapshot) -> Feed {
		Feed::holding(None, data, Task::ready(()))
	}

	fn holding(app: Option<Arc<gs_services::App>>, data: Snapshot, changes: Task<()>) -> Feed {
		let read_deadlines = data.deadlines.ready().cloned();
		let idle = || Task::ready(());
		Feed { app, data, read_deadlines, deadline_reads: 0, ticks: Ticks::default(), saving: HashMap::new(), reading_spaces: idle(), spaces_reads: 0, spaces_landed: 0, reading_deadlines: idle(), reading_teacher: idle(), reading_lessons: idle(), reading_progress: HashMap::new(), reading_no_space: idle(), _changes: changes }
	}

	pub(crate) fn data(&self) -> &Snapshot {
		&self.data
	}

	/// "Mark done", or with `done` false "Undo": shown at once, and saved as the deadline's own
	/// save. Returns `false` when a save for `id` is already in flight. A fixed feed holds it, as
	/// it saves nothing.
	pub(crate) fn set_done(&mut self, id: &SharedString, done: bool, cx: &mut Context<Self>) -> bool {
		let space = self.read_deadlines.as_ref().and_then(|read| read.open.iter().chain(&read.done_today).find(|deadline| deadline.id == *id).map(|deadline| deadline.space_id.to_string()));
		// One save at a time for a deadline: a second would take the first one's place unanswered.
		if self.saving.contains_key(id) || !self.ticks.set_done(id, done.then(clock::now_ms), Moment::now(cx)) {
			return false;
		}
		self.lay_ticks(cx);
		let (deadline, words) = (id.to_string(), if done { "Couldn't mark it done. Try again." } else { "Couldn't undo that. Try again." });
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

	/// Moves the open deadline `id` to `day` (YYYY-MM-DD), keeping its time, and saves only the
	/// date.
	pub(crate) fn move_to(&mut self, id: &SharedString, day: &str, cx: &mut Context<Self>) -> Moved {
		let Some((space, before)) = self.read_deadlines.as_ref().and_then(|read| self.ticks.over(read).open.into_iter().find(|deadline| deadline.id == *id).map(|deadline| (deadline.space_id.to_string(), deadline.date))) else {
			return Moved::Refused;
		};
		if before == day {
			return Moved::Already;
		}
		if self.saving.contains_key(id) || !self.ticks.move_to(id, day) {
			return Moved::Refused;
		}
		self.lay_ticks(cx);
		let (deadline, day) = (id.to_string(), day.to_owned());
		self.save(id, "Couldn't move it. Try again.", cx, Some(move |app: &Arc<gs_services::App>| {
			crate::records::deadlines_page::update_deadline_now(app, &space, &deadline, &gs_json::json!({ "date": day })).map(|_| ()).map_err(|err| err.message)
		}));
		Moved::From(before)
	}

	/// What the learner ticked, with each tick's moment.
	pub(crate) fn ticks(&self) -> &Ticks {
		&self.ticks
	}

	/// Takes the last tick save failure, with its space's color index when known, so the frame can
	/// raise a notice for it once.
	pub(crate) fn take_tick_failure(&mut self) -> Option<(Option<usize>, SharedString)> {
		let (id, words) = self.ticks.take_failure()?;
		let space_id = self.read_deadlines.as_ref().and_then(|read| {
			read.open
				.iter()
				.chain(&read.done_today)
				.find(|deadline| deadline.id == id)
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
		self.save(key, "Couldn't save that. Try again.", cx, space.map(|space| move |app: &Arc<gs_services::App>| gs_services::spaces::gaps::answer_gap(app, &space, &gap).map_err(|stop| format!("{stop:?}"))));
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
	fn save<W>(&mut self, id: &SharedString, failed: &'static str, cx: &mut Context<Self>, work: Option<W>)
	where
		W: FnOnce(&Arc<gs_services::App>) -> Result<(), String> + Send + 'static,
	{
		let Some(app) = self.app.clone() else {
			self.ticks.saved(id, self.deadline_reads);
			return;
		};
		let Some(work) = work else {
			eprintln!("[feed] couldn't save the tick of {id}: it is in no space the deadlines' read lists");
			self.ticks.failed(id, failed.into());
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
					feed.ticks.failed(&key, failed.into());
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
			cx.notify();
		}
	}

	/// Reads again every read that failed, which waits meanwhile. A read that has its answer keeps
	/// showing it until the new one lands.
	pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
		let since = cx.background_executor().now();
		if matches!(self.data.spaces, Read::Failed(_)) {
			self.data.spaces = Read::Waiting { since };
			self.read_spaces(cx);
		}
		if matches!(self.data.deadlines, Read::Failed(_)) {
			self.data.deadlines = Read::Waiting { since };
			self.read_deadlines(cx);
		}
		if matches!(self.data.lessons, Read::Failed(_)) {
			self.data.lessons = Read::Waiting { since };
			self.read_lessons(cx);
		}
		let mut progress_failed = false;
		for read in self.data.progress.values_mut().chain([&mut self.data.no_space]).filter(|read| matches!(read, Read::Failed(_))) {
			*read = Read::Waiting { since };
			progress_failed = true;
		}
		if progress_failed {
			self.read_progress(cx);
		}
		cx.notify();
	}

	fn changed(&mut self, kind: EventKind, cx: &mut Context<Self>) {
		match kind {
			// A new list of spaces reads their progress again when it lands.
			EventKind::SpacesChanged => {
				self.read_spaces(cx);
				self.read_deadlines(cx);
				self.read_lessons(cx);
			}
			// The settings are a record too.
			EventKind::RecordChanged => {
				self.read_spaces(cx);
				self.read_deadlines(cx);
				self.read_teacher(cx);
				self.read_lessons(cx);
			}
			EventKind::ChatsChanged => {
				self.read_lessons(cx);
				self.read_progress(cx);
			}
			_ => self.read_progress(cx),
		}
	}

	/// Reads the spaces again, and gives the number of that read, which `spaces_landed` reaches once
	/// it or a later read has landed. None for a fixed feed, which reads nothing.
	pub(crate) fn reread_spaces(&mut self, cx: &mut Context<Self>) -> Option<u64> {
		self.app.as_ref()?;
		self.read_spaces(cx);
		Some(self.spaces_reads)
	}

	pub(crate) fn spaces_landed(&self) -> u64 {
		self.spaces_landed
	}

	fn read_spaces(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.spaces_reads += 1;
		let number = self.spaces_reads;
		self.reading_spaces = bridge::read(cx, "spaces", move || spaces_with_found(&app), move |feed, read, cx| {
			feed.spaces_landed = number;
			feed.data.spaces = read.map_or_else(|why| failed("the spaces", why), Read::Ready);
			feed.read_progress(cx);
			cx.notify();
		});
	}

	fn read_deadlines(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.deadline_reads += 1;
		let number = self.deadline_reads;
		let work = move || {
			let now = clock::now_ms();
			let done = gs_services::spaces::list_deadlines_done_on(&app, &local_day(now));
			let asked = gs_services::spaces::deadline_requests::overdue_asked(&app);
			Deadlines::from_lists(&gs_services::spaces::list_open_deadlines(&app), &done, &gs_services::spaces::gaps::open_gaps(&app, now)).with_overdue_asked(asked)
		};
		self.reading_deadlines = bridge::read(cx, "deadlines", work, move |feed, read, cx| {
			match read {
				Ok(lists) => {
					feed.read_deadlines = Some(lists);
					feed.ticks.settle(number);
					feed.lay_ticks(cx);
				}
				Err(err) => feed.data.deadlines = failed("the deadlines", err),
			}
			cx.notify();
		});
	}

	/// The services give the usual name and default switches when the settings cannot be read.
	fn read_teacher(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let work = move || (SharedString::from(gs_services::app::teacher_name(&app)), read_sound_settings(&app));
		self.reading_teacher = bridge::read(cx, "teacher", work, |feed, read, cx| {
			match read {
				Ok((teacher, sounds)) => {
					feed.data.teacher = Read::Ready(teacher);
					feed.data.sounds = sounds;
				}
				Err(why) => feed.data.teacher = failed("the teacher's name", why),
			}
			cx.notify();
		});
	}

	/// Reads every lesson's summary from `app.stores.chats.list_chats()`, as `GET /api/chats` does.
	pub(crate) fn read_lessons(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.reading_lessons = bridge::read(
			cx,
			"lessons",
			move || app.stores.chats.list_chats().iter().filter_map(LessonSummary::from_summary).collect::<Vec<_>>(),
			|feed, read, cx| {
				feed.data.lessons = read.map_or_else(|why| failed("the lessons", why), Read::Ready);
				cx.notify();
			},
		);
	}

	/// Reads each open space's progress and the lessons' with no space, and forgets the spaces no
	/// longer open.
	fn read_progress(&mut self, cx: &mut Context<Self>) {
		let (Some(app), Read::Ready(spaces)) = (self.app.clone(), &self.data.spaces) else { return };
		let no_space = app.clone();
		let work = move || gs_services::graph::progress::progress_for(&no_space, None, None).map(|payload| payload.map(|payload| SpaceProgress::from_payload(&payload)));
		self.reading_no_space = bridge::read(cx, "progress", work, |feed, read, cx| {
			feed.data.no_space = progress_read("the lessons with no space", read);
			cx.notify();
		});
		let open: Vec<SharedString> = spaces.iter().filter(|space| !space.closed).map(|space| space.id.clone()).collect();
		self.data.progress.retain(|id, _| open.contains(id));
		self.reading_progress.retain(|id, _| open.contains(id));
		let since = cx.background_executor().now();
		for id in open {
			self.data.progress.entry(id.clone()).or_insert(Read::Waiting { since });
			let (app, key) = (app.clone(), id.clone());
			let work = move || space_progress(&app, &key);
			let task = bridge::read(cx, "progress", work, {
				let id = id.clone();
				move |feed, read, cx| {
					let read = progress_read(&format!("the progress of space {id}"), read);
					feed.data.progress.insert(id, read);
					cx.notify();
				}
			});
			self.reading_progress.insert(id, task);
		}
	}
}

/// Reads Settings -> General's `sounds` and `startupSound` switches, defaulting both to `true`.
fn read_sound_settings(app: &gs_services::App) -> SoundSettings {
	let settings = match app.stores.settings.effective_settings() {
		Ok(settings) => settings,
		Err(err) => {
			eprintln!("[feed] couldn't read sound settings: {err}");
			return SoundSettings::default();
		}
	};
	SoundSettings {
		sounds: settings["general"]["sounds"].as_bool().unwrap_or(true),
		startup_sound: settings["general"]["startupSound"].as_bool().unwrap_or(true),
	}
}

/// A space's progress, with the description and note of its line in the space list (which leaves
/// out a note an exam or quiz has passed since) and the pages of its notes folder.
fn space_progress(app: &gs_services::App, id: &str) -> Result<Option<SpaceProgress>, String> {
	let Some(payload) = gs_services::graph::progress::progress_for(app, Some(id), None)? else { return Ok(None) };
	// The notes pages are read from the space's topics; if those cannot be read, the pages are left
	// out, as today's Progress does.
	let notes = gs_services::vault::space_vault_notes(app, id).unwrap_or_else(|why| {
		eprintln!("[feed] couldn't read the notes pages of space {id}: {why}");
		None
	});
	let line = app.stores.spaces.get_space(id).map(|record| summarize(&record, clock::now_ms()));
	Ok(Some(SpaceProgress::from_payload(&payload).with_record(line.as_ref(), notes.as_ref())))
}

fn progress_read(what: &str, read: Result<Result<Option<SpaceProgress>, String>, String>) -> Read<SpaceProgress> {
	match read.and_then(|answer| answer) {
		Ok(Some(progress)) => Read::Ready(progress),
		Ok(None) => failed(what, "the space is gone".to_owned()),
		Err(err) => failed(what, err),
	}
}

/// A read that failed, logged with what it read.
fn failed<T>(what: &str, why: String) -> Read<T> {
	eprintln!("[feed] couldn't read {what}: {why}");
	Read::Failed(why)
}

/// The spaces, each with the files a scan of its linked folder found while its summary says the
/// last scan was lately: only those records are read.
fn spaces_with_found(app: &gs_services::App) -> Vec<Space> {
	let now = clock::now_ms();
	let summaries = app.stores.spaces.list_spaces();
	summaries
		.iter()
		.map(|summary| {
			let mut space = Space::from_summary(summary);
			if is_recent(summary["lastFoundAt"].as_str(), now) {
				space.found = app.stores.spaces.get_space(&space.id).map(|record| Space::found_in(&record)).unwrap_or_default();
			}
			space
		})
		.collect()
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
		LazyLock::force(&RUNTIME);
		let root = Scratch(std::env::temp_dir().join(format!("gs-app-{}", ids::uuid())));
		let [data, home, tmp, res] = ["data", "home", "tmp", "res"].map(|name| root.0.join(name));
		for dir in [&data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		let app = gs_services::App::new(Paths::new(data, home, tmp, res), None);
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

	#[gpui_kit::test]
	async fn each_open_space_has_its_progress_read(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		cx.executor().allow_parking();
		let feed = cx.new(|cx| Feed::new(app, cx));
		cx.condition(&feed, |feed, _| feed.data().progress.len() == 2 && feed.data().progress.values().all(|read| read.ready().is_some())).await;
		cx.condition(&feed, |feed, _| feed.data().deadlines.ready().is_some_and(|deadlines| deadlines.open.is_empty())).await;
		// A learner who never named the teacher has the usual name.
		cx.condition(&feed, |feed, _| feed.data().teacher.ready().is_some_and(|name| name == "Teacher")).await;
	}
}
