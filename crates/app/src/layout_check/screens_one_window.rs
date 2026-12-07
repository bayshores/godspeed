//! One Window layout gate, interaction checks, 118% text zoom checks, Files ⌘B motion
//! filmstrip, and visual verification screenshots for every Space and Home state.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};

use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::AppearanceSpec;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::files::parse_space_file;
use crate::records::progress::{MadeMock, MadeSheet, SpaceProgress, SpaceProgressExtras};
use crate::records::spaces::Space;
use crate::sound::SoundSettings;

pub(super) const PROB: &str = "spc_prob";
const SPAN: &str = "spc_span";
pub(super) const OS: &str = "spc_os";

pub(super) fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn region_w(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region_name: &str) -> Option<f32> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, region_name)))
			.map(|el| f32::from(el.bounds().size.width))
	})
	.unwrap()
}

fn lesson_json(id: &str, title: &str, now: i64, days: &[i64], outcomes: &[&str], step: Option<(u32, u32)>, stop_next: Option<&str>) -> Json {
	let answers: Vec<Json> = days
		.iter()
		.enumerate()
		.map(|(i, ago)| {
			let outcome = outcomes.get(i).copied().unwrap_or("right");
			json!({ "answeredAt": iso(now - ago * DAY_MS), "outcome": outcome })
		})
		.collect();
	let mut obj = json!({
		"chatId": id,
		"title": title,
		"kind": "study",
		"updatedAt": iso(now - days.first().copied().unwrap_or(0) * DAY_MS - HOUR_MS),
		"answers": answers,
	});
	if let (Some((done, total)), Some(fields)) = (step, obj.as_obj_mut()) {
		fields.insert("unfinished", true);
		fields.insert("step", json!({ "done": done, "total": total }));
	}
	if let (Some(next), Some(fields)) = (stop_next, obj.as_obj_mut()) {
		fields.insert("stop", json!({ "next": next }));
	}
	obj
}

fn file_json(id: &str, name: &str, kind: &str, found_new: bool, now: i64) -> Json {
	json!({
		"id": id,
		"name": name,
		"relPath": name,
		"kind": kind,
		"origin": "folder",
		"status": "ready",
		"foundByScan": found_new,
		"addedAt": iso(now - if found_new { HOUR_MS } else { 10 * DAY_MS }),
	})
}

fn prob_progress_fixture(now: i64, due_reviews: usize) -> SpaceProgress {
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let prob_payload = json!({
		"overall": {
			"counts": { "strong": 11, "shaky": 4, "weak": 2, "untested": 3 },
			"workOnNext": [{ "topicId": "t_bayes", "name": "Bayes' rule", "status": "weak" }]
		},
		"topics": [
			{ "id": "t_bayes", "name": "Bayes' rule", "rate": 0.35 },
			{ "id": "t_cond", "name": "Conditional probability", "rate": 0.85 },
			{ "id": "t_var", "name": "Variance and covariance", "rate": 0.72 },
			{ "id": "t_ind", "name": "Independence", "rate": 0.90 }
		],
		"files": [{}, {}, {}, {}, {}, {}],
		"deadlines": [
			{
				"id": "dl_mid",
				"date": day(3),
				"daysUntil": 3,
				"ready": 0.65,
				"topics": [
					{ "id": "t_cond", "name": "Conditional probability", "rate": 0.9 },
					{ "id": "t_ind", "name": "Independence", "rate": 0.85 },
					{ "id": "t_var", "name": "Variance", "rate": 0.65 },
					{ "id": "t_bayes", "name": "Bayes' rule", "rate": 0.3 }
				],
				"continueStudy": { "stop": { "at": format!("{}T18:00", day(-1)), "next": "Bayes' rule" } }
			},
			{
				"id": "dl_ps5",
				"date": day(7),
				"daysUntil": 7,
				"problems": { "done": 2, "total": 6 }
			}
		],
		"lessons": [
			lesson_json("chat_bayes", "Bayes' rule with a medical test", now, &[0], &["right"], Some((2, 5)), Some("False positive rates")),
			lesson_json("chat_cond", "Conditional probability and trees", now, &[1, 1, 1, 1], &["right", "right", "hinted", "right"], None, None),
			lesson_json("chat_ind", "Independence vs disjoint events", now, &[2, 2, 2, 2], &["right", "right", "wrong", "right"], None, None),
			lesson_json("chat_var", "Variance of sums of random variables", now, &[4, 4, 4], &["right", "hinted", "right"], None, None),
			lesson_json("chat_count", "Counting and binomial coefficients", now, &[6, 6, 6, 6], &["right", "right", "right", "hinted"], None, None),
			lesson_json("chat_expect", "Expectation and linearity", now, &[8, 8, 8], &["right", "right", "wrong"], None, None)
		]
	});
	let prob_record = json!({
		"note": {
			"text": "Conditional probability is solid; Bayes' rule still slips when the base rate is small.",
			"at": iso(now - DAY_MS)
		}
	});
	let prob_notes = json!({
		"notes": [
			{ "name": "Bayes' rule", "path": "Probability/Bayes.md" },
			{ "name": "Conditional probability", "path": "Probability/Conditional.md" },
			{ "name": "Variance", "path": "Probability/Variance.md" }
		]
	});
	let prob_files = vec![
		parse_space_file(&file_json("f_l1", "Lecture 04: Conditional Probability and Bayes' Rule.pdf", "lecture", true, now)),
		parse_space_file(&file_json("f_l2", "Lecture 03: Independence and Counting.pdf", "lecture", false, now)),
		parse_space_file(&file_json("f_a1", "Problem Set 5: Random Variables.pdf", "assignment", false, now)),
		parse_space_file(&file_json("f_a2", "Problem Set 4: Bayes and Trees.pdf", "assignment", false, now)),
		parse_space_file(&file_json("f_n1", "Midterm 2 Study Notes.md", "notes", false, now)),
		parse_space_file(&file_json("f_r1", "Syllabus Spring 2026.pdf", "other", false, now)),
	];
	SpaceProgress::from_payload(&prob_payload).with_record(
		Some(&prob_record),
		Some(&prob_notes),
		SpaceProgressExtras {
			due_reviews,
			made_sheets: vec![MadeSheet { deadline_id: "dl_mid".into(), title: "Midterm 2 cheat sheet".into(), pages: 2, running: false }],
			made_mocks: vec![MadeMock {
				id: "mock_1".into(),
				deadline_id: Some("dl_mid".into()),
				title: "Midterm 2 practice mock".into(),
				n: 1,
				solved: 6,
				total: 8,
				state: gs_core::mocks::mock::MockState::Graded,
			}],
			notes_is_obsidian: true,
			vault_root: Some("/Users/learner/Vault".into()),
			space_files: prob_files,
		},
	)
}

fn os_and_span_progress_fixtures(now: i64) -> (SpaceProgress, SpaceProgress) {
	let os_payload = json!({
		"overall": { "counts": { "strong": 7, "shaky": 2, "weak": 1, "untested": 2 } },
		"files": [{}, {}],
		"lessons": [lesson_json("chat_vm", "Virtual memory and multi-level page tables", now, &[2, 2, 2], &["right", "wrong", "right"], None, None)]
	});
	let os_files = vec![
		parse_space_file(&file_json("f_os1", "Lecture 08: Virtual Memory.pdf", "lecture", false, now)),
		parse_space_file(&file_json("f_os2", "Lab 4 Spec.pdf", "assignment", false, now)),
	];
	let os_progress = SpaceProgress::from_payload(&os_payload).with_record(None, None, SpaceProgressExtras { space_files: os_files, ..Default::default() });

	let span_payload = json!({
		"overall": { "counts": { "strong": 4, "shaky": 1 } },
		"files": [],
		"path": {
			"nextId": "t_pret",
			"topics": [
				{ "id": "t_1", "name": "Present tense", "status": "strong" },
				{ "id": "t_2", "name": "Ser vs estar", "status": "strong" },
				{ "id": "t_3", "name": "Direct objects", "status": "strong" },
				{ "id": "t_pret", "name": "Preterite verbs", "status": "shaky", "covers": "Regular endings and common irregular stems in past stories." },
				{ "id": "t_5", "name": "Imperfect tense", "status": "untested" },
				{ "id": "t_6", "name": "Preterite vs imperfect", "status": "untested" },
				{ "id": "t_7", "name": "Future tense", "status": "untested" }
			]
		},
		"lessons": [
			lesson_json("chat_pret1", "Regular preterite endings", now, &[1, 1, 1, 1], &["right", "right", "right", "hinted"], None, None),
			lesson_json("chat_ser", "Ser and estar in conversation", now, &[3, 3, 3], &["right", "hinted", "right"], None, None),
			lesson_json("chat_pres", "Present tense stem changers", now, &[5, 5, 5], &["right", "right", "right"], None, None)
		]
	});
	let span_record = json!({ "note": { "text": "Regular endings are smooth now; irregular preterite stems are next.", "at": iso(now - DAY_MS) } });
	let span_progress = SpaceProgress::from_payload(&span_payload).with_record(Some(&span_record), None, SpaceProgressExtras::default());
	(os_progress, span_progress)
}

/// Rich One Window fixture covering Space at rest, Home, folderless Path, Quick check due, and
/// right-column teacher questions.
pub(super) fn one_window_snapshot(now: i64, due_reviews: usize, include_gap: bool, overdue_os: bool) -> Snapshot {
	let day = |offset: i64| local_day(now + offset * DAY_MS);

	let mut spaces: Vec<Space> = [
		json!({ "id": PROB, "name": "Probability", "color": 3, "linkedFolder": "/Users/learner/Courses/Probability" }),
		json!({ "id": OS, "name": "Operating Systems", "color": 1, "linkedFolder": "/Users/learner/Courses/OS" }),
		json!({ "id": SPAN, "name": "Spanish", "color": 6 }),
	]
	.iter()
	.map(Space::from_summary)
	.collect();
	spaces[0].found = vec![iso(now - HOUR_MS)];

	let open_deadlines = [
		json!({ "id": "dl_mid", "spaceId": PROB, "spaceName": "Probability", "name": "Midterm 2", "kind": "exam", "date": day(3) }),
		json!({ "id": "dl_ps5", "spaceId": PROB, "spaceName": "Probability", "name": "Problem set 5", "kind": "homework", "date": day(7) }),
		json!({ "id": "dl_lab4", "spaceId": OS, "spaceName": "Operating Systems", "name": "Lab 4: Page tables", "kind": "homework", "date": day(if overdue_os { -1 } else { 5 }) }),
		json!({ "id": "dl_final", "spaceId": OS, "spaceName": "Operating Systems", "name": "Final project", "kind": "project", "date": day(12) }),
	];

	let gaps = if include_gap {
		vec![Gap {
			space_id: PROB.to_owned(),
			key: format!("{PROB}:dl_ps5:weekly"),
			title: "Is Problem set 6 due next week?".to_owned(),
			line: "Problem sets have landed every Thursday so far. Nothing is on the calendar after Problem set 5.".to_owned(),
			kind: Some("homework".to_owned()),
			day: Some(day(14)),
			name: Some("Problem set 6".to_owned()),
			label: Some("Problem set 6?".to_owned()),
			answer: "No problem set next week".to_owned(),
			close: false,
			agent_line: String::new(),
		}]
	} else {
		Vec::new()
	};

	let prob_progress = prob_progress_fixture(now, due_reviews);
	let (os_progress, span_progress) = os_and_span_progress_fixtures(now);
	let mut progress = HashMap::new();
	progress.insert(SharedString::from(PROB), Read::Ready(prob_progress));
	progress.insert(SharedString::from(OS), Read::Ready(os_progress));
	progress.insert(SharedString::from(SPAN), Read::Ready(span_progress));

	let lessons = vec![
		LessonSummary { id: "chat_bayes".into(), title: "Bayes' rule with a medical test".into(), space_id: Some(PROB.into()), updated_at: iso(now - HOUR_MS).into() },
		LessonSummary { id: "chat_cond".into(), title: "Conditional probability and trees".into(), space_id: Some(PROB.into()), updated_at: iso(now - DAY_MS).into() },
		LessonSummary { id: "chat_ind".into(), title: "Independence vs disjoint events".into(), space_id: Some(PROB.into()), updated_at: iso(now - 2 * DAY_MS).into() },
		LessonSummary { id: "chat_vm".into(), title: "Virtual memory and multi-level page tables".into(), space_id: Some(OS.into()), updated_at: iso(now - 2 * DAY_MS - HOUR_MS).into() },
		LessonSummary { id: "chat_var".into(), title: "Variance of sums of random variables".into(), space_id: Some(PROB.into()), updated_at: iso(now - 4 * DAY_MS).into() },
		LessonSummary { id: "chat_count".into(), title: "Counting and binomial coefficients".into(), space_id: Some(PROB.into()), updated_at: iso(now - 6 * DAY_MS).into() },
		LessonSummary { id: "chat_expect".into(), title: "Expectation and linearity".into(), space_id: Some(PROB.into()), updated_at: iso(now - 8 * DAY_MS).into() },
		LessonSummary { id: "chat_pret1".into(), title: "Regular preterite endings".into(), space_id: Some(SPAN.into()), updated_at: iso(now - DAY_MS - HOUR_MS).into() },
		LessonSummary { id: "chat_ser".into(), title: "Ser and estar in conversation".into(), space_id: Some(SPAN.into()), updated_at: iso(now - 3 * DAY_MS).into() },
		LessonSummary { id: "chat_pres".into(), title: "Present tense stem changers".into(), space_id: Some(SPAN.into()), updated_at: iso(now - 5 * DAY_MS).into() },
		LessonSummary { id: "talk_faster".into(), title: "How do I read a paper faster?".into(), space_id: None, updated_at: iso(now - 7 * DAY_MS).into() },
		LessonSummary { id: "chat_sched".into(), title: "CPU scheduling and lottery queues".into(), space_id: Some(OS.into()), updated_at: iso(now - 8 * DAY_MS).into() },
	];

	Snapshot {
		spaces: Read::Ready(spaces),
		deadlines: Read::Ready(Deadlines::from_lists(&open_deadlines, &[], &gaps)),
		progress,
		no_space: Read::Ready(SpaceProgress::default()),
		teacher: Read::Ready("Quigley".into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(lessons),
		models: views::sample_agent_models(),
	}
}

fn check_and_capture(
	label: &str,
	(w, h): (f32, f32),
	text_zoom: Option<f32>,
	data: impl FnOnce(std::time::Instant) -> Snapshot,
	place: Place,
	prepare: impl FnOnce(&mut HeadlessAppContext, AnyWindowHandle, &Entity<Frame>),
	shot_name: Option<&str>,
) {
	let (mut cx, window, frame) = open_in(size(px(w), px(h)), data, place);
	if let Some(zoom) = text_zoom {
		cx.update(|cx| {
			crate::look::apply_appearance(&AppearanceSpec { text_size: zoom, ..Default::default() }, cx);
		});
		cx.update_window(window, |_, window, cx| {
			window.refresh();
			window.render_frame(cx);
		})
		.unwrap();
	}
	settle(&mut cx, window);
	prepare(&mut cx, window, &frame);
	settle(&mut cx, window);

	// Top bar invariant: Study tab and Sync word stay hidden in the One Window top bar.
	assert!(!shows(&mut cx, window, ctl("nav", "study")), "{label}: Study tab must be hidden in top bar");
	assert!(!shows(&mut cx, window, ctl("head", "sync-files")), "{label}: Sync word must be hidden in top bar");

	let class = cx.update(|cx| Width::of(super::predicted_page(size(px(w), px(h)), cx)));
	let mut breaches = check_frame_rules(&mut cx, window, class, false);
	if let Some(name) = shot_name {
		headless::picture(&mut cx, window, name);
	}
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	cx.background_executor.advance_clock(Duration::from_secs(4));
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(breaches.is_empty(), "{label} ({w}x{h} zoom={text_zoom:?}):\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{label}: asked for frames at rest");
}

#[test]
pub(super) fn one_window_phase_1_screens_zoom_and_motion_pass_and_capture_shots() {
	let now = clock::now_ms();
	check_space_screens(now);
	check_space_menu_and_home_screens(now);
	check_home_chat_list(now);
	check_files_collapse_motion(now);
	check_empty_made_space_and_actions(now);
}

fn assert_deadline_top_aligns_with_sheet(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let (sheet_top, dl_top) = cx
		.update_window(window, |_, window, _| {
			(f32::from(window.find(reg("progress:sheet")).bounds().top()), f32::from(window.find(reg("progress:deadlines-card")).bounds().top()))
		})
		.unwrap();
	assert!(
		(sheet_top - dl_top).abs() <= 1.0,
		"{label}: with no teacher question, Deadlines card top ({dl_top}) must align with middle sheet top ({sheet_top})"
	);
}

fn check_space_screens(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let span_place = Place::Space { id: SPAN.into(), page: SpacePage::Progress };

	// 1. Space at rest (3 sessions, no due reviews, no gap) at 1440x900, 1100x800, 640x800, and 118% zoom.
	for (dims, shot) in [((1440., 900.), Some("ow-01-space-rest-1440")), ((1100., 800.), None), ((640., 800.), None)] {
		check_and_capture(
			"space-rest",
			dims,
			None,
			|_| one_window_snapshot(now, 0, false, false),
			prob_place.clone(),
			|cx, window, _| {
				assert!(!shows(cx, window, ctl("progress", "quick-check")), "Quick check must hide when due_reviews == 0");
				if dims.0 >= crate::kit::one_window::THREE_COL_AT || dims.0 < crate::kit::one_window::TWO_COL_AT {
					let page = if dims.0 >= crate::kit::one_window::THREE_COL_AT { "ow-files" } else { "progress" };
					assert!(shows(cx, window, ctl(page, "all-sessions")), "All N chats button must show");
				}
				if dims.0 >= crate::kit::one_window::TWO_COL_AT {
					assert!(shows(cx, window, ctl("head", "right-col")), "Right column toggle must show at >= 960 pt");
				} else {
					assert!(!shows(cx, window, ctl("head", "right-col")), "Right column toggle must hide below 960 pt");
				}
				assert!(!shows(cx, window, reg("gap-notice")), "Floating corner gap card must not render on Space");
				if dims.0 >= crate::kit::one_window::THREE_COL_AT {
					assert_deadline_top_aligns_with_sheet(cx, window, "space-rest");
				}
			},
			shot,
		);
	}
	check_and_capture(
		"space-rest-118",
		(1440., 900.),
		Some(1.18),
		|_| one_window_snapshot(now, 0, false, false),
		prob_place.clone(),
		|cx, window, _| assert_deadline_top_aligns_with_sheet(cx, window, "space-rest-118"),
		Some("ow-01-space-rest-118zoom"),
	);

	// 2. Space with Quick check due (due_reviews > 0).
	check_and_capture(
		"space-quick-check",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 3, false, false),
		prob_place.clone(),
		|cx, window, _| assert!(shows(cx, window, ctl("progress", "quick-check")), "Quick check button must appear when due_reviews > 0"),
		Some("ow-02-space-quick-check-1440"),
	);

	// 3. Space with Find chats focused (⌘F) + live filtering.
	check_and_capture(
		"space-files-filter",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 0, false, false),
		prob_place.clone(),
		|cx, window, _| {
			click_and_settle(cx, window, ctl("head", "find"));
			assert!(shows(cx, window, reg("ow-files:chat-filter")), "Chats inline filter missing on Find");
			cx.update_window(window, |_, window, cx| {
				window.input("Bayes", cx);
				window.render_frame(cx);
			})
			.unwrap();
		},
		Some("ow-03-space-files-filter-1440"),
	);

	// 4. Space with Teacher question card in right column (and NO floating bottom-right corner duplicate).
	check_and_capture(
		"space-teacher-asks",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 0, true, false),
		prob_place,
		|cx, window, _| {
			assert!(shows(cx, window, reg("progress:teacher-gap")), "Right-column teacher question card missing");
			assert!(!shows(cx, window, reg("gap-notice")), "Floating corner gap card must be suppressed on Space");
		},
		Some("ow-04-space-teacher-asks-1440"),
	);

	// 5. Space with no folder (full 3-col workspace with Chats + Add files, Add a folder in top bar).
	for (dims, zoom, shot) in [
		((1440., 900.), None, Some("ow-05-space-no-folder-1440")),
		((1440., 900.), Some(1.18), Some("ow-05-space-no-folder-118zoom")),
		((640., 800.), None, None),
	] {
		check_and_capture(
			"space-no-folder",
			dims,
			zoom,
			|_| one_window_snapshot(now, 0, false, false),
			span_place.clone(),
			|cx, window, _| {
				assert!(shows(cx, window, ctl("head", "add-folder")), "Top bar must show Add a folder when space has no folder");
				assert!(shows(cx, window, ctl("head", "file-tree")), "Left column toggle stays visible on folderless spaces");
			},
			shot,
		);
	}
}

fn check_space_menu_and_home_screens(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };

	// 6. Space tab `...` menu open (Edit space, Sync files now, Show in Finder, Delete space — no Close space).
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), prob_place);
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("nav", &format!("space-more-{PROB}")));
		assert!(shows(&mut cx, window, ctl("menu", "edit-space")), "Edit space missing from space menu");
		assert!(shows(&mut cx, window, ctl("menu", "sync-space-files")), "Sync files now missing from space menu");
		assert!(shows(&mut cx, window, ctl("menu", "show-in-finder")), "Show in Finder missing for linked-folder space");
		assert!(shows(&mut cx, window, ctl("menu", "delete-space")), "Delete space missing from space menu");
		assert!(!shows(&mut cx, window, ctl("menu", "close-space")), "Close space must live only in Edit space dialog");
		let (found, viewport) = cx.update_window(window, |_, window, _| (super::rules::Found::all(&window.elements()), window.viewport_size())).unwrap();
		let hanging = [super::rules::hanging(&found, viewport), super::rules::key_in_sight(&found)].concat();
		let part = super::rules::within(found, &format!("reg:menu:space-more:{PROB}"));
		assert!(!part.is_empty(), "space-tab-menu: overlay menu not drawn");
		let breaches = [super::rules::inside_the_window(&part, viewport), super::rules::not_covered(&part), super::rules::no_text_cut_off(&part), hanging].concat();
		assert!(breaches.is_empty(), "space-tab-menu overlay:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "ow-06-space-menu-1440");
	}

	// 7. Home with data (1440x900, 118% zoom, 1100x800, 640x800).
	for (dims, zoom, shot) in [
		((1440., 900.), None, Some("ow-07-home-1440")),
		((1440., 900.), Some(1.18), Some("ow-07-home-118zoom")),
		((1100., 800.), None, None),
		((640., 800.), None, None),
	] {
		check_and_capture(
			"home-with-data",
			dims,
			zoom,
			|_| one_window_snapshot(now, 0, true, true),
			Place::Home,
			|cx, window, _| {
				assert!(shows(cx, window, reg("home:teacher-gap")), "Right-column teacher question card missing on Home");
				assert!(!shows(cx, window, reg("gap-notice")), "Floating corner gap card must be suppressed on Home");
				assert!(shows(cx, window, ctl("study", "ask")), "Home composer missing its Send key");
				assert!(!shows(cx, window, ctl("home", "space")), "Home's composer must have no space picker, a chat started there has no space");
			},
			shot,
		);
	}

	// 8. New learner (0 spaces) at 1440x900, 118% zoom, and 640x800.
	for (dims, zoom, shot) in [
		((1440., 900.), None, Some("ow-08-new-learner-1440")),
		((1440., 900.), Some(1.18), Some("ow-08-new-learner-118zoom")),
		((640., 800.), None, None),
	] {
		check_and_capture(
			"new-learner",
			dims,
			zoom,
			|_| {
				let mut snap = views::new_learner();
				snap.models = views::sample_agent_models();
				snap
			},
			Place::Home,
			|cx, window, _| {
				assert!(shows(cx, window, "txt:home:new-welcome".into()), "Welcome line missing on New Learner");
				assert!(shows(cx, window, ctl("nav", "add-space")), "Top-bar + missing on New Learner");
				assert!(shows(cx, window, ctl("study", "model")), "Model picker missing on New Learner composer");
				assert!(shows(cx, window, ctl("study", "ask")), "Unified Send key missing on New Learner composer");
			},
			shot,
		);
	}
}

fn check_home_chat_list(now: i64) {
	// 7b. Clicking "All N chats" on Home must redraw and reveal older chats with no space.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(900.)),
			|_| {
				let mut snap = one_window_snapshot(now, 0, false, false);
				if let Read::Ready(lessons) = &mut snap.lessons {
					for n in 1..=8 {
						lessons.push(LessonSummary { id: format!("chat_extra_{n}").into(), title: format!("Extra older chat {n}").into(), space_id: None, updated_at: iso(now - (8 + n) * DAY_MS).into() });
					}
				}
				snap
			},
			Place::Home,
		);
		settle(&mut cx, window);
		headless::picture(&mut cx, window, "ow-07b-home-chats-1440");
		assert!(shows(&mut cx, window, ctl("home", "all-sessions")), "Home All N chats button missing when more chats than the preview exist");
		assert!(!shows(&mut cx, window, ctl("home", "chat-chat_extra_8")), "9th chat should start hidden on Home");
		assert!(!shows(&mut cx, window, ctl("home", "chat-chat_bayes")), "a chat of a space must not be listed on Home");
		click_and_settle(&mut cx, window, ctl("home", "all-sessions"));
		assert!(shows(&mut cx, window, ctl("home", "chat-chat_extra_8")), "Clicking Home All N chats must redraw and reveal all chats");
	}

	// 7c. With every chat in a space, Home keeps its left column (stable columns) and says no chat is loose.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(900.)),
			|_| {
				let mut snap = one_window_snapshot(now, 0, false, false);
				if let Read::Ready(lessons) = &mut snap.lessons {
					lessons.retain(|chat| chat.space_id.is_some());
				}
				snap
			},
			Place::Home,
		);
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("home", "new-chat")), "Home's left column must stay when no chat is without a space");
		assert!(shows(&mut cx, window, "txt:home:empty-chats".into()), "Home's empty list must say there are no chats");
		assert!(!shows(&mut cx, window, ctl("home", "chat-chat_bayes")), "a chat of a space must not be listed on Home");
	}
}

fn check_files_collapse_motion(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	// 9. Motion filmstrip: Files ⌘B collapse and reopen verifies smooth intermediate widths & 0 frames at rest.
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), prob_place);
		settle(&mut cx, window);
		let left_name = "reg:ow:progress:left";
		let w_open = region_w(&mut cx, window, left_name).expect("left Files column starts open");
		assert!((w_open - 296.).abs() < 2., "left Files column width at rest was {w_open}, expected 296");
		headless::picture(&mut cx, window, "ow-09-files-collapse-01-open");

		// Trigger collapse via Files ⌘B button and sample intermediate frame at 110 ms (half of 220 ms).
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "file-tree"), cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let w_mid_close = region_w(&mut cx, window, left_name).unwrap_or(0.);
		assert!(w_mid_close > 15. && w_mid_close < 280., "Files column did not glide through an intermediate width while collapsing: {w_mid_close}");
		headless::picture(&mut cx, window, "ow-09-files-collapse-02-mid-close");

		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, left_name).is_none(), "Files column did not finish collapsing");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "collapsed Files column asked for frames at rest");
		headless::picture(&mut cx, window, "ow-09-files-collapse-03-closed");

		// Reopen and sample intermediate frame at 110 ms.
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "file-tree"), cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let w_mid_open = region_w(&mut cx, window, left_name).unwrap_or(0.);
		assert!(w_mid_open > 15. && w_mid_open < 280., "Files column did not glide through an intermediate width while opening: {w_mid_open}");
		headless::picture(&mut cx, window, "ow-09-files-collapse-04-mid-open");

		settle(&mut cx, window);
		let w_reopen = region_w(&mut cx, window, left_name).expect("Files column did not reopen");
		assert!((w_reopen - 296.).abs() < 2., "reopened Files column width was {w_reopen}, expected 296");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reopened Files column asked for frames at rest");
		headless::picture(&mut cx, window, "ow-09-files-collapse-05-reopened");

		// Right column toggle (ctl:head:right-col) glides smoothly to 0 and back to 368 pt.
		let right_name = "reg:ow:progress:right";
		let rw_open = region_w(&mut cx, window, right_name).expect("right column starts open");
		assert!((rw_open - 368.).abs() < 2., "right column width at rest was {rw_open}, expected 368");
		click_and_settle(&mut cx, window, ctl("head", "right-col"));
		assert!(region_w(&mut cx, window, right_name).is_none(), "right column did not close on ctl:head:right-col");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "closed right column asked for frames at rest");
		click_and_settle(&mut cx, window, ctl("head", "right-col"));
		let rw_reopen = region_w(&mut cx, window, right_name).expect("right column did not reopen");
		assert!((rw_reopen - 368.).abs() < 2., "reopened right column width was {rw_reopen}, expected 368");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reopened right column asked for frames at rest");
	}
}

fn check_empty_made_space_and_actions(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let empty_made_snap = move || {
		let mut snap = one_window_snapshot(now, 0, false, false);
		snap.deadlines = Read::Ready(Deadlines::default());
		if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(PROB)) {
			p.deadlines.clear();
			p.made_sheets.clear();
			p.made_mocks.clear();
			p.notes.clear();
		}
		snap
	};

	// 10. Space with folder, no deadlines, and empty Made still shows Take a mock & Cheat sheet at foot of Made.
	check_and_capture(
		"space-empty-made",
		(1440., 900.),
		None,
		|_| empty_made_snap(),
		prob_place.clone(),
		|cx, window, _| {
			assert!(shows(cx, window, reg("progress:made")), "Made section must show footer actions even when empty");
			assert!(shows(cx, window, ctl("progress", "take-mock")), "Take a mock footer row missing");
			assert!(shows(cx, window, ctl("progress", "cheat-sheet")), "Cheat sheet footer row missing");
		},
		Some("ow-10-space-empty-made-1440"),
	);

	// 10b. A space with files and no chats says so in its Chats rail, in Home's words.
	for (dims, shot) in [((1440., 900.), "ow-10b-space-no-chats-1440"), ((1000., 800.), "ow-10b-space-no-chats-1000")] {
		check_and_capture(
			"space-no-chats",
			dims,
			None,
			|_| {
				let mut snap = empty_made_snap();
				if let Read::Ready(lessons) = &mut snap.lessons {
					lessons.retain(|chat| chat.space_id.as_deref() != Some(PROB));
				}
				if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(PROB)) {
					p.lessons.clear();
				}
				snap
			},
			prob_place.clone(),
			|cx, window, _| {
				if dims.0 > 1200. {
					assert!(shows(cx, window, "txt:ow-files:empty-chats".into()), "an empty Space rail must say \"No chats yet.\"");
				}
			},
			Some(shot),
		);
	}

	// Pressing Take a mock opens the mock format dialog, and confirming starts a space mock.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| empty_made_snap(), prob_place.clone());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("progress", "take-mock"));
		assert!(shows(&mut cx, window, reg("dialog:new-mock")), "Take a mock dialog did not open");
		click_and_settle(&mut cx, window, ctl("progress", "mock-start"));
		assert!(
			matches!(cx.update(|cx| frame.read(cx).place()), Place::Mock { ref space, .. } if space.as_ref() == PROB),
			"Confirming Take a mock did not open a space mock"
		);
	}

	// Pressing Cheat sheet opens the whole-space cheat sheet inline in Space's middle sheet.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| empty_made_snap(), prob_place.clone());
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("progress", "cheat-sheet"));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place, "Cheat sheet footer row must stay on Space");
		assert!(
			matches!(
				cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()),
				crate::pages::progress::MiddleInline::CheatSheet { ref deadline_id, .. }
					if deadline_id.as_ref() == gs_core::study::cheat_sheet::space_sheet_key(PROB)
			),
			"Cheat sheet footer row did not open the space cheat sheet inline"
		);
		assert!(shows(&mut cx, window, reg("ow-sheet:view")), "Inline cheat sheet view did not render");
	}
}
