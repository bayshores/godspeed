//! The key Home offers to add a deadline directly in the right column.

use gpui_kit::{AnyElement, App, IntoElement as _, Window};

use super::keys::Key;
use super::menu;
use crate::pages::home::HomeModel;

/// `key` opening the Add a deadline dialog directly: with one open space immediately; with
/// several, a menu of open spaces first.
pub(crate) fn to_deadlines(model: &HomeModel, key: Key, window: &mut Window, cx: &mut App) -> AnyElement {
	match model.open.as_slice() {
		[only] => {
			let frame = model.frame.clone();
			let id = only.id.clone();
			key.on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.open_add_deadline(id.clone(), None, window, cx)))
				.into_any_element()
		}
		open => {
			let frame = model.frame.clone();
			menu::spaces("add-deadline", key, open, move |id, window, cx| frame.update(cx, |frame, cx| frame.open_add_deadline(id, None, window, cx)), window, cx)
		}
	}
}
