//! Shared cards for the Space Deadlines tab and Deadline detail page:
//! - `deadline_block`: Quiet countdown / `Done` / `was due` tile in the space's color.
//! - `homework_card`: Problems list with numbered status chips, Mark done, and Assignment file picker.
//! - `about_sheet`: "What it's like" rendered Markdown (`TeacherText`) + Ask teacher to rewrite.
//! - `deadline_lessons_card`: Lessons linked to a deadline (shown once there are 2+).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px, rgb};

use super::model::{DETAIL_PAGE, count_block_parts, is_overdue};
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::meters::{meter, problem_color};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::reading::TeacherText;
use crate::records::deadlines_page::{DeadlineAboutData, FileProblemRecord, SpaceDeadlineRecord};
use crate::records::files::SpaceFile;
use crate::records::progress::LessonRow;

/// Size variant for `count_block` / `done_block` / `deadline_block`, matching `count-block.tsx`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockSize {
	List,
	Card,
	Band,
	Head,
}

impl BlockSize {
	fn dims(self) -> (Pixels, Pixels, Pixels, Pixels) {
		match self {
			BlockSize::List => (px(96.), px(84.), px(32.), px(36.)),
			BlockSize::Card => (px(112.), px(96.), px(48.), px(52.)),
			BlockSize::Band => (px(116.), px(96.), px(48.), px(52.)),
			BlockSize::Head => (px(120.), px(120.), px(64.), px(68.)),
		}
	}
}

/// Grey surface for done / overdue blocks (`color-mix(in srgb, var(--border) 50%, var(--card))`).
fn grey_block_bg(cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	tokens.surface.sheet.blend(tokens.surface.border.opacity(0.50))
}

/// Washed space color for rows due more than a week out (`57%` space color over `--lh-space-wash`).
fn pale_space_bg(color: Hsla, cx: &App) -> Hsla {
	let wash: Hsla = if cx.look().tokens.is_light { rgb(0xffffff).into() } else { rgb(0x000000).into() };
	wash.blend(color.opacity(0.57))
}

/// Solid space-color DotGothic16 count block flush on a sheet's edge (`CountBlock` in `v0.6.83`).
pub(crate) fn count_block(
	page: &'static str,
	(num_thing, unit_thing): (&str, &str),
	(num, unit): (SharedString, SharedString),
	(bg, fg): (Hsla, Hsla),
	size: BlockSize,
	cx: &App,
) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let (w, min_h, num_size, num_line) = size.dims();
	let num_el = div()
		.id(ElementId::Name(format!("txt:{page}:{num_thing}").into()))
		.font_family(tokens.fonts.pixel)
		.text_size(num_size)
		.line_height(num_line)
		.text_color(fg)
		.whitespace_nowrap()
		.child(num)
		.test_support();
	let unit_el = (!unit.is_empty()).then(|| Words::new(unit, Role::Count, fg).named(page, unit_thing));
	v_flex()
		.w(w)
		.min_h(min_h)
		.flex_none()
		.items_center()
		.justify_center()
		.px(px(6.))
		.py(px(10.))
		.gap(px(2.))
		.bg(bg)
		.child(num_el)
		.children(unit_el)
}

/// Red rubber-stamp `Done` block on grey (`DoneBlock` / `Stamp` in `v0.6.83`).
pub(crate) fn done_block(page: &'static str, thing: &str, size: BlockSize, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let (w, min_h, _, _) = size.dims();
	let stamp = div()
		.border_2()
		.border_color(tokens.surface.stamp)
		.rounded(tokens.radius.block)
		.px(px(10.))
		.py(px(4.))
		.child(Words::new("Done", Role::Section, tokens.surface.stamp).named(page, thing));
	v_flex()
		.w(w)
		.min_h(min_h)
		.flex_none()
		.items_center()
		.justify_center()
		.bg(grey_block_bg(cx))
		.child(stamp)
}

/// `v0.6.83` countdown block on a deadline row or Deadline detail head: DotGothic16 time left on
/// the space's color (or pale when more than a week out), red `Done` stamp, or `was due` on grey.
pub(crate) fn deadline_block(page: &'static str, d: &SpaceDeadlineRecord, color_index: usize, now_ms: i64, size: BlockSize, pale: bool, cx: &App) -> AnyElement {
	let id = d.id.as_ref();
	let tokens = &cx.look().tokens;
	if d.done {
		return done_block(page, &format!("blk-done-{id}"), size, cx).into_any_element();
	}
	if is_overdue(d, now_ms) {
		let (w, min_h, _, _) = size.dims();
		return v_flex()
			.w(w)
			.min_h(min_h)
			.flex_none()
			.items_center()
			.justify_center()
			.bg(grey_block_bg(cx))
			.child(Words::new("was due", Role::Count, tokens.text.one).named(page, &format!("blk-due-{id}")))
			.into_any_element();
	}
	let (num, unit) = d.due_ms.map(|due| count_block_parts(due, now_ms)).unwrap_or_else(|| ("—".to_owned(), String::new()));
	let space_fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let (bg, fg) = if pale {
		(pale_space_bg(space_fill, cx), tokens.text.one)
	} else {
		(space_fill, tokens.text.on_space)
	};
	count_block(page, (&format!("blk-num-{id}"), &format!("blk-unit-{id}")), (num.into(), unit.into()), (bg, fg), size, cx).into_any_element()
}

/// Homework / project problems card with numbered chips, Mark done, and Assignment file selector.
pub(crate) fn homework_card(
	page: &Entity<DeadlineDetailPage>,
	deadline: &SpaceDeadlineRecord,
	files: &[SpaceFile],
	color_index: usize,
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
	sheet(Some(color_index), cx)
		.id(reg("deadline:homework"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(48.))
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new("Problems", Role::Display, tokens.text.one).named(DETAIL_PAGE, "hw-title"))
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
		(tokens.surface.highlight, tokens.text.one)
	} else {
		(tokens.surface.page, tokens.text.one)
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
				.rounded(tokens.radius.block)
				.bg(badge_bg)
				.flex()
				.items_center()
				.justify_center()
				.child(Words::new(problem.number.clone(), Role::Count, badge_fg).named(DETAIL_PAGE, &format!("hw-num-{}", problem.number))),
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
	color_index: usize,
	teacher_name: &str,
	(requesting, request_line): (bool, Option<String>),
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
	sheet(Some(color_index), cx)
		.id(reg("deadline:about"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(Words::new("What it's like", Role::Display, tokens.text.one).named(DETAIL_PAGE, "about-title"))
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
		sheet(Some(color_index), cx)
			.id(reg("deadline:lessons"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(24.))
			.pt(px(20.))
			.pb(px(24.))
			.gap(px(12.))
			.child(Words::new("Lessons", Role::Display, tokens.text.one).named(DETAIL_PAGE, "lessons-title"))
			.children(rows)
			.test_support()
			.into_any_element(),
	)
}
