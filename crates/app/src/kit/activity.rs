//! Activity's content: its head with the teacher's name, Follow and the key that closes it, and
//! under the head what the teacher reads and builds. Until the teacher does something, that is
//! today's line for an empty list. Each row fades in as it lands. Where Activity takes the page's
//! place, the two swap there.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::activity::ActivityRow;

/// Activity's head and list, filling the room the look gives them. With `hides`, the page beside
/// is squeezed or gone, and "Hide" stands in the close key's place.
pub(crate) fn content(frame: &Entity<Frame>, teacher: &SharedString, watched: &[(u64, ActivityRow)], hides: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let close = if hides {
		Key::new(ctl("activity", "hide"), KeyKind::Flat).h(tokens.size.bar_key).px(tokens.space.key_side).child(Words::new("Hide", Role::Key, tokens.text.two).named("activity", "hide"))
	} else {
		keys::icon("activity", "close", IconName::Close, "Close", cx)
	};
	// The trial's teacher never works on another page, so Follow leads outside the trial.
	let follow = Switch::new(ctl("activity", "follow")).small().checked(false).accessibility_label("Follow").on_click(window.listener_for(frame, |frame, _: &bool, _, cx| frame.go(Place::Outside("Follow".into()), cx)));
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
	let list = v_flex().id(reg("activity:list")).flex_1().min_h_0().px(px(16.)).pt(px(8.)).gap(px(12.));
	let list = if watched.is_empty() {
		list.child(Words::new(format!("Nothing yet. What {teacher} reads and builds shows here."), Role::Ui, tokens.text.two).named("activity", "idle").wraps())
	} else {
		// The teacher works from the ask or the lesson turn until its reply.
		let rows = || watched.iter().map(|(_, row)| row);
		let working = !rows().any(|row| *row == ActivityRow::Replied) && rows().any(|row| matches!(row, ActivityRow::Asked(_) | ActivityRow::Working(_)));
		let newest_step = rows().rposition(|row| matches!(row, ActivityRow::Step(_)));
		list.children(watched.iter().enumerate().map(|(at, (number, row))| self::row(frame, teacher, (row, *number), at, working && Some(at) == newest_step, window, cx)))
	};
	v_flex().size_full().child(head).child(list.test_support()).into_any_element()
}

/// One row of what the teacher did, `at` its place in the list, fading in from the moment the row
/// `number` is first drawn. A step turns while it is the newest and the reply has not come.
fn row(frame: &Entity<Frame>, teacher: &SharedString, (row, number): (&ActivityRow, u64), at: usize, working: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let landed = *window.use_keyed_state(ElementId::Name(format!("activity:row-{number}").into()), cx, |_, cx| Moment::now(cx)).read(cx);
	let shown = landed.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx);
	let tokens = &cx.look().tokens;
	let thing = format!("row-{at}");
	let line = match row {
		ActivityRow::Asked(asked) => v_flex()
			.gap(px(2.))
			.child(Words::new("You asked", Role::Ui, tokens.text.three).named("activity", &format!("{thing}-head")))
			.child(Words::new(asked.clone(), Role::Body, tokens.text.one).named("activity", &thing).wraps())
			.into_any_element(),
		ActivityRow::Working(sentence) => Words::new(sentence.clone(), Role::Body, tokens.text.one).named("activity", &thing).wraps().into_any_element(),
		ActivityRow::Step(step) => {
			let mark = if working { Spinner::new().color(tokens.text.three).with_size(px(12.)).into_any_element() } else { Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.three).into_any_element() };
			h_flex().gap(px(8.)).child(div().size(px(12.)).flex_none().child(mark)).child(Words::new(step.clone(), Role::Ui, tokens.text.two).named("activity", &thing).wraps()).into_any_element()
		}
		ActivityRow::Replied => h_flex()
			.gap(px(8.))
			.child(Words::new(format!("{teacher} replied"), Role::Ui, tokens.text.one).named("activity", &thing))
			.child(div().flex_1())
			.child(keys::plain("activity", "read", "Read", cx).on_click(go_to(frame, Place::Ask, window)))
			.into_any_element(),
	};
	div().w_full().opacity(shown).child(line).into_any_element()
}

/// Activity in the page's area: the page fades out, then Activity fades in, and back on close.
pub(crate) fn takes_page(page: AnyElement, content: AnyElement, open: bool, changed: Option<Moment>, window: &mut Window, cx: &App) -> AnyElement {
	let moves = cx.look().moves.activity;
	let activity = div().id(reg("activity")).size_full().child(content).test_support().into_any_element();
	let (going, coming) = if open { (page, activity) } else { (activity, page) };
	let Some(changed) = changed else { return coming };
	let out = changed.at(moves.out, Duration::ZERO, Travel::Tone, window, cx);
	if out < 1. {
		return div().size_full().opacity(1. - out).child(going).into_any_element();
	}
	let into = changed.at(moves.into, moves.out.length, Travel::Tone, window, cx);
	div().size_full().opacity(into).child(coming).into_any_element()
}
