//! Activity's content, the same in every look: its head with the teacher's name, Follow and the
//! key that closes it, and under the head what the teacher reads and builds. Until a lesson's
//! teacher works, that is today's line for an empty list.

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::{Frame, act};
use crate::look::ActiveLook as _;
use crate::pages::Place;

/// Activity's head and list, filling the room the look gives them. With `hides`, the page beside
/// is squeezed or gone, and "Hide" stands in the close key's place.
pub(crate) fn content(frame: &Entity<Frame>, teacher: &SharedString, hides: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let close = if hides {
		Key::new(ctl("activity", "hide"), KeyKind::Flat).h(tokens.size.bar_key).px(tokens.space.key_side).child(Words::new("Hide", Role::Key, tokens.text.two).named("activity", "hide"))
	} else {
		keys::icon("activity", "close", IconName::Close, "Close", cx)
	};
	// The trial's teacher never works on another page, so Follow leads outside the trial.
	let follow = Switch::new(ctl("activity", "follow")).small().checked(false).accessibility_label("Follow").on_click(window.listener_for(frame, |frame, _: &bool, _, cx| frame.go(Place::Outside("Follow"), cx)));
	let head = h_flex()
		.id(reg("activity:head"))
		.h(tokens.size.head)
		.flex_none()
		.pl(px(16.))
		.pr(px(8.))
		.gap(px(8.))
		.child(Words::new(teacher.clone(), Role::Body, tokens.text.one).named("activity", "teacher").cut())
		.child(div().flex_1())
		.child(Words::new("Follow", Role::Ui, tokens.text.two).named("activity", "follow"))
		.child(follow)
		.child(close.on_click(act(frame, window, Frame::close_activity)))
		.test_support();
	let idle = Words::new(format!("Nothing yet. What {teacher} reads and builds shows here."), Role::Ui, tokens.text.two).named("activity", "idle").wraps();
	let list = v_flex().id(reg("activity:list")).flex_1().min_h_0().px(px(16.)).pt(px(8.)).child(idle).test_support();
	v_flex().size_full().child(head).child(list).into_any_element()
}
