//! Headless layout and interaction checks for lesson homework, figure, jump-to-end, and vault-notes layouts:
//! - Wide (`1100` and up): the problem card, 360 to 520 wide, ending on the lesson sheet's line
//! - Single column (`720`): the problem strip with "Whole problem" and "Less" gliding to rest
//! - Printed PDF problem with "As printed" toggle
//! - Teacher-drawn themed SVG `visual` figure + jump-to-end key + multi-step plan fold
//! - End-of-lesson vault notes row + status line
//!
//! All checked against rules 1–8, hollow box, Tab reach, and reduced motion across all 4 `WIDTHS`.

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID, PAGE_BYTES};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{AnsweredBlock, Block, Waits};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::BoxAction;
use crate::reading::TeacherText;
use crate::derive::lesson::Verdict;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::{EndNotesData, NoteKind, OpenProblem, ProblemChoices, ProblemPiece, VaultNoteCard, VisualFigure};

const SAMPLE_SVG: &str = r#"<svg width="420" height="220" viewBox="0 0 420 220" xmlns="http://www.w3.org/2000/svg"><title>Right triangle</title><line x1="40" y1="180" x2="360" y2="180" stroke="var(--soft)" stroke-width="1.5"/><line x1="40" y1="30" x2="40" y2="180" stroke="var(--soft)" stroke-width="1.5"/><polygon points="80,170 300,170 300,60" fill="var(--paper)" stroke="var(--ink)" stroke-width="2.5"/><path d="M276,170 L276,146 L300,146" fill="none" stroke="var(--accent)" stroke-width="2"/><text x="180" y="196" font-size="16" fill="var(--ink)">base b = 4</text><text x="314" y="120" font-size="16" fill="var(--ink)">h = 3</text><text x="155" y="102" font-size="16" fill="var(--accent)">c = 5</text></svg>"#;

pub(super) fn long_homework_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: SharedString::from("p_hw_3"),
		number: Some(SharedString::from("3")),
		statement: SharedString::from(
			"A particle moves along the $x$-axis with velocity $v(t) = 3t^2 - 12t + 9$ meters per second for $t \\ge 0$, and $D(n) = D(n-1) + D(n-2) + D(n-3) + D(n-4), \\qquad D(0) = 1, \\; D(1) = 1$.\n\n(a) Find every time $t$ when the particle changes direction, and justify each sign change.\n\n(b) Compute the total distance traveled between $t = 0$ and $t = 4$ seconds by splitting the integral at each turning point: $$\\int_0^4 |v(t)|\\,dt = \\int_0^1 v(t)\\,dt - \\int_1^3 v(t)\\,dt + \\int_3^4 v(t)\\,dt = D(0) + D(2) + D(4) + \\cdots + D(2n)$$\n\n(c) Compare the total distance with the net displacement $\\int_0^4 v(t)\\,dt$ and explain why they differ.\n\n(d) Sketch the velocity curve and shade the signed areas above and below the axis.",
		),
		part: Some(SharedString::from("b")),
		piece: None,
		choices: None,
		figure: None,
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
		figure: None,
		sent_after_open: false,
	}
}

fn sample_end_notes() -> EndNotesData {
	EndNotesData {
		pages: vec![
			VaultNoteCard {
				topic_id: SharedString::from("t_bayes"),
				name: SharedString::from("Fourier series"),
				color: SharedString::from("#4f86c6"),
				kind: NoteKind::Godspeed,
				path: Some(SharedString::from("/vault/Math/Fourier series.md")),
				saving: false,
			},
			VaultNoteCard {
				topic_id: SharedString::from("t_base"),
				name: SharedString::from("Diffusion equation"),
				color: SharedString::from("#c97a2b"),
				kind: NoteKind::Mine,
				path: Some(SharedString::from("/vault/Math/Diffusion equation.md")),
				saving: false,
			},
			VaultNoteCard {
				topic_id: SharedString::from("t_update"),
				name: SharedString::from("Step and delta functions"),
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

fn sample_saved_end_notes() -> EndNotesData {
	let mut notes = sample_end_notes();
	notes.pages[2].saving = false;
	notes.pages[2].path = Some(SharedString::from("/vault/Math/Step and delta functions.md"));
	notes.saved_line = Some(SharedString::from("Saved to Obsidian"));
	notes
}

#[test]
pub(super) fn lesson_layout_screens_pass_at_all_four_widths() {
	check_open_homework_split_and_pin();
	check_printed_problem_visual_jump();
	check_end_notes_strip_in_scroll();
	check_end_notes_lifecycle_and_motion();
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
	// 1. The wide Left split against the one-column Pinned strip, with the Whole problem and Less glide.
	for reduce_motion in [false, true] {
		for (window_width, expected_width) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(long_homework_problem()), cx)));
			settle(&mut cx, window);
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "homework problem breaches at {window_width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			let card_id = || reg_fills("lesson:problem-card", "reaches the lesson sheet's foot beside it");
			let is_card = cx.update_window(window, |_, window, _| window.try_find(card_id()).is_some()).unwrap();
			if window_width >= 1100. {
				assert!(is_card, "wide window {window_width} should show the problem card");
				let (card, lesson) = cx
					.update_window(window, |_, window, _| (window.find(card_id()).bounds(), window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds()))
					.unwrap();
				let card_w = f32::from(card.size.width);
				assert!((359.5..=520.5).contains(&card_w), "problem card {card_w} wide at {window_width}, not 360 to 520");
				let (card_foot, lesson_foot) = (f32::from(card.bottom()), f32::from(lesson.bottom()));
				assert!((card_foot - lesson_foot).abs() < 1., "the card ends at {card_foot}, the lesson sheet at {lesson_foot}, at {window_width}");
				if !reduce_motion && window_width == 1500. {
					headless::picture(&mut cx, window, "homework-card-1500");
				}
			} else {
				assert!(!is_card, "single-column room at {window_width} should pin the problem as a strip");
				assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "turn-whole")).is_some()).unwrap(), "folded strip at {window_width} should show Whole problem key");
				// Whole problem, then Less, each gliding to rest with no frames asked after.
				click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
				play_for(&mut cx, window, 400);
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "strip still animating after unfolding at {window_width}");
				let after_open = check_frame_rules(&mut cx, window, expected_width, false);
				assert!(after_open.is_empty(), "unfolded strip breaches at {window_width}:\n{}", after_open.join("\n"));
				click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
				play_for(&mut cx, window, 400);
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "strip still animating after refolding at {window_width}");
			}
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "homework screen asks frames at rest ({window_width})");
		}
	}
}

fn check_printed_problem_visual_jump() {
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

	// 2b. A typed problem with the teacher's figure under it, opened whole where the strip folds it.
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		let problem = OpenProblem {
			statement: SharedString::from("A right triangle has legs $3$ and $4$. How long is its hypotenuse?"),
			part: None,
			figure: Some(VisualFigure { tool_call_id: SharedString::from("p_hw_3"), svg: SharedString::from(SAMPLE_SVG), failed: None }),
			..long_homework_problem()
		};
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
		settle(&mut cx, window);
		let shown = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(reg("lesson:problem-figure")).is_some()).unwrap();
		if !shown(&mut cx) {
			click_in_sight(&mut cx, window, ctl("lesson", "turn-whole"));
			settle(&mut cx, window);
		}
		assert!(shown(&mut cx), "problem figure missing at {window_width}");
		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "problem figure breaches at {window_width}:\n{}", breaches.join("\n"));
		if window_width == 1500. {
			headless::picture(&mut cx, window, "problem-figure-1500");
		}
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
}

fn check_end_notes_strip_in_scroll() {
	// 4. End-of-lesson Obsidian strip sits inside the reading scroll (not pinned in lesson:turn)
	// across all 4 widths + reduced motion, and scrolls out of view when reading earlier steps.
	for reduce_motion in [false, true] {
		for (window_width, expected_width) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.done = 4;
					page.current = None;
					page.following = true;
					page.set_fixture_waits(Waits::Nothing(Some(NextKey::DoneForToday)), cx);
					page.set_fixture_end_notes(Some(sample_end_notes()), cx);
				});
			});
			settle(&mut cx, window);
			let (notes_snap, scroll_snap, turn_snap) = cx
				.update_window(window, |_, window, _| {
					(
						window.try_find(reg("lesson:end-notes")),
						window.try_find(reg("scroll:lesson:column")),
						window.try_find(reg("lesson:turn")),
					)
				})
				.unwrap();
			let notes_snap = notes_snap.expect("end-notes strip missing at lesson end");
			let scroll_snap = scroll_snap.expect("lesson reading scroll missing");
			let turn_snap = turn_snap.expect("lesson turn panel missing");
			assert!(
				notes_snap.path().starts_with(scroll_snap.path()),
				"end-notes must sit inside scroll:lesson:column, not pinned outside it"
			);
			assert!(
				!notes_snap.path().starts_with(turn_snap.path()),
				"end-notes must not be pinned inside lesson:turn"
			);
			assert!(
				f32::from(notes_snap.bounds().size.height) <= 160.,
				"end-notes strip should stay compact at {window_width}, got {}px",
				f32::from(notes_snap.bounds().size.height)
			);
			// At rest at the bottom of the lesson, the strip is actually in view inside the scroll box.
			assert!(
				notes_snap.bounds().bottom() <= scroll_snap.bounds().bottom() + px(2.),
				"end-notes strip should sit inside the visible bottom of scroll:lesson:column at {window_width}"
			);
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "end-notes breaches at {window_width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "end-notes screen asks frames at rest");
			if !reduce_motion && (window_width == 1500. || window_width == 720.) {
				headless::picture(&mut cx, window, &format!("end-notes-{window_width:.0}"));
			}
			// Scrolling back up moves the strip out of the viewport cleanly with zero pinned space.
			if !reduce_motion && window_width == 1500. {
				cx.update(|cx| {
					page.update(cx, |page, cx| {
						page.following = false;
						page.column.scroll_to_top_of_item(0);
						page.set_fixture_scrolled_up(true, cx);
					});
				});
				settle(&mut cx, window);
				let (notes_up, scroll_up) = cx
					.update_window(window, |_, window, _| {
						(window.try_find(reg("lesson:end-notes")), window.try_find(reg("scroll:lesson:column")))
					})
					.unwrap();
				assert!(
					notes_up.is_none_or(|n| n.bounds().top() >= scroll_up.unwrap().bounds().bottom() - px(2.)),
					"scrolling up should move end-notes out of the visible reading area"
				);
			}
		}
	}
}

fn check_end_notes_lifecycle_and_motion() {
	// 4b. Mid-lesson suppression, live arrival + status swap, dismiss key, and dismiss on send.
	{
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		// Reopening mid-lesson with earlier saved notes does not clutter the screen.
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.following = true;
				page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: None, words: "Continue".into(), line: None })), cx);
				page.set_fixture_end_notes(Some(sample_saved_end_notes()), cx);
			});
		});
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_none()).unwrap(),
			"already-saved notes must stay hidden mid-lesson"
		);

		// A live save glides in (check mid-motion frame too), transitions Saving -> Saved cleanly,
		// and dismisses via Dismiss.
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_end_notes_live(Some(sample_end_notes()), cx)));
		play_for(&mut cx, window, 90);
		let mid_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(mid_breaches.is_empty(), "mid-arrive end-notes breaches:\n{}", mid_breaches.join("\n"));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_some()).unwrap(),
			"live saving notes strip did not appear"
		);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_end_notes_live(Some(sample_saved_end_notes()), cx)));
		play_for(&mut cx, window, 90);
		let swap_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(swap_breaches.is_empty(), "mid-swap end-notes breaches:\n{}", swap_breaches.join("\n"));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "note-page-2")).is_some()).unwrap(),
			"saved note chip should become a clickable control"
		);
		let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(breaches.is_empty(), "live saved end-notes breaches:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "end-notes-saved-1500");

		click_in_sight(&mut cx, window, ctl("lesson", "notes-dismiss"));
		play_for(&mut cx, window, 90);
		let leave_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(leave_breaches.is_empty(), "mid-dismiss end-notes breaches:\n{}", leave_breaches.join("\n"));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_none()).unwrap(),
			"dismiss key did not hide end-notes strip"
		);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "dismissed end-notes asks frames at rest");

		// Re-sending the same unchanged notes payload does not re-open a dismissed strip.
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_end_notes_live(Some(sample_saved_end_notes()), cx)));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_none()).unwrap(),
			"unchanged notes payload must not re-open a dismissed strip"
		);

		// A fresh live save with a newly saved note re-appears, then sending one message hides it cleanly.
		let mut updated_notes = sample_saved_end_notes();
		updated_notes.pages.push(VaultNoteCard {
			topic_id: SharedString::from("t_laplace"),
			name: SharedString::from("Laplace transforms"),
			color: SharedString::from("#7a5cc7"),
			kind: NoteKind::Godspeed,
			path: Some(SharedString::from("/vault/Math/Laplace transforms.md")),
			saving: false,
		});
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_end_notes_live(Some(updated_notes), cx)));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_some()).unwrap(),
			"fresh live save did not re-open end-notes strip"
		);
		cx.update(|cx| page.update(cx, |page, cx| page.say("What has to change at t=2?".into(), cx)));
		settle(&mut cx, window);
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(reg("lesson:end-notes")).is_none()).unwrap(),
			"sending a message must hide the end-notes strip"
		);
	}
}

#[test]
fn reveal_answer_on_culled_long_lesson_scrolls_to_target() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	// Build 32 blocks (16 passage + 16 answered pairs) so reading_column culls off-screen blocks (>24).
	cx.update(|cx| {
		let blocks: Vec<Block> = (0..16)
			.flat_map(|i| {
				let passage = cx.new(|cx| {
					TeacherText::new(
						&format!("Section {i}: A thorough worked derivation explaining why conditional probability shifts under new evidence across repeated observations."),
						None,
						cx,
					)
				});
				[
					Block::Passage { label: None, text: passage },
					Block::Answered(AnsweredBlock {
						tool_call_id: SharedString::from(format!("tc_{i}")),
						question: SharedString::from(format!("Check question {i}?")),
						options: vec!["Yes".into(), "No".into()],
						answer_text: Some("Yes".into()),
						typed_answer: None,
						dont_know: false,
						verdict: Some(Verdict::Right),
						right_text: Some("Yes".into()),
						typed_right: None,
						thinking: None,
					}),
				]
			})
			.collect();
		page.update(cx, |page, cx| {
			page.blocks = std::rc::Rc::new(blocks);
			page.following = true;
			cx.notify();
		});
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	// Resting at the bottom of a 32-block lesson, early answered block 7 (tc_3) is culled.
	assert!(
		cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "answered-toggle-7")).is_none()).unwrap(),
		"expected early block 7 to be culled while scrolled to the bottom of a 32-block lesson"
	);
	let bottom_offset = cx.update(|cx| -f32::from(page.read(cx).column.offset().y));
	cx.update(|cx| page.update(cx, |page, cx| page.reveal_answer(SharedString::from("tc_3"), cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	let target = cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "answered-toggle-7"))).unwrap();
	let after_offset = cx.update(|cx| -f32::from(page.read(cx).column.offset().y));
	assert!(target.is_some(), "reveal_answer must scroll to and mount answered block 7 on a culled >24-block lesson");
	assert!(after_offset < bottom_offset - 200.0, "expected column to scroll up from {bottom_offset} toward block 7, got {after_offset}");
}
