//! Activity's head, scrollable list container, "You asked" section, and scripted `watched` rows.
//! The lower sections (`Running in the background`, `Recent`, `Graph costs`) live in the sibling
//! `activity_sections` module.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::activity_sections::{costs_section, jobs_section, recent_section, section_head};
use super::choice;
use super::keys::{self, Key, KeyKind};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::activity::{AskedRow, AskedState, TimelineRow};
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::activity::{ActivityPanelModel, ActivityRow};

/// Activity's head and scrollable list, filling the room the look gives them.
pub(crate) fn content(
	frame: &Entity<Frame>,
	teacher: &SharedString,
	watched: &[(u64, ActivityRow)],
	live: &ActivityPanelModel,
	(follow_on, hides): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let close = if hides {
		Key::new(ctl("activity", "hide"), KeyKind::Flat).h(tokens.size.bar_key).px(tokens.space.key_side).child(Words::new("Hide", Role::Key, tokens.text.two).named("activity", "hide"))
	} else {
		keys::icon("activity", "close", IconName::Close, "Close", cx)
	};
	let follow_frame = frame.clone();
	let follow = choice::switch("activity", "follow", follow_on, "Follow", Rc::new(move |on, _, cx| follow_frame.update(cx, |frame, cx| frame.set_follow(on, cx))), window, cx);
	let tokens = &cx.look().tokens;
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
	let mut sections: Vec<AnyElement> = Vec::new();
	if live.is_empty() && watched.is_empty() {
		sections.push(Words::new(format!("Nothing yet. What {teacher} reads and builds shows here."), Role::Ui, tokens.text.two).named("activity", "idle").wraps().into_any_element());
	} else {
		if live.asked_rows.is_empty() && !watched.is_empty() {
			let rows = || watched.iter().map(|(_, row)| row);
			let working = !rows().any(|row| *row == ActivityRow::Replied) && rows().any(|row| matches!(row, ActivityRow::Asked(_) | ActivityRow::Working(_)));
			let newest_step = rows().rposition(|row| matches!(row, ActivityRow::Step(_)));
			let items: Vec<AnyElement> = watched
				.iter()
				.enumerate()
				.map(|(at, (number, row))| watched_row(frame, teacher, (row, *number), at, working && Some(at) == newest_step, window, cx))
				.collect();
			sections.push(v_flex().w_full().gap(px(12.)).children(items).into_any_element());
		}
		if let Some(asked) = asked_section(frame, teacher, live, window, cx) {
			sections.push(asked);
		}
		if let Some(jobs) = jobs_section(frame, teacher, live, window, cx) {
			sections.push(jobs);
		}
		if let Some(recent) = recent_section(frame, &live.recent, live.now_ms, cx) {
			sections.push(recent);
		}
		if let Some(costs) = &live.graph_costs {
			sections.push(costs_section(costs, live.now_ms, cx));
		}
	}
	let list = div()
		.id(reg("scroll:activity"))
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.child(v_flex().id(reg("activity:list")).w_full().px(px(16.)).pt(px(8.)).pb(px(16.)).gap(px(20.)).children(sections).test_support())
		.test_support();
	v_flex().size_full().child(head).child(list).into_any_element()
}

fn asked_section(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, window: &Window, cx: &App) -> Option<AnyElement> {
	if live.asked_unsent.is_empty() && live.asked_rows.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let unsent: Vec<AnyElement> = live
		.asked_unsent
		.iter()
		.enumerate()
		.map(|(i, line)| {
			let f = frame.clone();
			let retry_line = line.clone();
			h_flex()
				.w_full()
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(div().w_full().min_w_0().flex().child(Words::new(line.clone(), Role::Body, tokens.text.one).named("activity", &format!("unsent-{i}")).cut()))
						.child(Words::new("It didn't go through.", Role::Ui, tokens.status.wrong).named("activity", &format!("unsent-err-{i}"))),
				)
				.child(keys::main("activity", &format!("retry-{i}"), "Try again", cx).on_click(move |_, _, cx| f.update(cx, |f, cx| f.retry_unsent_ask(retry_line.clone(), cx))))
				.into_any_element()
		})
		.collect();
	let rows: Vec<AnyElement> = live.asked_rows.iter().map(|row| asked_row(frame, teacher, live, row, window, cx)).collect();
	Some(
		v_flex()
			.id(reg("activity:asked"))
			.w_full()
			.gap(px(6.))
			.child(section_head("You asked", "asked-head", cx))
			.children(unsent)
			.children(rows)
			.test_support()
			.into_any_element(),
	)
}

fn asked_row(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, row: &AskedRow, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let subtitle = match row.state {
		AskedState::Working => None,
		AskedState::NeedsYou => Some(format!("{teacher} needs you")),
		AskedState::Replied => Some(format!("{teacher} replied")),
	};
	let action_btn = match row.state {
		AskedState::Working => {
			let stopping = live.stopping_talks.contains(&row.id);
			let f = frame.clone();
			let cid = row.id.clone();
			let mut key = keys::plain("activity", &format!("stop-{}", row.id), "Stop", cx);
			if stopping {
				key = key.opacity(0.45);
			} else {
				key = key.on_click(move |_, _, cx| f.update(cx, |f, cx| f.stop_talk_turn(cid.clone(), cx)));
			}
			key
		}
		AskedState::NeedsYou => keys::main("activity", &format!("open-{}", row.id), "Answer", cx).on_click(go_to(frame, Place::Ask(Some(row.id.clone())), window)),
		AskedState::Replied => keys::plain("activity", &format!("open-{}", row.id), "Read", cx).on_click(go_to(frame, Place::Ask(Some(row.id.clone())), window)),
	};
	let steps: Vec<AnyElement> = if row.state == AskedState::Working && live.round_chat_id.as_ref() == Some(&row.id) {
		let last_idx = live.round_rows.len().saturating_sub(1);
		live.round_rows.iter().enumerate().map(|(i, step)| timeline_step_row(frame, step, i, i == last_idx, cx)).collect()
	} else {
		Vec::new()
	};
	let stop_err = live.stop_errors.get(&row.id).cloned().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named("activity", &format!("stop-err-{}", row.id)).wraps());
	v_flex()
		.w_full()
		.py(px(6.))
		.gap(px(6.))
		.child(
			h_flex()
				.w_full()
				.gap(px(8.))
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(div().w_full().min_w_0().flex().child(Words::new(row.title.clone(), Role::Body, tokens.text.one).named("activity", &format!("asked-{}", row.id)).cut()))
						.children(subtitle.map(|s| Words::new(s, Role::Ui, if row.state == AskedState::NeedsYou { tokens.status.soon } else { tokens.text.two }).named("activity", &format!("says-{}", row.id)))),
				)
				.child(action_btn),
		)
		.children((!steps.is_empty()).then(|| v_flex().w_full().pl(px(4.)).gap(px(4.)).children(steps)))
		.children(stop_err)
		.into_any_element()
}

fn timeline_step_row(frame: &Entity<Frame>, step: &TimelineRow, at: usize, active: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mark = if active {
		Spinner::new().color(tokens.text.three).with_size(px(12.)).into_any_element()
	} else {
		Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.three).into_any_element()
	};
	let thing = format!("step-{at}");
	match step {
		TimelineRow::Step { text, .. } => h_flex()
			.w_full()
			.gap(px(8.))
			.items_center()
			.child(div().size(px(12.)).flex_none().child(mark))
			.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, tokens.text.two).named("activity", &thing).cut()))
			.into_any_element(),
		TimelineRow::Change { text, action, .. } => {
			let f = frame.clone();
			let action = action.as_ref().clone();
			Key::new(ctl("activity", &thing), KeyKind::Flat)
				.w_full()
				.min_h(px(26.))
				.px(px(4.))
				.gap(px(8.))
				.child(div().size(px(12.)).flex_none().child(mark))
				.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, tokens.text.one).named("activity", &thing).cut()))
				.on_click(move |_, _, cx| f.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
				.into_any_element()
		}
	}
}

/// One row of the scripted `watched` list, fading in from the moment `number` is first drawn.
fn watched_row(frame: &Entity<Frame>, teacher: &SharedString, (row, number): (&ActivityRow, u64), at: usize, working: bool, window: &mut Window, cx: &mut App) -> AnyElement {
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
			.child(keys::plain("activity", "read", "Read", cx).on_click(go_to(frame, Place::Ask(None), window)))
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
