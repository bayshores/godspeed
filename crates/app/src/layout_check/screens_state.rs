//! Headless Mac layout and behavior checks for window state and the page magnifier: pinch,
//! `mod+scroll`, reset to 100%, sidebar isolation, persistent Follow across frame reopen, and the
//! magnified head indicator and Follow on and off in the teacher's sheet at all four widths.

use std::path::PathBuf;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Modifiers, PinchEvent, PlatformInput, Point, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px, size};
use gs_base::{clock, ids};

use super::progress_views::{FULL, progress_full};
use super::{HEIGHT, WIDTHS, check_frame_rules, check_sheet, click_and_settle, frames_asked_at_rest, open, settle, tab_order, teacher_key, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, teacher_sheet};
use crate::magnifier::{self, Camera};
use crate::os::menus::CloseWindow;
use crate::pages::{Place, SpacePage};
use crate::view_state::ViewStateStore;

struct TempDir(PathBuf);

impl TempDir {
	fn new(tag: &str) -> Self {
		let dir = std::env::temp_dir().join(format!("gs-state-{tag}-{}", ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		TempDir(dir)
	}
}

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

pub(super) fn pinch_event(position: Point<Pixels>, delta: f32, phase: TouchPhase) -> PlatformInput {
	PlatformInput::Pinch(PinchEvent { position, delta, modifiers: Modifiers::none(), phase })
}

#[test]
fn pinch_and_mod_scroll_over_page_zoom_and_sidebar_ignores_and_reset_returns_to_100() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);

	let (page_bounds, bar_center) = cx
		.update_window(window, |_, window, _| {
			let elements = window.elements();
			let page = elements.iter().find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, "reg:page"))).expect("page region").bounds();
			let bar = elements.iter().find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, "reg:top-bar"))).expect("top-bar region").bounds();
			(page, bar.center())
		})
		.unwrap();

	let fingers = point(page_bounds.origin.x + px(250.), page_bounds.origin.y + px(150.));
	cx.update_window(window, |_, window, cx| {
		for (delta, phase) in [(0., TouchPhase::Started), (0.25, TouchPhase::Moved), (0.25, TouchPhase::Moved), (0., TouchPhase::Ended)] {
			window.dispatch_event(pinch_event(fingers, delta, phase), cx);
		}
		window.render_frame(cx);
	})
	.unwrap();

	let cam = cx.update(|cx| frame.read(cx).magnifier());
	assert!((cam.zoom - 1.5625).abs() < 1e-4, "two 0.25 pinch steps zoom to 1.5625, got {}", cam.zoom);
	let local = (f32::from(fingers.x - page_bounds.origin.x), f32::from(fingers.y - page_bounds.origin.y));
	let held = ((local.0 - cam.x) / cam.zoom, (local.1 - cam.y) / cam.zoom);
	assert!((held.0 - local.0).abs() < 1e-2 && (held.1 - local.1).abs() < 1e-2, "point under fingers drifted to {held:?} from {local:?}");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "zoom")).is_some()).unwrap(), "reset indicator did not show");

	// A pinch over the top bar must not change the page magnifier.
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(pinch_event(bar_center, 0.5, TouchPhase::Moved), cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert_eq!(cx.update(|cx| frame.read(cx).magnifier()), cam, "pinch over top bar changed magnifier");

	// Clicking the reset indicator puts the page back to 100% and hides the indicator.
	click_and_settle(&mut cx, window, ctl("head", "zoom"));
	assert_eq!(cx.update(|cx| frame.read(cx).magnifier()), magnifier::UNMAGNIFIED);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "zoom")).is_none()).unwrap(), "reset indicator stayed after reset");

	// mod+scroll over the page zooms in, and navigating to another page resets to 100%.
	cx.update_window(window, |_, window, cx| {
		let modifiers = Modifiers::secondary_key(cx);
		let event = PlatformInput::Scroll(ScrollEvent {
			position: fingers,
			delta: ScrollDelta::Pixels(point(px(0.), px(150.))),
			modifiers,
			touch_phase: TouchPhase::Moved,
			source: ScrollSource::Pointer,
		});
		window.dispatch_event(event, cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert!(cx.update(|cx| frame.read(cx).magnifier().zoom > 1.2), "mod+scroll over page did not zoom in");

	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).magnifier()), magnifier::UNMAGNIFIED, "leaving the page did not reset magnification");
}

#[test]
fn toggling_follow_survives_reopening_frame() {
	let dir = TempDir::new("persist");
	let path = ViewStateStore::path_in(&dir.0);
	let progress = Place::Space { id: FULL.into(), page: SpacePage::Progress };

	// First window: Follow defaults to on; turn it off.
	{
		let mut cx = headless::context();
		let data = progress_full(clock::now_ms());
		let store = ViewStateStore::load(path.clone());
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::fixed_with_state(data, store, window, cx);
				frame.open_at(progress.clone(), cx);
				frame
			})
		});
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).view_state().follow), "Follow defaults to on");
		click_and_settle(&mut cx, window, teacher_key());
		click_and_settle(&mut cx, window, ctl("teacher", "follow"));
		assert!(!cx.update(|cx| frame.read(cx).view_state().follow), "clicking Follow did not turn it off");
	}

	// Second window on the same data folder: the choice comes back from view-state.json.
	{
		let mut cx = headless::context();
		let data = progress_full(clock::now_ms());
		let store = ViewStateStore::load(path);
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::fixed_with_state(data, store, window, cx);
				frame.open_at(progress, cx);
				frame
			})
		});
		settle(&mut cx, window);
		assert!(!cx.update(|cx| frame.read(cx).view_state().follow), "Follow did not survive reopen");
	}
}

/// Close Window from the window keys or a menu runs the system close's own hook: the window's
/// place is saved, as Alt+F4 saves it, and the window goes.
#[test]
fn close_window_runs_the_close_hook_then_closes() {
	let dir = TempDir::new("close");
	let path = ViewStateStore::path_in(&dir.0);
	let mut cx = headless::context();
	let data = views::with_data(clock::now_ms());
	let store = ViewStateStore::load(path.clone());
	let (window, _frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::fixed_with_state(data, store, window, cx)));
	settle(&mut cx, window);
	assert!(ViewStateStore::load(path.clone()).state().window.is_none(), "the window was saved before it closed");
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
	cx.run_until_parked();
	assert!(cx.update(|cx| cx.windows().is_empty()), "Close Window left the window open");
	let saved = ViewStateStore::load(path).state().window.clone().expect("Close Window skipped the close hook: the window's place was not saved");
	assert!(saved.screen.is_some(), "the screen the window was on was not saved");
}

/// Checks the magnified head reset indicator and Follow on and off in the teacher's sheet at all four widths.
#[test]
pub(super) fn window_state_screens_pass_layout_at_the_four_widths() {
	let mut failures: Vec<String> = Vec::new();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(Camera { x: -100., y: -60., zoom: 1.5 }, cx)));
		settle(&mut cx, window);
		let label = format!("state-magnified at {width} ({class:?})");
		if cx.update_window(window, |_, window, _| window.try_find(ctl("head", "zoom")).is_none()).unwrap() {
			failures.push(format!("{label}: head zoom indicator is missing"));
		}
		for breach in check_frame_rules(&mut cx, window, class) {
			failures.push(format!("{label}: {breach}"));
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			failures.push(format!("{label}: asked for {asked} frames at rest"));
		}
		for breach in tab_order::check_reach(&mut cx, window, &frame) {
			failures.push(format!("{label}: {breach}"));
		}

		// Open the teacher's sheet and turn Follow off, then re-check rules, rest, and Tab reach.
		click_and_settle(&mut cx, window, teacher_key());
		click_and_settle(&mut cx, window, ctl("teacher", "follow"));
		let label = format!("state-magnified-teacher-follow-off at {width} ({class:?})");
		if cx.update(|cx| frame.read(cx).view_state().follow) {
			failures.push(format!("{label}: Follow did not turn off"));
		}
		for breach in check_sheet(&mut cx, window, teacher_sheet::SHEET) {
			failures.push(format!("{label}: {breach}"));
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			failures.push(format!("{label}: asked for {asked} frames at rest"));
		}
		for breach in tab_order::check_reach(&mut cx, window, &frame) {
			failures.push(format!("{label}: {breach}"));
		}
	}
	assert!(failures.is_empty(), "window state layout breaches:\n{}", failures.join("\n"));
}
