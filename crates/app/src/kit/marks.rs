//! Small indicators: a space's color square, a check box, the on and off mark, and step progress
//! blocks.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, div, px};

use crate::derive::all_facts::TickMark;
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

/// The mark that carries on or off, never a fill: a check when on, a 16 pt empty ring in its
/// place when off, and the ring with a short line in it when only some of a group is on.
pub(crate) fn on_off(tick: TickMark, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let mark = div().size(px(16.)).flex_none().flex().items_center().justify_center();
	match tick {
		TickMark::Checked => mark.child(Icon::new(IconName::Check).size(px(16.)).text_color(tokens.text.one)),
		TickMark::Empty => mark.rounded_full().border_2().border_color(tokens.text.four),
		TickMark::Mixed => mark.rounded_full().border_2().border_color(tokens.text.two).child(div().w(px(8.)).h(px(2.)).rounded(tokens.radius.mark_key).bg(tokens.text.one)),
	}
}

/// The 10 pt square in the space color `color`, 0 to 7.
pub(crate) fn square(color_index: usize, cx: &App) -> Div {
	color_square(cx.look().tokens.spaces[color_index].fill, cx)
}

/// The 10 pt square every space's and topic's color is shown in, filled with `color`.
pub(crate) fn color_square(color: Hsla, cx: &App) -> Div {
	blank_square(cx).bg(color)
}

/// A 10 pt hollow square for "No space", outlined in `border`.
pub(crate) fn hollow_square(border: Hsla, cx: &App) -> Div {
	blank_square(cx).border_2().border_color(border)
}

fn blank_square(cx: &App) -> Div {
	div().size(px(10.)).flex_none().rounded(cx.look().tokens.radius.square)
}

/// Steps or problems as 12 px blocks 3 apart, the done ones in ink.
pub(crate) fn step_blocks(done: u32, total: u32, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	h_flex().flex_wrap().gap(px(3.)).children((0..total).map(|at| {
		let fill = if at < done { tokens.text.one } else { tokens.surface.border };
		div().size(px(12.)).flex_none().bg(fill)
	}))
}
