//! A scrolling region whose clipped edges fade into an opaque surface behind it, into the
//! panel's glass of a part over words, into a tile there or on the window's own background, or into
//! the glass of a sheet on that background, and end hard over any other glass. A vertical
//! one keeps a gutter beside it for its thin 8 px scrollbar, so the bar never lies on what it scrolls.
//! A fade comes in as the scroll leaves an edge and goes out as it reaches it, on the look's key
//! move, and asks for frames only while it does.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, ElementId, Hsla, Pixels, Point, ScrollHandle, TestSupportExt as _, canvas, div, px};

use super::pixel::{DITHER_BAND, DitherEdge, TileUnder, paint_dither, paint_panel_fade, paint_tile_fade};
use super::reg;
use crate::look::ActiveLook as _;
use crate::look::ground::Backdrop;
use crate::motion::{Travel, scroll, to};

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

/// Where a view `height` tall and scrolled down by `scrolled` goes so that what lies from `top` to
/// `bottom` in it is whole in sight, clear of the fades at its ends where it has room for that, or
/// `None` where it already is.
pub(crate) fn clear_of_fades((top, bottom): (Pixels, Pixels), scrolled: Pixels, height: Pixels) -> Option<Pixels> {
	let fade = px(DITHER_BAND).min((height - (bottom - top)) / 2.).max(px(0.));
	scroll::in_sight((top - fade, bottom + fade), scrolled, height).map(|to| to.max(px(0.))).filter(|to| *to != scrolled)
}

/// The vertical region `scrolling`, tracked by `handle`, with the dither bands of `fades`
/// over it and its scrollbar in a gutter on its right, which hides itself while nothing overflows.
#[track_caller]
pub(crate) fn with_edge_fades(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla) -> Div {
	with_edge_fades_past(scrolling, handle, surface, EndRoom::default())
}

/// `with_edge_fades` for a region whose content keeps `room` at its top and foot.
#[track_caller]
pub(crate) fn with_edge_fades_past(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla, room: EndRoom) -> Div {
	faded(scrolling, handle, FadeInto::Surface(surface), room)
}

/// `with_edge_fades` for a region in a part over words (a dialog, a sheet over the page, a
/// pop-up), whose edges fade into that part's own glass.
#[track_caller]
pub(crate) fn with_panel_fades(scrolling: impl IntoElement, handle: &ScrollHandle) -> Div {
	faded(scrolling, handle, FadeInto::Panel, EndRoom::default())
}

/// `with_edge_fades_past` for a region on a sheet of the panel's glass (the reading column), whose
/// edges fade into that glass, so letters dissolve before an edge in every look that paints one.
#[track_caller]
pub(crate) fn with_sheet_fades_past(scrolling: impl IntoElement, handle: &ScrollHandle, room: EndRoom) -> Div {
	faded(scrolling, handle, FadeInto::Sheet, room)
}

/// The region `scrolling` in a part over words with its fades alone, for a part whose padding
/// leaves no room for a scrollbar clear of its edge.
#[track_caller]
pub(crate) fn under_panel_fades(scrolling: impl IntoElement, handle: &ScrollHandle) -> Div {
	shown(scrolling, handle, FadeInto::Panel, EndRoom::default())
}

/// `under_panel_fades` for a region in a tile of its own `fill` on that part. The tile's corners are
/// round and a fade's ends are square, so the region stands in from them.
#[track_caller]
pub(crate) fn under_tile_fades(scrolling: impl IntoElement, handle: &ScrollHandle, fill: Hsla) -> Div {
	shown(scrolling, handle, FadeInto::Tile(TileUnder::Panel, fill), EndRoom::default())
}

/// `under_tile_fades` for a region whose `fill` lies on the window's own background.
#[track_caller]
pub(crate) fn under_strip_fades(scrolling: impl IntoElement, handle: &ScrollHandle, fill: Hsla) -> Div {
	shown(scrolling, handle, FadeInto::Tile(TileUnder::Window, fill), EndRoom::default())
}

/// `under_panel_fades` for a region in a part that stands on the window's own background, as the
/// sidebar does beside the page.
#[track_caller]
pub(crate) fn under_sheet_fades(scrolling: impl IntoElement, handle: &ScrollHandle) -> Div {
	shown(scrolling, handle, FadeInto::Sheet, EndRoom::default())
}

/// What a region's clipped edges fade into.
#[derive(Clone, Copy)]
enum FadeInto {
	Surface(Hsla),
	Panel,
	/// The panel's glass over the window's own background, which a look that lets the desktop
	/// show through cannot be painted back over: its edges end hard.
	Sheet,
	/// A tile of this fill. One on the window's own background ends hard where a sheet does.
	Tile(TileUnder, Hsla),
}

impl FadeInto {
	/// Whether it draws the window's own background again, which cannot be done over the desktop.
	fn on_window(self) -> bool {
		matches!(self, Self::Sheet | Self::Tile(TileUnder::Window, _))
	}
}

#[track_caller]
fn faded(scrolling: impl IntoElement, handle: &ScrollHandle, into: FadeInto, room: EndRoom) -> Div {
	let shown = shown(scrolling, handle, into, room);
	let gutter = div().id(reg(SCROLL_TRACK)).relative().flex_none().w(px(SCROLL_GUTTER)).vertical_scrollbar(handle).test_support();
	div().flex().flex_row().min_h_0().child(shown).child(gutter)
}

#[track_caller]
fn shown(scrolling: impl IntoElement, handle: &ScrollHandle, into: FadeInto, room: EndRoom) -> Div {
	div().relative().flex().flex_col().flex_1().min_w_0().min_h_0().child(scrolling).child(fades(handle, into, room))
}

/// A band of what `into` names on each edge of the region tracked by `handle` that has content clipped
/// beyond it, laid over the region (absolute, filling its holder). A band is named by where the
/// region is drawn in the code, so two regions drawn from one place in the same part would share
/// their bands.
#[track_caller]
fn fades(handle: &ScrollHandle, into: FadeInto, room: EndRoom) -> AnyElement {
	let handle = handle.clone();
	let at = std::panic::Location::caller();
	let id = ElementId::Name(format!("edge-fades:{}:{}:{}", at.file(), at.line(), at.column()).into());
	canvas(
		|_, _, _| {},
		move |bounds, (), window, cx| {
			// Read while painting, after this frame's layout has set them, so a band is never a frame late.
			let cut = cut_edges(handle.offset(), handle.max_offset(), room);
			let fade = cx.look().moves.key;
			let over_desktop = matches!(cx.look().backdrop, Backdrop::SeeThrough);
			if over_desktop && into.on_window() {
				return;
			}
			let drawn = super::backdrop::drawn(cx);
			window.with_element_namespace(id.clone(), |window| {
				for (edge, clipped) in cut {
					let amount = to(edge_name(edge), f32::from(clipped), fade, Travel::Tone, window, cx);
					if amount <= 0. {
						continue;
					}
					match into {
						FadeInto::Surface(surface) => paint_dither(bounds, edge, (surface, amount), window),
						FadeInto::Panel | FadeInto::Sheet => paint_panel_fade(bounds, edge, (&drawn, amount), window),
						FadeInto::Tile(under, fill) => paint_tile_fade(bounds, edge, (&drawn, under, fill), amount, window),
					}
				}
			});
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

fn edge_name(edge: DitherEdge) -> &'static str {
	match edge {
		DitherEdge::Top => "top",
		DitherEdge::Bottom => "bottom",
		DitherEdge::Left => "left",
		DitherEdge::Right => "right",
	}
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
