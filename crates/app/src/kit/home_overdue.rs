//! Quiet's overdue deadline notice (`overdue-notice`): asks "Is <name> done?" for one overdue
//! deadline, or "Which of these are done?" with tick rows for two or more. Used inline on Home and
//! in Frame's corner slot above `NoticeStack` on other pages.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, div, px};

use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::{Frame, mark_done};
use crate::look::ActiveLook as _;
use crate::records::deadlines::Deadline;

/// What the overdue notice needs to draw one or more overdue deadlines.
pub(crate) struct OverdueModel {
	pub(crate) frame: Entity<Frame>,
	/// Overdue deadlines to ask about, oldest first, each paired with its space's color index.
	pub(crate) deadlines: Vec<(Deadline, usize)>,
	/// Which deadline ids are ticked in a multi-item notice.
	pub(crate) ticked: HashSet<SharedString>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	/// True when drawn as a floating corner card; false when drawn inline on Home.
	pub(crate) floating: bool,
}

/// Draws the overdue deadline notice, or `None` when no overdue deadline needs asking.
pub(crate) fn overdue_notice(model: OverdueModel, max_w: Option<Pixels>, cx: &App) -> Option<AnyElement> {
	let first = model.deadlines.first()?;
	let tokens = &cx.look().tokens;
	let multi = model.deadlines.len() > 1;
	let active_ticked: Vec<(SharedString, SharedString)> = model
		.deadlines
		.iter()
		.filter(|(d, _)| model.ticked.contains(&d.id))
		.map(|(d, _)| (d.space_id.clone(), d.id.clone()))
		.collect();
	let unticked: Vec<(SharedString, SharedString)> = model
		.deadlines
		.iter()
		.filter(|(d, _)| !model.ticked.contains(&d.id))
		.map(|(d, _)| (d.space_id.clone(), d.id.clone()))
		.collect();
	let head = if multi {
		Words::new("Which of these are done?", Role::Key, tokens.text.one).named("overdue-notice", "title").wraps().into_any_element()
	} else {
		single_head(&first.0, first.1, model.floating, cx)
	};
	let list = multi.then(|| {
		let rows: Vec<AnyElement> = model
			.deadlines
			.iter()
			.map(|(d, color)| check_row(&model.frame, d, *color, model.ticked.contains(&d.id), model.busy, model.floating, cx))
			.collect();
		v_flex().id(reg("overdue-notice-list")).w_full().gap(px(2.)).children(rows).test_support()
	});
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named("overdue-notice", "error").wraps());
	let can_done = !model.busy && (!multi || !active_ticked.is_empty());
	let can_not_yet = !model.busy && (!multi || active_ticked.len() < model.deadlines.len());
	let done_key = {
		let mut key = keys::plain("overdue-notice", "done", "Mark done", cx);
		if can_done {
			let frame = model.frame.clone();
			let ids: Vec<SharedString> = if multi { active_ticked.iter().map(|(_, id)| id.clone()).collect() } else { vec![first.0.id.clone()] };
			key = key.on_click(move |_, _, cx| {
				for id in &ids {
					mark_done(&frame, id, true, cx);
				}
				frame.update(cx, |frame, cx| frame.clear_overdue_ticks(&ids, cx));
			});
		} else {
			key = key.opacity(0.45);
		}
		key
	};
	let not_yet_key = {
		let mut key = keys::quiet("overdue-notice", "not-yet", "Not yet", cx);
		if can_not_yet {
			let frame = model.frame.clone();
			let targets = if multi { unticked } else { vec![(first.0.space_id.clone(), first.0.id.clone())] };
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.overdue_not_yet(targets.clone(), cx)));
		} else {
			key = key.opacity(0.45);
		}
		key
	};
	let actions = h_flex().w_full().gap(px(8.)).pt(px(2.)).child(done_key).child(not_yet_key);
	let mut card = v_flex()
		.id(reg("overdue-notice"))
		.px(px(16.))
		.py(px(12.))
		.gap(px(8.))
		.child(head)
		.children(list)
		.children(error)
		.child(actions);
	card = if model.floating {
		let width = max_w.unwrap_or(px(292.)).min(px(292.));
		card.w(width).bg(tokens.notice.fill).border_1().border_color(tokens.notice.rim).rounded(tokens.card.radius).occlude()
	} else {
		card.w_full().bg(tokens.surface.hover).rounded(tokens.radius.raised)
	};
	Some(card.test_support().into_any_element())
}

fn single_head(deadline: &Deadline, color: usize, floating: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let title = format!("Is {} done?", deadline.name);
	let title_words = Words::new(title, Role::Key, tokens.text.one).named("overdue-notice", "title").wraps();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, tokens.text.three).named("overdue-notice", "space").cut();
	if floating {
		v_flex()
			.w_full()
			.min_w_0()
			.gap(px(2.))
			.child(h_flex().w_full().min_w_0().items_start().gap(px(8.)).child(div().pt(px(6.)).flex_none().child(square(color, cx))).child(div().flex_1().min_w_0().child(title_words)))
			.child(div().w_full().min_w_0().flex().child(space_words))
			.into_any_element()
	} else {
		h_flex()
			.w_full()
			.min_w_0()
			.items_center()
			.gap(px(8.))
			.child(square(color, cx))
			.child(div().flex_1().min_w_0().child(title_words))
			.child(div().max_w(px(220.)).min_w_0().flex().child(space_words))
			.into_any_element()
	}
}

fn check_row(frame: &Entity<Frame>, deadline: &Deadline, color_index: usize, checked: bool, busy: bool, floating: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let box_fill = if checked { tokens.spaces[color_index].fill } else { tokens.surface.track };
	let check_box = div()
		.size(px(16.))
		.flex_none()
		.rounded(tokens.radius.mark_key)
		.bg(box_fill)
		.flex()
		.items_center()
		.justify_center()
		.children(checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(tokens.text.on_main)));
	let thing = format!("check-{}", deadline.id);
	let name_words = Words::new(deadline.name.clone(), Role::Body, tokens.text.one).named("overdue-notice", &format!("name-{}", deadline.id)).cut();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, tokens.text.three).named("overdue-notice", &format!("space-{}", deadline.id)).cut();
	let mut row = Key::new(ctl("overdue-notice", &thing), KeyKind::Flat).w_full().min_w_0().px(px(6.)).gap(px(8.)).child(check_box);
	row = if floating {
		row.min_h(px(36.)).py(px(4.)).child(v_flex().flex_1().min_w_0().child(div().w_full().min_w_0().flex().child(name_words)).child(div().w_full().min_w_0().flex().child(space_words)))
	} else {
		row.h(px(32.)).child(div().flex_1().min_w_0().flex().child(name_words)).child(div().max_w(px(200.)).min_w_0().flex().child(space_words))
	};
	if busy {
		row = row.opacity(0.5);
	} else {
		let (frame, id) = (frame.clone(), deadline.id.clone());
		row = row.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_overdue_tick(id.clone(), cx)));
	}
	row.into_any_element()
}
