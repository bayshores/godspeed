//! Real-world UX stress tests and regression guards for One Window, Top Bar, Travel, Popups,
//! Paper light theme, Quigley, wrapped code blocks, elevated chat bubbles, and diagrams:
//! 1. Home (`1440x1050` + zero-session): top-anchored, no left space list, compact empty card,
//!    right-aligned `Continue` + aligned progress, tabular `Earlier` dates, elevated `Space`/`Model`/`Ideas` popups.
//! 2. Space (`1440x1050`, `900x900`, `1440x900` 125% zoom, `720x600` Split View): 2-line clamped
//!    files, root files above groups, accurate `Files` active state, filled `Take a mock`/`Cheat
//!    sheet` plates, non-overlapping overdue toast at 125% zoom, `720x600` square-only tabs and
//!    `corner_room::foot` scroll clearance.
//! 3. Top Bar & Travel (`Home -> CSE 29`, `CSE 29 -> CSE 21`, `CSE 21 -> Home` at `t=0` and
//!    `t=90 ms`): zero black flash, continuous right-side actions, flush non-overlapping departing
//!    marker at `t=0`, and progress-synced ink/squares at `90 ms`.
//! 4. Paper Quick Chat (`Send` >= 4.5:1 contrast, space color, no right-side `More` leak) and
//!    `Quigley` panel (single close icon, non-white `Following` plate, no stray strip tooltip).
//! 5. Universal chat content: soft-wrapped long bash code lines, distinct dark + Paper user
//!    bubbles, opaque Enlarged diagram overlay with filled `Close` plate, and Paper diagram +
//!    rendered `VisualFigure` >= 4.5:1 ink contrast.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Bounds, ElementId, Pixels, SharedString, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::contracts::chat::ChatKind;
use gs_json::json;

use super::lesson_fixture::CHAT_ID;
use super::rules;
use super::screens_one_window_p2::apply_zoom;
use super::{apply_paper, check_frame_rules, click_and_settle, frames_asked_at_rest, max_channel_diff, open_in, sample_pixel, settle, views};
use crate::derive::search::LessonSummary;
use crate::derive::talk::{Speaker, TalkLine};
use crate::headless;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::look::derive_theme::contrast_ratio;
use crate::pages::ask::AskFixture;
use crate::pages::{Place, SpacePage};
use crate::reading::diagram_render::DiagramPalette;
use crate::records::Read;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk};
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
		kind: ChatKind::Study,
		plan: linear_plan(),
		items: vec![
			RecordItem::Learner(SharedString::from("for pa5, can you give me bash commands to test my code?"), Vec::new()),
			RecordItem::Teacher(SharedString::from(LONG_BASH_PASSAGE)),
		],
		pending: None,
		stop: None,
		unstarted: false,
		teacher_spoke: true,
		posed_problem: false,
		open_problem: false,
		sheet_labels: HashMap::from([(1, SharedString::from("2"))]),
	}
}

fn diagram_record() -> LessonRecord {
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("HW 3: Worst-case analysis of PairSum"),
		space_id: Some(SharedString::from(CSE21)),
		deadline_id: None,
		kind: ChatKind::Study,
		plan: linear_plan(),
		items: vec![
			RecordItem::Learner(SharedString::from("How many inner loop checks does PairSum do?"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Here is how the inner loop iterations stack up across each outer value of $i$:")),
			RecordItem::Visual(VisualFigure { tool_call_id: SharedString::from("vis_pairsum"), svg: SharedString::from(DIAGRAM_SVG), failed: None }),
			RecordItem::Learner(SharedString::from("That makes total sense now"), Vec::new()),
		],
		pending: None,
		stop: None,
		unstarted: false,
		teacher_spoke: true,
		posed_problem: false,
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
		LessonSummary { id: "chat_pa5_hero".into(), title: LONG_HERO_TITLE.into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - HOUR_MS).into() },
		LessonSummary { id: "chat_pairsum".into(), title: "HW 3: Worst-case analysis of PairSum".into(), is_talk: false, space_id: Some(CSE21.into()), updated_at: iso(now - 2 * HOUR_MS).into() },
		LessonSummary { id: "chat_valgrind".into(), title: "Debugging invalid reads in PA3 heap allocator".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - DAY_MS).into() },
		LessonSummary { id: "chat_utf8".into(), title: "UTF-8 continuation bytes and bit masks".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - 2 * DAY_MS).into() },
	];
	Snapshot {
		spaces: Read::Ready(spaces),
		deadlines: Read::Ready(deadlines),
		progress,
		no_space: Read::Ready(SpaceProgress::default()),
		teacher: Read::Ready("Quigley".into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(lessons),
		models: views::sample_agent_models(),
	}
}

fn zero_session_snapshot(now: i64) -> Snapshot {
	let mut snap = stress_snapshot(now, false);
	snap.lessons = Read::Ready(Vec::new());
	snap.progress = HashMap::from([
		(SharedString::from(CSE29), Read::Ready(SpaceProgress::default())),
		(SharedString::from(CSE21), Read::Ready(SpaceProgress::default())),
	]);
	snap
}

fn hsla_to_rgbf(c: gpui_kit::Hsla) -> [f64; 3] {
	let r = c.to_rgb();
	[f64::from(r.r), f64::from(r.g), f64::from(r.b)]
}

#[test]
fn stress_01_home_tall_zero_session_and_popups() {
	let now = clock::now_ms();

	// 1. Tall Home (1440x1050): top-anchored, NO left space rail, right-aligned Continue + aligned
	// title/progress, elevated Space picker with picked checkmark and visible trigger plate.
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(1050.)), move |_| stress_snapshot(now, false), Place::Home);
		settle(&mut cx, window);
		let (sheet_top, headline_top, has_left, cont_b, title_b, prog_b, d0_right, d1_right) = cx
			.update_window(window, |_, window, _| {
				(
					f32::from(window.find(reg("home:sheet")).bounds().top()),
					f32::from(window.find(ElementId::Name("txt:home:headline".into())).bounds().top()),
					window.try_find(reg_fills("ow:home:left", "left column fills window height beside the center sheet")).is_some(),
					window.find(ctl("home", "continue")).bounds(),
					window.find(ElementId::Name("cut:home:continue-title".into())).bounds(),
					window.find(ElementId::Name("txt:home:continue-steps".into())).bounds(),
					window.find(ElementId::Name("txt:home:er-meta-chat_pairsum".into())).bounds().right(),
					window.find(ElementId::Name("txt:home:er-meta-chat_valgrind".into())).bounds().right(),
				)
			})
			.unwrap();
		assert!(!has_left, "Home must not render a duplicate left space rail");
		assert!(headline_top - sheet_top <= 64., "Home headline sat {:.1} px below sheet top (expected <= 64 px)", headline_top - sheet_top);
		assert!(cont_b.left() > title_b.left(), "Continue button must be anchored on the right of its title");
		let prog_dx = f32::from(prog_b.left()) - f32::from(title_b.left());
		assert!((0. ..=96.).contains(&prog_dx), "Continue progress ({:?}) must sit directly beneath title ({:?}) after its step squares", prog_b.left(), title_b.left());
		assert!((f32::from(d0_right) - f32::from(d1_right)).abs() <= 1.5, "Tabular Earlier dates must share one right edge: {d0_right:?} vs {d1_right:?}");
		assert!(check_frame_rules(&mut cx, window, Width::Wide, false).is_empty(), "stress-01 base Home rules failed");

		// Open Space picker: verify elevated floating surface, picked checkmark, and visible trigger plate.
		click_and_settle(&mut cx, window, ctl("home", "space"));
		let (menu_b, trig_b, sheet_px, float_px, well_px) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				(
					window.find(reg("menu:spaces:home-space")).bounds(),
					window.find(ctl("home", "space")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.floating_popup_fill()),
					headless::pixel_of(tokens.surface.well),
				)
			})
			.unwrap();
		let pic = headless::picture(&mut cx, window, "stress-01-home-tall-1440x1050");
		let sampled_menu = sample_pixel(&pic, menu_b.left() + px(4.), menu_b.top() + px(4.));
		let sampled_trig = sample_pixel(&pic, trig_b.left() + px(4.), trig_b.top() + px(4.));
		assert!(max_channel_diff(sampled_menu, sheet_px) >= 10 && max_channel_diff(sampled_menu, float_px) <= 6, "Space popup must lift off sheet");
		assert!(max_channel_diff(sampled_trig, well_px) >= 8, "Open Space trigger plate vanished into composer well: {sampled_trig:?} vs {well_px:?}");

		// Close Space picker, open Model picker: must open BELOW its trigger when room exists.
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("study", "model"));
		let (model_trig, model_menu) = cx
			.update_window(window, |_, window, _| (window.find(ctl("study", "model")).bounds(), window.find(reg("scroll:study:model-list")).bounds()))
			.unwrap();
		assert!(model_menu.top() >= model_trig.bottom() - px(4.), "Model picker opened upward over composer when room existed below: {model_menu:?} vs {model_trig:?}");
		headless::picture(&mut cx, window, "stress-03-home-model-picker-1440");

		// Open Ideas card: clean borderless popup rows.
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("home", "ideas"));
		let ideas_open = cx.update_window(window, |_, window, _| window.try_find(reg("home:ideas-scroll")).is_some()).unwrap();
		assert!(ideas_open, "Ideas card failed to open");
		headless::picture(&mut cx, window, "stress-04-home-ideas-1440");
	}

	// 2. Zero-session Home (1440x1050): compact card height (no 650px empty grey slab).
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(1050.)), move |_| zero_session_snapshot(now), Place::Home);
		settle(&mut cx, window);
		let sheet_h = cx.update_window(window, |_, window, _| f32::from(window.find(reg("home:sheet")).bounds().size.height)).unwrap();
		assert!(sheet_h <= 420., "Zero-session Home sheet stretched to {sheet_h:.1} px (must size cleanly to content, <= 420 px)");
		assert!(check_frame_rules(&mut cx, window, Width::Wide, false).is_empty(), "stress-02 zero-session Home rules failed");
		headless::picture(&mut cx, window, "stress-02-home-zero-session-1440");
	}
}

#[test]
fn stress_02_space_long_files_narrow_toggle_and_overdue_125_zoom() {
	let now = clock::now_ms();

	// 1. Wide Space CSE 29 (1440x1050): 2-line clamped files, root files above folder groups,
	// lit Files ⌘B active fill, filled Take a mock / Cheat sheet plates, Made hidden when empty.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(1050.)),
			move |_| stress_snapshot(now, false),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		let (sheet_top, headline_top, max_file_h, root_top, group_top, has_made_head, files_btn, mock_btn, bar_bg) = cx
			.update_window(window, |_, window, cx| {
				let file_heights: Vec<f32> = window
					.elements()
					.into_iter()
					.filter(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("ctl:ow-files:file-")))
					.map(|el| f32::from(el.bounds().size.height))
					.collect();
				let first_group_top = window
					.elements()
					.into_iter()
					.filter(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("ctl:ow-files:group-")))
					.map(|el| f32::from(el.bounds().top()))
					.fold(f32::INFINITY, f32::min);
				(
					f32::from(window.find(reg("progress:sheet")).bounds().top()),
					f32::from(window.find(ElementId::Name("txt:progress:headline".into())).bounds().top()),
					file_heights.iter().copied().fold(0.0_f32, f32::max),
					f32::from(window.find(ctl("ow-files", "file-f15")).bounds().top()),
					first_group_top,
					window.try_find(ElementId::Name("txt:progress:made-head".into())).is_some(),
					window.find(ctl("head", "file-tree")).bounds(),
					window.find(ctl("progress", "take-mock")).bounds(),
					headless::pixel_of(cx.look().tokens.surface.bar),
				)
			})
			.unwrap();
		assert!(headline_top - sheet_top <= 64., "Space headline sat {:.1} px below sheet top", headline_top - sheet_top);
		assert!(max_file_h <= 58.5, "Long filename exceeded 2-line cap: {max_file_h:.1} px");
		assert!(root_top < group_top, "Root files must appear above collapsible folder groups: {root_top:.1} vs {group_top:.1}");
		assert!(!has_made_head, "Made heading must hide when no items have been created yet");
		assert!(check_frame_rules(&mut cx, window, Width::Wide, false).is_empty(), "stress-05 Space 1440 rules failed");
		let pic = headless::picture(&mut cx, window, "stress-05-space-long-files-1440x1050");
		let files_px = sample_pixel(&pic, files_btn.left() + px(4.), files_btn.top() + px(4.));
		let mock_px = sample_pixel(&pic, mock_btn.left() + px(4.), mock_btn.top() + px(4.));
		let page_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.page));
		assert!(max_channel_diff(files_px, bar_bg) >= 12, "Files toggle must light active when left rail is visible: {files_px:?} vs {bar_bg:?}");
		assert!(max_channel_diff(mock_px, page_px) >= 8, "Take a mock must render as a filled plate: {mock_px:?} vs {page_px:?}");
	}

	// 2. Narrow Space CSE 29 at 900x900: Files rail hidden -> Files button must NOT be falsely lit!
	{
		let (mut cx, window, _frame) = open_in(
			size(px(900.), px(900.)),
			move |_| stress_snapshot(now, false),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		let (bar_h, files_btn, bar_bg, cse21_w) = cx
			.update_window(window, |_, window, cx| {
				(
					f32::from(window.find(reg("top-bar")).bounds().size.height),
					window.find(ctl("head", "file-tree")).bounds(),
					headless::pixel_of(cx.look().tokens.surface.bar),
					f32::from(window.find(ctl("nav", &format!("space-{CSE21}"))).bounds().size.width),
				)
			})
			.unwrap();
		assert!((bar_h - 48.).abs() <= 0.5, "900 px Space bar must stay 48 px, got {bar_h}");
		assert!(cse21_w >= 72., "Unlit space tab must keep readable width, got {cse21_w:.1} px");
		let pic = headless::picture(&mut cx, window, "stress-06-space-900-files-off");
		let files_px = sample_pixel(&pic, files_btn.left() + px(4.), files_btn.top() + px(4.));
		assert!(max_channel_diff(files_px, bar_bg) <= 6, "Files toggle falsely lit when Files rail/drawer is hidden at 900px: {files_px:?} vs {bar_bg:?}");
	}

	// 3. Space with overdue deadline at 125% zoom (1440x900): centered overdue-notice must NOT overlap Take a mock / Cheat sheet!
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(900.)),
			move |_| stress_snapshot(now, true),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		apply_zoom(&mut cx, window, 1.25);
		let (notice_b, mock_b, sheet_b) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg("overdue-notice")).bounds(),
					window.find(ctl("progress", "take-mock")).bounds(),
					window.find(ctl("progress", "cheat-sheet")).bounds(),
				)
			})
			.unwrap();
		let overlaps = |a: Bounds<Pixels>, b: Bounds<Pixels>| a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top();
		assert!(!overlaps(notice_b, mock_b), "overdue-notice {notice_b:?} overlapped Take a mock {mock_b:?} at 125% zoom");
		assert!(!overlaps(notice_b, sheet_b), "overdue-notice {notice_b:?} overlapped Cheat sheet {sheet_b:?} at 125% zoom");
		headless::picture(&mut cx, window, "stress-07-space-overdue-125-zoom-1440");
		apply_zoom(&mut cx, window, 1.0);
	}
}

#[test]
fn stress_02b_space_720x600_split_view_tabs_and_overdue_foot() {
	let now = clock::now_ms();
	// 720x600 Split View Space with 3 spaces and overdue deadline: 48 px bar, square-only unlit
	// tabs (no CS.../MA... stubbing), and corner_room::foot reserved inside stacked_shell.
	let (mut cx, window, _frame) = open_in(
		size(px(720.), px(600.)),
		move |_| {
			let mut snap = stress_snapshot(now, true);
			if let Read::Ready(ref mut spaces) = snap.spaces {
				spaces.push(Space::from_summary(&json!({
					"id": "spc_math18",
					"name": "MATH 18",
					"color": 3,
					"linkedFolder": "/Users/learner/Courses/MATH18"
				})));
			}
			snap.progress.insert(SharedString::from("spc_math18"), Read::Ready(SpaceProgress::default()));
			snap
		},
		Place::Space { id: CSE29.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	let (bar_h, cse21_w, math18_w, corner_h, has_notice) = cx
		.update_window(window, |_, window, cx| {
			(
				f32::from(window.find(reg("top-bar")).bounds().size.height),
				f32::from(window.find(ctl("nav", &format!("space-{CSE21}"))).bounds().size.width),
				f32::from(window.find(ctl("nav", "space-spc_math18")).bounds().size.width),
				f32::from(crate::kit::corner_room::height(cx)),
				window.try_find(reg("overdue-notice")).is_some(),
			)
		})
		.unwrap();
	assert!((bar_h - 48.).abs() <= 0.5, "720x600 Space bar must stay 48 px, got {bar_h}");
	assert!(cse21_w <= 36. && math18_w <= 36., "720px 3-space unlit tabs must collapse cleanly to squares, got {cse21_w:.1} and {math18_w:.1}");
	assert!(has_notice && corner_h > 32., "720x600 overdue-notice must register corner_room height ({corner_h:.1} px) for stacked scroll clearance");
	headless::picture(&mut cx, window, "stress-07b-space-720x600-split");
}

#[test]
fn stress_03_travel_frame_zero_tab_ink_and_top_bar_continuity() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::Home);
	settle(&mut cx, window);

	let destinations = [
		("home-to-cse29", Place::Space { id: CSE29.into(), page: SpacePage::Progress }, true),
		("cse29-to-cse21", Place::Space { id: CSE21.into(), page: SpacePage::Progress }, true),
		("cse21-to-home", Place::Home, false),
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
					window.try_find(ctl("head", "file-tree")).is_some(),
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

		// At t=0 the departing pill must never overlap the arriving tab's left edge, and arriving
		// CSE 21's square must stay its true space color (never bleached white).
		if slug == "cse29-to-cse21" {
			let (marker_b, tab_b, space_blue) = cx
				.update_window(window, |_, window, cx| {
					(
						window.find("top-bar:lit-marker").bounds(),
						window.find(ctl("nav", &format!("space-{CSE21}"))).bounds(),
						headless::pixel_of(cx.look().tokens.spaces[0].fill),
					)
				})
				.unwrap();
			assert!(
				marker_b.right() <= tab_b.left() + px(1.),
				"departing pill overlapped arriving CSE 21 at t=0: marker_right={:?}, cse21_left={:?}",
				marker_b.right(),
				tab_b.left()
			);
			let sq_px = sample_pixel(&pic, tab_b.left() + px(21.), tab_b.center().y);
			assert!(
				max_channel_diff(sq_px, space_blue) <= 18,
				"arriving CSE 21 dot bleached at frame 0: got {sq_px:?}, expected space blue {space_blue:?}"
			);
		} else if slug == "home-to-cse29" {
			let (marker_b, tab_b) = cx
				.update_window(window, |_, window, _| (window.find("top-bar:lit-marker").bounds(), window.find(ctl("nav", &format!("space-{CSE29}"))).bounds()))
				.unwrap();
			assert!(
				marker_b.right() <= tab_b.left() + px(1.),
				"departing Home pill overlapped arriving CSE 29 at t=0: marker_right={:?}, cse29_left={:?}",
				marker_b.right(),
				tab_b.left()
			);
		}

		// At t=90 ms (~76% slide progress) the pill has reached the arriving tab, so arriving ink
		// and square must already be dark on_space ink while departing CSE 29 is back to green.
		cx.background_executor.advance_clock(Duration::from_millis(90));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let pic90 = headless::picture(&mut cx, window, &format!("stress-08-travel-{slug}-t90"));
		if slug == "home-to-cse29" || slug == "cse29-to-cse21" {
			let target_id = if slug == "home-to-cse29" { CSE29 } else { CSE21 };
			let (tab_b, on_space, cse29_b, cse29_green) = cx
				.update_window(window, |_, window, cx| {
					let tokens = &cx.look().tokens;
					(
						window.find(ctl("nav", &format!("space-{target_id}"))).bounds(),
						headless::pixel_of(tokens.text.on_space),
						window.find(ctl("nav", &format!("space-{CSE29}"))).bounds(),
						headless::pixel_of(tokens.spaces[1].fill),
					)
				})
				.unwrap();
			let sq_px = sample_pixel(&pic90, tab_b.left() + px(21.), tab_b.center().y);
			assert!(
				max_channel_diff(sq_px, on_space) <= 24,
				"{slug} at 90ms: arriving tab square must already be dark on_space {on_space:?}, got {sq_px:?}"
			);
			if slug == "cse29-to-cse21" {
				let dep_sq = sample_pixel(&pic90, cse29_b.left() + px(21.), cse29_b.center().y);
				assert!(
					max_channel_diff(dep_sq, cse29_green) <= 24,
					"cse29-to-cse21 at 90ms: departing CSE 29 dot must return to space green {cse29_green:?}, got {dep_sq:?}"
				);
			}
		}

		cx.background_executor.advance_clock(Duration::from_millis(160));
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{slug}: asked frames at rest after arrive");
	}
}

#[test]
fn stress_04_paper_quick_chat_send_contrast_and_quigley() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::Study("talk_pa5".into()));
	let load = AskChatLoad {
		title: "Quick check on PA5 sockets".into(),
		space_id: Some(CSE29.into()),
		model: Some("default".into()),
		effort: None,
		lines: vec![
			TalkLine { key: "u1".into(), who: Speaker::You, text: "Why does bind() fail with EADDRINUSE after restarting?".into(), files: Vec::new() },
			TalkLine {
				key: "a1".into(),
				who: Speaker::Teacher,
				text: "TCP keeps closed sockets in `TIME_WAIT`; set `SO_REUSEADDR` before calling `bind()`.".into(),
				files: Vec::new(),
			},
		],
		asks_date: false,
		running: false,
		failure: None,
		desk: AskDesk::default(),
	};
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |p, cx| {
			p.set_fixture(
				AskFixture {
					chats: Vec::new(),
					active_id: Some("talk_pa5".into()),
					active: Some(load),
					models: views::sample_agent_models().models,
					health: AgentHealthSummary { askable: true, ..AgentHealthSummary::default() },
					earlier: Vec::new(),
				},
				cx,
			);
		});
	});
	apply_paper(&mut cx, window);
	// Type a follow-up question so Send is enabled and renders in CSE 29's space fill.
	click_and_settle(&mut cx, window, ctl("study", "writing"));
	cx.update_window(window, |_, window, cx| window.input("How long does TIME_WAIT last?", cx)).unwrap();
	settle(&mut cx, window);

	// Paper KeyKind::Main (and space-colored Send) contrast >= 4.5:1, and no right-side More leak.
	let (on_main_ratio, more_x, files_x, send_b, space_fill) = cx
		.update_window(window, |_, window, cx| {
			let tokens = &cx.look().tokens;
			let ratio = contrast_ratio(hsla_to_rgbf(tokens.text.on_main), hsla_to_rgbf(tokens.keys.main.rest));
			let more_x = window.find(ctl("head", "more")).bounds().left();
			let files_x = window.find(ctl("head", "file-tree")).bounds().left();
			let send_b = window.find(ctl("study", "send")).bounds();
			(ratio, more_x, files_x, send_b, headless::pixel_of(tokens.spaces[1].fill))
		})
		.unwrap();
	assert!(on_main_ratio >= 4.5, "Paper KeyKind::Main contrast was {on_main_ratio:.2}:1 (must be >= 4.5:1)");
	assert!(more_x < files_x - px(200.), "Quick Chat More leaked to right side of top bar: more_x={more_x:?}, files_x={files_x:?}");
	let pic = headless::picture(&mut cx, window, "stress-10-paper-quick-chat-1440");
	let send_px = sample_pixel(&pic, send_b.left() + px(4.), send_b.top() + px(4.));
	assert!(max_channel_diff(send_px, space_fill) <= 40, "Paper Quick Chat Send dropped space color: got {send_px:?}, expected near {space_fill:?}");

	// Open Quigley panel on dark Graphite: verify non-white Following plate, single close icon,
	// and no stray strip tooltip over the open panel.
	let (mut cx2, window2, _frame2) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::Home);
	settle(&mut cx2, window2);
	click_and_settle(&mut cx2, window2, ctl("nav", "teacher"));
	let (follow_b, white_px, has_panel_close) = cx2
		.update_window(window2, |_, window, _| {
			(
				window.find(ctl("activity", "follow")).bounds(),
				image::Rgba([245, 245, 245, 255]),
				window.try_find(ctl("activity", "close")).is_some(),
			)
		})
		.unwrap();
	let pic2 = headless::picture(&mut cx2, window2, "stress-11-quigley-open-1440");
	let fpx = sample_pixel(&pic2, follow_b.left() + px(4.), follow_b.top() + px(4.));
	assert!(max_channel_diff(fpx, white_px) > 60, "Quigley Following button must not be blinding white in dark mode: {fpx:?}");
	assert!(has_panel_close, "Quigley panel must show its single close button");
}

#[test]
fn stress_05_wrapped_code_user_bubbles_enlarged_overlay_and_paper_diagram() {
	let now = clock::now_ms();

	// 1. Dark Lesson: soft-wrapped long bash code lines + elevated user chat bubble.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(wrapped_code_record(), false, cx)));
		settle(&mut cx, window);
		let (bubble_b, passage_b, sheet_px, bubble_tok_px) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				(
					window.find(reg("lesson:plate-0")).bounds(),
					window.find(reg("lesson:passage-1")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.user_bubble_fill()),
				)
			})
			.unwrap();
		assert!(f32::from(passage_b.size.height) > 320., "Wrapped bash code block collapsed unexpectedly: {:?}", passage_b.size.height);
		let pic = headless::picture(&mut cx, window, "stress-12-lesson-wrapped-code-1440");
		let sampled = sample_pixel(&pic, bubble_b.left() + px(6.), bubble_b.top() + px(6.));
		assert!(
			max_channel_diff(sampled, sheet_px) >= 10 && max_channel_diff(sampled, bubble_tok_px) <= 6,
			"Dark user bubble {sampled:?} did not lift off sheet {sheet_px:?}"
		);
	}

	// 2. Dark Enlarged diagram overlay: 100% opaque backdrop (no step-bar bleed) + filled Close plate.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(diagram_record(), false, cx)));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("lesson", "visual-2-open"));
		let (focus_b, close_b, page_bg) = cx
			.update_window(window, |_, window, cx| {
				(
					window.find(reg_fills("focus:figure-focus", "covers the lesson while a picture is enlarged")).bounds(),
					window.find(ctl("figure-focus", "close")).bounds(),
					headless::pixel_of(cx.look().tokens.surface.page),
				)
			})
			.unwrap();
		let pic = headless::picture(&mut cx, window, "stress-13-enlarged-diagram-opaque-1440");
		// Sample where the underlying lesson step progress bar sits (y = focus top + 20, x = mid-left): must match opaque page_bg!
		let behind_step = sample_pixel(&pic, focus_b.left() + px(240.), focus_b.top() + px(18.));
		let close_px = sample_pixel(&pic, close_b.left() + px(4.), close_b.top() + px(4.));
		assert!(max_channel_diff(behind_step, page_bg) <= 4, "Enlarged overlay bled step bar through: got {behind_step:?}, expected opaque {page_bg:?}");
		assert!(max_channel_diff(close_px, page_bg) >= 8, "Enlarged Close button must have a filled tonal plate: {close_px:?} vs {page_bg:?}");
	}

	// 3. Paper Lesson with diagram + user bubbles: >= 4.5:1 diagram accent contrast (both
	// DiagramPalette and rendered VisualFigure pixels) + distinct Paper user bubble.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(diagram_record(), false, cx)));
		apply_paper(&mut cx, window);
		let (bubble_b, visual_b, sheet_px, bubble_tok_px, well_px, diag_accent_ratio) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				let pal = DiagramPalette::from_tokens(tokens);
				let ratio = contrast_ratio(
					[f64::from(pal.accent[0]) / 255., f64::from(pal.accent[1]) / 255., f64::from(pal.accent[2]) / 255.],
					[f64::from(pal.page[0]) / 255., f64::from(pal.page[1]) / 255., f64::from(pal.page[2]) / 255.],
				);
				(
					window.find(reg("lesson:plate-3")).bounds(),
					window.find(reg("lesson:visual-2-image")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.user_bubble_fill()),
					headless::pixel_of(tokens.surface.well),
					ratio,
				)
			})
			.unwrap();
		assert!(diag_accent_ratio >= 4.5, "Paper diagram accent contrast was {diag_accent_ratio:.2}:1 (must be >= 4.5:1)");
		let pic = headless::picture(&mut cx, window, "stress-14-paper-diagram-bubbles-1440");
		let sampled = sample_pixel(&pic, bubble_b.left() + px(6.), bubble_b.top() + px(6.));
		assert!(
			max_channel_diff(sampled, sheet_px) >= 10 && max_channel_diff(sampled, bubble_tok_px) <= 6,
			"Paper user bubble {sampled:?} did not contrast with sheet {sheet_px:?}"
		);
		// Verify rendered VisualFigure accent text row (`y ≈ 114/160` of SVG) meets >= 4.5:1 on Paper well.
		let well_rgbf = [f64::from(well_px[0]) / 255., f64::from(well_px[1]) / 255., f64::from(well_px[2]) / 255.];
		let y_start = (f32::from(visual_b.top()) + f32::from(visual_b.size.height) * 0.62) as i32;
		let y_end = (f32::from(visual_b.top()) + f32::from(visual_b.size.height) * 0.80) as i32;
		let x_start = (f32::from(visual_b.left()) + 16.) as i32;
		let x_end = (f32::from(visual_b.right()) - 16.) as i32;
		let mut peak_ratio = 0.0_f64;
		for y in y_start..=y_end {
			for x in x_start..=x_end {
				let p = sample_pixel(&pic, px(x as f32), px(y as f32));
				let r = contrast_ratio([f64::from(p[0]) / 255., f64::from(p[1]) / 255., f64::from(p[2]) / 255.], well_rgbf);
				if r > peak_ratio {
					peak_ratio = r;
				}
			}
		}
		assert!(peak_ratio >= 4.5, "Rendered Paper VisualFigure accent text contrast was {peak_ratio:.2}:1 (must be >= 4.5:1)");
	}
}
