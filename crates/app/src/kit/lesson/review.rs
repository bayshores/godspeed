//! Questions from earlier in a Study lesson: the "From earlier" banner with Skip, and the
//! post-answer card with verdict, topic, confidence level, right answer, kept sentence, and "Why?"
//! explanation fold. Pure projection mirrors `from-earlier-card-model.ts`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, div, px};
use gs_json::Json;

use crate::derive::lesson::{Verdict, answer_was};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::reading::cite::{Source, number_marks};
use crate::reading::math_line;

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
	/// E.g. `"The answer was C, About 9%."`, using the display order the learner saw.
	pub(crate) answer_line: Option<SharedString>,
	pub(crate) explanation: Option<SharedString>,
	pub(crate) kept: Option<KeptSentence>,
}

/// Nearest 1-5 confidence level to a stored 0-100 percentage, matching `confidenceLevel` in
/// `question-dock-state.ts` (ties go to the lower level).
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
		let source_label = kept_source_label(&details["kept"]["source"]);
		KeptSentence { text: SharedString::from(text.to_owned()), phrase, source_label }
	});
	FromEarlierRow {
		verdict,
		topic: SharedString::from(topic.to_owned()),
		sure,
		missed: !right,
		question: SharedString::from(question.to_owned()),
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

fn kept_source_label(source: &Json) -> Option<SharedString> {
	let mark = source.as_str()?.trim();
	if mark.is_empty() {
		return None;
	}
	let (_, sources) = number_marks(mark);
	sources.into_iter().find(|s| matches!(s, Source::File { .. })).map(|s| SharedString::from(s.label()))
}

/// Header row above an open "From earlier" question: topic label and Skip button.
pub(crate) fn banner(page: &Entity<LessonPage>, topic: &SharedString, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let skip = keys::quiet("lesson", "review-skip", "Skip", cx).h(tokens.size.bar_key);
	let skip_el = if busy {
		div().opacity(0.5).child(skip).into_any_element()
	} else {
		let page = page.clone();
		skip.on_click(move |_, _, cx| page.update(cx, LessonPage::skip_review)).into_any_element()
	};
	h_flex()
		.id(reg("lesson:review-banner"))
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(format!("From earlier · {topic}"), Role::Ui, tokens.text.three).named("lesson", "review-topic").cut()))
		.child(skip_el)
		.test_support()
		.into_any_element()
}

/// Settled "From earlier" review card shown after answering, with verdict, kept sentence, and
/// optional "Why?" explanation fold.
pub(crate) fn answered_card(page: &Entity<LessonPage>, row: &FromEarlierRow, why_open: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (tone, wash) = match row.verdict {
		Verdict::Right => (tokens.status.right, tokens.status.right_wash),
		Verdict::Wrong => (tokens.status.wrong, tokens.status.wrong_wash),
		Verdict::DidntKnow => (tokens.text.two, tokens.surface.page),
	};
	let sure = row.sure.map(|level| Words::new(format!("Sure {level} of 5"), Role::Count, tokens.text.two).named("lesson", "review-sure"));
	let has_why = row.explanation.is_some();
	let why_btn = has_why.then(|| {
		let page = page.clone();
		let label = if why_open { "Hide why" } else { "Why?" };
		keys::quiet("lesson", "review-why", label, cx).h(tokens.size.small_key).on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_review_why))
	});
	let verdict_chip = div()
		.h(tokens.size.chip)
		.px(px(8.))
		.rounded(tokens.radius.block)
		.bg(wash)
		.flex()
		.items_center()
		.child(Words::new(row.verdict.word(), Role::Small, tone).named("lesson", "review-verdict").medium());
	let head = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(verdict_chip)
		.child(div().flex_1().min_w_0().child(Words::new(row.topic.clone(), Role::Body, tokens.text.one).named("lesson", "review-card-topic").cut()))
		.children(sure)
		.children(why_btn);

	let missed_line = (row.missed && row.answer_line.is_some()).then(|| {
		let line = row.answer_line.clone().unwrap_or_default();
		Words::new(line, Role::Body, tokens.text.two).named("lesson", "review-answer-was").wraps()
	});

	let why_body = (why_open && has_why).then(|| {
		let text = row.explanation.clone().unwrap_or_default();
		math_or_words("review-explanation", text, Role::Body, tokens.text.two, cx)
	});

	let kept = row.kept.as_ref().map(|kept| {
		let phrase = kept.phrase.as_ref().map(|p| Words::new(p.clone(), Role::Ui, tokens.text.three).named("lesson", "review-kept-phrase").wraps());
		let source = kept.source_label.as_ref().map(|src| Words::new(src.clone(), Role::Ui, tokens.text.three).named("lesson", "review-kept-source"));
		v_flex()
			.w_full()
			.pt(px(8.))
			.gap(px(4.))
			.border_t_2()
			.border_color(tokens.surface.border)
			.child(math_or_words("review-kept-text", kept.text.clone(), Role::Body, tokens.text.one, cx))
			.children(phrase)
			.children(source)
	});

	sheet(None, cx)
		.id(reg("lesson:review-card"))
		.w_full()
		.flex()
		.flex_col()
		.p(px(14.))
		.gap(px(8.))
		.child(head)
		.children(missed_line)
		.children(why_body)
		.children(kept)
		.test_support()
		.into_any_element()
}

fn math_or_words(thing: &'static str, text: SharedString, role: Role, color: gpui_kit::Hsla, cx: &App) -> AnyElement {
	if text.contains('$') || text.contains("\\(") || text.contains("\\[") {
		in_role(role, color, cx).id(reg(&format!("lesson:{thing}"))).w_full().child(math_line(thing, text)).test_support().into_any_element()
	} else {
		Words::new(text, role, color).named("lesson", thing).wraps().into_any_element()
	}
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
			"quiz": { "question": "Roughly what is P(D|+)?", "explanation": "Base rate dominates." },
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
	}
}
