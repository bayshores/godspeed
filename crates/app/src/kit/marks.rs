//! The small signs every look draws the same way: a space's colour square and a status dot.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, div, px};

use crate::look::ActiveLook as _;

/// The edge in a space's colour at the left of the thing a look leads with.
pub(crate) const EDGE: f32 = 3.;

/// The 8 pt square in the space colour `colour`, 0 to 7.
pub(crate) fn square(colour: usize, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[colour].fill)
}

/// The 8 pt round dot of a status, in `colour`: the one round thing a look draws.
pub(crate) fn dot(colour: Hsla) -> Div {
	div().size(px(8.)).flex_none().rounded_full().bg(colour)
}
