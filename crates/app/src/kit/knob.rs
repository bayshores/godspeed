//! The round knob a slider and a color strip share, and the drag both follow it with: one look and
//! one answer to the pointer for every control that is dragged along a line.

use std::rc::Rc;

use gpui_kit::{App, Bounds, DispatchPhase, Hsla, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, fill, point, px, size, white};

/// How far the knob's halo reaches past it, under the pointer or held.
const HALO_REACH: f32 = 5.;
/// The knob's size while held, as a share of its size at rest.
const HELD_SCALE: f32 = 0.9;

/// A knob `side` across at `center`, filled with `tone` inside a white ring. `hover` and `press`
/// run from 0 to 1: under the pointer a soft halo comes up around it, and held it draws in a
/// little while the halo brightens. Its center never moves for either.
pub(crate) fn paint(center: Point<Pixels>, side: f32, tone: Hsla, hover: f32, press: f32, window: &mut Window) {
	let round = |side: f32| Bounds::new(point(center.x - px(side / 2.), center.y - px(side / 2.)), size(px(side), px(side)));
	let lit = hover.max(press);
	if lit > 0.001 {
		let halo = side + HALO_REACH * 2. * lit;
		window.paint_quad(fill(round(halo), white().opacity(0.12 * hover + 0.10 * press)).corner_radii(px(halo / 2.)));
	}
	let held = side * (1. - (1. - HELD_SCALE) * press);
	window.paint_quad(fill(round(held), tone).corner_radii(px(held / 2.)).border_widths(px(2.)).border_color(white().opacity(0.95)));
}

/// How far from the center of a knob `side` wide a press `from_center` away grabbed it, or nothing
/// for a press beside the knob. A grabbed knob keeps that distance for the whole drag, so it never
/// hops under the pointer; a press beside it brings the knob there.
pub(crate) fn grab(from_center: f32, side: f32) -> Option<f32> {
	(from_center.abs() <= side / 2.).then_some(from_center)
}

/// What a drag does as the pointer moves and when it is let go, each handed the pointer's place in
/// the window.
pub(crate) type OnDrag = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// What a drag does when its release was lost.
pub(crate) type OnLost = Rc<dyn Fn(&mut Window, &mut App)>;

/// Follows a drag wherever the pointer goes, over the control or off it, until the button is let
/// go: a control's own move handler hears the pointer only while it is over the control. Call it
/// while painting the control, on each frame the drag lasts. A move with the button no longer held
/// (its release went to another window) is `on_lost`. A press let go before a frame was painted
/// never gets here, so the control hears its own release too.
pub(crate) fn follow_drag(on_move: OnDrag, on_up: OnDrag, on_lost: OnLost, window: &mut Window) {
	window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
		if phase != DispatchPhase::Capture {
			return;
		}
		if event.pressed_button == Some(MouseButton::Left) { on_move(event.position, window, cx) } else { on_lost(window, cx) }
	});
	window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
		if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
			on_up(event.position, window, cx);
		}
	});
}
