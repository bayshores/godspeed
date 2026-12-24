//! The app owns the title bar drag, so every screen keeps a drag band at the window's top:
//! - Every non-control pixel of the top bar (and menu row) moves the window right on mouse-down,
//!   while every button, tab and text field inside the bar stops propagation so pressing it never
//!   drags the window.
//! - First-run onboarding, dialogs and full-screen pictures keep a drag strip across the top that
//!   moves the window on mouse-down without clicking through to what sits behind them.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, point, px};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::{click_and_settle, open, settle, sidebar_shown, views};
use crate::frame::window::{MAC_TITLE_STRIP, WINDOW_KEYS_DRAWN, take_titlebar_double_clicks, take_window_moves};
use crate::kit::title_strip::STRIP_ID;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

fn strip(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(STRIP_ID.into())).map(|found| found.bounds())).unwrap()
}

fn first_run_scroll_top(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Pixels {
	cx.update_window(window, |_, window, _| {
		window.elements().iter().find_map(|element| match element.path().last() {
			Some(ElementId::Name(name)) if name.starts_with("reg:onboarding:scroll") => Some(element.bounds().top()),
			_ => None,
		})
	})
	.unwrap()
	.expect("the first-run scroll area is drawn")
}

fn shortcuts_open(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(reg("dialog:shortcuts")).is_some()).unwrap()
}

fn press_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>, click_count: usize, modifiers: Modifiers) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count, modifiers, ..Default::default() }), cx);
	})
	.unwrap();
}

fn release_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
}

/// Interactive controls inside `region` that must stay clickable without starting a window drag.
fn bar_controls(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region_id: &str) -> (Bounds<Pixels>, Vec<(String, Bounds<Pixels>)>) {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let region = elements
			.iter()
			.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.as_ref() == region_id))
			.unwrap_or_else(|| panic!("missing region {region_id}"));
		let region_bounds = region.bounds();
		let region_path = region.path().to_vec();
		let strip_clip = elements
			.iter()
			.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:tab-row")))
			.map(|el| (el.path().to_vec(), el.bounds()));
		// The sidebar's key is a tile of the bar drawn over it.
		let controls = elements
			.iter()
			.filter(|el| {
				(el.path().len() > region_path.len() && el.path().starts_with(&region_path))
					|| el.path().iter().any(|id| matches!(id, ElementId::Name(name) if name.as_ref() == "reg:sidebar:key"))
			})
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("ctl:") => {
					let mut b = el.bounds();
					if let Some((strip_path, strip_bounds)) = &strip_clip
						&& el.path().starts_with(strip_path)
					{
						b = b.intersect(strip_bounds);
					}
					(b.size.width > px(0.) && b.size.height > px(0.)).then(|| (name.to_string(), b))
				}
				_ => None,
			})
			.collect();
		(region_bounds, controls)
	})
	.unwrap()
}

fn contains_padded(bounds: Bounds<Pixels>, at: Point<Pixels>, pad: f32) -> bool {
	let (x, y) = (f32::from(at.x), f32::from(at.y));
	x > f32::from(bounds.left()) - pad
		&& x < f32::from(bounds.right()) + pad
		&& y > f32::from(bounds.top()) - pad
		&& y < f32::from(bounds.bottom()) + pad
}

/// Clicks a part of the top bar that holds no control.
pub(super) fn press_plain_bar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let (bar, controls) = bar_controls(cx, window, "reg:top-bar");
	let mut across = (0..(f32::from(bar.size.width) / 16.) as usize).map(|step| point(bar.left() + px(4. + step as f32 * 16.), bar.center().y));
	let at = across.find(|at| !controls.iter().any(|(_, control)| contains_padded(*control, *at, 0.5))).expect("the top bar has no part without a control");
	press_at(cx, window, at, 1, Modifiers::default());
	release_at(cx, window, at);
}

/// Samples a dense grid across `region_id`: every non-control point (including top and bottom
/// edges of every row, plain text crumbs, gaps and clocks) must start a window move, and every
/// control's center must not.
fn assert_band_drag_coverage(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region_id: &str, label: &str) {
	let (bar, controls) = bar_controls(cx, window, region_id);
	let top = f32::from(bar.top());
	let bottom = f32::from(bar.bottom());
	let left = f32::from(bar.left());
	let right = f32::from(bar.right());
	let rows = ((bottom - top) / 48.).round().max(1.) as usize;
	let row_h = (bottom - top) / rows as f32;
	let mut ys = Vec::new();
	for row in 0..rows {
		let y0 = top + row as f32 * row_h;
		ys.extend([y0 + 1., y0 + row_h * 0.5, y0 + row_h - 1.]);
	}

	let mut dead = Vec::new();
	let mut checked_drag = 0usize;
	for y in ys {
		let mut x = left + 4.;
		while x <= right - 4. {
			let at = point(px(x), px(y));
			if !controls.iter().any(|(_, b)| contains_padded(*b, at, 0.5)) {
				let _ = take_window_moves();
				press_at(cx, window, at, 1, Modifiers::default());
				let moves = take_window_moves();
				release_at(cx, window, at);
				if moves != 1 {
					dead.push(format!("({x:.0}, {y:.0})"));
				}
				checked_drag += 1;
			}
			x += 16.;
		}
	}
	assert!(checked_drag > 0, "{label}: no non-control drag points sampled in {region_id}");
	assert!(dead.is_empty(), "{label}: dead points in {region_id} did not start a window drag: {}", dead.join(", "));

	for (name, bounds) in controls {
		let center = bounds.center();
		if !bar.contains(&center) {
			continue;
		}
		let _ = take_window_moves();
		press_at(cx, window, center, 1, Modifiers::default());
		let moves = take_window_moves();
		// Release outside the control so pressing a navigation tab or button does not change page
		// while we inspect the rest of the bar.
		release_at(cx, window, point(px(-10.), px(-10.)));
		assert_eq!(moves, 0, "{label}: pressing control {name} at ({:.0}, {:.0}) started a window drag", f32::from(center.x), f32::from(center.y));
	}
}

#[test]
fn every_non_control_point_of_the_top_bar_drags_the_window_across_screens_and_widths() {
	let cases: [(&str, f32, Place); 7] = [
		("space-wide", 1440., Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }),
		("space-900-one-line", 900., Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }),
		("space-narrow-two-lines", 800., Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }),
		("space-crowded", 1100., Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }),
		("deadline-crumb", 1440., Place::Deadline("dl_mid".into())),
		("plain-chat", 1440., Place::SavedLesson("talk_1".into())),
		("mock-crumb", 1440., Place::Mock { space: "spc_prob".into(), mock: "mock_1".into() }),
	];
	for (label, width, place) in cases {
		let (mut cx, window, _) = open(width, |_| views::with_data(clock::now_ms()), place);
		settle(&mut cx, window);
		assert_band_drag_coverage(&mut cx, window, "reg:top-bar", label);
	}
}

#[test]
fn lesson_top_bar_with_find_open_drags_from_every_non_control_point_and_not_from_find_input() {
	let (mut cx, window, frame) = open(1440., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::arrival_record(), false, cx)));
	settle(&mut cx, window);
	assert_band_drag_coverage(&mut cx, window, "reg:top-bar", "lesson-closed-find");

	click_and_settle(&mut cx, window, ctl("head", "find"));
	assert_band_drag_coverage(&mut cx, window, "reg:top-bar", "lesson-open-find");
}

#[test]
fn top_bar_drags_while_a_menu_is_open_and_honors_modifiers_and_double_click() {
	let (mut cx, window, _) = open(1440., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);

	click_and_settle(&mut cx, window, ctl("nav", "app"));
	let drag_point = point(px(20.), px(6.));
	let _ = take_window_moves();
	press_at(&mut cx, window, drag_point, 1, Modifiers::default());
	assert_eq!(take_window_moves(), 1, "dragging the top bar while Menu is open must move the window");
	release_at(&mut cx, window, drag_point);
	settle(&mut cx, window);

	// Double-click runs the system title-bar double-click action instead of a window move.
	let _ = (take_window_moves(), take_titlebar_double_clicks());
	press_at(&mut cx, window, drag_point, 2, Modifiers::default());
	assert_eq!(take_window_moves(), 0);
	assert_eq!(take_titlebar_double_clicks(), 1);
	release_at(&mut cx, window, drag_point);

	// Command-drag on macOS and stray Fn flags keep dragging working; Shift/Alt/Control do not.
	for (label, modifiers, expected) in [
		("command", Modifiers { platform: true, ..Default::default() }, 1),
		("function", Modifiers { function: true, ..Default::default() }, 1),
		("shift", Modifiers { shift: true, ..Default::default() }, 0),
		("alt", Modifiers { alt: true, ..Default::default() }, 0),
		("control", Modifiers { control: true, ..Default::default() }, 0),
	] {
		let _ = take_window_moves();
		press_at(&mut cx, window, drag_point, 1, modifiers);
		assert_eq!(take_window_moves(), expected, "{label} modifier drag mismatch");
		release_at(&mut cx, window, drag_point);
	}
}

#[test]
fn menu_row_drags_from_every_non_control_point_and_not_from_its_words() {
	let (mut cx, window, frame) = open(1440., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, crate::frame::Frame::show_menu_row));
	settle(&mut cx, window);
	assert_band_drag_coverage(&mut cx, window, "reg:menu-row", "menu-row");
}

#[test]
fn the_first_run_screen_keeps_a_strip_that_moves_the_window_with_nothing_under_it() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	let strip = strip(&mut cx, window).expect("the first-run screen has a strip that moves the window");
	assert_eq!((strip.top(), strip.size.height), (px(0.), px(MAC_TITLE_STRIP)));
	let scroll_top = first_run_scroll_top(&mut cx, window);
	assert!(scroll_top >= strip.bottom(), "the first-run content scrolls under the strip: it starts at {scroll_top:?}");

	let at = point(px(700.), px(10.));
	let _ = take_window_moves();
	press_at(&mut cx, window, at, 1, Modifiers::default());
	assert_eq!(take_window_moves(), 1, "pressing the first-run strip must start a window move");
	release_at(&mut cx, window, at);
}

/// Where the system draws no window buttons, the first-run screen has the app's own at its top
/// right, the strip that moves the window ends where they begin, and a press on Close closes it.
#[test]
fn the_first_run_screen_has_the_window_keys_the_system_does_not_draw() {
	WINDOW_KEYS_DRAWN.set(true);
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	let strip = strip(&mut cx, window).expect("the first-run screen has a strip that moves the window");
	let ([minimize, maximize, close], right) = cx
		.update_window(window, |_, window, _| (["minimize", "maximize", "close"].map(|key| window.find(ctl("top-bar", key)).bounds()), window.viewport_size().width))
		.unwrap();
	assert_eq!((minimize.right(), maximize.right(), close.right()), (maximize.left(), close.left(), right), "the window keys do not stand in a row at the window's right edge");
	assert_eq!((strip.left(), strip.right()), (px(0.), minimize.left()), "the strip does not end where the window keys begin");
	let scroll_top = first_run_scroll_top(&mut cx, window);
	assert!(scroll_top >= close.bottom(), "the first-run content scrolls under the window keys: it starts at {scroll_top:?}");

	cx.update_window(window, |_, window, cx| window.click(ctl("top-bar", "close"), cx)).unwrap();
	cx.run_until_parked();
	assert!(cx.update(|cx| cx.windows().is_empty()), "the Close key left the window open during first-run setup");
	WINDOW_KEYS_DRAWN.set(false);
}

#[test]
fn a_dialog_keeps_a_full_bar_drag_strip_that_moves_on_mouse_down_and_blocks_clicks_behind_it() {
	// At 800 a space's bar has two lines, so the strip covering it is twice as tall.
	for (width, expected_h) in [(1500., 48.), (900., 48.), (800., 96.)] {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.press("?", cx)).unwrap();
		settle(&mut cx, window);
		assert!(shortcuts_open(&mut cx, window));
		let strip = strip(&mut cx, window).expect("a dialog leaves a strip over the bar that moves the window");
		assert_eq!((strip.top(), strip.size.height), (px(0.), px(expected_h)));

		// Pressing anywhere on the strip starts the move immediately on mouse-down (even over
		// where the Ask tab sits behind the dialog) and neither closes the dialog nor switches tabs.
		let ask_spot = point(px(280.), px(24.));
		let _ = take_window_moves();
		press_at(&mut cx, window, ask_spot, 1, Modifiers::default());
		assert_eq!(take_window_moves(), 1, "{width}: pressing the dialog strip must start a window move on mouse-down");
		release_at(&mut cx, window, ask_spot);
		settle(&mut cx, window);
		assert!(shortcuts_open(&mut cx, window), "{width}: pressing the dialog strip must keep the dialog open");
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, "{width}: dialog strip must not click through to tabs behind it");

		// Double-clicking the strip runs the title-bar double-click action.
		let _ = take_titlebar_double_clicks();
		press_at(&mut cx, window, point(px(700.), px(12.)), 2, Modifiers::default());
		assert_eq!(take_titlebar_double_clicks(), 1, "{width}: double-clicking the dialog strip must trigger titlebar double-click");
		release_at(&mut cx, window, point(px(700.), px(12.)));
		settle(&mut cx, window);
		assert!(shortcuts_open(&mut cx, window));

		// Clicking the dimmed area below the strip closes the dialog without starting a window move.
		let below = point(px(20.), px(expected_h + 40.));
		press_at(&mut cx, window, below, 2, Modifiers::default());
		release_at(&mut cx, window, below);
		settle(&mut cx, window);
		assert!(shortcuts_open(&mut cx, window), "{width}: the second press of the double-click that opened a dialog must not close it");
		let _ = take_window_moves();
		press_at(&mut cx, window, below, 1, Modifiers::default());
		assert_eq!(take_window_moves(), 0, "{width}: clicking below the strip must not drag the window");
		release_at(&mut cx, window, below);
		settle(&mut cx, window);
		assert!(!shortcuts_open(&mut cx, window), "{width}: clicking the dimmed area below the strip must close the dialog");
	}
}

#[test]
fn a_press_on_the_sidebars_key_or_its_edges_turns_the_sidebar_without_a_window_drag() {
	let (mut cx, window, _) = open(1440., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Graph });
	settle(&mut cx, window);

	// The key is found again before each press, wherever the bar lays it out.
	let key = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(ctl("head", "sidebar")).bounds()).unwrap();
	let is_open = |cx: &mut HeadlessAppContext| sidebar_shown(cx, window);
	let start = is_open(&mut cx);
	let mut click_check = |at: fn(Bounds<Pixels>) -> Point<Pixels>, expected_open: bool, desc: &str| {
		let at = at(key(&mut cx));
		let _ = take_window_moves();
		press_at(&mut cx, window, at, 1, Modifiers::default());
		assert_eq!(take_window_moves(), 0, "{desc}: pressing the sidebar's key started a window move");
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		release_at(&mut cx, window, at);
		settle(&mut cx, window);
		assert_eq!(is_open(&mut cx), expected_open, "{desc}: the sidebar did not turn");
	};

	click_check(|btn| btn.center(), !start, "a press on the icon");
	click_check(|btn| point(btn.left() + px(2.), btn.center().y), start, "a press at the left edge");
	click_check(|btn| point(btn.center().x, btn.top() + px(1.)), !start, "a press at the top edge");
	click_check(|btn| point(btn.center().x, btn.bottom() - px(1.)), start, "a press at the bottom edge");
}
