//! Real-world messy UX stress tests and hard regression assertions captured from live usage:
//! 1. Long 60-line bash test script + multi-line code quiz (`stress-01` at 1440px, `stress-02` at 900px)
//! 2. Open `PairSum` pseudocode problem + diagram + 4 chat turns with user bubbles (`stress-03`, `stress-04`)
//! 3. Tall `1440x1050` Home with open floating space dropdown (`stress-05`) and empty-deadline CSE 29
//!    with 15 long filenames (`stress-06`)
//! 4. Paper light theme lesson with open problem + user bubbles + quiz (`stress-07`)
//! 5. Zero blank-black flash on `Home -> Space -> Home` tab switches (`solo_arrive` at frame 0)

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, Pixels, SharedString, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::contracts::chat::ChatKind;
use gs_json::json;

use super::lesson_fixture::CHAT_ID;
use super::rules::{self, Found};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, views};
use crate::derive::search::LessonSummary;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::files::parse_space_file;
use crate::records::lesson::{LessonPlan, LessonRecord, PlanStep};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_questions::build_pending_question;
use crate::records::lesson_sheets::{OpenProblem, VisualFigure};
use crate::records::progress::{SpaceProgress, SpaceProgressExtras};
use crate::records::spaces::Space;
use crate::sound::SoundSettings;

const CSE29: &str = "spc_cse29";
const CSE21: &str = "spc_cse21";

const DIAGRAM_SVG: &str = r#"<svg width="420" height="190" viewBox="0 0 420 190" xmlns="http://www.w3.org/2000/svg"><title>PairSum search space</title><rect x="24" y="26" width="372" height="132" rx="6" fill="var(--paper)" stroke="var(--soft)" stroke-width="1.5"/><text x="42" y="56" font-size="14" fill="var(--ink)">i = 0: check j = 1, 2, ..., n-1  (n-1 pairs)</text><text x="42" y="88" font-size="14" fill="var(--ink)">i = 1: check j = 2, ..., n-1     (n-2 pairs)</text><text x="42" y="120" font-size="14" fill="var(--accent)">Total = (n-1) + (n-2) + ... + 1 = n(n-1)/2</text></svg>"#;

const LONG_BASH_PASSAGE: &str = r#"Here is a complete end-to-end bash test harness for `pa5` that starts your HTTP server on a local port, sends edge-case requests, verifies HTTP status codes, checks concurrency, and cleans up the background process automatically.

Run it from the root of your repository after `make clean && make`:

```bash
#!/usr/bin/env bash
set -euo pipefail

PORT=8089
BIN="./chat-server"
LOG="/tmp/pa5-server-test.log"

if [[ ! -x "$BIN" ]]; then
  echo "ERROR: $BIN not found. Run make first." >&2
  exit 1
fi

"$BIN" "$PORT" >"$LOG" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true' EXIT

# Wait up to 3 seconds for the listening socket to come up
for _ in $(seq 1 30); do
  if curl -sf "http://127.0.0.1:${PORT}/chats" >/dev/null 2>&1; then
    break
  fi
  sleep 0.1
done

pass() { printf "PASS: %s\n" "$1"; }
fail() { printf "FAIL: %s\n" "$1" >&2; exit 1; }

# 1. Empty state returns 200 OK
STATUS=$(curl -s -o /tmp/r1.txt -w "%{http_code}" "http://127.0.0.1:${PORT}/chats")
[[ "$STATUS" == "200" ]] && pass "GET /chats empty" || fail "GET /chats got $STATUS"

# 2. Post a basic message with URL-encoded spaces and punctuation
STATUS=$(curl -s -o /tmp/r2.txt -w "%{http_code}" \
  "http://127.0.0.1:${PORT}/post?user=sean&message=hello%20world%21")
[[ "$STATUS" == "200" ]] && pass "POST basic message" || fail "POST basic got $STATUS"

# 3. Verify response body contains both user and decoded message
grep -q "sean" /tmp/r2.txt && grep -q "hello world!" /tmp/r2.txt \
  && pass "Decoded message persisted" || fail "Missing expected chat text"

# 4. Reject missing query parameter cleanly with 400
STATUS=$(curl -s -o /dev/null -w "%{http_code}" \
  "http://127.0.0.1:${PORT}/post?user=sean")
[[ "$STATUS" == "400" ]] && pass "Missing message -> 400" || fail "Expected 400, got $STATUS"

# 5. Add a reaction to message #1
STATUS=$(curl -s -o /tmp/r5.txt -w "%{http_code}" \
  "http://127.0.0.1:${PORT}/react?user=alex&message=thumbsup&id=1")
[[ "$STATUS" == "200" ]] && pass "Reaction added" || fail "React got $STATUS"

# 6. Check unknown route returns 404 without crashing server
STATUS=$(curl -s -o /dev/null -w "%{http_code}" \
  "http://127.0.0.1:${PORT}/does-not-exist")
[[ "$STATUS" == "404" ]] && pass "Unknown route -> 404" || fail "Expected 404, got $STATUS"

# 7. Reset clears all chats and reactions
STATUS=$(curl -s -o /dev/null -w "%{http_code}" \
  "http://127.0.0.1:${PORT}/reset")
[[ "$STATUS" == "200" ]] && pass "Reset succeeded" || fail "Reset got $STATUS"

echo "All PA5 smoke tests passed!"
```

Notice how `trap ... EXIT` guarantees the background server dies even if test #4 fails partway through, so port `8089` is never left occupied between reruns."#;

fn linear_plan() -> LessonPlan {
	let titles = [
		"Build and start the server",
		"Query encoding and HTTP status checks",
		"Edge cases and malformed headers",
		"Memory leaks with valgrind",
		"Concurrent client stress test",
		"Final submission checklist",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("step_{i}")),
			title: SharedString::from(title),
			jump: None,
			visited: i < 1,
		})
		.collect();
	let links = vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)];
	LessonPlan { steps, done: 1, current: Some(1), links }
}

fn long_quiz_record() -> LessonRecord {
	let quiz = build_pending_question(
		"q_bash_curl",
		None,
		"quiz",
		&json!({
			"question": "Before running the script, what happens if your server does not decode `%20` and you run:\n\n```bash\ncurl -s \"http://127.0.0.1:8089/post?user=sean&message=hello%20world%21\"\n```\n\nWhich line of the test script catches that bug first?",
			"options": [
				{ "label": "Test #2 fails because curl returns HTTP 400 when %20 is unescaped" },
				{ "label": "Test #3 fails on grep -q \"hello world!\" because the body still holds hello%20world%21" }
			],
			"correctAnswer": "Test #3 fails on grep -q \"hello world!\" because the body still holds hello%20world%21"
		}),
	);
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
		pending: Some(quiz),
		stop: None,
		unstarted: false,
		teacher_spoke: true,
		posed_problem: false,
		open_problem: false,
		sheet_labels: HashMap::from([(1, SharedString::from("2"))]),
	}
}

fn pairsum_problem() -> OpenProblem {
	OpenProblem {
		tool_call_id: SharedString::from("p_pairsum"),
		number: Some(SharedString::from("2")),
		statement: SharedString::from(
			"Consider the following algorithm `PairSum(A, target)` on an unsorted array $A[0..n-1]$ of $n$ integers:\n\n```text\nprocedure PairSum(A, n, target):\n    for i = 0 to n - 2:\n        for j = i + 1 to n - 1:\n            if A[i] + A[j] == target:\n                return (i, j)\n    return None\n```\n\n(a) Count the exact worst-case number of additions `A[i] + A[j]` performed as a function of $n$, and simplify it to a closed form.\n\n(b) Prove that the worst-case running time is $\\Theta(n^2)$ by finding explicit constants $c_1, c_2 > 0$ and $n_0$."
		),
		part: Some(SharedString::from("a")),
		piece: None,
		choices: None,
		figure: None,
		sent_after_open: true,
	}
}

fn pairsum_plan() -> LessonPlan {
	let titles = [
		"Read the PairSum loops",
		"Count inner loop additions",
		"Simplify the arithmetic sum",
		"Prove upper and lower bounds",
		"Check edge cases and summary",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("ps_{i}")),
			title: SharedString::from(title),
			jump: None,
			visited: i < 1,
		})
		.collect();
	let links = vec![(0, 1), (1, 2), (2, 3), (3, 4)];
	LessonPlan { steps, done: 1, current: Some(1), links }
}

fn open_problem_record(with_quiz: bool) -> LessonRecord {
	let pending = with_quiz.then(|| {
		build_pending_question(
			"q_pairsum_check",
			None,
			"quiz",
			&json!({
				"question": "When $n = 6$ and no pair sums to `target`, how many additions does `PairSum` perform?",
				"options": [
					{ "label": "12" },
					{ "label": "15" },
					{ "label": "30" },
					{ "label": "36" }
				],
				"correctAnswer": "15"
			}),
		)
	});
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("HW 3: Worst-case analysis of PairSum"),
		space_id: Some(SharedString::from(CSE21)),
		deadline_id: None,
		kind: ChatKind::Study,
		plan: pairsum_plan(),
		items: vec![
			RecordItem::Teacher(SharedString::from("Let's walk through `PairSum` together. In the worst case, no pair adds up to `target`, so both loops run to completion.")),
			RecordItem::Learner(SharedString::from("hello what model are you"), Vec::new()),
			RecordItem::Teacher(SharedString::from("I'm Quigley, your tutor for CSE 21. Here is how the inner loop iterations stack up across each outer value of $i$:")),
			RecordItem::Visual(VisualFigure { tool_call_id: SharedString::from("vis_pairsum"), svg: SharedString::from(DIAGRAM_SVG), failed: None }),
			RecordItem::Learner(SharedString::from("how about now"), Vec::new()),
			RecordItem::Teacher(SharedString::from("Still here! Look at the diagram: for $i = 0$ there are $n-1$ checks, for $i = 1$ there are $n-2$, all the way down to $1$ check when $i = n-2$. What is that sum?")),
		],
		pending,
		stop: None,
		unstarted: false,
		teacher_spoke: true,
		posed_problem: true,
		open_problem: true,
		sheet_labels: HashMap::new(),
	}
}

const LONG_HERO_TITLE: &str = "for pa5, can you give me bash commands to test my code and check every edge case in my HTTP server";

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
		("f14", "Midterm Practice Exam Solutions and Annotated Memory Diagrams (Fall 2025).pdf", "notes", false),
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
			},
			{
				"chatId": "chat_gdb",
				"title": "Inspecting stack frames in gdb",
				"kind": "study",
				"updatedAt": iso(now - 5 * DAY_MS),
				"answers": [{ "answeredAt": iso(now - 5 * DAY_MS), "outcome": "wrong" }, { "answeredAt": iso(now - 5 * DAY_MS), "outcome": "right" }]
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

fn stress_snapshot(now: i64) -> Snapshot {
	let cse29_progress = stress_cse29_progress(now);

	let cse21_payload = json!({
		"overall": { "counts": { "strong": 10, "shaky": 2, "weak": 1, "untested": 2 } },
		"files": [{}, {}],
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
			},
			{
				"chatId": "chat_trees",
				"title": "Counting labeled trees and bijections",
				"kind": "study",
				"updatedAt": iso(now - 6 * DAY_MS),
				"answers": [{ "answeredAt": iso(now - 6 * DAY_MS), "outcome": "right" }]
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
		json!({ "id": CSE21, "name": "CSE 21", "color": 0, "linkedFolder": "/Users/learner/Courses/CSE21" }),
	]
	.iter()
	.map(Space::from_summary)
	.collect();

	let mut progress = HashMap::new();
	progress.insert(SharedString::from(CSE29), Read::Ready(cse29_progress));
	progress.insert(SharedString::from(CSE21), Read::Ready(cse21_progress));

	let lessons = vec![
		LessonSummary { id: "chat_pa5_hero".into(), title: LONG_HERO_TITLE.into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - HOUR_MS).into() },
		LessonSummary { id: "chat_pairsum".into(), title: "HW 3: Worst-case analysis of PairSum".into(), is_talk: false, space_id: Some(CSE21.into()), updated_at: iso(now - 2 * HOUR_MS).into() },
		LessonSummary { id: "chat_valgrind".into(), title: "Debugging invalid reads in PA3 heap allocator".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - DAY_MS).into() },
		LessonSummary { id: "chat_utf8".into(), title: "UTF-8 continuation bytes and bit masks".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - 2 * DAY_MS).into() },
		LessonSummary { id: "chat_fork".into(), title: "Pipelines with fork, dup2, and waitpid".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - 3 * DAY_MS).into() },
		LessonSummary { id: "chat_ind".into(), title: "Strong induction on recurrences".into(), is_talk: false, space_id: Some(CSE21.into()), updated_at: iso(now - 4 * DAY_MS).into() },
		LessonSummary { id: "chat_gdb".into(), title: "Inspecting stack frames in gdb".into(), is_talk: false, space_id: Some(CSE29.into()), updated_at: iso(now - 5 * DAY_MS).into() },
		LessonSummary { id: "chat_trees".into(), title: "Counting labeled trees and bijections".into(), is_talk: false, space_id: Some(CSE21.into()), updated_at: iso(now - 6 * DAY_MS).into() },
	];

	Snapshot {
		spaces: Read::Ready(spaces),
		deadlines: Read::Ready(Deadlines::default()),
		progress,
		no_space: Read::Ready(SpaceProgress::default()),
		teacher: Read::Ready("Quigley".into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(lessons),
		models: views::sample_agent_models(),
	}
}

fn sample_pixel(picture: &Picture, x: Pixels, y: Pixels) -> image::Rgba<u8> {
	let px_x = (f32::from(x) * picture.scale).round().clamp(0., (picture.image.width().saturating_sub(1)) as f32) as u32;
	let px_y = (f32::from(y) * picture.scale).round().clamp(0., (picture.image.height().saturating_sub(1)) as f32) as u32;
	*picture.image.get_pixel(px_x, px_y)
}

fn max_rgb_diff(a: image::Rgba<u8>, b: image::Rgba<u8>) -> u8 {
	a.0.iter().zip(b.0).take(3).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
}

fn apply_paper(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update(|cx| {
		crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx);
	});
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.render_frame(cx);
	})
	.unwrap();
	settle(cx, window);
}

#[test]
fn stress_01_and_02_long_bash_script_with_multiline_code_quiz() {
	let now = clock::now_ms();

	// 1. Wide (1440x900): reading pane (left) and Your Turn pane (right) sit side by side at full height >= 600 px.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(long_quiz_record(), false, cx)));
		settle(&mut cx, window);
		let (sheet_b, turn_b, scroll_b) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
					window.find(reg_fills("lesson:turn-sheet", "reaches the lesson sheet's foot beside it")).bounds(),
					window.find(reg("scroll:lesson:column")).bounds(),
				)
			})
			.unwrap();
		assert!(sheet_b.right() <= turn_b.left() + px(1.), "wide quiz must lay reading sheet left of turn sheet: {sheet_b:?} vs {turn_b:?}");
		assert!(f32::from(sheet_b.size.height) >= 600., "left reading sheet too short at 1440: {:?}", sheet_b.size.height);
		assert!(f32::from(turn_b.size.height) >= 600., "right turn sheet too short at 1440: {:?}", turn_b.size.height);
		assert!(f32::from(scroll_b.size.height) >= 600., "left reading scroll viewport too short at 1440: {:?}", scroll_b.size.height);
		let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(breaches.is_empty(), "stress-01 breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "stress-01 asked frames at rest");
		headless::picture(&mut cx, window, "stress-01-lesson-long-quiz-1440");
	}

	// 2. Narrow (900x900): stacked reading viewport keeps >= 42% of sheet height (never crushed to 3 lines).
	{
		let (mut cx, window, frame) = open_in(size(px(900.), px(900.)), move |_| stress_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(long_quiz_record(), false, cx)));
		settle(&mut cx, window);
		let (sheet_b, scroll_b, has_turn_sheet) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
					window.find(reg("scroll:lesson:column")).bounds(),
					window.try_find(reg_fills("lesson:turn-sheet", "reaches the lesson sheet's foot beside it")).is_some(),
				)
			})
			.unwrap();
		assert!(!has_turn_sheet, "900 px lesson must stack into one column");
		let share = f32::from(scroll_b.size.height) / f32::from(sheet_b.size.height);
		assert!(
			share >= 0.42,
			"900 px stacked reading viewport was crushed to {:.1}% ({:?} / {:?}); must be >= 42%",
			share * 100.,
			scroll_b.size.height,
			sheet_b.size.height
		);
		let breaches = check_frame_rules(&mut cx, window, Width::Medium, false);
		assert!(breaches.is_empty(), "stress-02 breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "stress-02 asked frames at rest");
		headless::picture(&mut cx, window, "stress-02-lesson-long-quiz-900");
	}
}

#[test]
fn stress_03_04_and_07_open_pairsum_problem_user_bubbles_dark_and_paper() {
	let now = clock::now_ms();

	// 3. Wide dark (1440x900): full-height Problem card on LEFT + full-height Conversation on RIGHT + distinct user bubbles.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.apply_record(open_problem_record(false), false, cx);
				p.set_fixture_open_problem(Some(pairsum_problem()), cx);
			});
		});
		settle(&mut cx, window);
		let (card_b, sheet_b, has_strip, bubble_b, sheet_px, bubble_tok_px) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				assert_ne!(tokens.user_bubble_fill(), tokens.surface.sheet, "dark user bubble fill must differ from surface.sheet");
				(
					window.find(reg_fills("lesson:problem-card", "reaches the lesson sheet's foot beside it")).bounds(),
					window.find(reg_fills("lesson:sheet", "reaches the room's foot, where its writing row sits")).bounds(),
					window.try_find(reg("lesson:problem-strip")).is_some(),
					window.find(reg("lesson:plate-4")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.user_bubble_fill()),
				)
			})
			.unwrap();
		assert!(!has_strip, "1440 px open problem must render full side card, not truncated strip");
		assert!(card_b.right() <= sheet_b.left() + px(1.), "problem card must sit left of conversation sheet: {card_b:?} vs {sheet_b:?}");
		assert!(f32::from(card_b.size.height) >= 600. && f32::from(sheet_b.size.height) >= 600., "side-by-side sheets too short: {card_b:?}, {sheet_b:?}");
		let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(breaches.is_empty(), "stress-03 breaches:\n{}", breaches.join("\n"));
		let pic = headless::picture(&mut cx, window, "stress-03-lesson-open-problem-1440");
		let sampled = sample_pixel(&pic, bubble_b.left() + px(6.), bubble_b.top() + px(6.));
		assert!(
			max_rgb_diff(sampled, sheet_px) >= 10 && max_rgb_diff(sampled, bubble_tok_px) <= 6,
			"dark user bubble pixel {sampled:?} did not visibly lift off sheet {sheet_px:?} (expected {bubble_tok_px:?})"
		);
	}

	// 4. Narrow dark (900x900): stacked problem strip + conversation keeps >= 42% chat viewport height.
	{
		let (mut cx, window, frame) = open_in(size(px(900.), px(900.)), move |_| stress_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.apply_record(open_problem_record(false), false, cx);
				p.set_fixture_open_problem(Some(pairsum_problem()), cx);
			});
		});
		settle(&mut cx, window);
		let (col_b, scroll_b, has_strip) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg_fills("lesson:column", "stacks the problem strip over the lesson sheet down to the page's foot")).bounds(),
					window.find(reg("scroll:lesson:column")).bounds(),
					window.try_find(reg("lesson:problem-strip")).is_some(),
				)
			})
			.unwrap();
		assert!(has_strip, "900 px open problem must render stacked strip");
		let share = f32::from(scroll_b.size.height) / f32::from(col_b.size.height);
		assert!(
			share >= 0.42,
			"900 px open-problem chat viewport was crushed to {:.1}% ({:?} / {:?}); must be >= 42%",
			share * 100.,
			scroll_b.size.height,
			col_b.size.height
		);
		let breaches = check_frame_rules(&mut cx, window, Width::Medium, false);
		assert!(breaches.is_empty(), "stress-04 breaches:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "stress-04-lesson-open-problem-900");
	}

	// 7. Paper light (1440x900): open PairSum problem + user bubbles + waiting quiz with distinct bubbles.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.set_fixture_open_problem(Some(pairsum_problem()), cx);
				p.apply_record(open_problem_record(true), false, cx);
			});
		});
		apply_paper(&mut cx, window);
		let (bubble_b, sheet_px, bubble_tok_px) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				assert!(tokens.is_light, "stress-07 must run on Paper light theme");
				assert_ne!(tokens.user_bubble_fill(), tokens.surface.sheet, "Paper user bubble fill must differ from surface.sheet");
				(
					window.find(reg("lesson:plate-4")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.user_bubble_fill()),
				)
			})
			.unwrap();
		let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(breaches.is_empty(), "stress-07 Paper breaches:\n{}", breaches.join("\n"));
		let pic = headless::picture(&mut cx, window, "stress-07-paper-lesson-problem-1440");
		let sampled = sample_pixel(&pic, bubble_b.left() + px(6.), bubble_b.top() + px(6.));
		assert!(
			max_rgb_diff(sampled, sheet_px) >= 10 && max_rgb_diff(sampled, bubble_tok_px) <= 6,
			"Paper user bubble pixel {sampled:?} did not contrast against sheet {sheet_px:?} (expected {bubble_tok_px:?})"
		);
	}
}

#[test]
fn stress_05_and_06_tall_home_dropdown_and_long_files_space() {
	let now = clock::now_ms();

	// 5. Tall Home (1440x1050) with open `CSE 29` space dropdown: top-anchored headline (no 200px void) + elevated floating menu.
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(1050.)), move |_| stress_snapshot(now), Place::Home);
		settle(&mut cx, window);
		let (sheet_top, headline_top) = cx
			.update_window(window, |_, window, _| {
				(
					f32::from(window.find(reg("home:sheet")).bounds().top()),
					f32::from(window.find(gpui_kit::ElementId::Name("txt:home:headline".into())).bounds().top()),
				)
			})
			.unwrap();
		assert!(
			headline_top - sheet_top <= 64.,
			"Home headline sits {:.1} px below sheet top at 1440x1050 (expected <= 64 px; vertical void regression)",
			headline_top - sheet_top
		);
		let base_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(base_breaches.is_empty(), "stress-05 base breaches:\n{}", base_breaches.join("\n"));

		// Open the floating space chooser dropdown (`CSE 29 v`) and verify elevated dark surface != sheet & != black.
		click_and_settle(&mut cx, window, ctl("home", "space"));
		let (menu_b, sheet_px, float_px) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				(
					window.find(reg("menu:spaces:home-space")).bounds(),
					headless::pixel_of(tokens.surface.sheet),
					headless::pixel_of(tokens.floating_popup_fill()),
				)
			})
			.unwrap();
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let key_breaches = rules::key_in_sight(&found);
		let part = rules::within(found, "reg:menu:spaces:home-space");
		let overlay_breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), key_breaches].concat();
		assert!(overlay_breaches.is_empty(), "stress-05 floating dropdown breaches:\n{}", overlay_breaches.join("\n"));
		let pic = headless::picture(&mut cx, window, "stress-05-home-tall-1440x1050");
		let sampled = sample_pixel(&pic, menu_b.left() + px(4.), menu_b.top() + px(4.));
		assert!(
			max_rgb_diff(sampled, sheet_px) >= 10 && max_rgb_diff(sampled, float_px) <= 6,
			"floating dropdown pixel {sampled:?} did not lift off dark sheet {sheet_px:?} (expected {float_px:?})"
		);
	}

	// 6. Tall Space CSE 29 (1440x1050), NO deadlines, 15 long filenames, 3 Earlier sessions.
	{
		let (mut cx, window, _frame) = open_in(
			size(px(1440.), px(1050.)),
			move |_| stress_snapshot(now),
			Place::Space { id: CSE29.into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		let (sheet_top, headline_top, max_file_h, file_count) = cx
			.update_window(window, |_, window, _| {
				let sheet_top = f32::from(window.find(reg("progress:sheet")).bounds().top());
				let headline_top = f32::from(window.find(gpui_kit::ElementId::Name("txt:progress:headline".into())).bounds().top());
				let file_heights: Vec<f32> = window
					.elements()
					.into_iter()
					.filter(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("ctl:ow-files:file-")))
					.map(|el| f32::from(el.bounds().size.height))
					.collect();
				let max_h = file_heights.iter().copied().fold(0.0_f32, f32::max);
				(sheet_top, headline_top, max_h, file_heights.len())
			})
			.unwrap();
		assert!(
			headline_top - sheet_top <= 64.,
			"Space headline sits {:.1} px below sheet top at 1440x1050 (expected <= 64 px; vertical void regression)",
			headline_top - sheet_top
		);
		assert!(file_count >= 12, "expected 15 long file rows in CSE 29, saw {file_count}");
		assert!(max_file_h <= 58.5, "long filename row exceeded 2-line height cap ({max_file_h:.1} px > 58 px)");
		let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
		assert!(breaches.is_empty(), "stress-06 breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "stress-06 asked frames at rest");
		headless::picture(&mut cx, window, "stress-06-space-no-deadline-long-files-1440x1050");
	}
}

#[test]
fn tab_switch_home_to_space_to_home_never_flashes_blank_black_at_frame_zero() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| stress_snapshot(now), Place::Home);
	settle(&mut cx, window);

	let destinations = [
		("Home -> CSE 29", Place::Space { id: CSE29.into(), page: SpacePage::Progress }),
		("CSE 29 -> CSE 21", Place::Space { id: CSE21.into(), page: SpacePage::Progress }),
		("CSE 21 -> Home", Place::Home),
	];

	for (label, target) in destinations {
		cx.update(|cx| frame.update(cx, |f, cx| f.go(target, cx)));
		// Render frame 0 (progress == 0.0, before advancing the clock).
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let (page_b, travel_b, page_bg): (Bounds<Pixels>, Bounds<Pixels>, _) = cx
			.update_window(window, |_, window, cx| {
				let page = window
					.elements()
					.into_iter()
					.find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, "reg:page")))
					.expect("reg:page missing")
					.bounds();
				let travel = window.find("travel-in").bounds();
				(page, travel, headless::pixel_of(cx.look().tokens.surface.page))
			})
			.unwrap();
		let dx = (f32::from(travel_b.left()) - f32::from(page_b.left())).abs();
		let dy = (f32::from(travel_b.top()) - f32::from(page_b.top())).abs();
		assert!(dx <= 32. && dy <= 32., "{label}: frame 0 shifted off-screen by ({dx:.1}, {dy:.1}) px (must be <= 32 px)");
		let pic = headless::picture(&mut cx, window, &format!("stress-travel-{}", label.replace(' ', "-").to_lowercase()));
		let visible_px = headless::differing(&pic, page_b, page_bg, 6);
		assert!(visible_px > 40_000, "{label}: frame 0 flashed blank black (only {visible_px} non-background pixels)");

		// Settle past 160 ms arrive and confirm zero residual frames.
		cx.background_executor.advance_clock(Duration::from_millis(250));
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{label}: asked frames at rest after arrive");
	}
}
