//! Headless Mac layout checks for the Edit deadline dialog (validation, discard prompt, segmented
//! kind, date/time pickers, file checkboxes), and the Deadline detail page (head readiness strip,
//! AboutSheet, HomeworkCard, CoversSheet, PathSheet ramp + Mocks + inline MockBox, Lessons card)
//! across all four widths.

use std::collections::HashMap;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, point, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::today_note::local_day;
use gs_json::json;

use super::pixels::{contrast_span, max_channel_diff, pixels_in, sample_pixel};
use super::reach::press_counted;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, heard, label_of, open_in, rules, settle, tab_order, ticked, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::deadlines::model::DETAIL_PAGE;
use crate::kit::marks::take_noted;
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::Place;
use crate::records::deadlines_page::{
	DeadlineAboutData, DeadlineDetailData, DeadlineRequestView, FileProblemRecord, MockSummaryRecord, SpaceDeadlineRecord, TopicTallyRecord,
};
use crate::records::files::{FileCoverage, SpaceFile, parse_space_file};
use crate::records::progress::{Count, DeadlineProgress, LessonRow};

const SPACE_ID: &str = "spc_prob";

fn day_offset(now_ms: i64, days: i64) -> (String, i64) {
	let target_ms = now_ms + days * DAY_MS;
	(local_day(target_ms), target_ms)
}

fn sample_files(now_ms: i64) -> Vec<SpaceFile> {
	let d1 = local_day(now_ms - 14 * DAY_MS);
	let d2 = local_day(now_ms - 11 * DAY_MS);
	let d3 = local_day(now_ms - 6 * DAY_MS);
	let d4 = local_day(now_ms - 2 * DAY_MS);
	let d5 = local_day(now_ms - DAY_MS);
	let added = gs_base::time::iso(now_ms - 10 * DAY_MS);
	vec![
		parse_space_file(&json!({ "id": "f1", "name": format!("{d1} Lecture 1 - Bayes Rule.pdf"), "path": "Lectures/L1.pdf", "origin": "linked", "kind": "study", "status": "ready", "addedAt": added })),
		parse_space_file(&json!({ "id": "f2", "name": format!("{d2} Lecture 2 - Conditional Independence.pdf"), "path": "Lectures/L2.pdf", "origin": "linked", "kind": "study", "status": "ready", "addedAt": added })),
		parse_space_file(&json!({ "id": "f3", "name": format!("{d3} Lecture 3 - Random Variables.pdf"), "path": "Lectures/L3.pdf", "origin": "linked", "kind": "study", "status": "ready", "addedAt": added })),
		parse_space_file(&json!({ "id": "f4", "name": format!("{d4} Lecture 4 - Expectation.pdf"), "path": "Lectures/L4.pdf", "origin": "linked", "kind": "study", "status": "ready", "addedAt": added })),
		parse_space_file(&json!({ "id": "f5", "name": format!("{d5} Review Sheet.pdf"), "path": "Review Sheet.pdf", "origin": "copied", "kind": "study", "status": "ready", "addedAt": added })),
		parse_space_file(&json!({ "id": "f_hw", "name": "Homework 4.pdf", "path": "Homework 4.pdf", "origin": "copied", "kind": "study", "status": "ready", "addedAt": added })),
	]
}

fn sample_deadlines_list(now_ms: i64) -> Vec<SpaceDeadlineRecord> {
	let (d_mid, ms_mid) = day_offset(now_ms, 3);
	let (d_hw4, ms_hw4) = day_offset(now_ms, 5);
	let (d_q3, ms_q3) = day_offset(now_ms, 12);
	let (d_hw3, ms_hw3) = day_offset(now_ms, -3);
	let (d_q2, ms_q2) = day_offset(now_ms, -6);

	vec![
		SpaceDeadlineRecord {
			id: "dl_mid".into(),
			kind: "exam".into(),
			name: "Midterm 2".into(),
			date: d_mid,
			time: Some("14:00".to_owned()),
			due_ms: Some(ms_mid),
			file_ids: vec!["f1".into(), "f2".into(), "f3".into()],
			left_out_ids: vec!["f5".into()],
			source: Some("Syllabus.pdf".into()),
			assignment_file_id: None,
			about_file_id: None,
			done: false,
			problems: Vec::new(),
		},
		SpaceDeadlineRecord {
			id: "dl_hw4".into(),
			kind: "homework".into(),
			name: "Homework 4".into(),
			date: d_hw4,
			time: Some("23:59".to_owned()),
			due_ms: Some(ms_hw4),
			file_ids: vec!["f3".into(), "f4".into()],
			left_out_ids: Vec::new(),
			source: None,
			assignment_file_id: Some("f_hw".into()),
			about_file_id: None,
			done: false,
			problems: vec![
				FileProblemRecord { number: "1".into(), title: "Conditional expectation".into(), done: true },
				FileProblemRecord { number: "2".into(), title: "Indicator variables".into(), done: true },
				FileProblemRecord { number: "3".into(), title: "Variance of a sum".into(), done: false },
			],
		},
		SpaceDeadlineRecord {
			id: "dl_q3".into(),
			kind: "quiz".into(),
			name: "Quiz 3".into(),
			date: d_q3,
			time: None,
			due_ms: Some(ms_q3),
			file_ids: vec!["f4".into()],
			left_out_ids: Vec::new(),
			source: None,
			assignment_file_id: None,
			about_file_id: None,
			done: false,
			problems: Vec::new(),
		},
		SpaceDeadlineRecord {
			id: "dl_hw3".into(),
			kind: "homework".into(),
			name: "Homework 3".into(),
			date: d_hw3,
			time: Some("23:59".to_owned()),
			due_ms: Some(ms_hw3),
			file_ids: vec!["f1".into(), "f2".into()],
			left_out_ids: Vec::new(),
			source: None,
			assignment_file_id: None,
			about_file_id: None,
			done: true,
			problems: Vec::new(),
		},
		SpaceDeadlineRecord {
			id: "dl_q2".into(),
			kind: "quiz".into(),
			name: "Quiz 2".into(),
			date: d_q2,
			time: None,
			due_ms: Some(ms_q2),
			file_ids: vec!["f1".into()],
			left_out_ids: Vec::new(),
			source: None,
			assignment_file_id: None,
			about_file_id: None,
			done: false,
			problems: Vec::new(),
		},
	]
}

pub(super) fn sample_exam_detail(now_ms: i64) -> DeadlineDetailData {
	let deadlines = sample_deadlines_list(now_ms);
	let deadline = deadlines[0].clone();
	let topics = vec![
		json!({ "id": "t1", "name": "Bayes' Theorem", "rate": 0.92 }),
		json!({ "id": "t2", "name": "Conditional Independence", "rate": 0.64 }),
		json!({ "id": "t3", "name": "Discrete Random Variables", "rate": 0.35 }),
		json!({ "id": "t4", "name": "Linearity of Expectation", "rate": null }),
	];
	let progress = DeadlineProgress {
		id: deadline.id.clone(),
		date: deadline.date.clone(),
		days_until: 3,
		done: false,
		has_files: true,
		file_facts: 21,
		can_take_mock: true,
		topics,
		ready: Some(0.65),
		problems: None,
		continue_study: None,
		continue_study_chat_id: None,
		continue_homework: None,
		continue_next: None,
		continue_in: None,
		study_ended_today: false,
		work_on_next: Vec::new(),
	};
	let topic_tallies = HashMap::from([
		(SharedString::from("t1"), TopicTallyRecord { right: 9, hinted: 1, partial: 0, answered: 10 }),
		(SharedString::from("t2"), TopicTallyRecord { right: 5, hinted: 2, partial: 0, answered: 8 }),
		(SharedString::from("t3"), TopicTallyRecord { right: 2, hinted: 1, partial: 0, answered: 6 }),
	]);
	let coverage = HashMap::from([
		(SharedString::from("f1"), FileCoverage { facts: 8, in_lessons: 6 }),
		(SharedString::from("f2"), FileCoverage { facts: 7, in_lessons: 4 }),
		(SharedString::from("f3"), FileCoverage { facts: 6, in_lessons: 2 }),
		(SharedString::from("f4"), FileCoverage { facts: 5, in_lessons: 0 }),
		(SharedString::from("f5"), FileCoverage { facts: 4, in_lessons: 0 }),
	]);
	let created = gs_base::time::iso(now_ms - 2 * DAY_MS);
	let mocks = vec![MockSummaryRecord {
		id: "mock_1".into(),
		deadline_id: deadline.id.clone(),
		n: 1,
		state: MockState::Graded,
		questions: 5,
		minutes: Some(45),
		created_at: created.clone(),
		ended_at: Some(created),
		solved: Some(4),
		working: false,
		error: None,
	}];
	let lessons = sample_exam_lessons(now_ms, &deadline.id);
	DeadlineDetailData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		deadline,
		all_deadlines: deadlines,
		files: sample_files(now_ms),
		progress,
		today: local_day(now_ms),
		topic_tallies,
		coverage,
		space_facts: None,
		graph_off: false,
		lessons,
		about: Some(DeadlineAboutData {
			file_id: "f_about".into(),
			name: "Midterm 2 format.md".into(),
			text: "Closed-book 75-minute written exam covering **Bayes' rule**, **conditional independence**, and **discrete random variables**. One double-sided cheat sheet is allowed.".into(),
		}),
		request: DeadlineRequestView::default(),
		mocks,
		progress_failed: false,
		mocks_failed: false,
	}
}

/// The exam's two chats: one unfinished, one done.
fn sample_exam_lessons(now_ms: i64, deadline_id: &SharedString) -> Vec<LessonRow> {
	vec![
		LessonRow {
			chat_id: "chat_1".into(),
			title: "Bayes' Theorem drill".into(),
			kind: "study".into(),
			updated_at: gs_base::time::iso(now_ms - DAY_MS),
			unfinished: true,
			step: Some(Count { done: 3, total: 5 }),
			problems: None,
			answers: Vec::new(),
			deadline_id: Some(deadline_id.clone()),
			stop_next: None,
			in_topic: None,
		},
		LessonRow {
			chat_id: "chat_2".into(),
			title: "Conditional independence".into(),
			kind: "study".into(),
			updated_at: gs_base::time::iso(now_ms - 2 * DAY_MS),
			unfinished: false,
			step: Some(Count { done: 5, total: 5 }),
			problems: None,
			answers: Vec::new(),
			deadline_id: Some(deadline_id.clone()),
			stop_next: None,
			in_topic: None,
		},
	]
}

fn sample_empty_late_detail(now_ms: i64) -> DeadlineDetailData {
	let (d_final, ms_final) = day_offset(now_ms, -6);
	let deadline = SpaceDeadlineRecord {
		id: "dl_final".into(),
		kind: "exam".into(),
		name: "Final".into(),
		date: d_final,
		time: Some("17:30".to_owned()),
		due_ms: Some(ms_final),
		file_ids: Vec::new(),
		left_out_ids: Vec::new(),
		source: None,
		assignment_file_id: None,
		about_file_id: None,
		done: false,
		problems: Vec::new(),
	};
	let progress = DeadlineProgress {
		id: deadline.id.clone(),
		date: deadline.date.clone(),
		days_until: -6,
		done: false,
		has_files: false,
		file_facts: 0,
		can_take_mock: false,
		topics: Vec::new(),
		ready: None,
		problems: None,
		continue_study: None,
		continue_study_chat_id: None,
		continue_homework: None,
		continue_next: None,
		continue_in: None,
		study_ended_today: false,
		work_on_next: Vec::new(),
	};
	DeadlineDetailData {
		space_id: SPACE_ID.into(),
		space_name: "CSE 21".into(),
		deadline: deadline.clone(),
		all_deadlines: vec![deadline],
		files: sample_files(now_ms),
		progress,
		today: local_day(now_ms),
		topic_tallies: HashMap::new(),
		coverage: HashMap::new(),
		space_facts: Some(0),
		graph_off: false,
		lessons: Vec::new(),
		about: None,
		request: DeadlineRequestView::default(),
		mocks: Vec::new(),
		progress_failed: false,
		mocks_failed: false,
	}
}

pub(super) fn prepare_empty_late_deadline(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let detail = sample_empty_late_detail(clock::now_ms());
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(detail, cx));
	})
	.unwrap();
	settle(cx, window);
}

pub(super) fn sample_homework_detail(now_ms: i64) -> DeadlineDetailData {
	let deadlines = sample_deadlines_list(now_ms);
	let files = sample_files(now_ms);
	let deadline = deadlines[1].clone();
	let progress = DeadlineProgress {
		id: "dl_hw4".into(),
		date: deadline.date.clone(),
		days_until: 5,
		done: false,
		has_files: true,
		file_facts: 11,
		can_take_mock: false,
		topics: Vec::new(),
		ready: None,
		problems: Some(Count { done: 2, total: 3 }),
		continue_study: None,
		continue_study_chat_id: None,
		continue_homework: None,
		continue_next: None,
		continue_in: None,
		study_ended_today: false,
		work_on_next: Vec::new(),
	};
	DeadlineDetailData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		deadline,
		all_deadlines: deadlines,
		files,
		progress,
		today: local_day(now_ms),
		topic_tallies: HashMap::new(),
		coverage: HashMap::from([
			(SharedString::from("f3"), FileCoverage { facts: 6, in_lessons: 2 }),
			(SharedString::from("f4"), FileCoverage { facts: 5, in_lessons: 0 }),
		]),
		space_facts: Some(11),
		graph_off: false,
		lessons: Vec::new(),
		about: None,
		request: DeadlineRequestView::default(),
		mocks: Vec::new(),
		progress_failed: false,
		mocks_failed: false,
	}
}

/// Prepares `Place::Deadline` for `screens.rs`.
pub(super) fn prepare_deadline_detail(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let detail = sample_exam_detail(clock::now_ms());
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(detail, cx));
	})
	.unwrap();
	settle(cx, window);
}

fn check_dialog_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let card = rules::within(found, "reg:dialog:deadline-dialog");
	let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
	breaches.extend(cx.update_window(window, |_, window, _| rules::silent_controls(window)).unwrap());
	breaches.extend(tab_order::check_dialog_reach(cx, window, "reg:dialog:deadline-dialog"));
	breaches
}

/// Clears the open Edit dialog's name, as the learner's delete does, and presses Save.
pub(super) fn clear_name_and_save(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let dialog = cx.update(|cx| frame.read(cx).deadline_detail().read(cx).dialog.clone()).expect("the Edit dialog is not open");
	cx.update_window(window, |_, window, cx| dialog.update(cx, |state, cx| state.name_input.update(cx, |input, cx| input.replace_all("", window, cx)))).unwrap();
	settle(cx, window);
	super::reach::click_in_sight(cx, window, ctl("deadline-dialog", "save"));
	settle(cx, window);
}

/// Full layout, interaction, and screenshot check for P4-3 (Deadlines tab, Edit dialog, and
/// Deadline detail page) across all four widths.
#[test]
pub(super) fn deadlines_tab_dialog_and_detail_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	// 1. Edit deadline dialog opened from the deadline's page across all 4 widths + discard flow.
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
		prepare_deadline_detail(&mut cx, window, &frame);
		super::reach::click_in_sight(&mut cx, window, ctl("head", "edit-deadline"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:deadline-dialog")).is_some()).unwrap(), "edit dialog should open at {width}");
		let dialog_breaches = check_dialog_rules(&mut cx, window);
		assert!(dialog_breaches.is_empty(), "edit deadline dialog at {width}:\n{}", dialog_breaches.join("\n"));

		// Saving with the name cleared shows the error line.
		clear_name_and_save(&mut cx, window, &frame);
		assert!(cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("txt:deadline-dialog:error".into())).is_some()).unwrap(), "an empty name should show the error line at {width}");
		let dialog_breaches = check_dialog_rules(&mut cx, window);
		assert!(dialog_breaches.is_empty(), "edit deadline dialog with its error line at {width}:\n{}", dialog_breaches.join("\n"));

		if pictures {
			headless::save_picture(&mut cx, window, &format!("deadline-dialog-{width}"));
		}
		// Mutate draft via kind click -> Cancel asks "Discard your changes?".
		if (width - 1500.).abs() < 1. {
			let done = ctl("deadline-dialog", "done");
			assert_eq!(ticked(&mut cx, window, done.clone()), Some(false), "a deadline still to come says its Done box is not ticked");
			super::reach::click_in_sight(&mut cx, window, done.clone());
			settle(&mut cx, window);
			assert_eq!(ticked(&mut cx, window, done), Some(true), "a pressed Done box says it is ticked");
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "kind-quiz"), cx)).unwrap();
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "cancel"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:discard")).is_some()).unwrap(), "closing edited dialog must ask Discard");
			if pictures {
				headless::save_picture(&mut cx, window, "deadline-discard-foot-1500");
			}
		} else {
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "cancel"), cx)).unwrap();
			settle(&mut cx, window);
		}
	}

	// 2. Deadline detail page (exam with topics strip, About, Covers, Path ramp, Mocks + MockBox, Lessons) across all 4 widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
		prepare_deadline_detail(&mut cx, window, &frame);
		let mut breaches = check_frame_rules(&mut cx, window, class);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("deadline detail asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "deadline detail at {width}:\n{}", breaches.join("\n"));

		if pictures {
			headless::save_picture(&mut cx, window, &format!("deadline-detail-{}", width as i32));
		}

		if (width - 1500.).abs() < 1. {
			// Take a mock button is intentionally removed from Deadline detail; MockBox opens via Ideas.
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl(DETAIL_PAGE, "mock-take")).is_none()).unwrap(), "Take a mock button should not show on Deadline");
			cx.update_window(window, |_, _, cx| frame.read(cx).deadline_detail().clone().update(cx, DeadlineDetailPage::open_mock_box)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline:mock-box")).is_some()).unwrap(), "MockBox should open");
			let mock_breaches = check_frame_rules(&mut cx, window, class);
			assert!(mock_breaches.is_empty(), "deadline detail with MockBox at 1500:\n{}", mock_breaches.join("\n"));
			if pictures {
				headless::save_picture(&mut cx, window, "deadline-detail-mockbox-1500");
			}
			// Cancel closes the MockBox.
			cx.update_window(window, |_, window, cx| window.click(ctl(DETAIL_PAGE, "mock-cancel"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline:mock-box")).is_none()).unwrap(), "Cancel left the MockBox open");
			// Remove deadline in the edit dialog asks first, with Cancel as the way back.
			cx.update_window(window, |_, window, cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.open_edit(window, cx))).unwrap();
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "remove"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:remove")).is_some()).unwrap(), "Remove deadline must ask first");
			let remove_breaches = check_dialog_rules(&mut cx, window);
			assert!(remove_breaches.is_empty(), "remove question at 1500:\n{}", remove_breaches.join("\n"));
			if pictures {
				headless::save_picture(&mut cx, window, "deadline-remove-foot-1500");
			}
			let asks = |cx: &mut HeadlessAppContext, thing: ElementId| cx.update_window(window, |_, window, _| window.try_find(thing).is_some()).unwrap();
			for key in ["remove-keep", "remove-go"] {
				press_counted(&mut cx, window, &ctl("deadline-dialog", key), 2);
				assert!(asks(&mut cx, reg("deadline-dialog:remove")), "a double-click on Remove deadline pressed {key} too");
			}
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "remove-keep"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:remove")).is_none()).unwrap(), "Cancel must take the question back");
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "cancel"), cx)).unwrap();
			settle(&mut cx, window);
			// Remove at the end of a mock's row turns the row into its question, under the pointer.
			super::click_and_settle(&mut cx, window, ctl(DETAIL_PAGE, "mock-rm-mock_1"));
			for key in ["mock-rm-keep-mock_1", "mock-rm-go-mock_1"] {
				press_counted(&mut cx, window, &ctl(DETAIL_PAGE, key), 2);
				assert!(asks(&mut cx, ctl(DETAIL_PAGE, "mock-rm-go-mock_1")), "a double-click on Remove Mock 1 pressed {key} too");
			}
		}
	}

	check_sparse_overdue_detail(now_ms, pictures);
	check_homework_detail(now_ms, pictures);
	a_lessons_blocks_are_its_problems(now_ms);
	says_when_its_progress_could_not_be_read(now_ms, pictures);
	says_when_its_mocks_could_not_be_read(now_ms, pictures);
	lists_its_topics_when_today_has_nothing_left(now_ms);
	a_topic_not_strong_yet_is_never_called_strong(now_ms);
	only_a_deadline_ahead_plans_days_to_study(now_ms);
}

/// Sparse overdue deadline (no files, no topics, no mocks, no about) passes layout and Tab reach at all four widths.
fn check_sparse_overdue_detail(now_ms: i64, pictures: bool) {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_final".into()));
		prepare_empty_late_deadline(&mut cx, window, &frame);
		let mut breaches = check_frame_rules(&mut cx, window, class);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("sparse overdue deadline asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "sparse overdue deadline at {width}:\n{}", breaches.join("\n"));
		if pictures {
			headless::save_picture(&mut cx, window, &format!("deadline-empty-late-{}", width as i32));
		}
	}
}

/// Homework deadline detail (Problems card + assignment file selector + Study & Work on it keys).
fn check_homework_detail(now_ms: i64, pictures: bool) {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_hw4".into()));
	let hw = sample_homework_detail(now_ms);
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(hw, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "homework deadline detail at 1500:\n{}", breaches.join("\n"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline:homework")).is_some()).unwrap(), "HomeworkCard should show");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl(DETAIL_PAGE, "hw-mark-done")).is_none()).unwrap(), "Duplicate Mark done button should not show in Problems");
	if pictures {
		headless::save_picture(&mut cx, window, "deadline-homework-1500");
	}
	let study = |cx: &mut HeadlessAppContext| heard(cx, window, &ctl(DETAIL_PAGE, "study")).unwrap_or_default();
	assert!(study(&mut cx).contains("Study"), "with no session going");
	let mut going = sample_homework_detail(now_ms);
	going.progress.continue_study = Some(None);
	cx.update_window(window, |_, _, cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.set_fixture(going, cx))).unwrap();
	settle(&mut cx, window);
	assert!(study(&mut cx).contains("Continue"), "a homework's Study key does not say it goes on with a session: {}", study(&mut cx));
}

/// A lesson on a practice test shows its problems on the Lessons card, not the steps of its plan, and
/// its meter ends at the share of them that is done.
fn a_lessons_blocks_are_its_problems(now_ms: i64) {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut detail = sample_exam_detail(now_ms);
	detail.lessons[0].problems = Some(Count { done: 7, total: 8 });
	let row = ctl(DETAIL_PAGE, &format!("lesson-{}", detail.lessons[0].chat_id));
	cx.update_window(window, |_, _, cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.set_fixture(detail, cx))).unwrap();
	settle(&mut cx, window);
	let blocks = cx
		.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			take_noted();
			window.render_frame(cx);
			let row = window.find(row).bounds();
			take_noted().iter().filter(|mark| mark.name == "meter" && row.contains(&mark.bounds.center())).map(|mark| mark.bounds).collect::<Vec<_>>()
		})
		.unwrap();
	assert_eq!(blocks.len(), 7, "the row of a lesson with 7 of 8 problems done and 5 plan steps");
	let length = f32::from(blocks[6].right() - blocks[0].left());
	assert!((length - 72. * 7. / 8.).abs() < 1., "7 of 8 problems done fill {length} of a meter 72 wide");
}

/// A deadline page whose mocks could not be read says so with Try again where they would show.
fn says_when_its_mocks_could_not_be_read(now_ms: i64, pictures: bool) {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut failed = sample_exam_detail(now_ms);
	failed.mocks.clear();
	failed.mocks_failed = true;
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(failed, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "deadline detail with no mocks read at 1500:\n{}", breaches.join("\n"));
	let found = |cx: &mut HeadlessAppContext, id: gpui_kit::ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(found(&mut cx, gpui_kit::ElementId::Name(format!("txt:{DETAIL_PAGE}:mocks-failed").into())), "no word that the mocks could not be read");
	assert!(found(&mut cx, ctl(DETAIL_PAGE, "retry-mocks")), "no way to try again");
	if pictures {
		headless::save_picture(&mut cx, window, "deadline-detail-no-mocks-1500");
	}
}

/// Whether the exam's page, drawn at 1500 with `detail`, shows each of the words named `names`.
fn shows_words(detail: DeadlineDetailData, now_ms: i64, names: &[&str]) -> Vec<bool> {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(detail, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "deadline detail at 1500:\n{}", breaches.join("\n"));
	cx.update_window(window, |_, window, _| names.iter().map(|name| window.try_find(gpui_kit::ElementId::Name(format!("txt:{DETAIL_PAGE}:{name}").into())).is_some()).collect()).unwrap()
}

/// Due tomorrow with every topic left finished today, "What to study" lists the topics, not an
/// empty day.
fn lists_its_topics_when_today_has_nothing_left(now_ms: i64) {
	let mut detail = sample_exam_detail(now_ms);
	detail.today = "2026-12-21".to_owned();
	detail.deadline.date = "2026-12-22".to_owned();
	detail.progress.topics = ["t2", "t3"].map(|id| json!({ "id": id, "name": id, "rate": 0.6, "status": "shaky", "finishedToday": true })).to_vec();
	assert_eq!(shows_words(detail, now_ms, &["path-title", "ramp-t-t2", "ramp-t-t3"]), [true; 3], "What to study has no topics in it");
}

/// A topic right only once is not strong, so a page with nothing planned does not say every topic
/// is.
fn a_topic_not_strong_yet_is_never_called_strong(now_ms: i64) {
	let with_status = |status: &str| {
		let mut detail = sample_exam_detail(now_ms);
		detail.today = "2026-12-21".to_owned();
		detail.deadline.date = "2026-12-20".to_owned();
		detail.progress.topics = vec![json!({ "id": "t2", "name": "Bayes", "rate": 1.0, "status": status })];
		shows_words(detail, now_ms, &["ramp-t-t2", "path-note"])
	};
	assert_eq!(with_status("shaky"), [true, false], "a shaky topic called strong");
	assert_eq!(with_status("strong"), [true, true], "no word that every topic is strong");
}

/// A done deadline, or one passed earlier today, lists its topics with no day to study them on and
/// asks for no more study.
fn only_a_deadline_ahead_plans_days_to_study(now_ms: i64) {
	let drawn = |status: &str, change: fn(&mut DeadlineDetailData, i64)| {
		let mut detail = sample_exam_detail(now_ms);
		detail.progress.topics = vec![json!({ "id": "t2", "name": "Bayes", "rate": 0.6, "status": status })];
		change(&mut detail, now_ms);
		shows_words(detail, now_ms, &["ramp-t-t2", "plan-day-0-0", "path-note"])
	};
	let done = |detail: &mut DeadlineDetailData, _: i64| {
		detail.deadline.done = true;
		detail.progress.done = true;
	};
	let passed = |detail: &mut DeadlineDetailData, now_ms: i64| {
		detail.deadline.date = detail.today.clone();
		detail.deadline.due_ms = Some(now_ms - 1);
	};
	assert_eq!(drawn("shaky", |_, _| {}), [true, true, false], "a deadline ahead has no plan");
	assert_eq!(drawn("shaky", done), [true, false, false], "a done deadline still has a plan");
	assert_eq!(drawn("shaky", passed), [true, false, false], "a passed deadline still has a plan");
	assert_eq!(drawn("strong", done), [true, false, false], "a done deadline still asks for study");
}

/// A deadline page whose space's progress could not be read says so with Try again, and offers no
/// mock.
fn says_when_its_progress_could_not_be_read(now_ms: i64, pictures: bool) {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut failed = sample_exam_detail(now_ms);
	failed.progress.can_take_mock = false;
	failed.progress.topics.clear();
	failed.progress.ready = None;
	failed.progress_failed = true;
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(failed, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "deadline detail with no progress at 1500:\n{}", breaches.join("\n"));
	let found = |cx: &mut HeadlessAppContext, id: gpui_kit::ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(found(&mut cx, gpui_kit::ElementId::Name(format!("txt:{DETAIL_PAGE}:progress-failed").into())), "no word that the progress could not be read");
	assert!(found(&mut cx, ctl(DETAIL_PAGE, "retry-progress")), "no way to try again");
	assert!(!found(&mut cx, ctl(DETAIL_PAGE, "mock-take")), "a mock offered without the progress");
	assert!(!found(&mut cx, gpui_kit::ElementId::Name(format!("txt:{DETAIL_PAGE}:path-note").into())), "the page says why there is no plan without knowing it");
	if pictures {
		headless::save_picture(&mut cx, window, "deadline-detail-no-progress-1500");
	}
}

/// An interview whose files gave facts that are in no topic yet is not told that its plan needs
/// study files.
#[test]
fn an_interview_with_facts_is_not_asked_for_a_study_guide() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut asks_for_guide = |with_facts: bool| {
		let mut detail = sample_exam_detail(now_ms);
		detail.deadline.kind = "interview".into();
		detail.progress.topics.clear();
		detail.progress.ready = None;
		if !with_facts {
			detail.progress.file_facts = 0;
		}
		cx.update_window(window, |_, _, cx| {
			let page = frame.read(cx).deadline_detail().clone();
			page.update(cx, |p, cx| p.set_fixture(detail, cx));
		})
		.unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, _| window.try_find(ctl(DETAIL_PAGE, "ask-guide")).is_some()).unwrap()
	};
	assert!(asks_for_guide(false), "an interview with no facts offers no study guide");
	assert!(!asks_for_guide(true), "an interview whose files gave facts asks for study files");
}

/// "Couldn't save that" goes once the learner saves the deadline in its Edit dialog, and once they
/// leave the page.
#[test]
fn a_failed_save_is_forgotten_once_the_deadline_is_saved_or_left() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
	let failed = Some(SharedString::from("Couldn't save that. Try again."));

	let left = cx
		.update_window(window, |_, window, cx| {
			page.update(cx, |page, cx| {
				page.save_error = failed.clone();
				page.open_edit(window, cx);
			});
			let dialog = page.read(cx).dialog.clone().expect("the Edit dialog is open");
			dialog.update(cx, |dialog, cx| {
				dialog.set_kind("quiz".into(), window, cx);
				dialog.save(window, cx);
			});
			page.read(cx).save_error.clone()
		})
		.unwrap();
	assert_eq!(left, None, "the page still says it couldn't save after the dialog saved");

	let left = cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.save_error = failed;
			page.leave_detail();
			page.open_deadline(&"dl_mid".into(), cx);
			page.save_error.clone()
		})
	});
	assert_eq!(left, None, "a later visit shows an error of an earlier one");
}

/// "What's on it" says where the teacher found its files, only while there are any.
#[test]
fn whats_on_it_says_where_its_files_were_found() {
	let now_ms = clock::now_ms();
	let words = ["covers-title", "covers-source"];
	assert_eq!(shows_words(sample_exam_detail(now_ms), now_ms, &words), [true, true], "no word of where the files were found");
	let mut unsaid = sample_exam_detail(now_ms);
	unsaid.deadline.source = None;
	assert_eq!(shows_words(unsaid, now_ms, &words), [true, false], "a source the teacher never named");
	let mut empty = sample_empty_late_detail(now_ms);
	empty.deadline.id = "dl_mid".into();
	empty.deadline.source = Some("Syllabus.pdf".into());
	assert_eq!(shows_words(empty, now_ms, &words), [true, false], "a source of files that are not there");
}

/// "What's on it" keeps one left edge and one right edge: a file's facts end where "Pick files"
/// ends, a day left out begins where its heading begins, and the key says what it shows.
#[test]
fn whats_on_it_keeps_its_edges() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	let words = |thing: &str| ElementId::Name(format!("txt:{DETAIL_PAGE}:{thing}").into());
	let (facts, pick, head, day, toggle) = cx
		.update_window(window, |_, window, _| {
			let days = format!("txt:{DETAIL_PAGE}:dd-");
			let day = window.elements().into_iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with(&days)));
			(
				window.find(words("cov-meta-f1")).bounds(),
				window.find(ctl(DETAIL_PAGE, "covers-pick")).bounds(),
				window.find(words("not-incl-head")).bounds(),
				day.expect("a day that is not on it").bounds(),
				window.find(ctl(DETAIL_PAGE, "left-out-toggle")).label().map(|label| label.to_string()),
			)
		})
		.unwrap();
	assert!((facts.right() - pick.right()).abs() <= px(0.5), "the facts end at {:?} and Pick files at {:?}", facts.right(), pick.right());
	assert!((day.left() - head.left()).abs() <= px(0.5), "the day begins at {:?} and its heading at {:?}", day.left(), head.left());
	assert_eq!(toggle.as_deref(), Some("Show 1 left out"));
}

/// The room the key `ctl:<page>:<thing>` keeps beside its words, both sides together.
fn room_beside_words(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, thing: &str) -> Pixels {
	let words = ElementId::Name(format!("txt:{page}:{thing}").into());
	cx.update_window(window, |_, window, _| window.find(ctl(page, thing)).bounds().size.width - window.find(words).bounds().size.width).unwrap()
}

/// Every key of "What's on it" keeps the same room beside its words, a lone "Add" as much as
/// "Pick files".
#[test]
fn the_keys_of_whats_on_it_keep_the_same_room_beside_their_words() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	let on_page = format!("ctl:{DETAIL_PAGE}:");
	let mut things: Vec<String> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) => name.strip_prefix(&on_page).filter(|thing| thing.starts_with("add-day-") || thing.starts_with("leave-day-")).map(str::to_owned),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	assert!(things.len() >= 2, "no day that is not on it is drawn");
	things.extend(["covers-ask".to_owned(), "left-out-toggle".to_owned()]);
	let pick = room_beside_words(&mut cx, window, DETAIL_PAGE, "covers-pick");
	for thing in things {
		let room = room_beside_words(&mut cx, window, DETAIL_PAGE, &thing);
		assert!((room - pick).abs() <= px(0.5), "{thing} keeps {room:?} beside its words and Pick files {pick:?}");
	}
}

/// Each key on a row of "What's on it" says to a screen reader which file or day it is for.
#[test]
fn the_row_keys_of_whats_on_it_name_their_file_or_day() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, DeadlineDetailPage::toggle_left_out));
	settle(&mut cx, window);
	let day = |days_ago: i64| local_day(now_ms - days_ago * DAY_MS);
	for (thing, name) in [
		("cov-toggle-f1".to_owned(), format!("Leave {} Lecture 1 - Bayes Rule.pdf out of deadline", day(14))),
		(format!("add-day-{}", day(2)), "Add Lecture 4 - Expectation".to_owned()),
		(format!("leave-day-{}", day(2)), "Leave out Lecture 4 - Expectation".to_owned()),
		(format!("add-back-{}", day(1)), "Add back Review Sheet".to_owned()),
	] {
		assert_eq!(label_of(&mut cx, window, ctl(DETAIL_PAGE, &thing)), Some(name), "the name of {thing}");
	}
}

/// The − and + of a mock's questions and minutes are square, as every key with one sign is, and
/// each says to a screen reader what it changes.
#[test]
fn the_mock_boxs_step_keys_are_square_and_named() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	cx.update(|cx| {
		frame.read(cx).deadline_detail().clone().update(cx, |page, cx| {
			page.open_mock_box(cx);
			page.set_mock_limited(true, cx);
		});
	});
	settle(&mut cx, window);
	for (thing, name) in [("mock-q-less", "Fewer questions"), ("mock-q-more", "More questions"), ("mock-min-less", "Fewer minutes"), ("mock-min-more", "More minutes")] {
		assert_eq!(label_of(&mut cx, window, ctl(DETAIL_PAGE, thing)).as_deref(), Some(name));
		let key = cx.update_window(window, |_, window, _| window.find(ctl(DETAIL_PAGE, thing)).bounds().size).unwrap();
		assert!((key.width - key.height).abs() <= px(0.5), "{thing} is {:?} by {:?}", key.width, key.height);
	}
}

/// How far into `field` its first letter begins.
fn first_letter(picture: &headless::Picture, field: Bounds<Pixels>) -> Pixels {
	let glass = sample_pixel(picture, field.left() + px(5.), field.center().y);
	let mut at = px(5.);
	while at < field.size.width {
		let column = Bounds::new(point(field.left() + at, field.center().y - px(8.)), size(px(1.), px(16.)));
		if pixels_in(picture, column).into_iter().any(|pixel| max_channel_diff(pixel, glass) >= 50) {
			return at;
		}
		at += px(0.5);
	}
	field.size.width
}

/// The Edit dialog's parts share one left line and one ink: the date's words begin as far in as the
/// name's, a set time reads as strongly as the date, the Done box stands under the fields' labels,
/// and Clear time is a key like Remove deadline.
#[test]
fn the_edit_dialogs_fields_line_up_and_read_alike() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	prepare_deadline_detail(&mut cx, window, &frame);
	super::reach::click_in_sight(&mut cx, window, ctl("head", "edit-deadline"));
	settle(&mut cx, window);
	let picture = headless::capture(&mut cx, window);
	let bounds = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
	let part = |cx: &mut HeadlessAppContext, thing: &str| bounds(cx, ctl("deadline-dialog", thing));

	let (name, date, time) = (part(&mut cx, "name"), part(&mut cx, "date"), part(&mut cx, "time"));
	let (name_in, date_in) = (first_letter(&picture, name), first_letter(&picture, date));
	assert!((name_in - date_in).abs() <= px(3.), "the name begins {name_in:?} into its field and the date {date_in:?}");

	let strength = |field: Bounds<Pixels>| {
		let words = Bounds::new(point(field.left() + px(6.), field.center().y - px(10.)), size(px(50.), px(20.)));
		contrast_span(&picture, words).expect("the field is drawn").0
	};
	let (date_ink, time_ink) = (strength(date), strength(time));
	assert!(time_ink >= date_ink * 0.85, "a set time reads at {time_ink:.2} and the date at {date_ink:.2}");

	let label = bounds(&mut cx, ElementId::Name("txt:deadline-dialog:lbl-name".into()));
	let done = part(&mut cx, "done");
	assert!((done.left() + px(8.) - label.left()).abs() <= px(0.5), "the Done box stands at {:?} and the labels at {:?}", done.left() + px(8.), label.left());
	// The fields scroll in a box that cuts off its sides, so it leaves room for a key's light there.
	let scroller = bounds(&mut cx, reg("scroll:deadline-dialog"));
	assert!(scroller.left() <= done.left() - px(3.5), "the Done key's light is cut off at {:?}", scroller.left());
	let (remove, save) = (part(&mut cx, "remove"), part(&mut cx, "save"));
	assert!((name.left() - remove.left()).abs() <= px(0.5) && (name.right() - save.right()).abs() <= px(0.5), "the fields run from {:?} to {:?} and the foot from {:?} to {:?}", name.left(), name.right(), remove.left(), save.right());

	let (clear, removes) = (room_beside_words(&mut cx, window, "deadline-dialog", "clear-time"), room_beside_words(&mut cx, window, "deadline-dialog", "remove"));
	assert!((clear - removes).abs() <= px(0.5), "Clear time keeps {clear:?} beside its words and Remove deadline {removes:?}");
}

/// A deadline whose every file was left out still shows them behind their key, each with "Add
/// back", so a check pressed by mistake on the last file can be undone.
#[test]
fn a_deadline_with_every_file_left_out_can_add_them_back() {
	let now_ms = clock::now_ms();
	for kind in ["exam", "interview"] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
			let mut detail = sample_exam_detail(now_ms);
			detail.deadline.kind = kind.into();
			detail.deadline.file_ids.clear();
			cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.set_fixture(detail, cx)));
			settle(&mut cx, window);
			let shown = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
			assert!(shown(&mut cx, ctl(DETAIL_PAGE, "left-out-toggle")), "no key for what the {kind} leaves out at {width}");

			let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
			cx.update(|cx| page.update(cx, DeadlineDetailPage::toggle_left_out));
			settle(&mut cx, window);
			assert!(shown(&mut cx, reg("deadline:left-out")), "the files the {kind} leaves out are not listed at {width}");
			let add_back = format!("ctl:{DETAIL_PAGE}:add-back-");
			let can_add_back = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with(&add_back)))).unwrap();
			assert!(can_add_back, "the {kind}'s left-out file has no Add back at {width}");
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "{kind} with every file left out at {width}:\n{}", breaches.join("\n"));
		}
	}
}

/// The keys that ask the teacher about an interview with nothing linked are off while a request
/// runs, and on again after it.
#[test]
fn the_ask_keys_are_off_while_a_request_runs() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	for running in [Some(RequestKind::Coverage), None] {
		let mut detail = sample_exam_detail(now_ms);
		detail.deadline.kind = "interview".into();
		detail.deadline.file_ids.clear();
		detail.progress.file_facts = 0;
		detail.progress.topics.clear();
		detail.progress.ready = None;
		detail.request.running = running;
		cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.set_fixture(detail, cx)));
		settle(&mut cx, window);
		for thing in ["covers-ask", "ask-guide"] {
			let off = cx.update_window(window, |_, window, _| window.find(ctl(DETAIL_PAGE, thing)).disabled()).unwrap() == Some(true);
			assert_eq!(off, running.is_some(), "{thing} with the request {running:?}");
		}
	}
}

/// Edit deadline keeps the row of a space info file the learner unticks, and with it the Filter
/// field, which a list of eight files has and a list of seven does not.
#[test]
fn an_unticked_info_file_keeps_its_row_and_the_filter_in_edit_deadline() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut detail = sample_exam_detail(now_ms);
	detail.files.push(parse_space_file(&json!({ "id": "f6", "name": "Lecture 5.pdf", "kind": "study" })));
	detail.files.push(parse_space_file(&json!({ "id": "f_info", "name": "Syllabus.pdf", "kind": "info" })));
	detail.deadline.file_ids.push("f_info".into());
	cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.set_fixture(detail, cx)));
	settle(&mut cx, window);
	super::reach::press_in_sight(&mut cx, window, ctl("head", "edit-deadline"));

	let dialog = cx.update(|cx| frame.read(cx).deadline_detail().read(cx).dialog.clone()).expect("the Edit dialog is not open");
	cx.update_window(window, |_, window, cx| dialog.update(cx, |state, cx| state.filter_input.update(cx, |input, cx| input.replace_all("syll", window, cx)))).unwrap();
	settle(&mut cx, window);
	let (row, filter) = (ctl("deadline-dialog", "file-f_info"), ctl("deadline-dialog", "file-filter"));
	assert_eq!(ticked(&mut cx, window, row.clone()), Some(true), "the info file the deadline holds is not ticked");
	super::reach::press_in_sight(&mut cx, window, row.clone());

	let (row_shown, filter_shown) = cx.update_window(window, |_, window, _| (window.try_find(row.clone()).is_some(), window.try_find(filter).is_some())).unwrap();
	assert!(row_shown, "the unticked info file lost its row, so it cannot be ticked again");
	assert!(filter_shown, "the Filter field went while its words still hide the other files");
	assert_eq!(ticked(&mut cx, window, row), Some(false), "the pressed row is still ticked");
}

/// Cancel takes the mock box's refusal with it: a deadline with no mock has no Mocks card left.
#[test]
fn a_refused_mocks_reason_goes_when_its_box_is_cancelled() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut detail = sample_exam_detail(now_ms);
	detail.mocks.clear();
	cx.update(|cx| {
		frame.read(cx).deadline_detail().clone().update(cx, |page, cx| {
			page.set_fixture(detail, cx);
			page.open_mock_box(cx);
			page.mock_error = Some("This deadline is done.".into());
		});
	});
	settle(&mut cx, window);
	super::reach::press_in_sight(&mut cx, window, ctl(DETAIL_PAGE, "mock-cancel"));
	let card = cx.update_window(window, |_, window, _| window.try_find(reg("deadline:mocks")).is_some()).unwrap();
	assert!(!card, "a Mocks card with only the refusal stayed after Cancel");
}

/// In its last hour the status line counts minutes, and its digits keep one width, so the line
/// holds still as a "1" comes or goes.
#[test]
fn the_countdown_tile_holds_still_as_its_minutes_change() {
	use gs_base::time::MINUTE_MS;
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
	let mut width_at = |minutes_left: f64| {
		let mut detail = sample_exam_detail(now_ms);
		detail.deadline.due_ms = Some(now_ms + (minutes_left * MINUTE_MS as f64) as i64);
		cx.update_window(window, |_, _, cx| {
			let page = frame.read(cx).deadline_detail().clone();
			page.update(cx, |p, cx| p.set_fixture(detail, cx));
		})
		.unwrap();
		settle(&mut cx, window);
		let status = cx.update_window(window, |_, window, _| window.find(gpui_kit::ElementId::Name("txt:deadline:status".into())).bounds()).unwrap();
		status.size.width
	};
	let (ones, eights) = (width_at(10.5), width_at(47.5));
	assert!((ones - eights).abs() < px(0.5), "the status line's 11 is {ones:?} wide and its 48 is {eights:?}: its digits are not tabular");
}
