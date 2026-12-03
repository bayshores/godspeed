//! The strip at the window's top while a layer (a dialog, the full picture) covers the whole
//! window. The app owns the Mac's title bar drag (`frame::window::main_window_options`), so a layer
//! over the bar would leave nothing to move the window by. On the strip a press that slides moves
//! the window and leaves the layer open, and a plain click does what a press on the layer does.
//! Windows and Linux keep a covered bar as it is.

use gpui_kit::{AnyElement, App, Pixels, Window};

/// The id a strip at the window's top that moves it carries (this one, and the first-run screen's),
/// for the checks that look for it.
pub(crate) const STRIP_ID: &str = "drag:title-strip";

/// The strip over a layer named `name`, as tall as the bar under it (`bar`, zero with no bar) and at
/// least the Mac's own title bar; `click` runs on a plain click.
#[cfg(target_os = "macos")]
pub(crate) fn covered(name: &str, bar: Pixels, click: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	use std::cell::Cell;
	use std::rc::Rc;

	use gpui_kit::prelude::*;
	use gpui_kit::{ElementId, MouseButton, Point, TestSupportExt as _, div, px};

	let press = window.use_keyed_state(ElementId::Name(format!("title-strip:{name}").into()), cx, |_, _| Rc::new(Cell::new(None::<Point<Pixels>>))).read(cx).clone();
	let (on_down, on_move) = (press.clone(), press.clone());
	Some(
		div()
			.id(STRIP_ID)
			.absolute()
			.top_0()
			.left_0()
			.right_0()
			.h(bar.max(px(crate::frame::window::MAC_TITLE_STRIP)))
			.on_mouse_down(MouseButton::Left, move |event, _, cx| {
				if event.modifiers.modified() {
					return;
				}
				// The layer under the strip closes on a press; this press waits to see if it slides.
				cx.stop_propagation();
				on_down.set(Some(event.position));
			})
			.on_mouse_move(move |event, window, _| {
				if slid(&on_move, event.position, event.pressed_button == Some(MouseButton::Left)) {
					window.start_window_move();
				}
			})
			.on_mouse_up(MouseButton::Left, move |_, window, cx| {
				if press.take().is_some() {
					click(window, cx);
				}
			})
			.test_support()
			.into_any_element(),
	)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn covered(_name: &str, _bar: Pixels, _click: impl Fn(&mut Window, &mut App) + 'static, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
	None
}

/// How far a press slides before it is a window move rather than a click.
#[cfg(target_os = "macos")]
const SLIDE: f32 = 3.;

/// True when the press held in `press` has slid to `at` far enough to move the window; that ends
/// the press, so its release is no click. A move with the button up ends the press too.
#[cfg(target_os = "macos")]
fn slid(press: &std::cell::Cell<Option<gpui_kit::Point<Pixels>>>, at: gpui_kit::Point<Pixels>, held: bool) -> bool {
	let Some(from) = press.get() else { return false };
	if !held {
		press.set(None);
		return false;
	}
	let far = (f32::from(at.x - from.x)).abs() >= SLIDE || (f32::from(at.y - from.y)).abs() >= SLIDE;
	if far {
		press.set(None);
	}
	far
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::cell::Cell;

	use gpui_kit::{point, px};

	use super::*;

	#[test]
	fn a_press_that_slides_moves_the_window_once_and_is_no_click() {
		let press = Cell::new(Some(point(px(100.), px(10.))));
		assert!(!slid(&press, point(px(101.), px(11.)), true), "a pixel of hand shake is still a click");
		assert!(press.get().is_some());
		assert!(slid(&press, point(px(104.), px(10.)), true));
		assert!(press.get().is_none(), "the release after a move closes nothing");
		assert!(!slid(&press, point(px(120.), px(10.)), true), "one press starts one move");
	}

	#[test]
	fn a_move_with_the_button_up_ends_the_press() {
		let press = Cell::new(Some(point(px(100.), px(10.))));
		assert!(!slid(&press, point(px(140.), px(10.)), false));
		assert!(press.get().is_none());
	}
}
