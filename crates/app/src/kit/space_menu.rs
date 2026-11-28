//! A menu of the open spaces under a key: each row is the space's square and name, and a pick
//! closes the menu and hands the space on. Home's box chooses its space with it, and "Add a
//! deadline" asks which space first.

use std::rc::Rc;

use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, px};

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::words::{Role, Words};
use super::ctl;
use crate::look::ActiveLook as _;
use crate::pages::home::SpaceRef;

/// `trigger` opening a menu named `id` of `spaces`; `pick` gets the one picked.
pub(crate) fn space_menu(id: &str, trigger: Key, spaces: &[SpaceRef], pick: impl Fn(SharedString, &mut Window, &mut App) + 'static) -> AnyElement {
	let (spaces, pick, menu) = (spaces.to_vec(), Rc::new(pick), id.to_owned());
	Popover::new(SharedString::from(format!("menu:{id}")))
		.trigger(trigger)
		.w(px(240.))
		.p(px(4.))
		.content(move |_, _, cx| {
			let popover = cx.entity();
			let rows = spaces.iter().map(|space| {
				let tokens = &cx.look().tokens;
				let thing = format!("{menu}-{}", space.id);
				let (popover, pick, id) = (popover.clone(), pick.clone(), space.id.clone());
				let words = h_flex().min_w_0().gap(px(8.)).child(square(space.color_index, cx)).child(Words::new(space.name.clone(), Role::Ui, tokens.text.one).named("menu", &thing).cut());
				Key::new(ctl("menu", &thing), KeyKind::Flat).w_full().h(tokens.size.nav_row).px(px(8.)).child(words).on_click(move |_, window, cx| {
					popover.update(cx, |menu, cx| menu.dismiss(window, cx));
					pick(id.clone(), window, cx);
				})
			});
			v_flex().children(rows)
		})
		.into_any_element()
}
