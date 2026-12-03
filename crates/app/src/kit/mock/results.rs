//! Graded mock results (`MockState::Graded`): score summary card (`N of M right`, time used,
//! pauses), per-question feedback rendered with `TeacherText`, collapsible "What you wrote" via
//! `kit::fold::fold`, and "Go over it with <teacher>" launching a real review lesson.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::derive::mock::{ResultVerdict, pause_line, spent_text, used_line};
use crate::kit::fold::{FoldSpec, fold};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::mock::MockPage;
use crate::records::lesson_start::LessonStartState;
use crate::records::mock::{MockQuestion, MockViewRecord, QuestionBody};

const SIDE_BY_SIDE_MIN: f32 = 900.;

/// Draws the graded mock results view in `v0.6.83` `.lh-sheet` style with DotGothic16 score block.
pub(crate) fn mock_results(
	page: &Entity<MockPage>,
	view: &MockViewRecord,
	(teacher, space_color): (&str, Option<usize>),
	lesson_start: &LessonStartState,
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let wide = room.size.width >= px(SIDE_BY_SIDE_MIN);
	let side_pad = cx.look().tokens.space.page_side.at(room.width);
	let scroll = page.read(cx).page_scroll.clone();
	let summary = summary_card(view, lesson_start, space_color, wide, cx);
	let list = questions_list(page, view, teacher, lesson_start, space_color, window, cx);
	let layout: AnyElement = if wide {
		h_flex()
			.w_full()
			.max_w(px(1080.))
			.items_start()
			.gap(px(24.))
			.child(div().flex_1().min_w_0().child(list))
			.child(summary)
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(summary).child(list).into_any_element()
	};
	v_flex()
		.id(reg(&format!("scroll:mock:{}", room.width.name())))
		.size_full()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side_pad)
		.pt(px(24.))
		.pb(px(64.))
		.items_center()
		.child(layout)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

fn summary_card(view: &MockViewRecord, lesson_start: &LessonStartState, space_color: Option<usize>, wide: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mock = &view.mock;
	let solved = format!("{} of {} right", mock.solved_count, mock.questions.len());
	let used = mock.minutes_used.map(|m| Words::new(used_line(m, mock.format_minutes), Role::Ui, tokens.text.two).named("mock", "used"));
	let pauses = pause_line(mock.pause_count, mock.pause_seconds()).map(|line| Words::new(line, Role::Ui, tokens.text.two).named("mock", "pauses").wraps());
	let err = lesson_start.error.as_ref().map(|msg| Words::new(msg.clone(), Role::Ui, tokens.status.wrong).named("mock", "go-over-error").wraps());
	let score_block = div()
		.id(gpui_kit::ElementId::Name("txt:mock:solved".into()))
		.w_full()
		.font_family(tokens.fonts.pixel)
		.text_size(px(32.))
		.line_height(px(38.))
		.text_color(tokens.text.one)
		.child(solved)
		.test_support();
	sheet(space_color, cx)
		.id(reg("mock:summary"))
		.when(wide, |el| el.w(px(292.)).flex_none())
		.when(!wide, |el| el.w_full())
		.flex()
		.flex_col()
		.p(px(24.))
		.gap(px(8.))
		.child(score_block)
		.children(used)
		.children(pauses)
		.children(err)
		.test_support()
		.into_any_element()
}

fn questions_list(
	page: &Entity<MockPage>,
	view: &MockViewRecord,
	teacher: &str,
	lesson_start: &LessonStartState,
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mock = &view.mock;
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.flex_wrap()
		.items_baseline()
		.justify_between()
		.gap(px(8.))
		.child(Words::new(format!("How Mock {} went", mock.n), Role::Display, tokens.text.one).named("mock", "results-title"))
		.children(mock.ended_day_label.clone().map(|day| Words::new(day, Role::Count, tokens.text.two).named("mock", "ended-day")));
	let cards: Vec<AnyElement> = mock
		.questions
		.iter()
		.enumerate()
		.map(|(i, q)| question_card(page, view, (q, i + 1), (teacher, lesson_start, space_color), window, cx))
		.collect();
	v_flex().id(reg("mock:results")).w_full().gap(px(16.)).child(head).children(cards).test_support().into_any_element()
}

fn question_card(
	page: &Entity<MockPage>,
	view: &MockViewRecord,
	(q, number): (&MockQuestion, usize),
	(teacher, lesson_start, space_color): (&str, &LessonStartState, Option<usize>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let mock = &view.mock;
	let verdict = mock.verdict_of(&q.id);
	let answer = mock.answers.get(&q.id);
	let grade = mock.grades.as_ref().and_then(|g| g.get(&q.id));
	let (feedback_entity, wrote_open) = {
		let state = page.read(cx);
		(state.feedback_entity(&q.id).cloned(), state.wrote_open.contains(&q.id))
	};
	let tokens = &cx.look().tokens;
	let verdict_color = match verdict {
		ResultVerdict::Right => tokens.status.right,
		ResultVerdict::Blank => tokens.text.two,
		ResultVerdict::Partly | ResultVerdict::Wrong => tokens.status.wrong,
	};
	let spent = answer
		.filter(|a| a.seconds > 0.0)
		.map(|a| Words::new(spent_text(a.seconds), Role::Count, tokens.text.two).named("mock", &format!("spent-{}", q.id)));
	let badge = div()
		.size(px(32.))
		.flex_none()
		.rounded(tokens.radius.block)
		.border_2()
		.border_color(tokens.text.one)
		.flex()
		.items_center()
		.justify_center()
		.child(Words::new(format!("{number}"), Role::Count, tokens.text.one).named("mock", &format!("num-{}", q.id)));
	let header = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(12.))
		.child(badge)
		.child(div().flex_1().min_w(px(140.)).child(Words::new(q.title.clone(), Role::Section, tokens.text.one).named("mock", &format!("title-{}", q.id)).wraps()))
		.child(Words::new(verdict.word(), Role::Key, verdict_color).named("mock", &format!("verdict-{}", q.id)))
		.children(spent);
	let feedback = grade.filter(|g| !g.feedback.is_empty()).map(|g| match feedback_entity {
		Some(entity) => in_role(Role::Reading, tokens.text.one, cx).w_full().child(entity).into_any_element(),
		None => Words::new(g.feedback.clone(), Role::Body, tokens.text.one).named("mock", &format!("feedback-{}", q.id)).wraps().into_any_element(),
	});
	let wrote = answer.filter(|a| !a.text.trim().is_empty()).map(|a| {
		let label: SharedString = match (&q.body, a.language) {
			(QuestionBody::Code { .. }, Some(lang)) => format!("What you wrote in {}", lang.label()).into(),
			_ => SharedString::from("What you wrote"),
		};
		let is_code = matches!(q.body, QuestionBody::Code { .. });
		let (block_radius, well_bg, border, text_one) = {
			let tokens = &cx.look().tokens;
			(tokens.radius.block, tokens.surface.page, tokens.surface.border, tokens.text.one)
		};
		let body = div()
			.w_full()
			.mt(px(6.))
			.px(px(12.))
			.py(px(10.))
			.rounded(block_radius)
			.bg(well_bg)
			.border_1()
			.border_color(border)
			.child(Words::new(a.text.clone(), if is_code { Role::Code } else { Role::Body }, text_one).named("mock", &format!("wrote-body-{}", q.id)).wraps());
		let toggle_page = page.clone();
		let qid = q.id.clone();
		let spec = FoldSpec {
			page: "mock",
			thing: format!("wrote-{}", q.id).into(),
			motion_key: format!("mock-wrote:{}:{}", mock.id, q.id).into(),
			title: label,
			count: None,
			open: wrote_open,
			card: false,
		};
		fold(spec, body, move |_, _, cx| toggle_page.update(cx, |m, cx| m.toggle_wrote(qid.clone(), cx)), window, cx)
	});
	let busy_here = lesson_start.busy_on.as_deref() == Some(q.id.as_str());
	let any_busy = lesson_start.busy_on.is_some();
	let go_label = if busy_here { format!("Opening with {teacher}...") } else { format!("Go over it with {teacher}") };
	let go_page = page.clone();
	let qid = q.id.clone();
	let mut go_key = keys::plain("mock", &format!("go-over-{}", q.id), go_label, cx);
	if any_busy {
		go_key = go_key.opacity(0.6);
	} else {
		go_key = go_key.on_click(move |_, _, cx| go_page.update(cx, |m, cx| m.go_over(qid.clone(), cx)));
	}
	sheet(space_color, cx)
		.id(reg(&format!("mock:result-{}", q.id)))
		.w_full()
		.flex()
		.flex_col()
		.p(px(20.))
		.gap(px(12.))
		.child(header)
		.children(feedback)
		.children(wrote)
		.child(h_flex().pt(px(2.)).child(go_key))
		.test_support()
		.into_any_element()
}
