//! The menu row above the top bar (Windows and Linux, after a lone Alt): the app's menus from
//! `os::menus`, each a bar word opening the app's own hanging menu with the item's key beside it.
//! A pick runs the item's action, as the system's menu bar would, and hides the row.

use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, Selectable as _};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Menu, TestSupportExt as _, Window, px};

use crate::frame::Frame;
use crate::frame::window::drags;
use crate::kit::keys::{Key, KeyKind, binding_hint};
use crate::kit::menu::{self, MenuEnd, MenuItem, slug};
use crate::kit::popup::{self, Bar};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::os::menus::build_menus;

/// A word's height in the menu row, growing with the capped bar scale while leaving 2 px top and
/// bottom for its focus ring.
fn menu_word_h(cx: &App) -> gpui_kit::Pixels {
	(cx.look().tokens.bar_type.ui.line + px(4.)).max(px(28.))
}

/// The menu row while it shows.
pub(super) fn menu_row(parts: &FrameParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !parts.menu_row {
		return None;
	}
	let row_h = menu_word_h(cx) + px(4.);
	let words: Vec<AnyElement> = build_menus().into_iter().map(|menu| menu_word(menu, &parts.frame, window, cx)).collect();
	let span = popup::bar_span(Bar::MenuRow, window, cx);
	Some(
		drags(h_flex())
			.id(reg(Bar::MenuRow.name()))
			.w_full()
			.h(row_h)
			.flex_none()
			.items_center()
			.bg(cx.look().tokens.surface.bar)
			.children(words)
			.on_prepaint(move |bounds, _, _| span.set(Some((bounds.top(), bounds.bottom()))))
			.test_support()
			.into_any_element(),
	)
}

fn menu_word(menu: Menu, frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = slug(&menu.name);
	let id = format!("menu-row-{thing}");
	let open = popup::is_shown(&id, cx);
	let bar = cx.look().tokens.bar;
	let mut trigger = Key::new(ctl("menu-row", &thing), KeyKind::Bar)
		.h(menu_word_h(cx))
		.px(px(10.))
		.corner(px(0.))
		.selected(open)
		.child(Words::new(menu.name.clone(), Role::Ui, bar.ink).fixed().named("menu-row", &thing));
	if open {
		trigger = trigger.fill(bar.active);
	}
	let items = menu
		.items
		.into_iter()
		.filter_map(|item| match item {
			gpui_kit::MenuItem::Action { name, action, .. } => Some(MenuItem {
				id: slug(&name).into(),
				square: None,
				end: window.highest_precedence_binding_for_action(action.as_ref()).as_ref().and_then(binding_hint).map(MenuEnd::Key),
				label: name,
				danger: false,
				on_pick: Rc::new({
					let frame = frame.clone();
					move |window, cx| {
						frame.update(cx, |frame, cx| frame.hide_menu_row(cx));
						window.dispatch_action(action.boxed_clone(), cx);
					}
				}),
			}),
			// The app's menus draw no lines between items, and these menus hold no submenus.
			_ => None,
		})
		.collect();
	menu::hanging(id, trigger, Anchor::TopLeft, items, window, cx)
}
