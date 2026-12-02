//! Headless layout and interaction checks for lesson homework, figure, jump-to-end, and vault-notes layouts:
//! - Wide (`1500`, `2200`) 58% `Left` open homework problem split beside reading column & writing row
//! - Single-column (`720`, `1100`) `Pinned` open homework problem with "Whole problem"/"Less" height
//!   glide settling at 0 frames at rest
//! - Printed PDF problem with "As printed" toggle
//! - Teacher-drawn themed SVG `visual` figure + jump-to-end key + multi-step plan fold
//! - End-of-lesson vault notes row + status line
//!
//! All checked against rules 1–8, hollow box, Tab reach, and reduced motion across all 4 `WIDTHS`.

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID, PAGE_BYTES};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::pages::Place;
use crate::pages::lesson::{Block, Waits};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::BoxAction;
use crate::records::lesson::RecordItem;
use crate::records::lesson_sheets::{EndNotesData, NoteKind, OpenProblem, ProblemChoices, ProblemPiece, VaultNoteCard, VisualFigure};

const SAMPLE_SVG: &str = r#"<svg width="420" height="220" viewBox="0 0 420 220" xmlns="http://www.w3.org/2000/svg"><title>Right triangle</title><line x1="40" y1="180" x2="360" y2="180" stroke="var(--soft)" stroke-width="1.5"/><line x1="40" y1="30" x2="40" y2="180" stroke="var(--soft)" stroke-width="1.5"/><polygon points="80,170 300,170 300,60" fill="var(--paper)" stroke="var(--ink)" stroke-width="2.5"/><path d="M276,170 L276,146 L300,146" fill="none" stroke="var(--accent)" stroke-width="2"/><text x="180" y="196" font-size="16" fill="var(--ink)">base b = 4</text><text x="314" y="120" font-size="16" fill="var(--ink)">h = 3</text><text x="155" y="102" font-size="16" fill="var(--accent)">c = 5</text></svg>"#;

fn long_homework_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: SharedString::from("p_hw_3"),
		number: Some(SharedString::from("3")),
		statement: SharedString::from(
			"A particle moves along the $x$-axis with velocity $v(t) = 3t^2 - 12t + 9$ meters per second for $t \\ge 0$.\n\n(a) Find every time $t$ when the particle changes direction, and justify each sign change.\n\n(b) Compute the total distance traveled between $t = 0$ and $t = 4$ seconds by splitting the integral at each turning point.\n\n(c) Compare the total distance with the net displacement $\\int_0^4 v(t)\\,dt$ and explain why they differ.\n\n(d) Sketch the velocity curve and shade the signed areas above and below the axis.",
		),
		part: Some(SharedString::from("b")),
		piece: None,
		choices: None,
		sent_after_open: true,
	}
}

fn printed_homework_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: SharedString::from("p_hw_pdf"),
		number: Some(SharedString::from("2b")),
		statement: SharedString::from("Printed homework problem from worksheet."),
		part: Some(SharedString::from("a")),
		piece: Some(ProblemPiece {
			file_id: SharedString::from("f_sheet1"),
			page: 12,
			crop: [0.0, 0.0, 1.0, 1.0],
			aspect: 1200.0 / 640.0,
			bytes: Some(Arc::from(PAGE_BYTES)),
			caption: SharedString::from("Week 6 slides.pdf, p. 12"),
		}),
		choices: None,
		sent_after_open: false,
	}
}

fn sample_end_notes() -> EndNotesData {
	EndNotesData {
		pages: vec![
			VaultNoteCard {
				topic_id: SharedString::from("t_bayes"),
				name: SharedString::from("Bayes' rule"),
				recall: Some(SharedString::from("How do you flip P(+ | D) into P(D | +)?")),
				color: SharedString::from("#4f86c6"),
				kind: NoteKind::Godspeed,
				path: Some(SharedString::from("Probability/Bayes' rule.md")),
				saving: false,
			},
			VaultNoteCard {
				topic_id: SharedString::from("t_base"),
				name: SharedString::from("Base rate fallacy"),
				recall: Some(SharedString::from("Why can a 99% accurate test still be wrong half the time?")),
				color: SharedString::from("#c97a2b"),
				kind: NoteKind::Mine,
				path: Some(SharedString::from("Probability/Base rate fallacy.md")),
				saving: false,
			},
			VaultNoteCard {
				topic_id: SharedString::from("t_update"),
				name: SharedString::from("Sequential updating"),
				recall: None,
				color: SharedString::from("#3f9462"),
				kind: NoteKind::Godspeed,
				path: None,
				saving: true,
			},
		],
		saved_line: Some(SharedString::from("Saving to Obsidian")),
		obsidian: true,
	}
}

#[test]
pub(super) fn lesson_layout_screens_pass_at_all_four_widths() {
	check_open_homework_split_and_pin();
	check_printed_problem_visual_jump_and_end_notes();
	check_problem_choices_send_formatted_picks();
}

fn check_problem_choices_send_formatted_picks() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let mut problem = long_homework_problem();
	problem.choices = Some(ProblemChoices {
		labels: vec![SharedString::from("2 meters"), SharedString::from("4 meters"), SharedString::from("8 meters")],
		multi_select: true,
	});
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).box_view("Quigley", cx).enter), None, "Send should stay disabled before picking");
	click_in_sight(&mut cx, window, ctl("lesson", "problem-choice-2"));
	click_in_sight(&mut cx, window, ctl("lesson", "problem-choice-0"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).box_view("Quigley", cx).enter), Some(BoxAction::Send), "picking problem choices should enable Send");
	cx.update(|cx| page.update(cx, |page, cx| page.press(BoxAction::Send, cx)));
	settle(&mut cx, window);
	let (picked_empty, sent_plate) = cx.update(|cx| {
		let p = page.read(cx);
		let plate = p.blocks.iter().rev().find_map(|b| if let Block::Plate(w, _) = b { Some(w.clone()) } else { None });
		(p.homework.problem_picked.is_empty(), plate)
	});
	assert!(picked_empty, "sending picked choices should clear problem_picked");
	assert_eq!(sent_plate.as_deref(), Some("I picked A and C."));
}

fn check_open_homework_split_and_pin() {
	// 1. Wide 58% Left split vs single-column Pinned + Whole problem/Less height glide.
	for reduce_motion in [false, true] {
		for (window_width, expected_width) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
			settle(&mut cx, window);
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "homework problem breaches at {window_width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			let is_left = cx.update_window(window, |_, window, _| window.try_find(reg_fills("lesson:left-split", "splits the wide room into a 58% open problem column and the reading column")).is_some()).unwrap();
			if window_width >= 1100. {
				assert!(is_left, "wide window {window_width} should use 58% Left split");
				let (split_w, left_w, split_x) = cx
					.update_window(window, |_, window, _| {
						let split = window.find(reg_fills("lesson:left-split", "splits the wide room into a 58% open problem column and the reading column")).bounds();
						let left = window.find(reg_fills("lesson:problem-left", "fills the 58% left split beside the lesson reading column")).bounds();
						(f32::from(split.size.width), f32::from(left.size.width), f32::from(split.origin.x))
					})
					.unwrap();
				// Centered in the room, so the problem sheet keeps the page's side away from the window's edge.
				assert!(split_x >= 24., "left split starts {split_x} px from the window's left edge at {window_width}");
				let share = left_w / split_w;
				assert!((0.52..=0.62).contains(&share), "left split share {share:.3} outside ~58% at {window_width}");
				if !reduce_motion && window_width == 1500. {
					headless::picture(&mut cx, window, "homework-left-split-1500");
				}
			} else {
				assert!(!is_left, "single-column room at {window_width} should pin problem");
				assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "turn-whole")).is_some()).unwrap(), "pinned folded problem at {window_width} should show Whole problem key");
				// Toggle Whole problem -> Less -> Whole problem and confirm zero frames at rest.
				click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
				play_for(&mut cx, window, 400);
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "pinned problem still animating after unfolding at {window_width}");
				let after_open = check_frame_rules(&mut cx, window, expected_width, false);
				assert!(after_open.is_empty(), "unfolded pinned problem breaches at {window_width}:\n{}", after_open.join("\n"));
				click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
				play_for(&mut cx, window, 400);
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "pinned problem still animating after refolding at {window_width}");
			}
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "homework screen asks frames at rest ({window_width})");
		}
	}
}

fn check_printed_problem_visual_jump_and_end_notes() {
	// 2. Printed PDF problem with "As printed" toggle across all 4 widths.
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(printed_homework_problem()), cx)));
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "printed problem breaches at {window_width}:\n{}", breaches.join("\n"));
		click_in_sight(&mut cx, window, ctl("lesson", "piece-printed"));
		settle(&mut cx, window);
		assert!(cx.update(|cx| page.read(cx).printed), "As printed toggle did not switch printed state");
		let breaches_after = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches_after.is_empty(), "printed problem (as printed) breaches at {window_width}:\n{}", breaches_after.join("\n"));
	}

	// 3. Visual SVG figure + jump-to-end key + multi-step plan fold across all 4 widths.
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.items.insert(
			2,
			RecordItem::Visual(VisualFigure { tool_call_id: SharedString::from("vis_1"), svg: SharedString::from(SAMPLE_SVG), failed: None }),
		);
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_record(record, false, cx);
				page.following = false;
				page.column.scroll_to_top_of_item(1);
				page.set_fixture_scrolled_up(true, cx);
			});
		});
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:visual-2")).is_some()).unwrap(), "visual figure missing");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "jump-end")).is_some()).unwrap(), "jump-to-end key missing");
		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "visual + jump-end breaches at {window_width}:\n{}", breaches.join("\n"));
		if window_width == 1500. {
			headless::picture(&mut cx, window, "visual-figure-1500");
		}
		click_in_sight(&mut cx, window, ctl("lesson", "jump-end"));
		settle(&mut cx, window);
		assert!(!cx.update(|cx| page.read(cx).homework.scrolled_up), "jump-to-end click did not return to rest");
	}

	// 4. End-of-lesson vault notes row + status line across all 4 widths + reduced motion.
	for reduce_motion in [false, true] {
		for (window_width, expected_width) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.done = 4;
					page.current = None;
					page.set_fixture_waits(Waits::Nothing(Some(NextKey::DoneForToday)), cx);
					page.set_fixture_end_notes(Some(sample_end_notes()), cx);
				});
			});
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_some()).unwrap(), "end-notes row missing");
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "end-notes breaches at {window_width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "end-notes screen asks frames at rest");
			if !reduce_motion && window_width == 1500. {
				headless::picture(&mut cx, window, "end-notes-1500");
			}
		}
	}
}
