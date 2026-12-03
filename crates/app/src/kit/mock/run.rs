//! Mock active-taking states (`Running` and `Paused`): exam stepper bar, split Question/Answer
//! view (responsive vertical stack at narrow widths), prose/math writing textarea, syntax-colored
//! code editor with JavaScript/Python segmented choice (no Vim switch) and local Run examples.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::{Editor, Textarea};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, Pixels, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::mocks::mock::MockLanguage;
use gs_core::mocks::mock_run::run_file;

use crate::kit::corner_room;
use crate::derive::mock::{CodeFn, MockExample, example_call, example_line};
use crate::kit::choice::{ChoiceOption, segmented_on_page};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::mock::MockPage;
use crate::records::mock::{MockQuestion, MockViewRecord, QuestionBody, RunOutcomeRecord};

const SPLIT_MIN_WIDTH: f32 = 840.;
const CODE_EDITOR_HEIGHT: f32 = 250.;

/// Draws the paused mock veil with "Resume".
pub(crate) fn mock_paused(page: &Entity<MockPage>, view: &MockViewRecord, space_color: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (busy, error) = {
		let state = page.read(cx);
		(state.action_busy, state.action_error.clone())
	};
	let resume_page = page.clone();
	let mut resume = keys::main("mock", "resume", if busy { "Resuming..." } else { "Resume" }, cx);
	if busy {
		resume = resume.opacity(0.6);
	} else {
		resume = resume.on_click(move |_, _, cx| resume_page.update(cx, MockPage::toggle_pause));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named("mock", "paused-error").wraps());
	sheet(space_color, cx)
		.id(reg("mock:paused"))
		.w_full()
		.max_w(px(520.))
		.flex()
		.flex_col()
		.p(px(28.))
		.gap(px(14.))
		.child(Words::new(format!("Mock {} is paused", view.mock.n), Role::Display, tokens.text.one).named("mock", "paused-title").wraps())
		.child(
			Words::new("The questions are hidden and nothing is saved until you resume.", Role::Body, tokens.text.two)
				.named("mock", "paused-note")
				.wraps(),
		)
		.child(h_flex().pt(px(4.)).child(resume))
		.children(err)
		.test_support()
		.into_any_element()
}

/// Draws a running mock exam: `#000000` exam bar plus responsive `.lh-sheet` Question / Answer workspace.
pub(crate) fn mock_run(page: &Entity<MockPage>, view: &MockViewRecord, teacher: &str, space_color: Option<usize>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let split = room.size.width >= px(SPLIT_MIN_WIDTH);
	let side = cx.look().tokens.space.page_side.at(room.width);
	let bar = exam_bar(page, view, side, cx);
	let (at, question, work) = {
		let state = page.read(cx);
		(state.at, state.current_question().cloned(), state.current_work().cloned())
	};
	let Some((question, work)) = question.zip(work) else {
		return v_flex().size_full().child(bar).into_any_element();
	};
	let q_panel = question_panel(page, &question, at + 1, teacher, space_color, split, cx);
	let a_panel = answer_panel(page, view, (&question, &work), (teacher, space_color, split), window, cx);
	let body: AnyElement = if split {
		let left_w = (f32::from(room.size.width) * 0.42).clamp(320., 490.);
		h_flex()
			.id(reg_fills(&format!("mock:{}", room.width.name()), "question and answer columns fill the mock workspace"))
			.flex_1()
			.min_h_0()
			.w_full()
			.gap(px(24.))
			.px(side)
			.pt(px(16.))
			.pb(px(16.) + corner_room::height(cx))
			.child(div().w(px(left_w)).h_full().min_h_0().flex_none().child(q_panel))
			.child(div().flex_1().min_w_0().h_full().min_h_0().child(a_panel))
			.test_support()
			.into_any_element()
	} else {
		let scroll = page.read(cx).page_scroll.clone();
		v_flex()
			.id(reg(&format!("scroll:mock:{}", room.width.name())))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(&scroll)
			.px(side)
			.pt(px(16.))
			.pb(px(28.) + corner_room::height(cx))
			.gap(px(20.))
			.child(q_panel)
			.child(a_panel)
			.test_support()
			.into_any_element()
	};
	v_flex().size_full().min_h_0().child(bar).child(body).into_any_element()
}

fn exam_bar(page: &Entity<MockPage>, view: &MockViewRecord, side: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let (at, busy, submitted_flags) = {
		let state = page.read(cx);
		let flags: Vec<bool> = view.mock.questions.iter().map(|q| state.works.get(&q.id).is_some_and(|w| w.submitted)).collect();
		(state.at, state.action_busy, flags)
	};
	let pills = view.mock.questions.iter().enumerate().map(|(i, q)| {
		let picked = i == at;
		let done = submitted_flags.get(i).copied().unwrap_or(false);
		let nav_page = page.clone();
		let fg = if picked { bar.fill } else { bar.ink };
		let check_color = if picked { bar.fill } else { bar.right };
		let check = done.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(check_color));
		let mut key = Key::new(ctl("mock", &format!("q-{}", i + 1)), KeyKind::Bar)
			.selected(picked)
			.h(px(32.))
			.min_w(px(32.))
			.px(px(8.))
			.gap(px(4.))
			.justify_center()
			.corner(tokens.radius.block)
			.border_2()
			.border_color(bar.ink)
			.tip(SharedString::from(q.title.clone()))
			.child(Words::new(format!("{}", i + 1), Role::Count, fg).named("mock", &format!("q-{}", i + 1)))
			.children(check)
			.on_click(move |_, _, cx| nav_page.update(cx, |m, cx| m.select_question(i, cx)));
		if picked {
			key = key.fill(bar.ink);
		}
		key
	});
	let pause_key = view.mock.format_minutes.is_some().then(|| {
		let pause_page = page.clone();
		let mut key = Key::new(ctl("mock", "pause"), KeyKind::Bar)
			.h(px(36.))
			.px(px(10.))
			.corner(px(0.))
			.child(Words::new("Pause", Role::Ui, bar.ink).named("mock", "pause"));
		if busy {
			key = key.opacity(0.5);
		} else {
			key = key.on_click(move |_, _, cx| pause_page.update(cx, MockPage::toggle_pause));
		}
		key
	});
	let end_page = page.clone();
	let mut end_key = Key::new(ctl("mock", "end"), KeyKind::Bar)
		.h(px(36.))
		.px(px(10.))
		.corner(px(0.))
		.child(Words::new("End mock", Role::Ui, bar.ink).named("mock", "end"));
	if busy {
		end_key = end_key.opacity(0.5);
	} else {
		end_key = end_key.on_click(move |_, window, cx| end_page.update(cx, |m, cx| m.open_end_confirm(window, cx)));
	}
	h_flex()
		.id(reg("mock:bar"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(10.))
		.px(side)
		.py(px(8.))
		.bg(bar.fill)
		.border_b_1()
		.border_color(bar.border)
		.child(h_flex().flex_wrap().items_center().gap(px(6.)).children(pills))
		.child(h_flex().flex_none().items_center().gap(px(4.)).children(pause_key).child(end_key))
		.test_support()
		.into_any_element()
}

fn question_panel(page: &Entity<MockPage>, question: &MockQuestion, number: usize, teacher: &str, space_color: Option<usize>, split: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let statement = page.read(cx).statement_entity(&question.id).cloned();
	let statement_el = match statement {
		Some(entity) => in_role(Role::Reading, tokens.text.one, cx).w_full().child(entity).into_any_element(),
		None => Words::new(question.statement.clone(), Role::Body, tokens.text.one).named("mock", "statement").wraps().into_any_element(),
	};
	let examples: Vec<AnyElement> = match &question.body {
		QuestionBody::Code { fn_spec, examples } => examples.iter().enumerate().map(|(i, ex)| example_well(fn_spec, ex, i, cx)).collect(),
		QuestionBody::Text => Vec::new(),
	};
	let content = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new(format!("Question {number}: {}", question.title), Role::Display, tokens.text.one).named("mock", "question-title").wraps())
		.child(statement_el)
		.children(examples)
		.child(
			div()
				.pt(px(8.))
				.child(Words::new(format!("{teacher} stays quiet until the mock ends."), Role::Ui, tokens.text.three).named("mock", "quiet-note").wraps()),
		);
	if split {
		let scroll = page.read(cx).question_scroll.clone();
		sheet(space_color, cx)
			.id(reg("scroll:mock-question"))
			.size_full()
			.min_h_0()
			.flex()
			.flex_col()
			.overflow_y_scroll()
			.track_scroll(&scroll)
			.p(px(24.))
			.child(content)
			.test_support()
			.into_any_element()
	} else {
		sheet(space_color, cx)
			.id(reg("mock:question"))
			.w_full()
			.flex()
			.flex_col()
			.p(px(20.))
			.child(content)
			.test_support()
			.into_any_element()
	}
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
				.px(px(12.))
				.py(px(8.))
				.rounded(tokens.radius.block)
				.bg(tokens.surface.page)
				.border_1()
				.border_color(tokens.surface.border)
				.child(Words::new(call, Role::Code, tokens.text.one).named("mock", &format!("example-{}", idx + 1)).wraps()),
		)
		.into_any_element()
}

fn answer_panel(
	page: &Entity<MockPage>,
	view: &MockViewRecord,
	(question, work): (&MockQuestion, &crate::derive::mock::Work),
	(teacher, space_color, split): (&str, Option<usize>, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let body: AnyElement = match &question.body {
		QuestionBody::Code { examples, .. } => code_answer(page, (question, examples), (work.language, teacher, split), window, cx),
		QuestionBody::Text => text_answer(page, split, window, cx),
	};
	let foot = answer_footer(page, view.mock.questions.len(), work.submitted, cx);
	let box_el = sheet(space_color, cx)
		.id(reg_fills("mock:answer", "answer column holds the writing or code workspace"))
		.w_full()
		.flex()
		.flex_col()
		.when(split, |el| el.h_full().min_h_0())
		.overflow_hidden()
		.child(body)
		.child(foot)
		.test_support();
	box_el.into_any_element()
}

fn text_answer(page: &Entity<MockPage>, split: bool, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let input = page.read(cx).text_input.clone();
	let focused = input.read(cx).focus_handle(cx).is_focused(window);
	let border = if focused { tokens.ring.color } else { tokens.surface.edge };
	let textarea = Textarea::new(&input)
		.appearance(false)
		.font_family(tokens.fonts.ui)
		.text_size(tokens.type_.talk.size)
		.line_height(tokens.type_.talk.line)
		.text_color(tokens.text.one);
	v_flex()
		.id(reg_fills("mock:text-well", "written answer box fills the available workspace height"))
		.w_full()
		.when(split, |el| el.flex_1().min_h_0())
		.p(px(16.))
		.child(
			div()
				.id(ctl("mock", "text-answer"))
				.w_full()
				.when(split, |el| el.flex_1().min_h_0())
				.min_h(px(220.))
				.p(px(12.))
				.rounded(tokens.radius.field)
				.bg(tokens.surface.page)
				.border_1()
				.border_color(border)
				.child(textarea)
				.test_support(),
		)
		.test_support()
		.into_any_element()
}

fn code_answer(
	page: &Entity<MockPage>,
	(question, examples): (&MockQuestion, &[MockExample]),
	(language, teacher, split): (MockLanguage, &str, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (editor, confirm_start_over, running, outcome) = {
		let state = page.read(cx);
		(
			state.code_editor.clone(),
			state.confirm_start_over,
			state.running_examples,
			state.run_outcomes.get(&(question.id.clone(), language.as_str())).cloned(),
		)
	};
	let tools = code_tools(page, language, confirm_start_over, window, cx);
	let tokens = &cx.look().tokens;
	let editor_well = div()
		.id(ctl("mock", "code-editor"))
		.w_full()
		.px(px(12.))
		.pb(px(12.))
		.child(
			div()
				.w_full()
				.rounded(tokens.radius.field)
				.bg(tokens.surface.page)
				.border_1()
				.border_color(tokens.surface.edge)
				.p(px(6.))
				.child(
					Editor::new(&editor)
						.h(px(CODE_EDITOR_HEIGHT))
						.appearance(false)
						.bordered(false)
						.font_family(tokens.fonts.mono)
						.text_size(px(14.)),
				),
		)
		.test_support();
	let run_panel = examples_panel(page, examples, running, outcome.as_ref(), teacher, cx);
	let inner = v_flex().w_full().child(tools).child(editor_well).child(run_panel);
	if split {
		div().id(reg("scroll:mock-code")).w_full().flex_1().min_h_0().overflow_y_scroll().child(inner).test_support().into_any_element()
	} else {
		inner.into_any_element()
	}
}

fn code_tools(page: &Entity<MockPage>, language: MockLanguage, confirm_start_over: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let lang_page = page.clone();
	let picked = MockLanguage::ALL.iter().position(|l| *l == language).unwrap_or(0);
	let options: Vec<ChoiceOption> = MockLanguage::ALL
		.iter()
		.map(|l| ChoiceOption { id: format!("lang-{}", l.as_str()).into(), label: l.label().into() })
		.collect();
	let switcher = segmented_on_page(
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
			.child(keys::danger("mock", "start-over-yes", "Erase", cx).on_click(move |_, _, cx| yes_page.update(cx, MockPage::start_over_code)))
			.child(keys::quiet("mock", "start-over-keep", "Keep", cx).on_click(move |_, _, cx| keep_page.update(cx, |m, cx| m.set_confirm_start_over(false, cx))))
			.into_any_element()
	} else {
		let ask_page = page.clone();
		keys::quiet("mock", "start-over", "Start over", cx)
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
		.py(px(10.))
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
	teacher: &str,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let run_page = page.clone();
	let mut run_key = keys::plain("mock", "run-examples", if running { "Running..." } else { "Run examples" }, cx);
	if running {
		run_key = run_key.opacity(0.6);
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
			.rounded(tokens.radius.block)
			.bg(tokens.surface.page)
			.border_1()
			.border_color(tokens.surface.border)
			.child(Words::new(msg.clone(), Role::Code, tokens.status.wrong).named("mock", "run-error").wraps())
	});
	let rows: Vec<AnyElement> = outcome
		.map(|o| {
			o.examples
				.iter()
				.enumerate()
				.map(|(i, ex)| {
					let expected = examples.get(i).map_or("", |e| e.expected.as_str());
					let detail = example_line(ex.returned.as_deref(), ex.error.as_deref(), ex.passed, expected);
					let status_color = if ex.passed { tokens.status.right } else { tokens.status.wrong };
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
					.rounded(tokens.radius.block)
					.bg(tokens.surface.page)
					.border_1()
					.border_color(tokens.surface.border)
					.child(Words::new(text.clone(), Role::Code, tokens.text.one).named("mock", "run-printed").wraps()),
			)
	});
	v_flex()
		.id(reg("mock:examples"))
		.w_full()
		.px(px(14.))
		.py(px(12.))
		.gap(px(10.))
		.border_t_1()
		.border_color(tokens.surface.border)
		.bg(tokens.surface.sheet)
		.child(header)
		.children(err)
		.children(rows)
		.children(printed)
		.test_support()
		.into_any_element()
}

fn answer_footer(page: &Entity<MockPage>, total_questions: usize, submitted: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let error = page.read(cx).action_error.clone();
	let err = error.map(|msg| div().flex_1().min_w(px(140.)).child(Words::new(msg, Role::Ui, tokens.status.wrong).named("mock", "run-action-error").wraps()));
	let skip = (total_questions > 1).then(|| {
		let skip_page = page.clone();
		keys::quiet("mock", "skip", if submitted { "Next question" } else { "Skip for now" }, cx)
			.on_click(move |_, _, cx| skip_page.update(cx, MockPage::skip_question))
	});
	let submit_page = page.clone();
	let mut submit = keys::main("mock", "submit", if submitted { "Submitted" } else { "Submit answer" }, cx);
	if submitted {
		submit = submit.opacity(0.5);
	} else {
		submit = submit.on_click(move |_, window, cx| submit_page.update(cx, |m, cx| m.submit_current(window, cx)));
	}
	h_flex()
		.id(reg("mock:actions"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.justify_end()
		.gap(px(10.))
		.px(px(16.))
		.py(px(12.))
		.children(err)
		.children(skip)
		.child(submit)
		.test_support()
		.into_any_element()
}
