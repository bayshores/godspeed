//! Overdue deadline notice (`overdue-notice`): asks "Is <name> done?" for one overdue deadline, or
//! "Which of these are done?" with sharp tick rows for two or more, as a dark corner pop-up card
//! (`tokens.bar.*`) on every page that holds corner cards.

use std::collections::HashSet;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, div, px, transparent_black};

use super::corner_card::{self, Drawn};
use super::keys::{Key, KeyKind};
use super::marks::check_box;
use super::popup::OnAction;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::{Frame, mark_done};
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::records::deadlines::Deadline;

/// What the overdue notice needs to draw one or more overdue deadlines.
#[derive(Clone)]
pub(crate) struct OverdueModel {
	pub(crate) frame: Entity<Frame>,
	/// Overdue deadlines to ask about, oldest first, each paired with its space's color index.
	pub(crate) deadlines: Vec<(Deadline, usize)>,
	/// Which deadline ids are ticked in a multi-item notice.
	pub(crate) ticked: HashSet<SharedString>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Draws the overdue deadline notice, or `None` when no overdue deadline needs asking. When
/// `on_close` is given (a card grown from its title row), the head includes the `×` close key.
pub(crate) fn overdue_notice(model: OverdueModel, on_close: Option<OnAction>, cx: &App) -> Option<Drawn> {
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
	let title = SharedString::from(if multi { "Which of these are done?".to_owned() } else { format!("Is {} done?", first.0.name) });
	let head = corner_card::head("overdue-notice", title.clone(), on_close, cx);
	let list = multi.then(|| {
		let rows: Vec<AnyElement> = model
			.deadlines
			.iter()
			.map(|(d, color)| check_row(&model.frame, d, *color, model.ticked.contains(&d.id), model.busy, cx))
			.collect();
		v_flex().id(reg("overdue-notice-list")).w_full().gap(px(4.)).children(rows).test_support()
	});
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, tokens.error_ink()).named("overdue-notice", "error").wraps());
	let actions = overdue_actions(&model, first, multi, &active_ticked, &unticked, cx);
	let card = corner_card::card("overdue-notice", cx).child(head).children(list).children(error).child(actions).test_support();
	Some(Drawn { title, card: card.into_any_element() })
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
	let done_key = {
		// A notice comes to the learner, so the page under it keeps the one lit key.
		let mut key = corner_card::fit_key("overdue-notice", "done", "Mark done", cx);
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
		let mut key = corner_card::key("overdue-notice", "not-yet", "Not yet", cx);
		if can_not_yet {
			let frame = model.frame.clone();
			let targets = if multi { unticked.to_vec() } else { vec![(first.0.space_id.clone(), first.0.id.clone())] };
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.overdue_not_yet(targets.clone(), cx)));
		} else {
			key = key.disabled(true);
		}
		key
	};
	corner_card::keys([not_yet_key, done_key]).into_any_element()
}

/// The ring of an empty check box on the card's glass: the quiet words' tone, which keeps the marks'
/// floor of 3 to 1 there in every look, where the on and off mark's fainter ring does not.
pub(crate) fn empty_box_ring(tokens: &Tokens) -> Hsla {
	tokens.text.two
}

fn check_row(frame: &Entity<Frame>, deadline: &Deadline, color_index: usize, checked: bool, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (main_ink, quiet_ink, check_fg) = (tokens.bar.ink, tokens.text.two, tokens.text.on_space);
	let ring = empty_box_ring(tokens);
	let check_box = check_box(checked, (tokens.spaces[color_index].fill, transparent_black(), check_fg), cx).when(!checked, |empty| empty.border_2().border_color(ring));
	#[cfg(all(test, target_os = "macos"))]
	let check_box = if checked { check_box } else { crate::kit::marks::noted(check_box, "check-box", ring) };
	let thing = format!("check-{}", deadline.id);
	let name_words = Words::new(deadline.name.clone(), Role::Body, main_ink).named("overdue-notice", &format!("name-{}", deadline.id)).cut();
	let space_words = Words::new(deadline.space_name.clone(), Role::Ui, quiet_ink).named("overdue-notice", &format!("space-{}", deadline.id)).cut();
	let mut row = corner_card::row(Key::new(ctl("overdue-notice", &thing), KeyKind::Bar))
		.min_w_0()
		.gap(px(10.))
		.child(check_box)
		.min_h(cx.look().tokens.size.key)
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
