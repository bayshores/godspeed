//! The teacher's sheet, under its key in the top bar: what the teacher needs from the learner, what
//! it is doing now and what it did, with Follow at its foot. The sheet itself is a sheet under its
//! key (`bar_sheet`); its rows are in `teacher_sheet_rows`.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::popup::{OnAction, PopupControl};
use super::scroll_edges::under_panel_fades;
use super::teacher_sheet_rows::{did, needs_you, running};
use super::words::{Role, Words};
use super::{bar_sheet, bar_tile, choice, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_in;
use crate::pages::activity::{Doing, TeacherSheetModel};

/// The sheet's id, which its key, the frame and the tests name.
pub(crate) const SHEET: &str = "teacher";
/// The words the teacher's key grows to hold while the teacher waits on the learner.
pub(crate) const NEEDS_YOU: &str = "Needs you";
/// The page part of its rows' ids.
pub(super) const NAME: &str = "teacher";
const WIDTH: f32 = 400.;
/// A row's height, and the head's.
pub(super) const ROW_H: f32 = 44.;
/// From a row's edge to its words.
pub(super) const ROW_PAD: f32 = 12.;

/// The teacher's key in the top bar, with its sheet under it. Its tip says what the teacher is doing.
/// Wider than its icon (the bar springs `width`), it shows "Needs you" after the icon, uncovered as
/// it widens.
pub(crate) fn key(frame: &Entity<Frame>, (teacher, doing): (&SharedString, &Doing), model: TeacherSheetModel, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let tip = match doing {
		Doing::Idle => teacher.to_string(),
		Doing::Working(Some(step)) => format!("{teacher}, {step}"),
		Doing::Working(None) => format!("{teacher}, working"),
		Doing::YourTurn => format!("{teacher}, your turn"),
		Doing::NeedsYou => format!("{teacher}, needs you"),
	};
	let on_open: OnAction = {
		let frame = frame.clone();
		// After the press that opens it, since a press can come while the frame is busy.
		Rc::new(move |_, cx| {
			let frame = frame.clone();
			cx.defer(move |cx| frame.update(cx, Frame::teacher_sheet_opened));
		})
	};
	let square = f32::from(cx.look().tokens.size.bar_tile_h());
	let key = if width <= square + 0.5 {
		bar_tile::icon("nav", "teacher", IconName::GraduationCap, tip, cx)
	} else {
		let ink = cx.look().tokens.bar.ink;
		// The icon stays where the square key had it; the words ride in from under the key's end.
		let inside = h_flex()
			.absolute()
			.left(px((square - bar_tile::ICON) / 2.))
			.top_0()
			.h_full()
			.gap(px(bar_tile::INSIDE_GAP))
			.items_center()
			.child(Icon::new(IconName::GraduationCap).size(px(bar_tile::ICON)).text_color(ink))
			.child(Words::new(NEEDS_YOU, Role::Ui, ink).fixed().named("nav", "needs-you"));
		// No padding: an absolute box is placed inside its parent's padding.
		bar_tile::tile("nav", "teacher", cx).w(px(width)).px(px(0.)).tip(tip).child(div().absolute().inset_0().overflow_hidden().child(inside))
	};
	let (frame, teacher) = (frame.clone(), teacher.clone());
	bar_sheet::sheet((SHEET, px(WIDTH), Some(on_open)), key, move |control, _, window, cx| body(&frame, &teacher, &model, &control, window, cx), window, cx)
}

fn body(frame: &Entity<Frame>, teacher: &SharedString, model: &TeacherSheetModel, control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let head = div().flex_none().min_h(px(ROW_H)).px(px(ROW_PAD)).flex().items_center().child(Words::new(teacher.clone(), Role::Ui, one).named(NAME, "head").medium());
	let rows: Vec<(SharedString, AnyElement)> = if model.is_empty() {
		let idle = Words::new(format!("Nothing yet. What {teacher} reads, writes or changes shows here."), Role::Ui, two).named(NAME, "idle").wraps();
		vec![("idle".into(), div().px(px(ROW_PAD)).py(px(8.)).child(idle).into_any_element())]
	} else {
		let mut rows = needs_you(frame, teacher, model, control, cx);
		rows.extend(running(frame, model, control, window, cx));
		rows.extend(did(frame, teacher, model, control, cx));
		rows
	};
	// The rows of the sheet's first frame are there at once; one that comes after grows in.
	let drawn = window.use_keyed_state(ElementId::Name("teacher:rows-drawn".into()), cx, |_, _| None::<HashSet<SharedString>>);
	let before = drawn.update(cx, |drawn, _| drawn.replace(rows.iter().map(|(key, _)| key.clone()).collect()));
	let rows: Vec<AnyElement> = rows.into_iter().map(|(key, row)| glide_in(&format!("teacher-row:{key}"), before.as_ref().is_some_and(|keys| !keys.contains(&key)), row, window, cx)).collect();
	let scroll = window.use_keyed_state("teacher:scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let list = div()
		.id(reg("scroll:teacher"))
		.flex_shrink_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(v_flex().id(reg("teacher:list")).w_full().gap(px(4.)).children(rows).test_support())
		.test_support();
	v_flex()
		.w_full()
		.max_h(bar_sheet::most_height(window, cx))
		.gap(px(4.))
		.child(head)
		.child(under_panel_fades(list, &scroll).flex_initial())
		.child(follow_row(frame, teacher, model.follow, window, cx))
		.into_any_element()
}

/// Follow at the sheet's foot, with its switch: on, the window goes where the teacher works.
fn follow_row(frame: &Entity<Frame>, teacher: &SharedString, on: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let frame = frame.clone();
	let switch = choice::switch(NAME, "follow", on, format!("Follow {teacher}"), Rc::new(move |next, _, cx| frame.update(cx, |frame, cx| frame.set_follow(next, cx))), window, cx);
	h_flex()
		.flex_none()
		.w_full()
		.min_h(px(ROW_H))
		.px(px(ROW_PAD))
		.py(px(8.))
		.gap(px(12.))
		.items_center()
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(Words::new(format!("Follow {teacher}"), Role::Ui, one).named(NAME, "follow-name"))
				.child(Words::new(format!("The window goes where {teacher} works"), Role::Ui, two).named(NAME, "follow-says").wraps()),
		)
		.child(switch)
		.into_any_element()
}
