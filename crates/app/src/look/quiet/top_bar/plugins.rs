//! The plugins of a lesson or of a space in the top bar: the one plugin's own word, or "Plugins", a
//! menu of them all. Nothing limits how many there are, and in a small window the bar has no room
//! for a word each.

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, App, SharedString, Window};

use super::BarWord;
use crate::kit::bar_tile;
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::popup::OnAction;

pub(in crate::look::quiet) struct BarPlugin {
	pub(in crate::look::quiet) id: SharedString,
	pub(in crate::look::quiet) label: SharedString,
	/// Whether its window is open, or its page the one shown; none for a word that only goes to a page.
	pub(in crate::look::quiet) open: Option<bool>,
	pub(in crate::look::quiet) on_pick: OnAction,
}

/// `kind` starts the names of the controls (`space-plugin`), and a plugin's id ends them, so a word
/// never turns into another plugin's while the page changes.
pub(in crate::look::quiet) fn plugins_word(kind: &'static str, mut plugins: Vec<BarPlugin>, window: &Window, cx: &App) -> Option<BarWord> {
	if plugins.len() > 1 {
		return Some(plugins_menu(kind, plugins, window, cx));
	}
	let BarPlugin { id, label, open, on_pick } = plugins.pop()?;
	let thing = format!("{kind}-{id}");
	Some(BarWord::new(&format!("head:{thing}"), bar_tile::words_width(&label, window, cx), move |_, cx| {
		let on_pick = on_pick.clone();
		let word = bar_tile::words("head", &thing, label.clone(), cx).on_click(move |_, window, cx| on_pick(window, cx));
		match open {
			Some(open) => word.aria_expanded(open).into_any_element(),
			None => word.into_any_element(),
		}
	}))
}

fn plugins_menu(kind: &'static str, plugins: Vec<BarPlugin>, window: &Window, cx: &App) -> BarWord {
	let thing = format!("{kind}s");
	BarWord::new(&format!("head:{thing}"), bar_tile::words_width("Plugins", window, cx), move |window, cx| {
		let items = plugins
			.iter()
			.map(|plugin| MenuItem {
				id: format!("{kind}-{}", plugin.id).into(),
				square: None,
				label: plugin.label.clone(),
				end: (plugin.open == Some(true)).then_some(MenuEnd::Picked),
				danger: false,
				on_pick: plugin.on_pick.clone(),
			})
			.collect();
		menu::hanging(thing.clone(), bar_tile::words("head", &thing, "Plugins", cx), Anchor::TopRight, items, window, cx)
	})
}
