//! Error lines: failed-load messages with a "Try again" key, and inline form field errors.
//! Both rise in with `moves.rise` (160 ms, 4 px) — again when new words arrive — and an inline
//! error fades out with its last words over `moves.pop.leave` (110 ms) when cleared.

use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, SharedString, Window, div, px};

use super::keys;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// `words` named `txt:<page>:<thing>`, rising in on first draw over its `ctl:<page>:<thing>-retry` key.
pub(crate) fn error_line(
	page: &str,
	thing: &str,
	words: &'static str,
	retry: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let key = ElementId::Name(format!("error-line:{page}:{thing}").into());
	let shown = Moment::first_drawn(key, window, cx);
	let rise = cx.look().moves.rise;
	let offset = rise.by * (1. - shown.at(rise.enter, Duration::ZERO, Travel::Place, window, cx));
	let opacity = shown.at(rise.enter, Duration::ZERO, Travel::Tone, window, cx);
	let tokens = &cx.look().tokens;
	v_flex()
		.relative()
		.top(offset)
		.opacity(opacity)
		.items_center()
		.gap(px(12.))
		.child(Words::new(words, Role::Body, tokens.text.two).named(page, thing))
		.child(keys::plain(page, &format!("{thing}-retry"), "Try again", cx).on_click(move |_, window, cx| retry(window, cx)))
		.into_any_element()
}

struct FieldErrorState {
	current: Option<SharedString>,
	entered: Option<Moment>,
	leaving: Option<(SharedString, Moment)>,
}

fn track_field_error(
	page: &str,
	thing: &str,
	error: Option<SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> Option<(SharedString, Pixels, f32)> {
	let state_id = ElementId::Name(format!("field-error:{page}:{thing}").into());
	let state = window.use_keyed_state(state_id, cx, |_, _| FieldErrorState {
		current: error.clone(),
		entered: None,
		leaving: None,
	});
	if state.read(cx).current != error {
		let now = Moment::now(cx);
		state.update(cx, |st, _| {
			match (&st.current, &error) {
				(_, Some(_)) => {
					st.entered = Some(now);
					st.leaving = None;
				}
				(Some(prev), None) => {
					st.entered = None;
					st.leaving = Some((prev.clone(), now));
				}
				(None, None) => {}
			}
			st.current = error.clone();
		});
	}
	let (rise, leave) = {
		let moves = &cx.look().moves;
		(moves.rise, moves.pop.leave)
	};
	let (current, entered, leaving) = {
		let st = state.read(cx);
		(st.current.clone(), st.entered, st.leaving.clone())
	};
	if let Some(words) = current {
		let (off, op) = match entered {
			Some(at) => (
				rise.by * (1. - at.at(rise.enter, Duration::ZERO, Travel::Place, window, cx)),
				at.at(rise.enter, Duration::ZERO, Travel::Tone, window, cx),
			),
			None => (px(0.), 1.),
		};
		Some((words, off, op))
	} else if let Some((words, at)) = leaving {
		let out = at.at(leave, Duration::ZERO, Travel::Tone, window, cx);
		if out >= 1. {
			state.update(cx, |st, _| st.leaving = None);
			return None;
		}
		Some((words, px(0.), 1. - out))
	} else {
		None
	}
}

/// An inline error line under a form field or control: opens at rest if already present on initial
/// render, rises in (`moves.rise`) whenever it appears or its words change, and holds its last
/// words while fading out (`moves.pop.leave`) when cleared.
pub(crate) fn field_error(
	page: &str,
	thing: &str,
	error: Option<SharedString>,
	color: Hsla,
	fixed: bool,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let (text, offset, opacity) = track_field_error(page, thing, error, window, cx)?;
	let line = Words::new(text, Role::Ui, color).named(page, &format!("{thing}-error"));
	let line = if fixed { line.fixed() } else { line };
	Some(div().relative().top(offset).opacity(opacity).child(line).into_any_element())
}

/// Shared single-state motion for a floating bar-field error pill: wraps on the capped bar scale
/// and returns `(words_element, rise_offset, opacity)` so the entire dark pill rises and fades as
/// one unit.
pub(crate) fn bar_field_error(
	page: &str,
	thing: &str,
	error: Option<SharedString>,
	color: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> Option<(AnyElement, Pixels, f32)> {
	let (text, offset, opacity) = track_field_error(page, thing, error, window, cx)?;
	let line = Words::new(text, Role::Ui, color).fixed().wraps().named(page, &format!("{thing}-error"));
	Some((line.into_any_element(), offset, opacity))
}
