//! `v0.6.83` overdue deadline notice (`overdue-notice`): asks "Is <name> done?" for one overdue
//! deadline, or "Which of these are done?" with sharp tick rows for two or more. Renders as a
//! `.lh-sheet` inline on Home and as a dark `.lh-popup` corner card (`tokens.bar.*`) on other pages.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, div, px};

use super::keys::{self, Key, KeyKind};
use super::marks::square;
use super::pixel::{self, SHEET_STEP};
use super::sheet::sheet;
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
	/// True when drawn as a floating corner `.lh-popup`; false when drawn inline on Home.
	pub(crate) floating: bool,
}

/// Draws the overdue deadline notice, or `None` when no overdue deadline needs asking.
pub(crate) fn overdue_notice(model: OverdueModel, max_w: Option<Pixels>, cx: &App) -> Option<AnyElement> {
	let first = model.deadlines.first()?;
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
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
	let head_ink = if model.floating { bar.ink } else { tokens.text.one };
	let err_ink = if model.floating { bar.wrong } else { tokens.status.wrong };
	let head = if multi {
		Words::new("Which of these are done?", Role::Section, head_ink).named("overdue-notice", "title").wraps().into_any_element()
	} else {
		single_head(&first.0, first.1, model.floating, cx)
	};
	let list = multi.then(|| {
		let rows: Vec<AnyElement> = model
			.deadlines
			.iter()
			.map(|(d, color)| check_row(&model.frame, d, *color, model.ticked.contains(&d.id), model.busy, model.floating, cx))
			.collect();
		v_flex().id(reg("overdue-notice-list")).w_full().gap(px(4.)).children(rows).test_support()
	});
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, err_ink).named("overdue-notice", "error").wraps());
	let actions = overdue_actions(&model, first, multi, &active_ticked, &unticked, cx);
	let card = if model.floating {
		let width = max_w.unwrap_or(px(312.)).min(px(312.));
		let rim = (bar.rim != bar.fill).then_some(bar.rim);
		v_flex()
			.id(reg("overdue-notice"))
			.relative()
			.w(width)
			.px(px(18.))
			.py(px(16.))
			.gap(px(8.))
			.occlude()
			.child(pixel::stepped_popup_backdrop(bar.fill, rim, [SHEET_STEP; 4]))
			.child(head)
			.children(list)
			.children(error)
			.child(actions)
			.test_support()
	} else {
		sheet(None, cx)
			.id(reg("overdue-notice"))
			.w_full()
			.flex()
			.flex_col()
			.px(px(24.))
			.py(px(18.))
			.gap(px(10.))
			.child(head)
			.children(list)
			.children(error)
			.child(actions)
			.test_support()
	};
	Some(card.into_any_element())
}

fn overdue_actions(
	model: &OverdueModel,
	first: &(Deadline, usize),
	multi: bool,
	active_ticked: &[(SharedString, SharedString)],
	unticked: &[(SharedString, SharedString)],
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let can_done = !model.busy && (!multi || !active_ticked.is_empty());
	let can_not_yet = !model.busy && (!multi || active_ticked.len() < model.deadlines.len());
	let done_key = {
		let mut key = if model.floating {
			Key::new(ctl("overdue-notice", "done"), KeyKind::Bar)
				.fill(bar.ink)
				.h(tokens.size.small_key)
				.px(px(12.))
				.child(Words::new("Mark done", Role::Key, bar.fill).named("overdue-notice", "done"))
		} else {
			keys::plain("overdue-notice", "done", "Mark done", cx)
		};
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
		let mut key = if model.floating {
			Key::new(ctl("overdue-notice", "not-yet"), KeyKind::Bar)
				.h(tokens.size.small_key)
				.px(px(10.))
				.child(Words::new("Not yet", Role::Key, bar.muted).named("overdue-notice", "not-yet"))
		} else {
			keys::quiet("overdue-notice", "not-yet", "Not yet", cx)
		};
		if can_not_yet {
			let frame = model.frame.clone();
			let targets = if multi { unticked.to_vec() } else { vec![(first.0.space_id.clone(), first.0.id.clone())] };
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.overdue_not_yet(targets.clone(), cx)));
		} else {
			key = key.opacity(0.45);
		}
		key
	};
	h_flex().w_full().gap(px(8.)).pt(px(2.)).child(done_key).child(not_yet_key).into_any_element()
}

fn single_head(deadline: &Deadline, color: usize, floating: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (main_ink, quiet_ink) = if floating { (tokens.bar.ink, tokens.bar.muted) } else { (tokens.text.one, tokens.text.two) };
	let title = format!("Is {} done?", deadline.name);
	let title_words = Words::new(title, Role::Section, main_ink).named("overdue-notice", "title").wraps();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, quiet_ink).named("overdue-notice", "space").cut();
	if floating {
		v_flex()
			.w_full()
			.min_w_0()
			.gap(px(2.))
			.child(h_flex().w_full().min_w_0().items_start().gap(px(8.)).child(div().pt(px(5.)).flex_none().child(square(color, cx).size(px(10.)))).child(div().flex_1().min_w_0().child(title_words)))
			.child(div().w_full().min_w_0().flex().child(space_words))
			.into_any_element()
	} else {
		h_flex()
			.w_full()
			.min_w_0()
			.items_center()
			.gap(px(10.))
			.child(square(color, cx).size(px(10.)))
			.child(div().flex_1().min_w_0().child(title_words))
			.child(div().max_w(px(220.)).min_w_0().flex().child(space_words))
			.into_any_element()
	}
}

fn check_row(frame: &Entity<Frame>, deadline: &Deadline, color_index: usize, checked: bool, busy: bool, floating: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (main_ink, quiet_ink, unchecked_bg, check_fg, kind) = if floating {
		(tokens.bar.ink, tokens.bar.muted, tokens.bar.border, tokens.text.on_space, KeyKind::Bar)
	} else {
		(tokens.text.one, tokens.text.two, tokens.surface.track, tokens.text.on_space, KeyKind::Flat)
	};
	let box_fill = if checked { tokens.spaces[color_index].fill } else { unchecked_bg };
	let check_box = div()
		.size(px(16.))
		.flex_none()
		.rounded(tokens.radius.mark_key)
		.bg(box_fill)
		.flex()
		.items_center()
		.justify_center()
		.children(checked.then(|| Icon::new(IconName::Check).size(px(11.)).text_color(check_fg)));
	let thing = format!("check-{}", deadline.id);
	let name_words = Words::new(deadline.name.clone(), Role::Body, main_ink).named("overdue-notice", &format!("name-{}", deadline.id)).cut();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, quiet_ink).named("overdue-notice", &format!("space-{}", deadline.id)).cut();
	let mut row = Key::new(ctl("overdue-notice", &thing), kind).w_full().min_w_0().px(px(8.)).gap(px(10.)).child(check_box);
	if !floating {
		row = row.row_accent(tokens.spaces[color_index % tokens.spaces.len()].spot);
	}
	row = if floating {
		row.min_h(px(36.)).py(px(4.)).child(v_flex().flex_1().min_w_0().child(div().w_full().min_w_0().flex().child(name_words)).child(div().w_full().min_w_0().flex().child(space_words)))
	} else {
		row.h(px(36.)).child(div().flex_1().min_w_0().flex().child(name_words)).child(div().max_w(px(200.)).min_w_0().flex().child(space_words))
	};
	if busy {
		row = row.opacity(0.5);
	} else {
		let (frame, id) = (frame.clone(), deadline.id.clone());
		row = row.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_overdue_tick(id.clone(), cx)));
	}
	row.into_any_element()
}
