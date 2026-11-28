//! Tool's status row along the window's foot, on the chrome tone. At the left the nearest deadline
//! across the open spaces, which leads to its space's Deadlines; at the right Noise and the
//! teacher's item, which opens and closes Activity and, while the teacher works, says its newest
//! step. At a narrow window the teacher's item comes first, the deadline's time is in its short
//! form, and Noise is an icon.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use crate::derive::nearest::Nearest;
use crate::frame::{Frame, act, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{dot, square};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Width};
use crate::pages::activity::ActivityRow;
use crate::pages::{Place, SpacePage};

const STATUS_ROW: f32 = 28.;
/// A key in the row.
const ITEM: f32 = 22.;

pub(super) fn status_row(parts: &FrameParts, width: Width, window: &Window, cx: &App) -> AnyElement {
	let narrow = width == Width::Narrow;
	let teacher = teacher_item(parts, window, cx);
	let deadline = parts.nearest.first().map(|near| deadline_item(parts, near, narrow, window, cx));
	let tokens = &cx.look().tokens;
	let noise = if narrow {
		keys::icon("status", "noise", IconName::WavesHorizontal, "Noise", cx).size(px(ITEM))
	} else {
		Key::new(ctl("status", "noise"), KeyKind::Flat).h(px(ITEM)).px(px(8.)).child(Words::new("Noise", Role::Ui, tokens.text.two).named("status", "noise"))
	};
	let noise = noise.on_click(go_to(&parts.frame, Place::Outside("Noise"), window));
	let row = h_flex().id(reg("status")).w_full().h(px(STATUS_ROW)).flex_none().px(px(8.)).gap(px(16.)).bg(tokens.surface.frame);
	let row = if narrow { row.child(teacher).children(deadline).child(div().flex_1()).child(noise) } else { row.children(deadline).child(div().flex_1()).child(noise).child(teacher) };
	row.test_support().into_any_element()
}

/// The teacher's dot and name, and its newest step while it works: the key that opens and closes
/// Activity, picked while Activity is open.
fn teacher_item(parts: &FrameParts, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let working = !parts.watched.contains(&ActivityRow::Replied);
	let step = parts.watched.iter().rev().find_map(|row| match row {
		ActivityRow::Step(step) if working => Some(*step),
		_ => None,
	});
	let dot = dot(if step.is_some() { tokens.text.one } else { tokens.text.three });
	let step = step.map(|step| div().min_w_0().flex().child(Words::new(step, Role::Ui, tokens.text.three).named("status", "step").cut()));
	Key::new(ctl("status", "teacher"), KeyKind::Flat)
		.h(px(ITEM))
		.min_w_0()
		.flex_shrink(1.)
		.px(px(8.))
		.gap(px(8.))
		.selected(parts.activity.is_open())
		.child(dot)
		.child(Words::new(parts.teacher.clone(), Role::Ui, tokens.text.two).named("status", "teacher"))
		.children(step)
		.on_click(act(&parts.frame, window, Frame::toggle_activity))
		.into_any_element()
}

/// The nearest deadline: its square, name and time left, which leads to its space's Deadlines.
fn deadline_item(parts: &FrameParts, near: &Nearest, narrow: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let time = if narrow { near.short.clone() } else { near.long.clone() };
	let tone = if near.late { tokens.status.wrong } else { tokens.text.three };
	let page = Place::Space { id: near.space_id.clone(), page: SpacePage::Deadlines };
	Key::new(ctl("status", "deadline"), KeyKind::Flat)
		.h(px(ITEM))
		.min_w_0()
		.flex_shrink(1.)
		.px(px(8.))
		.gap(px(8.))
		.child(square(near.colour, cx))
		.child(div().min_w_0().flex().child(Words::new(near.name.clone(), Role::Ui, tokens.text.two).named("status", "deadline").cut()))
		.child(Words::new(time, Role::Count, tone).named("status", "deadline-when"))
		.on_click(go_to(&parts.frame, page, window))
		.into_any_element()
}
