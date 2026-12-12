//! Slowed-clock motion frame exporter and verifier for right-column glide, Plan -> File
//! swap zero-reflow, in-stream check Answer & Skip folds, and bright-key typing cross-fade.

use gpui_kit::test::TestWindowExt as _;
use gs_base::clock;

use super::{
	SLIDE_FILE, advance_and_render, assert_clean, bounds_of, export_shot, has_ancestor, open_space_chat, region_bounds, seed_slide_doc_and_preview, space_chat_record,
};
use crate::derive::lesson::Verdict;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::layout_check::lesson_fixture::{choice_question, choice_right};
use crate::layout_check::screens_one_window::{PROB, shows};
use crate::layout_check::{click_and_settle, settle};
use crate::records::lesson_items::AnsweredRecord;
use crate::view_state::RightTab;

#[test]
fn slowed_clock_motion_frames() {
	let now = clock::now_ms();
	check_m1_right_glide(now);
	check_m2_right_swap(now);
	check_m3_answer_fold(now);
	check_m4_skip_fold(now);
	check_m5_bright_key_typing(now);
}

fn check_m1_right_glide(now: i64) {
	// m1: Option+Cmd+B right column glide (368 -> 0 -> 368).
	let (mut cx, window, _) = open_space_chat(1440., 900., now, None);
	let open_w = region_bounds(&mut cx, window, "ow:lesson:right").expect("right column missing").size.width;
	assert!((f32::from(open_w) - 368.).abs() <= 4., "expected 368 pt right column, got {open_w:?}");
	cx.update_window(window, |_, window, cx| window.press("secondary-alt-b", cx)).unwrap();
	advance_and_render(&mut cx, window, 0);
	export_shot(&mut cx, window, "m1-right-glide-0ms");
	advance_and_render(&mut cx, window, 110);
	let mid_w = region_bounds(&mut cx, window, "ow:lesson:right").map(|b| f32::from(b.size.width)).unwrap_or(0.);
	assert!(mid_w > 10. && mid_w < 360., "expected mid-glide width between 10 and 360, got {mid_w}");
	export_shot(&mut cx, window, "m1-right-glide-110ms");
	advance_and_render(&mut cx, window, 110);
	export_shot(&mut cx, window, "m1-right-glide-220ms");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("ow-right:plan")), "right column did not close on Option+Cmd+B");
	assert_clean(&mut cx, window, 1440., "m1-right-closed");
	cx.update_window(window, |_, window, cx| window.press("secondary-alt-b", cx)).unwrap();
	settle(&mut cx, window);
	let reopened_w = region_bounds(&mut cx, window, "ow:lesson:right").expect("right column did not reopen").size.width;
	assert!((f32::from(reopened_w) - 368.).abs() <= 4., "reopened right column should be 368 pt, got {reopened_w:?}");
}

fn check_m2_right_swap(now: i64) {
	// m2: Plan -> File transition at fixed 368 pt (middle sheet width & passage-1 zero reflow).
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	cx.update(|cx| {
		frame.update(cx, |f, cx| {
			f.open_right_file(PROB.into(), SLIDE_FILE.into(), 12, true, cx);
			f.select_right_tab(PROB.into(), RightTab::Plan, cx);
		});
	});
	seed_slide_doc_and_preview(&mut cx, &frame, 12);
	settle(&mut cx, window);
	let sheet_before = region_bounds(&mut cx, window, "lesson:sheet").expect("lesson:sheet missing");
	let passage_before = bounds_of(&mut cx, window, reg("lesson:passage-1")).expect("passage-1 missing");
	cx.update_window(window, |_, window, cx| window.click(ctl("ow-right", "tab-file"), cx)).unwrap();
	for (ms, shot) in [(0, "m2-right-swap-0ms"), (110, "m2-right-swap-110ms"), (110, "m2-right-swap-220ms")] {
		advance_and_render(&mut cx, window, ms);
		let sheet_now = region_bounds(&mut cx, window, "lesson:sheet").expect("lesson:sheet vanished mid-swap");
		let passage_now = bounds_of(&mut cx, window, reg("lesson:passage-1")).expect("passage-1 vanished mid-swap");
		assert!((f32::from(sheet_now.size.width) - f32::from(sheet_before.size.width)).abs() < 0.5, "{shot}: middle sheet width shifted");
		assert!((f32::from(passage_now.size.width) - f32::from(passage_before.size.width)).abs() < 0.5, "{shot}: passage width shifted");
		assert!((f32::from(passage_now.origin.x) - f32::from(passage_before.origin.x)).abs() < 0.5, "{shot}: passage x shifted");
		if shot == "m2-right-swap-110ms" {
			assert!(shows(&mut cx, window, reg("ow-file:view")), "{shot}: right File view must stay visibly mounted mid-swap");
			let right_b = region_bounds(&mut cx, window, "ow:lesson:right").expect("right column missing mid-swap");
			let pic = headless::picture(&mut cx, window, "m2-mid-swap-probe");
			assert!(headless::ink_in(&pic, right_b) > 500, "{shot}: right column flashed blank mid-swap");
		}
		export_shot(&mut cx, window, shot);
	}
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("ow-file:view")), "File tab content did not appear after swap");
	assert_clean(&mut cx, window, 1440., "m2-right-swap-settled");
}

fn check_m3_answer_fold(now: i64) {
	// m3: Check Answer fold (stamps Right & folds to compact ~44 pt row).
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let right_idx = choice_right();
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	let active_h = f32::from(bounds_of(&mut cx, window, reg("lesson:check-card")).expect("check-card missing").size.height);
	assert!(active_h > 180., "active choice check card should be tall, got {active_h}");
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let right_record = space_chat_record(
		None,
		Some(AnsweredRecord {
			tool_call_id: "q_choice".into(),
			question: choice_question().question,
			options: vec!["About 99%".into(), "About 50%".into(), "About 9%".into(), "About 1%".into()],
			is_choice: true,
			given_text: Some("About 9%".into()),
			dont_know: false,
			verdict: Some(Verdict::Right),
			right_text: Some("About 9%".into()),
			thinking: None,
		}),
	);
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(right_record, false, cx)));
	// Frame 1 measures the new folded height inside `glide`'s prepaint; Frame 2 starts the fold at t=0ms.
	advance_and_render(&mut cx, window, 0);
	advance_and_render(&mut cx, window, 0);
	export_shot(&mut cx, window, "m3-check-answer-fold-0ms");
	advance_and_render(&mut cx, window, 110);
	export_shot(&mut cx, window, "m3-check-answer-fold-110ms");
	advance_and_render(&mut cx, window, 110);
	export_shot(&mut cx, window, "m3-check-answer-fold-220ms");
	settle(&mut cx, window);
	let answered_b = bounds_of(&mut cx, window, reg("lesson:answered-3")).expect("settled Right answered row missing");
	assert!(f32::from(answered_b.size.height) <= 56., "settled Right row should fold to ~44 pt, got {}", f32::from(answered_b.size.height));
	assert_clean(&mut cx, window, 1440., "m3-check-answer-fold-settled");
}

fn check_m4_skip_fold(now: i64) {
	// m4: Check Skip fold (folds cleanly to ~44 pt Skipped with zero red/green flash).
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let skipped_record = space_chat_record(
		None,
		Some(AnsweredRecord {
			tool_call_id: "q_choice".into(),
			question: choice_question().question,
			options: vec!["About 99%".into(), "About 50%".into(), "About 9%".into(), "About 1%".into()],
			is_choice: true,
			given_text: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
		}),
	);
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(skipped_record, false, cx)));
	advance_and_render(&mut cx, window, 0);
	advance_and_render(&mut cx, window, 0);
	let glide_id = || gpui_kit::ElementId::Name("glide:check:q_choice".into());
	let h_0ms = bounds_of(&mut cx, window, glide_id()).map(|b| f32::from(b.size.height)).unwrap_or(0.);
	export_shot(&mut cx, window, "m4-check-skip-fold-0ms");
	if let Some(card_b) = bounds_of(&mut cx, window, reg("lesson:answered-3")) {
		let pic = headless::picture(&mut cx, window, "m4-check-skip-flash-probe");
		let px_x = ((f32::from(card_b.left()) + 6.) * pic.scale).round() as u32;
		let px_y = ((f32::from(card_b.top()) + 6.) * pic.scale).round() as u32;
		let [r, g, b, _] = pic.image.get_pixel(px_x.min(pic.image.width() - 1), px_y.min(pic.image.height() - 1)).0;
		let chroma = r.max(g).max(b) - r.min(g).min(b);
		// The fog's own color shows through the card's glass, so the card is judged against the page
		// at the window's edge beside it.
		let [pr, pg, pb, _] = pic.image.get_pixel(2, px_y.min(pic.image.height() - 1)).0;
		let page = pr.max(pg).max(pb) - pr.min(pg).min(pb);
		assert!(chroma <= page + 24, "Skipped card flashed chromatic color rgb({r},{g},{b}) at t=0ms, over the page's rgb({pr},{pg},{pb})");
	}
	advance_and_render(&mut cx, window, 110);
	let h_110ms = bounds_of(&mut cx, window, glide_id()).map(|b| f32::from(b.size.height)).unwrap_or(0.);
	export_shot(&mut cx, window, "m4-check-skip-fold-110ms");
	advance_and_render(&mut cx, window, 110);
	let h_220ms = bounds_of(&mut cx, window, glide_id()).map(|b| f32::from(b.size.height)).unwrap_or(0.);
	assert!(h_0ms > h_110ms + 20. && h_110ms > h_220ms + 10., "m4 skip fold must glide smoothly across 0ms ({h_0ms}) -> 110ms ({h_110ms}) -> 220ms ({h_220ms})");
	export_shot(&mut cx, window, "m4-check-skip-fold-220ms");
	settle(&mut cx, window);
	let skipped_b = bounds_of(&mut cx, window, reg("lesson:answered-3")).expect("settled Skipped row missing");
	assert!(f32::from(skipped_b.size.height) <= 56., "settled Skipped row should fold to ~44 pt, got {}", f32::from(skipped_b.size.height));
	assert_clean(&mut cx, window, 1440., "m4-check-skip-fold-settled");
}

fn check_m5_bright_key_typing(now: i64) {
	// m5: Typing in "Ask anything" quiets Answer and lights Send in 110 ms.
	let right_idx = choice_right();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "answer"), "card-tile"), "Answer must be bright before typing");
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "send"), "plate"), "Send must be quiet before typing");
	export_shot(&mut cx, window, "m5-bright-key-typing-beforems");
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| {
		let input = lesson.read(cx).writing.read(cx).input().clone();
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input("Wait, why is the base rate 1%?", cx);
	})
	.unwrap();
	advance_and_render(&mut cx, window, 110);
	advance_and_render(&mut cx, window, 10);
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "answer"), "card-plate"), "Answer must quiet once learner types in Ask anything");
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "send"), "tile"), "Send must light once learner types in Ask anything");
	export_shot(&mut cx, window, "m5-bright-key-typing-afterms");
	settle(&mut cx, window);
	assert_clean(&mut cx, window, 1440., "m5-bright-key-typing-settled");
}
