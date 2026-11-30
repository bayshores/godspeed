//! The right-edge strip's **Peek pop-up** (`reg:teacher-popover`): styled as `.lh-popup`
//! (`#000000` bar fill, `#c7c4bd` bar ink, crisp 1 px rim, 2 px corners, zero drop shadow) and
//! anchored beside the 28 px right-edge strip whenever live items wait (`needs you`, ready lessons
//! `your turn -> Open`, `Go to <page>` offer, or a last-day deadline countdown).

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::popup::{self, HostSpec, PopupControl};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::activity::TeacherPopoverModel;

/// Stable popup id for the strip's peek popover.
pub(crate) const POPOVER_ID: &str = "teacher-popover";
const POPOVER_W: f32 = 300.;

/// Draws the strip's peek trigger button (`ctl:nav:teacher-peek`) and its `.lh-popup` card
/// anchored beside the right-edge strip.
pub(crate) fn teacher_popover(frame: &Entity<Frame>, model: &TeacherPopoverModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let bar_t = cx.look().tokens.bar;
	let open = popup::is_shown(POPOVER_ID, cx);
	let badge_count = model.ready_lessons.len()
		+ usize::from(model.waits_at.is_some())
		+ usize::from(model.go_offer.is_some())
		+ usize::from(model.due_soon.is_some())
		+ model.background_count;
	let has_urgent = model.waits_at.is_some();
	let count_box = (badge_count > 0).then(|| {
		let (bg, fg) = if has_urgent { (bar_t.highlight, bar_t.ink) } else { (bar_t.hover, bar_t.ink) };
		div()
			.min_w(px(20.))
			.h(px(20.))
			.px(px(4.))
			.flex()
			.items_center()
			.justify_center()
			.bg(bg)
			.child(Words::new(badge_count.to_string(), Role::Count, fg).named("strip", "waiting"))
	});
	let mut trigger = Key::new(ctl("nav", "teacher-peek"), KeyKind::Bar)
		.w_full()
		.py(px(6.))
		.corner(px(0.))
		.flex_col()
		.justify_center()
		.gap(px(4.))
		.selected(open)
		.children(count_box)
		.child(Icon::new(IconName::ChevronLeft).size(px(13.)).text_color(if has_urgent { bar_t.soon } else { bar_t.muted }));
	if !open {
		trigger = trigger.tip(format!("{} updates", model.teacher));
	}
	let frame = frame.clone();
	let model = model.clone();
	popup::host(
		HostSpec { id: SharedString::from(POPOVER_ID), anchor: Anchor::BottomRight, on_open: None, on_key: None },
		trigger,
		move |control, _opacity, window, cx| popover_body(&frame, &model, control, window, cx),
		window,
		cx,
	)
}

fn popover_body(frame: &Entity<Frame>, model: &TeacherPopoverModel, control: PopupControl, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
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
		.px(px(14.))
		.py(px(10.))
		.gap(px(8.))
		.items_baseline()
		.child(Words::new(model.teacher.clone(), Role::Key, bar_t.ink).named("teacher-popover", "teacher"))
		.child(div().flex_1())
		.child(Words::new(status_line, Role::Small, if model.waits_at.is_some() { bar_t.soon } else { bar_t.muted }).named("teacher-popover", "status"));
	let rows = popover_rows(frame, model, &control, cx);
	let activity_label = if model.activity_open { "Close Activity" } else { "Open Activity" };
	let (toggle_frame, toggle_ctrl) = (frame.clone(), control);
	let foot = div()
		.w_full()
		.pt(px(4.))
		.border_t_1()
		.border_color(bar_t.border)
		.child(
			Key::new(ctl("teacher-popover", "activity"), KeyKind::Bar)
				.w_full()
				.h(px(36.))
				.px(px(14.))
				.gap(px(8.))
				.child(Icon::new(IconName::PanelRight).size(px(14.)).text_color(bar_t.muted))
				.child(Words::new(activity_label, Role::Ui, bar_t.ink).named("teacher-popover", "activity"))
				.on_click(move |_, window, cx| {
					toggle_ctrl.close(window, cx);
					toggle_frame.update(cx, |f, cx| f.toggle_activity(cx));
				}),
		);
	let width = px(POPOVER_W).min((window.viewport_size().width - px(48.)).max(px(220.)));
	v_flex()
		.id(reg(POPOVER_ID))
		.w(width)
		.py(px(4.))
		.bg(bar_t.fill)
		.border_1()
		.border_color(bar_t.rim)
		.rounded(tokens.radius.menu)
		.child(head)
		.children(rows)
		.child(foot)
		.test_support()
		.into_any_element()
}

fn pop_key(thing: &str, label: impl Into<SharedString>, main: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
	let (bg, fg, border) = if main { (bar_t.ink, bar_t.fill, bar_t.ink) } else { (bar_t.card, bar_t.ink, bar_t.edge) };
	Key::new(ctl("teacher-popover", thing), KeyKind::Bar)
		.h(tokens.size.small_key)
		.px(px(10.))
		.fill(bg)
		.border_1()
		.border_color(border)
		.child(Words::new(label, Role::Key, fg).named("teacher-popover", thing))
}

fn popover_rows(frame: &Entity<Frame>, model: &TeacherPopoverModel, control: &PopupControl, cx: &App) -> Vec<AnyElement> {
	let bar_t = cx.look().tokens.bar;
	let mut rows: Vec<AnyElement> = Vec::new();
	if let Some(place) = model.waits_at.clone() {
		let (frame, ctrl) = (frame.clone(), control.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(14.))
				.py(px(8.))
				.gap(px(8.))
				.items_center()
				.bg(bar_t.highlight)
				.child(div().flex_1().min_w_0().flex().child(Words::new(format!("{} needs you", model.teacher), Role::Ui, bar_t.ink).named("teacher-popover", "waits").cut()))
				.child(pop_key("answer", "Answer", true, cx).on_click(move |_, window, cx| {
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
				.px(px(14.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(div().w_full().min_w_0().flex().child(Words::new(lesson.title.clone(), Role::Ui, bar_t.ink).named("teacher-popover", &format!("ready-{}", lesson.id)).cut()))
						.child(
							div()
								.px(px(5.))
								.py(px(1.))
								.bg(bar_t.highlight)
								.child(Words::new("your turn", Role::Small, bar_t.ink).named("teacher-popover", &format!("turn-{}", lesson.id))),
						),
				)
				.child(pop_key(&format!("open-{}", lesson.id), "Open", false, cx).on_click(move |_, window, cx| {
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
				.px(px(14.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(div().flex_1().min_w_0().flex().child(Words::new(action.label.clone(), Role::Ui, bar_t.muted).named("teacher-popover", "offer-label").cut()))
				.child(pop_key("go", label, false, cx).on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.follow_go(action.clone(), cx));
				}))
				.into_any_element(),
		);
	}
	if let Some(due) = model.due_soon.clone() {
		let (frame, ctrl, space_id) = (frame.clone(), control.clone(), due.space_id.clone());
		rows.push(
			Key::new(ctl("teacher-popover", "due"), KeyKind::Bar)
				.w_full()
				.min_h(px(36.))
				.px(px(14.))
				.py(px(6.))
				.gap(px(8.))
				.child(square(due.space_color, cx))
				.child(div().flex_1().min_w_0().flex().child(Words::new(due.name, Role::Ui, bar_t.ink).named("teacher-popover", "due-name").cut()))
				.child(Words::new(due.left, Role::Count, bar_t.soon).named("teacher-popover", "due-left"))
				.on_click(move |_, window, cx| {
					ctrl.close(window, cx);
					frame.update(cx, |f, cx| f.open_due_soon_space(space_id.clone(), cx));
				})
				.into_any_element(),
		);
	}
	rows
}
