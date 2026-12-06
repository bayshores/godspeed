//! Small indicators: a space's color square, a check box, and step progress blocks.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, div, px};

use crate::look::ActiveLook as _;

/// A 16 pt check box: `on` with a check in `mark` once checked, else `off`.
pub(crate) fn check_box(checked: bool, (on, off, mark): (Hsla, Hsla, Hsla), cx: &App) -> Div {
	div()
		.size(px(16.))
		.flex_none()
		.rounded(cx.look().tokens.radius.mark_key)
		.bg(if checked { on } else { off })
		.flex()
		.items_center()
		.justify_center()
		.children(checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(mark)))
}

/// The 10 pt square in the space color `color`, 0 to 7.
pub(crate) fn square(color_index: usize, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(px(10.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[color_index].fill)
}

/// A 10 pt hollow square for "No space", outlined in `border`.
pub(crate) fn hollow_square(border: Hsla, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(px(10.)).flex_none().rounded(tokens.radius.square).border_2().border_color(border)
}

/// Steps or problems as 12 px blocks 3 apart, the done ones in ink.
pub(crate) fn step_blocks(done: u32, total: u32, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	h_flex().flex_wrap().gap(px(3.)).children((0..total).map(|at| {
		let fill = if at < done { tokens.text.one } else { tokens.surface.border };
		div().size(px(12.)).flex_none().bg(fill)
	}))
}
