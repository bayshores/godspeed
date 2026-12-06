//! Shared `.lh-sheet` primitive: elevated tonal surface (`tokens.surface.sheet`) with smooth
//! `8 px` rounded corners and no thin outer outline, plus an optional `2 px` bottom accent bar
//! tinted for a space on dark themes.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, div};

use super::pixel;
use crate::look::ActiveLook as _;

/// A `.lh-sheet` container. Pass `Some(space.color_index)` for sheets belonging to a space so dark
/// themes carry a subtle `2 px` bottom accent bar in that space's muted color while Paper stays clean.
pub(crate) fn sheet(space_color: Option<usize>, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let accent = (!tokens.is_light).then_some(space_color).flatten().map(|idx| tokens.sheet_lip_for(Some(idx)));
	div().relative().child(pixel::sheet_backdrop(tokens.surface.sheet, accent))
}

/// A block set into a sheet (a figure, a review card, an Allow card, a note page): the sheet's
/// recessed well fill with smooth `6 px` corners, reading as inset rather than a second sheet.
pub(crate) fn inset(cx: &App) -> Div {
	div().relative().child(pixel::notched_backdrop(cx.look().tokens.surface.well, None))
}
