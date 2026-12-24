//! Stress checks on crowded real-world screens, in the glass look:
//! 1. A space page at `1440x1050` passes the frame rules, and its Model picker opens without
//!    covering its key.
//! 2. A space at `1440x1050`, `900x900`, `1440x900` at 125% zoom and `720x600`: a long file name
//!    stays one row high, root files sit above folder groups, the sidebar's key is never lit and
//!    stays on the bar above the sidebar while it is out, Take a mock is a filled tile, the overdue notice does not cover Take a
//!    mock, and at `720x600` the bar stays 48 px, unlit tabs fold to their squares
//!    and the notice reserves its corner room.
//! 3. Travel between a chat in no space, CSE 29 and CSE 21 at frame 0 and at 90 ms: no blank frame, the bar's
//!    right-side actions stay, the departing marker never covers the arriving tab, the squares keep
//!    their space colors, and nothing asks for frames at rest.
//! 4. A plain chat at `1440`: its More key sits in the sheet head, not the top bar; the teacher's
//!    sheet shows Follow on a row that is not near-white.
//! 5. A lesson: a long bash code block wraps, the learner's bubble lifts off the sheet, and the
//!    enlarged diagram covers the lesson (nothing shows through) with its close key on a glass tile.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Bounds, Pixels, SharedString, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::contracts::chat::ChatKind;
use gs_json::json;

use super::lesson_fixture::CHAT_ID;
use super::rules;
use super::screens_one_window_p2::apply_zoom;
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, max_channel_diff, open_in, sample_pixel, settle, views};
use crate::derive::lesson_layout::SheetLabel;
use crate::derive::search::LessonSummary;
use crate::kit::one_window::chats_rail::CHAT_ROW;
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::feed::Snapshot;
use crate::records::files::parse_space_file;
use crate::records::lesson::{LessonPlan, LessonRecord, PlanStep};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::VisualFigure;
use crate::records::progress::{SpaceProgress, SpaceProgressExtras};
use crate::records::spaces::Space;
use crate::sound::SoundSettings;

const CSE29: &str = "spc_cse29";
const CSE21: &str = "spc_cse21";

const DIAGRAM_SVG: &str = r#"<svg width="420" height="160" viewBox="0 0 420 160" xmlns="http://www.w3.org/2000/svg"><title>PairSum search space</title><text x="20" y="42" font-size="14" fill="var(--ink)">i = 0: check j = 1, 2, ..., n-1  (n-1 pairs)</text><text x="20" y="76" font-size="14" fill="var(--ink)">i = 1: check j = 2, ..., n-1     (n-2 pairs)</text><text x="20" y="114" font-size="14" fill="var(--accent)">Total = (n-1) + (n-2) + ... + 1 = n(n-1)/2</text></svg>"#;

const LONG_BASH_PASSAGE: &str = r#"Here is an end-to-end bash test harness for `pa5` with long unbreakable curl URLs and status assertions:

```bash
#!/usr/bin/env bash
set -euo pipefail
PORT=8089
# 1. Empty state returns 200 OK
STATUS=$(curl -s -o /tmp/r1.txt -w "%{http_code}" "http://127.0.0.1:${PORT}/chats?user=sean&token=abcdefghijklmnopqrstuvwxyz0123456789")
[[ "$STATUS" == "200" ]] && echo "PASS: GET /chats empty" || echo "FAIL: GET /chats got $STATUS (expected 200 OK)"
# 2. Post a basic message with URL-encoded spaces and punctuation
STATUS=$(curl -s -o /tmp/r2.txt -w "%{http_code}" "http://127.0.0.1:${PORT}/post?user=sean&message=hello%20world%21&verify=true")
[[ "$STATUS" == "200" ]] && echo "PASS: POST basic message" || echo "FAIL: POST basic got $STATUS (expected 200 OK)"
echo "All PA5 smoke tests passed!"
```

Notice how every long `curl` command soft-wraps inside the code well while keeping line numbers aligned."#;

const LONG_HERO_TITLE: &str = "for pa5, can you give me bash commands to test my code and check every edge case in my HTTP server";

fn linear_plan() -> LessonPlan {
	let titles = ["Build and start the server", "Query encoding and HTTP status checks", "Edge cases", "Valgrind", "Concurrency", "Checklist"];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep { id: SharedString::from(format!("step_{i}")), title: SharedString::from(title), jump: None, visited: i < 1 })
		.collect();
	LessonPlan { steps, done: 1, current: Some(1), links: vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)] }
}

fn wrapped_code_record() -> LessonRecord {
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("for pa5, can you give me bash commands to test my code"),
		space_id: Some(SharedString::from(CSE29)),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: false,
		plan: linear_plan(),
		items: vec![
			RecordItem::Learner(SharedString::from("for pa5, can you give me bash commands to test my code?"), Vec::new()),
			RecordItem::Teacher(SharedString::from(LONG_BASH_PASSAGE)),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::from([(1, SheetLabel::step(2, "Query encoding and HTTP status checks".into()))]),
	}
}

fn diagram_record() -> LessonRecord {
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("HW 3: Worst-case analysis of PairSum"),
		space_id: Some(SharedString::from(CSE21)),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: false,
		plan: linear_plan(),
		items: vec![
			RecordItem::Learner(SharedString::from("How many inner loop checks does PairSum do?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Here is how the inner loop iterations stack up across each outer value of $i$:")),
			RecordItem::Visual(VisualFigure { tool_call_id: SharedString::from("vis_pairsum"), svg: SharedString::from(DIAGRAM_SVG), failed: None }),
			RecordItem::Learner(SharedString::from("That makes total sense now"), Vec::new()),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	}
}

fn stress_cse29_progress(now: i64) -> SpaceProgress {
	let file_names = [
		("f01", "CSE29 - PA1 Resubmission (cse29.site, saved 2025-11-06).pdf", "assignment", true),
		("f02", "CSE29 - PA2 Binary Representation and UTF-8 Decoder Specification (Fall 2025).pdf", "assignment", false),
		("f03", "CSE29 - PA3 Memory Allocator Starter Notes and Grading Rubric (rev 3).pdf", "assignment", false),
		("f04", "CSE29 - PA4 Shell Pipeline and Signal Handling Walkthrough (cse29.site).pdf", "assignment", false),
		("f05", "CSE29 - PA5 HTTP Chat Server Specification and curl Test Cases (saved 2025-12-01).pdf", "assignment", true),
		("f06", "Lecture 01 - Introduction to C, Pointers, Stack Frames, and Memory Layout.pdf", "lecture", false),
		("f07", "Lecture 02 - Bitwise Operators, Endianness, and Two's Complement Arithmetic.pdf", "lecture", false),
		("f08", "Lecture 03 - Heap Allocation, malloc, free, Valgrind, and AddressSanitizer.pdf", "lecture", false),
		("f09", "Lecture 04 - Function Pointers, Struct Packing, and Undefined Behavior.pdf", "lecture", false),
		("f10", "Lecture 05 - Processes, fork, exec, waitpid, and File Descriptors.pdf", "lecture", false),
		("f11", "Lecture 06 - Sockets, HTTP Requests, URL Decoding, and Concurrency Basics.pdf", "lecture", false),
		("f12", "Week 04 Discussion Worksheet - Debugging Segmentation Faults with gdb.pdf", "notes", false),
		("f13", "Week 07 Discussion Worksheet - Valgrind Invalid Reads and Double Frees.pdf", "notes", false),
		("f14", "Midterm Practice Exam Solutions and Annotated Memory Diagrams (Fall 2025).pdf", "other", false),
		("f15", "CSE29 Course Syllabus, Late Policy, and Lab Checkoff Schedule (Fall 2025).pdf", "other", false),
	];
	let cse29_files: Vec<_> = file_names
		.iter()
		.map(|(id, name, kind, is_new)| {
			parse_space_file(&json!({
				"id": id,
				"name": name,
				"relPath": name,
				"kind": kind,
				"origin": "folder",
				"status": "ready",
				"foundByScan": is_new,
				"addedAt": iso(now - if *is_new { HOUR_MS } else { 8 * DAY_MS }),
			}))
		})
		.collect();
	let cse29_payload = json!({
		"overall": { "counts": { "strong": 8, "shaky": 3, "weak": 2, "untested": 5 } },
		"files": [{}, {}, {}, {}, {}],
		"lessons": [
			{
				"chatId": "chat_pa5_hero",
				"title": LONG_HERO_TITLE,
				"kind": "study",
				"updatedAt": iso(now - HOUR_MS),
				"unfinished": true,
				"step": { "done": 0, "total": 6 },
				"answers": []
			},
			{
				"chatId": "chat_valgrind",
				"title": "Debugging invalid reads in PA3 heap allocator",
				"kind": "study",
				"updatedAt": iso(now - DAY_MS),
				"answers": [{ "answeredAt": iso(now - DAY_MS), "outcome": "right" }, { "answeredAt": iso(now - DAY_MS), "outcome": "hinted" }]
			},
			{
				"chatId": "chat_utf8",
				"title": "UTF-8 continuation bytes and bit masks",
				"kind": "study",
				"updatedAt": iso(now - 2 * DAY_MS),
				"answers": [{ "answeredAt": iso(now - 2 * DAY_MS), "outcome": "right" }, { "answeredAt": iso(now - 2 * DAY_MS), "outcome": "right" }]
			},
			{
				"chatId": "chat_fork",
				"title": "Pipelines with fork, dup2, and waitpid",
				"kind": "study",
				"updatedAt": iso(now - 3 * DAY_MS),
				"answers": [{ "answeredAt": iso(now - 3 * DAY_MS), "outcome": "right" }]
			}
		]
	});
	let cse29_record = json!({
		"note": {
			"text": "URL decoding and socket cleanup in PA5 are ready for a focused test run.",
			"at": iso(now - HOUR_MS)
		}
	});
	SpaceProgress::from_payload(&cse29_payload).with_record(
		Some(&cse29_record),
		None,
		SpaceProgressExtras { space_files: cse29_files, ..Default::default() },
	)
}

fn stress_snapshot(now: i64, with_overdue: bool) -> Snapshot {
	let cse29_progress = stress_cse29_progress(now);
	let cse21_payload = json!({
		"overall": { "counts": { "strong": 10, "shaky": 2, "weak": 1, "untested": 2 } },
		"files": [{}],
		"lessons": [
			{
				"chatId": "chat_pairsum",
				"title": "HW 3: Worst-case analysis of PairSum",
				"kind": "study",
				"updatedAt": iso(now - 2 * HOUR_MS),
				"answers": [{ "answeredAt": iso(now - 2 * HOUR_MS), "outcome": "right" }]
			},
			{
				"chatId": "chat_ind",
				"title": "Strong induction on recurrences",
				"kind": "study",
				"updatedAt": iso(now - 4 * DAY_MS),
				"answers": [{ "answeredAt": iso(now - 4 * DAY_MS), "outcome": "right" }]
			}
		]
	});
	let cse21_progress = SpaceProgress::from_payload(&cse21_payload).with_record(
		None,
		None,
		SpaceProgressExtras {
			space_files: vec![parse_space_file(&json!({
				"id": "f21_1",
				"name": "HW3 - Asymptotics and Loop Invariants.pdf",
				"relPath": "HW3.pdf",
				"kind": "assignment",
				"origin": "folder",
				"status": "ready",
				"addedAt": iso(now - 5 * DAY_MS),
			}))],
			..Default::default()
		},
	);
	let spaces: Vec<Space> = [
		json!({ "id": CSE29, "name": "CSE 29", "color": 2, "linkedFolder": "/Users/learner/Courses/CSE29" }),
		json!({ "id": CSE21, "name": "CSE 21", "color": 1, "linkedFolder": "/Users/learner/Courses/CSE21" }),
	]
	.iter()
	.map(Space::from_summary)
	.collect();
	let mut progress = HashMap::new();
	progress.insert(SharedString::from(CSE29), Read::Ready(cse29_progress));
	progress.insert(SharedString::from(CSE21), Read::Ready(cse21_progress));
	let deadlines = if with_overdue {
		Deadlines {
			open: vec![Deadline::from_record(&json!({
				"id": "dl_pa4_late",
				"spaceId": CSE29,
				"spaceName": "CSE 29",
				"name": "PA4 Resubmission",
				"kind": "homework",
				"date": gs_core::spaces::today_note::local_day(now - 2 * DAY_MS),
			}))],
			..Default::default()
		}
	} else {
		Deadlines::default()
	};
	let lessons = vec![
		LessonSummary { id: "chat_pa5_hero".into(), title: LONG_HERO_TITLE.into(), space_id: Some(CSE29.into()), updated_at: iso(now - HOUR_MS).into(), folder: None },
		LessonSummary { id: "chat_pairsum".into(), title: "HW 3: Worst-case analysis of PairSum".into(), space_id: Some(CSE21.into()), updated_at: iso(now - 2 * HOUR_MS).into(), folder: None },
		LessonSummary { id: "chat_valgrind".into(), title: "Debugging invalid reads in PA3 heap allocator".into(), space_id: Some(CSE29.into()), updated_at: iso(now - DAY_MS).into(), folder: None },
		LessonSummary { id: "chat_utf8".into(), title: "UTF-8 continuation bytes and bit masks".into(), space_id: Some(CSE29.into()), updated_at: iso(now - 2 * DAY_MS).into(), folder: None },
		LessonSummary { id: "chat_loose".into(), title: "How should I split my week between two exams and a project?".into(), space_id: None, updated_at: iso(now - 3 * DAY_MS).into(), folder: None },
	];
	Snapshot {
		spaces: Read::Ready(spaces),
		deadlines: Read::Ready(deadlines),
		progress,
		teacher: Read::Ready("Quigley".into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(lessons),
		models: views::sample_agent_models(),
	}
}

/// The picture's pixel 3 points left of `bounds`, level with its middle: what the window shows
/// beside a part, the fog under it being no one color.
fn beside(picture: &headless::Picture, bounds: gpui_kit::Bounds<gpui_kit::Pixels>) -> image::Rgba<u8> {
	sample_pixel(picture, bounds.left() - px(3.), bounds.center().y)
}

/// The sidebar's toggle, with the sidebar closed, is drawn as the bar's other unlit tiles (here
/// Menu): each lifts the fog beside it by as much, the open tab being the bar's one lit thing. The
/// two stand at the bar's two ends, on fog of another tone.
fn assert_toggle_unlit(picture: &headless::Picture, (toggle, menu): (Bounds<Pixels>, Bounds<Pixels>)) {
	let lift = |key: Bounds<Pixels>| {
		let (on, fog) = (sample_pixel(picture, key.left() + px(4.), key.center().y), beside(picture, key));
		[0, 1, 2].map(|channel| i16::from(on.0[channel]) - i16::from(fog.0[channel]))
	};
	let (toggle_lift, menu_lift) = (lift(toggle), lift(menu));
	assert!(toggle_lift.iter().zip(menu_lift).all(|(a, b)| (a - b).abs() <= 8), "the sidebar's toggle is lit: it lifts the fog by {toggle_lift:?}, Menu by {menu_lift:?}");
}

/// With the sidebar out, its toggle stays on the bar, above the sidebar.
fn assert_toggle_above(toggle: Bounds<Pixels>, sidebar: Bounds<Pixels>) {
	assert!(toggle.bottom() <= sidebar.top() && toggle.left() >= sidebar.left(), "the sidebar's toggle {toggle:?} is not on the bar above the sidebar {sidebar:?}");
}

#[test]
fn stress_01_a_tall_space_page_and_its_model_picker() {
	let now = clock::now_ms();
	// A tall space page (1440x1050) passes the frame rules, and its Model picker opens without
	// covering its key.
	let (mut cx, window, _frame) = open_in(size(px(1440.), px(1050.)), move |_| stress_snapshot(now, false), Place::Space { id: CSE29.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "stress-01 tall space page rules failed:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "stress-01-space-tall-1440x1050");

	click_and_settle(&mut cx, window, ctl("study", "model"));
	let (model_trig, model_menu) = cx
		.update_window(window, |_, window, _| (window.find(ctl("study", "model")).bounds(), window.find(reg("scroll:study:model-list")).bounds()))
		.unwrap();
	assert!(model_menu.top() >= model_trig.bottom() - px(4.) || model_menu.bottom() <= model_trig.top() + px(4.), "Model picker covered its trigger: {model_menu:?} vs {model_trig:?}");
	headless::save_picture(&mut cx, window, "stress-03-space-model-picker-1440");
}

#[test]
fn stress_02_space_long_files_narrow_toggle_and_overdue_125_zoom() {
	let now = clock::now_ms();

	// 1. Wide Space CSE 29 (1440x1050) with its sidebar open beside the page: one-row files, root
	// files above folder groups, and the sidebar's key unlit on the bar above the sidebar.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(1050.)),
			move |_| stress_snapshot(now, false),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		super::show_sidebar(&mut cx, window);
		let (max_file_h, root_top, group_top, files_btn) = cx
			.update_window(window, |_, window, _| {
				let file_heights: Vec<f32> = window
					.elements()
					.into_iter()
					.filter(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("ctl:sidebar:file-")))
					.map(|el| f32::from(el.bounds().size.height))
					.collect();
				let first_group_top = window
					.elements()
					.into_iter()
					.filter(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("ctl:sidebar:group-")))
					.map(|el| f32::from(el.bounds().top()))
					.fold(f32::INFINITY, f32::min);
				(
					file_heights.iter().copied().fold(0.0_f32, f32::max),
					f32::from(window.find(ctl("sidebar", "file-f15")).bounds().top()),
					first_group_top,
					(window.find(ctl("head", "sidebar")).bounds(), super::reach::region_bounds(window, "reg:sidebar").expect("the sidebar is drawn")),
				)
			})
			.unwrap();
		assert!(max_file_h <= CHAT_ROW + 0.5, "a long file name made its row {max_file_h:.1} high, more than one row");
		assert!(root_top < group_top, "Root files must appear above collapsible folder groups: {root_top:.1} vs {group_top:.1}");
		assert!(check_frame_rules(&mut cx, window, Width::Wide).is_empty(), "stress-05 Space 1440 rules failed");
		headless::save_picture(&mut cx, window, "stress-05-space-long-files-1440x1050");
		assert_toggle_above(files_btn.0, files_btn.1);
	}

	// 2. Narrow Space CSE 29 at 900x900: the sidebar closed -> Files button must NOT be falsely lit!
	{
		let (mut cx, window, _frame) = open_in(
			size(px(900.), px(900.)),
			move |_| stress_snapshot(now, false),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		let (bar_h, files_btn, cse21_w) = cx
			.update_window(window, |_, window, _| {
				(
					f32::from(window.find(reg("top-bar")).bounds().size.height),
					(window.find(ctl("head", "sidebar")).bounds(), window.find(ctl("nav", "app")).bounds()),
					f32::from(window.find(ctl("nav", &format!("space-{CSE21}"))).bounds().size.width),
				)
			})
			.unwrap();
		assert!((bar_h - 48.).abs() <= 0.5, "900 px Space bar must stay 48 px, got {bar_h}");
		assert!(cse21_w >= 72., "Unlit space tab must keep readable width, got {cse21_w:.1} px");
		let pic = headless::picture(&mut cx, window, "stress-06-space-900-files-off");
		assert_toggle_unlit(&pic, files_btn);
		// Opened by its keys, the sidebar lies over the page under its toggle, which holds still.
		cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(&mut cx, window);
		headless::save_picture(&mut cx, window, "stress-06b-space-900-sidebar-over");
		let (toggle, sidebar) = cx.update_window(window, |_, window, _| (window.find(ctl("head", "sidebar")).bounds(), super::reach::region_bounds(window, "reg:sidebar").expect("the sidebar is drawn"))).unwrap();
		assert_toggle_above(toggle, sidebar);
		assert_eq!(toggle, files_btn.0, "the sidebar's toggle moved as the sidebar came");
		// Esc closes the sidebar, and the toggle is still beside the window's buttons.
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		let shut = headless::picture(&mut cx, window, "stress-06c-space-sidebar-shut-900");
		let back = cx.update_window(window, |_, window, _| window.find(ctl("head", "sidebar")).bounds()).unwrap();
		assert_eq!(back, files_btn.0, "the sidebar's toggle did not come back to its place");
		assert_toggle_unlit(&shut, files_btn);
	}

	// 3. Space with overdue deadline at 125% zoom (1440x900): the overdue notice in the corner must
	// NOT cover the space's panel.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(900.)),
			move |_| stress_snapshot(now, true),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		apply_zoom(&mut cx, window, 1.25);
		// The overdue card, as it rests, whole or as its title.
		let (notice_b, panel_b) = cx.update_window(window, |_, window, _| (window.find(reg("corner-card")).bounds(), window.find(reg("progress:panel")).bounds())).unwrap();
		let overlaps = |a: Bounds<Pixels>, b: Bounds<Pixels>| a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top();
		assert!(!overlaps(notice_b, panel_b), "overdue-notice {notice_b:?} covered the space's panel {panel_b:?} at 125% zoom");
		headless::save_picture(&mut cx, window, "stress-07-space-overdue-125-zoom-1440");
		apply_zoom(&mut cx, window, 1.0);
	}
}

#[test]
fn stress_02b_space_720x600_split_view_tabs_and_overdue_foot() {
	let now = clock::now_ms();
	// 720x600 Split View Space with 5 spaces and overdue deadline: 48 px bar, the tabs that do not
	// fit folded into "N more" with the open one shown, and corner_room::foot reserved inside
	// stacked_shell.
	let (mut cx, window, _frame) = open_in(
		size(px(720.), px(600.)),
		move |_| {
			let mut snap = stress_snapshot(now, true);
			for (id, name) in [("spc_math18", "MATH 18"), ("spc_math20", "MATH 20C"), ("spc_phys2", "PHYS 2A")] {
				if let Read::Ready(ref mut spaces) = snap.spaces {
					spaces.push(Space::from_summary(&json!({ "id": id, "name": name, "color": 3, "linkedFolder": format!("/Users/learner/Courses/{id}") })));
				}
				snap.progress.insert(SharedString::from(id), Read::Ready(SpaceProgress::default()));
			}
			snap
		},
		Place::Space { id: CSE29.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	let (bar_h, open_shown, more_shown, corner_h, has_notice) = cx
		.update_window(window, |_, window, cx| {
			(
				f32::from(window.find(reg("top-bar")).bounds().size.height),
				window.try_find(ctl("nav", &format!("space-{CSE29}"))).is_some(),
				window.try_find(ctl("nav", "more-spaces")).is_some(),
				f32::from(crate::kit::corner_room::height(cx)),
				window.try_find(reg("corner-card")).is_some(),
			)
		})
		.unwrap();
	assert!((bar_h - 48.).abs() <= 0.5, "720x600 Space bar must stay 48 px, got {bar_h}");
	assert!(open_shown && more_shown, "720px with 5 spaces must show the open tab and fold the rest into N more");
	assert!(has_notice && corner_h > 32., "720x600 overdue-notice must register corner_room height ({corner_h:.1} px) for stacked scroll clearance");
	headless::save_picture(&mut cx, window, "stress-07b-space-720x600-split");
}

#[test]
fn stress_03_travel_frame_zero_tab_ink_and_top_bar_continuity() {
	let now = clock::now_ms();
	// A chat in no space sits first in the row, before every space, and shares one page with the
	// spaces' pages, so each move here is a short slide.
	let loose = Place::SavedLesson("chat_loose".into());
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), loose.clone());
	let record = LessonRecord {
		id: SharedString::from("chat_loose"),
		title: SharedString::from("How should I split my week between two exams and a project?"),
		space_id: None,
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: false,
		must_answer_first: false,
		plan: LessonPlan::default(),
		items: vec![
			RecordItem::Learner(SharedString::from("How should I split my week between two exams and a project?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Put the nearer exam first each morning, and the project in the afternoons.")),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	};
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		page.update(cx, |p, cx| p.apply_record(record, false, cx));
	});
	settle(&mut cx, window);

	let destinations = [
		("loose-chat-to-cse29", Place::Space { id: CSE29.into(), page: SpacePage::Progress }, true),
		("cse29-to-cse21", Place::Space { id: CSE21.into(), page: SpacePage::Progress }, true),
		("cse21-to-loose-chat", loose, false),
	];

	for (slug, target, expect_space_actions) in destinations {
		cx.update(|cx| frame.update(cx, |f, cx| f.go(target, cx)));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let (page_b, travel_b, page_bg, has_files, has_graph) = cx
			.update_window(window, |_, window, cx| {
				let page = window.elements().into_iter().find(|el| el.path().last().is_some_and(|id| rules::is_region(id, "reg:page"))).expect("reg:page missing").bounds();
				let travel = window.find("travel-in").bounds();
				(
					page,
					travel,
					headless::pixel_of(cx.look().tokens.surface.page),
					window.try_find(ctl("head", "sidebar")).is_some(),
					window.try_find(ctl("head", "space-graph")).is_some(),
				)
			})
			.unwrap();
		let dx = (f32::from(travel_b.left()) - f32::from(page_b.left())).abs();
		let dy = (f32::from(travel_b.top()) - f32::from(page_b.top())).abs();
		assert!(dx <= 32. && dy <= 32., "{slug}: frame 0 shifted off-screen by ({dx:.1}, {dy:.1}) px");
		if expect_space_actions {
			assert!(has_files && has_graph, "{slug}: right-side top-bar actions disappeared at frame 0");
		}
		let pic = headless::picture(&mut cx, window, &format!("stress-08-travel-{slug}-t0"));
		let visible_px = headless::differing(&pic, page_b, page_bg, 6);
		assert!(visible_px > 40_000, "{slug}: frame 0 flashed blank black ({visible_px} pixels)");

		// The lit glass's glide frame by frame is checked in `screens_tab_row`.
		cx.background_executor.advance_clock(Duration::from_millis(250));
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{slug}: asked frames at rest after arrive");
	}
}

#[test]
fn stress_04_quick_chat_more_in_sheet_and_quigley() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson("talk_pa5".into()));
	let record = LessonRecord {
		id: SharedString::from("talk_pa5"),
		title: SharedString::from("Quick check on PA5 sockets"),
		space_id: Some(SharedString::from(CSE29)),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: false,
		must_answer_first: false,
		plan: LessonPlan::default(),
		items: vec![
			RecordItem::Learner(SharedString::from("Why does bind() fail with EADDRINUSE after restarting?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("TCP keeps closed sockets in `TIME_WAIT`; set `SO_REUSEADDR` before calling `bind()`.")),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	};
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		page.update(cx, |p, cx| p.apply_record(record, false, cx));
	});
	// Type a follow-up question so Ask is enabled.
	click_and_settle(&mut cx, window, ctl("lesson", "writing"));
	cx.update_window(window, |_, window, cx| window.input("How long does TIME_WAIT last?", cx)).unwrap();
	settle(&mut cx, window);

	// Wide More sits in the sheet header (not the top bar).
	let (more_b, bar_b) = cx.update_window(window, |_, window, _| (window.find(ctl("head", "more")).bounds(), window.find(reg("top-bar")).bounds())).unwrap();
	assert!(more_b.top() >= bar_b.bottom(), "Wide chat More leaked into top bar: more={more_b:?}, bar={bar_b:?}");
	headless::save_picture(&mut cx, window, "stress-10-quick-chat-1440");

	// Open the teacher's sheet: Follow's row is not near-white.
	let (mut cx2, window2, _frame2) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::Space { id: CSE29.into(), page: SpacePage::Progress });
	settle(&mut cx2, window2);
	click_and_settle(&mut cx2, window2, ctl("nav", "teacher"));
	let follow_b = cx2.update_window(window2, |_, window, _| window.find(ctl("teacher", "follow")).bounds()).unwrap();
	let pic2 = headless::picture(&mut cx2, window2, "stress-11-quigley-open-1440");
	let fpx = sample_pixel(&pic2, follow_b.left() + px(4.), follow_b.top() + px(4.));
	assert!(max_channel_diff(fpx, image::Rgba([245, 245, 245, 255])) > 60, "Follow's row in the teacher's sheet must not be blinding white: {fpx:?}");
}

#[test]
fn stress_05_wrapped_code_user_bubbles_and_enlarged_overlay() {
	let now = clock::now_ms();

	// 1. Dark Lesson: soft-wrapped long bash code lines + elevated user chat bubble.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(wrapped_code_record(), false, cx)));
		settle(&mut cx, window);
		// Scroll the user bubble into sight, since the taller wrapped bash block leaves it above the fold.
		super::reach::scroll_to(&mut cx, window, &reg("lesson:plate-0"));
		settle(&mut cx, window);
		let (bubble_b, passage_b) = cx.update_window(window, |_, window, _| (window.find(reg("lesson:plate-0")).bounds(), window.find(reg("lesson:passage-1")).bounds())).unwrap();
		assert!(f32::from(passage_b.size.height) > 320., "Wrapped bash code block collapsed unexpectedly: {:?}", passage_b.size.height);
		let pic = headless::picture(&mut cx, window, "stress-12-lesson-wrapped-code-1440");
		let sampled = sample_pixel(&pic, bubble_b.left() + px(6.), bubble_b.center().y);
		let sheet_px = beside(&pic, bubble_b);
		assert!(max_channel_diff(sampled, sheet_px) >= 8, "User bubble {sampled:?} did not lift off the sheet {sheet_px:?}");
	}

	// 2. Enlarged diagram overlay: covers the lesson with the window's own background (no step-bar bleed) + glass Close tile.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(diagram_record(), false, cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("lesson", "visual-2-open"));
		let (focus_b, close_b) = cx
			.update_window(window, |_, window, _| {
				(window.find(reg_fills("focus:figure-focus", "covers the lesson while a picture is enlarged")).bounds(), window.find(ctl("figure-focus", "close")).bounds())
			})
			.unwrap();
		let pic = headless::picture(&mut cx, window, "stress-13-enlarged-diagram-opaque-1440");
		// Sample where the underlying lesson step progress bar sits (y = focus top + 20, x = mid-left): it must match the
		// overlay's own background a little below it, since nothing beneath shows through.
		let behind_step = sample_pixel(&pic, focus_b.left() + px(240.), focus_b.top() + px(18.));
		let overlay_bg = sample_pixel(&pic, focus_b.left() + px(240.), focus_b.top() + px(26.));
		let close_px = sample_pixel(&pic, close_b.left() + px(4.), close_b.top() + px(4.));
		assert!(max_channel_diff(behind_step, overlay_bg) <= 6, "Enlarged overlay bled step bar through: got {behind_step:?}, expected {overlay_bg:?}");
		assert!(max_channel_diff(close_px, beside(&pic, close_b)) >= 8, "Enlarged Close button must have a glass tile: {close_px:?}");
	}
}
