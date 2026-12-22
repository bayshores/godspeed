//! The main window's options, finding it among the open windows, the parts of it that move it, and
//! restoring and saving its bounds through `view_state`.
//!
//! On launch in a shown window, saved bounds are validated to be finite, at least the minimum
//! window size, and intersecting at least one active display; invalid or off-screen bounds fall
//! back to a centered default window. Resizes and moves debounce writes to disk, and closing the
//! window flushes synchronously.

use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Bounds, Context, Div, Entity, MouseButton, Pixels, Size, Subscription, TitlebarOptions, Window, WindowBounds, WindowControlArea, WindowOptions, point, px, size};

use super::Frame;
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
fn main_window(cx: &App) -> Option<(AnyWindowHandle, Entity<Frame>)> {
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

/// The main window's options. The look draws its own top band, with the window buttons where it
/// puts them, and moves the window itself from the band's plain parts (`drags`). So the
/// app owns the title bar's drag: left to the Mac, a click on a tab in the band's top strip moves
/// the window by however far the mouse slid while pressed.
pub(crate) fn main_window_options(window_bounds: WindowBounds, hidden: bool) -> WindowOptions {
	// Only the Mac's windows have buttons the look places.
	#[cfg(target_os = "macos")]
	let buttons = Some(crate::look::quiet::traffic_lights());
	#[cfg(not(target_os = "macos"))]
	let buttons = None;
	WindowOptions {
		titlebar: Some(TitlebarOptions { title: Some("godspeed".into()), appears_transparent: true, traffic_light_position: buttons }),
		app_owns_titlebar_drag: true,
		window_bounds: Some(window_bounds),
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

/// Validates `saved` against `displays`, returning `WindowBounds` to restore or `None` when the
/// caller should fall back to `default_bounds`.
pub(crate) fn resolve_bounds(saved: Option<SavedWindow>, displays: &[Bounds<Pixels>]) -> Option<WindowBounds> {
	let saved = saved?;
	if ![saved.x, saved.y, saved.width, saved.height].into_iter().all(f32::is_finite) {
		return None;
	}
	if saved.width <= 0. || saved.height <= 0. {
		return None;
	}
	let width = saved.width.max(MIN_SIZE.0);
	let height = saved.height.max(MIN_SIZE.1);
	let bounds = Bounds::new(point(px(saved.x), px(saved.y)), size(px(width), px(height)));
	if !displays.iter().any(|display| overlaps(bounds, *display)) {
		return None;
	}
	Some(match saved.mode {
		WindowMode::Windowed => WindowBounds::Windowed(bounds),
		WindowMode::Maximized => WindowBounds::Maximized(bounds),
		WindowMode::Fullscreen => WindowBounds::Fullscreen(bounds),
	})
}

/// The bounds to open a shown window with: `saved` when valid on a connected display, otherwise
/// centered at `DEFAULT_SIZE`.
pub(crate) fn initial_bounds(saved: Option<SavedWindow>, cx: &App) -> WindowBounds {
	let displays: Vec<Bounds<Pixels>> = cx.displays().into_iter().map(|display| display.bounds()).collect();
	resolve_bounds(saved, &displays).unwrap_or_else(|| default_bounds(cx))
}

/// Converts gpui's `WindowBounds` into the serializable `SavedWindow`.
pub(crate) fn saved_window_of(bounds: WindowBounds) -> SavedWindow {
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

#[cfg(not(test))]
fn double_click_titlebar(window: &mut Window) {
	window.titlebar_double_click();
}

#[cfg(test)]
std::thread_local! {
	static WINDOW_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
	static TITLEBAR_DOUBLE_CLICKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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

fn overlaps(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
	a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top()
}

impl Frame {
	/// Registers the main-window close hook (closing any open plugin/demo browser windows, saving
	/// a mock's open answer and flushing `view_state`) and the quit hook that saves that answer,
	/// and watches window bounds changes when `view_state` backs a real file.
	pub(super) fn watch_window_state(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Subscription> {
		let weak = cx.weak_entity();
		window.on_window_should_close(cx, move |window, cx| {
			let bounds = saved_window_of(window.window_bounds());
			// The frame may already be dropped; closing the window still proceeds.
			let _ = weak.update(cx, |frame, cx| frame.finish_window_close(bounds, cx));
			true
		});
		// Saved inside the hook itself: the work a quit hook hands back gets only a moment to finish.
		cx.on_app_quit(|frame, cx| {
			frame.mock.update(cx, MockPage::save_before_closing);
			async {}
		})
		.detach();
		if !self.view_state.has_path() {
			return None;
		}
		Some(cx.observe_window_bounds(window, |frame, window, cx| frame.record_window_bounds(window, cx)))
	}

	/// Close Window from a key or a menu: the system close's own hook first, then the window, so
	/// every way to close does the same.
	pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.finish_window_close(saved_window_of(window.window_bounds()), cx);
		window.remove_window();
	}

	fn finish_window_close(&mut self, bounds: SavedWindow, cx: &mut Context<Self>) {
		self.mock.update(cx, MockPage::save_before_closing);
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
		if !self.view_state.set_window(saved_window_of(window.window_bounds())) {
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

	#[test]
	fn clamps_below_minimum_and_keeps_valid_modes() {
		let screens = [display(0., 0., 1920., 1080.)];
		let tiny = SavedWindow { mode: WindowMode::Windowed, x: 100., y: 80., width: 320., height: 200. };
		assert_eq!(resolve_bounds(Some(tiny), &screens), Some(WindowBounds::Windowed(display(100., 80., MIN_SIZE.0, MIN_SIZE.1))));

		let max = SavedWindow { mode: WindowMode::Maximized, x: 20., y: 30., width: 1200., height: 800. };
		assert_eq!(resolve_bounds(Some(max), &screens), Some(WindowBounds::Maximized(display(20., 30., 1200., 800.))));

		let full = SavedWindow { mode: WindowMode::Fullscreen, x: 0., y: 0., width: 1920., height: 1080. };
		assert_eq!(resolve_bounds(Some(full), &screens), Some(WindowBounds::Fullscreen(display(0., 0., 1920., 1080.))));
	}

	#[test]
	fn rejects_non_finite_non_positive_and_off_screen_rects() {
		let screens = [display(0., 0., 1920., 1080.)];
		assert_eq!(resolve_bounds(None, &screens), None);
		assert_eq!(resolve_bounds(Some(SavedWindow { mode: WindowMode::Windowed, x: f32::NAN, y: 0., width: 1000., height: 700. }), &screens), None);
		assert_eq!(resolve_bounds(Some(SavedWindow { mode: WindowMode::Windowed, x: 10., y: 10., width: f32::INFINITY, height: 700. }), &screens), None);
		assert_eq!(resolve_bounds(Some(SavedWindow { mode: WindowMode::Windowed, x: 10., y: 10., width: 0., height: 700. }), &screens), None);
		assert_eq!(resolve_bounds(Some(SavedWindow { mode: WindowMode::Windowed, x: 3000., y: 100., width: 1000., height: 700. }), &screens), None);
		assert_eq!(resolve_bounds(Some(SavedWindow { mode: WindowMode::Windowed, x: 100., y: 100., width: 1000., height: 700. }), &[]), None);
	}

	/// Unless the app owns the title bar drag, the Mac moves the window from the strip under the
	/// tabs, so a click there that slides a pixel moves it.
	#[test]
	fn the_app_owns_the_title_bar_drag() {
		let options = main_window_options(WindowBounds::Windowed(display(0., 0., 1280., 820.)), false);
		assert!(options.app_owns_titlebar_drag);
		assert!(options.titlebar.is_some_and(|bar| bar.appears_transparent));
	}

	#[test]
	fn low_power_mode_draws_60_frames_a_second() {
		let options = main_window_options(WindowBounds::Windowed(display(0., 0., 1280., 820.)), false);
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
		let screens = [display(0., 0., 1440., 900.), display(1440., 0., 2560., 1440.)];
		let on_second = SavedWindow { mode: WindowMode::Windowed, x: 1600., y: 120., width: 1280., height: 820. };
		let restored = resolve_bounds(Some(on_second), &screens).expect("window on second monitor restores");
		assert_eq!(saved_window_of(restored), on_second);
	}
}
