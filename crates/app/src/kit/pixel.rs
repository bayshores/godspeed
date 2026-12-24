//! Shared backdrops, rounded corners, scroll-edge fades and tonal tracks, so every sheet, pop-up,
//! well, key, scroll edge and meter is drawn the same way.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Hsla, Pixels, Window, div, fill, point, px};

use super::backdrop::Drawn;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::motion::on_a_pixel;

/// Corner radius for sheets, pop-ups and menus: a menu's 12 px rows inside its 6 px padding.
pub(crate) const SHEET_STEP: f32 = 18.;
/// Corner radius for keys, fields, chips, and recessed wells.
const CONTROL_RADIUS: f32 = 10.;
/// Depth of a smooth scroll-edge fade band in points.
pub(crate) const DITHER_BAND: f32 = 24.;
/// Number of alpha strips in a smooth scroll-edge fade band.
const FADE_STRIPS: usize = 12;

/// Which edge of a scrolling box fades into the surface behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DitherEdge {
	Top,
	Bottom,
	Left,
	Right,
}

/// A sheet's plain fill, with the sheet's `SHEET_STEP` corners.
pub(crate) fn sheet_backdrop(fill_color: Hsla) -> AnyElement {
	div().absolute().inset_0().rounded(px(SHEET_STEP)).bg(fill_color).into_any_element()
}

/// A pop-up, menu or dialog, round at all four corners, even where it hangs from the bar: the
/// window's background inside it, then the panel's glass in `fill`, its rim and its shadow.
pub(crate) fn popup_backdrop(fill_color: Hsla, cx: &App) -> AnyElement {
	popup_backdrop_at(fill_color, 1., cx)
}

/// `popup_backdrop` fading at `opacity` (`0..=1`) as one composited surface.
pub(crate) fn popup_backdrop_at(fill_color: Hsla, opacity: f32, cx: &App) -> AnyElement {
	super::glass::over_words_at(Glass { fill: fill_color, radius: px(SHEET_STEP), ..cx.look().tokens.glass.panel }, opacity)
}

/// The fill of a row in a menu or a pop-up's list, rounded by `radius`, the look's `radius.row`.
pub(crate) fn row_backdrop(fill_color: Hsla, radius: Pixels) -> AnyElement {
	div().absolute().inset_0().rounded(radius).bg(fill_color).into_any_element()
}

/// How much of a key's frost a picked row lays: enough that its words read over the brightest
/// picture, and little enough that the white under the pointer, lit behind the rows, shows through.
const PICKED_ROW_FROST: f32 = 0.8;

/// The picked row of a menu or a pop-up's list, `shown` from 0 to 1: a key's glass with its lit
/// edge in the white of every picked part, so it is never taken for the plain white under the
/// pointer.
pub(crate) fn picked_row_backdrop(shown: f32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let picked = tokens.picked_glass(tokens.radius.row);
	let glass = Glass { frost: picked.frost.map(|frost| frost.opacity(PICKED_ROW_FROST)), ..picked };
	div().absolute().inset_0().opacity(shown).child(super::glass::backdrop(glass)).into_any_element()
}

/// Smooth `CONTROL_RADIUS` rounded container backdrop with an optional `2 px` border (fields, wells,
/// keycaps, chips, and space tiles).
pub(crate) fn notched_backdrop(fill_color: Hsla, inset_border: Option<Hsla>) -> AnyElement {
	let mut box_ = div().absolute().inset_0().rounded(px(CONTROL_RADIUS)).bg(fill_color);
	if let Some(border) = inset_border {
		box_ = box_.border_2().border_color(border);
	}
	box_.into_any_element()
}

/// Strips at the outer edge that are the surface whole, so no letter reaches the edge and no
/// straight cut shows there.
const SOLID_STRIPS: usize = 3;

/// Alpha share for strip `index` (0 at the outer edge, `strips - 1` innermost): the surface whole
/// for the outer `SOLID_STRIPS`, then a smooth ease-out fade to transparent.
fn fade_alpha(index: usize, strips: usize) -> f32 {
	if strips <= SOLID_STRIPS {
		return 0.;
	}
	let t = 1. - index.saturating_sub(SOLID_STRIPS - 1) as f32 / (strips - SOLID_STRIPS) as f32;
	t * t
}

/// Paints a smooth alpha gradient fade in an opaque `surface` along `edge` of `bounds`,
/// `DITHER_BAND` deep or as deep as `bounds` allows, at `amount` (0 to 1) of its strength.
pub(crate) fn paint_dither(bounds: Bounds<Pixels>, edge: DitherEdge, (surface, amount): (Hsla, f32), window: &mut Window) {
	// Strips of a see-through glass fill would stack into a darker band, so a scroller over glass
	// ends hard; only one over an opaque surface (a printed page) fades.
	if surface.a < 1. {
		return;
	}
	fade_strips(bounds, edge, window.scale_factor(), |strip, share| window.paint_quad(fill(strip, Hsla { a: share * amount, ..surface })));
}

/// Fades `edge` of `bounds` into the glass of the panel it lies in, as a part over words draws it.
/// Each strip is that surface again, as black as it is there, at its share (of `amount`, 0 to 1), so
/// none stacks into a band.
pub(crate) fn paint_panel_fade(bounds: Bounds<Pixels>, edge: DitherEdge, (drawn, amount): (&Drawn, f32), window: &mut Window) {
	fade_strips(bounds, edge, window.scale_factor(), |strip, share| super::backdrop::paint_panel_seen(strip, px(0.), drawn, super::glass::panel_black(strip.center()), share * amount, window));
}

/// `paint_panel_fade` for a box in a tile of its own `fill` on what `under` names.
pub(crate) fn paint_tile_fade(bounds: Bounds<Pixels>, edge: DitherEdge, (drawn, under, fill): (&Drawn, TileUnder, Hsla), amount: f32, window: &mut Window) {
	fade_strips(bounds, edge, window.scale_factor(), |strip, share| {
		let black = match under {
			TileUnder::Panel => super::glass::panel_black(strip.center()),
			TileUnder::Window => 0.,
		};
		let (ground, tile) = tile_alphas(share * amount, fill.a);
		super::backdrop::paint_panel_seen(strip, px(0.), drawn, black, ground, window);
		window.paint_quad(gpui_kit::fill(strip, Hsla { a: tile, ..fill }));
	});
}

/// What a tile's own fill lies on.
#[derive(Clone, Copy)]
pub(crate) enum TileUnder {
	Panel,
	/// The window's own background, with no panel between.
	Window,
}

/// How strong to paint a tile's ground and then its fill of alpha `fill`, so that the two together
/// cover `share` of what is there and leave the tile as it is.
fn tile_alphas(share: f32, fill: f32) -> (f32, f32) {
	let tile = share * fill;
	(if tile < 1. { share * (1. - fill) / (1. - tile) } else { 0. }, tile)
}

/// The strips of a fade along `edge` of `bounds`, each with its share of the surface, the outer
/// one first. They meet on whole pixels of a screen at `scale`: two over one row of pixels would
/// draw a line there.
fn fade_strips(bounds: Bounds<Pixels>, edge: DitherEdge, scale: f32, mut paint: impl FnMut(Bounds<Pixels>, f32)) {
	let upright = matches!(edge, DitherEdge::Left | DitherEdge::Right);
	let far = matches!(edge, DitherEdge::Bottom | DitherEdge::Right);
	let depth = if upright { bounds.size.width } else { bounds.size.height }.min(px(DITHER_BAND));
	if depth <= px(0.) {
		return;
	}
	let outer = match edge {
		DitherEdge::Top => bounds.top(),
		DitherEdge::Bottom => bounds.bottom(),
		DitherEdge::Left => bounds.left(),
		DitherEdge::Right => bounds.right(),
	};
	// Where strip `index` starts, counted from the outer edge, which stays where the box ends.
	let line = |index: usize| {
		let in_by = depth * (index as f32 / FADE_STRIPS as f32);
		if index == 0 { outer } else { on_a_pixel(if far { outer - in_by } else { outer + in_by }, scale) }
	};
	for index in 0..FADE_STRIPS {
		let share = fade_alpha(index, FADE_STRIPS);
		let (a, b) = (line(index), line(index + 1));
		if share <= 0.002 || a == b {
			continue;
		}
		let (from, to) = (a.min(b), a.max(b));
		let strip = if upright {
			Bounds::from_corners(point(from, bounds.top()), point(to, bounds.bottom()))
		} else {
			Bounds::from_corners(point(bounds.left(), from), point(bounds.right(), to))
		};
		paint(strip, share);
	}
}

/// Smooth rounded tonal track for progress bars and meters.
pub(crate) fn quarter_tone_track(color: Hsla) -> AnyElement {
	div().size_full().rounded(px(3.)).bg(color.opacity(0.28)).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn scroll_fade_is_strongest_at_the_outer_edge_and_fades_inward() {
		let outer = fade_alpha(0, FADE_STRIPS);
		let mid = fade_alpha(FADE_STRIPS / 2, FADE_STRIPS);
		let inner = fade_alpha(FADE_STRIPS - 1, FADE_STRIPS);
		assert!(outer > mid && mid > inner, "fade should decrease monotonically: outer={outer}, mid={mid}, inner={inner}");
		assert!(outer == 1. && fade_alpha(SOLID_STRIPS - 1, FADE_STRIPS) == 1. && inner < 0.05, "the outer strips should be the surface whole, so no letter reaches the edge, and the inner edge should vanish");
	}
}
