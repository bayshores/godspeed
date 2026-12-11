//! One Window layout gate, interaction checks, 118% text zoom checks, the space page's ⌘B sheet
//! toggle, and visual verification screenshots for every Space and Home state.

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
use crate::records::progress::{MadeMock, SpaceProgress, SpaceProgressExtras};
use crate::records::spaces::Space;
use crate::sound::SoundSettings;

pub(super) const PROB: &str = "spc_prob";
pub(super) const SPAN: &str = "spc_span";
pub(super) const OS: &str = "spc_os";

pub(super) fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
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
		// A file the teacher made: listed under Made, not under Files.
		parse_space_file(&json!({
			"id": "f_w1",
			"name": "Midterm 2 cheat sheet.pdf",
			"path": "Midterm 2 cheat sheet.pdf",
			"kind": "info",
			"origin": "copied",
			"status": "ready",
			"written": true,
			"addedAt": iso(now - DAY_MS),
		})),
	];
	SpaceProgress::from_payload(&prob_payload).with_record(
		Some(&prob_record),
		Some(&prob_notes),
		SpaceProgressExtras {
			due_reviews,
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

/// Rich One Window fixture covering Space at rest, Home, a space with no deadline, Quick check due, and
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

	let class = Width::of(px(w));
	let mut breaches = check_frame_rules(&mut cx, window, class);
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
	check_left_key_opens_the_sheet(now);
	check_made_file_beside_a_chat(now);
	check_empty_made_space_and_actions(now);
	check_a_plain_chat_counts_as_work(now);
}

fn check_space_screens(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let span_place = Place::Space { id: SPAN.into(), page: SpacePage::Progress };

	// 1. A space's page at rest (no due reviews, no teacher question) at 1440x900, 1100x800, 640x800, and 118% zoom.
	for (dims, shot) in [((1440., 900.), Some("ow-01-space-rest-1440")), ((1100., 800.), None), ((640., 800.), None)] {
		check_and_capture(
			"space-rest",
			dims,
			None,
			|_| one_window_snapshot(now, 0, false, false),
			prob_place.clone(),
			|cx, window, _| {
				assert!(!shows(cx, window, ctl("progress", "quick-check")), "Quick check must hide when due_reviews == 0");
				assert!(shows(cx, window, ctl("progress", "chats-and-files")), "Chats and files row missing");
				assert!(!shows(cx, window, ctl("head", "right-col")), "A space's page has no right column to toggle");
				assert!(!shows(cx, window, reg("gap-notice")), "No teacher question waits in this feed");
			},
			shot,
		);
	}
	check_and_capture("space-rest-118", (1440., 900.), Some(1.18), |_| one_window_snapshot(now, 0, false, false), prob_place.clone(), |_, _, _| {}, Some("ow-01-space-rest-118zoom"));

	// 2. Space with Quick check due (due_reviews > 0).
	check_and_capture(
		"space-quick-check",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 3, false, false),
		prob_place.clone(),
		|cx, window, _| assert!(shows(cx, window, ctl("progress", "quick-check")), "Quick check row must appear when due_reviews > 0"),
		Some("ow-02-space-quick-check-1440"),
	);

	// 3. Command F opens the Chats and files sheet with its Find field, which finds as it is typed
	// in; the bar's one magnifier is Search.
	check_and_capture(
		"space-find",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 0, false, false),
		prob_place.clone(),
		|cx, window, _| {
			assert!(!shows(cx, window, ctl("head", "find")), "a space's page has a Find key beside Search");
			cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
			settle(cx, window);
			assert!(shows(cx, window, reg("progress:find")), "Command F did not open the sheet's Find field");
			cx.update_window(window, |_, window, cx| {
				window.input("Bayes", cx);
				window.render_frame(cx);
			})
			.unwrap();
		},
		Some("ow-03-space-find-1440"),
	);

	// 4. The space's teacher question waits in the corner on its page.
	check_and_capture(
		"space-teacher-asks",
		(1440., 900.),
		None,
		|_| one_window_snapshot(now, 0, true, false),
		prob_place,
		|cx, window, _| assert!(shows(cx, window, reg("gap-notice")), "The space's teacher question must wait in the corner"),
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

fn check_left_key_opens_the_sheet(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	// 9. On a space's page the bar's left key (⌘B) opens and closes the Chats and files sheet.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), prob_place.clone());
	settle(&mut cx, window);
	let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).progress().read(cx).sheet_open());
	click_and_settle(&mut cx, window, ctl("head", "file-tree"));
	assert!(open(&mut cx), "the bar's left key did not open the sheet");
	assert!(shows(&mut cx, window, reg("chats-files:sheet")), "the sheet is not drawn");
	headless::picture(&mut cx, window, "ow-09-sheet-open-1440");
	// A file the teacher made is under Made only, and opens beside the page as a file does.
	let made_file = ctl("progress", "made-file:spc_prob:f_w1");
	assert!(shows(&mut cx, window, made_file.clone()), "the teacher's file is not under Made");
	assert!(!shows(&mut cx, window, ctl("ow-files", "file-f_w1")), "the teacher's file is listed again under Files");
	assert!(!shows(&mut cx, window, "txt:progress:made-meta-file:spc_prob:f_w1".into()), "a file under Made draws an empty count");
	click_and_settle(&mut cx, window, made_file);
	assert!(!open(&mut cx), "pressing a file under Made did not close the sheet");
	let opened = cx.update(|cx| frame.read(cx).view_state().open_right_file(PROB).map(|file| file.file_id.clone()));
	assert_eq!(opened.as_deref(), Some("f_w1"), "pressing a file under Made did not open it");
	click_and_settle(&mut cx, window, ctl("ow-right", "file-close"));
	click_and_settle(&mut cx, window, ctl("head", "file-tree"));
	assert!(open(&mut cx), "the bar's left key did not open the sheet again");
	click_and_settle(&mut cx, window, ctl("head", "file-tree"));
	assert!(!open(&mut cx), "the bar's left key did not close the sheet");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the closed sheet asked for frames at rest");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place);
}

fn check_made_file_beside_a_chat(now: i64) {
	// A file under Made beside a chat opens beside it as a Files row does, and the chat stays.
	let chat_place = Place::SavedLesson("chat_bayes".into());
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), chat_place.clone());
	settle(&mut cx, window);
	let made_file = ctl("progress", "made-file:spc_prob:f_w1");
	assert!(shows(&mut cx, window, made_file.clone()), "the teacher's file is not under Made beside the chat");
	click_and_settle(&mut cx, window, made_file.clone());
	assert_eq!(cx.update(|cx| frame.read(cx).place()), chat_place, "pressing a file under Made left the chat");
	let opened = cx.update(|cx| frame.read(cx).view_state().open_right_file(PROB).map(|file| (file.file_id.clone(), file.opened_from_chat)));
	assert_eq!(opened, Some(("f_w1".into(), true)), "pressing a file under Made did not open it beside the chat");
	assert!(shows(&mut cx, window, ctl("ow-right", "file-close")), "the file is not drawn beside the chat");
	click_and_settle(&mut cx, window, ctl("ow-right", "file-close"));
	assert!(cx.update(|cx| frame.read(cx).view_state().open_right_file(PROB).is_none()), "× did not close the file");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), chat_place, "closing the file left the chat");
	assert!(shows(&mut cx, window, made_file), "Made did not come back after the file closed");
}

/// The probability space with chats, files and the teacher's note, and no deadline or made thing.
fn empty_made_snapshot(now: i64) -> Snapshot {
	let mut snap = one_window_snapshot(now, 0, false, false);
	snap.deadlines = Read::Ready(Deadlines::default());
	if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(PROB)) {
		p.deadlines.clear();
		p.space_files.retain(|file| !file.written);
		p.made_mocks.clear();
		p.notes.clear();
	}
	snap
}

/// A plain chat counts as working in a space with no deadline, as a lesson does.
fn check_a_plain_chat_counts_as_work(now: i64) {
	check_and_capture(
		"space-no-deadline-plain-chat",
		(1440., 900.),
		None,
		move |_| {
			let mut snap = empty_made_snapshot(now);
			if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(PROB)) {
				p.note = None;
				p.lessons.clear();
			}
			if let Read::Ready(chats) = &mut snap.lessons {
				chats.push(LessonSummary { id: "chat_plain".into(), title: "A plain chat".into(), space_id: Some(PROB.into()), updated_at: iso(now - DAY_MS).into() });
			}
			snap
		},
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
		|cx, window, _| {
			assert!(shows(cx, window, "txt:progress:last-worked".into()), "a plain chat did not count as working in the space");
		},
		None,
	);
}

fn check_empty_made_space_and_actions(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let empty_made_snap = move || empty_made_snapshot(now);

	// 10. A space with chats and no deadline: its name, the teacher's note in place of when it was
	// last worked in, and Add a deadline.
	check_and_capture(
		"space-no-deadline",
		(1440., 900.),
		None,
		|_| empty_made_snap(),
		prob_place.clone(),
		|cx, window, _| {
			assert!(shows(cx, window, "cut:progress:space-name".into()), "the space's name must be the large words");
			assert!(shows(cx, window, "cut:progress:note".into()), "the teacher's note is missing");
			assert!(!shows(cx, window, "txt:progress:last-worked".into()), "the teacher's note must take the place of when it was last worked in");
			assert!(shows(cx, window, ctl("progress", "add-deadline")), "Add a deadline missing");
		},
		Some("ow-10-space-no-deadline-1440"),
	);
	// 10a. With no note, when it was last worked in.
	check_and_capture(
		"space-no-deadline-no-note",
		(1440., 900.),
		None,
		move |_| {
			let mut snap = empty_made_snap();
			if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(PROB)) {
				p.note = None;
			}
			snap
		},
		prob_place.clone(),
		|cx, window, _| {
			assert!(shows(cx, window, "txt:progress:last-worked".into()), "when it was last worked in is missing");
			assert!(!shows(cx, window, "cut:progress:note".into()), "a note showed with none written");
		},
		None,
	);

	// 10b. A space with files and no chats says so in its sheet, in Home's words.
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
				click_and_settle(cx, window, ctl("progress", "chats-and-files"));
				assert!(shows(cx, window, "txt:ow-files:empty-chats".into()), "the sheet of a space with no chat must say \"No chats yet.\"");
			},
			Some(shot),
		);
	}

	// Beside a chat of the space, Take a mock opens the mock format dialog and confirming starts a
	// space mock.
	let chat_place = Place::SavedLesson("chat_bayes".into());
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| empty_made_snap(), chat_place);
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("progress", "take-mock"));
		assert!(shows(&mut cx, window, reg("dialog:new-mock")), "Take a mock dialog did not open");
		click_and_settle(&mut cx, window, ctl("progress", "mock-start"));
		assert!(
			matches!(cx.update(|cx| frame.read(cx).place()), Place::Mock { ref space, .. } if space.as_ref() == PROB),
			"Confirming Take a mock did not open a space mock"
		);
	}
}
