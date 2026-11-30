//! Shared `v0.6.83` `.lh-sheet` primitive: flat sheet fill (`tokens.surface.sheet`), crisp 1 px
//! border (`tokens.surface.border`), sharp 2 px corners (`tokens.radius.raised`), and a solid 2 px
//! bottom lip (`tokens.sheet_lip_for(space_color)` — plain on Paper, space-colored on dark space
//! sheets) drawn with zero blur.

use gpui_kit::prelude::*;
use gpui_kit::{App, BoxShadow, Div, div, point, px};

use crate::look::ActiveLook as _;

/// A `.lh-sheet` container. Pass `Some(space.color_index)` for sheets belonging to a space so dark
/// themes tint the bottom lip in that space's color while Paper keeps the plain lip.
pub(crate) fn sheet(space_color: Option<usize>, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let lip = BoxShadow {
		color: tokens.sheet_lip_for(space_color),
		offset: point(px(0.), px(2.)),
		blur_radius: px(0.),
		spread_radius: px(0.),
		inset: false,
	};
	div()
		.bg(tokens.surface.sheet)
		.rounded(tokens.radius.raised)
		.border_1()
		.border_color(tokens.surface.border)
		.shadow(vec![lip])
}
