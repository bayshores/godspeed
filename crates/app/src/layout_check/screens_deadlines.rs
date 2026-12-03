//! Headless Mac layout checks for the Space Deadlines tab (Coming up, GapRow, WaitingDeadline,
//! Done or past), the Add / Edit deadline dialog (validation, discard prompt, segmented kind,
//! date/time pickers, file checkboxes), and the Deadline detail page (head readiness strip,
//! AboutSheet, HomeworkCard, CoversSheet, PathSheet ramp + Mocks + inline MockBox, Lessons card)
//! across all four widths.

use std::collections::HashMap;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::json;

use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, rules, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::deadlines::model::{DETAIL_PAGE, PAGE};
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::pages::{Place, SpacePage};
use crate::records::deadlines_page::{
	DeadlineAboutData, DeadlineDetailData, DeadlineRequestView, FileProblemRecord, MockSummaryRecord, SheetCardRecord, SpaceDeadlineRecord, SpaceDeadlinesData, TopicTallyRecord,
	WaitingDeadlineRecord,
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

fn sample_deadlines_data(now_ms: i64) -> SpaceDeadlinesData {
	let deadlines = sample_deadlines_list(now_ms);
	let (d_gap, _) = day_offset(now_ms, 8);

	let progress_by_id = HashMap::from([
		(
			SharedString::from("dl_mid"),
			DeadlineProgress {
				id: "dl_mid".into(),
				date: deadlines[0].date.clone(),
				days_until: 3,
				done: false,
				has_files: true,
				topics: Vec::new(),
				ready: Some(0.65),
				problems: None,
				continue_study: None,
				continue_study_chat_id: None,
				continue_homework: None,
				continue_next: None,
				continue_in: None,
				study_ended_today: false,
				work_on_next: Vec::new(),
			},
		),
		(
			SharedString::from("dl_hw4"),
			DeadlineProgress {
				id: "dl_hw4".into(),
				date: deadlines[1].date.clone(),
				days_until: 5,
				done: false,
				has_files: true,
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
			},
		),
	]);

	let gaps = vec![Gap {
		space_id: SPACE_ID.to_owned(),
		key: "gap_hw5".to_owned(),
		title: "Homework 5?".to_owned(),
		line: "Homework is usually every Friday, and none is listed for that week.".to_owned(),
		kind: Some("homework".to_owned()),
		day: Some(d_gap),
		name: Some("Homework 5".to_owned()),
		label: Some("Homework 5?".to_owned()),
		answer: "No homework that week".to_owned(),
		close: false,
		agent_line: String::new(),
	}];

	let sheets = HashMap::from([(SharedString::from("dl_mid"), SheetCardRecord { deadline_id: "dl_mid".into(), has_sheet: true })]);

	SpaceDeadlinesData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		deadlines,
		files: sample_files(now_ms),
		waiting_deadline: Some(WaitingDeadlineRecord {
			id: "wait_1".into(),
			name: "Oral check-in".into(),
			file_ids: vec!["f1".into()],
			about_file_id: None,
		}),
		sheets,
		gaps,
		progress_by_id,
	}
}

fn sample_exam_detail(now_ms: i64) -> DeadlineDetailData {
	let data = sample_deadlines_data(now_ms);
	let deadline = data.deadlines[0].clone();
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
		(SharedString::from("t1"), TopicTallyRecord { right: 9, hinted: 1, answered: 10 }),
		(SharedString::from("t2"), TopicTallyRecord { right: 5, hinted: 2, answered: 8 }),
		(SharedString::from("t3"), TopicTallyRecord { right: 2, hinted: 1, answered: 6 }),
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
	let lessons = vec![
		LessonRow {
			chat_id: "chat_1".into(),
			title: "Bayes' Theorem drill".into(),
			kind: "study".into(),
			updated_at: gs_base::time::iso(now_ms - DAY_MS),
			unfinished: true,
			step: Some(Count { done: 3, total: 5 }),
			problems: None,
			answers: Vec::new(),
			deadline_id: Some(deadline.id.clone()),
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
			deadline_id: Some(deadline.id.clone()),
			stop_next: None,
			in_topic: None,
		},
	];
	DeadlineDetailData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		deadline,
		all_deadlines: data.deadlines,
		files: data.files,
		progress,
		today: local_day(now_ms),
		topic_tallies,
		coverage,
		lessons,
		about: Some(DeadlineAboutData {
			file_id: "f_about".into(),
			name: "Midterm 2 format.md".into(),
			text: "Closed-book 75-minute written exam covering **Bayes' rule**, **conditional independence**, and **discrete random variables**. One double-sided cheat sheet is allowed.".into(),
		}),
		request: DeadlineRequestView::default(),
		mocks,
	}
}

fn sample_homework_detail(now_ms: i64) -> DeadlineDetailData {
	let data = sample_deadlines_data(now_ms);
	let deadline = data.deadlines[1].clone();
	let progress = data.progress_by_id.get("dl_hw4").cloned().unwrap();
	DeadlineDetailData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		deadline,
		all_deadlines: data.deadlines,
		files: data.files,
		progress,
		today: local_day(now_ms),
		topic_tallies: HashMap::new(),
		coverage: HashMap::from([
			(SharedString::from("f3"), FileCoverage { facts: 6, in_lessons: 2 }),
			(SharedString::from("f4"), FileCoverage { facts: 5, in_lessons: 0 }),
		]),
		lessons: Vec::new(),
		about: None,
		request: DeadlineRequestView::default(),
		mocks: Vec::new(),
	}
}

/// Prepares `SpacePage::Deadlines` for `screens.rs`.
pub(super) fn prepare_space_deadlines(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let data = sample_deadlines_data(clock::now_ms());
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).deadlines().clone();
		page.update(cx, |p, cx| p.set_fixture(SPACE_ID.into(), data, cx));
	})
	.unwrap();
	settle(cx, window);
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
	breaches.extend(tab_order::check_dialog_reach(cx, window, "reg:dialog:deadline-dialog"));
	breaches
}

/// Full layout, interaction, and screenshot check for P4-3 (Deadlines tab, Add/Edit dialog,
/// and Deadline detail page) across all four widths.
#[test]
pub(super) fn deadlines_tab_dialog_and_detail_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	// 1. Deadlines tab across all 4 widths + Add/Edit dialog validation & discard flow.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Deadlines });
		prepare_space_deadlines(&mut cx, window, &frame);
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("deadlines tab asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "deadlines tab at {width}:\n{}", breaches.join("\n"));

		if pictures && (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "deadlines-tab-1500");
		}

		// Open Add deadline dialog from "+ Add a deadline".
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "add-deadline"), cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:deadline-dialog")).is_some()).unwrap(), "add dialog should open at {width}");
		let dialog_breaches = check_dialog_rules(&mut cx, window);
		assert!(dialog_breaches.is_empty(), "add deadline dialog at {width}:\n{}", dialog_breaches.join("\n"));

		// Clicking Save with empty name shows validation error.
		cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "save"), cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("txt:deadline-dialog:error".into())).is_some()).unwrap(), "empty name should show error");

		// Close cleanly via Cancel/Esc (no unsaved changes -> closes right away).
		cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "close"), cx)).unwrap();
		settle(&mut cx, window);

		// Open seeded Add dialog from WaitingDeadline ("Add the date") for the 1500px dialog screenshot.
		if (width - 1500.).abs() < 1. {
			cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "waiting-add-date"), cx)).unwrap();
			settle(&mut cx, window);
			let seeded_breaches = check_dialog_rules(&mut cx, window);
			assert!(seeded_breaches.is_empty(), "seeded deadline dialog at 1500:\n{}", seeded_breaches.join("\n"));
			if pictures {
				headless::picture(&mut cx, window, "deadline-dialog-1500");
			}
			// Mutate draft via kind click -> close asks "Discard your changes?".
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "kind-exam"), cx)).unwrap();
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "close"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:discard")).is_some()).unwrap(), "closing edited dialog must ask Discard");
			if pictures {
				headless::picture(&mut cx, window, "deadline-discard-foot-1500");
			}
		}
	}

	// 2. Deadline detail page (exam with topics strip, About, Covers, Path ramp, Mocks + MockBox, Lessons) across all 4 widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_mid".into()));
		prepare_deadline_detail(&mut cx, window, &frame);
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("deadline detail asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "deadline detail at {width}:\n{}", breaches.join("\n"));

		if (width - 1500.).abs() < 1. {
			// Open inline MockBox via "Take a mock" and capture the rich 1500px detail screenshot.
			cx.update_window(window, |_, window, cx| window.click(ctl(DETAIL_PAGE, "mock-take"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline:mock-box")).is_some()).unwrap(), "MockBox should open");
			let mock_breaches = check_frame_rules(&mut cx, window, class, false);
			assert!(mock_breaches.is_empty(), "deadline detail with MockBox at 1500:\n{}", mock_breaches.join("\n"));
			if pictures {
				headless::picture(&mut cx, window, "deadline-detail-1500");
			}
			// Remove deadline in the edit dialog asks first, with Cancel as the way back.
			cx.update_window(window, |_, window, cx| frame.read(cx).deadline_detail().clone().update(cx, |p, cx| p.open_edit(window, cx))).unwrap();
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "remove"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:remove")).is_some()).unwrap(), "Remove deadline must ask first");
			let remove_breaches = check_dialog_rules(&mut cx, window);
			assert!(remove_breaches.is_empty(), "remove question at 1500:\n{}", remove_breaches.join("\n"));
			if pictures {
				headless::picture(&mut cx, window, "deadline-remove-foot-1500");
			}
			cx.update_window(window, |_, window, cx| window.click(ctl("deadline-dialog", "remove-keep"), cx)).unwrap();
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline-dialog:remove")).is_none()).unwrap(), "Cancel must take the question back");
		}
	}

	// 3. Homework deadline detail (Problems card + assignment file selector + Study & Work on it keys).
	{
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Deadline("dl_hw4".into()));
		let hw = sample_homework_detail(now_ms);
		cx.update_window(window, |_, _, cx| {
			let page = frame.read(cx).deadline_detail().clone();
			page.update(cx, |p, cx| p.set_fixture(hw, cx));
		})
		.unwrap();
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
		assert!(breaches.is_empty(), "homework deadline detail at 1500:\n{}", breaches.join("\n"));
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("deadline:homework")).is_some()).unwrap(), "HomeworkCard should show");
	}
}
