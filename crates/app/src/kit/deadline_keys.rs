//! The key Home offers to add a deadline: in the Deadlines card head when deadlines exist, or
//! quietly in Your spaces' head when none exist yet.

use gpui_kit::{AnyElement, App, IntoElement as _, Window};

use super::keys::{self, Key};
use super::menu;
use crate::frame::go_to;
use crate::pages::home::HomeModel;
use crate::pages::{Place, SpacePage};

/// `key` leading to a space's deadlines: with one open space its Deadlines page; with several, a
/// menu of them first.
pub(crate) fn to_deadlines(model: &HomeModel, key: Key, window: &mut Window, cx: &mut App) -> AnyElement {
	let deadlines = |id| Place::Space { id, page: SpacePage::Deadlines };
	match model.open.as_slice() {
		[only] => key.on_click(go_to(&model.frame, deadlines(only.id.clone()), window)).into_any_element(),
		open => {
			let frame = model.frame.clone();
			menu::spaces("add-deadline", key, open, move |id, _, cx| frame.update(cx, |frame, cx| frame.go(deadlines(id), cx)), window, cx)
		}
	}
}

/// Quiet add-deadline key with a plus icon, leading to the space's Deadlines page.
pub(crate) fn add_deadline(model: &HomeModel, label: &'static str, window: &mut Window, cx: &mut App) -> AnyElement {
	let key = keys::quiet_plus("home", "add-deadline", label, cx).tip("Add a deadline");
	to_deadlines(model, key, window, cx)
}
