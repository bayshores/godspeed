//! The small signs: a space's color square and a status dot, and how far a thing ticked done is
//! in its done form.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Window, div, px};

use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// The 10 pt square in the space color `color`, 0 to 7.
pub(crate) fn square(color_index: usize, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(px(10.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[color_index].fill)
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
