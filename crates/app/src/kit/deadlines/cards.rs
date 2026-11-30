//! Shared cards for the Space Deadlines tab and Deadline detail page:
//! - `deadline_block`: Quiet countdown / `Done` / `was due` tile in the space's color.
//! - `homework_card`: Problems list with numbered status chips, Mark done, and Assignment file picker.
//! - `about_sheet`: "What it's like" rendered Markdown (`TeacherText`) + Ask teacher to rewrite.
//! - `deadline_lessons_card`: Lessons linked to a deadline (shown once there are 2+).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::model::{DETAIL_PAGE, count_block_parts, is_due_soon, is_overdue};
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::meters::{meter, problem_color};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::reading::TeacherText;
use crate::records::deadlines_page::{DeadlineAboutData, FileProblemRecord, SpaceDeadlineRecord};
use crate::records::files::SpaceFile;
use crate::records::progress::LessonRow;

/// Size variant for `deadline_block`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockSize {
	List,
	Head,
}

/// Quiet countdown block on a deadline row or Deadline detail head: time left in the space's
/// color (or pale when more than a week out), "Done" stamp, or "was due" once overdue.
pub(crate) fn deadline_block(page: &'static str, d: &SpaceDeadlineRecord, color_index: usize, now_ms: i64, size: BlockSize, pale: bool, cx: &App) -> AnyElement {
	let id = d.id.as_ref();
	let tokens = &cx.look().tokens;
	let (w, min_h) = match size {
		BlockSize::List => (px(88.), px(78.)),
		BlockSize::Head => (px(112.), px(108.)),
	};
	if d.done {
		return v_flex()
			.w(w)
			.min_h(min_h)
			.flex_none()
			.items_center()
			.justify_center()
			.gap(px(4.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.hover)
			.child(Icon::new(IconName::Check).size(px(16.)).text_color(tokens.spaces[color_index].fill))
			.child(Words::new("Done", Role::Key, tokens.text.two).named(page, &format!("blk-done-{id}")))
			.into_any_element();
	}
	if is_overdue(d, now_ms) {
		return v_flex()
			.w(w)
			.min_h(min_h)
			.flex_none()
			.items_center()
			.justify_center()
			.rounded(tokens.radius.row)
			.bg(tokens.surface.hover)
			.child(Words::new("was due", Role::Key, tokens.status.wrong).named(page, &format!("blk-due-{id}")))
			.into_any_element();
	}
	let (num, unit) = d.due_ms.map(|due| count_block_parts(due, now_ms)).unwrap_or_else(|| ("—".to_owned(), String::new()));
	let soon = d.due_ms.is_some_and(|due| is_due_soon(due, now_ms));
	let (bg, fg, unit_fg) = if pale {
		(tokens.surface.hover, tokens.text.one, tokens.text.two)
	} else if soon {
		(tokens.status.soon, tokens.text.on_main, tokens.text.on_main)
	} else {
		(tokens.spaces[color_index].fill, tokens.text.on_main, tokens.text.on_main)
	};
	let num_role = if size == BlockSize::Head { Role::Display } else { Role::Title };
	v_flex()
		.w(w)
		.min_h(min_h)
		.flex_none()
		.items_center()
		.justify_center()
		.gap(px(2.))
		.rounded(tokens.radius.row)
		.bg(bg)
		.child(Words::new(num, num_role, fg).named(page, &format!("blk-num-{id}")))
		.child(Words::new(unit, Role::Ui, unit_fg).named(page, &format!("blk-unit-{id}")))
		.into_any_element()
}

/// Homework / project problems card with numbered chips, Mark done, and Assignment file selector.
pub(crate) fn homework_card(
	page: &Entity<DeadlineDetailPage>,
	deadline: &SpaceDeadlineRecord,
	files: &[SpaceFile],
	saving: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let p_done = page.clone();
	let next_done = !deadline.done;
	let mut done_btn = keys::quiet(DETAIL_PAGE, "hw-mark-done", if deadline.done { "Mark not done" } else { "Mark done" }, cx);
	if !saving {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(next_done, cx)));
	}

	let next_num = (!deadline.done).then(|| deadline.problems.iter().find(|p| !p.done).map(|p| p.number.clone())).flatten();
	let problems_el: AnyElement = if deadline.problems.is_empty() {
		let msg = if deadline.assignment_file_id.is_some() {
			"The teacher lists its problems when you start working on it."
		} else {
			"Pick its assignment file, and the teacher lists its problems when you start working on it."
		};
		Words::new(msg, Role::Ui, cx.look().tokens.text.two).named(DETAIL_PAGE, "hw-none").wraps().into_any_element()
	} else {
		let rows: Vec<AnyElement> = deadline.problems.iter().map(|p| problem_row(p, next_num.as_ref() == Some(&p.number), cx)).collect();
		v_flex().id(reg("deadline:hw-problems")).w_full().gap(px(6.)).children(rows).test_support().into_any_element()
	};

	let mut options = vec![ChoiceOption { id: "assign-none".into(), label: "None picked".into() }];
	options.extend(files.iter().map(|f| ChoiceOption { id: format!("assign-{}", f.id).into(), label: f.name.clone() }));
	let picked = deadline
		.assignment_file_id
		.as_ref()
		.and_then(|id| files.iter().position(|f| &f.id == id).map(|i| i + 1))
		.or(Some(0));
	let file_ids: Vec<SharedString> = files.iter().map(|f| f.id.clone()).collect();
	let p_assign = page.clone();
	let picker = select(
		SelectSpec { id: "hw-assignment".into(), page: DETAIL_PAGE, thing: "hw-assignment".into(), placeholder: "None picked".into(), options, picked },
		Rc::new(move |idx, _, cx| {
			let chosen = idx.checked_sub(1).and_then(|i| file_ids.get(i).cloned());
			p_assign.update(cx, |p, cx| p.set_assignment_file(chosen, cx));
		}),
		window,
		cx,
	);
	let open_btn = deadline.assignment_file_id.is_some().then(|| {
		let p = page.clone();
		keys::quiet(DETAIL_PAGE, "hw-open-assignment", "Open", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::open_assignment_file))
	});

	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg("deadline:homework"))
		.w_full()
		.p(px(18.))
		.gap(px(14.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new("Problems", Role::Section, tokens.text.one).named(DETAIL_PAGE, "hw-title"))
				.child(done_btn),
		)
		.child(problems_el)
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(10.))
				.child(div().flex_1().min_w(px(120.)).child(Words::new("Assignment file", Role::Ui, tokens.text.one).named(DETAIL_PAGE, "hw-assign-lbl")))
				.child(div().w(px(220.)).child(picker))
				.children(open_btn),
		)
		.test_support()
		.into_any_element()
}

fn problem_row(problem: &FileProblemRecord, is_next: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (badge_bg, badge_fg) = if problem.done {
		(tokens.text.one, tokens.text.on_main)
	} else if is_next {
		(tokens.surface.selected, tokens.text.one)
	} else {
		(tokens.surface.hover, tokens.text.one)
	};
	let title_fg = if problem.done { tokens.text.two } else { tokens.text.one };
	let check = problem.done.then(|| Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.one));
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.child(
			div()
				.h(px(28.))
				.min_w(px(38.))
				.px(px(6.))
				.flex_none()
				.rounded(px(6.))
				.bg(badge_bg)
				.flex()
				.items_center()
				.justify_center()
				.child(Words::new(problem.number.clone(), Role::Key, badge_fg).named(DETAIL_PAGE, &format!("hw-num-{}", problem.number))),
		)
		.child(div().flex_1().min_w_0().child(Words::new(problem.title.clone(), Role::Body, title_fg).named(DETAIL_PAGE, &format!("hw-prob-{}", problem.number)).cut()))
		.children(check)
		.into_any_element()
}

/// "What it's like" card rendering the teacher's Markdown note and "Ask <teacher> to rewrite".
pub(crate) fn about_sheet(
	page: &Entity<DeadlineDetailPage>,
	about: &DeadlineAboutData,
	md_view: Option<Entity<TeacherText>>,
	teacher_name: &str,
	requesting: bool,
	request_line: Option<String>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let body: AnyElement = if let Some(view) = md_view {
		div().w_full().child(view).into_any_element()
	} else {
		Words::new(about.text.clone(), Role::Body, tokens.text.one).named(DETAIL_PAGE, "about-text").wraps().into_any_element()
	};
	let p_ask = page.clone();
	let mut ask_btn = keys::quiet(DETAIL_PAGE, "about-ask", format!("Ask {teacher_name} to rewrite"), cx);
	if !requesting {
		ask_btn = ask_btn.on_click(move |_, _, cx| p_ask.update(cx, |p, cx| p.request(gs_core::spaces::deadline_requests::RequestKind::About, cx)));
	}
	let line_el = request_line.map(|l| Words::new(l, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "about-req-line").wraps());
	v_flex()
		.id(reg("deadline:about"))
		.w_full()
		.p(px(18.))
		.gap(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.child(Words::new("What it's like", Role::Section, tokens.text.one).named(DETAIL_PAGE, "about-title"))
		.child(body)
		.child(h_flex().child(ask_btn))
		.children(line_el)
		.test_support()
		.into_any_element()
}

/// Lessons card shown under Path when a deadline has 2 or more lessons tied to it.
pub(crate) fn deadline_lessons_card(frame: &Entity<Frame>, lessons: &[LessonRow], color_index: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if lessons.len() < 2 {
		return None;
	}
	let rows: Vec<AnyElement> = lessons
		.iter()
		.map(|lesson| {
			let step_meter = lesson.step.or(lesson.problems).map(|count| {
				let shares: Vec<_> = (0..count.total).map(|i| (1., problem_color(i < count.done, color_index, cx))).collect();
				div().w(px(72.)).flex_none().child(meter(&format!("dl-lesson:{}", lesson.chat_id), &shares, 1., window, cx))
			});
			let tokens = &cx.look().tokens;
			let tag = lesson.unfinished.then(|| Words::new("In progress", Role::Ui, tokens.text.three).named(DETAIL_PAGE, &format!("lsn-st-{}", lesson.chat_id)));
			Key::new(ctl(DETAIL_PAGE, &format!("lesson-{}", lesson.chat_id)), KeyKind::Flat)
				.w_full()
				.h(px(36.))
				.px(px(8.))
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(Words::new(lesson.title.clone(), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("lsn-t-{}", lesson.chat_id)).cut()))
				.children(tag)
				.children(step_meter)
				.on_click(go_to(frame, Place::SavedLesson(lesson.chat_id.clone()), window))
				.into_any_element()
		})
		.collect();
	let tokens = &cx.look().tokens;
	Some(
		v_flex()
			.id(reg("deadline:lessons"))
			.w_full()
			.p(px(18.))
			.gap(px(10.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.raised)
			.child(Words::new("Lessons", Role::Section, tokens.text.one).named(DETAIL_PAGE, "lessons-title"))
			.children(rows)
			.test_support()
			.into_any_element(),
	)
}
