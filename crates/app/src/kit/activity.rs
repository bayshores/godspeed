//! Teacher Activity panel (dark bar surface): dark head with teacher square + name,
//! `Follow` / `Following` bar word, and Close/Hide, over tile-grouped sections (`You asked`,
//! `Running in the background`, `Recent`, `Graph costs`).

use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::activity_sections::{costs_section, jobs_section, recent_section, section_head};
use super::corner_room;
use super::dialog;
use super::keys::{Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, TipPlace, Words};
use super::{ctl, reg};
use crate::derive::activity::{AskedRow, AskedState, TimelineRow};
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::activity::{ActivityPanelModel, ActivityRow};

/// Activity's dark head and scrollable list, filling the room the frame gives them.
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
	let bar = &tokens.bar;
	let close = if hides {
		Key::new(ctl("activity", "hide"), KeyKind::Bar)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new("Hide", Role::Key, bar.muted).named("activity", "hide"))
	} else {
		Key::new(ctl("activity", "close"), KeyKind::Bar)
			.size(tokens.size.small_key)
			.justify_center()
			.tip("Close")
			.child(PixelIcon::new(PixelGlyph::Close).color(bar.muted))
	};
	let follow_frame = frame.clone();
	let mut follow = Key::new(ctl("activity", "follow"), KeyKind::OnPopup)
		.selected(follow_on)
		.h(tokens.size.small_key)
		.px(px(10.))
		.child(Words::new(if follow_on { "Following" } else { "Follow" }, Role::Key, bar.ink).named("activity", "follow"))
		.on_click(move |_, _, cx| follow_frame.update(cx, |frame, cx| frame.set_follow(!follow_on, cx)));
	if follow_on {
		follow = follow.fill(bar.hover);
	}
	let working = live.asked_rows.iter().any(|r| r.state == AskedState::Working);
	let head_words = if working { SharedString::from("Working") } else { teacher.clone() };
	let head = h_flex()
		.id(reg("activity:head"))
		.h(tokens.size.bar_h)
		.flex_none()
		.pl(px(18.))
		.pr(px(8.))
		.gap(px(8.))
		.bg(bar.fill)
		.child(div().size(px(8.)).flex_none().bg(bar.ink))
		.child(div().flex_1().min_w_0().flex().child(Words::new(head_words, Role::Ui, bar.ink).named("activity", "teacher").cut().tip_place(TipPlace::LeftOfRow)))
		.child(follow)
		.child(close.on_click(act(frame, window, Frame::close_activity)))
		.test_support();

	let mut sections: Vec<AnyElement> = Vec::new();
	if live.is_empty() && watched.is_empty() {
		sections.push(Words::new(format!("Nothing yet. What {teacher} reads and builds shows here."), Role::Ui, bar.muted).named("activity", "idle").wraps().into_any_element());
	} else {
		if live.asked_rows.is_empty() && !watched.is_empty() {
			let rows = || watched.iter().map(|(_, row)| row);
			let busy = !rows().any(|row| *row == ActivityRow::Replied) && rows().any(|row| matches!(row, ActivityRow::Asked(_) | ActivityRow::Working(_)));
			let newest_step = rows().rposition(|row| matches!(row, ActivityRow::Step(_)));
			let items: Vec<AnyElement> = watched
				.iter()
				.enumerate()
				.map(|(at, (number, row))| watched_row(frame, teacher, (row, *number), at, busy && Some(at) == newest_step, window, cx))
				.collect();
			sections.push(v_flex().w_full().gap(px(10.)).children(items).into_any_element());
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
	let bg = cx.look().tokens.bar.fill;
	let list = div()
		.id(reg("scroll:activity"))
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.child(v_flex().id(reg("activity:list")).w_full().px(px(18.)).pt(px(12.)).pb(px(18.)).gap(px(24.)).children(sections).test_support())
		.child(corner_room::foot(cx))
		.test_support();
	v_flex().size_full().bg(bg).child(head).child(list).into_any_element()
}

fn asked_section(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, window: &Window, cx: &App) -> Option<AnyElement> {
	if live.asked_unsent.is_empty() && live.asked_rows.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let unsent: Vec<AnyElement> = live
		.asked_unsent
		.iter()
		.enumerate()
		.map(|(i, ask)| {
			let f = frame.clone();
			let retry_line = ask.line.clone();
			let retry_space = ask.space_id.clone();
			h_flex()
				.w_full()
				.px(px(12.))
				.py(px(8.))
				.gap(px(8.))
				.rounded(tokens.radius.row)
				.bg(bar.card)
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(div().w_full().min_w_0().flex().child(Words::new(ask.line.clone(), Role::Ui, bar.ink).named("activity", &format!("unsent-{i}")).cut().tip_place(TipPlace::LeftOfRow)))
						.child(Words::new("It didn't go through.", Role::Small, bar.wrong).named("activity", &format!("unsent-err-{i}"))),
				)
				.child(
					dialog::main_key("activity", &format!("retry-{i}"), "Try again", cx)
						.small()
						.on_click(move |_, _, cx| f.update(cx, |f, cx| f.retry_unsent_ask(retry_line.clone(), retry_space.clone(), cx))),
				)
				.into_any_element()
		})
		.collect();
	let rows: Vec<AnyElement> = live.asked_rows.iter().map(|row| asked_row(frame, teacher, live, row, window, cx)).collect();
	Some(
		v_flex()
			.id(reg("activity:asked"))
			.w_full()
			.gap(px(8.))
			.child(section_head("You asked", "asked-head", cx))
			.child(v_flex().w_full().gap(px(4.)).children(unsent).children(rows))
			.test_support()
			.into_any_element(),
	)
}

fn asked_row(frame: &Entity<Frame>, teacher: &SharedString, live: &ActivityPanelModel, row: &AskedRow, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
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
			let mut key = dialog::plain_key("activity", &format!("stop-{}", row.id), "Stop", cx).small();
			if stopping {
				key = key.disabled(true);
			} else {
				key = key.on_click(move |_, _, cx| f.update(cx, |f, cx| f.stop_talk_turn(cid.clone(), cx)));
			}
			key
		}
		AskedState::NeedsYou => dialog::main_key("activity", &format!("open-{}", row.id), "Answer", cx).small().on_click(go_to(frame, Place::SavedLesson(row.id.clone()), window)),
		AskedState::Replied => dialog::plain_key("activity", &format!("open-{}", row.id), "Read", cx).small().on_click(go_to(frame, Place::SavedLesson(row.id.clone()), window)),
	};
	let steps: Vec<AnyElement> = if row.state == AskedState::Working && live.round_chat_id.as_ref() == Some(&row.id) {
		let last_idx = live.round_rows.len().saturating_sub(1);
		live.round_rows.iter().enumerate().map(|(i, step)| timeline_step_row(frame, step, i, i == last_idx, cx)).collect()
	} else {
		Vec::new()
	};
	let stop_err = live.stop_errors.get(&row.id).cloned().map(|err| Words::new(err, Role::Ui, bar.wrong).named("activity", &format!("stop-err-{}", row.id)).wraps());
	v_flex()
		.w_full()
		.px(px(12.))
		.py(px(8.))
		.gap(px(6.))
		.rounded(tokens.radius.row)
		.bg(bar.card)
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
						.child(div().w_full().min_w_0().flex().child(Words::new(row.title.clone(), Role::Ui, bar.ink).named("activity", &format!("asked-{}", row.id)).cut().tip_place(TipPlace::LeftOfRow)))
						.children(subtitle.map(|s| Words::new(s, Role::Small, if row.state == AskedState::NeedsYou { bar.soon } else { bar.muted }).named("activity", &format!("says-{}", row.id)))),
				)
				.child(action_btn),
		)
		.children((!steps.is_empty()).then(|| v_flex().w_full().pl(px(4.)).gap(px(4.)).children(steps)))
		.children(stop_err)
		.into_any_element()
}

fn timeline_step_row(frame: &Entity<Frame>, step: &TimelineRow, at: usize, active: bool, cx: &App) -> AnyElement {
	let bar = &cx.look().tokens.bar;
	let mark = if active {
		Spinner::new().color(bar.muted).with_size(px(12.)).into_any_element()
	} else {
		PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar.muted).into_any_element()
	};
	let thing = format!("step-{at}");
	match step {
		TimelineRow::Step { text, .. } => h_flex()
			.w_full()
			.gap(px(8.))
			.items_center()
			.child(div().size(px(12.)).flex_none().child(mark))
			.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Small, bar.muted).named("activity", &thing).cut().tip_place(TipPlace::LeftOfRow)))
			.into_any_element(),
		TimelineRow::Change { text, action, .. } => {
			let f = frame.clone();
			let action = action.as_ref().clone();
			Key::new(ctl("activity", &thing), KeyKind::Bar)
				.w_full()
				.min_h(px(26.))
				.px(px(4.))
				.gap(px(8.))
				.child(div().size(px(12.)).flex_none().child(mark))
				.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Small, bar.ink).named("activity", &thing).cut().tip_place(TipPlace::LeftOfRow)))
				.on_click(move |_, _, cx| f.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
				.into_any_element()
		}
	}
}

/// One row of the scripted `watched` list, fading in from the moment `number` is first drawn.
fn watched_row(frame: &Entity<Frame>, teacher: &SharedString, (row, number): (&ActivityRow, u64), at: usize, working: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let landed = Moment::first_drawn(ElementId::Name(format!("activity:row-{number}").into()), window, cx);
	let shown = landed.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx);
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let thing = format!("row-{at}");
	let line = match row {
		ActivityRow::Asked(asked) => v_flex()
			.px(px(12.))
			.py(px(8.))
			.gap(px(2.))
			.rounded(tokens.radius.row)
			.bg(bar.card)
			.child(Words::new("You asked", Role::Small, bar.muted).named("activity", &format!("{thing}-head")))
			.child(Words::new(asked.clone(), Role::Ui, bar.ink).named("activity", &thing).wraps())
			.into_any_element(),
		ActivityRow::Working(sentence) => Words::new(sentence.clone(), Role::Ui, bar.ink).named("activity", &thing).wraps().into_any_element(),
		ActivityRow::Step(step) => {
			let mark = if working { Spinner::new().color(bar.muted).with_size(px(12.)).into_any_element() } else { PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar.muted).into_any_element() };
			h_flex().gap(px(8.)).child(div().size(px(12.)).flex_none().child(mark)).child(Words::new(step.clone(), Role::Ui, bar.muted).named("activity", &thing).wraps()).into_any_element()
		}
		ActivityRow::Replied => h_flex()
			.px(px(12.))
			.py(px(8.))
			.gap(px(8.))
			.rounded(tokens.radius.row)
			.bg(bar.card)
			.items_center()
			.child(Words::new(format!("{teacher} replied"), Role::Ui, bar.ink).named("activity", &thing))
			.child(div().flex_1())
			.child(dialog::plain_key("activity", "read", "Read", cx).small().on_click(go_to(frame, Place::Home, window)))
			.into_any_element(),
	};
	div().w_full().opacity(shown).child(line).into_any_element()
}

/// Activity in the page's area: the page fades out, then Activity fades in, and back on close.
/// Returns `(element, close_settled)` so the frame can drop `activity_changed` once closing finishes.
pub(crate) fn takes_page(page: AnyElement, content: AnyElement, open: bool, changed: Option<Moment>, window: &mut Window, cx: &App) -> (AnyElement, bool) {
	let moves = cx.look().moves.activity;
	let activity = div().id(reg("activity")).size_full().child(content).test_support().into_any_element();
	let (going, coming) = if open { (page, activity) } else { (activity, page) };
	let Some(changed) = changed else { return (coming, false) };
	let out = changed.at(moves.out, Duration::ZERO, Travel::Tone, window, cx);
	if out < 1. {
		return (div().size_full().opacity(1. - out).child(going).into_any_element(), false);
	}
	let into = changed.at(moves.into, moves.out.length, Travel::Tone, window, cx);
	(div().size_full().opacity(into).child(coming).into_any_element(), !open && into >= 1.)
}
