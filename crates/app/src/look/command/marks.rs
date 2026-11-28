//! Command's marks: a space's square in its fill holding a glyph in the space's ink, at each size
//! the look uses; the same square at 40 % with a check once done, or with the late colour down its
//! left side while late; and the dashed square of a deadline that looks missing.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Pixels, div, px};

use super::tokens::ink;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// The late colour's bar down a late deadline's mark.
const LATE_BAR: f32 = 3.;
/// A large mark: beside the detail's title, a space's tile and a space's head.
pub(super) const TILE: f32 = 28.;

/// What a deadline's mark shows besides its kind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
	Open,
	Late,
	Done,
}

/// The glyph of a deadline of `kind`.
pub(super) fn kind_glyph(kind: &str) -> IconName {
	match kind {
		"exam" => IconName::GraduationCap,
		"homework" => IconName::NotebookPen,
		"quiz" => IconName::ListChecks,
		"project" => IconName::Target,
		_ => IconName::CalendarClock,
	}
}

/// A glyph's size in a mark `size` square: 14 in the 22 point mark, 18 in the 28, 20 in the 40.
fn glyph_size(size: Pixels) -> Pixels {
	let size = f32::from(size);
	px(if size < 20. {
		10.
	} else if size < 26. {
		14.
	} else if size < 36. {
		18.
	} else {
		20.
	})
}

/// A `size` square in the fill of space colour `colour`, holding `glyph` in the space's ink. Its
/// corner is a quarter of its side.
pub(super) fn mark(colour: usize, glyph: Option<IconName>, size: Pixels, cx: &App) -> Div {
	let fill = cx.look().tokens.spaces[colour % 8].fill;
	let glyph = glyph.map(|glyph| Icon::new(glyph).size(glyph_size(size)).text_color(ink(colour)));
	div().size(size).flex_none().rounded((size / 4.).round()).bg(fill).flex().items_center().justify_center().children(glyph)
}

/// A neutral `size` square on the raised tone holding `glyph` in text-2: a start mark, or a lesson
/// with no space.
pub(super) fn plain_mark(glyph: IconName, size: Pixels, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	div().size(size).flex_none().rounded((size / 4.).round()).bg(tokens.surface.raised).flex().items_center().justify_center().child(Icon::new(glyph).size(glyph_size(size)).text_color(tokens.text.two))
}

/// A deadline's mark: its kind's glyph on its space's square, which is at 40 % with a check once
/// done, and carries the late colour down its left side while late.
pub(super) fn deadline_mark(colour: usize, kind: &str, state: State, size: Pixels, cx: &App) -> Div {
	match state {
		State::Open => mark(colour, Some(kind_glyph(kind)), size, cx),
		State::Done => mark(colour, Some(IconName::Check), size, cx).opacity(0.4),
		State::Late => {
			let late = cx.look().tokens.status.late;
			mark(colour, Some(kind_glyph(kind)), size, cx).relative().overflow_hidden().child(div().absolute().left_0().top_0().bottom_0().w(px(LATE_BAR)).bg(late))
		}
	}
}

/// The dashed square of a deadline that looks missing, in its space's colour, with a "?".
pub(super) fn missing_mark(colour: usize, size: Pixels, cx: &App) -> Div {
	let tokens = &cx.look().tokens;
	let question = Words::new("?", Role::Ui, tokens.text.two);
	div().size(size).flex_none().rounded((size / 4.).round()).border_1().border_dashed().border_color(tokens.spaces[colour % 8].fill).flex().items_center().justify_center().child(question)
}
