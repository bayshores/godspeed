//! The window's root: the look's frame around the page of the place you are at. The frame holds
//! the data folder's feed, where the window is and has been, the lesson page and the time the
//! pages count from. `moves` takes the window between places, `pages` builds each place's page and
//! head, `activity` keeps what the teacher's sheet lists, and `keys` answers the keys of the app's one list.

mod activity;
mod appearance;
mod check_offer;
mod corner;
mod corner_spot;
mod first_run;
mod follow;
mod ideas;
mod keys;
mod lesson_workspace;
mod magnify;
mod menu_row;
mod moves;
mod new_space;
mod one_window;
mod pages;
mod saved;
mod sidebar;
mod popups;
mod sound;
mod space_color;
mod sync_modal;
pub(crate) mod window;

pub(crate) use saved::keep_later;
pub(crate) use sidebar::PeekAt;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{History, apply_system_reduce_motion};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, ClickEvent, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Task, Window, div};
use gs_base::clock;
use gs_base::events::EventKind;

use self::activity::ActivityLive;
use self::corner::CornerState;
use self::first_run::FirstRunState;
use self::follow::FollowEngine;
use self::pages::{Changes, Models};
use self::popups::AskModal;
use self::sync_modal::SyncState;
use crate::bridge;
use crate::derive::space_page::Large;
use crate::derive::time_left::{nearest_days, next_wake};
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
use crate::pages::deadline_dialog_state::DeadlineDialogState;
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
	/// Live lesson work and job rows listed in the teacher's sheet, each with its monotonic row number.
	watched: Vec<(u64, ActivityRow)>,
	/// How many rows the teacher's sheet has been given.
	rows_added: u64,
	/// What the teacher's sheet listed when last open, kept while it leaves so a press's own
	/// change does not show in its fade.
	teacher_sheet_kept: Option<TeacherSheetModel>,
	/// The space whose page was open last.
	last_space: Option<SharedString>,
	/// The space of the lesson currently opening, before its record load finishes.
	lesson_space_hint: Option<SharedString>,
	/// Tracks `(chat_id, ws_key, had_active_plan)` so plan auto-reveal fires on inactive -> active
	/// transitions and on moving an open planned chat across workspaces, and `End plan` switches
	/// cleanly back to `File` or `Deadlines`.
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
	/// The space's sidebar while it lies over the page: opened by its key in a window too narrow
	/// to hold it beside the page, or peeking while the pointer rests at the window's left edge.
	sidebar_over: sidebar::Over,
	/// The sidebar's width on its way to the first width after a double-click on its edge.
	sidebar_glide: Option<sidebar::WidthGlide>,
	/// The About godspeed card, while open or leaving.
	about: Option<Open>,
	/// The "Ask first" dialog for closing or deleting a space, while open or leaving.
	ask: Option<AskModal>,
	/// Global Sync files dialog state.
	sync: SyncState,
	/// The Edit space dialog, while open or leaving.
	space_dialog: Option<Entity<SpaceDialogState>>,
	_space_dialog_sub: Option<Subscription>,
	/// The Add a deadline dialog opened from a space page, while open or leaving.
	deadline_dialog: Option<Entity<DeadlineDialogState>>,
	_deadline_dialog_sub: Option<Subscription>,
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
	_clock: Option<Task<()>>,
	_boot: Task<()>,
	/// The save of the active space, newest first: a newer one replaces it.
	_active_space_save: Task<()>,
	_watching: Task<()>,
	/// In-flight lesson creation or deadline/files start task.
	_starting: Task<()>,
	/// Native file/folder picker and copy/link work triggered from Space landing.
	one_window: one_window::OneWindowTasks,
	/// The listener for live jobs and lesson work, which the teacher's sheet and key show.
	_activity_events: Task<()>,
	/// The window's place as last told to the services, each telling after the one before.
	_telling: Task<()>,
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
	/// A window that just opened waits on the "+" page, drawn blank, until the launch settings
	/// (`booted`) and the spaces are read, then goes to its first place: see `Frame::land`.
	opening: bool,
	booted: bool,
	/// Teacher reply settlement listener for the done sound.
	_settled: Task<()>,
	/// Upkeep check event listener (`EventKind::SpaceChecked`) for the corner Undo card.
	_space_checked: Task<()>,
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
		let space_checked = bridge::on_event(&app.events, &[EventKind::SpaceChecked], cx, |frame: &mut Frame, event, cx| {
			if event.payload["failed"].truthy() {
				frame.note_failed_check(event.payload["spaceId"].str_or_empty(), cx);
			} else if let Some(check) = crate::derive::space_dialog::SpaceCheckCard::from_event(&event.payload) {
				frame.push_space_check(check, cx);
			}
		});
		let audio = if live_shown { Audio::live() } else { Audio::silent() };
		let mut frame = Frame::holding(Some(app.clone()), feed, Some(bar), view_state, audio, window, cx);
		frame.startup_due = live_shown;
		frame.opening = true;
		frame.first_run.allow_onboarding = live_shown;
		if let Some(updater) = updater {
			frame.attach_updater(updater, cx);
		}
		frame._settled = settled;
		frame._space_checked = space_checked;
		frame._activity_events = frame.watch_activity_events(app.clone(), cx);
		frame.watch_check_offers(&app, cx);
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
	/// turning it on in System Settings counts on return.
	fn window_switched(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		self.menu_row.window_switched();
		apply_system_reduce_motion(cx);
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
		let mut history = History::new();
		history.push(Place::NewSpace);
		let mut frame = Frame {
			app,
			feed,
			place: PlaceSlot::new(Place::NewSpace),
			history,
			now: clock::now_ms(),
			watched: Vec::new(),
			rows_added: 0,
			teacher_sheet_kept: None,
			last_space: None,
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
			deadline_dialog: None,
			_deadline_dialog_sub: None,
			whats_new: None,
			space_color: None,
			space_color_saves: bridge::SaveLine::default(),
			appearance: AppearanceSettingsRecord::default(),
			background: appearance::BackgroundState::default(),
			notices: NoticeStack::default(),
			corner: CornerState::default(),
			first_run: FirstRunState::default(),
			activity_live: ActivityLive::default(),
			follow: FollowEngine::default(),
			lesson_start: LessonStartState::default(),
			_reopen: Task::ready(()),
			_add_space: Task::ready(()),
			adding_space: false,
			closed_said: None,
			add_space_failed: false,
			new_space: None,
			pending_space: None,
			unlisted: None,
			sidebar_over: sidebar::Over::default(),
			sidebar_glide: None,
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
			_clock: None,
			_boot: Task::ready(()),
			_active_space_save: Task::ready(()),
			_watching: Task::ready(()),
			_starting: Task::ready(()),
			one_window: one_window::OneWindowTasks::default(),
			_activity_events: Task::ready(()),
			_telling: Task::ready(()),
			_activation,
			view_state,
			_bounds: None,
			_save_state: Task::ready(()),
			magnifier: magnifier::UNMAGNIFIED,
			page_bounds: Rc::new(Cell::new(Bounds::default())),
			audio,
			startup_due: false,
			opening: false,
			booted: false,
			_settled: Task::ready(()),
			_space_checked: Task::ready(()),
			menu_row: menu_row::MenuRow::default(),
		};
		frame.finish_holding(window, cx);
		frame
	}

	fn finish_holding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self._pages = self.observe_pages(cx);
		self._bounds = self.watch_window_state(window, cx);
		window.focus(&self.focus, cx);
		if (self.view_state.state().text_size - crate::view_state::DEFAULT_TEXT_SIZE).abs() > 0.001 {
			self.apply_appearance(AppearanceSettingsRecord::default(), cx);
		}
		self.tick(cx);
	}

	/// Draws again when the feed changes. A window that just opened goes to its first place, and a
	/// failed tick save surfaces as a notice at the window's foot.
	fn watch(feed: &Entity<Feed>, cx: &mut Context<Self>) -> Subscription {
		cx.observe(feed, |frame, feed, cx| {
			let prev_deadlines = frame.changes.feed.deadlines;
			let versions = feed.read(cx).versions();
			frame.changes.feed = versions;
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
			if let Some(pending) = frame.pending_space.clone()
				&& frame.space_page_ready(&pending, cx)
			{
				frame.pending_space = None;
				frame.go(Place::Space { id: pending, page: crate::pages::SpacePage::Progress }, cx);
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
			if versions.deadlines != prev_deadlines {
				frame.tick(cx);
			}
			cx.notify();
		})
	}

	/// Moves the time on, and sets the clock for the next change of any words the pages count.
	fn tick(&mut self, cx: &mut Context<Self>) {
		self.now = clock::now_ms();
		// A held clock never moves; waiting on it would re-arm a 1 ms timer in a tight loop.
		#[cfg(test)]
		if clock::held() {
			self._clock = None;
			return;
		}
		let dues: Vec<i64> = self.feed.read(cx).data().deadlines.ready().map(|deadlines| deadlines.open.iter().filter_map(|deadline| deadline.due_ms).collect()).unwrap_or_default();
		// The next change is always after now, so the wait is at least 1 ms.
		let wait = Duration::from_millis(u64::try_from(next_wake(&dues, self.now) - self.now).unwrap_or(1));
		self._clock = Some(cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(wait).await;
			// The frame is gone only once its window has closed, and then nothing is left to draw.
			frame
				.update(cx, |frame, cx| {
					let prev = frame.now;
					frame.tick(cx);
					if frame.now != prev {
						cx.notify();
					}
				})
				.unwrap_or_default();
		}));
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

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn settings(&self) -> &Entity<SettingsPage> {
		&self.settings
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
		self._clock = None;
		cx.notify();
	}

	/// Whether `Frame::tick` currently holds an armed clock timer.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn clock_armed(&self) -> bool {
		self._clock.is_some()
	}

	/// Opens the configured godspeed folder in the OS file manager when running with live services.
	pub(crate) fn open_godspeed_folder(&self) {
		if let Some(app) = &self.app {
			crate::os::menus::open_godspeed_folder(app.clone());
		}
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
		let teacher = self.feed.read(cx).data().teacher_name();
		if let Some(onboarding) = self.onboarding_drawn(&teacher, window, cx) {
			crate::kit::dialog::set_top_bar(false, false, cx);
			crate::look::follow_space(None, false, window, cx);
			self.follow_background(window, cx);
			return div().relative().size_full().track_focus(&self.focus).child(quiet::window_background()).child(onboarding);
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
		let (page, _drawn) = self.page_area(&frame, window, cx);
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
			right_col_open: self.right_column_open(cx),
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
		Frame::answering(div().size_full().track_focus(&self.focus), self.first_run.onboarding.is_none(), cx)
			.child(quiet::frame(parts, window, cx))
			.children(notices)
			.children(shortcuts)
			.children(about)
			.children(crate::kit::bar_sheet::recede(window, cx))
			.children(ask)
			.children(sync_modal)
			.children(page_modals)
	}
}
