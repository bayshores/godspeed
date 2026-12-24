//! Headless Mac checks that a formula too long for its place is never cut off for good: it shrinks
//! to the room it has, and past that it scrolls sideways in a box of its own. In a list, a quote
//! and a key idea of the teacher's text, in a question, and in what the learner types.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, ScrollDelta, SharedString, point, px};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::typed_question;
use super::lesson_views::type_into;
use super::rules::Found;
use super::screens_chat_first_shots::{open_space_chat, space_chat_record};
use super::screens_reading_tables::{NARROW, Passage};
use super::{check_frame_rules, click_and_settle, settle};
use crate::derive::lesson::Verdict;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::records::lesson_items::{AnsweredRecord, RecordItem};
use crate::records::lesson_questions::build_pending_question;

/// A sum of `terms` letters with lowered numbers.
fn sum(terms: usize) -> String {
	(1..=terms).map(|at| format!("a_{{{at}}}")).collect::<Vec<_>>().join(" + ")
}

fn all(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Found> {
	cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap()
}

/// Where the elements whose name starts with `name` stand.
fn places(found: &[Found], name: &str) -> Vec<Bounds<Pixels>> {
	found.iter().filter(|each| each.name.starts_with(name)).map(|each| each.bounds).collect()
}

/// A sideways swipe over the box whose name starts with `name` brings the end of its formula into it.
pub(super) fn assert_swipe_shows_the_end(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
	let found = all(cx, window);
	let frame = found.iter().find(|each| each.name.starts_with(name)).unwrap_or_else(|| panic!("{name} is not drawn"));
	let (id, frame) = (ElementId::Name(frame.name.clone().into()), frame.bounds);
	let formula = |found: &[Found]| places(found, "txt:math").into_iter().find(|formula| frame.contains(&point(frame.center().x, formula.center().y))).unwrap();
	assert!(formula(&found).right() > frame.right() + px(10.), "{name}: the formula is no wider than its box");
	cx.update_window(window, |_, window, cx| window.scroll(id, ScrollDelta::Pixels(point(px(-20_000.), px(0.))), cx)).unwrap();
	settle(cx, window);
	let end = formula(&all(cx, window)).right();
	assert!((end - frame.right()).abs() <= px(1.), "{name}: ends at {end:?} after a swipe, its box at {:?}", frame.right());
}

#[test]
fn a_long_formula_beside_a_marker_a_bar_or_in_a_box_ends_inside_the_column() {
	let kinds = [
		("a bullet", "- "),
		("a bullet in a bullet", "- one\n  - "),
		("a step of four digits", "1000. "),
		("a task", "- [ ] "),
		("a quote", "> "),
		("a bullet in a quote", "> - "),
		("a key idea", "> [!IMPORTANT]\n> "),
		("a bullet in a key idea", "> [!IMPORTANT]\n> - "),
	];
	for (kind, before) in kinds {
		for (terms, scrolls) in [(14, false), (60, true)] {
			let (mut passage, _teacher) = Passage::teacher(&format!("{before}${}$", sum(terms)), NARROW);
			let found = passage.found();
			let boxes = places(&found, "reg:sideways:math-");
			assert_eq!(boxes.len(), usize::from(scrolls), "{kind}, {terms} terms: scrolls sideways");
			let formula = if scrolls { boxes[0] } else { places(&found, "txt:math")[0] };
			assert!(formula.right() <= px(NARROW + 0.5), "{kind}, {terms} terms: ends past the column: {formula:?}");
			assert!(formula.right() >= px(NARROW * 0.9), "{kind}, {terms} terms: leaves room it could use: {formula:?}");
		}
	}
}

#[test]
fn a_long_formula_in_a_question_shrinks_to_the_card() {
	let question = build_pending_question("q_long", None, "explain", &json!({ "question": format!("What is ${}$?", sum(24)), "correctAnswer": "1" }));
	let (mut cx, window, _frame) = open_space_chat(1440., 900., clock::now_ms(), Some(question));
	assert!(!places(&all(&mut cx, window), "txt:math").is_empty(), "the question's formula is not drawn");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "question breaches:\n{}", breaches.join("\n"));
}

#[test]
fn a_long_typed_formula_scrolls_sideways_while_it_is_typed_and_once_it_is_sent() {
	let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), Some(typed_question()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let input = cx.update(|cx| page.read(cx).written_input.clone());
	type_into(&mut cx, window, &input, &sum(60));
	settle(&mut cx, window);
	assert_eq!(places(&all(&mut cx, window), "reg:sideways:math-band").len(), 1, "the typed formula is not drawn above the box");
	let mut breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert_swipe_shows_the_end(&mut cx, window, "reg:sideways:math-band");

	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, None, cx)));
	settle(&mut cx, window);
	let found = all(&mut cx, window);
	let (given, verdict) = (places(&found, "reg:sideways:typed-answer"), places(&found, "txt:lesson:typed-verdict"));
	assert_eq!((given.len(), verdict.len()), (1, 1), "the sent formula or its verdict is missing");
	assert!(given[0].right() <= verdict[0].left(), "the formula runs under its verdict: {given:?} and {verdict:?}");
	breaches.extend(check_frame_rules(&mut cx, window, Width::Wide));
	assert!(breaches.is_empty(), "typed formula breaches:\n{}", breaches.join("\n"));
	assert_swipe_shows_the_end(&mut cx, window, "reg:sideways:typed-answer");
}

#[test]
fn long_formulas_in_an_answered_question_stay_inside_its_card() {
	let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), None);
	let mut record = space_chat_record(None, None);
	record.items = vec![RecordItem::Answered(AnsweredRecord {
		tool_call_id: "q_long".into(),
		question: "What is the sum?".into(),
		details: None,
		options: Vec::new(),
		is_choice: false,
		is_code: false,
		given_text: Some(sum(60).into()),
		own_words: None,
		dont_know: false,
		verdict: Some(Verdict::Wrong),
		right_text: Some(format!("{} + 1", sum(60)).into()),
		thinking: Some(SharedString::from(format!("I added ${}$ first.", sum(24)))),
		files: Vec::new(),
		more: None,
	})];
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("lesson", "answered-toggle-0"));
	if cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("reg:lesson:answered-thinking-0-body".into())).is_none()).unwrap() {
		click_and_settle(&mut cx, window, ctl("lesson", "answered-thinking-0"));
	}
	let found = all(&mut cx, window);
	assert!(places(&found, "reg:sideways:").len() >= 2 && places(&found, "txt:math").len() >= 3, "the open card does not draw its three formulas");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "answered card breaches:\n{}", breaches.join("\n"));
	for name in ["reg:sideways:answered-0", "reg:sideways:answered-0-right"] {
		assert_swipe_shows_the_end(&mut cx, window, name);
	}
}
