//! Shared `.lh-sheet` primitive: flat sheet fill (`tokens.surface.sheet`) with two 4 px pixel
//! steps at all four corners and a 4 px stepped bottom lip (`tokens.sheet_lip_for(space_color)`),
//! with no thin outer outline and 4 px bottom clearance for the lip.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, div, px};

use super::pixel;
use crate::look::ActiveLook as _;

/// A `.lh-sheet` container. Pass `Some(space.color_index)` for sheets belonging to a space so dark
/// themes tint the bottom lip in a 70/30 Oklab blend of that space's color and page background
/// while Paper keeps the plain lip.
pub(crate) fn sheet(space_color: Option<usize>, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div()
		.relative()
		.pb(px(4.))
		.child(pixel::stepped_sheet_backdrop(tokens.surface.sheet, tokens.sheet_lip_for(space_color)))
}

/// A block set into a sheet (a figure, a review card, an Allow card, a note page): the sheet's
/// well fill in a notched box, so it reads as inset rather than as a second sheet on the first.
pub(crate) fn inset(cx: &App) -> Div {
	div().relative().child(pixel::notched_backdrop(cx.look().tokens.surface.well, None))
}
