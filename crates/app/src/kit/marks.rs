//! The small signs: a space's color square, a check box, how far a thing is as a row of blocks, and
//! how far a thing ticked done is in its done form.

use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{App, Div, Hsla, Window, div, px};
use gs_core::study::progress::TopicStatus;

use super::meters::status_color;
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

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
	blocks((0..total).map(|at| if at < done { tokens.text.one } else { tokens.surface.border }))
}

/// A deadline's topics as 12 px blocks in the ramp's colors, weakest first.
pub(crate) fn status_blocks(statuses: &[TopicStatus], cx: &App) -> Div {
	blocks(statuses.iter().map(|status| status_color(*status, cx)))
}

fn blocks(fills: impl Iterator<Item = Hsla>) -> Div {
	h_flex().flex_wrap().gap(px(3.)).children(fills.map(|fill| div().size(px(12.)).flex_none().bg(fill)))
}

/// How far a thing is in its done form, 0 to 1, for its check and for its strike: one marked done
/// at `ticked` moves into it, one undone there moves out of it, and any other is at rest.
pub(crate) fn done_share(done: bool, ticked: Option<&Moment>, window: &mut Window, cx: &App) -> (f32, f32) {
	let rest = if done { 1. } else { 0. };
	let Some(moment) = ticked else { return (rest, rest) };
	let moves = cx.look().moves.done;
	let (check, strike) = (moment.at(moves.check, Duration::ZERO, Travel::Tone, window, cx), moment.at(moves.strike, Duration::ZERO, Travel::Place, window, cx));
	if done { (check, strike) } else { (1. - check, 1. - strike) }
}
