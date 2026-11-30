//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! and an answered question with the answer given and, once the teacher has said it, the verdict.
//! A typed math answer is drawn, never shown as its source.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, Window, div, px, relative};

use crate::derive::lesson::Verdict;
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::math::Formula;
use crate::pages::lesson::AnsweredBlock;
use crate::reading::math_line;
use crate::writing::TypedMath;

/// Drawn math beside a line of `Talk`, at its size and a little more.
const MATH_SIZE: f32 = 18.;

/// The learner's words, `at` in the column, as wide as they need up to 80 % of it.
pub(crate) fn plate(words: &SharedString, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let plate = div()
		.id(reg(&format!("lesson:plate-{at}")))
		.max_w(relative(0.8))
		.px(px(16.))
		.py(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.child(Words::new(words.clone(), Role::Talk, tokens.text.one).named("lesson", &format!("plate-{at}")).wraps())
		.test_support();
	h_flex().w_full().justify_end().child(plate).into_any_element()
}

/// An answered question: its first line, the answer with the verdict's word beside it, and under a
/// wrong one the right answer with a check.
pub(crate) fn answered(block: &AnsweredBlock, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = in_role(Role::Talk, tokens.text.two, cx).w_full().child(math_line(("lesson-asked", at), block.question.clone()));
	let word = block.verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Wrong => tokens.status.wrong,
			Verdict::DidntKnow => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", &format!("answered-{at}-verdict"))
	});
	// Once judged, "I don't know" is said by its verdict, "Didn't know", alone.
	let shown = (!(block.dont_know && block.verdict.is_some())).then(|| shown_answer(block, at, cx)).flatten();
	let given = h_flex().gap(px(12.)).children(shown).children(word);
	let right = block.verdict.filter(|verdict| *verdict != Verdict::Right).and_then(|_| {
		let right_el = if let Some(text) = &block.right_text {
			Words::new(text.clone(), Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}-right")).into_any_element()
		} else if let Some(typed) = &block.typed_right {
			drawn(typed, tokens.text.one)
		} else {
			return None;
		};
		Some(h_flex().gap(px(8.)).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).child(right_el))
	});
	v_flex().id(reg(&format!("lesson:answered-{at}"))).w_full().gap(px(6.)).child(line).child(given).children(right).test_support().into_any_element()
}

fn shown_answer(block: &AnsweredBlock, at: usize, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	if block.dont_know {
		return Some(Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", &format!("answered-{at}")).into_any_element());
	}
	if let Some(typed) = &block.typed_answer {
		return Some(drawn(typed, tokens.text.one));
	}
	block.answer_text.as_ref().map(|text| Words::new(text.clone(), Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}")).into_any_element())
}

/// Wraps a task card released from Your turn into the reading column: glides in over 220 ms
/// (or appears immediately under reduced motion or when it was already filed on open).
pub(crate) fn filed_card(id: &SharedString, released: Option<Moment>, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let Some(moment) = released else {
		return content;
	};
	let moves = cx.look().moves.lesson;
	let opacity = moment.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx);
	let wrapped = div().w_full().opacity(opacity).child(content);
	glide(&format!("lesson:filed-{id}"), wrapped, window, cx)
}

/// Math typed as an answer, drawn as the writing box's band drew it, on a line of its own; source
/// that cannot be drawn shows as it was typed.
pub(crate) fn drawn(typed: &TypedMath, color: Hsla) -> AnyElement {
	match &typed.laid {
		Some(laid) => div().flex_none().child(Formula::new(laid.clone(), px(MATH_SIZE), color)).into_any_element(),
		None => div().flex_none().text_color(color).child(typed.source.clone()).into_any_element(),
	}
}
