//! Menus: the app menu, `+` menu, each space's menu, the lesson's More and open-spaces choosers.
//! Built on `popup`, in bar-dark tones on every theme (including Paper light). A row holds its
//! words (12 pt sides, 40 pt tall), a space's color square before them where it names
//! a space, and at most one thing after them. One notched highlight glides to the row under the
//! pointer or the arrow keys; none is lit when the menu opens, apart from
//! the picked row, which keeps the lit tone and a check.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Div, ElementId, KeyDownEvent, MouseButton, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::keys;
use super::marks::square;
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::{self, HostSpec, OnAction, OnKey, PopupControl, PopupPhase, Surface, Trigger};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::fill;
use crate::pages::home::SpaceRef;

/// What a row shows after its words.
pub(crate) enum MenuEnd {
	/// The key that does the same, on a keycap.
	Key(SharedString),
	/// A quiet word.
	Word(SharedString),
	/// The row is the one picked now: a check, and the lit row's tone from the moment the menu
	/// opens.
	Picked,
}

pub(crate) struct MenuItem {
	pub(crate) id: SharedString,
	/// The color square of the space the row names.
	pub(crate) square: Option<usize>,
	pub(crate) label: SharedString,
	pub(crate) end: Option<MenuEnd>,
	pub(crate) danger: bool,
	pub(crate) on_pick: OnAction,
}

/// How a menu hangs and groups its rows.
enum MenuKind {
	Plain,
	/// The rows from this one on are a group under a quiet word.
	Headed(usize, SharedString),
	/// Hanging from a key in a bar.
	Hanging,
}

/// A menu or item name as the part of its id: "Check for Updates…" is `check-for-updates`.
pub(crate) fn slug(name: &str) -> String {
	name.trim_end_matches('…').to_lowercase().replace(' ', "-")
}

/// The lit row, whether the keys lit it (a row the pointer lit goes dark when it leaves), and the
/// popup `open_gen` it belongs to so reopening always starts with no row lit.
#[derive(Default)]
struct MenuCursor {
	lit: Option<usize>,
	keyed: bool,
	open_gen: u64,
}

fn cursor_key(id: &str) -> ElementId {
	ElementId::Name(format!("menu-cursor:{id}").into())
}

/// A menu named `id` floating off `trigger` with `items`.
pub(crate) fn menu<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, move || items, MenuKind::Plain, window, cx)
}

/// A menu named `id` floating off `trigger` whose items are built only while the menu is open or
/// playing its close animation, keeping closed rows free of item/closure allocations.
pub(crate) fn menu_lazy<T: Trigger>(
	id: impl Into<SharedString>,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce() -> Vec<MenuItem>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, build_items, MenuKind::Plain, window, cx)
}

/// A menu like `menu_lazy` whose rows from `heading.0` on are a group under the quiet word
/// `heading.1`, which is not a row: the keys and the highlight pass over it.
pub(crate) fn menu_headed_lazy<T: Trigger>(
	id: impl Into<SharedString>,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce() -> Vec<MenuItem>,
	heading: (usize, SharedString),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, build_items, MenuKind::Headed(heading.0, heading.1), window, cx)
}

/// A menu hanging from a key in a bar, its rows arriving after it, top first.
pub(crate) fn hanging<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, move || items, MenuKind::Hanging, window, cx)
}

/// What the arrow keys do to the lit row of `count` rows: down from none lights the first, up from
/// none the last, both wrap; Home and End light the ends. None for any other key.
fn walked(lit: Option<usize>, key: &str, count: usize) -> Option<usize> {
	match key {
		"down" => Some(lit.map_or(0, |at| (at + 1) % count)),
		"up" => Some(lit.map_or(count - 1, |at| (at + count - 1) % count)),
		"home" => Some(0),
		"end" => Some(count - 1),
		_ => None,
	}
}

fn menu_with_lazy<T: Trigger>(
	id: SharedString,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce() -> Vec<MenuItem>,
	kind: MenuKind,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let hang = matches!(kind, MenuKind::Hanging);
	// While closed and at rest, register the popup host so triggers and `popup::open` work, but
	// skip building items, cursor state, and keyboard handlers until the menu actually opens.
	if !popup::is_shown(&id, cx) {
		return popup::host(
			HostSpec { id, anchor, hang, on_open: None, on_key: None },
			trigger,
			|_, _, _, _| div().into_any_element(),
			window,
			cx,
		);
	}
	let items = build_items();
	let cursor = window.use_keyed_state(cursor_key(&id), cx, |_, _| MenuCursor::default());
	let count = items.len();
	let actions: Vec<OnAction> = items.iter().map(|item| item.on_pick.clone()).collect();
	let parent = window.current_view();
	let on_key: OnKey = Rc::new({
		let cursor = cursor.clone();
		move |event: &KeyDownEvent, control, window, cx| {
			if count == 0 || event.keystroke.modifiers.modified() {
				return;
			}
			let key = event.keystroke.key.as_str();
			if let Some(next) = walked(cursor.read(cx).lit, key, count) {
				cx.stop_propagation();
				window.prevent_default();
				cursor.update(cx, |cursor, _| {
					cursor.lit = Some(next);
					cursor.keyed = true;
				});
				cx.notify(parent);
			} else if matches!(key, "enter" | "space") {
				// With no row lit the press does nothing, as on the Tauri menu's body.
				cx.stop_propagation();
				window.prevent_default();
				if let Some(at) = cursor.read(cx).lit {
					control.close(window, cx);
					actions[at](window, cx);
				}
			}
		}
	});
	let name = format!("menu:{id}");
	popup::host(
		HostSpec { id: id.clone(), anchor, hang, on_open: None, on_key: Some(on_key) },
		trigger,
		move |control, phase, window, cx| {
			if cursor.read(cx).open_gen != phase.open_gen {
				cursor.update(cx, |cursor, _| *cursor = MenuCursor { lit: None, keyed: false, open_gen: phase.open_gen });
			}
			let lit = cursor.read(cx).lit;
			let host = RowHost { cursor: &cursor, control: &control, parent, stagger: hang.then_some(phase) };
			let mut rows: Vec<AnyElement> = items.into_iter().enumerate().map(|(index, item)| menu_row(&host, index, item, window, cx)).collect();
			let lit = add_heading(&mut rows, &kind, lit, &id, cx);
			let (look, row_hover) = {
				let m = &cx.look().tokens.menu;
				(Surface { fill: m.fill, rim: m.rim, size: popup::Size::even(m.width, m.padding) }, m.row_hover)
			};
			let rows = fill::sliding_hover(&name, v_flex().w_full().children(rows), lit, row_hover, window, cx);
			popup::surface(&name, look, hang.then_some(phase), rows, window, cx)
		},
		window,
		cx,
	)
}

/// Puts the heading before its row, if the menu has one, and gives the lit row's place in the
/// list, where the highlight finds a row and the heading takes one place.
fn add_heading(rows: &mut Vec<AnyElement>, kind: &MenuKind, lit: Option<usize>, menu: &str, cx: &App) -> Option<usize> {
	match kind {
		MenuKind::Headed(at, word) if *at < rows.len() => {
			rows.insert(*at, menu_heading(menu, word.clone(), cx));
			lit.map(|lit| lit + usize::from(lit >= *at))
		}
		_ => lit,
	}
}

/// A group's word in a row's frame, in the menu's quiet ink, so it lines up with the rows' words.
fn menu_heading(menu: &str, word: SharedString, cx: &App) -> AnyElement {
	let muted = cx.look().tokens.bar.muted;
	row_frame(cx).child(row_line().child(Words::new(word, Role::Ui, muted).named("menu", &format!("{menu}-heading")))).into_any_element()
}

/// A row's box: its height and side room.
fn row_frame(cx: &App) -> Div {
	let menu = &cx.look().tokens.menu;
	div().relative().w_full().h(menu.row).px(menu.side).flex().items_center()
}

/// A row's line of square, words and end.
fn row_line() -> Div {
	h_flex().relative().w_full().items_center().gap(px(10.))
}

struct RowHost<'a> {
	cursor: &'a gpui_kit::Entity<MenuCursor>,
	control: &'a PopupControl,
	parent: gpui_kit::EntityId,
	stagger: Option<PopupPhase>,
}

fn menu_row(host: &RowHost<'_>, index: usize, item: MenuItem, window: &mut Window, cx: &mut App) -> AnyElement {
	let (stagger, cursor, control, parent) = (host.stagger, host.cursor, host.control, host.parent);
	let (word_color, muted, row_hover) = {
		let tokens = &cx.look().tokens;
		let ink = if item.danger { tokens.bar.wrong } else { tokens.bar.ink };
		(ink, tokens.bar.muted, tokens.menu.row_hover)
	};
	let square = item.square.map(|color_index| square(color_index, cx));
	let picked = matches!(item.end, Some(MenuEnd::Picked));
	let end = item.end.map(|end| match end {
		MenuEnd::Key(key) => keys::cap(key, word_color, "menu", &format!("{}-key", item.id)),
		MenuEnd::Word(word) => div().flex_none().child(Words::new(word, Role::Small, muted).named("menu", &format!("{}-end", item.id))).into_any_element(),
		MenuEnd::Picked => PixelIcon::new(PixelGlyph::Check).color(word_color).into_any_element(),
	});
	let on_pick = item.on_pick;
	let (row_opacity, row_dy) = match stagger {
		Some(phase) => {
			let (op, slide) = phase.row_motion(index, window, cx);
			(op, px(-6. * (1. - slide)))
		}
		None => (1., px(0.)),
	};
	let inner = row_line()
		.top(row_dy)
		.opacity(row_opacity)
		.children(square)
		.child(div().flex_1().min_w_0().flex().child(Words::new(item.label, Role::Ui, word_color).named("menu", &item.id).cut()))
		.children(end);
	let (cursor, control) = (cursor.clone(), control.clone());
	row_frame(cx)
		.id(ctl("menu", &item.id))
		.cursor_pointer()
		.when(picked, |row| row.child(pixel::notched_backdrop(row_hover, None)))
		.child(inner)
		.on_hover(move |over, _, cx| {
			let now = cursor.read(cx);
			let next = if *over { Some(index) } else if now.lit == Some(index) && !now.keyed { None } else { now.lit };
			if next != now.lit {
				cursor.update(cx, |cursor, _| {
					cursor.lit = next;
					cursor.keyed = false;
				});
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_click(move |_, window, cx| {
			control.close(window, cx);
			on_pick(window, cx);
		})
		.test_support()
		.into_any_element()
}

/// A menu of the open spaces floating off `trigger`.
pub(crate) fn spaces<T: Trigger>(id: &str, trigger: T, spaces: &[SpaceRef], pick: impl Fn(SharedString, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let items = space_items(id, spaces, pick);
	menu(SharedString::from(format!("spaces:{id}")), trigger, Anchor::TopLeft, items, window, cx)
}

/// One row per space, each with its color square, handing `pick` the space's id.
pub(crate) fn space_items(id: &str, spaces: &[SpaceRef], pick: impl Fn(SharedString, &mut Window, &mut App) + 'static) -> Vec<MenuItem> {
	let pick = Rc::new(pick);
	spaces
		.iter()
		.map(|space| {
			let (pick, space_id) = (pick.clone(), space.id.clone());
			MenuItem {
				id: format!("{id}-{}", space.id).into(),
				square: Some(space.color_index),
				label: space.name.clone(),
				end: None,
				danger: false,
				on_pick: Rc::new(move |window, cx| pick(space_id.clone(), window, cx)),
			}
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::walked;

	#[test]
	fn the_arrow_keys_walk_the_rows_as_the_tauri_menu_does() {
		assert_eq!(walked(None, "down", 3), Some(0), "down from none lights the first row");
		assert_eq!(walked(None, "up", 3), Some(2), "up from none lights the last row");
		assert_eq!(walked(Some(2), "down", 3), Some(0), "down wraps");
		assert_eq!(walked(Some(0), "up", 3), Some(2), "up wraps");
		assert_eq!(walked(Some(1), "home", 3), Some(0));
		assert_eq!(walked(Some(1), "end", 3), Some(2));
		assert_eq!(walked(Some(1), "left", 3), None, "other keys leave the rows alone");
	}
}
