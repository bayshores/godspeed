//! Quiet's compact bottom-left sidebar teacher popover (`reg:teacher-popover`): opens upward from
//! the sidebar teacher row whenever live items wait (`needs you`, ready lessons `your turn -> Open`,
//! `Go to <page>` offer, or a last-day deadline countdown).

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::popup::{self, HostSpec, PopupControl};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::activity::TeacherPopoverModel;

/// Stable popup id for the sidebar teacher popover.
pub(crate) const POPOVER_ID: &str = "teacher-popover";
const POPOVER_W: f32 = 264.;

/// Draws the compact popover trigger beside the sidebar teacher row and its upward floating card.
pub(crate) fn teacher_popover(frame: &Entity<Frame>, model: &TeacherPopoverModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = popup::is_shown(POPOVER_ID, cx);
	let mut trigger = Key::new(ctl("nav", "teacher-peek"), KeyKind::Nav)
		.size(px(32.))
		.justify_center()
		.selected(open)
		.child(Icon::new(IconName::ChevronUp).size(px(14.)).text_color(if model.waits_at.is_some() { tokens.status.soon } else { tokens.text.two }));
	if !open {
		trigger = trigger.tip(format!("{} updates", model.teacher));
	}
	let frame = frame.clone();
	let model = model.clone();
	popup::host(
		HostSpec { id: SharedString::from(POPOVER_ID), anchor: Anchor::BottomLeft, on_open: None, on_key: None },
		trigger,
		move |control, opacity, _, cx| popover_body(&frame, &model, control, opacity, cx),
		window,
		cx,
	)
}

fn popover_body(frame: &Entity<Frame>, model: &TeacherPopoverModel, control: PopupControl, opacity: f32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let status_line: SharedString = if model.waits_at.is_some() {
		"Needs your answer".into()
	} else if !model.ready_lessons.is_empty() {
		"Your turn".into()
	} else if model.background_count > 0 {
		format!("{} running in background", model.background_count).into()
	} else {
		"Updates".into()
	};
	let head = h_flex()
		.w_full()
		.px(px(12.))
		.py(px(8.))
		.gap(px(8.))
		.items_baseline()
		.child(Words::new(model.teacher.clone(), Role::Key, tokens.text.one).named("teacher-popover", "teacher"))
		.child(div().flex_1())
		.child(Words::new(status_line, Role::Ui, if model.waits_at.is_some() { tokens.status.soon } else { tokens.text.three }).named("teacher-popover", "status"));
	let rows = popover_rows(frame, model, &control, cx);
	let activity_label = if model.activity_open { "Close Activity" } else { "Open Activity" };
	let (toggle_frame, toggle_ctrl) = (frame.clone(), control);
	let foot = div()
		.w_full()
		.pt(px(4.))
		.border_t_1()
		.border_color(tokens.surface.hover)
		.child(
			Key::new(ctl("teacher-popover", "activity"), KeyKind::Flat)
				.w_full()
				.h(px(34.))
				.px(px(12.))
				.gap(px(8.))
				.child(Icon::new(IconName::PanelRight).size(px(14.)).text_color(tokens.text.three))
				.child(Words::new(activity_label, Role::Ui, tokens.text.two).named("teacher-popover", "activity"))
				.on_click(move |_, window, cx| {
					toggle_ctrl.close(window, cx);
					toggle_frame.update(cx, |f, cx| f.toggle_activity(cx));
				}),
		);
	v_flex()
		.id(reg(POPOVER_ID))
		.w(px(POPOVER_W))
		.py(px(4.))
		.bg(tokens.surface.raised)
		.rounded(tokens.card.radius)
		.shadow(popup::faded_shadow(&tokens.shadow.float, opacity))
		.child(head)
		.children(rows)
		.child(foot)
		.test_support()
		.into_any_element()
}

fn popover_rows(frame: &Entity<Frame>, model: &TeacherPopoverModel, control: &PopupControl, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mut rows: Vec<AnyElement> = Vec::new();
	if let Some(place) = model.waits_at.clone() {
		let (frame, ctrl) = (frame.clone(), control.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(12.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(div().flex_1().min_w_0().flex().child(Words::new(format!("{} needs you", model.teacher), Role::Ui, tokens.text.one).named("teacher-popover", "waits").cut()))
				.child(keys::main("teacher-popover", "answer", "Answer", cx).on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.go(place.clone(), cx));
				}))
				.into_any_element(),
		);
	}
	for lesson in &model.ready_lessons {
		let (frame, ctrl, id) = (frame.clone(), control.clone(), lesson.id.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(12.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.child(div().w_full().min_w_0().flex().child(Words::new(lesson.title.clone(), Role::Ui, tokens.text.one).named("teacher-popover", &format!("ready-{}", lesson.id)).cut()))
						.child(Words::new("Your turn", Role::Ui, tokens.text.three).named("teacher-popover", &format!("turn-{}", lesson.id))),
				)
				.child(keys::plain("teacher-popover", &format!("open-{}", lesson.id), "Open", cx).on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.go(Place::SavedLesson(id.clone()), cx));
				}))
				.into_any_element(),
		);
	}
	if let Some((label, action)) = model.go_offer.clone() {
		let (frame, ctrl) = (frame.clone(), control.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(12.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(div().flex_1().min_w_0().flex().child(Words::new(action.label.clone(), Role::Ui, tokens.text.two).named("teacher-popover", "offer-label").cut()))
				.child(keys::plain("teacher-popover", "go", label, cx).on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.follow_go(action.clone(), cx));
				}))
				.into_any_element(),
		);
	}
	if let Some(due) = model.due_soon.clone() {
		let (frame, ctrl, space_id) = (frame.clone(), control.clone(), due.space_id.clone());
		rows.push(
			Key::new(ctl("teacher-popover", "due"), KeyKind::Flat)
				.w_full()
				.min_h(px(36.))
				.px(px(12.))
				.py(px(6.))
				.gap(px(8.))
				.child(square(due.space_color, cx))
				.child(div().flex_1().min_w_0().flex().child(Words::new(due.name, Role::Ui, tokens.text.one).named("teacher-popover", "due-name").cut()))
				.child(Words::new(due.left, Role::Ui, tokens.status.soon).named("teacher-popover", "due-left"))
				.on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.open_due_soon_space(space_id.clone(), cx));
				})
				.into_any_element(),
		);
	}
	rows
}
