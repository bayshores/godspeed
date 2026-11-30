//! `v0.6.83` Follow's slip (`reg:follow-slip`): one bar-dark (`#000000`) line along the page's
//! foot running right up to the 28 px right-edge strip while Activity is shut and the teacher's
//! Ask round is live or just finished. Shows live status, DotGothic16 step count, expandable past
//! timeline rows, and flat bar-word Back / Following or Follow / Stop or Read / Go to controls.

use std::time::Duration;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{Key, KeyKind};
use super::pixel::{self, NOOK_SIZE, NookKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::activity::TimelineRow;
use crate::derive::follow::SlipMark;
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::activity::FollowSlipModel;

const LINE_H: f32 = 40.;

struct SlipStepKey {
	text: SharedString,
	changed: Option<Moment>,
}

fn stepped_in(slot: &str, text: SharedString, window: &mut Window, cx: &mut App) -> (f32, gpui_kit::Pixels) {
	let state = window.use_keyed_state(ElementId::Name(format!("slip-step:{slot}").into()), cx, |_, _| SlipStepKey { text: text.clone(), changed: None });
	if state.read(cx).text != text {
		state.update(cx, |s, cx| {
			s.text = text;
			s.changed = Some(Moment::now(cx));
		});
	}
	match state.read(cx).changed {
		Some(at) => {
			let mv = cx.look().moves.hover.enter;
			let op = at.at(mv, Duration::ZERO, Travel::Tone, window, cx);
			let slide = at.at(mv, Duration::ZERO, Travel::Place, window, cx);
			(op, px(4. * (1. - slide)))
		}
		None => (1., px(0.)),
	}
}

/// Draws Follow's slip along the page's foot right up to the right-edge strip.
pub(crate) fn follow_slip(frame: &Entity<Frame>, model: &FollowSlipModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
	let lists = !model.view.past.is_empty();
	let list_body = if model.open && lists {
		let rows: Vec<AnyElement> = model.view.past.iter().enumerate().map(|(i, row)| past_row(frame, row, i, cx)).collect();
		v_flex()
			.id(reg("follow-slip-list"))
			.w_full()
			.max_h(px(288.))
			.overflow_y_scroll()
			.px(px(16.))
			.py(px(8.))
			.gap(px(4.))
			.border_b_2()
			.border_color(bar_t.border)
			.children(rows)
			.test_support()
			.into_any_element()
	} else {
		v_flex().w_full().into_any_element()
	};
	let mark = match model.view.mark {
		SlipMark::Live => Spinner::new().color(bar_t.ink).with_size(px(12.)).into_any_element(),
		SlipMark::Still => PixelIcon::new(PixelGlyph::PencilSmall).color(bar_t.muted).into_any_element(),
		SlipMark::Done => PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar_t.right).into_any_element(),
	};
	let chevron = lists.then(|| {
		let deg = if model.open { 90 } else { 270 };
		PixelIcon::new(PixelGlyph::Chevron).rotate(deg).color(bar_t.muted)
	});
	let (line_op, line_dy) = stepped_in("line", model.view.line.clone(), window, cx);
	let count_el = model.view.count.clone().map(|c| {
		let (c_op, c_dy) = stepped_in("count", c.clone(), window, cx);
		div().relative().top(c_dy).opacity(c_op).child(Words::new(c, Role::Count, bar_t.muted).named("follow-slip", "count"))
	});
	let mut line_btn = Key::new(ctl("follow-slip", "line"), KeyKind::Bar)
		.flex_1()
		.min_w(px(160.))
		.h(px(LINE_H))
		.px(px(14.))
		.gap(px(10.))
		.corner(px(0.))
		.child(div().size(px(12.)).flex_none().child(mark))
		.child(div().relative().top(line_dy).opacity(line_op).flex_1().min_w_0().flex().child(Words::new(model.view.line.clone(), Role::Ui, bar_t.ink).named("follow-slip", "line").cut()))
		.children(count_el)
		.children(chevron);
	if lists {
		line_btn = line_btn.on_click(act(frame, window, Frame::toggle_slip_open));
	}
	let controls = slip_controls(frame, model, window, cx);
	let bar = h_flex().w_full().min_h(px(LINE_H + 4.)).px(px(2.)).py(px(2.)).flex_wrap().items_center().justify_end().child(line_btn).child(controls);
	let stop_err = model.stop_error.then(|| {
		div().w_full().px(px(16.)).pb(px(8.)).child(Words::new("Stop didn't go through. Try again.", Role::Ui, bar_t.wrong).named("follow-slip", "error").wraps())
	});
	v_flex()
		.id(reg("follow-slip"))
		.relative()
		.w_full()
		.flex_none()
		.bg(bar_t.fill)
		.child(div().absolute().top(px(-NOOK_SIZE)).right_0().child(pixel::nook(NookKind::BottomRight, bar_t.fill)))
		.child(glide("follow-slip-list", list_body, window, cx))
		.child(bar)
		.children(stop_err)
		.test_support()
		.into_any_element()
}

fn bar_word(thing: &str, label: impl Into<gpui_kit::SharedString>, lit: bool, cx: &App) -> Key {
	let bar_t = cx.look().tokens.bar;
	let fg = if lit { bar_t.fill } else { bar_t.ink };
	let mut key = Key::new(ctl("follow-slip", thing), KeyKind::Bar)
		.h(px(LINE_H))
		.px(px(12.))
		.corner(px(0.))
		.child(Words::new(label, Role::Ui, fg).named("follow-slip", thing));
	if lit {
		key = key.fill(bar_t.ink);
	}
	key
}

fn slip_controls(frame: &Entity<Frame>, model: &FollowSlipModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
	let go_btn = model.go_label.clone().zip(model.view.waiting.clone()).map(|(label, action)| {
		let frame = frame.clone();
		Key::new(ctl("follow-slip", "go"), KeyKind::Bar)
			.h(tokens.size.small_key)
			.px(px(10.))
			.mr(px(6.))
			.fill(bar_t.card)
			.border_1()
			.border_color(bar_t.edge)
			.child(Words::new(label, Role::Key, bar_t.ink).named("follow-slip", "go"))
			.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
	});
	let back_btn = model.return_to_name.clone().map(|name| {
		bar_word("back", "Back", false, cx)
			.tip(format!("Back to {name}"))
			.on_click(act(frame, window, Frame::follow_back))
	});
	let toggle_label = if model.following { "Following" } else { "Follow" };
	let next_follow = !model.following;
	let toggle_frame = frame.clone();
	let toggle_btn = bar_word("toggle", toggle_label, model.following, cx)
		.on_click(move |_, _, cx| toggle_frame.update(cx, |f, cx| f.set_follow(next_follow, cx)));
	let end_btn = model.chat_id.clone().map(|cid| {
		if model.view.mark == SlipMark::Done {
			bar_word("read", "Read", false, cx).on_click(go_to(frame, Place::Ask(Some(cid)), window))
		} else {
			let stop_frame = frame.clone();
			let mut key = bar_word("stop", "Stop", false, cx);
			if model.stopping {
				key = key.opacity(0.45);
			} else {
				key = key.on_click(move |_, _, cx| stop_frame.update(cx, |f, cx| f.stop_talk_turn(cid.clone(), cx)));
			}
			key
		}
	});
	h_flex().flex_none().items_center().children(go_btn).children(back_btn).child(toggle_btn).children(end_btn).into_any_element()
}

fn past_row(frame: &Entity<Frame>, row: &TimelineRow, at: usize, cx: &App) -> AnyElement {
	let bar_t = cx.look().tokens.bar;
	let thing = format!("past-{at}");
	match row {
		TimelineRow::Step { text, .. } => h_flex()
			.w_full()
			.min_h(px(30.))
			.gap(px(8.))
			.items_center()
			.child(PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar_t.muted))
			.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, bar_t.muted).named("follow-slip", &thing).cut()))
			.into_any_element(),
		TimelineRow::Change { text, action, .. } => {
			let frame = frame.clone();
			let action = action.as_ref().clone();
			Key::new(ctl("follow-slip", &thing), KeyKind::Bar)
				.w_full()
				.min_h(px(30.))
				.px(px(6.))
				.gap(px(8.))
				.child(PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar_t.ink))
				.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, bar_t.ink).named("follow-slip", &thing).cut()))
				.child(PixelIcon::new(PixelGlyph::Chevron).color(bar_t.muted))
				.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
				.into_any_element()
		}
	}
}
