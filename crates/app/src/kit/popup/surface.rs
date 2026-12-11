//! How a pop-up looks: the window's own background inside it under the panel's glass, the way a
//! hanging one grows down out of its bar, and the way a sheet's edge glides to its rows' height.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use super::PopupPhase;
use super::place::POPUP_EDGE;
use crate::kit::pixel;
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::motion::{Travel, to};

/// How a pop-up's surface is drawn: its fill and its size.
pub(crate) struct Surface {
	pub(crate) fill: Hsla,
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

/// `body` on a pop-up's surface, the region `reg:<name>`, in glass over the window's own
/// background. Hanging (`phase` given), it grows down out of the top bar and shrinks back into it.
pub(crate) fn surface(name: &str, look: Surface, hang: Option<PopupPhase>, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	drawn(name, look, hang.map(|phase| (phase, Leave::Shrinks)), body, window, cx)
}

/// `body` on the surface of a sheet under its key: it grows down out of the top bar as a hanging
/// pop-up does, its edge glides when its rows change height, and it leaves with a fade at its full
/// height.
pub(crate) fn sheet_surface(name: &str, look: Surface, phase: PopupPhase, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	drawn(name, look, Some((phase, Leave::Fades)), body, window, cx)
}

/// How a hanging surface leaves.
#[derive(Clone, Copy, PartialEq)]
enum Leave {
	Shrinks,
	Fades,
}

fn drawn(name: &str, look: Surface, hang: Option<(PopupPhase, Leave)>, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let reg_id = reg(name);
	// The Kit keeps a pop-up `POPUP_EDGE` from the window's edge on both sides.
	let max_w = (window.viewport_size().width - POPUP_EDGE * 2.).max(px(140.));
	let width = look.size.width.min(max_w);
	let Some((phase, leave)) = hang else {
		return div().relative().w(width).px(look.size.across).py(look.size.down).child(pixel::popup_backdrop(look.fill, cx)).child(body).id(reg_id).test_support().into_any_element();
	};
	let full_h = window.use_keyed_state(ElementId::Name(format!("popup-h:{name}").into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let (reveal, fade_opacity) = hang_motion(phase, leave, window, cx);
	let measure = full_h.clone();
	let measured = full_h.get();
	let padded = div().w(width).px(look.size.across).py(look.size.down);
	// The glass of a menu grows with its box and is cut with it; a sheet's glass is its clip's.
	let padded = if leave == Leave::Shrinks { padded.relative().child(pixel::popup_backdrop(look.fill, cx)) } else { padded };
	let content = padded.child(body).on_prepaint(move |bounds, window, _| {
		let h = Some(bounds.size.height);
		if measure.replace(h) != h {
			crate::motion::redraw_next_frame(window);
		}
	});
	if leave == Leave::Shrinks {
		// Unmeasured, it shows nothing for its first frame rather than its full height.
		let clipped = if reveal < 0.999 {
			div().id(reg_id).w(width).h(measured.unwrap_or(px(0.)) * reveal).overflow_hidden().child(content)
		} else {
			div().id(reg_id).w(width).child(content)
		};
		return clipped.opacity(fade_opacity).test_support().into_any_element();
	}
	// The glass takes the glided height, so the sheet's edge is where the glide has it. It sits
	// beside the clip that cuts the rows, not in it, so its shadow falls outside the edge.
	let mv = cx.look().moves.glide;
	let height = measured.map(|h| window.with_element_namespace(ElementId::Name(format!("popup-glide:{name}").into()), |window| to("height", h, mv, Travel::Place, window, cx)));
	div()
		.id(reg_id)
		.relative()
		.w(width)
		.h(height.unwrap_or(px(0.)) * reveal)
		.opacity(fade_opacity)
		.child(pixel::popup_backdrop(look.fill, cx))
		.child(div().size_full().overflow_hidden().child(content))
		.test_support()
		.into_any_element()
}

/// How far a hanging pop-up has come in, from 0 to 1: it opens on `moves.dialog.enter` and leaves
/// on `moves.pop.leave`, at `travel`'s pace. The page behind a sheet recedes by the same share, so
/// the two move together.
pub(super) fn hang_share(phase: PopupPhase, travel: Travel, window: &mut Window, cx: &App) -> f32 {
	let (enter, leave) = {
		let moves = &cx.look().moves;
		(moves.dialog.enter, moves.pop.leave)
	};
	match (phase.open, phase.opened, phase.closing) {
		(true, Some(opened), _) => opened.at(enter, Duration::ZERO, travel, window, cx),
		(true, None, _) => 1.,
		(false, _, Some(closing)) => 1. - closing.at(leave, Duration::ZERO, travel, window, cx),
		(false, _, None) => 0.,
	}
}

/// How far a hanging surface has grown down (`0..=1`) and its surface opacity (`0..=1`). One that
/// fades as it leaves keeps its full height, as every one does under reduced motion.
fn hang_motion(phase: PopupPhase, leave: Leave, window: &mut Window, cx: &App) -> (f32, f32) {
	if !phase.open && (leave == Leave::Fades || cx.reduce_motion()) {
		return (1., hang_share(phase, Travel::Tone, window, cx));
	}
	(hang_share(phase, Travel::Place, window, cx), 1.)
}
