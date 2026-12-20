//! Shared backdrops, rounded corners, scroll-edge fades and tonal tracks, so every sheet, pop-up,
//! well, key, scroll edge and meter is drawn the same way.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Hsla, Pixels, Window, div, fill, point, px, size};

use super::backdrop::Drawn;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;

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
	fade_strips(bounds, edge, |strip, share| window.paint_quad(fill(strip, Hsla { a: share * amount, ..surface })));
}

/// Fades `edge` of `bounds` into the panel's glass as a part over words draws it. Each strip is
/// that surface again at its share (of `amount`, 0 to 1), so none stacks into a band.
pub(crate) fn paint_panel_fade(bounds: Bounds<Pixels>, edge: DitherEdge, (drawn, amount): (&Drawn, f32), window: &mut Window) {
	fade_strips(bounds, edge, |strip, share| super::backdrop::paint_panel_seen(strip, px(0.), drawn, crate::look::ground::PANEL_SEEN, share * amount, window));
}

/// The strips of a fade along `edge` of `bounds`, each with its share of the surface, the outer
/// one first.
fn fade_strips(bounds: Bounds<Pixels>, edge: DitherEdge, mut paint: impl FnMut(Bounds<Pixels>, f32)) {
	let upright = matches!(edge, DitherEdge::Left | DitherEdge::Right);
	let far = matches!(edge, DitherEdge::Bottom | DitherEdge::Right);
	let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let (depth_px, along_px) = if upright { (w.min(DITHER_BAND), h) } else { (h.min(DITHER_BAND), w) };
	if depth_px <= 0. || along_px <= 0. {
		return;
	}
	let origin = match edge {
		DitherEdge::Right => bounds.origin + point(px(w - depth_px), px(0.)),
		DitherEdge::Bottom => bounds.origin + point(px(0.), px(h - depth_px)),
		DitherEdge::Top | DitherEdge::Left => bounds.origin,
	};
	let step = depth_px / FADE_STRIPS as f32;
	for i in 0..FADE_STRIPS {
		let share = fade_alpha(i, FADE_STRIPS);
		if share <= 0.002 {
			continue;
		}
		let offset = if far { depth_px - ((i + 1) as f32) * step } else { (i as f32) * step };
		let rect = if upright {
			Bounds::new(origin + point(px(offset), px(0.)), size(px(step + 0.5), px(along_px)))
		} else {
			Bounds::new(origin + point(px(0.), px(offset)), size(px(along_px), px(step + 0.5)))
		};
		paint(rect, share);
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
