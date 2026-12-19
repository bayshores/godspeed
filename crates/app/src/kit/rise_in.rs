//! A part that comes into view while the page rests: it rises in with `moves.rise` (160 ms, 4 px)
//! and fades in, and is there at once under Reduce Motion. The rows of a list that opens rise one
//! after another.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Window, div};

use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{Travel, time_to};

/// How long after the row above it each row of a list that opens starts to rise. Rows past the
/// seventh start with it, so a long list is all in by 0.37 s.
const STAGGER: Duration = Duration::from_millis(30);
const STAGGERED: u32 = 7;
/// How far open a room that grows (`glide_in`) is before the part in it starts to rise, so its
/// words are never cut by a room still opening.
const ROOM_OPEN: f32 = 0.88;

/// `part` rising in from when `key` is first drawn. It plays again each time it comes back after
/// a frame without it.
pub(crate) fn rise_in<P: Styled>(part: P, key: &str, window: &mut Window, cx: &mut App) -> P {
	let shown = Moment::first_drawn(ElementId::Name(format!("rise-in:{key}").into()), window, cx);
	rise_from(part, shown, window, cx)
}

/// `part` rising in from `shown`, for a part whose owner knows when it arrived.
pub(crate) fn rise_from<P: Styled>(part: P, shown: Moment, window: &mut Window, cx: &App) -> P {
	let rise = cx.look().moves.rise;
	let offset = rise.by * (1. - shown.at(rise.enter, Duration::ZERO, Travel::Place, window, cx));
	let opacity = shown.at(rise.enter, Duration::ZERO, Travel::Tone, window, cx);
	part.relative().top(offset).opacity(opacity)
}

/// `part` rising in once the room it grows into, which began to open at `opened` on the look's
/// glide, is open enough not to cut it.
pub(crate) fn rise_in_room<P: Styled>(part: P, opened: Moment, window: &mut Window, cx: &App) -> P {
	rise_from(part, opened.after(time_to(cx.look().moves.glide, ROOM_OPEN)), window, cx)
}

/// `part` rising in from `arrived`, or standing still with none: a part that was already there.
pub(crate) fn rise_since<P: Styled + IntoElement>(part: P, arrived: Option<Moment>, window: &mut Window, cx: &App) -> AnyElement {
	match arrived {
		Some(arrived) => rise_from(part, arrived, window, cx).into_any_element(),
		None => part.into_any_element(),
	}
}

/// When the row at `at` of a list that opens starts to rise, after it opened.
pub(crate) fn stagger(at: usize) -> Duration {
	STAGGER * u32::try_from(at).unwrap_or(STAGGERED).min(STAGGERED)
}

/// `rows` rising in one after another from when their list `opened`, or standing still with none.
pub(crate) fn rise_list(opened: Option<Moment>, rows: Vec<AnyElement>, window: &mut Window, cx: &App) -> Vec<AnyElement> {
	let Some(opened) = opened else {
		return rows;
	};
	rows.into_iter().enumerate().map(|(at, row)| rise_from(div().w_full().child(row), opened.after(stagger(at)), window, cx).into_any_element()).collect()
}
