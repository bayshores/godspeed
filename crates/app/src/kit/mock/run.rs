//! One Window Mock exam active-taking states (`Running` and `Paused`):
//! - Centered single column (`760 px` max width) with question number pills (`1 ✓`, the active
//!   one lit), serif question title, statement (`TeacherText` with tables/math),
//!   rounded answer writing well (or code editor + language switcher + Run examples), and foot
//!   with `"<Teacher> stays quiet until the mock ends."` and one `Next question` tile, lit until
//!   every question has something written, when `End mock` is the lit tile instead.
//! - Top bar holds `<MM:SS> left`, `Pause` while it runs, and `End mock` until the foot's lit one
//!   shows (no secondary exam bar).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Editor;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::mocks::mock::MockLanguage;
use gs_core::mocks::mock_run::run_file;

use super::CARD_W;
use crate::derive::mock::{CodeFn, MockExample, example_call, example_line};
use crate::kit::rise_in::rise_in;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::corner_room;
use crate::kit::field::{area_box, typing_glass};
use crate::kit::glass;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::fill::sliding_pick;
use crate::pages::mock::MockPage;
use crate::records::mock::{MockQuestion, MockViewRecord, QuestionBody, RunOutcomeRecord};

const MOCK_MAX_W: f32 = 760.;
const CODE_EDITOR_HEIGHT: f32 = 250.;

/// Draws the paused mock veil with `Resume` as the lit tile.
pub(crate) fn mock_paused(page: &Entity<MockPage>, view: &MockViewRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (busy, error) = {
		let state = page.read(cx);
		(state.action_busy, state.action_error.clone())
	};
	let resume_page = page.clone();
	let label = if busy { "Resuming…" } else { "Resume" };
	let mut resume = keys::main("mock", "resume", label, cx).px(px(20.));
	if busy {
		resume = resume.disabled(true);
	} else {
		resume = resume.on_click(move |_, _, cx| resume_page.update(cx, MockPage::toggle_pause));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named("mock", "paused-error").wraps());
	sheet(cx)
		.id(reg("mock:paused"))
		.w_full()
		.max_w(px(CARD_W))
		.flex()
		.flex_col()
		.p(px(28.))
		.gap(px(14.))
		.child(Words::new(format!("Mock {} is paused", view.mock.n), Role::Display, tokens.text.one).named("mock", "paused-title").wraps())
		.child(
			Words::new("The clock is stopped and your answers are saved. The questions stay hidden until you resume.", Role::Body, tokens.text.two)
				.named("mock", "paused-note")
				.wraps(),
		)
		.child(h_flex().pt(px(4.)).child(resume))
		.children(err)
		.test_support()
		.into_any_element()
}

/// Draws a running mock exam in a clean centered single column (`760 px` max width).
pub(crate) fn mock_run(page: &Entity<MockPage>, view: &MockViewRecord, teacher: &str, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let (question, work, scroll, all_answered) = {
		let state = page.read(cx);
		(state.current_question().cloned(), state.current_work().cloned(), state.page_scroll.clone(), state.all_answered(cx))
	};
	let Some((question, work)) = question.zip(work) else {
		return div().size_full().into_any_element();
	};

	let pills = question_pills(page, view, window, cx);
	let q_block = question_block(page, &question, cx);
	let a_block = match &question.body {
		QuestionBody::Code { examples, .. } => code_answer(page, (&question, examples), (work.language, teacher), window, cx),
		QuestionBody::Text => text_answer(page, window, cx),
	};
	let foot = answer_footer(page, view.mock.questions.len(), all_answered, teacher, cx);

	let column = v_flex()
		.id(reg("mock:column"))
		.w_full()
		.max_w(px(MOCK_MAX_W))
		.mx_auto()
		.gap(px(20.))
		.child(pills)
		.child(q_block)
		.child(a_block)
		.child(foot)
		.test_support();
	let column = rise_in(column, "mock:run", window, cx);

	v_flex()
		.id(reg(&format!("scroll:mock:{}", room.width.name())))
		.size_full()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side)
		.pt(px(32.))
		.pb(px(48.) + corner_room::height(cx))
		.child(column)
		.test_support()
		.into_any_element()
}

/// The question numbers, glass tiles with a check once something is written. The one shown is a pick in a set,
/// so it sits on the set's sliding pick, as a segmented pick's does, never lit.
fn question_pills(page: &Entity<MockPage>, view: &MockViewRecord, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let radius = tokens.radius.key;
	let (at, answered_flags) = {
		let state = page.read(cx);
		let flags: Vec<bool> = view.mock.questions.iter().map(|q| state.is_answered(q, cx)).collect();
		(state.at, flags)
	};
	let pills: Vec<AnyElement> = view.mock.questions.iter().enumerate().map(|(i, q)| {
		let picked = i == at;
		let done = answered_flags.get(i).copied().unwrap_or(false);
		let nav_page = page.clone();
		let kind = KeyKind::Tile;
		let check = done.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(if picked { tokens.text.one } else { tokens.status.right }));
		Key::new(ctl("mock", &format!("q-{}", i + 1)), kind)
			.role(gpui_kit::Role::Tab)
			.aria_label(format!("Question {}, {}{}", i + 1, q.title, if done { ", answered" } else { "" }))
			.slid(picked)
			.h(tokens.size.key)
			.min_w(tokens.size.key)
			.px(px(12.))
			.gap(px(5.))
			.justify_center()
			.tip(SharedString::from(q.title.clone()))
			.child(Words::new(format!("{}", i + 1), Role::Count, tokens.text.one).named("mock", &format!("q-{}", i + 1)))
			.children(check)
			.on_click(move |_, _, cx| nav_page.update(cx, |m, cx| m.select_question(i, cx)))
			.into_any_element()
	}).collect();
	let numbers = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(pills);
	div().id(reg("mock:pills")).w_full().child(sliding_pick("mock:numbers", numbers, (!view.mock.questions.is_empty()).then_some(at), radius, window, cx)).test_support().into_any_element()
}

fn question_block(page: &Entity<MockPage>, question: &MockQuestion, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let statement = page.read(cx).statement_entity(&question.id).cloned();
	let statement_el = match statement {
		Some(entity) => in_role(Role::Reading, tokens.text.one, cx).w_full().child(entity).into_any_element(),
		None => Words::new(question.statement.clone(), Role::Reading, tokens.text.one).named("mock", "statement").wraps().into_any_element(),
	};
	let examples: Vec<AnyElement> = match &question.body {
		QuestionBody::Code { fn_spec, examples } => examples.iter().enumerate().map(|(i, ex)| example_well(fn_spec, ex, i, cx)).collect(),
		QuestionBody::Text => Vec::new(),
	};
	v_flex()
		.id(reg("mock:question"))
		.w_full()
		.gap(px(14.))
		.child(Words::new(question.title.clone(), Role::Ask, tokens.text.one).named("mock", "question-title").wraps())
		.child(statement_el)
		.children(examples)
		.test_support()
		.into_any_element()
}

fn example_well(fn_spec: &CodeFn, ex: &MockExample, idx: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let call = format!("{}\nreturns {}", example_call(fn_spec, &ex.args), ex.expected);
	v_flex()
		.w_full()
		.gap(px(4.))
		.child(Words::new(format!("Example {}", idx + 1), Role::Ui, tokens.text.two).named("mock", &format!("example-label-{}", idx + 1)))
		.child(
			div()
				.w_full()
				.px(px(14.))
				.py(px(10.))
				.rounded(tokens.radius.block)
				.bg(tokens.surface.sheet)
				.child(Words::new(call, Role::Code, tokens.text.one).named("mock", &format!("example-{}", idx + 1)).wraps()),
		)
		.into_any_element()
}

fn text_answer(page: &Entity<MockPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let input = page.read(cx).text_input.clone();
	let radius = cx.look().tokens.glass.well.radius;
	area_box(ctl("mock", "text-answer"), "Your answer", &input, (radius, px(16.)), |area| area, window, cx).min_h(px(210.)).test_support().into_any_element()
}

fn code_answer(
	page: &Entity<MockPage>,
	(question, examples): (&MockQuestion, &[MockExample]),
	(language, teacher): (MockLanguage, &str),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (editor, confirm_start_over, running, outcome, outdated) = {
		let state = page.read(cx);
		let (ran, outcome) = state.run_outcomes.get(&(question.id.clone(), language.as_str())).map(|(ran, outcome)| (ran, outcome.clone())).unzip();
		let outdated = ran.is_some_and(|ran| state.works.get(&question.id).is_some_and(|work| work.code_for(language) != ran));
		(state.code_editor.clone(), state.confirm_start_over, state.running_examples, outcome, outdated)
	};
	let tools = code_tools(page, language, confirm_start_over, window, cx);
	let focused = editor.read(cx).focus_handle(cx).is_focused(window);
	let ground = typing_glass(ctl("mock", "code-editor"), focused, cx.look().tokens.field.radius, window, cx);
	let tokens = &cx.look().tokens;
	let editor_well = div()
		.id(ctl("mock", "code-editor"))
		.w_full()
		.px(px(14.))
		.pb(px(14.))
		.child(
			div()
				.w_full()
				.relative()
				.child(glass::backdrop(ground))
				.p(px(8.))
				.child(
					Editor::new(&editor)
						.aria_label("Your code")
						.h(px(CODE_EDITOR_HEIGHT))
						.appearance(false)
						.bordered(false)
						.font_family(tokens.fonts.mono)
						.text_size(tokens.type_.count.size),
				),
		)
		.test_support();
	let run_panel = examples_panel(page, examples, running, outcome.as_ref(), outdated, teacher, cx);
	sheet(cx)
		.id(reg("mock:answer"))
		.w_full()
		.flex()
		.flex_col()
		.overflow_hidden()
		.child(tools)
		.child(editor_well)
		.child(run_panel)
		.test_support()
		.into_any_element()
}

fn code_tools(page: &Entity<MockPage>, language: MockLanguage, confirm_start_over: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let lang_page = page.clone();
	let picked = MockLanguage::ALL.iter().position(|l| *l == language).unwrap_or(0);
	let options: Vec<ChoiceOption> = MockLanguage::ALL
		.iter()
		.map(|l| ChoiceOption { id: format!("lang-{}", l.as_str()).into(), label: l.label().into() })
		.collect();
	let switcher = segmented(
		"mock-language",
		"mock",
		options,
		picked,
		Rc::new(move |idx, _, cx| {
			if let Some(&lang) = MockLanguage::ALL.get(idx) {
				lang_page.update(cx, |m, cx| m.pick_language(lang, cx));
			}
		}),
		window,
		cx,
	);
	let tokens = &cx.look().tokens;
	let start_over: AnyElement = if confirm_start_over {
		let yes_page = page.clone();
		let keep_page = page.clone();
		h_flex()
			.flex_wrap()
			.items_center()
			.gap(px(6.))
			.child(Words::new(format!("Erase your {} code?", language.label()), Role::Ui, tokens.text.two).named("mock", "erase-ask"))
			.child(keys::danger("mock", "start-over-yes", "Erase", cx).on_click(keys::once(move |_, cx| yes_page.update(cx, MockPage::start_over_code))))
			.child(
				Key::new(ctl("mock", "start-over-keep"), KeyKind::Tile)
					.h(tokens.size.key)
					.px(px(14.))
					.child(Words::new("Keep", Role::Key, tokens.text.one).named("mock", "start-over-keep"))
					.on_click(keys::once(move |_, cx| keep_page.update(cx, |m, cx| m.set_confirm_start_over(false, cx)))),
			)
			.into_any_element()
	} else {
		let ask_page = page.clone();
		Key::new(ctl("mock", "start-over"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Start over", Role::Key, tokens.text.one).named("mock", "start-over"))
			.on_click(move |_, _, cx| ask_page.update(cx, |m, cx| m.set_confirm_start_over(true, cx)))
			.into_any_element()
	};
	h_flex()
		.id(reg("mock:code-tools"))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.px(px(14.))
		.py(px(12.))
		.child(Words::new(run_file(language), Role::Code, tokens.text.three).named("mock", "run-file"))
		.child(switcher)
		.child(div().flex_1())
		.child(start_over)
		.test_support()
		.into_any_element()
}

fn examples_panel(
	page: &Entity<MockPage>,
	examples: &[MockExample],
	running: bool,
	outcome: Option<&RunOutcomeRecord>,
	outdated: bool,
	teacher: &str,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let run_page = page.clone();
	let mut run_key = Key::new(ctl("mock", "run-examples"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(14.))
		.child(Words::new(if running { "Running…" } else { "Run examples" }, Role::Key, tokens.text.one).named("mock", "run-examples"));
	if running {
		run_key = run_key.disabled(true);
	} else {
		run_key = run_key.on_click(move |_, _, cx| run_page.update(cx, MockPage::run_examples));
	}
	let header = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(12.))
		.child(run_key)
		.child(
			div().flex_1().min_w(px(200.)).child(
				Words::new(format!("Your code runs on your own computer. {teacher} checks more cases when the mock ends."), Role::Ui, tokens.text.three)
					.named("mock", "run-note")
					.wraps(),
			),
		);
	let err = outcome.and_then(|o| o.error.as_ref()).map(|msg| {
		div()
			.w_full()
			.px(px(12.))
			.py(px(8.))
			.relative()
			.child(pixel::notched_backdrop(tokens.surface.well, None))
			.child(Words::new(msg.clone(), Role::Code, tokens.error_ink()).named("mock", "run-error").wraps())
	});
	let rows: Vec<AnyElement> = outcome
		.map(|o| {
			o.examples
				.iter()
				.enumerate()
				.map(|(i, ex)| {
					let expected = examples.get(i).map_or("", |e| e.expected.as_str());
					let detail = example_line(ex.returned.as_deref(), ex.error.as_deref(), ex.passed, expected);
					let status_color = if ex.passed { tokens.status.right } else { tokens.error_ink() };
					let status_word = if ex.passed { "passed" } else { "not right yet" };
					h_flex()
						.w_full()
						.flex_wrap()
						.items_baseline()
						.gap(px(10.))
						.py(px(4.))
						.child(Words::new(format!("Example {}", i + 1), Role::Ui, tokens.text.one).named("mock", &format!("run-ex-{}", i + 1)))
						.child(div().flex_1().min_w(px(120.)).child(Words::new(detail, Role::Code, tokens.text.two).named("mock", &format!("run-detail-{}", i + 1)).wraps()))
						.child(Words::new(status_word, Role::Ui, status_color).named("mock", &format!("run-status-{}", i + 1)))
						.into_any_element()
				})
				.collect()
		})
		.unwrap_or_default();
	let printed = outcome.and_then(|o| o.printed.as_ref()).map(|text| {
		v_flex()
			.w_full()
			.gap(px(4.))
			.child(Words::new("What your code printed", Role::Ui, tokens.text.two).named("mock", "printed-label"))
			.child(
				div()
					.w_full()
					.px(px(12.))
					.py(px(8.))
					.relative()
					.child(pixel::notched_backdrop(tokens.surface.well, None))
					.child(Words::new(text.clone(), Role::Code, tokens.text.one).named("mock", "run-printed").wraps()),
			)
	});
	v_flex()
		.id(reg("mock:examples"))
		.w_full()
		.px(px(14.))
		.py(px(12.))
		.gap(px(10.))
		.bg(tokens.surface.well)
		.child(header)
		.children(err)
		.children(rows)
		.children(printed)
		// Last, so that an edit moves none of the results.
		.children(outdated.then(|| Words::new("These results are from before your last change.", Role::Ui, tokens.text.three).named("mock", "run-outdated").wraps()))
		.test_support()
		.into_any_element()
}

fn answer_footer(page: &Entity<MockPage>, total_questions: usize, all_answered: bool, teacher: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (error, busy) = {
		let state = page.read(cx);
		(state.action_error.clone(), state.action_busy)
	};
	let quiet_line = Words::new(format!("{teacher} stays quiet until the mock ends."), Role::Ui, tokens.text.three)
		.named("mock", "quiet-note")
		.wraps();
	let err = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named("mock", "run-action-error").wraps());
	let left = v_flex().flex_1().min_w(px(180.)).gap(px(4.)).child(quiet_line).children(err);

	let next = (total_questions > 1).then(|| {
		let next_page = page.clone();
		let key = if all_answered { keys::big(KeyKind::Tile, "mock", "next", "Next question", cx) } else { keys::big_main("mock", "next", "Next question", cx) };
		key.on_click(move |_, _, cx| next_page.update(cx, MockPage::next_question))
	});

	let end = all_answered.then(|| {
		let end_page = page.clone();
		keys::big_main("mock", "end-now", "End mock", cx).disabled(busy).on_click(move |_, _, cx| end_page.update(cx, MockPage::end_mock))
	});

	h_flex()
		.id(reg("mock:actions"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(left)
		.child(h_flex().flex_none().flex_wrap().items_center().gap(px(10.)).children(next).children(end))
		.test_support()
		.into_any_element()
}
