//! Layout gate screens, interactive dialog/timer checks, live `gs_services` end-to-end tests,
//! and 1500x900 dark Quiet screenshots for the Mock Exam page (`/space/mock/:spaceId/:mockId`).

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, point, px, size};
use gs_base::clock;
use gs_core::mocks::mock::{MockLanguage, MockState};
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::mocks::mocks::MockAction;

use super::reach::press_counted;
use super::rules::{self, Found};
use super::screens::Screen;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, close_or_quit, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::mock::{CodeFn, MockExample, ResultVerdict, SavedAnswer};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::motion::scroll;
use crate::pages::Place;
use crate::pages::mock::{COULD_NOT_LOAD, MockPage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::{self as feed_tests, Scratch};
use crate::records::mock::{ExampleRunRecord, MockGrade, MockQuestion, MockRecord, MockViewRecord, QuestionBody, RunOutcomeRecord, change_mock_now};

const SPACE_ID: &str = "spc_prob";
const MOCK_ID: &str = "mock_11223344";

pub(super) fn mock_place() -> Place {
	Place::Mock { space: SPACE_ID.into(), mock: MOCK_ID.into() }
}

fn with_data(_: Instant) -> Snapshot {
	views::with_data(clock::now_ms())
}

fn sample_questions() -> Vec<MockQuestion> {
	vec![
		MockQuestion {
			id: "q1".to_owned(),
			title: "Conditional probability with two urns".to_owned(),
			statement: "An urn is picked at random: Urn A has 3 red and 2 blue balls, and Urn B has 1 red and 4 blue balls.\n\nGiven that a red ball is drawn, find $P(\\text{Urn A} \\mid \\text{red})$ and explain each step.".to_owned(),
			body: QuestionBody::Text,
		},
		MockQuestion {
			id: "q2".to_owned(),
			title: "Two sum indices".to_owned(),
			statement: "Given an array `nums` and an integer `target`, return the two indices whose entries add up to `target`.\n\nAssume each input has exactly one solution and you may not reuse the same element.".to_owned(),
			body: QuestionBody::Code {
				fn_spec: CodeFn { name: "twoSum".to_owned(), params: vec!["nums".to_owned(), "target".to_owned()] },
				examples: vec![
					MockExample { args: "[[2,7,11,15], 9]".to_owned(), expected: "[0,1]".to_owned() },
					MockExample { args: "[[3,2,4], 6]".to_owned(), expected: "[1,2]".to_owned() },
				],
			},
		},
		MockQuestion {
			id: "q3".to_owned(),
			title: "Variance of a sum".to_owned(),
			statement: "Explain when $\\operatorname{Var}(X + Y) = \\operatorname{Var}(X) + \\operatorname{Var}(Y)$ holds, and give a short counterexample when it fails.".to_owned(),
			body: QuestionBody::Text,
		},
	]
}

fn base_view(state: MockState) -> MockViewRecord {
	let now = clock::now_ms();
	let questions = if state == MockState::Writing { Vec::new() } else { sample_questions() };
	let mut answers = HashMap::new();
	if matches!(state, MockState::Running | MockState::Paused | MockState::Grading | MockState::Graded) {
		answers.insert(
			"q1".to_owned(),
			SavedAnswer {
				text: "By Bayes' rule, P(A | red) = (0.5 * 3/5) / (0.5 * 3/5 + 0.5 * 1/5) = 3/4.".to_owned(),
				language: None,
				js_code: None,
				py_code: None,
				seconds: 190.0,
			},
		);
		answers.insert(
			"q2".to_owned(),
			SavedAnswer {
				text: "function twoSum(nums, target) {\n\tconst seen = new Map();\n\tfor (let i = 0; i < nums.length; i++) {\n\t\tconst need = target - nums[i];\n\t\tif (seen.has(need)) return [seen.get(need), i];\n\t\tseen.set(nums[i], i);\n\t}\n\treturn [];\n}\n".to_owned(),
				language: Some(MockLanguage::Javascript),
				js_code: Some("function twoSum(nums, target) {\n\tconst seen = new Map();\n\tfor (let i = 0; i < nums.length; i++) {\n\t\tconst need = target - nums[i];\n\t\tif (seen.has(need)) return [seen.get(need), i];\n\t\tseen.set(nums[i], i);\n\t}\n\treturn [];\n}\n".to_owned()),
				py_code: Some("def twoSum(nums, target):\n    seen = {}\n    for i, x in enumerate(nums):\n        if target - x in seen:\n            return [seen[target - x], i]\n        seen[x] = i\n    return []\n".to_owned()),
				seconds: 260.0,
			},
		);
	}
	let grades = (state == MockState::Graded).then(|| {
		HashMap::from([
			(
				"q1".to_owned(),
				MockGrade {
					verdict: ResultVerdict::Right,
					feedback: "Clean application of Bayes' rule. Both the prior $P(A) = 1/2$ and total probability $P(\\text{red}) = 2/5$ are exact.".to_owned(),
				},
			),
			(
				"q2".to_owned(),
				MockGrade {
					verdict: ResultVerdict::Partly,
					feedback: "Your hash-map pass runs in $O(n)$ time and handles both examples, though it returns `[]` without checking duplicate-value edge cases in your notes.".to_owned(),
				},
			),
		])
	});
	MockViewRecord {
		space_id: SPACE_ID.into(),
		deadline_id: Some("dl_mid".into()),
		deadline_name: Some("Midterm 1".into()),
		mock: MockRecord {
			id: MOCK_ID.into(),
			deadline_id: "dl_mid".into(),
			n: 2,
			format_questions: 3,
			format_minutes: Some(45),
			from_about: false,
			state,
			questions,
			answers,
			started_at_ms: matches!(state, MockState::Running | MockState::Paused | MockState::Grading | MockState::Graded).then_some(now - 20 * 60_000),
			ends_at_ms: (state == MockState::Running).then_some(now + 25 * 60_000 + 18_000),
			paused_left: (state == MockState::Paused).then_some(1518),
			pause_count: if state == MockState::Graded { 1 } else { 0 },
			paused_ms: if state == MockState::Graded { 120_000.0 } else { 0.0 },
			ended_at_ms: matches!(state, MockState::Grading | MockState::Graded).then_some(now - 60_000),
			ended_day_label: (state == MockState::Graded).then(|| "April 15, 2026".into()),
			minutes_used: (state == MockState::Graded).then_some(34),
			solved_count: if state == MockState::Graded { 1 } else { 0 },
			grades,
		},
		working: matches!(state, MockState::Writing | MockState::Grading),
		error: None,
	}
}

fn sample_run_outcome() -> RunOutcomeRecord {
	RunOutcomeRecord {
		examples: vec![
			ExampleRunRecord { returned: Some("[0,1]".to_owned()), error: None, passed: true },
			ExampleRunRecord { returned: Some("[0,2]".to_owned()), error: None, passed: false },
		],
		error: None,
		printed: Some("checking target=6".to_owned()),
	}
}

fn set_mock_fixture(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, view: MockViewRecord, at: usize, outcomes: Vec<((String, MockLanguage), RunOutcomeRecord)>, freeze: bool) {
	cx.update(|cx| {
		let mock = frame.read(cx).mock().clone();
		mock.update(cx, |m, cx| m.set_fixture(view, at, outcomes, freeze, cx));
	});
}

fn prepare_ready(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	set_mock_fixture(cx, frame, base_view(MockState::Ready), 0, Vec::new(), true);
	settle(cx, window);
}

pub(super) fn prepare_running_text(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	set_mock_fixture(cx, frame, base_view(MockState::Running), 0, Vec::new(), true);
	settle(cx, window);
}

pub(super) fn prepare_running_code(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let outcomes = vec![(("q2".to_owned(), MockLanguage::Javascript), sample_run_outcome())];
	set_mock_fixture(cx, frame, base_view(MockState::Running), 1, outcomes, true);
	settle(cx, window);
}

fn prepare_paused(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	set_mock_fixture(cx, frame, base_view(MockState::Paused), 0, Vec::new(), true);
	settle(cx, window);
}

pub(super) fn prepare_results(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	set_mock_fixture(cx, frame, base_view(MockState::Graded), 0, Vec::new(), true);
	settle(cx, window);
}

/// A mock whose questions were not written: the server's error shows under its title.
pub(super) fn prepare_failed_write(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let mut failed_write = base_view(MockState::Writing);
	failed_write.working = false;
	failed_write.error = Some("The teacher stopped before saving questions.".into());
	set_mock_fixture(cx, frame, failed_write, 0, Vec::new(), true);
	settle(cx, window);
}

fn prepare_failed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let mock = frame.read(cx).mock().clone();
		mock.update(cx, |m, cx| m.set_failed_fixture("No such mock", cx));
	});
	settle(cx, window);
}

/// Every settled Mock Exam screen checked by the exhaustive layout gate across all four widths.
/// (`mock-running-code` uses GPUI `Editor`, which indents on Tab, so its 4-width check runs in
/// `mock_screens_and_live_flows_pass_at_all_four_widths` just like `screens_questions`.)
pub(super) fn mock_screens() -> Vec<Screen> {
	vec![
		Screen { name: "mock-ready", place: mock_place(), data: with_data, prepare: prepare_ready, animating: false, lesson: false },
		Screen { name: "mock-running-text", place: mock_place(), data: with_data, prepare: prepare_running_text, animating: false, lesson: false },
		Screen { name: "mock-paused", place: mock_place(), data: with_data, prepare: prepare_paused, animating: false, lesson: false },
		Screen { name: "mock-results", place: mock_place(), data: with_data, prepare: prepare_results, animating: false, lesson: false },
		Screen { name: "mock-failed", place: mock_place(), data: with_data, prepare: prepare_failed, animating: false, lesson: false },
	]
}

/// The next question, and the results after the last one, open at their top though the learner had
/// scrolled down to the keys under the answer.
#[test]
fn the_next_question_and_the_results_open_at_their_top() {
	let (mut cx, window, frame) = open_in(size(px(1100.), px(420.)), with_data, mock_place());
	let mut running = base_view(MockState::Running);
	running.mock.answers.remove("q2");
	set_mock_fixture(&mut cx, &frame, running, 0, Vec::new(), true);
	settle(&mut cx, window);
	let page = cx.update(|cx| frame.read(cx).mock().clone());
	let view = cx.update(|cx| page.read(cx).page_scroll.clone());
	let scroll_down = |cx: &mut HeadlessAppContext| {
		scroll::place(&view, view.max_offset().y);
		settle(cx, window);
		assert!(view.offset().y < px(-50.), "the page is too short to scroll down: {:?}", view.offset().y);
	};

	scroll_down(&mut cx);
	cx.update(|cx| page.update(cx, MockPage::next_question));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).at), 1);
	assert!(view.max_offset().y > px(50.), "the next question is too short to scroll");
	assert_eq!(view.offset().y, px(0.), "the next question opens scrolled down");

	scroll_down(&mut cx);
	set_mock_fixture(&mut cx, &frame, base_view(MockState::Graded), 0, Vec::new(), true);
	settle(&mut cx, window);
	assert!(view.max_offset().y > px(50.), "the results are too short to scroll");
	assert_eq!(view.offset().y, px(0.), "the results open scrolled down");
}

/// The card in the middle of a mock's page keeps its width from ready to paused, and the results'
/// score starts as far into its card as each question does into its own.
#[test]
fn a_mocks_cards_keep_one_width_and_one_inset() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), with_data, mock_place());
	let bounds = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
	prepare_ready(&mut cx, window, &frame);
	let ready = bounds(&mut cx, reg("mock:waiting"));
	prepare_paused(&mut cx, window, &frame);
	let paused = bounds(&mut cx, reg("mock:paused"));
	assert_eq!(ready.size.width, paused.size.width, "the card changes its width as the mock is paused");

	prepare_results(&mut cx, window, &frame);
	let score = bounds(&mut cx, ElementId::Name("txt:mock:solved".into())).left() - bounds(&mut cx, reg("mock:summary")).left();
	let question = bounds(&mut cx, ctl("mock", "go-over-q1")).left() - bounds(&mut cx, reg("mock:result-q1")).left();
	assert!((score - question).abs() <= px(0.5), "the score starts {score:?} into its card and a question's parts {question:?}");
}

/// Code that fits its box has nothing below it to scroll to.
#[test]
fn the_code_box_never_scrolls_into_empty_room() {
	let (mut cx, window, frame) = open_in(size(px(1100.), px(HEIGHT)), with_data, mock_place());
	prepare_running_code(&mut cx, window, &frame);
	let editor = cx.update(|cx| frame.read(cx).mock().read(cx).code_editor.clone());
	cx.update(|cx| editor.update(cx, |state, cx| state.set_scroll_offset(point(px(0.), px(-500.)), cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| editor.read(cx).scroll_offset().y), px(0.), "the code scrolled away under an empty box");
}

/// Results stay as the code is edited, with a line that says they are from before the edit. The
/// same code again takes the line away, and Start over takes the results away.
#[test]
fn an_edit_keeps_the_results_and_says_they_are_older() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), with_data, mock_place());
	prepare_running_code(&mut cx, window, &frame);
	let editor = cx.update(|cx| frame.read(cx).mock().read(cx).code_editor.clone());
	let ran = cx.update(|cx| editor.read(cx).value().to_string());
	let write = |cx: &mut HeadlessAppContext, code: &str| {
		cx.update_window(window, |_, window, cx| editor.update(cx, |editor, cx| editor.replace_all(code.to_owned(), window, cx))).unwrap();
		settle(cx, window);
	};
	let shown = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("txt:mock:{thing}").into())).map(|found| found.bounds())).unwrap();
	let result = shown(&mut cx, "run-status-1").expect("the results are not shown");
	assert!(shown(&mut cx, OUTDATED).is_none(), "results of the code as it stands are called older");

	write(&mut cx, &ran.replace("return [];", "return [0];"));
	assert!(shown(&mut cx, OUTDATED).is_some(), "nothing says the results are from before the edit");
	assert_eq!(shown(&mut cx, "run-status-1"), Some(result), "the edit moved the results");

	write(&mut cx, &ran);
	assert!(shown(&mut cx, OUTDATED).is_none(), "the code that ran is back, and its results are still called older");

	click_and_settle(&mut cx, window, ctl("mock", "start-over"));
	press_counted(&mut cx, window, &ctl("mock", "start-over-keep"), 2);
	press_counted(&mut cx, window, &ctl("mock", "start-over-yes"), 2);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("mock", "start-over-yes")).is_some()).unwrap(), "a double-click on Start over answered its question");
	assert_eq!(shown(&mut cx, "run-status-1"), Some(result), "a double-click on Start over erased the code");
	click_and_settle(&mut cx, window, ctl("mock", "start-over-yes"));
	assert!(shown(&mut cx, "run-status-1").is_none(), "Start over left the results of the erased code");
}

/// The line that says the results are from before the last change to the code.
const OUTDATED: &str = "run-outdated";

/// The scratch services with a fake agent that answers the review chat.
fn scratch_app() -> (Scratch, Arc<gs_services::App>) {
	let (root, app) = feed_tests::scratch_app();
	let agent = FakeAgent::new(vec![
		vec![FakeStep::Text("Let's review your answer to Bayes' rule.".to_owned())],
		vec![FakeStep::Text("Here is the breakdown.".to_owned())],
	]);
	let runtime = agent.runtime();
	set_folder_agent(&app, runtime.agent()).unwrap();
	use_runtime(&app, runtime);
	(root, app)
}

fn wait_until(cx: &mut HeadlessAppContext, window: AnyWindowHandle, what: &str, ready: impl Fn(&mut HeadlessAppContext) -> bool) {
	for _ in 0..200 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		if ready(cx) {
			settle(cx, window);
			return;
		}
		std::thread::sleep(Duration::from_millis(15));
	}
	panic!("timed out waiting for {what}");
}

/// Verifies Writing/Grading spinners, End mock `ask_first` dialog, live 1s countdown timer,
/// live `gs_services` exam flow + Go over lesson creation, and captures 1500x900 Quiet PNGs.
#[test]
pub(super) fn mock_screens_and_live_flows_pass_at_all_four_widths() {
	check_waiting_and_end_dialog_across_widths();
	check_live_countdown_timer_ticks_only_while_running();
	check_live_services_exam_and_go_over();
	check_live_untimed_mock_starts_as_it_opens_and_ends_without_asking();
	capture_review_screenshots();
}

fn check_dialog_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn check_waiting_and_end_dialog_across_widths() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), with_data, mock_place());
		// Code question + Run examples across all four widths (no Vim switch).
		prepare_running_code(&mut cx, window, &frame);
		let has_vim = cx
			.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().iter().any(|id| format!("{id:?}").to_ascii_lowercase().contains("vim"))))
			.unwrap();
		assert!(!has_vim, "mock code question must never render a Vim switch");
		let breaches = check_frame_rules(&mut cx, window, class);
		headless::save_picture(&mut cx, window, &format!("mock-running-code-{width}"));
		assert!(breaches.is_empty(), "mock-running-code at {width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "mock-running-code asked for frames at rest at {width}");

		// Writing & Grading working views pass geometry rules.
		for state in [MockState::Writing, MockState::Grading] {
			set_mock_fixture(&mut cx, &frame, base_view(state), 0, Vec::new(), true);
			settle(&mut cx, window);
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "mock {state:?} at {width}:\n{}", breaches.join("\n"));
		}
		// Failed write shows Try again + inline Remove confirmation and settles cleanly.
		prepare_failed_write(&mut cx, window, &frame);
		click_and_settle(&mut cx, window, ctl("mock", "remove"));
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("mock", "remove-yes")).is_some()).unwrap());
		let breaches = [check_frame_rules(&mut cx, window, class), tab_order::check_reach(&mut cx, window, &frame)].concat();
		assert!(breaches.is_empty(), "mock failed write at {width}:\n{}", breaches.join("\n"));

		// End mock ask_first dialog opens from the End mock key and passes overlay rules at all four widths.
		prepare_running_text(&mut cx, window, &frame);
		click_and_settle(&mut cx, window, ctl("mock", "end"));
		check_dialog_overlay(&mut cx, window, "reg:dialog:mock-end", &format!("mock end dialog at {width}"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "end dialog asked for frames at rest at {width}");
		click_and_settle(&mut cx, window, ctl("mock-end", "cancel"));
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:mock-end")).is_none()).unwrap());
	}
}

fn check_live_countdown_timer_ticks_only_while_running() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), with_data, mock_place());
	let mut running = base_view(MockState::Running);
	running.mock.ends_at_ms = Some(clock::now_ms() + 120_000);
	set_mock_fixture(&mut cx, &frame, running, 0, Vec::new(), false);
	settle(&mut cx, window);
	let before = cx.update(|cx| frame.read(cx).mock().read(cx).clock_left).unwrap();
	assert!(before > 0);

	// Pause stops the countdown so advancing the clock leaves time unchanged.
	let paused = base_view(MockState::Paused);
	set_mock_fixture(&mut cx, &frame, paused, 0, Vec::new(), false);
	settle(&mut cx, window);
	let paused_left = cx.update(|cx| frame.read(cx).mock().read(cx).clock_left);
	cx.background_executor.advance_clock(Duration::from_secs(5));
	cx.run_until_parked();
	assert_eq!(cx.update(|cx| frame.read(cx).mock().read(cx).clock_left), paused_left, "paused clock must stand still");
}

/// A scratch app holding one mock of `format` with `questions`, opened on its page.
struct LiveMock {
	_scratch: Scratch,
	app: Arc<gs_services::App>,
	space_id: String,
	mock_id: String,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

fn open_live_mock(format: gs_json::Json, questions: gs_json::Json) -> LiveMock {
	let (scratch, app) = scratch_app();
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let deadline_id = app
		.stores
		.spaces
		.add_deadline(&space_id, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" }))
		.unwrap()["id"]
		.str_or_empty()
		.to_owned();
	let mock_id = "mock_aabbccdd".to_owned();
	let mock_json = json!({
		"version": 2,
		"id": mock_id,
		"deadlineId": deadline_id,
		"n": 1,
		"format": format,
		"createdAt": "2026-04-10T10:00:00.000Z",
		"questions": questions,
		"answers": {},
		"pauses": []
	});
	app.stores.mocks.write_mock(&space_id, &mock_json).unwrap();

	let mut cx = headless::context();
	cx.allow_parking();
	let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::new(app.clone(), window, cx);
			frame.open_at(Place::Mock { space: space_id.clone().into(), mock: mock_id.clone().into() }, cx);
			frame
		})
	});
	LiveMock { _scratch: scratch, app, space_id, mock_id, cx, window, frame }
}

fn check_live_services_exam_and_go_over() {
	let questions = json!([
		{ "id": "q1", "title": "Bayes' rule", "statement": "Compute $P(A \\mid B)$.", "kind": "text" },
		{
			"id": "q2",
			"title": "Add two numbers",
			"statement": "Return `a + b`.",
			"kind": "code",
			"fn": { "name": "add", "params": ["a", "b"] },
			"examples": [
				{ "args": "[1,2]", "expected": "3" },
				{ "args": "[5,7]", "expected": "12" }
			]
		}
	]);
	let LiveMock { _scratch, app, space_id, mock_id, mut cx, window, frame } = open_live_mock(json!({ "questions": 2, "minutes": 30 }), questions);
	wait_until(&mut cx, window, "Ready state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Ready)));

	// Start the mock through the live UI key.
	click_and_settle(&mut cx, window, ctl("mock", "start"));
	wait_until(&mut cx, window, "Running state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Running)));

	// Write an answer to q1 so ending transitions to Grading (not instant empty Graded).
	cx.update_window(window, |_, window, cx| {
		let input = frame.read(cx).mock().read(cx).text_input.clone();
		input.update(cx, |s, cx| s.set_value("By Bayes' rule, P(A|B) = P(B|A)P(A)/P(B).", window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("mock", "next"));
	// Next question saves q1 and moves to the next one with nothing written (q2, the code question).
	assert_eq!(cx.update(|cx| frame.read(cx).mock().read(cx).at), 1, "Next question moves to q2");
	click_and_settle(&mut cx, window, ctl("mock", "lang-python"));
	assert_eq!(cx.update(|cx| frame.read(cx).mock().read(cx).current_work().map(|w| w.language)), Some(MockLanguage::Python));

	// Pause and Resume via live buttons.
	click_and_settle(&mut cx, window, ctl("mock", "pause"));
	wait_until(&mut cx, window, "Paused state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Paused)));
	click_and_settle(&mut cx, window, ctl("mock", "resume"));
	wait_until(&mut cx, window, "Resumed Running state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Running)));

	// End mock via End mock -> Confirm dialog.
	click_and_settle(&mut cx, window, ctl("mock", "end"));
	click_and_settle(&mut cx, window, ctl("mock-end", "confirm"));
	wait_until(&mut cx, window, "Grading state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Grading)));
	assert!(cx.update(|cx| frame.read(cx).mock().read(cx).action_error.is_none()), "ending mock should not leave action_error");

	// Leave Mock to Settings and return to the same mock: MocksChanged must re-subscribe cleanly.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Mock { space: space_id.clone().into(), mock: mock_id.clone().into() }, cx)));
	settle(&mut cx, window);

	// Save grades directly in store, reload via MocksChanged, and click "Go over it" -> opens a real lesson!
	let mut graded = app.stores.mocks.read_mock(&space_id, &mock_id).unwrap().unwrap();
	let mut obj = graded.as_obj().cloned().unwrap();
	obj.insert("grades", json!({ "q1": { "verdict": "right", "feedback": "Well done." } }));
	graded = gs_json::Json::Obj(obj);
	app.stores.mocks.write_mock(&space_id, &graded).unwrap();
	app.events.emit(gs_base::events::EventKind::MocksChanged, json!({ "spaceId": space_id }));
	wait_until(&mut cx, window, "Graded state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Graded)));

	click_and_settle(&mut cx, window, ctl("mock", "go-over-q1"));
	wait_until(&mut cx, window, "SavedLesson navigation", |cx| cx.update(|cx| matches!(frame.read(cx).place(), Place::SavedLesson(_))));
}

/// An untimed mock has no ready page: it starts as it opens. With every question written, End mock
/// is the foot's lit key, shown once, and ends the mock at once, with no dialog.
fn check_live_untimed_mock_starts_as_it_opens_and_ends_without_asking() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	let (window, frame) = (live.window, live.frame.clone());
	wait_until(&mut live.cx, window, "Running state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Running)));
	let shown = |cx: &mut HeadlessAppContext, id| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(!shown(&mut live.cx, ctl("mock", "start")), "an untimed mock has no Start key");
	assert!(!shown(&mut live.cx, ctl("mock", "end-now")), "End mock is not the foot's key while a question is empty");
	assert!(shown(&mut live.cx, ctl("mock", "end")), "the top bar holds End mock while a question is empty");

	write_words(&mut live);
	settle(&mut live.cx, window);
	assert!(shown(&mut live.cx, ctl("mock", "end-now")), "End mock is the lit key once every question has something written");
	assert!(!shown(&mut live.cx, ctl("mock", "end")), "the top bar does not repeat the foot's End mock");
	click_and_settle(&mut live.cx, window, ctl("mock", "end-now"));
	wait_until(&mut live.cx, window, "Grading state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Grading)));
	assert!(!shown(&mut live.cx, reg("dialog:mock-end")), "ending with every question written asks nothing");
}

fn one_text_question() -> gs_json::Json {
	json!([{ "id": "q1", "title": "Bayes' rule", "statement": "Compute $P(A \\mid B)$.", "kind": "text" }])
}

/// What the services hold as the answer to q1.
fn saved_answer(app: &gs_services::App, space_id: &str, mock_id: &str) -> gs_json::Json {
	app.stores.mocks.read_mock(space_id, mock_id).unwrap().unwrap()["answers"]["q1"].clone()
}

fn is_running(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> bool {
	cx.update(|cx| frame.read(cx).mock().read(cx).is_running())
}

/// Words typed after the last timed save are kept when the app quits or its window closes.
#[test]
fn quitting_or_closing_the_window_saves_the_words_typed_last() {
	for close in [false, true] {
		let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
		let (window, frame) = (live.window, live.frame.clone());
		wait_until(&mut live.cx, window, "Running state", |cx| is_running(cx, &frame));
		write_words(&mut live);
		assert_eq!(saved_answer(&live.app, &live.space_id, &live.mock_id)["text"].as_str(), None, "the words were saved before the app closed");
		close_or_quit(&mut live.cx, window, close);
		assert_eq!(saved_answer(&live.app, &live.space_id, &live.mock_id)["text"].as_str(), Some(WORDS), "the last words were lost (window closed: {close})");
	}
}

const WORDS: &str = "By Bayes' rule.";

fn write_words(live: &mut LiveMock) {
	let frame = live.frame.clone();
	live.cx
		.update_window(live.window, |_, window, cx| {
			let input = frame.read(cx).mock().read(cx).text_input.clone();
			input.update(cx, |s, cx| s.set_value(WORDS, window, cx));
		})
		.unwrap();
}

/// Lets the services save the space's mocks, or refuses every save: a mock is saved through a new
/// file beside it, which a read-only folder refuses.
fn let_mocks_save(live: &LiveMock, save: bool) {
	let mocks = live.app.paths.spaces.join(&live.space_id).join("mocks");
	std::fs::set_permissions(mocks, std::fs::Permissions::from_mode(if save { 0o755 } else { 0o555 })).unwrap();
}

fn on_page<T>(live: &mut LiveMock, act: impl FnOnce(&mut MockPage, &mut gpui_kit::Context<MockPage>) -> T) -> T {
	let page = live.cx.update(|cx| live.frame.read(cx).mock().clone());
	live.cx.update(|cx| page.update(cx, act))
}

fn wait_for(live: &mut LiveMock, what: &str, ready: impl Fn(&MockPage) -> bool) {
	let page = live.cx.update(|cx| live.frame.read(cx).mock().clone());
	wait_until(&mut live.cx, live.window, what, |cx| cx.update(|cx| ready(page.read(cx))));
}

fn wait_for_state(live: &mut LiveMock, state: MockState) {
	wait_for(live, state.as_str(), |page| !page.action_busy && page.view.ready().is_some_and(|v| v.mock.state == state));
}

fn wait_for_words_saved(live: &mut LiveMock) {
	let (app, space_id, mock_id) = (live.app.clone(), live.space_id.clone(), live.mock_id.clone());
	wait_until(&mut live.cx, live.window, "the refused answer to be saved", |_| saved_answer(&app, &space_id, &mock_id)["text"].as_str() == Some(WORDS));
}

fn wait_for_notice(live: &mut LiveMock, words: &str) {
	let frame = live.frame.clone();
	wait_until(&mut live.cx, live.window, words, |cx| cx.update(|cx| frame.read(cx).notice_words().iter().any(|said| said == words)));
}

/// A refused answer is sent again by itself, and another question's good save does not take its
/// line away.
#[test]
fn a_refused_answer_is_sent_again_and_its_line_stays_until_it_is_saved() {
	let questions = json!([
		{ "id": "q1", "title": "Bayes' rule", "statement": "Compute $P(A \\mid B)$.", "kind": "text" },
		{ "id": "q2", "title": "Total probability", "statement": "Compute $P(B)$.", "kind": "text" }
	]);
	let mut live = open_live_mock(json!({ "questions": 2 }), questions);
	wait_for_state(&mut live, MockState::Running);
	write_words(&mut live);
	let_mocks_save(&live, false);
	on_page(&mut live, |page, cx| page.select_question(1, cx));
	wait_for(&mut live, "the refusal", |page| page.action_error.is_some());

	let_mocks_save(&live, true);
	on_page(&mut live, |page, cx| page.select_question(0, cx));
	let (app, space_id, mock_id) = (live.app.clone(), live.space_id.clone(), live.mock_id.clone());
	wait_until(&mut live.cx, live.window, "the second question to be saved", |_| !app.stores.mocks.read_mock(&space_id, &mock_id).unwrap().unwrap()["answers"]["q2"].is_null());
	let line_gone = on_page(&mut live, |page, _| page.action_error.is_none());
	assert!(!line_gone || saved_answer(&app, &space_id, &mock_id)["text"].as_str() == Some(WORDS), "the line went away with the first answer still unsaved");

	live.cx.background_executor.advance_clock(Duration::from_secs(4));
	wait_for_words_saved(&mut live);
	wait_for(&mut live, "the line to go", |page| page.action_error.is_none());
}

/// An answer refused as the learner leaves is sent again from the other page.
#[test]
fn an_answer_refused_on_the_way_out_is_saved_from_another_page() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	write_words(&mut live);
	let_mocks_save(&live, false);
	live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	wait_for(&mut live, "the refusal", |page| page.action_error.is_some());

	let_mocks_save(&live, true);
	live.cx.background_executor.advance_clock(Duration::from_secs(4));
	wait_for_words_saved(&mut live);
}

/// Writes the words as typing does, so the page knows its answer has changed.
fn type_words(live: &mut LiveMock) {
	let input = on_page(live, |page, _| page.text_input.clone());
	live.cx.update_window(live.window, |_, window, cx| input.update(cx, |input, cx| input.replace_all(WORDS, window, cx))).unwrap();
	live.cx.run_until_parked();
}

/// Lets the mock's file be read again, or refuses every read of it. The refused file gets another
/// modified time, because the services keep what they read of a file that has not changed.
fn let_mock_be_read(live: &LiveMock, read: bool) {
	let path = live.app.paths.spaces.join(&live.space_id).join("mocks").join(format!("{}.json", live.mock_id));
	if read {
		std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
		return;
	}
	let file = std::fs::File::options().write(true).open(&path).unwrap();
	std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
	file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1)).unwrap();
}

fn say_mocks_changed(live: &LiveMock) {
	live.app.events.emit(gs_base::events::EventKind::MocksChanged, json!({ "spaceId": live.space_id }));
}

/// A running mock whose file cannot be read again keeps the words typed last, and they are saved
/// once it can, whether the learner goes to another page or quits.
#[test]
fn words_typed_before_a_running_mock_cannot_be_read_again_are_saved() {
	for quits in [false, true] {
		let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
		wait_for_state(&mut live, MockState::Running);
		type_words(&mut live);
		let_mock_be_read(&live, false);
		say_mocks_changed(&live);
		wait_for(&mut live, "the failed read to be told", |page| page.action_error.is_some());
		assert!(on_page(&mut live, |page, _| page.is_running()), "the page dropped the mock with an answer unsaved");

		let_mock_be_read(&live, true);
		if quits {
			live.cx.update(|cx| cx.shutdown());
			assert_eq!(saved_answer(&live.app, &live.space_id, &live.mock_id)["text"].as_str(), Some(WORDS), "the quit lost the words");
		} else {
			live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
			wait_for_words_saved(&mut live);
		}
	}
}

/// The line about a failed read goes with the next good read, before any answer is saved.
#[test]
fn a_good_read_takes_away_the_line_about_a_failed_one() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	type_words(&mut live);
	let_mock_be_read(&live, false);
	say_mocks_changed(&live);
	wait_for(&mut live, "the failed read to be told", |page| page.action_error.as_deref() == Some(COULD_NOT_LOAD));

	let_mock_be_read(&live, true);
	say_mocks_changed(&live);
	wait_for(&mut live, "the line to go", |page| page.action_error.is_none());
	assert!(saved_answer(&live.app, &live.space_id, &live.mock_id).is_null(), "a save took the line away, not the read");
}

/// The question about removing a mock comes up where its key stood, so the second press of a
/// double-click never answers it.
#[test]
fn a_double_click_on_remove_does_not_answer_its_question() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	prepare_failed_write(&mut live.cx, live.window, &live.frame);
	click_and_settle(&mut live.cx, live.window, ctl("mock", "remove"));
	press_counted(&mut live.cx, live.window, &ctl("mock", "remove-yes"), 2);
	assert!(on_page(&mut live, |page, _| page.confirm_remove && !page.action_busy && page.action_error.is_none()), "the double-click answered the question");
}

/// A mock removed while it runs takes no answer anymore, so the page lets it go with its words
/// unsaved and does not try to save them.
#[test]
fn a_running_mock_removed_with_words_unsaved_is_let_go() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	type_words(&mut live);
	live.app.stores.mocks.remove_mock(&live.space_id, &live.mock_id).unwrap();
	say_mocks_changed(&live);
	wait_for(&mut live, "the removed mock to go", |page| matches!(page.view, Read::Failed(_)));
	live.cx.background_executor.advance_clock(Duration::from_secs(4));
	settle(&mut live.cx, live.window);
	assert!(on_page(&mut live, |page, _| page.action_error.is_none() && page.unsaved.is_empty()), "the page tried to save an answer of a removed mock");
}

/// Opening another mock forgets the first one's page, so its refused answer is told in a notice.
#[test]
fn an_answer_refused_as_another_mock_opens_is_told_in_a_notice() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	let mut other = live.app.stores.mocks.read_mock(&live.space_id, &live.mock_id).unwrap().unwrap().as_obj().cloned().unwrap();
	other.insert("id", "mock_aabbccde");
	other.insert("n", 2);
	live.app.stores.mocks.write_mock(&live.space_id, &gs_json::Json::Obj(other)).unwrap();

	write_words(&mut live);
	let_mocks_save(&live, false);
	let place = Place::Mock { space: live.space_id.clone().into(), mock: "mock_aabbccde".into() };
	live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(place, cx)));
	wait_for_notice(&mut live, "Your answer to question 1 of Mock 1 wasn't saved.");
	let_mocks_save(&live, true);
}

/// "Go over it" that cannot start its lesson says why in a notice, which shows wherever the results
/// are scrolled to.
#[test]
fn a_go_over_that_cannot_start_says_why_in_a_notice() {
	let mut live = open_live_mock(json!({ "questions": 1, "minutes": 30 }), one_text_question());
	wait_for_state(&mut live, MockState::Ready);
	let mut mock = live.app.stores.mocks.read_mock(&live.space_id, &live.mock_id).unwrap().unwrap().as_obj().cloned().unwrap();
	mock.insert("startedAt", "2026-04-10T10:00:00.000Z");
	mock.insert("endedAt", "2026-04-10T10:20:00.000Z");
	mock.insert("grades", json!({ "q1": { "verdict": "right", "feedback": "Well done." } }));
	live.app.stores.mocks.write_mock(&live.space_id, &gs_json::Json::Obj(mock.clone())).unwrap();
	live.app.events.emit(gs_base::events::EventKind::MocksChanged, json!({ "spaceId": live.space_id }));
	wait_for_state(&mut live, MockState::Graded);

	// The question goes from the saved mock while the page still shows it, so its lesson cannot start.
	mock.insert("questions", json!([]));
	live.app.stores.mocks.write_mock(&live.space_id, &gs_json::Json::Obj(mock)).unwrap();
	click_and_settle(&mut live.cx, live.window, ctl("mock", "go-over-q1"));
	wait_for_notice(&mut live, "No such question");
}

/// Deleting the space of a running mock forgets its unsaved answers, so nothing tries to save them
/// again and no notice tells of them later. Deleting another space forgets none.
#[test]
fn only_a_deleted_spaces_mock_forgets_its_unsaved_answers() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	let other_mock = live.app.stores.mocks.read_mock(&live.space_id, &live.mock_id).unwrap().unwrap();
	let new_space = |name: &str| live.app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
	let (kept, removed) = (new_space("Linear Algebra"), new_space("Statistics"));
	live.app.stores.mocks.write_mock(&kept, &other_mock).unwrap();
	let delete = |live: &mut LiveMock, space_id: &str| {
		live.app.stores.spaces.delete_space(space_id).unwrap();
		live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.finish_deleted_space(space_id.to_owned().into(), &[], cx)));
	};

	write_words(&mut live);
	let_mocks_save(&live, false);
	live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	wait_for(&mut live, "the refusal", |page| page.action_error.is_some());
	delete(&mut live, &removed);
	assert!(on_page(&mut live, |page, _| page.unsaved.contains("q1")), "deleting another space forgot the answer");

	let (space_id, mock_id) = (live.space_id.clone(), live.mock_id.clone());
	let place = Place::Mock { space: space_id.clone().into(), mock: mock_id.clone().into() };
	live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(place, cx)));
	wait_for_state(&mut live, MockState::Running);
	let_mocks_save(&live, true);
	delete(&mut live, &space_id);
	assert!(on_page(&mut live, |page, _| page.unsaved.is_empty()), "the deleted space's mock still holds an unsaved answer");
	live.cx.background_executor.advance_clock(Duration::from_secs(4));
	settle(&mut live.cx, live.window);
	assert!(on_page(&mut live, |page, _| page.unsaved.is_empty()), "the deleted space's answer came back");

	let place = Place::Mock { space: kept.into(), mock: mock_id.into() };
	live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(place, cx)));
	wait_for_state(&mut live, MockState::Running);
	let said = live.cx.update(|cx| live.frame.read(cx).notice_words());
	assert!(!said.iter().any(|words| words.contains("wasn't saved")), "a notice tells of the deleted mock: {said:?}");
}

/// Removing a running mock from its deadline's page, alone or with the deadline, forgets its unsaved
/// answers, so nothing tries to save them again.
#[test]
fn a_mock_removed_from_its_deadlines_page_forgets_its_unsaved_answers() {
	for with_its_deadline in [false, true] {
		let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
		wait_for_state(&mut live, MockState::Running);
		write_words(&mut live);
		let_mocks_save(&live, false);
		let deadline = on_page(&mut live, |page, _| page.view.ready().and_then(|view| view.deadline_id.clone())).unwrap();
		live.cx.update(|cx| live.frame.update(cx, |frame, cx| frame.go(Place::Deadline(deadline), cx)));
		wait_for(&mut live, "the refusal", |page| page.action_error.is_some());
		let detail = live.cx.update(|cx| live.frame.read(cx).deadline_detail().clone());
		wait_until(&mut live.cx, live.window, "the deadline's mocks", |cx| cx.update(|cx| detail.read(cx).detail().is_some_and(|detail| !detail.mocks.is_empty())));
		assert!(on_page(&mut live, |page, _| page.unsaved.contains("q1")), "the refused answer was forgotten too early");

		let_mocks_save(&live, true);
		let mock_id = live.mock_id.clone();
		live.cx
			.update_window(live.window, |_, window, cx| {
				detail.update(cx, |page, cx| if with_its_deadline { page.open_edit(window, cx) } else { page.confirm_remove_mock(mock_id.into(), cx) });
				if let Some(dialog) = detail.read(cx).dialog.clone() {
					dialog.update(cx, |dialog, cx| dialog.confirm_remove(window, cx));
					// The page may read its record again before it hears that the deadline is gone.
					detail.update(cx, |page, _| page.record = Read::Ready(None));
				}
			})
			.unwrap();
		wait_for(&mut live, "the removed mock's answer to be forgotten", |page| page.unsaved.is_empty());
		assert!(live.app.stores.mocks.read_mock(&live.space_id, &live.mock_id).unwrap().is_none(), "the mock is still there");
	}
}

/// End mock is refused with an answer the services did not take, and the page keeps the words.
#[test]
fn end_mock_waits_for_an_answer_that_was_refused() {
	let mut live = open_live_mock(json!({ "questions": 1, "minutes": 30 }), one_text_question());
	wait_for_state(&mut live, MockState::Ready);
	on_page(&mut live, |page, cx| page.start_mock(cx));
	wait_for_state(&mut live, MockState::Running);
	write_words(&mut live);
	// A mock paused behind the page's back refuses the answer, but would still take the end.
	change_mock_now(&live.app, &live.space_id, &live.mock_id, MockAction::Pause).unwrap();
	on_page(&mut live, |page, cx| page.end_mock(cx));
	wait_for_state(&mut live, MockState::Paused);
	let saved = live.app.stores.mocks.read_mock(&live.space_id, &live.mock_id).unwrap().unwrap();
	assert!(saved["endedAt"].is_null(), "the mock ended without the answer");

	on_page(&mut live, |page, cx| page.toggle_pause(cx));
	wait_for_state(&mut live, MockState::Running);
	on_page(&mut live, |page, cx| page.end_mock(cx));
	wait_for_state(&mut live, MockState::Grading);
	assert_eq!(saved_answer(&live.app, &live.space_id, &live.mock_id)["text"].as_str(), Some(WORDS));
}

/// The services still take the last save for a few seconds after the time ran out, so an answer
/// refused at the end is sent again before the mock ends.
#[test]
fn an_answer_refused_as_the_time_runs_out_is_sent_again_before_the_mock_ends() {
	let mut live = open_live_mock(json!({ "questions": 1, "minutes": 30 }), one_text_question());
	wait_for_state(&mut live, MockState::Ready);
	on_page(&mut live, |page, cx| page.start_mock(cx));
	wait_for_state(&mut live, MockState::Running);
	write_words(&mut live);
	let_mocks_save(&live, false);
	let ends_at = on_page(&mut live, |page, _| page.view.ready().and_then(|v| v.mock.ends_at_ms)).unwrap();
	let _time_is_up = clock::hold_on_this_thread(ends_at);
	wait_for(&mut live, "the refused end", |page| page.action_error.as_ref().is_some_and(|line| line.starts_with("The mock didn't end")));

	let_mocks_save(&live, true);
	wait_for_state(&mut live, MockState::Grading);
	assert_eq!(saved_answer(&live.app, &live.space_id, &live.mock_id)["text"].as_str(), Some(WORDS));
}

/// Words an ended mock does not hold are named in a notice, because it takes no more answers.
#[test]
fn a_mock_that_ended_without_the_last_words_says_so() {
	let mut live = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_for_state(&mut live, MockState::Running);
	write_words(&mut live);
	change_mock_now(&live.app, &live.space_id, &live.mock_id, MockAction::End).unwrap();
	wait_for_notice(&mut live, "Mock 1 ended before your last changes to question 1 were saved.");
}

/// A question's time is the time its page was open: leaving saves it with nothing typed, and the
/// hours on another page are not added, on the way back or when the app quits from there.
#[test]
fn time_away_from_a_mock_is_not_time_spent_on_its_question() {
	const MINUTE: i64 = 60_000;
	const AWAY: i64 = 180 * MINUTE;
	let opened = gs_base::time::parse_date("2026-11-11T10:00:00.000Z").unwrap();
	let _opened = clock::hold_on_this_thread(opened);
	let LiveMock { _scratch, app, space_id, mock_id, mut cx, window, frame } = open_live_mock(json!({ "questions": 1 }), one_text_question());
	wait_until(&mut cx, window, "Running state", |cx| is_running(cx, &frame));
	let seconds = || saved_answer(&app, &space_id, &mock_id)["seconds"].as_f64();
	let go = |cx: &mut HeadlessAppContext, place: Place| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
		settle(cx, window);
	};

	let _left = clock::hold_on_this_thread(opened + MINUTE);
	go(&mut cx, Place::Settings);
	wait_until(&mut cx, window, "the first minute to be saved", |_| seconds() == Some(60.));

	let _back = clock::hold_on_this_thread(opened + MINUTE + AWAY);
	go(&mut cx, Place::Mock { space: space_id.clone().into(), mock: mock_id.clone().into() });
	let _left_again = clock::hold_on_this_thread(opened + 2 * MINUTE + AWAY);
	go(&mut cx, Place::Settings);
	wait_until(&mut cx, window, "the second minute to be saved", |_| seconds().is_some_and(|saved| saved > 60.));
	assert_eq!(seconds(), Some(120.), "the time on another page was counted");

	let _quit = clock::hold_on_this_thread(opened + 2 * MINUTE + 2 * AWAY);
	cx.update(|cx| cx.shutdown());
	assert_eq!(seconds(), Some(120.), "the time on another page was counted at the quit");
}

/// The hours a computer slept with the mock open are not time spent on its question, when the page
/// is left right after the wake and when it was open for a while first.
#[test]
fn a_night_asleep_is_not_time_spent_on_a_mocks_question() {
	const NIGHT: i64 = 8 * 60 * 60_000;
	for left_at_once in [true, false] {
		let opened = gs_base::time::parse_date("2026-11-11T22:00:00.000Z").unwrap();
		let _opened = clock::hold_on_this_thread(opened);
		let LiveMock { _scratch, app, space_id, mock_id, mut cx, window, frame } = open_live_mock(json!({ "questions": 1 }), one_text_question());
		wait_until(&mut cx, window, "Running state", |cx| is_running(cx, &frame));
		// Long enough for the page's timed look at the clock.
		let run_timers = |cx: &mut HeadlessAppContext| {
			cx.background_executor.advance_clock(Duration::from_secs(5));
			cx.run_until_parked();
		};

		let _asleep = clock::hold_on_this_thread(opened + 30_000);
		run_timers(&mut cx);
		let _awake = clock::hold_on_this_thread(opened + 30_000 + NIGHT);
		if !left_at_once {
			run_timers(&mut cx);
		}
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
		let seconds = || saved_answer(&app, &space_id, &mock_id)["seconds"].as_f64();
		wait_until(&mut cx, window, "the time to be saved", |_| seconds().is_some_and(|saved| saved > 0.));
		assert_eq!(seconds(), Some(30.), "the night was counted (left at once: {left_at_once})");
	}
}

/// A run whose code was edited meanwhile shows its results, as results of the older code. One whose
/// code was erased by Start over meanwhile shows none.
#[test]
fn a_run_that_ends_after_an_edit_says_its_results_are_older() {
	let question = json!([{
		"id": "q1",
		"title": "Add two numbers",
		"statement": "Return `a + b`.",
		"kind": "code",
		"fn": { "name": "add", "params": ["a", "b"] },
		"examples": [{ "args": "[1,2]", "expected": "3" }]
	}]);
	let mut live = open_live_mock(json!({ "questions": 1 }), question);
	wait_for_state(&mut live, MockState::Running);
	on_page(&mut live, |page, cx| page.run_examples(cx));
	let editor = on_page(&mut live, |page, _| page.code_editor.clone());
	live.cx.update_window(live.window, |_, window, cx| editor.update(cx, |editor, cx| editor.replace_all("// Not yet.", window, cx))).unwrap();
	wait_for(&mut live, "the run to end", |page| !page.running_examples);
	settle(&mut live.cx, live.window);
	let said = live.cx.update_window(live.window, |_, window, _| window.try_find(ElementId::Name(format!("txt:mock:{OUTDATED}").into())).is_some()).unwrap();
	assert!(said, "the results of the older code are shown as if they were of the code on the page");

	on_page(&mut live, |page, cx| {
		page.run_examples(cx);
		page.start_over_code(cx);
	});
	wait_for(&mut live, "the second run to end", |page| !page.running_examples);
	assert!(on_page(&mut live, |page, _| page.run_outcomes.is_empty()), "Start over during a run brought the results of the erased code back");
	on_page(&mut live, |page, cx| page.run_examples(cx));
	wait_for(&mut live, "the run after Start over", |page| !page.running_examples);
	assert!(!on_page(&mut live, |page, _| page.run_outcomes.is_empty()), "the run after Start over shows no results");
}

/// The time a timed mock's start page was open before Start is not time spent on its first question.
#[test]
fn time_on_the_start_page_is_not_time_spent_on_the_first_question() {
	const WAITED: i64 = 20 * 60_000;
	let opened = gs_base::time::parse_date("2026-11-11T10:00:00.000Z").unwrap();
	let _opened = clock::hold_on_this_thread(opened);
	let LiveMock { _scratch, app, space_id, mock_id, mut cx, window, frame } = open_live_mock(json!({ "questions": 1, "minutes": 30 }), one_text_question());
	wait_until(&mut cx, window, "Ready state", |cx| cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().is_some_and(|v| v.mock.state == MockState::Ready)));

	let _started = clock::hold_on_this_thread(opened + WAITED);
	let page = cx.update(|cx| frame.read(cx).mock().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.start_mock(cx)));
	wait_until(&mut cx, window, "Running state", |cx| is_running(cx, &frame) && cx.update(|cx| !page.read(cx).action_busy));

	let _left = clock::hold_on_this_thread(opened + WAITED + 5_000);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	let seconds = || saved_answer(&app, &space_id, &mock_id)["seconds"].as_f64();
	wait_until(&mut cx, window, "the time to be saved", |_| seconds().is_some_and(|saved| saved > 0.));
	assert_eq!(seconds(), Some(5.), "the wait on the start page was counted");
}

/// A removed mock is no place to go back to, removed from its own page or from its deadline's.
#[test]
fn back_never_opens_a_removed_mock() {
	for from_deadline in [false, true] {
		let LiveMock { _scratch, app: _app, space_id, mock_id, mut cx, window, frame } = open_live_mock(json!({ "questions": 1 }), one_text_question());
		wait_until(&mut cx, window, "Running state", |cx| is_running(cx, &frame));
		let mock = Place::Mock { space: space_id.into(), mock: mock_id.clone().into() };
		let deadline = Place::Deadline(cx.update(|cx| frame.read(cx).mock().read(cx).view.ready().and_then(|view| view.deadline_id.clone())).unwrap());
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(mock, cx)));
		settle(&mut cx, window);
		wait_until(&mut cx, window, "the mock again", |cx| is_running(cx, &frame));

		let mocks_listed = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).deadline_detail().read(cx).detail().map(|detail| detail.mocks.len()));
		if from_deadline {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.go(deadline.clone(), cx)));
			wait_until(&mut cx, window, "the deadline's mock", |cx| mocks_listed(cx) == Some(1));
			let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.confirm_remove_mock(mock_id.into(), cx)));
		} else {
			let page = cx.update(|cx| frame.read(cx).mock().clone());
			cx.update(|cx| page.update(cx, |page, cx| page.remove_mock(cx)));
		}
		wait_until(&mut cx, window, "the deadline without the mock", |cx| mocks_listed(cx) == Some(0));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), deadline);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.back(cx)));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings, "Back did not skip the removed mock (removed from its deadline: {from_deadline})");
	}
}

fn capture_review_screenshots() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), with_data, mock_place());
	prepare_running_text(&mut cx, window, &frame);
	headless::save_picture(&mut cx, window, "mock-running-1500");

	prepare_running_code(&mut cx, window, &frame);
	headless::save_picture(&mut cx, window, "mock-code-examples-1500");

	prepare_results(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("mock", "wrote-q1"));
	headless::save_picture(&mut cx, window, "mock-results-1500");
}
