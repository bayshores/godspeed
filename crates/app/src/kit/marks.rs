//! The small signs every look draws the same way: a space's colour square.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, div, px};

use crate::look::ActiveLook as _;

/// The 8 pt square in the space colour `colour`, 0 to 7.
pub(crate) fn square(colour: usize, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[colour].fill)
}
