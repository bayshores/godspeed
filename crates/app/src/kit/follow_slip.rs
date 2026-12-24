//! Follow's slip (`reg:follow-slip`): one bar-dark (`#000000`) line along the page's foot while the
//! teacher's sheet is shut and the teacher's Ask round is live or just finished. Shows live status, tabular step count, expandable past timeline rows,
//! and flat bar-word Back / Following or Follow / Stop or Read / Go to controls.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::error_line::STOP_FAILED;
use super::keys::{self, Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::scroll_edges::under_strip_fades;
use super::words::{Role, Words};
use super::{ctl, marks, reg};
use crate::derive::activity::TimelineRow;
use crate::derive::follow::SlipMark;
use crate::frame::{Frame, act, go_to};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::motion::moment::Moment;
use crate::motion::scroll::{AT_END, Follow};
use crate::motion::{self, Travel};
use crate::pages::Place;
use crate::pages::activity::FollowSlipModel;

/// The steps' scroll, which stays at the newest one until the learner scrolls up.
#[derive(Default)]
struct Steps {
	scroll: ScrollHandle,
	follow: Cell<Follow>,
	scrolled_up: Cell<bool>,
}

impl Steps {
	/// Takes the view to the newest step, which it opens on. A view the learner moved up from where
	/// the last draw placed it stays there until they come back to the end.
	fn keep_newest(&self, open: bool, window: &Window, cx: &App) {
		if !open {
			self.follow.take();
			self.scrolled_up.set(false);
			return;
		}
		let mut follow = self.follow.get();
		let at = -self.scroll.offset().y;
		if follow.let_go() && follow.placed(&self.scroll) - at > AT_END {
			self.scrolled_up.set(true);
		} else if self.scroll.max_offset().y - at <= AT_END {
			self.scrolled_up.set(false);
		}
		if !self.scrolled_up.get() {
			if follow.toward_end(&self.scroll, None, px(0.), cx.reduce_motion(), cx.background_executor().now()) {
				window.request_animation_frame();
			}
			follow.hold(true);
		}
		self.follow.set(follow);
	}
}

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

/// Draws Follow's slip along the page's foot.
pub(crate) fn follow_slip(frame: &Entity<Frame>, model: &FollowSlipModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
	let lists = !model.view.past.is_empty();
	let list_body = if lists {
		let rows: Vec<AnyElement> = model.view.past.iter().enumerate().map(|(i, row)| past_row(frame, row, i, cx)).collect();
		let steps = window.use_keyed_state("follow-slip:steps", cx, |_, _| Steps::default());
		steps.read(cx).keep_newest(model.open, window, cx);
		let scroll = steps.read(cx).scroll.clone();
		let list = v_flex()
			.id(reg("scroll:follow-slip"))
			.w_full()
			.max_h(px(288.))
			.overflow_y_scroll()
			.track_scroll(&scroll)
			.px(px(16.))
			.py(px(8.))
			.gap(px(4.))
			.children(rows)
			.test_support();
		under_strip_fades(list, &scroll, bar_t.fill).border_b_2().border_color(bar_t.border).into_any_element()
	} else {
		v_flex().w_full().into_any_element()
	};
	let mark = match model.view.mark {
		SlipMark::Live => marks::spinner(bar_t.ink, px(12.)).into_any_element(),
		SlipMark::Asks | SlipMark::Still => PixelIcon::new(PixelGlyph::PencilSmall).color(bar_t.muted).into_any_element(),
		SlipMark::Done => PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar_t.right).into_any_element(),
	};
	let turn_move = cx.look().moves.turn;
	let chevron = lists.then(|| {
		let deg = window.with_element_namespace(ElementId::Name("follow-slip:chevron".into()), |window| {
			motion::to("deg", if model.open { 90. } else { 270. }, turn_move, Travel::Place, window, cx)
		});
		PixelIcon::new(PixelGlyph::Chevron).rotate(deg.round() as i32).color(bar_t.muted)
	});
	let (line_op, line_dy) = stepped_in("line", model.view.line.clone(), window, cx);
	let count_el = model.view.count.clone().map(|c| {
		let (c_op, c_dy) = stepped_in("count", c.clone(), window, cx);
		div().relative().top(c_dy).opacity(c_op).child(Words::new(c, Role::Count, bar_t.muted).named("follow-slip", "count"))
	});
	let mut line_btn = Key::new(ctl("follow-slip", "line"), KeyKind::Bar)
		.flex_1()
		.min_w(px(160.))
		.h(cx.look().tokens.size.key)
		.pl(px(10.))
		.pr(px(14.))
		.gap(px(10.))
		.corner(px(0.))
		.child(div().size(px(12.)).flex_none().child(mark))
		.child(div().relative().top(line_dy).opacity(line_op).flex_1().min_w_0().flex().child(Words::new(model.view.line.clone(), Role::Ui, bar_t.ink).named("follow-slip", "line").cut()))
		.children(count_el)
		.children(chevron);
	if lists {
		line_btn = line_btn.aria_expanded(model.open).on_click(act(frame, window, Frame::toggle_slip_open));
	}
	let controls = slip_controls(frame, model, window, cx);
	// The line starts clear of the sidebar's edge, whose grip reaches 5 points over the page.
	let bar = h_flex().w_full().min_h(cx.look().tokens.size.key + px(4.)).pl(px(6.)).pr(px(2.)).py(px(2.)).flex_wrap().items_center().justify_end().child(line_btn).child(controls);
	let stop_err = model.stop_error.then(|| {
		div().w_full().px(px(16.)).pb(px(8.)).child(Words::new(STOP_FAILED, Role::Ui, cx.look().tokens.error_ink()).named("follow-slip", "error").wraps())
	});
	v_flex()
		.id(reg("follow-slip"))
		.relative()
		.w_full()
		.flex_none()
		.bg(bar_t.fill)
		.child(glide_open("follow-slip-list", model.open && lists, list_body, window, cx))
		.child(bar)
		.children(stop_err)
		.test_support()
		.into_any_element()
}

fn slip_plate(thing: &str, label: impl Into<gpui_kit::SharedString>, cx: &App) -> Key {
	let ink = cx.look().tokens.bar.ink;
	Key::new(ctl("follow-slip", thing), KeyKind::Tile).px(px(12.)).child(Words::new(label, Role::Key, ink).named("follow-slip", thing))
}

fn slip_controls(frame: &Entity<Frame>, model: &FollowSlipModel, window: &Window, cx: &App) -> AnyElement {
	let go_btn = model.go_label.clone().zip(model.view.waiting.clone()).map(|(label, action)| {
		let frame = frame.clone();
		keys::plain("follow-slip", "go", label, cx)
			.px(px(12.))
			.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx)))
	});
	let answer_btn = model.chat_id.clone().filter(|_| model.view.mark == SlipMark::Asks).map(|chat_id| {
		let frame = frame.clone();
		keys::plain("follow-slip", "answer", "Answer", cx)
			.px(px(12.))
			.on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.open_saved_chat(chat_id.clone(), window, cx)))
	});
	let back_btn = model.return_to_name.clone().map(|name| {
		slip_plate("back", "Back", cx)
			.tip(format!("Back to {name}"))
			.on_click(act(frame, window, Frame::follow_back))
	});
	let toggle_label = if model.following { "Following" } else { "Follow" };
	let next_follow = !model.following;
	let toggle_frame = frame.clone();
	let toggle_btn = slip_plate("toggle", toggle_label, cx).on(model.following)
		.on_click(move |_, _, cx| toggle_frame.update(cx, |f, cx| f.set_follow(next_follow, cx)));
	let end_btn = model.chat_id.clone().map(|cid| {
		if model.view.mark == SlipMark::Done {
			slip_plate("read", "Read", cx).on_click(go_to(frame, Place::SavedLesson(cid), window))
		} else {
			let stop_frame = frame.clone();
			let mut key = slip_plate("stop", "Stop", cx);
			if model.stopping {
				key = key.disabled(true);
			} else {
				key = key.on_click(move |_, _, cx| stop_frame.update(cx, |f, cx| f.stop_talk_turn(cid.clone(), cx)));
			}
			key
		}
	});
	h_flex().flex_none().items_center().gap(px(6.)).pr(px(10.)).children(answer_btn).children(go_btn).children(back_btn).child(toggle_btn).children(end_btn).into_any_element()
}

/// A row of the list that opens something: its words, with the chevron that says so.
fn opening_row(thing: &str, text: &SharedString, cx: &App) -> Key {
	let bar_t = cx.look().tokens.bar;
	Key::new(ctl("follow-slip", thing), KeyKind::Bar)
		.aria_label(text.clone())
		.w_full()
		.min_h(cx.look().tokens.size.key)
		.px(px(6.))
		.gap(px(8.))
		.child(PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar_t.ink))
		.child(div().flex_1().min_w_0().flex().child(Words::new(text.clone(), Role::Ui, bar_t.ink).named("follow-slip", thing).cut()))
		.child(PixelIcon::new(PixelGlyph::Chevron).color(bar_t.muted))
}

fn past_row(frame: &Entity<Frame>, row: &TimelineRow, at: usize, cx: &App) -> AnyElement {
	let bar_t = cx.look().tokens.bar;
	let thing = format!("past-{at}");
	match row {
		TimelineRow::Step { text, opens: Some(file), .. } => {
			let (frame, file) = (frame.clone(), file.clone());
			opening_row(&thing, text, cx).on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_open_file(&file, cx))).into_any_element()
		}
		TimelineRow::Step { text, opens: None, .. } => h_flex()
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
			opening_row(&thing, text, cx).on_click(move |_, _, cx| frame.update(cx, |f, cx| f.follow_go(action.clone(), cx))).into_any_element()
		}
	}
}
