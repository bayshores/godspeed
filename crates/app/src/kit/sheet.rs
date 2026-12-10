//! The sheet: a box on the page in the panel's glass, lifted by a wash under the pointer.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, div};

use super::glass;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;

/// A sheet: the panel's glass. A space's color is carried by the window's tint.
pub(crate) fn sheet(cx: &App) -> Div {
	let looks = &cx.look().tokens.glass;
	div().relative().child(glass::backdrop(looks.panel))
}

/// The sheet's fill lifted by `wash` (`0.0` at rest, `1.0` under the pointer, up to `2.0` pressed).
pub(crate) fn washed_sheet_fill(wash: f32, cx: &App) -> Hsla {
	let looks = &cx.look().tokens.glass;
	glass::as_drawn(glass::pushed(looks.panel, &looks.push, wash))
}

/// A block set into a sheet (a figure, a review card, an Allow card, a note page): the well's fill
/// with the control corners, reading as inset rather than a second sheet.
pub(crate) fn inset(cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().relative().child(glass::backdrop(Glass { radius: tokens.radius.field, ..tokens.glass.well }))
}
