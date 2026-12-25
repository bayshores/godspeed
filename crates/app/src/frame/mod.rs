//! The window's root: the look's frame around the page of the place you are at. The frame holds
//! the data folder's feed, where the window is and has been, the lesson page and the time the
//! pages count from, which `day_clock` moves on. `moves` takes the window between places,
//! `history` goes back and forward, `pages` builds each place's page and head, `activity` keeps
//! what the teacher's sheet lists, and `keys` answers the keys of the app's one list.

mod activity;
mod appearance;
mod check_offer;
mod corner;
mod corner_spot;
mod day_clock;
mod first_run;
mod follow;
mod history;
mod ideas;
pub(crate) mod kept_files;
mod keys;
mod lesson_workspace;
mod magnify;
mod menu_row;
mod moves;
mod new_space;
mod one_window;
mod pages;
mod saved;
mod service_notices;
mod sidebar;
mod popups;
mod sound;
mod space_color;
mod sync_modal;
pub(crate) mod window;

pub(crate) use keys::in_text_field;
pub(crate) use one_window::{fill_space, say_if_refused};
pub(crate) use saved::keep_later;
pub(crate) use sidebar::PeekAt;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{History, apply_system_reduce_motion};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, ClickEvent, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Task, Window, div};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_services::app::agent_health::recheck_failing;

use self::activity::ActivityLive;
use self::corner::CornerState;
use self::first_run::FirstRunState;
use self::follow::FollowEngine;
use self::pages::{Changes, Models};
use self::popups::AskModal;
use self::service_notices::ServiceNotices;
use self::sync_modal::SyncState;
use crate::bridge;
use crate::derive::space_page::Large;
use crate::derive::time_left::nearest_days;
use crate::kit::dialog::Open;
use crate::kit::notice::{NoticeSpec, NoticeStack};
use crate::kit::whats_new::WhatsNewModal;
use crate::kit::{popup, teacher_sheet};
use crate::lesson_bar::{LessonBar, LessonBarNotice};
use crate::look::compose::{BarPage, FrameParts};
use crate::look::quiet;
use crate::magnifier::{self, Camera};
use crate::motion::travel::PlaceSlot;
use crate::pages::activity::{ActivityRow, TeacherSheetModel};
use crate::pages::{Place, SpacePage};
use crate::pages::ask::{AskPage, new_chat_space};
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::files::FilesPage;
use crate::pages::graph::GraphPage;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::progress::ProgressPage;
use crate::pages::settings::SettingsPage;
use crate::pages::space_dialog::SpaceDialogState;
use crate::pages::space_files::SpaceFileTools;
use crate::records::feed::Feed;
#[cfg(all(test, target_os = "macos"))]
use crate::records::feed::Snapshot;
use crate::records::lesson_start::{FirstLine, LessonStartState};
use crate::records::settings_page::{AppearanceSettingsRecord, read_boot_launch};
use crate::records::spaces::open_refs;
use crate::sound::Audio;
use crate::updater::UpdaterHandle;
use crate::view_state::ViewStateStore;

pub(crate) struct Frame {
	/// The services; none in a test's fixed frame, which reads nothing and tells them nothing.
	app: Option<Arc<gs_services::App>>,
	feed: Entity<Feed>,
	/// Where the learner is, with the 420 ms directional page travel while changing places.
	place: PlaceSlot,
	/// The places visited, for Back and Forward.
	history: History<Place>,
	/// The time the pages count from, moved on by the clock whenever some words on screen change.
	now: i64,
	clock: day_clock::DayClock,
	/// Live lesson work and job rows listed in the teacher's sheet, each with its monotonic row number.
	watched: Vec<(u64, ActivityRow)>,
	/// How many rows the teacher's sheet has been given.
	rows_added: u64,
	/// What the teacher's sheet listed when last open, kept while it leaves so a press's own
	/// change does not show in its fade.
	teacher_sheet_kept: Option<TeacherSheetModel>,
	/// The space whose page was open last.
	last_space: Option<SharedString>,
	/// The place open right before entering Graph, so closing Graph returns directly to an open lesson.
	graph_return_place: Option<Place>,
	/// The space of the lesson currently opening, before its record load finishes.
	lesson_space_hint: Option<SharedString>,
	/// Tracks `(chat_id, ws_key, had_active_plan)` so plan auto-reveal fires on inactive -> active
	/// transitions and on moving an open planned chat across workspaces, and `End plan` switches
	/// cleanly from its tab back to `File` or `Deadlines`.
	lesson_plan_active: (Option<SharedString>, Option<SharedString>, bool),
	/// Set by `go_new_chat` so `arrive()` does not schedule a deferred `frame.focus` that steals
	/// focus away from the overview composer.
	skip_arrive_focus: bool,
	/// First line owed by a newly created lesson so opening it starts Turn 1 immediately.
	lesson_first_line: Option<FirstLine>,
	/// Draft attachments added on Study that ride with the first message of a newly created session.
	lesson_initial_drafts: Vec<crate::writing::attachments::DraftAttachment>,
	/// The window the frame fills, which a page's field is focused in.
	window: AnyWindowHandle,
	/// Takes the keys on a page with no field of its own, so the keys of the list reach the frame
	/// there.
	focus: FocusHandle,
	/// The shortcuts list, while it is open or leaving.
	shortcuts: Option<Open>,
	/// The space's sidebar: over the page, opened by its key in a window too narrow to hold it
	/// beside the page or peeking while the pointer rests at the window's left edge, and its width
	/// on a glide.
	sidebar_state: sidebar::State,
	/// The About godspeed card, while open or leaving.
	about: Option<Open>,
	/// The "Ask first" dialog for closing or deleting a space, while open or leaving.
	ask: Option<AskModal>,
	/// Global Sync files dialog state.
	sync: SyncState,
	/// The Edit space dialog, while open or leaving.
	space_dialog: Option<Entity<SpaceDialogState>>,
	_space_dialog_sub: Option<Subscription>,
	/// The "What's new" release notes dialog, while open or leaving.
	whats_new: Option<WhatsNewModal>,
	/// The color part for a space's own color, while open or leaving.
	space_color: Option<space_color::SpaceColorPart>,
	/// A space color's saves, kept past the part closing so a late refusal is still shown.
	space_color_saves: bridge::SaveLine<space_color::SpaceColorSave>,
	/// Active appearance choices combined with `view_state.text_size` to derive Quiet's live look.
	appearance: AppearanceSettingsRecord,
	background: appearance::BackgroundState,
	/// Notices stacked at the window's foot.
	notices: NoticeStack,
	/// The notices about what the services did or could not do.
	service_notices: ServiceNotices,
	/// The corner card and what its keys do (`corner_spot.rs`, `corner.rs`).
	corner: CornerState,
	/// First-run onboarding, retired old-setup notice, and auto-updater UI state.
	first_run: FirstRunState,
	/// What the teacher's sheet and key read: the services' activity, the asks that did not go
	/// through, the replied chats and the ready lessons.
	activity_live: ActivityLive,
	/// Follow engine, visit tour queue, Follow slip state, and full-border lit targets.
	follow: FollowEngine,
	/// Single in-flight guard and last failure message for starting any lesson.
	lesson_start: LessonStartState,
	/// A reopen save started from a Close space notice's Undo key.
	_reopen: Task<()>,
	/// The "+" key's new space being made.
	_add_space: Task<()>,
	/// A new space is being made, so a second press or a second read makes no other.
	adding_space: bool,
	/// The space the last "Closed <name>." notice is about, and that notice: a close heard twice,
	/// as one made here and seen in a read of the spaces, is said once.
	closed_said: Option<(SharedString, u64)>,
	/// The last new space could not be made: the "+" page says so with Try again.
	pub(crate) add_space_failed: bool,
	/// The space the "+" key made, until the window next arrives anywhere: arriving at it puts
	/// the keys in its Ask box.
	new_space: Option<SharedString>,
	/// A newly created or reopened space waiting for `Feed` to list it open before navigating, so
	/// its tab is in the bar as the window arrives.
	pending_space: Option<SharedString>,
	/// The read of the spaces that must land before the shown page's space counts as gone: the
	/// window reached it while the list did not have it open, as when the teacher works in a space
	/// it made a moment ago.
	unlisted: Option<u64>,
	/// The pages' models, kept between frames, and how many times the feed and each page have
	/// changed, which a kept model is checked against.
	models: Models,
	changes: Changes,
	progress: Entity<ProgressPage>,
	lesson: Entity<LessonPage>,
	ask_page: Entity<AskPage>,
	files: Entity<FilesPage>,
	file_tools: Entity<SpaceFileTools>,
	mock: Entity<MockPage>,
	deadline_detail: Entity<DeadlineDetailPage>,
	graph: Entity<GraphPage>,
	settings: Entity<SettingsPage>,
	/// The lesson's plugins and demo, from the services; none in a fixed frame.
	bar: Option<Entity<LessonBar>>,
	_bar_subs: Vec<Subscription>,
	_feed: Subscription,
	_pages: Vec<Subscription>,
	_boot: Task<()>,
	/// The save of the active space, newest first: a newer one replaces it.
	_active_space_save: Task<()>,
	_watching: Task<()>,
	/// In-flight lesson creation or deadline/files start task.
	_starting: Task<()>,
	/// The listener for live jobs and lesson work, which the teacher's sheet and key show.
	_activity_events: Task<()>,
	/// The window's place as last told to the services, each telling after the one before.
	_telling: Task<()>,
	_activation: Subscription,
	held_keys: keys::HeldKeys,
	/// Remembered window and view state in `<data>/view-state.json` (in-memory in hidden runs and tests).
	view_state: ViewStateStore,
	_bounds: Option<Subscription>,
	_save_state: Task<()>,
	/// The save that typed words wait for.
	draft_save: Option<Task<()>>,
	/// Transient page magnifier camera (resets when leaving a page and on restart).
	magnifier: Camera,
	/// Window-space bounds of the page area from the latest prepaint, for pinch and scroll gestures.
	page_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// Sound effects and procedural brown Noise controller (silent in hidden runs and tests).
	audio: Audio,
	/// Plays the startup cue once the first async settings read lands in `Feed`.
	startup_due: bool,
	/// A window that just opened waits on the "+" page, drawn blank, until the launch settings
	/// (`booted`) and the spaces are read, then goes to its first place: see `Frame::land`.
	opening: bool,
	/// What a menu item or a key asked for meanwhile, for `Frame::open_first`.
	asked_first: Option<keys::FirstAsk>,
	pub(crate) booted: bool,
	/// Teacher reply settlement listener for the done sound.
	_settled: Task<()>,
	/// The menu row above the top bar on Windows and Linux.
	menu_row: menu_row::MenuRow,
}

impl Frame {
	/// Opens with the services' data and `view_state`, in the space it was last in.
	pub(crate) fn launch(
		app: Arc<gs_services::App>,
		view_state: ViewStateStore,
		live_shown: bool,
		updater: Option<UpdaterHandle>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let bar = cx.new(|cx| LessonBar::new(app.clone(), "", live_shown, cx));
		let settled = bridge::on_event(&app.events, &[EventKind::TurnSettled], cx, |frame: &mut Frame, _, cx| frame.turn_settled(cx));
		let audio = if live_shown { Audio::live() } else { Audio::silent() };
		let mut frame = Frame::holding(Some(app.clone()), feed, Some(bar), view_state, audio, window, cx);
		frame.startup_due = live_shown;
		frame.opening = true;
		frame.first_run.allow_onboarding = live_shown;
		if let Some(updater) = updater {
			frame.attach_updater(updater, cx);
		}
		frame._settled = settled;
		frame._activity_events = frame.watch_activity_events(app.clone(), cx);
		frame.watch_check_offers(&app, cx);
		frame.watch_service_notices(&app, cx);
		// After this frame listens itself: taking them ends the listener of the closed window.
		frame.take_kept_files(cx);
		frame._boot = bridge::read(cx, "boot-launch", move || read_boot_launch(&app), Frame::finish_boot);
		frame.tell(cx);
		frame
	}

	/// Opens with the services' data and an in-memory view state, for tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn new(app: Arc<gs_services::App>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		Frame::launch(app, ViewStateStore::in_memory(), false, None, window, cx)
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

	/// The window came to the front or left it. The Mac's Reduce motion switch is read again, so
	/// turning it on in System Settings counts on return. The time catches up, since the clock stood
	/// still while the Mac slept. An agent that could not run is checked again, since the learner may
	/// have put it right in the browser.
	fn window_switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.menu_row.window_switched();
		apply_system_reduce_motion(cx);
		self.catch_up(cx);
		if window.is_window_active() {
			self.restart_notices(cx);
			self.app.as_ref().inspect(|app| recheck_failing(app));
		}
		cx.notify();
	}

	fn holding(app: Option<Arc<gs_services::App>>, feed: Entity<Feed>, bar: Option<Entity<LessonBar>>, view_state: ViewStateStore, mut audio: Audio, window: &mut Window, cx: &mut Context<Self>) -> Self {
		audio.sync_settings(feed.read(cx).data().sounds);
		let _feed = Frame::watch(&feed, cx);
		let _activation = cx.observe_window_activation(window, Frame::window_switched);
		let this = cx.weak_entity();
		let progress = cx.new(|cx| ProgressPage::new(this.clone(), app.clone(), window, cx));
		let lesson = cx.new(|cx| LessonPage::new(this.clone(), feed.clone(), app.clone(), window, cx));
		let ask_page = cx.new(|cx| AskPage::new(this.clone(), feed.clone(), app.clone(), window, cx));
		let files = cx.new(|_| FilesPage::new(this.clone(), app.clone()));
		let file_tools = cx.new(|cx| SpaceFileTools::new(this.clone(), app.clone(), window, cx));
		let mock = cx.new(|cx| MockPage::new(this.clone(), app.clone(), window, cx));
		let deadline_detail = cx.new(|cx| DeadlineDetailPage::new(this.clone(), app.clone(), cx));
		let graph = cx.new(|cx| GraphPage::new(this.clone(), app.clone(), window, cx));
		let settings = cx.new(|cx| SettingsPage::new(this, app.clone(), window, cx));
		let _bar_subs = bar.as_ref().map_or_else(Vec::new, |bar| Self::watch_bar(bar, cx));
		let now = clock::now_ms();
		let mut frame = Frame {
			app,
			feed,
			place: PlaceSlot::new(Place::NewSpace),
			history: History::new(),
			now,
			clock: day_clock::DayClock::at(now),
			watched: Vec::new(),
			rows_added: 0,
			teacher_sheet_kept: None,
			last_space: None,
			graph_return_place: None,
			lesson_space_hint: None,
			lesson_plan_active: (None, None, false),
			skip_arrive_focus: false,
			lesson_first_line: None,
			lesson_initial_drafts: Vec::new(),
			window: window.window_handle(),
			focus: cx.focus_handle(),
			shortcuts: None,
			about: None,
			ask: None,
			sync: SyncState::default(),
			space_dialog: None,
			_space_dialog_sub: None,
			whats_new: None,
			space_color: None,
			space_color_saves: bridge::SaveLine::default(),
			appearance: AppearanceSettingsRecord::default(),
			background: appearance::BackgroundState::default(),
			notices: NoticeStack::default(),
			service_notices: ServiceNotices::default(),
			corner: CornerState::default(),
			first_run: FirstRunState::default(),
			activity_live: ActivityLive::default(),
			follow: FollowEngine::new(cx),
			lesson_start: LessonStartState::default(),
			_reopen: Task::ready(()),
			_add_space: Task::ready(()),
			adding_space: false,
			closed_said: None,
			add_space_failed: false,
			new_space: None,
			pending_space: None,
			unlisted: None,
			sidebar_state: sidebar::State::default(),
			models: Models::default(),
			changes: Changes::default(),
			progress,
			lesson,
			ask_page,
			files,
			file_tools,
			mock,
			deadline_detail,
			graph,
			settings,
			bar,
			_bar_subs,
			_feed,
			_pages: Vec::new(),
			_boot: Task::ready(()),
			_active_space_save: Task::ready(()),
			_watching: Task::ready(()),
			_starting: Task::ready(()),
			_activity_events: Task::ready(()),
			_telling: Task::ready(()),
			_activation,
			held_keys: keys::HeldKeys::new(window, cx),
			view_state,
			_bounds: None,
			_save_state: Task::ready(()),
			draft_save: None,
			magnifier: magnifier::UNMAGNIFIED,
			page_bounds: Rc::new(Cell::new(Bounds::default())),
			audio,
			startup_due: false,
			opening: false,
			asked_first: None,
			booted: false,
			_settled: Task::ready(()),
			menu_row: menu_row::MenuRow::default(),
		};
		frame.finish_holding(window, cx);
		frame
	}

	fn finish_holding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.history.push(Place::NewSpace);
		self._pages = self.observe_pages(cx);
		self._bounds = self.watch_window_state(window, cx);
		self.restore_instructions(cx);
		window.focus(&self.focus, cx);
		if (self.view_state.state().text_size - crate::view_state::DEFAULT_TEXT_SIZE).abs() > 0.001 {
			self.apply_appearance(AppearanceSettingsRecord::default(), cx);
		}
		self.tick(cx);
	}

	/// Draws again when the feed changes. A window that just opened goes to its first place, and a
	/// tick, model or effort that was not saved surfaces as a notice at the window's foot.
	fn watch(feed: &Entity<Feed>, cx: &mut Context<Self>) -> Subscription {
		cx.observe(feed, |frame, feed, cx| {
			let prev = frame.changes.feed;
			let versions = feed.read(cx).versions();
			frame.changes.feed = versions;
			let (sounds, teacher_ready) = {
				let data = feed.read(cx).data();
				(data.sounds, data.teacher.ready().is_some())
			};
			frame.sync_sound_settings(sounds);
			frame.tell_held(cx);
			if frame.startup_due && teacher_ready {
				frame.startup_due = false;
				frame.play_startup();
			}
			if let Some((space_color, words)) = feed.update(cx, |feed, _| feed.take_tick_failure()) {
				frame.notify_notice(NoticeSpec { space_color, words, error: true, key: None }, cx);
			}
			if let Some(words) = feed.update(cx, |feed, _| feed.take_pick_failure()) {
				frame.notify_notice(NoticeSpec { space_color: None, words, error: true, key: None }, cx);
			}
			if let Some(pending) = frame.pending_space.clone()
				&& frame.space_page_ready(&pending, cx)
			{
				frame.pending_space = None;
				frame.open_space(&pending, cx);
			}
			frame.land(cx);
			// A page of a space that closed, or the "+" page once a space is open again, goes to
			// the start place.
			if frame.shown_gone(cx) {
				frame.say_shown_space_closed(cx);
				frame.go_start(cx);
			} else if !frame.opening && *frame.place.shown() == Place::NewSpace && frame.start_place(cx) != Place::NewSpace {
				frame.go_start(cx);
			}
			if !frame.opening && *frame.place.shown() == Place::NewSpace {
				frame.make_space_if_none(cx);
			}
			if !frame.in_graph() {
				let space = frame.ambient_sky_space(cx);
				frame.sync_ambient_sky(space, cx);
			}
			if versions.progress != prev.progress {
				frame.close_gone_file(cx);
				frame.read_open_file_again(cx);
			}
			if versions.deadlines != prev.deadlines {
				frame.tick(cx);
			}
			if versions.spaces != prev.spaces
				&& let Some(bar) = &frame.bar
			{
				bar.update(cx, |bar, cx| bar.read_space_names(&feed, cx));
			}
			cx.notify();
		})
	}

	/// A program outside the window can have changed the file open in the space on show.
	fn read_open_file_again(&self, cx: &mut Context<Self>) {
		let Some(space) = self.shown_space(cx) else { return };
		if let Some(open) = self.view_state.state().open_right_file(&space) {
			self.files.update(cx, |files, cx| files.read_again(&space, &open.file_id, cx));
		}
	}

	pub(crate) fn feed(&self) -> &Entity<Feed> {
		&self.feed
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn progress(&self) -> &Entity<ProgressPage> {
		&self.progress
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonPage> {
		&self.lesson
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn ask_page(&self) -> &Entity<AskPage> {
		&self.ask_page
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn files(&self) -> &Entity<FilesPage> {
		&self.files
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn mock(&self) -> &Entity<MockPage> {
		&self.mock
	}

	pub(crate) fn lesson_start_state(&self) -> &LessonStartState {
		&self.lesson_start
	}

	pub(crate) fn deadline_detail(&self) -> &Entity<DeadlineDetailPage> {
		&self.deadline_detail
	}

	pub(crate) fn settings(&self) -> &Entity<SettingsPage> {
		&self.settings
	}

	fn watch_bar(bar: &Entity<LessonBar>, cx: &mut Context<Self>) -> Vec<Subscription> {
		vec![
			cx.observe(bar, |_, _, cx| cx.notify()),
			cx.subscribe(bar, |frame, _, notice: &LessonBarNotice, cx| {
				frame.notify_notice(NoticeSpec { space_color: None, words: notice.words.clone(), error: notice.error, key: None }, cx);
			}),
		]
	}

	pub(crate) fn bar(&self) -> Option<&Entity<LessonBar>> {
		self.bar.as_ref()
	}

	pub(crate) fn set_lesson_topic(&mut self, topic: &str, cx: &mut Context<Self>) {
		if let Some(bar) = &self.bar {
			bar.update(cx, |bar, cx| bar.set_topic(topic, cx));
		}
	}

	pub(crate) fn sync_lesson_plugin_context(&mut self, context: gs_json::Json, cx: &mut Context<Self>) {
		if let Some(bar) = &self.bar {
			bar.update(cx, |bar, cx| bar.set_lesson_context(context, cx));
		}
		self.sync_lesson_plan_right_column(cx);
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

	/// The id of the open space a new chat is about: the shown page's space, or else the last
	/// space, while it is open.
	pub(crate) fn new_chat_space_id(&self, cx: &App) -> Option<String> {
		let open = open_refs(self.feed().read(cx).data());
		let default_space = self.place.shown().space().or_else(|| self.last_space());
		new_chat_space(default_space, &open).map(|space| space.id.to_string())
	}

	pub(crate) fn place(&self) -> Place {
		self.place.shown().clone()
	}

	pub(crate) fn graph(&self) -> &Entity<GraphPage> {
		&self.graph
	}

	/// Gives the frame's own keys the keys, as Esc in a field does: where a Tab from the top starts.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn take_keys(&self, window: &mut Window, cx: &mut App) {
		window.focus(&self.focus, cx);
	}

	/// Pins the frame clock at `now` and cancels timer ticks so frame-to-frame pixel checks stay deterministic.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn freeze_clock(&mut self, now: i64, cx: &mut Context<Self>) {
		self.now = now;
		self.clock.wait = None;
		cx.notify();
	}

	/// Whether `Frame::tick` currently holds an armed clock timer.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn clock_armed(&self) -> bool {
		self.clock.wait.is_some()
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
		crate::kit::glass::new_frame();
		crate::kit::lesson::figure_image::new_draw(cx);
		self.note_keys(window, cx);
		let teacher = self.feed.read(cx).data().teacher_name();
		if let Some(onboarding) = self.onboarding_drawn(&teacher, window, cx) {
			crate::kit::dialog::set_top_bar(false, false, cx);
			crate::look::follow_space(None, false, window, cx);
			self.follow_background(window, cx);
			// The Mac's menu opens these two over setup as well.
			let (shortcuts, about) = (self.shortcuts_drawn(window, cx), self.about_drawn(window, cx));
			let root = div().relative().size_full().track_focus(&self.focus);
			return Frame::answering_setup_keys(root, cx).child(quiet::window_background()).child(onboarding).children(shortcuts).children(about);
		}
		let frame = cx.entity();
		let pages::SpaceLists { all: all_spaces, open: spaces, closed: closed_spaces } = self.space_lists(cx);
		self.see_files(&spaces);
		let head = self.head(&spaces, cx);
		let bar_page = match self.place.shown() {
			Place::Space { page: crate::pages::SpacePage::Graph, .. } | Place::Graph => Some(BarPage::Graph(self.graph.clone())),
			_ => None,
		};
		let offer_folder = self.offer_folder(cx);
		let (space_color, dragging) = self.space_color_drawn(&head);
		crate::look::follow_space(space_color, dragging, window, cx);
		self.follow_background(window, cx);
		self.advance_sidebar_glide(window, cx);
		let (page, _drawn) = self.page_area(&frame, window, cx);
		let shared_sky = self.build_shared_sky(&frame, cx);
		let page_modals = self.page_modals_drawn(&frame, &all_spaces, &teacher, window, cx);
		let doing = self.teacher_doing(cx);
		let sidebar = self.sidebar_parts(&frame, window, cx);
		let teacher_sheet = if popup::is_open(teacher_sheet::SHEET, cx) {
			let model = self.teacher_sheet_model(cx);
			self.teacher_sheet_kept = Some(model.clone());
			model
		} else if popup::is_shown(teacher_sheet::SHEET, cx) {
			self.teacher_sheet_kept.clone().unwrap_or_default()
		} else {
			self.teacher_sheet_kept = None;
			TeacherSheetModel::default()
		};
		let follow_slip = self.follow_slip_model(cx);
		// The deadline the open space's page says in large words, which its tab then leaves out. The
		// page's model is read, not what it drew, so both agree from the first frame.
		let days_said = match self.place.shown().clone() {
			Place::Space { id, page: SpacePage::Progress } => self.build_progress_model(&id, &frame, cx).shown.ready().and_then(|shown| match &shown.words.large {
				Large::Deadline { nearest, .. } => Some(nearest.id.clone()),
				_ => None,
			}),
			_ => None,
		};
		let parts = FrameParts {
			frame: frame.clone(),
			feed: self.feed.clone(),
			now_ms: self.now,
			place: self.place.shown().clone(),
			text_size: self.view_state.state().text_size,
			new_files: spaces.iter().map(|space| (space.id.clone(), self.new_file_count(space))).collect(),
			space_days: self.feed.read(cx).data().deadlines.ready().map(|lists| nearest_days(&lists.open, self.now)).unwrap_or_default(),
			days_said,
			spaces,
			closed_spaces,
			head,
			page,
			shared_sky,
			teacher,
			doing,
			teacher_sheet,
			follow_slip,
			magnifier: self.magnifier,
			page_bounds: self.page_bounds.clone(),
			sounds_on: self.audio.sounds_on(),
			noise_playing: self.audio.noise_playing(),
			sidebar,
			chat_in_space: self.chat_in_space(cx),
			offer_folder,
			bar_page,
			menu_row: self.menu_row.shown,
		};
		let (notices, shortcuts, about, ask, sync_modal) = (
			self.notices_drawn(window, cx),
			self.shortcuts_drawn(window, cx),
			self.about_drawn(window, cx),
			self.ask_drawn(window, cx),
			self.render_sync_modal(window, cx),
		);
		// The list and About open over whatever dialog is open, and only a dialog opened after them
		// lies over them.
		let cards = [shortcuts, about].into_iter().flatten().collect::<Vec<_>>();
		let (under, over) = if self.cards_covered(window, cx) { (cards, Vec::new()) } else { (Vec::new(), cards) };
		Frame::answering(div().size_full().track_focus(&self.focus), self.first_run.onboarding.is_none(), cx)
			.child(quiet::frame(parts, window, cx))
			.children(notices)
			.children(under)
			.children(crate::kit::bar_sheet::recede(window, cx))
			.children(ask)
			.children(sync_modal)
			.children(page_modals)
			.children(over)
	}
}
