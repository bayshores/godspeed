//! Your turn's content above the writing row: a waiting question with its answer control and the
//! stuck keys, and what the writing row is drawn from.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, px};
use gs_core::session::turn_cause::{DONT_KNOW, HINT_LINE, SIMPLER_LINE};
use gs_services::app::agent_models::Model;

use super::choices::choices;
use super::record::drawn;
use crate::derive::lesson::Verdict;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;
use crate::motion::Travel;
use crate::pages::lesson::{Answer, Asking, LessonPage, Waits};
use crate::pages::lesson_state::BoxView;
use crate::reading::{math_line, prompt_code_style};
use crate::writing::{TypedMath, WritingBox};
use crate::look::fonts::display_face;

/// What Your turn is drawn from.
pub(crate) struct TurnParts<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	/// Tracks what waits, where it scrolls above the writing box.
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) waits: &'a Waits,
	/// Error line from the last failed turn or refused input.
	pub(crate) failure: Option<&'a SharedString>,
	/// Active space color index for `.lh-sheet` bottom lips and focused well accent.
	pub(crate) space_color: Option<usize>,
	pub(crate) view: BoxView,
	pub(crate) writing: &'a Entity<WritingBox>,
	/// Docked at the reading sheet's foot (`Some(folded)`), or `None` on its own full-height sheet.
	pub(crate) docked: Option<bool>,
	/// When what waits last changed.
	pub(crate) changed: Option<crate::motion::moment::Moment>,
	/// The width its content has.
	pub(crate) width: Pixels,
	/// The active agent's models and this lesson's current model and effort picks.
	pub(crate) models: &'a [Model],
	pub(crate) current_model: Option<&'a str>,
	pub(crate) current_effort: Option<&'a str>,
}

fn is_collapsed(parts: &TurnParts, asking: &Asking) -> bool {
	parts.docked == Some(true) || (parts.view.busy && asking.sent.is_none())
}

/// What waits above the writing row, coming in as it changes: a question with its answer control.
/// None when nothing is asked.
pub(crate) fn above(parts: &TurnParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let Waits::Asking(asking) = parts.waits else { return None };
	if is_collapsed(parts, asking) {
		return Some(collapsed_question_bar(parts, asking, cx));
	}
	let fold = parts.docked.map(|_| {
		let page = parts.page.clone();
		let icon = PixelIcon::new(PixelGlyph::Chevron).rotate(90);
		keys::icon("lesson", "fold", icon, "Fold the question", cx).on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_fold))
	});
	let body = asking_parts(parts, asking, fold, window, cx);
	if body.is_empty() {
		return None;
	}
	let moves = cx.look().moves.lesson;
	let (shown, risen) = parts.changed.map_or((1., 1.), |changed| (changed.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx), changed.at(moves.turn, Duration::ZERO, Travel::Place, window, cx)));
	let gap = if is_short(window) { px(10.) } else { px(16.) };
	Some(v_flex().w_full().gap(gap).pt(moves.rise * (1. - risen)).opacity(shown).children(body).into_any_element())
}

/// Compact one-line disclosure plate for a folded question (or a waiting question while the
/// teacher works on a side question): `> Quiz   <question>`.
fn collapsed_question_bar(parts: &TurnParts, asking: &Asking, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tag = asking.question.tag().map(|t| Words::new(t, Role::Count, tokens.text.two).named("lesson", "question-kind"));
	let page = parts.page.clone();
	let locked = parts.view.busy && asking.sent.is_none();
	let prompt = in_role(Role::Ui, tokens.text.one, cx)
		.id(reg("lesson:folded-question"))
		.flex_1()
		.min_w_0()
		.child(math_line("lesson-folded-question", asking.question.question.clone()))
		.test_support();
	let key = Key::new(ctl("lesson", "fold"), KeyKind::OnRaised)
		.w_full()
		.min_w_0()
		.min_h(px(40.))
		.px(px(14.))
		.py(px(8.))
		.gap(px(10.))
		.justify_start()
		.disabled(locked)
		.tip("Show the question")
		.child(PixelIcon::new(PixelGlyph::Chevron).size(px(12.)).color(tokens.text.three))
		.children(tag)
		.child(prompt);
	if locked {
		key.into_any_element()
	} else {
		key.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_fold)).into_any_element()
	}
}

/// A waiting question: large `28px` Literata Light prompt + `.lh-kind`
/// kind tag under it, its choices or drawn answer, and the `"Stuck?"` row.
fn asking_parts(parts: &TurnParts, asking: &Asking, fold: Option<Key>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let big = asking.question.question.len() <= 140 && !asking.question.question.contains('\n') && !is_short(window);
	let (q_size, q_line) = if big { (px(28.), px(36.)) } else { (px(22.), px(31.)) };
	let q_ink = if asking.sent.is_some() { tokens.text.two } else { tokens.text.one };
	let prompt = in_role(Role::Question, q_ink, cx)
		.id(reg("lesson:question"))
		.flex_1()
		.min_w_0()
		.font_family(display_face(q_size))
		.text_size(q_size)
		.line_height(q_line)
		.font_weight(FontWeight::LIGHT)
		.child(
			math_line("lesson-question", asking.question.question.clone())
				.style(prompt_code_style(cx))
				.code_block_actions(|_, _, _| gpui_kit::div().into_any_element()),
		)
		.test_support();
	let kind_tag = asking.question.tag().map(|tag| Words::new(tag, Role::Count, tokens.text.two).named("lesson", "question-kind"));
	let head_gap = if is_short(window) { px(6.) } else { px(10.) };
	let question = v_flex()
		.w_full()
		.items_start()
		.gap(head_gap)
		.child(h_flex().w_full().items_start().gap(px(8.)).child(prompt).children(fold))
		.children(kind_tag)
		.into_any_element();
	let control = if asking.question.is_choice() {
		Some(choices(parts.page, asking, parts.view.busy, parts.width, parts.space_color, window, cx))
	} else {
		asking.sent.as_ref().map(|(answer, _)| typed_answer(answer, asking.judged.and(asking.sent.as_ref()).map(|(_, verdict)| *verdict), asking.typed_right.as_ref(), cx))
	};
	[question].into_iter().chain(control).collect()
}

/// The `"Stuck?"` row while a question waits, pinned over the writing row so no scroll cuts it.
pub(crate) fn stuck(parts: &TurnParts, cx: &App) -> Option<AnyElement> {
	let Waits::Asking(asking) = parts.waits else { return None };
	(!is_collapsed(parts, asking) && (asking.sent.is_none() || parts.view.busy)).then(|| stuck_keys(parts.page, parts.view.busy || asking.sent.is_some(), cx))
}

/// A typed answer as it was sent, drawn on a notched well, with the verdict beside it once given
/// and, for a wrong one, the right answer drawn under it.
fn typed_answer(answer: &Answer, verdict: Option<Verdict>, typed_right: Option<&TypedMath>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let given = match answer {
		Answer::Typed(source) => drawn(source, tokens.text.one),
		_ => Words::new(DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", "typed-answer").into_any_element(),
	};
	let word = verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Partial => tokens.status.soon,
			Verdict::Wrong => tokens.status.wrong,
			Verdict::DidntKnow => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", "typed-verdict")
	});
	let right = verdict
		.filter(|verdict| *verdict != Verdict::Right)
		.and(typed_right)
		.map(|right| h_flex().gap(px(8.)).child(PixelIcon::new(PixelGlyph::Check).color(tokens.status.right)).child(drawn(right, tokens.text.one)));
	v_flex()
		.id(reg("lesson:typed-answer"))
		.relative()
		.w_full()
		.p(px(14.))
		.gap(px(8.))
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(h_flex().gap(px(12.)).child(given).children(word))
		.children(right)
		.test_support()
		.into_any_element()
}

/// `"Stuck?"` row over the writing well: filled tonal plates for "I don't know", "Give me a hint",
/// and "Make it simpler".
fn stuck_keys(page: &Entity<LessonPage>, off: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let label = Words::new("Stuck?", Role::Ui, tokens.text.two).named("lesson", "stuck-label");
	let key = |thing: &str, words: &str| {
		Key::new(ctl("lesson", thing), KeyKind::OnRaised)
			.h(px(32.))
			.px(px(12.))
			.disabled(off)
			.child(Words::new(words.to_owned(), Role::Key, tokens.text.one).named("lesson", thing))
	};
	let dont_know = key("dont-know", DONT_KNOW);
	let hint = (HINT_LINE, key("hint", HINT_LINE));
	let simpler = (SIMPLER_LINE, key("simpler", SIMPLER_LINE));
	// A disabled key takes no click, so the handlers can stay on while the teacher answers.
	let said = |line: &'static str| {
		let page = page.clone();
		move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.say(line.into(), cx))
	};
	let knows = page.clone();
	let keys_row = h_flex()
		.flex_1()
		.min_w_0()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(dont_know.on_click(move |_, _, cx| knows.update(cx, LessonPage::dont_know)))
		.child(hint.1.on_click(said(hint.0)))
		.child(simpler.1.on_click(said(simpler.0)));
	h_flex().w_full().items_baseline().gap(px(10.)).child(label).child(keys_row).into_any_element()
}
