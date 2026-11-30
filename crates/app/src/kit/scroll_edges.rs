//! A scrolling region whose clipped edges dissolve in a crisp 2 px ordered 4×4 Bayer dither into
//! the surface behind it, paired with a thin 8 px square vertical scrollbar when scrollable.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{Div, Hsla, ScrollHandle, div, px};

use super::pixel::{DITHER_BAND, DitherEdge, dither_strip};

/// The region `scrolling`, tracked by `handle`, with a crisp 2 px Bayer dither band in `surface`
/// on every edge that has clipped content beyond it and a thin vertical scrollbar when overflowed.
#[track_caller]
pub(crate) fn with_edge_fades(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla) -> Div {
	let offset = handle.offset();
	let max = handle.max_offset();
	let scrollable_y = max.y > px(1.);
	let above = -offset.y > px(1.);
	let below = max.y + offset.y > px(1.);
	let left = -offset.x > px(1.);
	let right = max.x + offset.x > px(1.);
	div()
		.relative()
		.flex()
		.flex_col()
		.w_full()
		.min_h_0()
		.child(scrolling)
		.children(above.then(|| div().absolute().top_0().left_0().right_0().h(px(DITHER_BAND)).child(dither_strip(DitherEdge::Top, surface))))
		.children(below.then(|| div().absolute().bottom_0().left_0().right_0().h(px(DITHER_BAND)).child(dither_strip(DitherEdge::Bottom, surface))))
		.children(left.then(|| div().absolute().top_0().bottom_0().left_0().w(px(DITHER_BAND)).child(dither_strip(DitherEdge::Left, surface))))
		.children(right.then(|| div().absolute().top_0().bottom_0().right_0().w(px(DITHER_BAND)).child(dither_strip(DitherEdge::Right, surface))))
		.when(scrollable_y, |el| el.vertical_scrollbar(handle))
}
