//! Questions from earlier in a Study lesson: the "From earlier" banner with Skip, and the
//! post-answer card with verdict, topic, confidence level, right answer, kept sentence, and "Why?"
//! explanation fold. Pure projection.

use std::ops::Range;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, HighlightStyle, SharedString, TestSupportExt as _, Window, div, px};
use gs_json::Json;

use super::check_card::{CHOICE_LETTERS, card_box, card_head};
use super::choices::APART;
use crate::derive::lesson::{Verdict, answer_was};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::inset;
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::reading::cite::file_label;
use crate::records::JsonExt as _;

/// The learner's kept sentence on a review question's topic, shown when available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptSentence {
	pub(crate) text: SharedString,
	pub(crate) phrase: Option<SharedString>,
	pub(crate) source_label: Option<SharedString>,
}

/// Projected display row for an answered "From earlier" review question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FromEarlierRow {
	pub(crate) verdict: Verdict,
	pub(crate) topic: SharedString,
	/// 1 to 5, or `None` when the learner clicked "I don't know" or gave no rating.
	pub(crate) sure: Option<usize>,
	pub(crate) missed: bool,
	pub(crate) question: SharedString,
	/// The code or data the question is about.
	pub(crate) details: Option<SharedString>,
	/// E.g. `"The answer was C, About 9%."`, using the display order the learner saw.
	pub(crate) answer_line: Option<SharedString>,
	pub(crate) explanation: Option<SharedString>,
	pub(crate) kept: Option<KeptSentence>,
}

/// Nearest 1-5 confidence level to a stored 0-100 percentage (ties go to the lower level).
pub(crate) fn confidence_level(percent: f64) -> usize {
	let clamped = if percent.is_finite() { percent.clamp(0., 100.) } else { 60. };
	let mut best = 1usize;
	for level in 2..=5 {
		let cur = ((level * 20) as f64 - clamped).abs();
		let prev = ((best * 20) as f64 - clamped).abs();
		if cur < prev {
			best = level;
		}
	}
	best
}

/// Projects a review payload (`{topic, nodeId, quiz, answer, kept?}`) into a `FromEarlierRow`.
pub(crate) fn from_earlier_row(details: &Json) -> FromEarlierRow {
	let answer = &details["answer"];
	let dont_know = answer["dontKnow"].truthy();
	let right = !dont_know && answer["correct"].as_bool() == Some(true);
	let verdict = if dont_know {
		Verdict::DidntKnow
	} else if right {
		Verdict::Right
	} else {
		Verdict::Wrong
	};
	let topic = details["topic"]
		.as_str()
		.filter(|s| !s.trim().is_empty())
		.or_else(|| details["nodeId"].as_str())
		.unwrap_or("Earlier topic");
	let sure = if !dont_know { answer["confidence"].as_f64().map(confidence_level) } else { None };
	let question = answer["questionText"]
		.as_str()
		.filter(|s| !s.trim().is_empty())
		.or_else(|| details["quiz"]["question"].as_str())
		.unwrap_or_default();
	let answer_line = answer_was_from_json(answer).map(SharedString::from);
	let explanation = answer["explanation"]
		.as_str()
		.or_else(|| details["quiz"]["explanation"].as_str())
		.map(str::trim)
		.filter(|s| !s.is_empty())
		.map(|s| SharedString::from(s.to_owned()));
	let kept = details["kept"]["text"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|text| {
		let phrase = (!details["kept"]["phraseDropped"].truthy())
			.then(|| details["kept"]["phrase"].as_str().map(str::trim).filter(|s| !s.is_empty()))
			.flatten()
			.map(|p| SharedString::from(format!("Remember it as {p}")));
		let source_label = details["kept"]["source"].as_str().and_then(file_label);
		KeptSentence { text: SharedString::from(text.to_owned()), phrase, source_label }
	});
	FromEarlierRow {
		verdict,
		topic: SharedString::from(topic.to_owned()),
		sure,
		missed: !right,
		question: SharedString::from(question.to_owned()),
		details: details["quiz"]["details"].trimmed_shared(),
		answer_line,
		explanation,
		kept,
	}
}

fn answer_was_from_json(answer: &Json) -> Option<String> {
	let options = answer["options"].items();
	let correct = answer["correctIndices"].items();
	if options.is_empty() || correct.is_empty() {
		return None;
	}
	let right: Vec<(usize, &str)> = correct
		.iter()
		.filter_map(|idx| {
			let one_based = usize::try_from(idx.as_i64()?).ok()?;
			let zero = one_based.checked_sub(1)?;
			let label = options.iter().find(|o| o["index"].as_i64() == Some(one_based as i64)).or_else(|| options.get(zero))?["label"].as_str()?;
			Some((zero, label))
		})
		.collect();
	answer_was(&right)
}

/// Header row above an open "From earlier" question: its topic and Skip. The question's own pill
/// says it is from earlier, so the row names only the topic.
pub(crate) fn banner(page: &Entity<LessonPage>, topic: &SharedString, locked: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let skip = keys::quiet("lesson", "review-skip", "Skip", cx);
	let skip_el = if locked {
		skip.disabled(true).into_any_element()
	} else {
		let page = page.clone();
		skip.on_click(keys::once(move |_, cx| page.update(cx, LessonPage::skip_review))).into_any_element()
	};
	h_flex()
		.id(reg("lesson:review-banner"))
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(topic.clone(), Role::Ui, tokens.text.three).named("lesson", "review-topic").cut()))
		.child(skip_el)
		.test_support()
		.into_any_element()
}

/// An answered question from earlier in the reading column, `at` in it: the card the learner
/// answered on, as it stood then, with the places Find lights in its question, `lit`. `id` is its
/// marker's.
pub(super) fn filed_card(page: &Entity<LessonPage>, id: &SharedString, row: &FromEarlierRow, (at, lit): (usize, Vec<(Range<usize>, HighlightStyle)>), window: &mut Window, cx: &mut App) -> AnyElement {
	let suffix = format!("-{at}");
	let answered = answered_card(page, row, (id, &suffix), window, cx);
	let ink = cx.look().tokens.text.two;
	let head = card_head(&row.question, (CHOICE_LETTERS, ink), Some("From earlier"), &suffix, lit, window, cx);
	card_box(&format!("lesson:from-earlier{suffix}"), cx).child(head).child(answered).test_support().into_any_element()
}

/// What an answered "From earlier" card says under its question: the question's details, where the
/// open card drew them, then the verdict, the kept sentence and the "Why?" fold, open or not by
/// `key`. `suffix` ends its names, so two cards share none.
pub(crate) fn answered_card(page: &Entity<LessonPage>, row: &FromEarlierRow, (key, suffix): (&SharedString, &str), window: &mut Window, cx: &mut App) -> AnyElement {
	let why_open = page.read(cx).is_why_open(key);
	let name = |thing: &str| format!("{thing}{suffix}");
	let (one, two) = (cx.look().tokens.text.one, cx.look().tokens.text.two);
	let details = row.details.as_ref().map(|details| tool_words("lesson", &name("question-details"), details, (Role::Body, two), window, cx));
	let missed_line = row.answer_line.as_ref().filter(|_| row.missed).map(|line| tool_words("lesson", &name("review-answer-was"), line, (Role::Body, two), window, cx));
	let why_body = row.explanation.as_ref().filter(|_| why_open).map(|text| tool_words("lesson", &name("review-explanation"), text, (Role::Body, two), window, cx));
	let kept_text = row.kept.as_ref().map(|kept| tool_words("lesson", &name("review-kept-text"), &kept.text, (Role::Body, one), window, cx));
	let tokens = &cx.look().tokens;
	let sure = row.sure.map(|level| Words::new(format!("Sure {level} of 5"), Role::Count, tokens.text.two).named("lesson", &name("review-sure")));
	let has_why = row.explanation.is_some();
	let why_btn = has_why.then(|| {
		let (page, key) = (page.clone(), key.clone());
		let label = if why_open { "Hide why" } else { "Why?" };
		keys::quiet("lesson", &name("review-why"), label, cx).h(tokens.size.key).on_click(move |_, _, cx| page.update(cx, |page, cx| page.toggle_review_why(key.clone(), cx)))
	});
	let verdict_chip = super::verdict::verdict_chip(row.verdict, &name("review-verdict"), 1., cx);
	let head = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(verdict_chip)
		.child(div().flex_1().min_w_0().child(Words::new(row.topic.clone(), Role::Body, tokens.text.one).named("lesson", &name("review-card-topic")).cut()))
		.children(sure)
		.children(why_btn);

	let kept = row.kept.as_ref().map(|kept| {
		let phrase = kept.phrase.as_ref().map(|p| Words::new(p.clone(), Role::Ui, tokens.text.three).named("lesson", &name("review-kept-phrase")).wraps());
		let source = kept.source_label.as_ref().map(|src| Words::new(src.clone(), Role::Ui, tokens.text.three).named("lesson", &name("review-kept-source")).wraps());
		v_flex()
			.w_full()
			.pt(px(8.))
			.gap(px(4.))
			.border_t_2()
			.border_color(tokens.surface.border)
			.children(kept_text)
			.children(phrase)
			.children(source)
	});

	let card = inset(cx)
		.id(reg(&name("lesson:review-card")))
		.w_full()
		.flex()
		.flex_col()
		.p(px(14.))
		.gap(px(8.))
		.child(head)
		.children(missed_line)
		.children(why_body)
		.children(kept)
		.test_support();
	v_flex().w_full().gap(px(APART)).children(details).child(card).into_any_element()
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn confidence_level_matches_typescript_rounding_and_tie_break() {
		assert_eq!(confidence_level(0.), 1);
		assert_eq!(confidence_level(20.), 1);
		assert_eq!(confidence_level(30.), 1);
		assert_eq!(confidence_level(50.), 2);
		assert_eq!(confidence_level(60.), 3);
		assert_eq!(confidence_level(70.), 3);
		assert_eq!(confidence_level(90.), 4);
		assert_eq!(confidence_level(100.), 5);
		assert_eq!(confidence_level(f64::NAN), 3);
	}

	#[test]
	fn from_earlier_row_projects_right_wrong_and_didnt_know_with_kept_sentence() {
		let wrong = json!({
			"topic": "Bayes' rule",
			"nodeId": "bayes",
			"quiz": { "question": "Roughly what is P(D|+)?", "details": " Sens = 99%. ", "explanation": "Base rate dominates." },
			"answer": {
				"questionText": "Roughly what is P(D|+)?",
				"dontKnow": false,
				"correct": false,
				"confidence": 80,
				"options": [{ "index": 1, "label": "About 99%" }, { "index": 2, "label": "About 50%" }, { "index": 3, "label": "About 9%" }],
				"correctIndices": [3]
			},
			"kept": {
				"text": "Rare events stay rare even after a positive test.",
				"phrase": "base rate",
				"source": "[[f_0123456789ab/p. 12/Week 6 slides.pdf]]"
			}
		});
		let row = from_earlier_row(&wrong);
		assert_eq!(row.verdict, Verdict::Wrong);
		assert_eq!(row.topic.as_ref(), "Bayes' rule");
		assert_eq!(row.sure, Some(4));
		assert!(row.missed);
		assert_eq!(row.answer_line.as_deref(), Some("The answer was C, About 9%."));
		assert_eq!(row.explanation.as_deref(), Some("Base rate dominates."));
		assert_eq!(row.details.as_deref(), Some("Sens = 99%."));
		let kept = row.kept.expect("kept sentence");
		assert_eq!(kept.text.as_ref(), "Rare events stay rare even after a positive test.");
		assert_eq!(kept.phrase.as_deref(), Some("Remember it as base rate"));
		assert_eq!(kept.source_label.as_deref(), Some("Week 6 slides.pdf, p. 12"));

		let dk = json!({
			"nodeId": "limits",
			"quiz": { "question": "What is lim sin(x)/x?" },
			"answer": { "dontKnow": true, "confidence": 80 }
		});
		let dk_row = from_earlier_row(&dk);
		assert_eq!(dk_row.verdict, Verdict::DidntKnow);
		assert_eq!(dk_row.sure, None);
		assert!(dk_row.missed);
		assert_eq!(dk_row.topic.as_ref(), "limits");
		assert_eq!(dk_row.details, None);
	}
}
