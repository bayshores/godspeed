//! Overdue deadline notice (`overdue-notice`): asks "Is <name> done?" for one overdue deadline, or
//! "Which of these are done?" with sharp tick rows for two or more, as a dark corner pop-up card
//! (`tokens.bar.*`) on every page that holds corner cards.

use std::collections::HashSet;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Entity, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Toggled, Window, div, px, transparent_black};

use super::corner_card::{self, Drawn};
use super::keys::{Key, KeyKind, once};
use super::marks::{check_box, empty_box_ring};
use super::popup::OnAction;
use super::scroll_edges::under_panel_fades;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::{Frame, mark_done};
use crate::look::ActiveLook as _;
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
	/// The space whose page is open, which the card does not name again.
	pub(crate) here: Option<SharedString>,
}

/// Draws the overdue deadline notice, or `None` when no overdue deadline needs asking. When
/// `on_close` is given (a card grown from its title row), the head includes the `×` close key.
pub(crate) fn overdue_notice(model: OverdueModel, on_close: Option<OnAction>, window: &mut Window, cx: &mut App) -> Option<Drawn> {
	let first = model.deadlines.first()?;
	let error_ink = cx.look().tokens.error_ink();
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
			.map(|(d, color)| check_row(&model, d, *color, window, cx))
			.collect();
		let scroll = window.use_keyed_state("overdue-notice:scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
		// The rows shrink to scroll once the card is as tall as it may be, so its keys stay in the
		// window. The box cuts off what passes its edges, so it reaches out to leave room there for a
		// row's light and ring.
		let ring = cx.look().tokens.ring.outside;
		let list = v_flex()
			.id(reg("scroll:overdue-notice"))
			.px(px(12.))
			.py(ring)
			.gap(px(4.))
			.flex_shrink_1()
			.min_h_0()
			.overflow_y_scroll()
			.track_scroll(&scroll)
			.children(rows)
			.test_support();
		under_panel_fades(list, &scroll).flex_initial().mx(px(-12.)).my(-ring)
	});
	// The tick rows each name their own space.
	let space = if multi { None } else { space_line(&model, &first.0, cx) };
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, error_ink).named("overdue-notice", "error").wraps());
	let actions = overdue_actions(&model, first, multi, &active_ticked, &unticked, cx);
	let card = corner_card::card("overdue-notice", cx).max_h(corner_card::most_height(window, cx)).child(head).children(space).children(list).children(error).child(actions).test_support();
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
			key = key.on_click(once(move |_, cx| {
				for id in &ids {
					mark_done(&frame, id, true, cx);
				}
				frame.update(cx, |frame, cx| frame.clear_overdue_ticks(&ids, cx));
			}));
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
			key = key.on_click(once(move |_, cx| frame.update(cx, |frame, cx| frame.overdue_not_yet(targets.clone(), cx))));
		} else {
			key = key.disabled(true);
		}
		key
	};
	corner_card::keys([not_yet_key, done_key]).into_any_element()
}

/// The space `deadline` belongs to, or `None` on that space's own page.
fn space_line(model: &OverdueModel, deadline: &Deadline, cx: &App) -> Option<Div> {
	if model.here.as_ref() == Some(&deadline.space_id) {
		return None;
	}
	let words = Words::new(deadline.space_name.clone(), Role::Ui, cx.look().tokens.text.two).named("overdue-notice", &format!("space-{}", deadline.id)).cut();
	Some(div().w_full().min_w_0().flex().child(words))
}

fn check_row(model: &OverdueModel, deadline: &Deadline, color_index: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let checked = model.ticked.contains(&deadline.id);
	let tokens = &cx.look().tokens;
	let (main_ink, check_fg, fill, ring) = (tokens.bar.ink, tokens.text.on_space, tokens.spaces[color_index].fill, empty_box_ring(tokens));
	let check_box = check_box(ElementId::Name(format!("check-box:overdue:{}", deadline.id).into()), checked, (fill, transparent_black(), check_fg), Some(ring), window, cx);
	let thing = format!("check-{}", deadline.id);
	let name_words = Words::new(deadline.name.clone(), Role::Body, main_ink).named("overdue-notice", &format!("name-{}", deadline.id)).cut();
	let mut row = corner_card::row(Key::new(ctl("overdue-notice", &thing), KeyKind::Bar))
		.role(A11yRole::CheckBox)
		.aria_toggled(if checked { Toggled::True } else { Toggled::False })
		.min_w_0()
		.gap(px(10.))
		.child(check_box)
		.min_h(cx.look().tokens.size.key)
		.py(px(4.))
		.child(v_flex().flex_1().min_w_0().child(div().w_full().min_w_0().flex().child(name_words)).children(space_line(model, deadline, cx)));
	if model.busy {
		row = row.disabled(true);
	} else {
		let (frame, id) = (model.frame.clone(), deadline.id.clone());
		row = row.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_overdue_tick(id.clone(), cx)));
	}
	row.into_any_element()
}
