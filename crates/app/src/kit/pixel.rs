//! Shared surface material, rounded corners, smooth scroll-edge fades, and tonal tracks.
//! Every sheet, pop-up, well, key, scroll edge, and meter uses these primitives for cohesive
//! tonal elevation without pixel steps, heavy bottom lips, or 1 px hairlines.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, BoxShadow, Hsla, Pixels, Window, div, fill, hsla, point, px, size};

/// Corner radius for sheets, pop-ups, menus, and dialogs (8 px).
pub(crate) const SHEET_STEP: f32 = 8.;
/// Corner radius for keys, fields, chips, and recessed wells (6 px).
const CONTROL_RADIUS: f32 = 6.;
/// Legacy nook size constant kept for callers that size corner overlays.
pub(crate) const NOOK_SIZE: f32 = 8.;
/// Depth of a smooth scroll-edge fade band in points.
pub(crate) const DITHER_BAND: f32 = 24.;
/// Number of alpha strips in a smooth scroll-edge fade band.
const FADE_STRIPS: usize = 12;

/// Orientation of a concave inner corner where two dark chrome edges meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NookKind {
	/// Edge above and edge on the right.
	TopRight,
	/// Edge above and edge on the left.
	TopLeft,
	/// Edge below and edge on the right.
	BottomRight,
}

/// Which edge of a scrolling box fades into the surface behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DitherEdge {
	Top,
	Bottom,
	Left,
	Right,
}

/// The sheet edge a filled block sits flush against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SheetEdge {
	/// Down the sheet's left side.
	Left,
	/// Across the sheet's top, as a narrow layout's strip.
	Top,
}

/// Page backdrop: clean solid canvas with no dot-grid texture.
pub(crate) fn dot_grid_backdrop(_fg: Hsla) -> AnyElement {
	div().into_any_element()
}

/// Smooth rounded elevated sheet backdrop (`8 px` corners, clean tonal fill, optional subtle `2 px`
/// bottom accent bar when tinted for a space).
pub(crate) fn sheet_backdrop(fill_color: Hsla, accent: Option<Hsla>) -> AnyElement {
	let strip = accent.map(|color| div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(color));
	div()
		.absolute()
		.inset_0()
		.rounded(px(SHEET_STEP))
		.overflow_hidden()
		.bg(fill_color)
		.children(strip)
		.into_any_element()
}

/// Smooth rounded sheet backdrop with clean tonal fill and no bottom lip.
pub(crate) fn stepped_sheet_backdrop(fill_color: Hsla, _lip: Hsla) -> AnyElement {
	sheet_backdrop(fill_color, None)
}

/// The fill of a block flush on a sheet's edge, matching the sheet's `8 px` rounded outer corners.
pub(crate) fn sheet_edge_fill(color: Hsla, edge: SheetEdge) -> AnyElement {
	let base = div().absolute().inset_0().bg(color);
	match edge {
		SheetEdge::Left => base.rounded_tl(px(SHEET_STEP)).rounded_bl(px(SHEET_STEP)).into_any_element(),
		SheetEdge::Top => base.rounded_tl(px(SHEET_STEP)).rounded_tr(px(SHEET_STEP)).into_any_element(),
	}
}

/// Smooth rounded pop-up, menu, or dialog backdrop with per-corner radii `[tl, tr, br, bl]`
/// (`8 px` when rounded, `0 px` on flush hanging edges), subtle shadow elevation, and optional
/// `2 px` tonal rim when floating.
pub(crate) fn stepped_popup_backdrop(fill_color: Hsla, rim: Option<Hsla>, corners: [f32; 4]) -> AnyElement {
	let [tl, tr, br, bl] = corners.map(|c| if c > 0. { px(c.max(SHEET_STEP)) } else { px(0.) });
	let floating = rim.is_some();
	let shadow = BoxShadow {
		color: hsla(0., 0., 0., if floating { 0.44 } else { 0.36 }),
		offset: point(px(0.), px(8.)),
		blur_radius: px(if floating { 24. } else { 18. }),
		spread_radius: px(0.),
		inset: false,
	};
	let mut box_ = div()
		.absolute()
		.inset_0()
		.rounded_tl(tl)
		.rounded_tr(tr)
		.rounded_br(br)
		.rounded_bl(bl)
		.bg(fill_color)
		.shadow(vec![shadow]);
	if let Some(rim_color) = rim {
		box_ = box_.border_2().border_color(rim_color);
	}
	box_.into_any_element()
}

/// Concave corner nook retired in favor of clean straight bar edges.
pub(crate) fn nook(_kind: NookKind, _color: Hsla) -> AnyElement {
	div().into_any_element()
}

/// Smooth `6 px` rounded container backdrop with an optional `2 px` border (fields, wells,
/// keycaps, chips, and space tiles).
pub(crate) fn notched_backdrop(fill_color: Hsla, inset_border: Option<Hsla>) -> AnyElement {
	let mut box_ = div().absolute().inset_0().rounded(px(CONTROL_RADIUS)).bg(fill_color);
	if let Some(border) = inset_border {
		box_ = box_.border_2().border_color(border);
	}
	box_.into_any_element()
}

/// Smooth `6 px` rounded tonal key surface with no bottom lip or outer border.
pub(crate) fn stepped_key_backdrop(fill_color: Hsla, _lip_color: Hsla, _lip_h: f32) -> AnyElement {
	div().absolute().inset_0().rounded(px(CONTROL_RADIUS)).bg(fill_color).into_any_element()
}

/// Alpha share for strip `index` (0 at the outer edge, `strips - 1` innermost) using a smooth
/// ease-out fade from opaque surface to transparent.
fn fade_alpha(index: usize, strips: usize) -> f32 {
	if strips == 0 {
		return 0.;
	}
	let t = 1. - ((index as f32 + 0.5) / strips as f32);
	t * t
}

/// Paints a smooth alpha gradient fade in `surface` along `edge` of `bounds`, `DITHER_BAND` deep
/// or as deep as `bounds` allows.
pub(crate) fn paint_dither(bounds: Bounds<Pixels>, edge: DitherEdge, surface: Hsla, window: &mut Window, _cx: &mut App) {
	let upright = matches!(edge, DitherEdge::Left | DitherEdge::Right);
	let far = matches!(edge, DitherEdge::Bottom | DitherEdge::Right);
	let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let (depth_px, along_px) = if upright { (w.min(DITHER_BAND), h) } else { (h.min(DITHER_BAND), w) };
	if depth_px <= 0. || along_px <= 0. || surface.a <= 0. {
		return;
	}
	let origin = match edge {
		DitherEdge::Right => bounds.origin + point(px(w - depth_px), px(0.)),
		DitherEdge::Bottom => bounds.origin + point(px(0.), px(h - depth_px)),
		DitherEdge::Top | DitherEdge::Left => bounds.origin,
	};
	let step = depth_px / FADE_STRIPS as f32;
	for i in 0..FADE_STRIPS {
		let alpha = surface.a * fade_alpha(i, FADE_STRIPS);
		if alpha <= 0.002 {
			continue;
		}
		let color = Hsla { a: alpha, ..surface };
		let offset = if far { depth_px - ((i + 1) as f32) * step } else { (i as f32) * step };
		let rect = if upright {
			Bounds::new(origin + point(px(offset), px(0.)), size(px(step + 0.5), px(along_px)))
		} else {
			Bounds::new(origin + point(px(0.), px(offset)), size(px(along_px), px(step + 0.5)))
		};
		window.paint_quad(fill(rect, color));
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
		assert!(outer > mid && mid > inner && inner > 0., "fade should decrease monotonically: outer={outer}, mid={mid}, inner={inner}");
		assert!(outer > 0.85 && inner < 0.05, "outer edge should nearly match surface and inner edge should vanish");
	}
}
