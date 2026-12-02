//! A scrolling region whose clipped edges dissolve in a crisp 2 px ordered 4×4 Bayer dither into
//! the surface behind it. A vertical one keeps a gutter beside it for its thin 8 px scrollbar, so
//! the bar never lies on what it scrolls.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, Hsla, Pixels, ScrollHandle, TestSupportExt as _, canvas, div, px};

use super::pixel::{DitherEdge, paint_dither};
use super::reg;

/// The scrollbar's width, which the theme gives every bar.
pub(crate) const SCROLLBAR_W: f32 = 8.;

/// The width kept beside a vertical scrolling region for its scrollbar, which lies at the
/// gutter's right, 4 px clear of the content. A caller inside a padded sheet takes it out of
/// the padding with a negative right margin, so the content keeps its width.
pub(crate) const SCROLL_GUTTER: f32 = 12.;

/// The id of the gutter, which the layout check reads as the scrollbar's track.
pub(crate) const SCROLL_TRACK: &str = "scroll-track";

/// The vertical region `scrolling`, tracked by `handle`, with the dither bands of `edge_fades`
/// over it and its scrollbar in a gutter on its right, which hides itself while nothing overflows.
#[track_caller]
pub(crate) fn with_edge_fades(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla) -> Div {
	let shown = div().relative().flex().flex_col().flex_1().min_w_0().min_h_0().child(scrolling).child(edge_fades(handle, surface));
	let gutter = div().id(reg(SCROLL_TRACK)).relative().flex_none().w(px(SCROLL_GUTTER)).vertical_scrollbar(handle).test_support();
	div().flex().flex_row().min_h_0().child(shown).child(gutter)
}

/// A dither band in `surface` on each edge of the region tracked by `handle` that has content
/// clipped beyond it, laid over the region (absolute, filling its holder).
pub(crate) fn edge_fades(handle: &ScrollHandle, surface: Hsla) -> AnyElement {
	let handle = handle.clone();
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			// Read while painting, after this frame's layout has set them, so a band is never a frame late.
			let (offset, max) = (handle.offset(), handle.max_offset());
			let cut = |beyond: Pixels| beyond > px(1.);
			let edges = [
				(DitherEdge::Top, cut(-offset.y)),
				(DitherEdge::Bottom, cut(max.y + offset.y)),
				(DitherEdge::Left, cut(-offset.x)),
				(DitherEdge::Right, cut(max.x + offset.x)),
			];
			for (edge, clipped) in edges {
				if clipped {
					paint_dither(bounds, edge, surface, window);
				}
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}
