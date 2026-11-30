//! Quiet's bottom Follow slip (`reg:follow-slip`): docked at the foot of non-focused pages while
//! Activity is shut and the teacher's Ask round is live or just finished (whether Follow is on or
//! off). Shows live status, step count, expandable past timeline rows, and inline Back / Following
//! or Follow / Stop or Read / Go to controls.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::activity::TimelineRow;
use crate::derive::follow::SlipMark;
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::Place;
use crate::pages::activity::FollowSlipModel;

/// Draws the Follow slip at the bottom of the page panel.
pub(crate) fn follow_slip(frame: &Entity<Frame>, model: &FollowSlipModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let lists = !model.view.past.is_empty();
	let list_body = if model.open && lists {
		let rows: Vec<AnyElement> = model.view.past.iter().enumerate().map(|(i, row)| past_row(frame, row, i, cx)).collect();
		v_flex()
			.id(reg("follow-slip-list"))
			.w_full()
			.max_h(px(220.))
			.overflow_y_scroll()
			.px(px(16.))
			.py(px(8.))
			.gap(px(4.))
			.border_b_1()
			.border_color(tokens.surface.hover)
			.children(rows)
			.test_support()
			.into_any_element()
	} else {
		v_flex().w_full().into_any_element()
	};
	let mark = match model.view.mark {
		SlipMark::Live => Spinner::new().color(tokens.text.two).with_size(px(12.)).into_any_element(),
		SlipMark::Still => Icon::new(IconName::Clock).size(px(12.)).text_color(tokens.text.two).into_any_element(),
		SlipMark::Done => Icon::new(IconName::Check).size(px(12.)).text_color(tokens.status.right).into_any_element(),
	};
	let chevron = lists.then(|| {
		let icon = if model.open { IconName::ChevronDown } else { IconName::ChevronUp };
		Icon::new(icon).size(px(13.)).text_color(tokens.text.three)
	});
	let mut line_btn = Key::new(ctl("follow-slip", "line"), KeyKind::Flat)
		.flex_1()
		.min_w(px(160.))
		.h(px(36.))
		.px(px(10.))
		.gap(px(8.))
		.child(div().size(px(12.)).flex_none().child(mark))
		.child(div().flex_1().min_w_0().flex().child(Words::new(model.view.line.clone(), Role::Ui, tokens.text.one).named("follow-slip", "line").cut()))
		.children(model.view.count.clone().map(|c| Words::new(c, Role::Ui, tokens.text.three).named("follow-slip", "count")))
		.children(chevron);
	if lists {
		line_btn = line_btn.on_click(act(frame, window, Frame::toggle_slip_open));
	}
	let controls = slip_controls(frame, model, window, cx);
	let bar = h_flex().w_full().min_h(px(44.)).px(px(6.)).py(px(4.)).gap(px(6.)).flex_wrap().items_center().child(line_btn).child(controls);
	let stop_err = model.stop_error.then(|| {
		div().w_full().px(px(16.)).pb(px(8.)).child(Words::new("Stop didn't go through. Try again.", Role::Ui, tokens.status.wrong).named("follow-slip", "error").wraps())
	});
	v_flex()
		.id(reg("follow-slip"))
		.w_full()
		.flex_none()
		.bg(tokens.surface.hover)
		.border_t_1()
		.border_color(tokens.surface.track)
		.child(glide("follow-slip-list", list_body, window, cx))
		.child(bar)
		.children(stop_err)
		.test_support()
		.into_any_element()
}

fn slip_controls(frame: &Entity<Frame>, model: &FollowSlipModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let go_btn = model.go_label.clone().zip(model.view.waiting.clone()).map(|(label, action)| {
		let frame = frame.clone();
		keys::plain("follow-slip", "go", label, cx).on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
	});
	let back_btn = model.return_to_name.clone().map(|name| {
		Key::new(ctl("follow-slip", "back"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(tokens.space.key_side)
			.tip(format!("Back to {name}"))
			.child(Words::new("Back", Role::Key, tokens.text.two).named("follow-slip", "back"))
			.on_click(act(frame, window, Frame::follow_back))
	});
	let toggle_label = if model.following { "Following" } else { "Follow" };
	let next_follow = !model.following;
	let toggle_frame = frame.clone();
	let toggle_btn = Key::new(ctl("follow-slip", "toggle"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(tokens.space.key_side)
		.selected(model.following)
		.child(Words::new(toggle_label, Role::Key, if model.following { tokens.text.one } else { tokens.text.two }).named("follow-slip", "toggle"))
		.on_click(move |_, _, cx| toggle_frame.update(cx, |f, cx| f.set_follow(next_follow, cx)));
	let end_btn = model.chat_id.clone().map(|cid| {
		if model.view.mark == SlipMark::Done {
			Key::new(ctl("follow-slip", "read"), KeyKind::Flat)
				.h(tokens.size.bar_key)
				.px(tokens.space.key_side)
				.child(Words::new("Read", Role::Key, tokens.text.one).named("follow-slip", "read"))
				.on_click(go_to(frame, Place::Ask(Some(cid)), window))
		} else {
			let stop_frame = frame.clone();
			let mut key = Key::new(ctl("follow-slip", "stop"), KeyKind::Flat)
				.h(tokens.size.bar_key)
				.px(tokens.space.key_side)
				.child(Words::new("Stop", Role::Key, tokens.text.two).named("follow-slip", "stop"));
			if model.stopping {
				key = key.opacity(0.45);
			} else {
				key = key.on_click(move |_, _, cx| stop_frame.update(cx, |f, cx| f.stop_talk_turn(cid.clone(), cx)));
			}
			key
		}
	});
	h_flex().flex_none().items_center().gap(px(4.)).children(go_btn).children(back_btn).child(toggle_btn).children(end_btn).into_any_element()
}

fn past_row(frame: &Entity<Frame>, row: &TimelineRow, at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("past-{at}");
	match row {
		TimelineRow::Step { text, .. } => h_flex()
			.w_full()
			.min_h(px(28.))
			.gap(px(8.))
			.items_center()
			.child(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.three))
			.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, tokens.text.two).named("follow-slip", &thing).cut()))
			.into_any_element(),
		TimelineRow::Change { text, action, .. } => {
			let frame = frame.clone();
			let action = action.as_ref().clone();
			Key::new(ctl("follow-slip", &thing), KeyKind::Flat)
				.w_full()
				.min_h(px(28.))
				.px(px(4.))
				.gap(px(8.))
				.child(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.two))
				.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, tokens.text.one).named("follow-slip", &thing).cut()))
				.child(Icon::new(IconName::ChevronRight).size(px(12.)).text_color(tokens.text.three))
				.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
				.into_any_element()
		}
	}
}
