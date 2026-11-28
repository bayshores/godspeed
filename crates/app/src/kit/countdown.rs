//! A countdown: a time left in words whose changed letters roll when it changes, the old ones up
//! and out, the new ones in from below, with the look's roll move.

use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, TestSupportExt as _, Window, div};

use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// What a countdown remembers between frames: the words it shows, and while they roll, the words
/// before them and when the roll began.
#[derive(Clone)]
struct Rolling {
	shown: SharedString,
	before: Option<(SharedString, Moment)>,
}

/// `text` in `role` and `colour`, named `txt:<page>:<thing>`.
pub(crate) fn countdown(page: &str, thing: &str, text: SharedString, (role, colour): (Role, Hsla), window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(ElementId::Name(format!("roll:{page}:{thing}").into()), cx, |_, _| Rolling { shown: text.clone(), before: None });
	if state.read(cx).shown != text {
		let began = Moment::now(cx);
		state.update(cx, |rolling, _| rolling.before = Some((std::mem::replace(&mut rolling.shown, text.clone()), began)));
	}
	let still = || Words::new(text.clone(), role, colour).named(page, thing).into_any_element();
	let Some((before, began)) = state.read(cx).before.clone() else { return still() };
	let roll = cx.look().moves.roll;
	let (rise, fade) = (began.at(roll.step, Duration::ZERO, Travel::Place, window, cx), began.at(roll.step, Duration::ZERO, Travel::Tone, window, cx));
	if rise >= 1. && fade >= 1. {
		state.update(cx, |rolling, _| rolling.before = None);
		return still();
	}
	let (head, old, new, tail) = split(&before, &text);
	let line = role.of(&cx.look().tokens).line;
	let words = |text: &str| Words::new(text.to_owned(), role, colour);
	let rolling = div()
		.relative()
		.overflow_hidden()
		.h(line)
		.child(div().relative().top(roll.travel * (1. - rise)).opacity(fade).child(words(new)))
		.child(div().absolute().left_0().top(-roll.travel * rise).opacity(1. - fade).child(words(old)));
	h_flex()
		.id(ElementId::Name(format!("txt:{page}:{thing}").into()))
		.flex_none()
		.children((!head.is_empty()).then(|| words(head)))
		.child(rolling)
		.children((!tail.is_empty()).then(|| words(tail)))
		.test_support()
		.into_any_element()
}

/// `before` and `after` cut into the start they share, what changed in each, and the end they
/// share, on letter boundaries: the shared parts are `after`'s.
fn split<'a>(before: &'a str, after: &'a str) -> (&'a str, &'a str, &'a str, &'a str) {
	let shared = before.char_indices().zip(after.chars()).take_while(|((_, old), new)| old == new).last();
	let head = shared.map_or(0, |((at, letter), _)| at + letter.len_utf8());
	let (old, new) = (&before[head..], &after[head..]);
	let tail: usize = old.chars().rev().zip(new.chars().rev()).take_while(|(old, new)| old == new).map(|(letter, _)| letter.len_utf8()).sum();
	(&after[..head], &old[..old.len() - tail], &new[..new.len() - tail], &new[new.len() - tail..])
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_the_letters_that_changed_roll() {
		assert_eq!(split("in 12 min", "in 11 min"), ("in 1", "2", "1", " min"));
		assert_eq!(split("in 2 days", "in 1 day"), ("in ", "2 days", "1 day", ""));
		assert_eq!(split("in 10 min", "in 9 min"), ("in ", "10", "9", " min"));
		assert_eq!(split("1 min late", "2 min late"), ("", "1", "2", " min late"));
		assert_eq!(split("5 hours", "5 hours"), ("5 hours", "", "", ""));
	}
}
