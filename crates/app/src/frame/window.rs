//! The main window's options, finding it among the open windows, the parts of it that move it, and
//! restoring and saving its bounds through `view_state`.
//!
//! On launch in a shown window, the saved window opens where it was on the screen it was on. With
//! that screen gone, or none saved, it opens wholly inside the main one. Bounds that are no size at
//! all fall back to a centered default window. Resizes and moves debounce writes to disk, and
//! closing the window or quitting flushes synchronously.

use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, DisplayId, Div, Entity, MouseButton, Pixels, PlatformDisplay, Size, Subscription, TitlebarOptions, Window, WindowBounds, WindowControlArea, WindowOptions, point, px, size};

use super::Frame;
use super::pages::Models;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::view_state::{SavedWindow, WindowMode};

/// The default window size when no valid saved bounds exist.
pub(crate) const DEFAULT_SIZE: (f32, f32) = (1280., 820.);
/// The minimum window size enforced both on launch and when restoring saved bounds.
pub(crate) const MIN_SIZE: (f32, f32) = (720., 600.);
/// How long after the last window move or resize before the view-state file is written.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// The height of the strip the Mac's title bar takes at the window's top.
pub(crate) const MAC_TITLE_STRIP: f32 = 28.;
/// The shortest frame in Low Power Mode: 60 a second, as macOS itself allows then. gpui's own
/// default there is 30, which makes motion look choppy on battery; frames are drawn only while
/// something moves, so the cost is small.
const LOW_POWER_FRAME: Duration = Duration::from_micros(16_667);

/// The main window, after it was asked to come forward.
pub(crate) struct MainWindow {
	pub(crate) window: AnyWindowHandle,
	pub(crate) frame: Entity<Frame>,
	/// True when no main window was open, so this one was opened for the call.
	pub(crate) made_now: bool,
}

/// The app's main window. A plugin's window, a demo's, and the hidden one a demo is tested in are
/// open windows too. GPUI Kit wraps the frame in its own root view, so the frame is looked for
/// inside that root. A window that is being updated is not found.
pub(crate) fn main_window(cx: &App) -> Option<(AnyWindowHandle, Entity<Frame>)> {
	cx.windows().into_iter().find_map(|window| {
		let root = window.downcast::<Root>()?.read(cx).ok()?;
		Some((window, root.view().clone().downcast::<Frame>().ok()?))
	})
}

/// Brings the main window forward, out of the Dock too, or opens one with `open` when there is
/// none. Never call it from inside a window's own update (`cx.defer` runs after one), where the
/// main window is not found and a second one would open.
pub(crate) fn bring_or_open(cx: &mut App, open: impl FnOnce(&mut App) -> Option<(AnyWindowHandle, Entity<Frame>)>) -> Option<MainWindow> {
	let main = match main_window(cx) {
		Some((window, frame)) => {
			if let Err(err) = window.update(cx, |_, window, _| window.activate_window()) {
				eprintln!("[window] couldn't bring the window forward: {err}");
			}
			Some(MainWindow { window, frame, made_now: false })
		}
		None => open(cx).map(|(window, frame)| MainWindow { window, frame, made_now: true }),
	};
	cx.activate(true);
	main
}

fn min_size() -> Size<Pixels> {
	size(px(MIN_SIZE.0), px(MIN_SIZE.1))
}

/// The main window's options, on `screen` or else the main one. The look draws its own top band, with the window buttons where it
/// puts them, and moves the window itself from the band's plain parts (`drags`). So the
/// app owns the title bar's drag: left to the Mac, a click on a tab in the band's top strip moves
/// the window by however far the mouse slid while pressed.
pub(crate) fn main_window_options(screen: Option<DisplayId>, window_bounds: WindowBounds, hidden: bool) -> WindowOptions {
	// Only the Mac's windows have buttons the look places.
	#[cfg(target_os = "macos")]
	let buttons = Some(crate::look::quiet::traffic_lights());
	#[cfg(not(target_os = "macos"))]
	let buttons = None;
	WindowOptions {
		titlebar: Some(TitlebarOptions { title: Some("godspeed".into()), appears_transparent: true, traffic_light_position: buttons }),
		app_owns_titlebar_drag: true,
		window_bounds: Some(window_bounds),
		display_id: screen,
		window_min_size: Some(min_size()),
		show: !hidden,
		focus: !hidden,
		low_power_frame_interval: Some(LOW_POWER_FRAME),
		..Default::default()
	}
}

pub(crate) fn default_bounds(cx: &App) -> WindowBounds {
	WindowBounds::Windowed(Bounds::centered(None, size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)), cx))
}

/// A connected screen.
struct Screen {
	id: DisplayId,
	/// The id the screen keeps between launches.
	lasting_id: Option<String>,
	/// The part of the screen a window may stand on. On the Mac every screen's own corner is 0, 0;
	/// on Windows a screen beside the main one starts where the main one ends.
	bounds: Bounds<Pixels>,
}

/// A screen that gives no lasting id counts as the main one when the window opens again.
fn lasting_id(screen: &dyn PlatformDisplay) -> Option<String> {
	screen.uuid().ok().map(|id| id.to_string())
}

/// The connected screens, the main one first.
fn screens(cx: &App) -> Vec<Screen> {
	let main = cx.primary_display().map(|screen| screen.id());
	let mut screens: Vec<Screen> =
		cx.displays().iter().map(|screen| Screen { id: screen.id(), lasting_id: lasting_id(screen.as_ref()), bounds: screen.visible_bounds() }).collect();
	screens.sort_by_key(|screen| Some(screen.id) != main);
	screens
}

/// The screen and bounds to restore `saved` with, or `None` when the caller should fall back to
/// `default_bounds`. `screens` has the main one first.
fn resolve_bounds(saved: Option<SavedWindow>, screens: &[Screen]) -> Option<(DisplayId, WindowBounds)> {
	let saved = saved?;
	if ![saved.x, saved.y, saved.width, saved.height].into_iter().all(f32::is_finite) {
		return None;
	}
	if saved.width <= 0. || saved.height <= 0. {
		return None;
	}
	let saved_bounds = Bounds::new(point(px(saved.x), px(saved.y)), size(px(saved.width), px(saved.height)).max(&min_size()));
	let own = saved.screen.as_ref().and_then(|id| screens.iter().find(|screen| screen.lasting_id.as_ref() == Some(id)));
	let (screen, bounds) = match own {
		Some(own) if saved_bounds.intersects(&own.bounds) => (own, saved_bounds),
		_ => {
			let screen = own.or(screens.first())?;
			(screen, inside(saved_bounds, screen.bounds))
		}
	};
	let bounds = match saved.mode {
		WindowMode::Windowed => WindowBounds::Windowed(bounds),
		WindowMode::Maximized => WindowBounds::Maximized(bounds),
		WindowMode::Fullscreen => WindowBounds::Fullscreen(bounds),
	};
	Some((screen.id, bounds))
}

/// `window` moved, and made smaller where it must be, to lie wholly inside `screen`. It is never
/// smaller than the least size, which on a tiny screen reaches past the right and the bottom.
fn inside(window: Bounds<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
	let size = window.size.min(&screen.size).max(&min_size());
	let last = point(screen.right() - size.width, screen.bottom() - size.height);
	Bounds::new(window.origin.min(&last).max(&screen.origin), size)
}

/// The screen and bounds to open a shown window with: those of `saved` when it holds a window,
/// otherwise centered on the main screen at `DEFAULT_SIZE`.
pub(crate) fn initial_bounds(saved: Option<SavedWindow>, cx: &App) -> (Option<DisplayId>, WindowBounds) {
	match resolve_bounds(saved, &screens(cx)) {
		Some((screen, bounds)) => (Some(screen), bounds),
		None => (None, default_bounds(cx)),
	}
}

/// Where `window` is now, to open it there next time.
fn saved_window(window: &Window, cx: &App) -> SavedWindow {
	saved_window_of(window.window_bounds(), window.display(cx).and_then(|screen| lasting_id(screen.as_ref())))
}

/// Converts gpui's `WindowBounds` on `screen` into the serializable `SavedWindow`.
fn saved_window_of(bounds: WindowBounds, screen: Option<String>) -> SavedWindow {
	let (mode, rect) = match bounds {
		WindowBounds::Windowed(rect) => (WindowMode::Windowed, rect),
		WindowBounds::Maximized(rect) => (WindowMode::Maximized, rect),
		WindowBounds::Fullscreen(rect) => (WindowMode::Fullscreen, rect),
	};
	SavedWindow {
		mode,
		x: f32::from(rect.origin.x),
		y: f32::from(rect.origin.y),
		width: f32::from(rect.size.width),
		height: f32::from(rect.size.height),
		screen,
	}
}

/// Zoom maximizes the window, or restores it when maximized. gpui's Mac and Linux zoom already
/// toggles; its Windows zoom only maximizes.
pub(super) fn zoom(window: &mut Window) {
	#[cfg(target_os = "windows")]
	if window.is_maximized() {
		if let Err(err) = crate::os::win_window::restore(window) {
			eprintln!("[window] couldn't restore the window: {err}");
		}
		return;
	}
	window.zoom_window();
}

/// True when the OS draws the window's own title bar and buttons (Linux with server decorations).
pub(crate) fn has_server_titlebar(window: &Window) -> bool {
	cfg!(target_os = "linux") && matches!(window.window_decorations(), gpui_kit::Decorations::Server)
}

/// True where the app draws the window's minimize, maximize and close keys itself: the Mac and a
/// system title bar bring their own buttons.
pub(crate) fn draws_window_keys(window: &Window) -> bool {
	#[cfg(all(test, target_os = "macos"))]
	if WINDOW_KEYS_DRAWN.get() {
		return true;
	}
	!cfg!(target_os = "macos") && !has_server_titlebar(window)
}

/// Makes a plain part of the window move it, as a title bar does: press and drag moves it, and a
/// double click does what the system's title bar double click does. Windows reads the control
/// area; the Mac and Linux never ask for it, so a press starts the move itself.
pub(crate) fn drags(area: Div) -> Div {
	area.window_control_area(WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |event, window, cx| {
		if drag_blocked(event.modifiers) {
			cx.stop_propagation();
			return;
		}
		if event.click_count == 2 { double_click_titlebar(window) } else { begin_window_move(window) }
	})
}

/// Whether `modifiers` should keep a press on the drag band from moving the window. Shift, Alt and
/// Control block dragging everywhere; Command is allowed on the Mac (background-window drag), and
/// the Function flag is ignored so a stray Fn state never disables dragging.
fn drag_blocked(modifiers: gpui_kit::Modifiers) -> bool {
	modifiers.control || modifiers.alt || modifiers.shift || (!cfg!(target_os = "macos") && modifiers.platform)
}

#[cfg(not(test))]
fn begin_window_move(window: &mut Window) {
	window.start_window_move();
}

/// Whether a double click on the title bar zooms the window here, by godspeed itself: gpui passes it
/// to the system on the Mac and does nothing on Linux, and Windows acts on its own drag area.
fn double_click_zooms(os: &str) -> bool {
	os == "linux"
}

#[cfg(not(test))]
fn double_click_titlebar(window: &mut Window) {
	if double_click_zooms(std::env::consts::OS) {
		zoom(window);
	} else {
		window.titlebar_double_click();
	}
}

#[cfg(test)]
std::thread_local! {
	static WINDOW_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
	static TITLEBAR_DOUBLE_CLICKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, target_os = "macos"))]
std::thread_local! {
	/// Has a test on the Mac draw the window's keys, as Windows and Linux do.
	pub(crate) static WINDOW_KEYS_DRAWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn begin_window_move(_window: &mut Window) {
	WINDOW_MOVES.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
fn double_click_titlebar(_window: &mut Window) {
	TITLEBAR_DOUBLE_CLICKS.with(|count| count.set(count.get() + 1));
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn take_window_moves() -> usize {
	WINDOW_MOVES.with(|count| count.replace(0))
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn take_titlebar_double_clicks() -> usize {
	TITLEBAR_DOUBLE_CLICKS.with(|count| count.replace(0))
}

impl Frame {
	/// Registers the main-window close hook (closing any open plugin/demo browser windows, saving
	/// what is still being typed, keeping the boxes' files and flushing `view_state`) and the quit
	/// hook that saves what is typed and flushes too, and watches the window's bounds and screen
	/// when `view_state` backs a real file.
	pub(super) fn watch_window_state(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Subscription> {
		let weak = cx.weak_entity();
		window.on_window_should_close(cx, move |window, cx| {
			let bounds = saved_window(window, cx);
			// The frame may already be dropped; closing the window still proceeds.
			let _ = weak.update(cx, |frame, cx| frame.finish_window_close(bounds, cx));
			true
		});
		// Saved inside the hook itself: the work a quit hook hands back gets only a moment to finish.
		cx.on_app_quit(|frame, cx| {
			frame.save_typed(cx);
			frame.view_state.flush();
			async {}
		})
		.detach();
		if !self.view_state.has_path() {
			return None;
		}
		let moved = cx.observe_window_bounds(window, |frame, window, cx| frame.record_window_bounds(window, cx));
		// The Mac can tell of a move to another screen only after the move itself.
		let screen = cx.observe_window_display(window, |frame, window, cx| frame.record_window_bounds(window, cx));
		Some(Subscription::join(moved, screen))
	}

	/// Close Window from a key or a menu: the system close's own hook first, then the window, so
	/// every way to close does the same.
	pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.finish_window_close(saved_window(window, cx), cx);
		window.remove_window();
	}

	/// Saves the words in the fields that save by themselves once the learner leaves them: nothing
	/// leaves a field as the app quits or its window closes. What waits for a Save key is kept unsaved.
	fn save_typed(&mut self, cx: &mut Context<Self>) {
		self.mock.update(cx, MockPage::save_before_closing);
		self.lesson.update(cx, LessonPage::save_before_closing);
		self.settings.read(cx).teacher.read(cx).save_before_closing(cx);
		self.keep_unsaved_edits(cx);
	}

	fn finish_window_close(&mut self, bounds: SavedWindow, cx: &mut Context<Self>) {
		self.save_typed(cx);
		self.keep_waiting_files(cx);
		// The kept models and page drawings hold the frame, which would live on with no window.
		self.models = Models::default();
		self.place.set_instant(self.place.shown().clone());
		if let Some(bar) = self.bar.clone() {
			bar.update(cx, crate::lesson_bar::LessonBar::close_all_windows);
		}
		if let Some(app) = self.app.clone() {
			let before = std::mem::replace(&mut self._telling, gpui_kit::Task::ready(()));
			cx.background_executor()
				.spawn(async move {
					before.await;
					if let Err(err) = gs_base::tasks::spawn_blocking("window close", move || gs_services::app::window_page::set_window_page(&app, None)).await {
						eprintln!("[frame] couldn't clear the window's page on close: {err}");
					}
				})
				.detach();
		}
		if self.view_state.has_path() {
			self.view_state.set_window(bounds);
			self.view_state.flush();
		}
	}

	fn record_window_bounds(&mut self, window: &Window, cx: &mut Context<Self>) {
		if !self.view_state.set_window(saved_window(window, cx)) {
			return;
		}
		self._save_state = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(SAVE_DEBOUNCE).await;
			// The frame is gone only once its window has closed, which already flushed on close.
			let _ = frame.update(cx, |frame, _| frame.view_state.flush());
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn display(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
		Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
	}

	fn screen(id: u64, bounds: Bounds<Pixels>) -> Screen {
		Screen { id: DisplayId::new(id), lasting_id: Some(format!("screen-{id}")), bounds }
	}

	fn saved(mode: WindowMode, bounds: Bounds<Pixels>, screen: Option<&str>) -> SavedWindow {
		SavedWindow { mode, ..saved_window_of(WindowBounds::Windowed(bounds), screen.map(str::to_owned)) }
	}

	#[test]
	fn only_on_linux_does_godspeed_zoom_on_a_title_bar_double_click() {
		assert!(double_click_zooms("linux"), "gpui does nothing there");
		assert!(!double_click_zooms("macos"), "the learner's own setting says what it does");
		assert!(!double_click_zooms("windows"), "zooming twice would undo it");
	}

	#[test]
	fn clamps_below_minimum_and_keeps_valid_modes() {
		let screens = [screen(1, display(0., 0., 1920., 1080.))];
		let restored = |mode, bounds| resolve_bounds(Some(saved(mode, bounds, Some("screen-1"))), &screens).map(|(_, bounds)| bounds);
		assert_eq!(restored(WindowMode::Windowed, display(100., 80., 320., 200.)), Some(WindowBounds::Windowed(display(100., 80., MIN_SIZE.0, MIN_SIZE.1))));
		assert_eq!(restored(WindowMode::Maximized, display(20., 30., 1200., 800.)), Some(WindowBounds::Maximized(display(20., 30., 1200., 800.))));
		assert_eq!(restored(WindowMode::Fullscreen, display(0., 0., 1920., 1080.)), Some(WindowBounds::Fullscreen(display(0., 0., 1920., 1080.))));
	}

	#[test]
	fn rejects_non_finite_and_non_positive_rects_and_no_screens() {
		let screens = [screen(1, display(0., 0., 1920., 1080.))];
		let restored = |bounds, screens: &[Screen]| resolve_bounds(Some(saved(WindowMode::Windowed, bounds, None)), screens);
		assert_eq!(resolve_bounds(None, &screens), None);
		assert_eq!(restored(display(f32::NAN, 0., 1000., 700.), &screens), None);
		assert_eq!(restored(display(10., 10., f32::INFINITY, 700.), &screens), None);
		assert_eq!(restored(display(10., 10., 0., 700.), &screens), None);
		assert_eq!(restored(display(100., 100., 1000., 700.), &[]), None);
	}

	/// The Mac counts a window's place from the corner of the screen it is on, so only the saved
	/// screen tells a place on the second screen from the same place on the main one.
	#[test]
	fn a_window_on_the_second_screen_opens_there_again() {
		let screens = [screen(1, display(0., 0., 1512., 982.)), screen(2, display(0., 0., 3840., 2160.))];
		let was = display(2000., 1200., 1280., 820.);
		let restored = resolve_bounds(Some(saved(WindowMode::Windowed, was, Some("screen-2"))), &screens);
		assert_eq!(restored, Some((DisplayId::new(2), WindowBounds::Windowed(was))));
	}

	#[test]
	fn a_window_whose_screen_is_gone_or_was_not_saved_opens_wholly_inside_the_main_one() {
		let main = display(0., 38., 1512., 944.);
		let screens = [screen(1, main), screen(3, display(1512., 0., 2560., 1440.))];
		for gone in [Some("screen-2"), None] {
			let opened = |was| resolve_bounds(Some(saved(WindowMode::Windowed, was, gone)), &screens);
			let on_main = |bounds| Some((DisplayId::new(1), WindowBounds::Windowed(bounds)));
			assert_eq!(opened(display(2000., 1200., 1280., 820.)), on_main(display(232., 162., 1280., 820.)), "{gone:?}");
			assert_eq!(opened(display(-300., -50., 1280., 820.)), on_main(display(0., 38., 1280., 820.)), "{gone:?}");
			assert_eq!(opened(display(200., 100., 3000., 2000.)), on_main(main), "{gone:?}");
			assert_eq!(opened(display(200., 100., 1000., 700.)), on_main(display(200., 100., 1000., 700.)), "{gone:?}");
		}
	}

	/// A window saved on a connected screen but off its edge, as after the screen got smaller, comes
	/// back onto that screen. A screen too small for the least size keeps the window's corner.
	#[test]
	fn a_window_off_its_own_screen_comes_back_onto_it() {
		let screens = [screen(1, display(0., 0., 1440., 900.)), screen(2, display(1440., 0., 800., 500.))];
		let restored = resolve_bounds(Some(saved(WindowMode::Windowed, display(3000., 100., 1000., 700.), Some("screen-2"))), &screens);
		assert_eq!(restored, Some((DisplayId::new(2), WindowBounds::Windowed(display(1440., 0., 800., MIN_SIZE.1)))));
	}

	/// Unless the app owns the title bar drag, the Mac moves the window from the strip under the
	/// tabs, so a click there that slides a pixel moves it.
	#[test]
	fn the_app_owns_the_title_bar_drag() {
		let options = main_window_options(None, WindowBounds::Windowed(display(0., 0., 1280., 820.)), false);
		assert!(options.app_owns_titlebar_drag);
		assert!(options.titlebar.is_some_and(|bar| bar.appears_transparent));
	}

	#[test]
	fn low_power_mode_draws_60_frames_a_second() {
		let options = main_window_options(None, WindowBounds::Windowed(display(0., 0., 1280., 820.)), false);
		assert_eq!(options.low_power_frame_interval, Some(Duration::from_micros(16_667)));
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn an_agent_put_right_elsewhere_is_ready_once_the_window_is_back_in_front() {
		use gpui_kit::HeadlessAppContext;
		use gs_json::Json;
		use gs_services::app::agent_health::{check_health, health_view};
		use gs_services::app::agents::use_runtime;

		let (_scratch, app) = crate::records::feed::tests::scratch_app();
		let agent = gs_runtime::fake::FakeAgent::default();
		let mut cx = crate::headless::context();
		cx.allow_parking();
		let (window, _frame) = crate::headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app.clone(), window, cx)));
		let signed_out_becomes = |cx: &HeadlessAppContext, signed_out: bool| {
			for _ in 0..500 {
				cx.run_until_parked();
				let view = health_view(&app);
				if view["checking"] == Json::Bool(false) && view["failing"]["problem"].as_str().is_some() == signed_out {
					return true;
				}
				std::thread::sleep(Duration::from_millis(10));
			}
			false
		};
		use_runtime(&app, agent.signed_out_runtime());
		check_health(&app);
		assert!(signed_out_becomes(&cx, true));

		use_runtime(&app, agent.runtime());
		cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
		assert!(signed_out_becomes(&cx, false), "the return of the window did not check the agent again");
	}

	#[test]
	fn accepts_secondary_display_and_round_trips_window_bounds() {
		let screens = [screen(1, display(0., 0., 1440., 900.)), screen(2, display(1440., 0., 2560., 1440.))];
		let on_second = SavedWindow { mode: WindowMode::Windowed, x: 1600., y: 120., width: 1280., height: 820., screen: Some("screen-2".to_owned()) };
		let (id, restored) = resolve_bounds(Some(on_second.clone()), &screens).expect("window on second monitor restores");
		assert_eq!(id, DisplayId::new(2));
		assert_eq!(saved_window_of(restored, on_second.screen.clone()), on_second);
	}
}
