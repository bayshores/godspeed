//! How a pop-up looks: its fill, its rim while floating, its corners, and the way a hanging one
//! grows down out of its bar.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::PopupPhase;
use super::place::POPUP_EDGE;
use crate::kit::pixel::{self, SHEET_STEP};
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::Travel;

/// How a pop-up's surface is drawn: its fill, the rim it has while floating, and its size.
pub(crate) struct Surface {
	pub(crate) fill: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) size: Size,
}

/// A pop-up's width and its padding across and down.
#[derive(Clone, Copy)]
pub(crate) struct Size {
	pub(crate) width: Pixels,
	pub(crate) across: Pixels,
	pub(crate) down: Pixels,
}

impl Size {
	/// The same padding on every side.
	pub(crate) fn even(width: Pixels, padding: Pixels) -> Size {
		Size { width, across: padding, down: padding }
	}
}

/// `body` on a pop-up's surface, the region `reg:<name>`. Floating, it has four smooth `8 px`
/// rounded corners, subtle elevation, and its rim. Hanging (`phase` given), it is flush and square
/// on top, rounded on the bottom, and grows down cleanly out of the top bar.
pub(crate) fn surface(name: &str, look: Surface, hang: Option<PopupPhase>, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let reg_id = reg(name);
	// The Kit keeps a pop-up `POPUP_EDGE` from the window's edge on both sides.
	let max_w = (window.viewport_size().width - POPUP_EDGE * 2.).max(px(140.));
	let width = look.size.width.min(max_w);
	let corners = if hang.is_some() { [0., 0., SHEET_STEP, SHEET_STEP] } else { [SHEET_STEP; 4] };
	let rim = (hang.is_none() && look.rim != look.fill).then_some(look.rim);
	let box_ = div().relative().w(width).px(look.size.across).py(look.size.down).child(pixel::stepped_popup_backdrop(look.fill, rim, corners)).child(body);
	let Some(phase) = hang else {
		return box_.id(reg_id).test_support().into_any_element();
	};
	let full_h = window.use_keyed_state(ElementId::Name(format!("popup-h:{name}").into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let (reveal, fade_opacity) = hang_motion(phase, window, cx);
	let measure = full_h.clone();
	let box_ = box_.on_prepaint(move |bounds, window, _| {
		let h = Some(bounds.size.height);
		if measure.replace(h) != h && reveal < 0.999 {
			crate::motion::redraw_next_frame(window);
		}
	});
	// Unmeasured, it shows nothing for its first frame rather than its full height.
	let clipped = if reveal < 0.999 {
		div().id(reg_id).w(width).h(full_h.get().unwrap_or(px(0.)) * reveal).overflow_hidden().opacity(fade_opacity).child(box_)
	} else {
		div().id(reg_id).w(width).opacity(fade_opacity).child(box_)
	};
	clipped.test_support().into_any_element()
}

/// How far a hanging surface has grown down (`0..=1`) and its surface opacity (`0..=1`). Under
/// reduced motion, closing keeps full height while fading out so the leave tone is visible.
fn hang_motion(phase: PopupPhase, window: &mut Window, cx: &App) -> (f32, f32) {
	let (enter, leave): (Move, Move) = {
		let moves = &cx.look().moves;
		(moves.dialog.enter, moves.pop.leave)
	};
	if !phase.open {
		if cx.reduce_motion() {
			let left = phase.closing.map_or(1., |m| m.at(leave, Duration::ZERO, Travel::Tone, window, cx));
			return (1., 1. - left);
		}
		let left = phase.closing.map_or(1., |m| m.at(leave, Duration::ZERO, Travel::Place, window, cx));
		return (1. - left, 1.);
	}
	let Some(opened) = phase.opened else { return (1., 1.) };
	(opened.at(enter, Duration::ZERO, Travel::Place, window, cx), 1.)
}
