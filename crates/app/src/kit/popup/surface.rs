//! How a pop-up looks: the window's own background inside it under the panel's glass, the way a
//! hanging one fades at its bar, the way a sheet grows down out of its bar and its edge glides to
//! its rows' height, and how tall a floating one may grow.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, Pixels, ScrollHandle, Stateful, TestSupportExt as _, Window, div, px};

use super::place::POPUP_EDGE;
use super::{PopupPhase, Way, blend, least};
use crate::kit::pixel;
use crate::kit::reg;
use crate::kit::scroll_edges::under_panel_fades;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::{Travel, to};

/// How a pop-up's surface is drawn: its fill, its size, and for a body with a limit of its own the
/// most height that body takes.
pub(crate) struct Surface {
	pub(crate) fill: Hsla,
	pub(crate) size: Size,
	pub(crate) most: Option<Pixels>,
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
/// background. Hanging, it fades in and out in place at its bar, as a floating one does; floating,
/// it is held to the room on its side of its key and scrolls inside (`capped`).
pub(crate) fn surface(name: &str, look: Surface, phase: PopupPhase, hang: bool, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = if hang { body } else { capped(name, &look, &phase, body, window, cx) };
	let fade = hang.then(|| {
		let enter = cx.look().moves.pop.enter;
		hang_share(&phase, enter, window, cx)
	});
	plain(name, look, fade.unwrap_or(1.), body, window, cx).test_support().into_any_element()
}

/// A pop-up's box: the window's own background and the panel's glass under `body`.
fn plain(name: &str, look: Surface, opacity: f32, body: AnyElement, window: &Window, cx: &App) -> Stateful<Div> {
	let body = if opacity < 1. { div().w_full().opacity(opacity).child(body).into_any_element() } else { body };
	div().relative().w(width_of(&look, window)).px(look.size.across).py(look.size.down).child(pixel::popup_backdrop_at(look.fill, opacity, cx)).child(body).id(reg(name))
}

/// The Kit keeps a pop-up `POPUP_EDGE` from the window's edge on both sides.
fn width_of(look: &Surface, window: &Window) -> Pixels {
	look.size.width.min((window.viewport_size().width - POPUP_EDGE * 2.).max(px(140.)))
}

/// `body` on the surface of a sheet under its key: it grows down out of the top bar, its edge glides
/// when its rows change height, and it leaves with a fade from the height it had reached.
pub(crate) fn sheet_surface(name: &str, look: Surface, phase: PopupPhase, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = width_of(&look, window);
	let full_h = window.use_keyed_state(ElementId::Name(format!("popup-h:{name}").into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let (reveal, opacity) = sheet_motion(&phase, window, cx);
	let measure = full_h.clone();
	let measured = full_h.get();
	let content = div().w(width).px(look.size.across).py(look.size.down).child(body).on_prepaint(move |bounds, window, _| {
		let h = Some(bounds.size.height);
		if measure.replace(h) != h {
			crate::motion::redraw_next_frame(window);
		}
	});
	// The glass takes the glided height, so the sheet's edge is where the glide has it. It sits
	// beside the clip that cuts the rows, not in it, so its shadow falls outside the edge.
	let mv = cx.look().moves.glide;
	let height = measured.map(|h| window.with_element_namespace(ElementId::Name(format!("popup-glide:{name}").into()), |window| to("height", h, mv, Travel::Place, window, cx)));
	// Fade the clipped rows gently as the sheet opens so bottom rows soften into place while
	// keeping every child at its exact resting position (never squeezed or shifted).
	let clip = div().size_full().overflow_hidden().opacity(reveal * opacity).child(content);
	div()
		.id(reg(name))
		.relative()
		.w(width)
		.h(height.unwrap_or(px(0.)) * reveal)
		.child(pixel::popup_backdrop_at(look.fill, opacity, cx))
		.child(clip)
		.test_support()
		.into_any_element()
}

/// A floating pop-up's body, no taller than the room on its side of the key or its own `most`, so
/// it never covers its key or a bar: past that it scrolls, and its rows fade at the edge that cuts
/// them, so a list held short shows that it goes on. It keeps its head and two rows (`least`)
/// whatever the room, and `placed` turns it to the other side when even those do not fit.
fn capped(name: &str, look: &Surface, phase: &PopupPhase, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let room = phase.room.map(|room| room - look.size.down * 2.);
	let Some(most) = look.most.into_iter().chain(room).reduce(Pixels::min) else { return body };
	let scroll = window.use_keyed_state(ElementId::Name(format!("popup-scroll:{name}").into()), cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let scroller = div().id(reg(&format!("scroll:{name}"))).w_full().max_h(most.max(least(cx))).overflow_y_scroll().track_scroll(&scroll).child(body).test_support();
	under_panel_fades(scroller, &scroll).into_any_element()
}

/// How far a hanging pop-up has come in, from 0 to 1: it opens on `enter` and leaves on
/// `moves.pop.leave`, a fade both ways. One that leaves part of the way in leaves from where it
/// had come. The page behind a sheet recedes by the same share, so the two move together.
pub(super) fn hang_share(phase: &PopupPhase, enter: Move, window: &mut Window, cx: &App) -> f32 {
	let way = Way { enter, leave: cx.look().moves.pop.leave, travel: Travel::Tone, start: 0., fades: true };
	match (phase.open, phase.opened, phase.closing) {
		(true, Some(opened), _) => blend(phase.resumed.drawn(way, cx), opened.at(enter, Duration::ZERO, Travel::Tone, window, cx)),
		(true, None, _) => 1.,
		(false, opened, Some(closing)) => phase.resumed.reached(way, opened, closing, cx) * (1. - closing.at(way.leave, Duration::ZERO, Travel::Tone, window, cx)),
		(false, _, None) => 0.,
	}
}

/// How far a sheet has grown down (`0..=1`) and its opacity (`0..=1`). It grows open and leaves by
/// fading at the height it had reached. Under reduced motion it does not grow: it fades in and out
/// at its full height.
fn sheet_motion(phase: &PopupPhase, window: &mut Window, cx: &App) -> (f32, f32) {
	let (enter, leave) = {
		let moves = &cx.look().moves;
		(moves.dialog.enter, moves.pop.leave)
	};
	if cx.reduce_motion() {
		return (1., hang_share(phase, enter, window, cx));
	}
	let grow = Way { enter, leave, travel: Travel::Place, start: 0., fades: false };
	let seen = Way { travel: Travel::Tone, start: 1., fades: true, ..grow };
	match (phase.open, phase.opened, phase.closing) {
		(true, Some(opened), _) => {
			// Opened again while it left, it grows on from its height and comes back from its opacity.
			(blend(phase.resumed.drawn(grow, cx), opened.at(enter, Duration::ZERO, Travel::Place, window, cx)), blend(phase.resumed.drawn(seen, cx), opened.at(enter, Duration::ZERO, Travel::Tone, window, cx)))
		}
		(true, None, _) => (1., 1.),
		(false, opened, Some(closing)) => (phase.resumed.reached(grow, opened, closing, cx), phase.resumed.reached(seen, opened, closing, cx) * (1. - closing.at(leave, Duration::ZERO, Travel::Tone, window, cx))),
		(false, _, None) => (1., 0.),
	}
}
