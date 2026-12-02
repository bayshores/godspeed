//! Pixel-stepped material, corners, nooks and ordered half-tone helpers drawn directly as quads.
//! Every sheet, pop-up, well, key, dissolving scroll edge and progress track uses these crisp
//! pixel geometries instead of smooth rounded corners, soft blurs or thin 1 px outlines.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, Hsla, Pixels, Window, canvas, div, fill, point, px, size};

/// Step size for a sheet or pop-up corner: two 4 px steps cut 8 px from each corner.
pub(crate) const SHEET_STEP: f32 = 4.;
/// Step size for small notched boxes: fields, switches, segmented wells and tags.
const NOTCH_STEP: f32 = 2.;
/// Step size for plate keys.
const KEY_STEP: f32 = 3.;
/// Side length of an inner concave corner nook (two 4 px steps).
pub(crate) const NOOK_SIZE: f32 = 8.;
/// Depth of a dissolving scroll-edge dither band.
pub(crate) const DITHER_BAND: f32 = 24.;
/// Size of one ordered dither cell in points.
const DITHER_CELL: f32 = 2.;
/// Kept share of content (in sixteenths) in each quarter of a dissolving band, from edge inward.
const DITHER_STEPS: [u8; 4] = [2, 4, 8, 12];
/// Standard 4×4 Bayer threshold matrix used for every half-tone dissolve and dotted track.
const BAYER_RANK: [[u8; 4]; 4] = [
	[0, 8, 2, 10],
	[12, 4, 14, 6],
	[3, 11, 1, 9],
	[15, 7, 13, 5],
];

/// Orientation of an 8×8 px stepped concave inner corner where two dark edges meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NookKind {
	/// Edge above and edge on the right (strip top-left, left side of a hanging pop-up).
	TopRight,
	/// Edge above and edge on the left (right side of a hanging pop-up).
	TopLeft,
	/// Edge below and edge on the right (Follow's slip meeting the right strip).
	BottomRight,
}

/// Which edge of a scrolling box dissolves into the surface behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DitherEdge {
	Top,
	Bottom,
	Left,
	Right,
}

/// Paints a single crisp pixel-snapped rectangle inside `origin`.
fn paint_rect(window: &mut Window, origin: gpui_kit::Point<Pixels>, x: f32, y: f32, w: f32, h: f32, color: Hsla) {
	if w <= 0. || h <= 0. || color.a <= 0. {
		return;
	}
	let rect = Bounds::new(origin + point(px(x), px(y)), size(px(w), px(h)));
	window.paint_quad(fill(rect, color));
}

/// Paints the faint dot grid behind page canvases: 1 px dots at 10% foreground every 16×24 px,
/// starting 6 px from the top so each horizontal line of dots aligns with body line height.
pub(crate) fn dot_grid_backdrop(fg: Hsla) -> AnyElement {
	let dot = fg.opacity(0.10);
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= 0. || h <= 0. {
				return;
			}
			let cols = (w / 16.).ceil() as usize;
			let rows = ((h - 6.).max(0.) / 24.).ceil() as usize + 1;
			for r in 0..rows {
				let y = 6. + (r as f32) * 24.;
				if y >= h {
					break;
				}
				for c in 0..cols {
					let x = (c as f32) * 16.;
					if x >= w {
						break;
					}
					paint_rect(window, bounds.origin, x, y, 1., 1., dot);
				}
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Paints a two-step pixel-cut polygon within `(ox, oy, w, h)` using per-corner step sizes
/// `[top_left, top_right, bottom_right, bottom_left]` with zero overlapping quads.
fn paint_stepped_polygon(window: &mut Window, origin: gpui_kit::Point<Pixels>, (ox, oy, w, h): (f32, f32, f32, f32), corners: [f32; 4], color: Hsla) {
	if w <= 0. || h <= 0. || color.a <= 0. {
		return;
	}
	let [tl, tr, br, bl] = corners;
	let mut ys = [0., tl, 2. * tl, tr, 2. * tr, h - 2. * bl, h - bl, h - 2. * br, h - br, h];
	for y in &mut ys {
		*y = y.clamp(0., h);
	}
	ys.sort_by(f32::total_cmp);
	for pair in ys.windows(2) {
		let (y0, y1) = (pair[0], pair[1]);
		if y1 - y0 <= 0.01 {
			continue;
		}
		let ym = (y0 + y1) * 0.5;
		let lx_top = if ym < tl { 2. * tl } else if ym < 2. * tl { tl } else { 0. };
		let lx_bot = if ym > h - bl { 2. * bl } else if ym > h - 2. * bl { bl } else { 0. };
		let rx_top = if ym < tr { 2. * tr } else if ym < 2. * tr { tr } else { 0. };
		let rx_bot = if ym > h - br { 2. * br } else if ym > h - 2. * br { br } else { 0. };
		let lx = lx_top.max(lx_bot);
		let rx = rx_top.max(rx_bot);
		paint_rect(window, origin, ox + lx, oy + y0, (w - lx - rx).max(0.), y1 - y0, color);
	}
}

/// Paints a sheet backdrop: two 4 px pixel steps (8 px cutout) at all four corners and a 4 px
/// stepped bottom lip wrapping the lower steps, with no thin outer outline.
pub(crate) fn stepped_sheet_backdrop(fill_color: Hsla, lip: Hsla) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w < 16. || h < 16. {
				paint_rect(window, bounds.origin, 0., 0., w, h, fill_color);
				return;
			}
			let s = SHEET_STEP;
			paint_stepped_polygon(window, bounds.origin, (0., 0., w, h), [s, s, s, s], fill_color);
			// Stepped 4 px bottom lip wrapping the two lower corner steps.
			paint_rect(window, bounds.origin, 2. * s, h - s, w - 4. * s, s, lip);
			paint_rect(window, bounds.origin, s, h - 2. * s, s, s, lip);
			paint_rect(window, bounds.origin, w - 2. * s, h - 2. * s, s, s, lip);
			paint_rect(window, bounds.origin, 0., h - 3. * s, s, s, lip);
			paint_rect(window, bounds.origin, w - s, h - 3. * s, s, s, lip);
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// The sheet edge a filled block sits flush against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SheetEdge {
	/// Down the sheet's left side, ending above its lip.
	Left,
	/// Across the sheet's top, as a narrow layout's strip.
	Top,
}

/// The fill of a block flush on a sheet's edge, cut to the sheet's corners as `.lh-sheet` clips
/// its content: two 4 px steps at each outer top corner, and on the left one step at the bottom,
/// where the block ends above the lip.
pub(crate) fn sheet_edge_fill(color: Hsla, edge: SheetEdge) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			let s = SHEET_STEP;
			if w < 4. * s || h < 4. * s {
				paint_rect(window, bounds.origin, 0., 0., w, h, color);
				return;
			}
			match edge {
				SheetEdge::Left => {
					paint_stepped_polygon(window, bounds.origin, (0., 0., w, h - s), [s, 0., 0., 0.], color);
					paint_rect(window, bounds.origin, s, h - s, w - s, s, color);
				}
				SheetEdge::Top => paint_stepped_polygon(window, bounds.origin, (0., 0., w, h), [s, s, 0., 0.], color),
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Paints a pop-up, menu or dialog backdrop with per-corner two-step cuts `[tl, tr, br, bl]`
/// (`4 px` default, `0 px` on flush edges) and an optional 2 px stepped pixel rim.
pub(crate) fn stepped_popup_backdrop(fill_color: Hsla, rim: Option<Hsla>, corners: [f32; 4]) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= 0. || h <= 0. {
				return;
			}
			if let Some(rim_color) = rim
				&& w > 4.
				&& h > 4.
			{
				paint_stepped_polygon(window, bounds.origin, (0., 0., w, h), corners, rim_color);
				paint_stepped_polygon(window, bounds.origin, (2., 2., w - 4., h - 4.), corners, fill_color);
			} else {
				paint_stepped_polygon(window, bounds.origin, (0., 0., w, h), corners, fill_color);
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Draws an 8×8 px stepped concave inner corner where two dark chrome edges meet.
pub(crate) fn nook(kind: NookKind, color: Hsla) -> AnyElement {
	div()
		.flex_none()
		.size(px(NOOK_SIZE))
		.child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, _| {
					let s = SHEET_STEP;
					match kind {
						NookKind::TopRight => {
							paint_rect(window, bounds.origin, 0., 0., 2. * s, s, color);
							paint_rect(window, bounds.origin, s, s, s, s, color);
						}
						NookKind::TopLeft => {
							paint_rect(window, bounds.origin, 0., 0., 2. * s, s, color);
							paint_rect(window, bounds.origin, 0., s, s, s, color);
						}
						NookKind::BottomRight => {
							paint_rect(window, bounds.origin, s, 0., s, s, color);
							paint_rect(window, bounds.origin, 0., s, 2. * s, s, color);
						}
					}
				},
			)
			.size_full(),
		)
		.into_any_element()
}

/// Paints a single-step 2 px pixel-notched backdrop with an optional 2 px inset border that
/// follows the same notched silhouette (supports both filled wells and hollow switch tracks).
pub(crate) fn notched_backdrop(fill_color: Hsla, inset_border: Option<Hsla>) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			let n = NOTCH_STEP;
			if w <= 2. * n || h <= 2. * n {
				paint_rect(window, bounds.origin, 0., 0., w, h, inset_border.unwrap_or(fill_color));
				return;
			}
			if let Some(border) = inset_border {
				paint_rect(window, bounds.origin, n, 0., w - 2. * n, n, border);
				paint_rect(window, bounds.origin, n, h - n, w - 2. * n, n, border);
				paint_rect(window, bounds.origin, 0., n, n, h - 2. * n, border);
				paint_rect(window, bounds.origin, w - n, n, n, h - 2. * n, border);
				paint_rect(window, bounds.origin, n, n, w - 2. * n, h - 2. * n, fill_color);
			} else {
				paint_rect(window, bounds.origin, n, 0., w - 2. * n, n, fill_color);
				paint_rect(window, bounds.origin, 0., n, w, h - 2. * n, fill_color);
				paint_rect(window, bounds.origin, n, h - n, w - 2. * n, n, fill_color);
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Paints a plate key's 3 px pixel-notched face with a bottom lip of height `lip_h` and no outer
/// border. The face runs under the lip, which lies over it, as a CSS border lies over its box's
/// background.
pub(crate) fn stepped_key_backdrop(fill_color: Hsla, lip_color: Hsla, lip_h: f32) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			let n = KEY_STEP;
			if w <= 2. * n || h <= 2. * n {
				paint_rect(window, bounds.origin, 0., 0., w, h, fill_color);
				return;
			}
			let lip = lip_h.clamp(0., h);
			let split = (h - lip).clamp(0., h);
			let mut ys = [0., n, h - n, split, h];
			ys.sort_by(f32::total_cmp);
			for pair in ys.windows(2) {
				let (y0, y1) = (pair[0], pair[1]);
				if y1 - y0 <= 0.01 {
					continue;
				}
				let ym = (y0 + y1) * 0.5;
				let inset = if ym < n || ym > h - n { n } else { 0. };
				paint_rect(window, bounds.origin, inset, y0, (w - 2. * inset).max(0.), y1 - y0, fill_color);
				if ym >= split {
					paint_rect(window, bounds.origin, inset, y0, (w - 2. * inset).max(0.), y1 - y0, lip_color);
				}
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// Returns whether Bayer cell `(depth_idx, along_idx)` inside a band of `depth_cells` rows is
/// covered by the surface overlay color (complement of the kept-content share).
pub(crate) fn dither_covered(depth_idx: usize, along_idx: usize, depth_cells: usize) -> bool {
	if depth_cells == 0 {
		return false;
	}
	let step = ((depth_idx * DITHER_STEPS.len()) / depth_cells).min(DITHER_STEPS.len() - 1);
	let keep_share = DITHER_STEPS[step];
	BAYER_RANK[depth_idx % 4][along_idx % 4] >= keep_share
}

/// Paints a 2 px ordered 4×4 Bayer dither dissolve band in `surface` along `edge` of `bounds`,
/// `DITHER_BAND` deep or as deep as `bounds` allows.
pub(crate) fn paint_dither(bounds: Bounds<Pixels>, edge: DitherEdge, surface: Hsla, window: &mut Window) {
	let cell = DITHER_CELL;
	let upright = matches!(edge, DitherEdge::Left | DitherEdge::Right);
	let far = matches!(edge, DitherEdge::Bottom | DitherEdge::Right);
	let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
	let (depth_px, along_px) = if upright { (w.min(DITHER_BAND), h) } else { (h.min(DITHER_BAND), w) };
	let depth_cells = (depth_px / cell).ceil() as usize;
	let along_cells = (along_px / cell).ceil() as usize;
	// The band's own corner: the far edges count back from the region's right or bottom.
	let origin = match edge {
		DitherEdge::Right => bounds.origin + point(px(w - depth_px), px(0.)),
		DitherEdge::Bottom => bounds.origin + point(px(0.), px(h - depth_px)),
		DitherEdge::Top | DitherEdge::Left => bounds.origin,
	};
	for r in 0..depth_cells {
		let depth = if far { depth_px - ((r + 1) as f32) * cell } else { (r as f32) * cell };
		for c in 0..along_cells {
			if !dither_covered(r, c, depth_cells) {
				continue;
			}
			let along = (c as f32) * cell;
			let (x, y) = if upright { (depth, along) } else { (along, depth) };
			paint_rect(window, origin, x, y, cell, cell, surface);
		}
	}
}

/// Paints a quarter-tone dotted track (2 px squares on a 4 px grid, matching `QUARTER_TONE`)
/// for progress bars and meters.
pub(crate) fn quarter_tone_track(color: Hsla) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= 0. || h <= 0. {
				return;
			}
			let cols = (w / DITHER_CELL).ceil() as usize;
			let rows = (h / DITHER_CELL).ceil() as usize;
			for r in 0..rows {
				let y = (r as f32) * DITHER_CELL;
				for c in 0..cols {
					if BAYER_RANK[r % 4][c % 4] < 4 {
						let x = (c as f32) * DITHER_CELL;
						paint_rect(window, bounds.origin, x, y, DITHER_CELL, DITHER_CELL, color);
					}
				}
			}
		},
	)
	.size_full()
	.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn dither_band_is_densest_at_the_edge_and_thins_inward() {
		let count_at = |band: usize| (0..4).filter(|&col| dither_covered(band, col, 12)).count();
		let outer: usize = (0..3).map(count_at).sum();
		let inner: usize = (9..12).map(count_at).sum();
		assert!(outer > inner, "outer edge ({outer}) should cover more cells than inner band ({inner})");
		// Outermost quarter keeps 2/16 (covers 14/16); innermost quarter keeps 12/16 (covers 4/16).
		let outer_total: usize = (0..4).map(|r| (0..4).filter(|&c| BAYER_RANK[r][c] >= DITHER_STEPS[0]).count()).sum();
		let inner_total: usize = (0..4).map(|r| (0..4).filter(|&c| BAYER_RANK[r][c] >= DITHER_STEPS[3]).count()).sum();
		assert_eq!((outer_total, inner_total), (14, 4));
	}

	#[test]
	fn quarter_tone_keeps_exactly_a_quarter_of_cells() {
		let lit: usize = BAYER_RANK.iter().flat_map(|row| row.iter()).filter(|&&rank| rank < 4).count();
		assert_eq!(lit, 4);
	}
}
