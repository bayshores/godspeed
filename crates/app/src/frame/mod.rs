//! The window's root: the look's frame around the page of the place you are at. The frame holds
//! the data folder's feed, where the window is and has been, the lesson page and the time the
//! pages count from. `moves` takes the window between places, `pages` builds each place's page and
//! head, `activity` keeps what Activity lists, and `keys` answers the keys of the app's one list.

mod activity;
mod keys;
mod moves;
mod pages;
mod popups;
mod sound;
pub(crate) mod window;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{History, apply_system_reduce_motion};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, ClickEvent, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Task, Window, div};
use gs_base::clock;
use gs_base::events::EventKind;

use self::pages::{Changes, Models};
use self::popups::{AskModal, SearchModal};
use crate::bridge;
use crate::derive::time_left::next_wake;
use crate::kit::deadlines::dialog::deadline_dialog_overlay;
use crate::kit::dialog::Open;
use crate::kit::files_tab::drawer::{DRAWER_BOUNDS, drawer_confirm_dialog};
use crate::kit::files_tab::model::DRAWER_WIDTH_KEY;
use crate::kit::files_tab::cards::files_confirm_dialog;
use crate::kit::lesson::more::lesson_dialog;
use crate::kit::not_built::Said;
use crate::kit::notice::{NoticeSpec, NoticeStack};
use crate::kit::whats_new::{WhatsNewModal, entries_since, release_notes_for, whats_new_overlay};
use crate::lesson_bar::{LessonBar, LessonBarNotice};
use crate::look::compose::FrameParts;
use crate::look::quiet;
use crate::magnifier::{self, Camera};
use crate::motion::moment::Moment;
use crate::motion::swap::Swap;
use crate::pages::Place;
use crate::pages::activity::{ActivityRow, ActivityState};
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::deadlines::DeadlinesPage;
use crate::pages::file_tree::FileTreeDrawerPage;
use crate::pages::files::FilesPage;
use crate::pages::home::{HomePage, focus_field};
use crate::pages::lesson::LessonPage;
use crate::pages::progress::ProgressPage;
use crate::pages::settings::SettingsPage;
use crate::records::feed::Feed;
#[cfg(all(test, target_os = "macos"))]
use crate::records::feed::Snapshot;
use crate::records::settings_page::{AppearanceSettingsRecord, read_boot_launch};
use crate::records::spaces::Space;
use crate::sound::Audio;
#[cfg(all(test, target_os = "macos"))]
use crate::view_state::ViewState;
use crate::view_state::{ViewStateStore, progress_fold_key};

pub(crate) struct Frame {
	/// The services; none in a test's fixed frame, which reads nothing and tells them nothing.
	app: Option<Arc<gs_services::App>>,
	feed: Entity<Feed>,
	/// Where the learner is, with the page change while the page left fades out and the new one
	/// comes in.
	place: Swap<Place>,
	/// The places visited, for Back and Forward.
	history: History<Place>,
	/// The time the pages count from, moved on by the clock whenever some words on screen change.
	now: i64,
	activity: ActivityState,
	/// When Activity last opened or closed, for its move; none if it never has.
	activity_changed: Option<Moment>,
	/// The navigation is slid in over a narrow page.
	nav_out: bool,
	/// Live lesson work and job rows listed in Activity, each with its monotonic row number.
	watched: Vec<(u64, ActivityRow)>,
	/// How many rows Activity has been given.
	rows_added: u64,
	/// The space whose page was open last.
	last_space: Option<SharedString>,
	/// The space of the lesson currently opening, before its record load finishes.
	lesson_space_hint: Option<SharedString>,
	/// First prompt owed by a newly created lesson so opening it starts Turn 1 immediately.
	lesson_initial_prompt: Option<String>,
	/// The window the frame fills, which Home's field is focused in.
	window: AnyWindowHandle,
	/// Takes the keys on a page with no field of its own, so the keys of the list reach the frame
	/// there.
	focus: FocusHandle,
	/// Home's field takes the keys once Home is drawn. Until then the frame keeps them, so a key
	/// pressed while the page left fades out is not lost.
	field_waits: bool,
	/// The shortcuts list, while it is open or leaving.
	shortcuts: Option<Open>,
	/// The Search lessons palette, while it is open or leaving.
	search: Option<SearchModal>,
	/// The "Ask first" dialog for closing or deleting a space, while open or leaving.
	ask: Option<AskModal>,
	/// The "What's new" release notes dialog, while open or leaving.
	whats_new: Option<WhatsNewModal>,
	/// Active appearance choices combined with `view_state.text_size` to derive Quiet's live look.
	appearance: AppearanceSettingsRecord,
	/// Notices stacked at the window's foot.
	notices: NoticeStack,
	/// A reopen save started from a Close space notice's Undo key.
	_reopen: Task<()>,
	/// The tip a key whose action is not built yet says, while it shows, and its leave.
	said: Option<Said>,
	_said: Task<()>,
	/// The pages' models, kept between frames, and how many times the feed and each page have
	/// changed, which a kept model is checked against.
	models: Models,
	changes: Changes,
	home: Entity<HomePage>,
	progress: Entity<ProgressPage>,
	lesson: Entity<LessonPage>,
	files: Entity<FilesPage>,
	file_tree: Entity<FileTreeDrawerPage>,
	deadlines: Entity<DeadlinesPage>,
	deadline_detail: Entity<DeadlineDetailPage>,
	settings: Entity<SettingsPage>,
	/// The lesson's plugins and demo, from the services; none in a fixed frame.
	bar: Option<Entity<LessonBar>>,
	_bar_subs: Vec<Subscription>,
	_feed: Subscription,
	_pages: [Subscription; 8],
	_clock: Task<()>,
	_boot: Task<()>,
	_watching: Task<()>,
	/// In-flight lesson creation or deadline/files start task.
	_starting: Task<()>,
	/// Background Activity event listener for live jobs and lesson work.
	_activity_events: Task<()>,
	/// The window's place as last told to the services, each telling after the one before.
	_telling: Task<()>,
	/// The pages the teacher opens.
	_opened: Task<()>,
	_activation: Subscription,
	/// Remembered window and view state in `<data>/view-state.json` (in-memory in hidden runs and tests).
	view_state: ViewStateStore,
	_bounds: Option<Subscription>,
	_save_state: Task<()>,
	/// Transient page magnifier camera (resets when leaving a page and on restart).
	magnifier: Camera,
	/// Window-space bounds of the page area from the latest prepaint, for pinch and scroll gestures.
	page_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// Sound effects and procedural brown Noise controller (silent in hidden runs and tests).
	audio: Audio,
	/// Plays the startup cue once the first async settings read lands in `Feed`.
	startup_due: bool,
	/// Teacher reply settlement listener for the done sound.
	_settled: Task<()>,
}

impl Frame {
	/// Opens on Home with the services' data and `view_state`.
	pub(crate) fn launch(app: Arc<gs_services::App>, view_state: ViewStateStore, live_audio: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let bar = cx.new(|cx| LessonBar::new(app.clone(), "", live_audio, cx));
		let opened = bridge::on_event(&app.events, &[EventKind::AgentAction], cx, |frame: &mut Frame, event, cx| frame.opened(&event.payload, cx));
		let settled = bridge::on_event(&app.events, &[EventKind::TurnSettled], cx, |frame: &mut Frame, _, cx| frame.turn_settled(cx));
		let audio = if live_audio { Audio::live() } else { Audio::silent() };
		let mut frame = Frame::holding(Some(app.clone()), feed, Some(bar), view_state, audio, window, cx);
		frame.startup_due = live_audio;
		frame._opened = opened;
		frame._settled = settled;
		frame._activity_events = frame.watch_activity_events(app.clone(), cx);
		frame._boot = bridge::read(cx, "boot-launch", move || read_boot_launch(&app), Frame::finish_boot);
		frame.tell(cx);
		frame
	}

	fn finish_boot(&mut self, result: Result<(Option<String>, AppearanceSettingsRecord), String>, cx: &mut Context<Self>) {
		let (whats_new_since, appearance) = match result {
			Ok(data) => data,
			Err(why) => {
				eprintln!("[frame] boot launch read failed: {why}");
				return;
			}
		};
		self.apply_appearance(appearance, cx);
		let Some(since) = whats_new_since else { return };
		let entries = entries_since(&since, gs_base::config::VERSION);
		if entries.is_empty() {
			return;
		}
		let (window, entity) = (self.window, cx.entity());
		cx.defer(move |cx| {
			let _ = window.update(cx, |_, window, cx| entity.update(cx, |frame, cx| frame.open_whats_new_entries(entries, window, cx)));
		});
	}

	/// Opens on Home with the services' data and an in-memory view state, for tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn new(app: Arc<gs_services::App>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		Frame::launch(app, ViewStateStore::in_memory(), false, window, cx)
	}

	/// A frame that draws `data` and reads nothing.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn fixed(data: Snapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
		Frame::fixed_with_state(data, ViewStateStore::in_memory(), window, cx)
	}

	/// A frame that draws `data` backed by `view_state`, for persistence tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn fixed_with_state(data: Snapshot, view_state: ViewStateStore, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let feed = cx.new(|_| Feed::fixed(data));
		Frame::holding(None, feed, None, view_state, Audio::silent(), window, cx)
	}

	fn holding(app: Option<Arc<gs_services::App>>, feed: Entity<Feed>, bar: Option<Entity<LessonBar>>, view_state: ViewStateStore, mut audio: Audio, window: &mut Window, cx: &mut Context<Self>) -> Self {
		audio.sync_settings(feed.read(cx).data().sounds);
		let _feed = Frame::watch(&feed, cx);
		// The Mac's Reduce motion switch is read again each time the window comes to the front, so
		// turning it on in System Settings counts on return.
		let _activation = cx.observe_window_activation(window, |_, _, cx| {
			apply_system_reduce_motion(cx);
			cx.notify();
		});
		let this = cx.weak_entity();
		let home = cx.new(|cx| HomePage::new(this.clone(), window, cx));
		let progress = cx.new(|_| ProgressPage::new(this.clone()));
		let lesson = cx.new(|cx| LessonPage::new(this.clone(), feed.clone(), app.clone(), window, cx));
		let files = cx.new(|cx| FilesPage::new(this.clone(), app.clone(), window, cx));
		let file_tree = cx.new(|cx| FileTreeDrawerPage::new(this.clone(), app.clone(), window, cx));
		let deadlines = cx.new(|cx| DeadlinesPage::new(this.clone(), app.clone(), cx));
		let deadline_detail = cx.new(|cx| DeadlineDetailPage::new(this.clone(), app.clone(), cx));
		let settings = cx.new(|cx| SettingsPage::new(this, app.clone(), window, cx));
		let _pages = [
			cx.observe(&home, |frame, _, _| frame.changes.home += 1),
			cx.observe(&progress, |frame, _, _| frame.changes.progress += 1),
			cx.observe(&lesson, |frame, _, cx| { frame.changes.lesson += 1; cx.notify(); }),
			cx.observe(&files, |frame, _, cx| { frame.changes.files += 1; cx.notify(); }),
			cx.observe(&file_tree, |_, _, cx| cx.notify()),
			cx.observe(&deadlines, |frame, _, cx| { frame.changes.deadlines += 1; cx.notify(); }),
			cx.observe(&deadline_detail, |frame, _, cx| { frame.changes.deadline_detail += 1; cx.notify(); }),
			cx.observe(&settings, |frame, _, cx| { frame.changes.settings += 1; cx.notify(); }),
		];
		let _bar_subs = bar.as_ref().map_or_else(Vec::new, |bar| Self::watch_bar(bar, cx));
		let mut history = History::new();
		history.push(Place::Home);
		let mut frame = Frame {
			app,
			feed,
			place: Swap::new(Place::Home),
			history,
			now: clock::now_ms(),
			activity: ActivityState::default(),
			activity_changed: None,
			nav_out: false,
			watched: Vec::new(),
			rows_added: 0,
			last_space: None,
			lesson_space_hint: None,
			lesson_initial_prompt: None,
			window: window.window_handle(),
			focus: cx.focus_handle(),
			field_waits: true,
			shortcuts: None,
			search: None,
			ask: None,
			whats_new: None,
			appearance: AppearanceSettingsRecord::default(),
			notices: NoticeStack::default(),
			_reopen: Task::ready(()),
			said: None,
			_said: Task::ready(()),
			models: Models::default(),
			changes: Changes::default(),
			home,
			progress,
			lesson,
			files,
			file_tree,
			deadlines,
			deadline_detail,
			settings,
			bar,
			_bar_subs,
			_feed,
			_pages,
			_clock: Task::ready(()),
			_boot: Task::ready(()),
			_watching: Task::ready(()),
			_starting: Task::ready(()),
			_activity_events: Task::ready(()),
			_telling: Task::ready(()),
			_opened: Task::ready(()),
			_activation,
			view_state,
			_bounds: None,
			_save_state: Task::ready(()),
			magnifier: magnifier::UNMAGNIFIED,
			page_bounds: Rc::new(Cell::new(Bounds::default())),
			audio,
			startup_due: false,
			_settled: Task::ready(()),
		};
		frame._bounds = frame.watch_window_state(window, cx);
		if (frame.view_state.state().text_size - crate::view_state::DEFAULT_TEXT_SIZE).abs() > 0.001 {
			frame.apply_appearance(AppearanceSettingsRecord::default(), cx);
		}
		frame.tick(cx);
		frame
	}

	/// Draws again when the feed changes. A page in a space that is no longer open goes Home, and
	/// a failed tick save surfaces as a notice at the window's foot.
	fn watch(feed: &Entity<Feed>, cx: &mut Context<Self>) -> Subscription {
		cx.observe(feed, |frame, feed, cx| {
			frame.changes.feed += 1;
			let (sounds, teacher_ready) = {
				let data = feed.read(cx).data();
				(data.sounds, data.teacher.ready().is_some())
			};
			frame.sync_sound_settings(sounds);
			if frame.startup_due && teacher_ready {
				frame.startup_due = false;
				frame.play_startup();
			}
			if let Some((space_color, words)) = feed.update(cx, |feed, _| feed.take_tick_failure()) {
				frame.notify_notice(NoticeSpec { space_color, words, error: true, undo: None }, cx);
			}
			if frame.gone(frame.place.shown(), cx) {
				frame.go(Place::Home, cx);
			}
			frame.tick(cx);
			cx.notify();
		})
	}

	/// Moves the time on, and sets the clock for the next change of any words the pages count.
	fn tick(&mut self, cx: &mut Context<Self>) {
		self.now = clock::now_ms();
		let dues: Vec<i64> = self.feed.read(cx).data().deadlines.ready().map(|deadlines| deadlines.open.iter().filter_map(|deadline| deadline.due_ms).collect()).unwrap_or_default();
		// The next change is always after now, so the wait is at least 1 ms.
		let wait = Duration::from_millis(u64::try_from(next_wake(&dues, self.now) - self.now).unwrap_or(1));
		self._clock = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(wait).await;
			// The frame is gone only once its window has closed, and then nothing is left to draw.
			frame
				.update(cx, |frame, cx| {
					frame.tick(cx);
					cx.notify();
				})
				.unwrap_or_default();
		});
	}

	pub(crate) fn feed(&self) -> &Entity<Feed> {
		&self.feed
	}

	pub(crate) fn home(&self) -> &Entity<HomePage> {
		&self.home
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn progress(&self) -> &Entity<ProgressPage> {
		&self.progress
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonPage> {
		&self.lesson
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn files(&self) -> &Entity<FilesPage> {
		&self.files
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn file_tree(&self) -> &Entity<FileTreeDrawerPage> {
		&self.file_tree
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn deadlines(&self) -> &Entity<DeadlinesPage> {
		&self.deadlines
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn deadline_detail(&self) -> &Entity<DeadlineDetailPage> {
		&self.deadline_detail
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn settings(&self) -> &Entity<SettingsPage> {
		&self.settings
	}

	/// Applies saved appearance choices alongside the current `view_state.text_size` to Quiet's look.
	pub(crate) fn apply_appearance(&mut self, appearance: AppearanceSettingsRecord, cx: &mut Context<Self>) {
		self.appearance = appearance;
		let spec = self.appearance.to_spec(self.view_state.state().text_size);
		crate::look::apply_appearance(&spec, cx);
		cx.notify();
	}

	/// Persists a new text size rung in `view_state` and re-derives Quiet's look live.
	pub(crate) fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
		self.view_state.set_text_size(size);
		let spec = self.appearance.to_spec(self.view_state.state().text_size);
		crate::look::apply_appearance(&spec, cx);
		self.changes.settings += 1;
		cx.notify();
	}

	/// Opens the "What's new" dialog for entries since `since`, or this version's release notes.
	pub(crate) fn show_whats_new(&mut self, since: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
		let entries = match since {
			Some(s) => entries_since(&s, gs_base::config::VERSION),
			None => release_notes_for(gs_base::config::VERSION),
		};
		if !entries.is_empty() {
			self.open_whats_new_entries(entries, window, cx);
		}
	}

	fn open_whats_new_entries(&mut self, entries: Vec<crate::kit::whats_new::ChangelogEntryRecord>, window: &mut Window, cx: &mut Context<Self>) {
		if self.whats_new.as_ref().is_some_and(|m| m.open.as_ref().is_some_and(|o| !o.closing())) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.whats_new = Some(WhatsNewModal { open: Some(Open::new(back_to, window, cx)), entries });
		cx.notify();
	}

	/// Toggles the global Quick File Tree drawer (`⌘B` or head File Tree icon).
	pub(crate) fn toggle_file_tree(&mut self, cx: &mut Context<Self>) {
		let fallback = self.feed.read(cx).data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| !s.closed).map(|s| s.id.clone()));
		let default_space = self.active_space(cx).or(fallback);
		self.file_tree.update(cx, |drawer, cx| drawer.toggle(default_space, cx));
		cx.notify();
	}

	fn watch_bar(bar: &Entity<LessonBar>, cx: &mut Context<Self>) -> Vec<Subscription> {
		vec![
			cx.observe(bar, |_, _, cx| cx.notify()),
			cx.subscribe(bar, |frame, _, notice: &LessonBarNotice, cx| {
				frame.notify_notice(NoticeSpec { space_color: None, words: notice.words.clone(), error: notice.error, undo: None }, cx);
			}),
		]
	}

	pub(crate) fn bar(&self) -> Option<&Entity<LessonBar>> {
		self.bar.as_ref()
	}

	pub(crate) fn set_lesson_topic(&mut self, topic: &str, cx: &mut Context<Self>) {
		if let Some(bar) = &self.bar {
			bar.update(cx, |bar, _| bar.set_topic(topic));
		}
	}

	pub(crate) fn sync_lesson_plugin_context(&mut self, context: gs_json::Json, cx: &mut Context<Self>) {
		if let Some(bar) = &self.bar {
			bar.update(cx, |bar, cx| bar.set_lesson_context(context, cx));
		}
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_bar(&mut self, bar: Entity<LessonBar>, cx: &mut Context<Self>) {
		self._bar_subs = Self::watch_bar(&bar, cx);
		self.bar = Some(bar);
		cx.notify();
	}

	pub(crate) fn last_space(&self) -> Option<&SharedString> {
		self.last_space.as_ref()
	}

	pub(crate) fn place(&self) -> Place {
		self.place.shown().clone()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn activity(&self) -> ActivityState {
		self.activity
	}

	/// Gives the frame's own keys the keys, as Esc in a field does: where a Tab from the top starts.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn take_keys(&self, window: &mut Window, cx: &mut App) {
		window.focus(&self.focus, cx);
	}

	/// Slides the navigation in over a narrow page, or away.
	pub(crate) fn slide_nav(&mut self, out: bool, cx: &mut Context<Self>) {
		self.nav_out = out;
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn view_state(&self) -> &ViewState {
		self.view_state.state()
	}

	/// Switches Activity's Follow on or off and saves it to the view-state file.
	pub(crate) fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
		self.view_state.set_follow(on);
		cx.notify();
	}

	/// Persists a resizable pane's dragged width in `view_state`.
	pub(crate) fn set_pane_width(&mut self, key: impl Into<String>, width: f32, cx: &mut Context<Self>) {
		self.view_state.set_pane_width(key, width);
		self.changes.lesson += 1;
		self.changes.files += 1;
		cx.notify();
	}

	/// Toggles one day group's fold on `space`'s Progress page and saves it to the view-state file.
	pub(crate) fn toggle_progress_fold(&mut self, space: &str, group: &str, cx: &mut Context<Self>) {
		let key = progress_fold_key(space, group);
		let was_open = self.models.progress_group_open(group).or_else(|| self.view_state.state().fold(&key)).unwrap_or(true);
		self.view_state.set_fold(key, !was_open);
		self.changes.progress += 1;
		cx.notify();
	}

	/// Reads the saved unsent draft for lesson `chat_id`, if any.
	pub(crate) fn lesson_draft(&self, chat_id: &str) -> Option<crate::view_state::LessonDraft> {
		self.view_state.state().drafts.get(chat_id).cloned()
	}

	/// Saves or prunes the unsent draft for lesson `chat_id` in `view-state.json`.
	pub(crate) fn save_lesson_draft(&mut self, chat_id: String, draft: crate::view_state::LessonDraft) {
		self.view_state.set_draft(chat_id, draft);
	}
}

/// "Mark done", or with `done` false "Undo", from any page: the feed saves it, with the moment its
/// move starts from.
pub(crate) fn mark_done(frame: &Entity<Frame>, id: &SharedString, done: bool, cx: &mut App) {
	let feed = frame.read(cx).feed().clone();
	let accepted = feed.update(cx, |feed, cx| feed.set_done(id, done, cx));
	if done && accepted {
		frame.update(cx, |frame, _| frame.play_done());
	}
}

/// A click handler that takes the window to `place`.
pub(crate) fn go_to(frame: &Entity<Frame>, place: Place, window: &Window) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| frame.go(place.clone(), cx))
}

/// A click handler that makes `change` to the frame.
pub(crate) fn act(frame: &Entity<Frame>, window: &Window, change: fn(&mut Frame, &mut Context<Frame>)) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| change(frame, cx))
}

impl Render for Frame {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let frame = cx.entity();
		let spaces: Vec<Space> = self.feed.read(cx).data().spaces.ready().into_iter().flatten().filter(|space| !space.closed).cloned().collect();
		let head = self.head(&spaces, cx);
		let (page, drawn) = self.page_area(&frame, window, cx);
		if self.field_waits && drawn == Place::Home {
			self.field_waits = false;
			focus_field(&self.home, self.window, cx);
		}
		let teacher = self.feed.read(cx).data().teacher_name();
		let lesson_modal = lesson_dialog(&frame, &self.lesson, &spaces, &teacher, window, cx);
		let files_modal = files_confirm_dialog(&self.files, window, cx);
		let drawer_modal = drawer_confirm_dialog(&self.file_tree, window, cx);
		let mut dl_tab_dialog = self.deadlines.read(cx).dialog.clone();
		let deadlines_modal = deadline_dialog_overlay(&mut dl_tab_dialog, window, cx);
		if dl_tab_dialog.is_none() && self.deadlines.read(cx).dialog.is_some() {
			self.deadlines.update(cx, |p, _| p.dialog = None);
		}
		let mut dl_detail_dialog = self.deadline_detail.read(cx).dialog.clone();
		let deadline_detail_modal = deadline_dialog_overlay(&mut dl_detail_dialog, window, cx);
		if dl_detail_dialog.is_none() && self.deadline_detail.read(cx).dialog.is_some() {
			self.deadline_detail.update(cx, |p, _| p.dialog = None);
		}
		let (activity, activity_changed, nav_out, watched) = (self.activity, self.activity_changed, self.nav_out, self.watched.clone());
		let new_learner = self.feed.read(cx).data().spaces.ready().is_some() && spaces.is_empty();
		let doing = self.lesson.read(cx).doing();
		let follow = self.view_state.state().follow;
		let activity_width = self.view_state.state().pane_width("activity", 260., 560.);
		let file_tree_width = self.view_state.state().pane_width(DRAWER_WIDTH_KEY, DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
		let parts = FrameParts {
			frame: frame.clone(),
			place: self.place.shown().clone(),
			spaces,
			new_learner,
			head,
			page,
			teacher,
			doing,
			activity,
			activity_changed,
			watched,
			follow,
			activity_width,
			nav_out,
			magnifier_zoom: self.magnifier.zoom,
			page_bounds: self.page_bounds.clone(),
			sounds_on: self.audio.sounds_on(),
			noise_playing: self.audio.noise_playing(),
			file_tree: self.file_tree.clone(),
			file_tree_width,
		};
		let frame_wn = frame.clone();
		let whats_new_modal = whats_new_overlay(
			&mut self.whats_new,
			move |window, cx| {
				frame_wn.update(cx, |frame, cx| {
					if let Some(modal) = &mut frame.whats_new
						&& let Some(open) = &mut modal.open
					{
						open.close(window, cx);
					}
					cx.notify();
				});
			},
			window,
			cx,
		);
		let (said, notices, shortcuts, search, ask) = (self.said_drawn(window, cx), self.notices_drawn(window, cx), self.shortcuts_drawn(window, cx), self.search_drawn(window, cx), self.ask_drawn(window, cx));
		Frame::answering(div().size_full().track_focus(&self.focus), cx)
			.child(quiet::frame(parts, window, cx))
			.children(said)
			.children(notices)
			.children(shortcuts)
			.children(search)
			.children(ask)
			.children(lesson_modal)
			.children(files_modal)
			.children(drawer_modal)
			.children(deadlines_modal)
			.children(deadline_detail_modal)
			.children(whats_new_modal)
	}
}
