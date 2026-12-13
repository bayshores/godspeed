//! A part that comes into view while the page rests: it rises in with `moves.rise` (160 ms, 4 px)
//! and fades in, and is there at once under Reduce Motion.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, ElementId, Window};

use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// `part` rising in from when `key` is first drawn. It plays again each time it comes back after
/// a frame without it.
pub(crate) fn rise_in<P: Styled>(part: P, key: &str, window: &mut Window, cx: &mut App) -> P {
	let shown = Moment::first_drawn(ElementId::Name(format!("rise-in:{key}").into()), window, cx);
	rise_from(part, shown, window, cx)
}

/// `part` rising in from `shown`, for a part whose owner knows when it arrived.
pub(crate) fn rise_from<P: Styled>(part: P, shown: Moment, window: &mut Window, cx: &mut App) -> P {
	let rise = cx.look().moves.rise;
	let offset = rise.by * (1. - shown.at(rise.enter, Duration::ZERO, Travel::Place, window, cx));
	let opacity = shown.at(rise.enter, Duration::ZERO, Travel::Tone, window, cx);
	part.relative().top(offset).opacity(opacity)
}
