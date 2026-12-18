//! "N more", the tile the top bar's tabs fold into when they do not fit: its words, its width and
//! its menu of the folded spaces.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, Window};

use super::tabs::Tab;
use crate::derive::time_left::NearestDays;
use crate::frame::Frame;
use crate::kit::bar_tile;
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::pages::{Place, SpacePage};

pub(super) fn more_words(count: usize) -> String {
	format!("{count} more")
}

pub(super) fn more_width(count: usize, window: &Window, cx: &App) -> f32 {
	bar_tile::words_width(&more_words(count), window, cx)
}

/// "N more": a menu of the folded tabs, each a space's name with its days left at the quiet tone.
/// Picking one opens it.
pub(super) fn more_tile(frame: &Entity<Frame>, hidden: &[&Tab], space_days: &HashMap<SharedString, NearestDays>, window: &mut Window, cx: &mut App) -> AnyElement {
	let words = more_words(hidden.len());
	let trigger = bar_tile::words("nav", "more-spaces", words.clone(), cx).aria_label(words);
	let items = hidden
		.iter()
		.map(|tab| {
			let frame = frame.clone();
			let place = Place::Space { id: tab.space.id.clone(), page: SpacePage::Progress };
			MenuItem {
				id: SharedString::from(format!("open-{}", tab.key.replace(':', "-"))),
				square: Some(tab.space.color_index),
				label: tab.name(),
				end: space_days.get(&tab.space.id).map(|days| MenuEnd::Word(days.words.clone())),
				danger: false,
				on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx))),
			}
		})
		.collect();
	menu::hanging("more-spaces-menu", trigger, Anchor::TopLeft, items, window, cx)
}
