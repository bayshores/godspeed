//! What the reading column keeps of the learner's side: their own words as a plate at the right,
//! and an answered question with the answer given and, once the teacher has said it, the verdict.
//! A typed math answer is drawn, never shown as its source.

use std::sync::LazyLock;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, div, px, relative};

use crate::derive::lesson::Verdict;
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::math::Formula;
use crate::pages::lesson::{Answer, Question};
use crate::reading::math_line;
use crate::trial::recorded::{CHOICE, TYPED};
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
pub(crate) fn answered(question: Question, answer: &Answer, verdict: Option<Verdict>, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = in_role(Role::Talk, tokens.text.two, cx).w_full().child(math_line(("lesson-asked", at), question.words()));
	let word = verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Wrong => tokens.status.wrong,
			Verdict::DidntKnow => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", &format!("answered-{at}-verdict"))
	});
	// Once judged, "I don't know" is said by its verdict, "Didn't know", alone.
	let shown = (!matches!((answer, verdict), (Answer::DontKnow, Some(_)))).then(|| shown_answer(answer, at, cx));
	let given = h_flex().gap(px(12.)).children(shown).children(word);
	let right = verdict.filter(|verdict| *verdict != Verdict::Right).map(|_| {
		let right = match question {
			Question::Choice => Words::new(CHOICE.choices[CHOICE.right], Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}-right")).into_any_element(),
			Question::Typed => drawn(&RIGHT, tokens.text.one),
		};
		h_flex().gap(px(8.)).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).child(right)
	});
	v_flex().id(reg(&format!("lesson:answered-{at}"))).w_full().gap(px(6.)).child(line).child(given).children(right).test_support().into_any_element()
}

fn shown_answer(answer: &Answer, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	match answer {
		Answer::Picked(picked) => Words::new(CHOICE.choices.get(*picked).copied().unwrap_or_default(), Role::Talk, tokens.text.one).named("lesson", &format!("answered-{at}")).into_any_element(),
		Answer::Typed(source) => drawn(source, tokens.text.one),
		Answer::DontKnow => Words::new(gs_core::session::turn_cause::DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", &format!("answered-{at}")).into_any_element(),
	}
}

/// The right answer, drawn under a wrong one, laid out the first time it is shown.
pub(super) static RIGHT: LazyLock<TypedMath> = LazyLock::new(|| TypedMath::new(TYPED.shown.into()));

/// Math typed as an answer, drawn as the writing box's band drew it, on a line of its own; source
/// that cannot be drawn shows as it was typed.
pub(crate) fn drawn(typed: &TypedMath, color: Hsla) -> AnyElement {
	match &typed.laid {
		Some(laid) => div().flex_none().child(Formula::new(laid.clone(), px(MATH_SIZE), color)).into_any_element(),
		None => div().flex_none().text_color(color).child(typed.source.clone()).into_any_element(),
	}
}
