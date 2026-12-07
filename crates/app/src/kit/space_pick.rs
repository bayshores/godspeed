//! The key that names the space a new session goes in (its color square and name, or "No space"),
//! with a menu of the open spaces under it. Study's composer uses it and always offers "No space".

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, Window, div, px};

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::menu::{self, MenuEnd, MenuItem};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::ctl;
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRef;

const SPACE_MENU_W: f32 = 200.;

/// The picked space as `(name, color index)`, or None for "No space"; `pick` gets the id of the
/// space chosen from the menu, or None for its "No space" row. `page` names the key's test ids
/// (`ctl:<page>:space`).
pub(crate) fn space_pick(
	page: &str,
	chosen: Option<(SharedString, usize)>,
	open: &[SpaceRef],
	pick: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut trigger = Key::new(ctl(page, "space"), KeyKind::Plain).h(tokens.size.key).min_w_0().max_w(px(240.)).px(px(12.)).gap(px(8.));
	let name = match &chosen {
		Some((name, color_index)) => {
			trigger = trigger.child(square(*color_index, cx));
			name.clone()
		}
		None => SharedString::from("No space"),
	};
	let trigger = trigger
		.child(Words::new(name, Role::Key, tokens.text.one).named(page, "space").cut())
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two));
	let id = format!("{page}-space");
	let pick = Rc::new(pick);
	let none_row = {
		let pick = pick.clone();
		MenuItem {
			id: format!("{id}-none").into(),
			square: None,
			label: "No space".into(),
			end: chosen.is_none().then_some(MenuEnd::Picked),
			danger: false,
			on_pick: Rc::new(move |window, cx| pick(None, window, cx)),
		}
	};
	let mut rows = menu::space_items(&id, open, move |space, window, cx| pick(Some(space), window, cx));
	if let Some((picked_name, picked_color)) = &chosen {
		for row in &mut rows {
			if row.label == *picked_name && row.square == Some(*picked_color) {
				row.end = Some(MenuEnd::Picked);
			}
		}
	}
	let items: Vec<MenuItem> = std::iter::once(none_row).chain(rows).collect();
	div().min_w_0().child(menu::menu_sized(SharedString::from(format!("spaces:{id}")), trigger, Anchor::TopLeft, px(SPACE_MENU_W), items, window, cx)).into_any_element()
}
