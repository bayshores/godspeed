//! A scrolling region whose content goes on out of sight fades out at that edge, into the surface
//! behind it, so a line cut by the edge reads as more to scroll to rather than as a mistake.

use gpui_kit::prelude::*;
use gpui_kit::{Div, Hsla, ScrollHandle, div, linear_color_stop, linear_gradient, px};

/// How far a fade reaches into the region.
const FADE: f32 = 24.;

/// The region `scrolling`, tracked by `handle`, with a fade into `surface` at each edge it has
/// content beyond. The fades follow the last frame's scroll, which is the one in sight. The caller
/// says how the pair grows or shrinks in its column.
pub(crate) fn with_edge_fades(scrolling: impl IntoElement, handle: &ScrollHandle, surface: Hsla) -> Div {
	let (offset, end) = (-handle.offset().y, handle.max_offset().y);
	let above = offset > px(1.);
	let below = end - offset > px(1.);
	let clear = surface.opacity(0.);
	// The angle 180 runs from the top down: the top fade starts in the surface, the foot fade ends in it.
	let fade = |from: Hsla, to: Hsla| div().absolute().left_0().right_0().h(px(FADE)).bg(linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
	div()
		.relative()
		.flex()
		.flex_col()
		.w_full()
		.min_h_0()
		.child(scrolling)
		.children(above.then(|| fade(surface, clear).top_0()))
		.children(below.then(|| fade(clear, surface).bottom_0()))
}
