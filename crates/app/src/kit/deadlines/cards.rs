//! Cards for the Deadline detail page:
//! - `homework_card`: Problems list with numbered status chips, Mark done, and Assignment file picker.
//! - `deadline_lessons_card`: Lessons linked to a deadline (shown once there are 2+).

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::model::DETAIL_PAGE;
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::meters::{meter, problem_color};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::deadlines_page::{FileProblemRecord, SpaceDeadlineRecord};
use crate::records::files::SpaceFile;
use crate::records::progress::LessonRow;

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
	let tokens = &cx.look().tokens;
	let mut done_btn = Key::new(ctl(DETAIL_PAGE, "hw-mark-done"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(14.))
		.child(Words::new(if deadline.done { "Mark not done" } else { "Mark done" }, Role::Key, tokens.text.one).named(DETAIL_PAGE, "hw-mark-done"));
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
		h_flex()
			.id(reg("deadline:hw-problems"))
			.w_full()
			.items_start()
			.child(v_flex().flex_1().min_w_0().children(rows))
			.test_support()
			.into_any_element()
	};

	let (placeholder, options, picked) = if popup::is_shown("hw-assignment", cx) {
		let mut options = Vec::with_capacity(files.len() + 1);
		options.push(ChoiceOption { id: "assign-none".into(), label: "None picked".into() });
		options.extend(files.iter().map(|f| ChoiceOption { id: format!("assign-{}", f.id).into(), label: f.name.clone() }));
		let picked = deadline
			.assignment_file_id
			.as_ref()
			.and_then(|id| files.iter().position(|f| &f.id == id).map(|i| i + 1))
			.or(Some(0));
		(SharedString::from("None picked"), options, picked)
	} else {
		let current = deadline
			.assignment_file_id
			.as_ref()
			.and_then(|id| files.iter().find(|f| &f.id == id).map(|f| f.name.clone()))
			.unwrap_or_else(|| SharedString::from("None picked"));
		(current, Vec::new(), None)
	};
	let p_assign = page.clone();
	let picker = select(
		SelectSpec { id: "hw-assignment".into(), page: DETAIL_PAGE, thing: "hw-assignment".into(), placeholder, options, picked },
		Rc::new(move |idx, _, cx| {
			let chosen = idx
				.checked_sub(1)
				.and_then(|i| p_assign.read(cx).detail().and_then(|d| d.files.get(i).map(|f| f.id.clone())));
			p_assign.update(cx, |p, cx| p.set_assignment_file(chosen, cx));
		}),
		window,
		cx,
	);
	let open_btn = deadline.assignment_file_id.is_some().then(|| {
		let p = page.clone();
		let tokens = &cx.look().tokens;
		Key::new(ctl(DETAIL_PAGE, "hw-open-assignment"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Open", Role::Key, tokens.text.one).named(DETAIL_PAGE, "hw-open-assignment"))
			.on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::open_assignment_file))
	});

	let tokens = &cx.look().tokens;
	sheet(cx)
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
	// A done problem's check beside its number says so; its number is on the lit fill, and the next
	// one on the highlight.
	let badge_bg = if problem.done {
		tokens.surface.selected
	} else if is_next {
		tokens.surface.highlight
	} else {
		tokens.surface.well
	};
	let title_fg = if problem.done { tokens.text.two } else { tokens.text.one };
	let check = problem.done.then(|| PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(tokens.text.one));
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(12.))
		.py(px(4.))
		.child(
			div()
				.relative()
				.h(px(32.))
				.w(px(44.))
				.flex_none()
				.flex()
				.items_center()
				.justify_center()
				.child(pixel::notched_backdrop(badge_bg, None))
				.child(Words::new(problem.number.clone(), Role::Count, tokens.text.one).named(DETAIL_PAGE, &format!("hw-num-{}", problem.number))),
		)
		.child(div().flex_1().min_w_0().child(Words::new(problem.title.clone(), Role::Section, title_fg).named(DETAIL_PAGE, &format!("hw-prob-{}", problem.number)).cut()))
		.children(check)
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
				div().w(px(72.)).flex_none().child(meter(&format!("dl-lesson:{}", lesson.chat_id), &shares, 1., None, window, cx))
			});
			let tokens = &cx.look().tokens;
			let tag = lesson.unfinished.then(|| Words::new("In progress", Role::Ui, tokens.text.three).named(DETAIL_PAGE, &format!("lsn-st-{}", lesson.chat_id)));
			Key::new(ctl(DETAIL_PAGE, &format!("lesson-{}", lesson.chat_id)), KeyKind::Row)
				.w_full()
				.h(tokens.size.key)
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
		sheet(cx)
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
