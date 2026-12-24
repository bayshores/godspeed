//! Headless Mac layout, pixel, motion, and reduced-motion checks for immediate multiple-choice
//! verdicts (right while waiting for the teacher, wrong with right revealed, multi-select,
//! ungraded/written non-judging, and settled answered cards).

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::session::question_core::choice_letter;
use gs_json::json;

use super::hover_contrast::PANEL_WORDS_FLOOR;
use super::lesson_fixture::{CHAT_ID, answered_choice, choice_question, choice_right, typed_question};
use super::lesson_views::type_into;
use super::looks;
use super::pixels::{middle_tone, pixel_contrast, pixels_in};
use super::screens_chat_first_shots::{open_space_chat, space_chat_record};
use super::screens_one_window::one_window_snapshot;
use super::screens_questions::multi_choice_question;
use super::{WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, heard, open_in, open_whole_in, settle, views};
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::Waits;
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson_items::{AnsweredRecord, RecordItem};
use crate::records::lesson_questions::build_pending_question;

const SHOTS_ENV: &str = "GS_VERDICT_SHOTS_DIR";

fn export_shot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
	let Some(dir) = std::env::var_os(SHOTS_ENV).filter(|v| !v.is_empty()).map(PathBuf::from) else { return };
	std::fs::create_dir_all(&dir).unwrap();
	let pic = headless::picture(cx, window, name);
	pic.image.save(dir.join(format!("{name}.png"))).unwrap();
}

fn assert_clean(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, label: &str) {
	let mut breaches = check_frame_rules(cx, window, Width::of(px(width)));
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn plate_tone(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> image::Rgba<u8> {
	let bounds = cx.update_window(window, |_, window, _| window.find(reg(name)).bounds()).unwrap();
	let pic = headless::picture(cx, window, name);
	middle_tone(pixels_in(&pic, bounds)).expect("plate has pixels")
}

fn mean_brightness(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> f32 {
	let bounds = cx.update_window(window, |_, window, _| window.find(reg(name)).bounds()).unwrap();
	let pic = headless::picture(cx, window, "verdict-step");
	let pixels = pixels_in(&pic, bounds);
	let sum: f32 = pixels.iter().map(|p| (f32::from(p.0[0]) + f32::from(p.0[1]) + f32::from(p.0[2])) / (3. * 255.)).sum();
	sum / pixels.len().max(1) as f32
}

/// The file a kept sentence came from is named in full on a card from earlier, on as many lines as
/// its name needs.
#[test]
fn a_long_file_name_under_a_kept_sentence_stays_inside_its_card() {
	let (mut cx, window, frame) = open_space_chat(720., 900., clock::now_ms(), None);
	let name = "Lecture 14 Conditional probability and Bayes theorem with worked medical testing examples and solutions to the odd numbered problems, annotated.pdf";
	let mut record = space_chat_record(None, None);
	record.items.push(RecordItem::FromEarlier {
		id: "rv_long".into(),
		details: json!({
			"topic": "Bayes' rule",
			"quiz": { "question": "What is a base rate?" },
			"answer": { "correct": true },
			"kept": { "text": "Rare events stay rare.", "source": format!("[[f_0123456789ab/p. 12/{name}]]") }
		}),
	});
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		page.update(cx, |page, cx| page.apply_record(record, false, cx));
	});
	settle(&mut cx, window);
	let (source, card) = cx
		.update_window(window, |_, window, _| {
			let find = |start: &str| window.elements().iter().find(|each| each.path().last().is_some_and(|id| format!("{id:?}").contains(start))).map(|each| each.bounds());
			(find("review-kept-source").expect("the file is not named"), find("lesson:review-card").expect("the card is not drawn"))
		})
		.unwrap();
	assert!(source.right() <= card.right() && source.size.height > px(20.), "the name {source:?} is not wrapped in its card {card:?}");
	assert_clean(&mut cx, window, 720., "a long file name under a kept sentence");
}

#[test]
fn submitting_a_graded_choice_right_shows_immediate_green_verdict_while_waiting_for_teacher() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let right = choice_right();
	let unpicked = (right + 1) % 4;
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right}")));

	// Submit via the real Answer button without calling apply_fixture_verdict.
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

	let (busy, judged) = cx.update(|cx| {
		let page = frame.read(cx).lesson().read(cx);
		let judged = matches!(&page.waits, Waits::Asking(a) if a.judged.is_some());
		(page.busy(), judged)
	});
	assert!(busy, "teacher turn should be busy immediately after submitting");
	assert!(judged, "graded choice submission must set asking.judged immediately");

	// Measure 120 fps frames across the 240 ms verdict entrance: no single frame jumps over 0.1.
	let plate_name = format!("lesson:choice-{right}");
	let mut brightness = vec![mean_brightness(&mut cx, window, &plate_name)];
	for _ in 0..36 {
		cx.background_executor.advance_clock(Duration::from_micros(8333));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		brightness.push(mean_brightness(&mut cx, window, &plate_name));
	}
	let max_step = brightness.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0_f32, f32::max);
	assert!(max_step <= 0.1, "verdict plate brightness jumped {max_step:.3} in one 120 Hz frame (limit 0.1)");

	// Stop animations on the wait shimmer only for screenshot/cleanliness? Wait block shimmers
	// continuously while busy, so check geometric rules while busy and verify verdict elements.
	assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{right}-verdict").into())), "Right verdict word missing while teacher is reading");
	assert!(shows(&mut cx, window, reg("lesson:wait")), "wait block missing while teacher is reading");

	let right_px = plate_tone(&mut cx, window, &plate_name);
	let other_px = plate_tone(&mut cx, window, &format!("lesson:choice-{unpicked}"));
	assert!(
		right_px.0[1] > right_px.0[0].saturating_add(14) && right_px.0[1] > right_px.0[2].saturating_add(4),
		"picked right choice plate must look unmistakably green, got rgb({},{},{})",
		right_px.0[0],
		right_px.0[1],
		right_px.0[2]
	);
	assert!(
		other_px.0[1] <= other_px.0[2],
		"unpicked choice plate should stay neutral dark glass without green tint, got rgb({},{},{})",
		other_px.0[0],
		other_px.0[1],
		other_px.0[2]
	);

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "verdict-right-while-waiting breaches:\n{}", breaches.join("\n"));
	export_shot(&mut cx, window, "verdict-right-while-waiting");

	// Stop clears local sent + judged and unlocks choices again cleanly.
	click_and_settle(&mut cx, window, ctl("lesson", "stop"));
	let unlocked = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(a) => a.sent.is_none() && a.judged.is_none(),
		_ => false,
	});
	assert!(unlocked, "Stop in local mode must clear both sent and judged");
	assert!(shows(&mut cx, window, ctl("lesson", &format!("choice-{right}"))), "choice must be clickable again after Stop");
	assert_clean(&mut cx, window, 1440., "verdict-after-stop");
}

#[test]
fn submitting_a_graded_choice_wrong_marks_wrong_and_reveals_right_immediately() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let right = choice_right();
	let wrong = (right + 2) % 4;
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{wrong}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	for _ in 0..20 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	assert!(cx.update(|cx| matches!(&frame.read(cx).lesson().read(cx).waits, Waits::Asking(a) if a.judged.is_some())));
	assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{wrong}-verdict").into())), "Wrong verdict word missing");
	let choices = cx.update_window(window, |_, window, _| window.find(reg("lesson:choices")).bounds()).unwrap();
	let last_plate = cx.update_window(window, |_, window, _| window.find(reg("lesson:choice-3")).bounds()).unwrap();
	assert!((choices.bottom() - last_plate.bottom()).abs() < px(1.), "a line under the plates says again what they show: {choices:?} and {last_plate:?}");

	// Marks and colors show the rest, so a screen reader gets words for them.
	let mut read = |at: usize, part: &str| heard(&mut cx, window, &ElementId::Name(format!("heard:lesson:choice-{at}-{part}").into()));
	assert_eq!([wrong, right].map(|at| read(at, "letter")), [wrong, right].map(|at| Some(choice_letter(at).to_string())));
	assert_eq!((read(wrong, "verdict"), read(right, "verdict").as_deref()), (None, Some("Right")));

	let wrong_px = plate_tone(&mut cx, window, &format!("lesson:choice-{wrong}"));
	let right_px = plate_tone(&mut cx, window, &format!("lesson:choice-{right}"));
	assert!(
		wrong_px.0[0] > wrong_px.0[1].saturating_add(16),
		"picked wrong plate must look crimson, got rgb({},{},{})",
		wrong_px.0[0],
		wrong_px.0[1],
		wrong_px.0[2]
	);
	assert!(
		right_px.0[1] > right_px.0[0].saturating_add(10),
		"revealed right plate must look green, got rgb({},{},{})",
		right_px.0[0],
		right_px.0[1],
		right_px.0[2]
	);

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "verdict-wrong-revealed breaches:\n{}", breaches.join("\n"));
	export_shot(&mut cx, window, "verdict-wrong-revealed");
}

#[test]
fn submitting_a_multi_select_quiz_shows_right_wrong_and_revealed_right() {
	let now = clock::now_ms();
	let question = multi_choice_question();
	let right_set = question.right_indices().to_vec();
	assert_eq!(right_set.len(), 2);
	let picked_right = right_set[0];
	let missed_right = right_set[1];
	let picked_wrong = (0..question.choices().len()).find(|i| !right_set.contains(i)).expect("a wrong option");

	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(question));
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{picked_right}")));
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{picked_wrong}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	for _ in 0..20 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	assert!(cx.update(|cx| matches!(&frame.read(cx).lesson().read(cx).waits, Waits::Asking(a) if a.judged.is_some())));
	assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{picked_right}-verdict").into())), "picked right choice missing Right label");
	assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{picked_wrong}-verdict").into())), "picked wrong choice missing Wrong label");
	assert!(!shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{missed_right}-verdict").into())), "unpicked revealed right choice should not duplicate Right label");

	let missed_px = plate_tone(&mut cx, window, &format!("lesson:choice-{missed_right}"));
	assert!(
		missed_px.0[1] > missed_px.0[0].saturating_add(10),
		"missed right choice must reveal emerald green, got rgb({},{},{})",
		missed_px.0[0],
		missed_px.0[1],
		missed_px.0[2]
	);

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "verdict-multiselect breaches:\n{}", breaches.join("\n"));
	export_shot(&mut cx, window, "verdict-multiselect");
}

/// The only pick of a "select all" question is marked by itself, though the answer as a whole is wrong.
#[test]
fn the_one_right_pick_of_a_select_all_question_is_marked_right() {
	let question = multi_choice_question();
	let picked = question.right_indices()[0];
	let (mut cx, window, _) = open_space_chat(1440., 900., clock::now_ms(), Some(question));
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{picked}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	for _ in 0..20 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	let [red, green, ..] = plate_tone(&mut cx, window, &format!("lesson:choice-{picked}")).0;
	assert!(green > red.saturating_add(10), "the right pick is drawn wrong: red {red}, green {green}");
}

#[test]
fn settled_answered_cards_show_right_wrong_partial_and_skipped_cleanly() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	let mut record = space_chat_record(None, None);
	record.items = vec![
		RecordItem::Teacher("Let's review your last four checks on relations and base rates.".into()),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_r".into(),
			question: "What is the inverse relation $R^{-1}$ for $R = \\{(3, 2), (3, 4)\\}$?".into(),
			details: None,
			options: vec!["{(2, 3), (4, 3)}".into(), "{(3, 2), (4, 3)}".into()],
			is_choice: true,
			is_code: false,
			given_text: Some("{(2, 3), (4, 3)}".into()),
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Right),
			right_text: Some("{(2, 3), (4, 3)}".into()),
			thinking: None,
			files: Vec::new(),
			more: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_w".into(),
			question: "Roughly what is $P(D \\mid +)$ for a $1\\%$ base rate?".into(),
			details: None,
			options: vec!["About 99%".into(), "About 50%".into(), "About 9%".into()],
			is_choice: true,
			is_code: false,
			given_text: Some("About 99%".into()),
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Wrong),
			right_text: Some("About 9%".into()),
			thinking: None,
			files: Vec::new(),
			more: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_p".into(),
			question: "Compute the posterior probability $P(D \\mid +)$.".into(),
			details: None,
			options: Vec::new(),
			is_choice: false,
			is_code: false,
			given_text: Some("P(D | +) = 0.09".into()),
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Partial),
			right_text: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_s".into(),
			question: "Check the symmetry property.".into(),
			details: None,
			options: vec!["Symmetric".into(), "Antisymmetric".into()],
			is_choice: true,
			is_code: false,
			given_text: None,
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		}),
	];
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
	settle(&mut cx, window);

	for at in 1..=4 {
		assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:answered-{at}-verdict").into())), "answered-{at} verdict chip missing");
	}
	assert_clean(&mut cx, window, 1440., "verdict-settled-answered");
	export_shot(&mut cx, window, "verdict-settled-answered");
}

#[test]
fn open_ended_written_and_ungraded_option_questions_are_never_judged_locally() {
	let now = clock::now_ms();

	// 1. Open-ended written question stays unjudged on submit.
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(typed_question()));
	let input = cx.update(|cx| frame.read(cx).lesson().read(cx).written_input.clone());
	cx.update_window(window, |_, window, cx| {
		input.update(cx, |i, cx| i.focus(window, cx));
		window.input("Because healthy positives outnumber sick positives.", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let written_state = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(a) => (a.sent.is_some(), a.judged.is_some()),
		_ => (false, false),
	});
	assert_eq!(written_state, (true, false), "written question must never set asking.judged locally");

	// 2. Ungraded ask_user_question with options stays unjudged on submit.
	let ask_opts = build_pending_question(
		"call_ask_opts",
		None,
		"ask_user_question",
		&json!({
			"question": "Which pace works better right now?",
			"options": [
				{ "label": "Step by step", "value": "steady" },
				{ "label": "Fast overview", "value": "fast" }
			]
		}),
	);
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(ask_opts));
	click_and_settle(&mut cx, window, ctl("lesson", "choice-0"));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let ask_state = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(a) => (a.sent.is_some(), a.judged.is_some()),
		_ => (false, false),
	});
	assert_eq!(ask_state, (true, false), "ungraded ask_user_question with options must never set asking.judged locally");
	assert!(!shows(&mut cx, window, ElementId::Name("txt:lesson:choice-0-verdict".into())), "ungraded option question must not render a Right/Wrong verdict");
}

#[test]
fn a_sent_prediction_shows_no_verdict_whatever_was_picked() {
	let options = json!([{ "label": "2^n" }, { "label": "n!" }]);
	let quiz = build_pending_question("q_predict", None, "quiz", &json!({ "type": "predict", "question": "Which grows faster?", "options": options, "correctAnswer": "n!" }));
	for pick in 0..2 {
		let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), Some(quiz.clone()));
		click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{pick}")));
		cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let state = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
			Waits::Asking(a) => (a.sent.is_some(), a.judged.is_some()),
			_ => (false, false),
		});
		assert_eq!(state, (true, false), "choice {pick} of a prediction is judged");
		for at in 0..2 {
			assert!(!shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{at}-verdict").into())), "choice {at} of a prediction has a verdict");
		}
	}
}

/// A missed prediction names the right answer under its folded line and once in the opened card,
/// with no verdict tag either way.
#[test]
fn a_missed_prediction_names_the_right_answer_under_its_line_at_all_four_widths() {
	let words = |kind: &str, name: &str| ElementId::Name(format!("{kind}:lesson:answered-0-{name}").into());
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let mut record = space_chat_record(None, None);
		let missed = AnsweredRecord { question: "How likely is the disease?".into(), given_text: Some("About 50%".into()), verdict: None, thinking: None, more: None, ..answered_choice("q_missed") };
		record.items = vec![RecordItem::Answered(missed)];
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		// The folded card cuts its lines to one, and the open card wraps them.
		for (state, kind) in [("folded", "cut"), ("open", "txt")] {
			cx.update_window(window, |_, window, _| {
				let card = window.find(reg("lesson:answered-0")).bounds();
				let (question, right) = (window.find(words(kind, "q")).bounds(), window.find(words(kind, "right")).bounds());
				assert!(right.top() >= question.bottom() && right.bottom() <= card.bottom(), "{state} at {width}: the right answer {right:?} is not under {question:?} in {card:?}");
			})
			.unwrap();
			assert!(shows(&mut cx, window, words("txt", "right-was")), "{state} at {width}: nothing says which answer is the right one");
			assert!(!shows(&mut cx, window, words("txt", "verdict")), "{state} at {width}: a prediction has a verdict tag");
			assert_clean(&mut cx, window, width, &format!("verdict-prediction {state} at {width}"));
			export_shot(&mut cx, window, &format!("verdict-prediction-{state}-{width}"));
			click_and_settle(&mut cx, window, ctl("lesson", "answered-toggle-0"));
		}
	}
}

#[test]
fn a_wrong_typed_answer_says_what_the_answer_was_on_a_row_of_its_own() {
	let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), Some(typed_question()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let input = cx.update(|cx| page.read(cx).written_input.clone());
	type_into(&mut cx, window, &input, "because the list is sorted");
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, None, cx)));
	settle(&mut cx, window);
	let words = |name: &str| ElementId::Name(format!("txt:lesson:{name}").into());
	let (given, verdict, was) = cx
		.update_window(window, |_, window, _| (window.find(words("typed-answer")).bounds(), window.find(words("typed-verdict")).bounds(), window.find(words("typed-answer-was")).bounds()))
		.unwrap();
	assert_eq!(was.left(), given.left(), "the two rows start at different places");
	assert!(was.top() - given.bottom() >= px(13.), "the rows stand too close: {given:?} and {was:?}");
	assert!(verdict.left() - given.right() < px(24.), "the verdict stands away from the answer: {given:?} and {verdict:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "typed answer breaches:\n{}", breaches.join("\n"));
	export_shot(&mut cx, window, "verdict-typed-wrong");
}

#[test]
fn an_answer_typed_in_words_is_cut_when_folded_and_wraps_when_open() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let mut record = space_chat_record(None, None);
	record.items = vec![RecordItem::Answered(AnsweredRecord {
		tool_call_id: "q_words".into(),
		question: "Why does binary search work here?".into(),
		details: None,
		options: Vec::new(),
		is_choice: false,
		is_code: false,
		given_text: Some("Because the list is sorted, each comparison with the middle item tells you which half cannot hold the target, so you may throw that half away and look again in the other one, and a list that halves each time runs out after about log n steps.".into()),
		own_words: None,
		dont_know: false,
		verdict: Some(Verdict::Partial),
		right_text: Some("The list is sorted, so each comparison removes half of it.".into()),
		thinking: None,
		files: Vec::new(),
		more: None,
	})];
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ElementId::Name("cut:lesson:answered-0".into())), "the folded card does not write the answer as words");

	click_and_settle(&mut cx, window, ctl("lesson", "answered-toggle-0"));
	let (card, answer) = cx
		.update_window(window, |_, window, _| (window.find(reg("lesson:answered-0")).bounds(), window.find(ElementId::Name("txt:lesson:answered-0".into())).bounds()))
		.unwrap();
	assert!(answer.size.height > px(40.), "the long answer stays on one line: {answer:?}");
	assert!(answer.left() >= card.left() && answer.right() <= card.right() && answer.bottom() <= card.bottom(), "the answer {answer:?} leaves its card {card:?}");
	assert!(shows(&mut cx, window, ElementId::Name("txt:lesson:answered-0-right".into())), "the right answer is missing");
	assert_clean(&mut cx, window, 1440., "verdict-typed-words");
}

/// An opened quiz card tells a right answer why as well: the code the question came with, the kind of
/// question and how sure the learner was, the answer, the options that were not it, then the
/// explanation. Folded, none of it shows.
#[test]
fn an_opened_right_answer_shows_its_kind_the_other_options_and_why_at_all_four_widths() {
	const PARTS: [&str; 6] = ["reg:lesson:answered-0-details-drawn", "txt:lesson:answered-0-kind", "txt:lesson:answered-0", "txt:lesson:answered-0-other-0", "txt:lesson:answered-0-other-1", "reg:lesson:answered-0-explanation-drawn"];
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let mut record = space_chat_record(None, None);
		record.items = vec![RecordItem::Answered(AnsweredRecord { details: Some("```c\nint a[3] = {1, 2, 3};\nprintf(\"%d\", a[1]);\n```".into()), ..answered_choice("q_why") })];
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ElementId::Name(PARTS[0].into())), "the folded card shows its details at {width}");
		click_and_settle(&mut cx, window, ctl("lesson", "answered-toggle-0"));
		settle(&mut cx, window);
		export_shot(&mut cx, window, &format!("verdict-why-{width}"));
		cx.update_window(window, |_, window, _| {
			let card = window.find(reg("lesson:answered-0")).bounds();
			let mut above = card.top();
			for part in PARTS {
				let at = window.try_find(ElementId::Name(part.into())).unwrap_or_else(|| panic!("the opened card lacks {part} at {width}")).bounds();
				assert!(at.top() >= above && at.bottom() <= card.bottom(), "{part} at {at:?} is out of its order in {card:?} at {width}");
				above = at.bottom();
			}
		})
		.unwrap();
		assert_clean(&mut cx, window, width, &format!("verdict-why at {width}"));
	}
}

/// A right answer in the learner's own words or form names the teacher's too, and one written the
/// same is not said twice.
#[test]
fn an_opened_right_written_answer_names_the_teachers_unless_it_is_the_same() {
	for (given, names_right) in [("Each comparison drops half of the list.", true), ("Halve the list each time.", false)] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let mut record = space_chat_record(None, None);
		let written = AnsweredRecord { is_choice: false, options: Vec::new(), given_text: Some(given.into()), right_text: Some("Halve the list each time.".into()), more: None, ..answered_choice("q_written") };
		record.items = vec![RecordItem::Answered(written)];
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("lesson", "answered-toggle-0"));
		assert_eq!(shows(&mut cx, window, ElementId::Name("txt:lesson:answered-0-right".into())), names_right, "{given}");
		assert_clean(&mut cx, window, 1440., "verdict-right-written");
	}
}

/// Code, bold and math are drawn in a folded card's question and answer alike, on one line.
#[test]
fn a_folded_card_is_one_line_high_and_draws_the_code_and_math_in_its_words() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let cards = [
		("Is the list sorted?", "Yes"),
		("What does **this** print?\n```python\nx = 3\n\nprint(x)\nprint(x)\n```", "`3`\n\n**twice**"),
		("What is $x^{2}$ when $x = 3$?", "$3^{2}$ or $a_{n-1}$"),
	];
	let answered = |(at, (question, given)): (usize, (&'static str, &'static str))| {
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: format!("q_{at}").into(),
			question: question.into(),
			details: None,
			options: Vec::new(),
			is_choice: true,
			is_code: false,
			given_text: Some(given.into()),
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Right),
			right_text: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		})
	};
	let mut record = space_chat_record(None, None);
	record.items = cards.into_iter().enumerate().map(answered).collect();
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);

	for name in ["answered-1-q", "answered-1", "answered-2-q", "answered-2"] {
		assert!(!shows(&mut cx, window, ElementId::Name(format!("cut:lesson:{name}").into())), "{name} is written with its signs");
	}
	let height = |cx: &mut HeadlessAppContext, at: usize| cx.update_window(window, |_, window, _| window.find(reg(&format!("lesson:answered-{at}"))).bounds().size.height).unwrap();
	let (plain, code, math) = (height(&mut cx, 0), height(&mut cx, 1), height(&mut cx, 2));
	assert!((code - plain).abs() < px(1.), "a card with code is {code:?} high, where plain words take {plain:?}");
	assert!(math < plain * 1.5, "a card with math is {math:?} high, where plain words take {plain:?}");

	let clip = reg("clip:lesson:answered-2");
	let (room, formulas) = cx
		.update_window(window, |_, window, _| {
			let elements = window.elements();
			let formulas = elements.iter().filter(|el| el.path().contains(&clip) && el.path().last() == Some(&ElementId::from("txt:math"))).map(|el| el.bounds()).collect::<Vec<_>>();
			(window.find(clip.clone()).bounds(), formulas)
		})
		.unwrap();
	assert_eq!(formulas.len(), 2, "the folded answer does not draw its two formulas");
	for formula in formulas {
		assert!(formula.right() <= room.right() + px(1.) && formula.bottom() <= room.bottom() + px(1.), "the formula {formula:?} leaves the answer's room {room:?}");
	}
}

#[test]
fn verdict_respects_reduce_motion_with_zero_frames_at_rest() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	cx.update(|cx| cx.set_reduce_motion(true));
	let right = choice_right();
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |p, cx| p.set_fixture_work(None, Vec::new(), cx));
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let verdict_id = ElementId::Name(format!("txt:lesson:choice-{right}-verdict").into());
	let at_start = cx.update_window(window, |_, window, _| window.find(verdict_id.clone()).bounds()).unwrap();
	// Under Reduce Motion, positions do not travel; tone fades finish within 150 ms and rest at 0 frames.
	cx.background_executor.advance_clock(Duration::from_millis(150));
	cx.run_until_parked();
	settle(&mut cx, window);
	let at_end = cx.update_window(window, |_, window, _| window.find(verdict_id).bounds()).unwrap();
	assert_eq!(at_start, at_end, "Reduce Motion must not slide the verdict label");
	assert_clean(&mut cx, window, 1440., "verdict-reduce-motion");
}

struct TempDir(PathBuf);

impl Drop for TempDir {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

#[test]
fn failed_async_choice_submit_rolls_back_sent_and_judged() {
	let made = std::env::temp_dir().join(format!("gs-verdict-rollback-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = TempDir(std::fs::canonicalize(&made).unwrap());
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.0.join("data"), root.0.join("home"), root.0.join("tmp"), root.0.clone()), None);
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));
	settle(&mut cx, window);

	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut record = space_chat_record(Some(choice_question()), None);
	record.id = "chat_missing_for_rollback".into();
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.open_at(Place::SavedLesson("chat_missing_for_rollback".into()), cx));
		lesson.update(cx, |p, cx| p.apply_record(record, false, cx));
	});
	settle(&mut cx, window);

	let right = choice_right();
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right}")));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

	let optimistic = cx.update(|cx| match &lesson.read(cx).waits {
		Waits::Asking(a) => (a.sent.is_some(), a.judged.is_some()),
		_ => (false, false),
	});
	assert_eq!(optimistic, (true, true), "graded submit must set sent and judged optimistically");

	let mut rolled_back = false;
	for _ in 0..200 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
		if cx.update(|cx| lesson.read(cx).failure.is_some()) {
			rolled_back = true;
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	assert!(rolled_back, "async send_input against a missing chat must fail and set page.failure");
	settle(&mut cx, window);

	let after = cx.update(|cx| match &lesson.read(cx).waits {
		Waits::Asking(a) => (a.sent.is_none(), a.judged.is_none()),
		_ => (false, false),
	});
	assert_eq!(after, (true, true), "TurnRollback::clear_sent must clear both sent and judged on send failure");
	assert!(shows(&mut cx, window, ctl("lesson", &format!("choice-{right}"))), "choices must unlock after send failure rollback");
}

#[test]
fn dont_know_on_graded_choice_reveals_right_immediately_without_fixture_verdict() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let right = choice_right();
	let wrong = (right + 1) % 4;
	// Pick a wrong option first, then choose "I don't know" to ensure choices derive picked state
	// from asking.sent rather than stale picked_all.
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{wrong}")));
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |p, cx| p.dont_know(cx));
	});
	for _ in 0..20 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	assert!(cx.update(|cx| matches!(&frame.read(cx).lesson().read(cx).waits, Waits::Asking(a) if a.judged.is_some())));
	assert!(shows(&mut cx, window, ElementId::Name("txt:lesson:choices-didnt-know".into())), "I don't know line missing");
	assert!(!shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{wrong}-verdict").into())), "stale pre-click pick must not show a Wrong verdict label on I don't know");

	let right_px = plate_tone(&mut cx, window, &format!("lesson:choice-{right}"));
	assert!(
		right_px.0[1] > right_px.0[0].saturating_add(10),
		"right choice must reveal emerald on I don't know, got rgb({},{},{})",
		right_px.0[0],
		right_px.0[1],
		right_px.0[2]
	);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "dont-know-graded breaches:\n{}", breaches.join("\n"));
}

#[test]
fn judged_choices_hold_layout_across_narrow_and_medium_widths() {
	let now = clock::now_ms();
	let right = choice_right();
	let wrong = (right + 2) % 4;
	for (width, class) in [(640., Width::Narrow), (960., Width::Medium), (1100., Width::Medium)] {
		for (label, pick) in [("right", right), ("wrong", wrong)] {
			let (mut cx, window, _) = open_space_chat(width, 900., now, Some(choice_question()));
			click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{pick}")));
			cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
			for _ in 0..20 {
				cx.background_executor.advance_clock(Duration::from_millis(20));
				cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			}
			assert!(shows(&mut cx, window, ElementId::Name(format!("txt:lesson:choice-{pick}-verdict").into())), "{label} verdict missing at {width}");
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "verdict-{label}-{width} breaches:\n{}", breaches.join("\n"));
			if (width - 640.).abs() < 1. && label == "right" {
				export_shot(&mut cx, window, "verdict-right-narrow-640");
			}
		}
	}
}

#[test]
fn active_picked_right_verdict_label_clears_panel_contrast_on_dark_and_bright_looks() {
	let now = clock::now_ms();
	let right = choice_right();
	let looks_all = looks::all();
	for name in ["fog-start-blue", "fog-lightest-least-lightest", "picture-bright-least-green"] {
		let look = looks_all.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("missing look {name}"));
		let (mut cx, window, frame) = open_whole_in(size(px(1440.), px(900.)), |_| look.recolor(one_window_snapshot(now, 4, true, false)), Place::SavedLesson(CHAT_ID.into()));
		look.apply(&mut cx, window, &frame, None);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(space_chat_record(Some(choice_question()), None), false, cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right}")));
		cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answer"), cx)).unwrap();
		for _ in 0..20 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		let id = ElementId::Name(format!("txt:lesson:choice-{right}-verdict").into());
		let bounds = cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
		let pic = headless::picture(&mut cx, window, &format!("verdict-right-contrast-{name}"));
		let pixels = pixels_in(&pic, bounds);
		let ground = middle_tone(pixels.clone()).expect("verdict label ground pixels");
		let (ratio, ink) = pixels.into_iter().map(|p| (pixel_contrast(p, ground), p)).max_by(|a, b| a.0.total_cmp(&b.0)).expect("verdict label ink pixel");
		assert!(
			ratio >= PANEL_WORDS_FLOOR,
			"{name}: active picked Right verdict label contrast {ratio:.2} under {PANEL_WORDS_FLOOR} (ink {:?} on {:?})",
			&ink.0[..3],
			&ground.0[..3]
		);
	}
}
