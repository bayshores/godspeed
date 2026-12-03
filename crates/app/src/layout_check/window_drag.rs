//! The app owns the Mac's title bar drag, so every screen keeps a part at the window's top that
//! moves the window: the top bar's plain parts, the first-run screen's strip, and the strip over a
//! layer that covers the whole window (a dialog, the full picture).

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, point, px};
use gs_base::clock;

use super::{open, settle, views};
use crate::frame::window::MAC_TITLE_STRIP;
use crate::kit::reg;
use crate::kit::title_strip::STRIP_ID;
use crate::pages::Place;

fn strip(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(STRIP_ID.into())).map(|found| found.bounds())).unwrap()
}

fn shortcuts_open(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(reg("dialog:shortcuts")).is_some()).unwrap()
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, input: PlatformInput) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(input, cx);
	})
	.unwrap();
}

#[test]
fn the_first_run_screen_keeps_a_strip_that_moves_the_window_with_nothing_under_it() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	let strip = strip(&mut cx, window).expect("the first-run screen has a strip that moves the window");
	assert_eq!((strip.top(), strip.size.height), (px(0.), px(MAC_TITLE_STRIP)));
	let scroll_top = cx
		.update_window(window, |_, window, _| {
			window.elements().iter().find_map(|element| match element.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("reg:onboarding:scroll") => Some(element.bounds().top()),
				_ => None,
			})
		})
		.unwrap()
		.expect("the first-run scroll area is drawn");
	assert!(scroll_top >= strip.bottom(), "the first-run content scrolls under the strip: it starts at {scroll_top:?}");
}

#[test]
fn a_dialog_keeps_the_bar_strip_and_only_a_plain_click_there_closes_it() {
	let (mut cx, window, _) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.press("?", cx)).unwrap();
	settle(&mut cx, window);
	assert!(shortcuts_open(&mut cx, window));
	let strip = strip(&mut cx, window).expect("a dialog leaves a strip over the bar that moves the window");
	assert_eq!((strip.top(), strip.size.height), (px(0.), px(48.)));

	// A press that shakes a pixel and lets go is a click, which closes the dialog as a press on the
	// dim does; a press alone closes nothing yet, since it may still slide.
	let at = point(px(700.), px(12.));
	send(&mut cx, window, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }));
	send(&mut cx, window, PlatformInput::MouseMove(MouseMoveEvent { position: point(px(701.), px(12.)), pressed_button: Some(MouseButton::Left), ..Default::default() }));
	settle(&mut cx, window);
	assert!(shortcuts_open(&mut cx, window), "a press on the strip closed the dialog before it could slide");
	send(&mut cx, window, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(px(701.), px(12.)), click_count: 1, ..Default::default() }));
	settle(&mut cx, window);
	assert!(!shortcuts_open(&mut cx, window), "a plain click on the strip left the dialog open");
}
