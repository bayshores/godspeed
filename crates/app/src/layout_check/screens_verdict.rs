//! Headless Mac layout, pixel, motion, and reduced-motion checks for immediate multiple-choice
//! verdicts (right while waiting for the teacher, wrong with right revealed, multi-select,
//! ungraded/written non-judging, and settled answered cards).

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::{CHAT_ID, choice_question, choice_right, typed_question};
use super::pixels::{middle_tone, pixels_in};
use super::screens_chat_first_shots::{open_space_chat, space_chat_record};
use super::screens_questions::multi_choice_question;
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, views};
use crate::derive::lesson::Verdict;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::Waits;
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
	assert!(shows(&mut cx, window, ElementId::Name("txt:lesson:answer-was".into())), "The answer was line missing");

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
			options: vec!["{(2, 3), (4, 3)}".into(), "{(3, 2), (4, 3)}".into()],
			is_choice: true,
			given_text: Some("{(2, 3), (4, 3)}".into()),
			dont_know: false,
			verdict: Some(Verdict::Right),
			right_text: Some("{(2, 3), (4, 3)}".into()),
			thinking: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_w".into(),
			question: "Roughly what is $P(D \\mid +)$ for a $1\\%$ base rate?".into(),
			options: vec!["About 99%".into(), "About 50%".into(), "About 9%".into()],
			is_choice: true,
			given_text: Some("About 99%".into()),
			dont_know: false,
			verdict: Some(Verdict::Wrong),
			right_text: Some("About 9%".into()),
			thinking: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_p".into(),
			question: "Compute the posterior probability $P(D \\mid +)$.".into(),
			options: Vec::new(),
			is_choice: false,
			given_text: Some("P(D | +) = 0.09".into()),
			dont_know: false,
			verdict: Some(Verdict::Partial),
			right_text: None,
			thinking: None,
		}),
		RecordItem::Answered(AnsweredRecord {
			tool_call_id: "q_s".into(),
			question: "Check the symmetry property.".into(),
			options: vec!["Symmetric".into(), "Antisymmetric".into()],
			is_choice: true,
			given_text: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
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
