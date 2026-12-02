//! The top card's Change date key: a calendar card under it, set to the deadline's day, where a
//! day picked moves the deadline there as a drag in the week does, with the same notice and Undo.

use gpui_kit::component::calendar::Calendar;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, Window, div};

use crate::kit::keys::{self, Key};
use crate::kit::popup;
use crate::pages::home::HomeModel;

/// The key, wrapped in its card; none when the deadline is not open.
pub(super) fn change_date_key(model: &HomeModel, id: &SharedString, color: Option<usize>, full_width: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let feed = model.frame.read(cx).feed().clone();
	let (name, day) = feed.read(cx).data().deadlines.ready()?.open.iter().find(|deadline| deadline.id == *id).map(|deadline| (deadline.name.clone(), deadline.date.clone()))?;
	let key: Key = keys::plain("home", "starter-deadline-date", "Change date", cx);
	let key = if full_width { key.w_full().justify_center() } else { key };
	let (page, id) = (model.page.clone(), id.clone());
	let card = popup::card(
		"home-date",
		key,
		Anchor::TopRight,
		move |control, window, cx| {
			let calendar = page.update(cx, |page, cx| page.date_calendar((&id, &name, color), &day, control, window, cx));
			div().child(Calendar::new(&calendar)).into_any_element()
		},
		window,
		cx,
	);
	Some(card)
}
