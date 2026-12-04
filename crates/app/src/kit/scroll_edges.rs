//! A scrolling region whose clipped edges dissolve in a crisp 2 px ordered 4×4 Bayer dither into
//! the surface behind it. A vertical one keeps a gutter beside it for its thin 8 px scrollbar, so
//! the bar never lies on what it scrolls.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, Hsla, Pixels, Point, ScrollHandle, TestSupportExt as _, canvas, div, px};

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

/// The room a scroller keeps inside its own content at its top and foot. Hidden past an edge, it
/// is only room, with nothing to read, so the edge shows no band until more than it is hidden.
#[derive(Clone, Copy, Default)]
pub(crate) struct EndRoom {
	pub(crate) top: Pixels,
	pub(crate) bottom: Pixels,
}

/// The vertical region `scrolling`, tracked by `handle`, with the dither bands of `edge_fades`
/// over it and its scrollbar in a gutter on its right, which hides itself while nothing overflows.
#[track_caller]
pub(crate) fn with_edge_fades(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla) -> Div {
	with_edge_fades_past(scrolling, handle, surface, EndRoom::default())
}

/// `with_edge_fades` for a region whose content keeps `room` at its top and foot.
#[track_caller]
pub(crate) fn with_edge_fades_past(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla, room: EndRoom) -> Div {
	let shown = div().relative().flex().flex_col().flex_1().min_w_0().min_h_0().child(scrolling).child(fades(handle, surface, room));
	let gutter = div().id(reg(SCROLL_TRACK)).relative().flex_none().w(px(SCROLL_GUTTER)).vertical_scrollbar(handle).test_support();
	div().flex().flex_row().min_h_0().child(shown).child(gutter)
}

/// A dither band in `surface` on each edge of the region tracked by `handle` that has content
/// clipped beyond it, laid over the region (absolute, filling its holder).
pub(crate) fn edge_fades(handle: &ScrollHandle, surface: Hsla) -> AnyElement {
	fades(handle, surface, EndRoom::default())
}

fn fades(handle: &ScrollHandle, surface: Hsla, room: EndRoom) -> AnyElement {
	let handle = handle.clone();
	canvas(
		|_, _, _| {},
		move |bounds, (), window, cx| {
			// Read while painting, after this frame's layout has set them, so a band is never a frame late.
			for (edge, clipped) in cut_edges(handle.offset(), handle.max_offset(), room) {
				if clipped {
					paint_dither(bounds, edge, surface, window, cx);
				}
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Which edges hide content, for a scroll at `offset` of at most `max`: more than the edge's end
/// room (and a point of slack) lies beyond it.
pub(crate) fn cut_edges(offset: Point<Pixels>, max: Point<Pixels>, room: EndRoom) -> [(DitherEdge, bool); 4] {
	let cut = |beyond: Pixels, room: Pixels| beyond > room + px(1.);
	[
		(DitherEdge::Top, cut(-offset.y, room.top)),
		(DitherEdge::Bottom, cut(max.y + offset.y, room.bottom)),
		(DitherEdge::Left, cut(-offset.x, px(0.))),
		(DitherEdge::Right, cut(max.x + offset.x, px(0.))),
	]
}

#[cfg(test)]
mod tests {
	use gpui_kit::{point, px};

	use super::*;

	fn shows(edges: [(DitherEdge, bool); 4]) -> (bool, bool) {
		(edges[0].1, edges[1].1)
	}

	#[test]
	fn an_edge_shows_a_band_only_past_its_end_room() {
		let room = EndRoom { top: px(20.), bottom: px(40.) };
		let max = point(px(0.), px(300.));
		assert_eq!(shows(cut_edges(point(px(0.), px(0.)), max, room)), (false, true), "at the top, the foot hides content");
		assert_eq!(shows(cut_edges(point(px(0.), px(-20.)), max, room)), (false, true), "only the top's room is hidden");
		assert_eq!(shows(cut_edges(point(px(0.), px(-22.)), max, room)), (true, true), "past the top's room, content is hidden");
		assert_eq!(shows(cut_edges(point(px(0.), px(-260.)), max, room)), (true, false), "only the foot's room is hidden");
		assert_eq!(shows(cut_edges(point(px(0.), px(-258.)), max, room)), (true, true), "more than the foot's room is hidden");
		assert_eq!(shows(cut_edges(point(px(0.), px(-150.)), max, EndRoom::default())), (true, true), "no room: any hidden point is content");
		assert_eq!(shows(cut_edges(point(px(0.), px(0.)), point(px(0.), px(1.)), EndRoom::default())), (false, false), "a point of slack");
	}
}
