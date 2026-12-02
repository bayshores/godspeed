//! The key that names the space a new thing goes in (its color square and name, or "No space"),
//! with a menu of the open spaces under it. Home's study box, the Study page and the Ask page use it;
//! only Ask's menu offers "No space", since a lesson always sits in a space and a chat need not.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, Window, div, px};

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::menu::{self, MenuItem, MenuLead};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::ctl;
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRef;

/// The picked space as `(name, color index)`, or None for "No space"; `pick` gets the id of the
/// space chosen from the menu, or None for its "No space" row, which shows when `no_space` is set.
/// `page` names the key's test ids (`ctl:<page>:space`).
pub(crate) fn space_pick(
	page: &str,
	chosen: Option<(SharedString, usize)>,
	open: &[SpaceRef],
	no_space: bool,
	pick: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut trigger = Key::new(ctl(page, "space"), KeyKind::Flat).h(tokens.size.key).min_w_0().max_w(px(200.)).px(px(8.)).gap(px(8.));
	let name = match chosen {
		Some((name, color_index)) => {
			trigger = trigger.child(square(color_index, cx));
			name
		}
		None => SharedString::from("No space"),
	};
	let trigger = trigger
		.child(Words::new(name, Role::Key, tokens.text.two).named(page, "space").cut())
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.three));
	let id = format!("{page}-space");
	let pick = Rc::new(pick);
	let none_row = no_space.then(|| {
		let pick = pick.clone();
		MenuItem {
			id: format!("{id}-none").into(),
			lead: MenuLead::Blank,
			label: "No space".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| pick(None, window, cx)),
		}
	});
	let rows = menu::space_items(&id, open, move |space, window, cx| pick(Some(space), window, cx));
	let items: Vec<MenuItem> = none_row.into_iter().chain(rows).collect();
	div().min_w_0().child(menu::menu(SharedString::from(format!("spaces:{id}")), trigger, Anchor::TopLeft, items, window, cx)).into_any_element()
}
