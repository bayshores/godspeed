//! Room at the foot of a page's scroll, as tall as the corner cards over the window's bottom right,
//! so a page's last row can always scroll out from under them. The cards measure themselves each
//! frame; with no card up the room is nothing.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Global, Pixels, Window, canvas, div, px};

/// How tall the corner cards stand, with the room under them, as last measured.
#[derive(Default)]
struct CornerRoom(Pixels);

impl Global for CornerRoom {}

/// Measures the corner cards it is laid over, and asks for one more frame when their height changes,
/// so the page drawn before them takes the new room.
pub(crate) fn measure(margin: Pixels) -> AnyElement {
	canvas(
		move |bounds, window, cx| {
			let room = bounds.size.height + margin;
			if cx.try_global::<CornerRoom>().is_none_or(|kept| kept.0 != room) {
				cx.set_global(CornerRoom(room));
				redraw(window);
			}
		},
		|_, (), _, _| {},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Forgets the cards' height once none is up.
pub(crate) fn clear(window: &Window, cx: &mut App) {
	if cx.try_global::<CornerRoom>().is_some_and(|kept| kept.0 > px(0.)) {
		cx.set_global(CornerRoom::default());
		redraw(window);
	}
}

/// A refresh asked for while a frame is drawing is dropped, so it waits for the next frame.
fn redraw(window: &Window) {
	window.on_next_frame(|window, _| window.refresh());
}

/// How tall the corner cards stand, with the room under them; nothing with no card up.
pub(crate) fn height(cx: &App) -> Pixels {
	cx.try_global::<CornerRoom>().map_or(px(0.), |kept| kept.0)
}

/// The empty room a page's scroll ends with.
pub(crate) fn foot(cx: &App) -> Div {
	div().flex_none().w_full().h(height(cx))
}
