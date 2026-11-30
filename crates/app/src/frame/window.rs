//! Restoring and saving the app's window bounds through `view_state`.
//!
//! On launch in a shown window, saved bounds are validated to be finite, at least the minimum
//! window size, and intersecting at least one active display; invalid or off-screen bounds fall
//! back to a centered default window. Resizes and moves debounce writes to disk, and closing the
//! window flushes synchronously.

use std::time::Duration;

use gpui_kit::{App, Bounds, Context, PinchEvent, Pixels, ScrollEvent, Size, Subscription, Window, WindowBounds, point, px, size};

use super::Frame;
#[cfg(all(test, target_os = "macos"))]
use crate::magnifier::Camera;
use crate::magnifier::{self, Room};
use crate::view_state::{SavedWindow, WindowMode};

/// The default window size when no valid saved bounds exist.
pub(crate) const DEFAULT_SIZE: (f32, f32) = (1280., 820.);
/// The minimum window size enforced both on launch and when restoring saved bounds.
pub(crate) const MIN_SIZE: (f32, f32) = (640., 480.);
/// How long after the last window move or resize before the view-state file is written.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

pub(crate) fn min_size() -> Size<Pixels> {
	size(px(MIN_SIZE.0), px(MIN_SIZE.1))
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

fn overlaps(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
	a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top()
}

impl Frame {
	/// Registers the main-window close hook (closing any open plugin/demo browser windows and
	/// flushing `view_state`) and watches window bounds changes when `view_state` backs a real file.
	pub(super) fn watch_window_state(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Subscription> {
		let weak = cx.weak_entity();
		window.on_window_should_close(cx, move |window, cx| {
			let bounds = saved_window_of(window.window_bounds());
			// The frame may already be dropped; closing the window still proceeds.
			let _ = weak.update(cx, |frame, cx| frame.finish_window_close(bounds, cx));
			true
		});
		if !self.view_state.has_path() {
			return None;
		}
		Some(cx.observe_window_bounds(window, |frame, window, cx| frame.record_window_bounds(window, cx)))
	}

	fn finish_window_close(&mut self, bounds: SavedWindow, cx: &mut Context<Self>) {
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

	/// Zooms the page magnifier about the fingers on a trackpad pinch over the page area.
	pub(crate) fn pinch_page(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
		let bounds = self.page_bounds.get();
		let room = Room { w: f32::from(bounds.size.width), h: f32::from(bounds.size.height) };
		let at = (f32::from(event.position.x - bounds.origin.x), f32::from(event.position.y - bounds.origin.y));
		let next = magnifier::pinch_at(self.magnifier, (1. + event.delta).max(0.01), at, room);
		if next != self.magnifier {
			self.magnifier = next;
			cx.notify();
		}
	}

	/// Handles `mod+scroll` zoom over the page area. Plain scrolling is left to the page's own
	/// scroll container because GPUI does not scale arbitrary flex subtrees (`look/quiet/frame.rs`),
	/// so swallowing plain scroll here would block scrolling without moving the rendered view.
	pub(crate) fn scroll_page(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
		if !event.modifiers.secondary(cx) {
			return;
		}
		let bounds = self.page_bounds.get();
		let room = Room { w: f32::from(bounds.size.width), h: f32::from(bounds.size.height) };
		let delta = event.delta.pixel_delta(px(20.));
		let at = (f32::from(event.position.x - bounds.origin.x), f32::from(event.position.y - bounds.origin.y));
		let by = magnifier::scroll_zoom_factor(f32::from(delta.y));
		let next = magnifier::pinch_at(self.magnifier, by, at, room);
		if next != self.magnifier {
			self.magnifier = next;
			cx.notify();
		}
		cx.stop_propagation();
	}

	/// Resets the page magnifier back to 100%.
	pub(crate) fn reset_magnifier(&mut self, cx: &mut Context<Self>) {
		if self.magnifier != magnifier::UNMAGNIFIED {
			self.magnifier = magnifier::UNMAGNIFIED;
			cx.notify();
		}
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn magnifier(&self) -> Camera {
		self.magnifier
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_magnifier(&mut self, cam: Camera, cx: &mut Context<Self>) {
		self.magnifier = cam;
		cx.notify();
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

	#[test]
	fn accepts_secondary_display_and_round_trips_window_bounds() {
		let screens = [display(0., 0., 1440., 900.), display(1440., 0., 2560., 1440.)];
		let on_second = SavedWindow { mode: WindowMode::Windowed, x: 1600., y: 120., width: 1280., height: 820. };
		let restored = resolve_bounds(Some(on_second), &screens).expect("window on second monitor restores");
		assert_eq!(saved_window_of(restored), on_second);
	}
}
