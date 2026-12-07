//! Overdue deadline notice (`overdue-notice`): asks "Is <name> done?" for one overdue deadline, or
//! "Which of these are done?" with sharp tick rows for two or more, as a dark corner pop-up card
//! (`tokens.bar.*`) on every page but Home, whose next card asks instead.

use std::collections::HashSet;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, div, px};

use super::dialog;
use super::keys::{self, Key, KeyKind};
use super::marks::check_box;
use super::pixel;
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
}

/// Draws the overdue deadline notice, or `None` when no overdue deadline needs asking.
pub(crate) fn overdue_notice(model: OverdueModel, max_w: Pixels, cx: &App) -> Option<AnyElement> {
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
	let title = if multi { "Which of these are done?".to_owned() } else { format!("Is {} done?", first.0.name) };
	let head = Words::new(title, Role::Section, bar.ink).named("overdue-notice", "title").wraps();
	let list = multi.then(|| {
		let rows: Vec<AnyElement> = model
			.deadlines
			.iter()
			.map(|(d, color)| check_row(&model.frame, d, *color, model.ticked.contains(&d.id), model.busy, cx))
			.collect();
		v_flex().id(reg("overdue-notice-list")).w_full().gap(px(4.)).children(rows).test_support()
	});
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, tokens.floating_popup_wrong()).named("overdue-notice", "error").wraps());
	let actions = overdue_actions(&model, first, multi, &active_ticked, &unticked, cx);
	let width = max_w.min(px(312.));
	let card = v_flex()
			.id(reg("overdue-notice"))
			.relative()
			.w(width)
			.pl(px(18.))
			.pr(px(16.))
			.py(px(14.))
			.gap(px(8.))
			.occlude()
			.child(pixel::floating_popup_backdrop(tokens.floating_popup_fill()))
			.child(head)
			.children(list)
			.children(error)
			.child(actions)
			.test_support();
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
	let can_done = !model.busy && (!multi || !active_ticked.is_empty());
	let can_not_yet = !model.busy && (!multi || active_ticked.len() < model.deadlines.len());
	let shared_color = model.deadlines.iter().all(|(d, _)| d.space_id == first.0.space_id).then_some(first.1);
	let done_key = {
		let mut key = match shared_color {
			Some(color_idx) => keys::space_main("overdue-notice", "done", "Mark done", color_idx, cx),
			None => dialog::main_key("overdue-notice", "done", "Mark done", cx),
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
			key = key.disabled(true);
		}
		key
	};
	let not_yet_key = {
		let mut key = dialog::plain_key("overdue-notice", "not-yet", "Not yet", cx);
		if can_not_yet {
			let frame = model.frame.clone();
			let targets = if multi { unticked.to_vec() } else { vec![(first.0.space_id.clone(), first.0.id.clone())] };
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.overdue_not_yet(targets.clone(), cx)));
		} else {
			key = key.disabled(true);
		}
		key
	};
	h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(not_yet_key).child(done_key).into_any_element()
}

fn check_row(frame: &Entity<Frame>, deadline: &Deadline, color_index: usize, checked: bool, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	// Translucent bar ink keeps the unchecked box visible over both rest and hovered popup rows.
	let (main_ink, quiet_ink, unchecked_bg, check_fg) = (tokens.bar.ink, tokens.floating_popup_muted(), tokens.bar.ink.opacity(0.22), tokens.text.on_space);
	let check_box = check_box(checked, (tokens.spaces[color_index].fill, unchecked_bg, check_fg), cx);
	let thing = format!("check-{}", deadline.id);
	let name_words = Words::new(deadline.name.clone(), Role::Body, main_ink).named("overdue-notice", &format!("name-{}", deadline.id)).cut();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, quiet_ink).named("overdue-notice", &format!("space-{}", deadline.id)).cut();
	let mut row = Key::new(ctl("overdue-notice", &thing), KeyKind::Bar)
		.on_floating_popup()
		.w_full()
		.min_w_0()
		.px(px(8.))
		.gap(px(10.))
		.child(check_box)
		.min_h(px(36.))
		.py(px(4.))
		.child(v_flex().flex_1().min_w_0().child(div().w_full().min_w_0().flex().child(name_words)).child(div().w_full().min_w_0().flex().child(space_words)));
	if busy {
		row = row.disabled(true);
	} else {
		let (frame, id) = (frame.clone(), deadline.id.clone());
		row = row.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_overdue_tick(id.clone(), cx)));
	}
	row.into_any_element()
}
