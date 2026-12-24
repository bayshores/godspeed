//! Menus: the app menu, `+` menu, each space's menu, the lesson's More and open-spaces choosers.
//! Built on `popup`, whose glass draws the window's own background inside it. A row holds its
//! words (12 pt sides, 40 pt tall), a space's color square before them where it names
//! a space, and at most one thing after them. One highlight glides to the row under the
//! pointer or the arrow keys; none is lit when the menu opens, apart from
//! the picked row, which is a lit glass tile with a check. A deeper list in the same box starts with
//! the way back.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Div, ElementId, Entity, EntityId, KeyDownEvent, MouseButton, Pixels, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::glass::scaled;
use super::keys;
use super::marks::{self, square};
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::{self, HostSpec, OnAction, OnKey, PopupControl, PopupPhase, Surface, Trigger};
use super::press::{self, Hold};
use super::scroll_edges::clear_of_fades;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::fill;
use crate::motion::scroll::{self, Glide};

/// What a row shows after its words.
pub(crate) enum MenuEnd {
	/// The key that does the same, on a keycap.
	Key(SharedString),
	/// A quiet word.
	Word(SharedString),
	/// The row is the one picked now: a check, and the lit row's tone from the moment the menu
	/// opens.
	Picked,
	/// A press turns the list into a deeper one: a right chevron.
	Deeper,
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

/// How a menu hangs from its trigger.
enum MenuKind {
	Plain,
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
pub(crate) struct MenuCursor {
	pub(crate) lit: Option<usize>,
	pub(crate) keyed: bool,
	pub(crate) open_gen: u64,
}

impl MenuCursor {
	/// The pointer came over row `index` (`over`) or left it. The row it is over lights; leaving a
	/// row the pointer lit darkens it, unless the list `stays` lit (Search, whose Return always has
	/// a row to open). Says whether the lit row changed.
	pub(crate) fn pointer(&mut self, index: usize, over: bool, stays: bool) -> bool {
		let next = if over { Some(index) } else if self.lit == Some(index) && !self.keyed && !stays { None } else { self.lit };
		if next == self.lit {
			return false;
		}
		self.lit = next;
		self.keyed = false;
		true
	}
}

/// The view of a menu's rows, which scroll where the menu is held short.
#[derive(Clone, Default)]
pub(crate) struct RowsView {
	pub(crate) scroll: ScrollHandle,
	glide: Glide,
	/// The opening it was last put in place for.
	opening: Rc<Cell<u64>>,
}

impl RowsView {
	/// The view of the open menu `id`.
	pub(crate) fn of(id: &str, window: &mut Window, cx: &mut App) -> RowsView {
		window.use_keyed_state(ElementId::Name(format!("menu-view:{id}").into()), cx, |_, _| RowsView::default()).read(cx).clone()
	}

	/// Lights row `next` for the keys and glides to it if it is out of sight; the first shows with the
	/// `above` rows over it, which the keys pass by. Only a key asks for it, so the learner's wheel is
	/// never pulled back.
	pub(crate) fn light(&self, next: usize, above: usize, cursor: &Entity<MenuCursor>, parent: EntityId, window: &mut Window, cx: &mut App) {
		cx.stop_propagation();
		window.prevent_default();
		cursor.update(cx, |cursor, _| {
			cursor.lit = Some(next);
			cursor.keyed = true;
		});
		let at = if next > 0 { next + above } else { 0 };
		if let Some(to) = row_in_sight(at, self.glide.resting(&self.scroll), self.scroll.bounds().size.height, cx) {
			self.glide.to(to);
		}
		cx.notify(parent);
	}

	/// Glides to its first row, as other rows take the place of these.
	pub(crate) fn to_top(&self) {
		self.glide.to(px(0.));
	}

	/// Moves the view in a draw of `look`: a new opening starts with its `picked` row in sight, or at
	/// its top, once its height is known, and a glide goes on its way.
	pub(crate) fn drive(&self, look: &Surface, phase: &PopupPhase, picked: Option<usize>, window: &mut Window, cx: &App) {
		if self.opening.get() != phase.open_gen
			&& let Some(height) = popup::tallest(look, phase, cx)
		{
			self.opening.set(phase.open_gen);
			self.glide.stop();
			scroll::place(&self.scroll, picked.and_then(|at| row_in_sight(at, px(0.), height, cx)).unwrap_or(px(0.)));
		}
		self.glide.drive(&self.scroll, window, cx);
	}
}

/// Where a menu's view `height` tall and scrolled down by `scrolled` goes to show row `at`, or `None`
/// where it already does.
fn row_in_sight(at: usize, scrolled: Pixels, height: Pixels, cx: &App) -> Option<Pixels> {
	let row = cx.look().tokens.menu.row;
	clear_of_fades((row * at as f32, row * (at + 1) as f32), scrolled, height)
}

pub(crate) fn cursor_key(id: &str) -> ElementId {
	ElementId::Name(format!("menu-cursor:{id}").into())
}

/// A menu named `id` floating off `trigger` with `items`.
pub(crate) fn menu<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, move |_| items, MenuKind::Plain, window, cx)
}

/// A menu named `id` floating off `trigger` whose items are built only while the menu is open or
/// playing its close animation, keeping closed rows free of item/closure allocations.
pub(crate) fn menu_lazy<T: Trigger>(
	id: impl Into<SharedString>,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce(&App) -> Vec<MenuItem>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, build_items, MenuKind::Plain, window, cx)
}

/// A menu hanging from a key in a bar, its rows arriving after it, top first.
pub(crate) fn hanging<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, move |_| items, MenuKind::Hanging, window, cx)
}

/// `hanging`, its items built only while the menu shows, as `menu_lazy`.
pub(crate) fn hanging_lazy<T: Trigger>(
	id: impl Into<SharedString>,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce(&App) -> Vec<MenuItem>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	menu_with_lazy(id.into(), trigger, anchor, build_items, MenuKind::Hanging, window, cx)
}

/// What the arrow keys do to the lit row of `count` rows: down from none lights the first, up from
/// none the last, both wrap; Home and End light the ends. None for any other key.
pub(crate) fn walked(lit: Option<usize>, key: &str, count: usize) -> Option<usize> {
	match key {
		"down" => Some(lit.map_or(0, |at| (at + 1) % count)),
		"up" => Some(lit.map_or(count - 1, |at| (at + count - 1) % count)),
		"home" => Some(0),
		"end" => Some(count - 1),
		_ => None,
	}
}

/// The lit row's place among the rows drawn `now`, by its id among those drawn `before`, or none once
/// that row is gone.
fn followed(lit: Option<usize>, before: &[SharedString], now: &[SharedString]) -> Option<usize> {
	let id = before.get(lit?)?;
	now.iter().position(|row| row == id)
}

/// Keeps the lit row of the open menu `id` on the same row, by its id among `rows`: the rows can
/// change while the menu is open, and Return must never act on another row.
pub(crate) fn follow_rows(id: &str, cursor: &Entity<MenuCursor>, rows: Vec<SharedString>, window: &mut Window, cx: &mut App) {
	let drawn = window.use_keyed_state(ElementId::Name(format!("menu-rows:{id}").into()), cx, |_, _| Vec::<SharedString>::new());
	if *drawn.read(cx) != rows {
		let before = drawn.update(cx, |drawn, _| std::mem::replace(drawn, rows.clone()));
		cursor.update(cx, |cursor, _| cursor.lit = followed(cursor.lit, &before, &rows));
	}
}

fn menu_with_lazy<T: Trigger>(
	id: SharedString,
	trigger: T,
	anchor: Anchor,
	build_items: impl FnOnce(&App) -> Vec<MenuItem>,
	kind: MenuKind,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let hang = matches!(kind, MenuKind::Hanging);
	// While closed and at rest, register the popup host so triggers and `popup::open` work, but
	// skip building items, cursor state, and keyboard handlers until the menu actually opens.
	if !popup::is_shown(&id, cx) {
		return popup::host(
			HostSpec { id, anchor, hang, on_release: false, on_open: None, on_key: None, need: None },
			trigger,
			|_, _, _, _| div().into_any_element(),
			window,
			cx,
		);
	}
	let items = build_items(cx);
	let cursor = window.use_keyed_state(cursor_key(&id), cx, |_, _| MenuCursor::default());
	follow_rows(&id, &cursor, items.iter().map(|item| item.id.clone()).collect(), window, cx);
	let view = RowsView::of(&id, window, cx);
	let picked = items.iter().position(|item| matches!(item.end, Some(MenuEnd::Picked)));
	let count = items.len();
	let actions: Vec<OnAction> = items.iter().map(|item| item.on_pick.clone()).collect();
	let parent = window.current_view();
	let on_key: OnKey = Rc::new({
		let (cursor, view) = (cursor.clone(), view.clone());
		move |event: &KeyDownEvent, control, window, cx| {
			if count == 0 || event.keystroke.modifiers.modified() {
				return;
			}
			let key = event.keystroke.key.as_str();
			if let Some(next) = walked(cursor.read(cx).lit, key, count) {
				view.light(next, 0, &cursor, parent, window, cx);
			} else if matches!(key, "enter" | "space") {
				// With no row lit the press does nothing, as on the Tauri menu's body.
				cx.stop_propagation();
				window.prevent_default();
				if let Some(action) = cursor.read(cx).lit.and_then(|at| actions.get(at)) {
					control.close(window, cx);
					action(window, cx);
				}
			}
		}
	});
	let name = format!("menu:{id}");
	popup::host(
		HostSpec { id: id.clone(), anchor, hang, on_release: false, on_open: None, on_key: Some(on_key), need: None },
		trigger,
		move |control, phase, window, cx| {
			if cursor.read(cx).open_gen != phase.open_gen {
				cursor.update(cx, |cursor, _| *cursor = MenuCursor { lit: None, keyed: false, open_gen: phase.open_gen });
			}
			let host = RowHost { cursor: &cursor, control: &control, parent, short: false };
			let rows = render_rows(&name, &host, items, window, cx);
			let look = {
				let m = &cx.look().tokens.menu;
				Surface { fill: m.fill, size: popup::Size::even(m.width, m.padding), most: None, rows: Some((view.scroll.clone(), count)) }
			};
			view.drive(&look, &phase, picked, window, cx);
			popup::surface(&name, look, phase, hang, rows, window, cx)
		},
		window,
		cx,
	)
}

/// Draws `items` as menu rows (`12 px` side padding) behind the shared gliding hover
/// highlight, wired to `host`.
pub(crate) fn render_rows(name: &str, host: &RowHost<'_>, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	rows_of(name, host, (None, true), items, window, cx)
}

/// A list that changes in place: `items` under `back`, the way back out of a deeper list (a left
/// chevron before its words in Medium, walked by the keys as row 0). No press closes the menu; a
/// row's own pick closes it when it acts.
pub(crate) fn render_deeper(name: &str, host: &RowHost<'_>, back: Option<MenuItem>, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	rows_of(name, host, (back, false), items, window, cx)
}

fn rows_of(name: &str, host: &RowHost<'_>, (back, closes): (Option<MenuItem>, bool), items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = host.cursor.read(cx).lit;
	let chooses = items.iter().any(|item| matches!(item.end, Some(MenuEnd::Picked)));
	let rows: Vec<AnyElement> = back
		.into_iter()
		.map(|item| (true, item))
		.chain(items.into_iter().map(|item| (false, item)))
		.enumerate()
		.map(|(index, (back, item))| menu_row(host, (index, back, closes, chooses), item, window, cx))
		.collect();
	let row_hover = cx.look().tokens.menu.row_hover;
	let list = fill::sliding_hover(name, v_flex().w_full().children(rows), lit, row_hover, window, cx);
	div().id(ElementId::Name(format!("a11y:{name}").into())).role(A11yRole::Menu).w_full().child(list).into_any_element()
}

/// A row's box: its height and side room. Search's rows use it too.
pub(crate) fn row_frame(cx: &App) -> Div {
	let menu = &cx.look().tokens.menu;
	div().relative().w_full().h(menu.row).px(menu.side).flex().items_center()
}

/// A row's line of square, words and end.
fn row_line() -> Div {
	h_flex().relative().w_full().items_center().gap(px(10.))
}

pub(crate) struct RowHost<'a> {
	pub(crate) cursor: &'a Entity<MenuCursor>,
	pub(crate) control: &'a PopupControl,
	pub(crate) parent: gpui_kit::EntityId,
	/// Rows lower than a key (`menu.short_row`), which only the model card has.
	pub(crate) short: bool,
}

/// A row at `index`; `back` draws it as the way back; `closes`: a press closes the menu first.
/// `chooses` says that the list shows which of its rows is picked now.
fn menu_row(host: &RowHost<'_>, (index, back, closes, chooses): (usize, bool, bool, bool), item: MenuItem, window: &mut Window, cx: &mut App) -> AnyElement {
	let (cursor, control, parent) = (host.cursor, host.control, host.parent);
	let (word_color, muted) = {
		let tokens = &cx.look().tokens;
		// Red words keep the panel's 4.5 at rest and on the lit row.
		let ink = if item.danger { tokens.error_ink() } else { tokens.bar.ink };
		(ink, tokens.text.two)
	};
	let square = item.square.map(|color_index| square(color_index, cx));
	// The picked row's check and glass fade in when the pick moves to it; the row that loses the pick
	// is plain at once, so a list never shows two picked rows.
	let picked = marks::arrives(ElementId::Name(format!("menu-picked:{}:{}", parent.as_u64(), item.id).into()), matches!(item.end, Some(MenuEnd::Picked)), window, cx);
	let choice = (chooses && !back && matches!(item.end, None | Some(MenuEnd::Picked))).then(|| gpui_kit::Toggled::from(item.end.is_some()));
	let check = (picked > 0.01).then(|| PixelIcon::new(PixelGlyph::Check).color(word_color.opacity(picked)).into_any_element());
	let end = match item.end {
		None | Some(MenuEnd::Picked) => check,
		Some(MenuEnd::Key(key)) => Some(keys::cap(key, word_color, "menu", &format!("{}-key", item.id))),
		Some(MenuEnd::Word(word)) => Some(div().flex_none().child(Words::new(word, Role::Small, muted).named("menu", &format!("{}-end", item.id))).into_any_element()),
		Some(MenuEnd::Deeper) => Some(PixelIcon::new(PixelGlyph::Chevron).color(muted).into_any_element()),
	};
	let back_mark = back.then(|| PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(muted));
	let on_pick = item.on_pick;
	let aria_label = item.label.clone();
	let words = Words::new(item.label, Role::Ui, word_color).named("menu", &item.id).cut();
	let inner = row_line()
		.children(back_mark)
		.children(square)
		.child(div().flex_1().min_w_0().flex().child(if back { words.medium() } else { words }))
		.children(end);
	let (cursor, control) = (cursor.clone(), control.clone());
	let id = ctl("menu", &item.id);
	let hold = Hold::new(&id, window, cx);
	let held = hold.amount(window, cx);
	let press_wash = (held > 0.).then(|| pixel::row_backdrop(gpui_kit::white().opacity(press::white_over_hover(held, cx)), cx.look().tokens.radius.row));
	let height = if host.short { cx.look().tokens.menu.short_row } else { cx.look().tokens.menu.row };
	// A short row says that it is a row in a list, which the layout gate reads.
	let row_mark = host.short.then(|| div().id(keys::ROW_MARK).absolute().test_support());
	let row = row_frame(cx)
		.h(height)
		.id(id)
		.role(if choice.is_some() { A11yRole::MenuItemRadio } else { A11yRole::MenuItem })
		.when_some(choice, |row, choice| row.aria_toggled(choice))
		.aria_label(aria_label)
		.cursor_pointer()
		.when(picked > 0.01, |row| row.child(pixel::picked_row_backdrop(picked, cx)))
		.children(press_wash)
		.children(row_mark)
		.child(scaled(inner, press::scale(held, cx)))
		.on_mouse_down(MouseButton::Left, {
			let control = control.clone();
			move |_, window, cx| {
				control.pressed_on_row(cx);
				window.prevent_default();
			}
		})
		// A press that opened the menu and is let go on this row picks it, as on a Mac.
		.on_mouse_up(MouseButton::Left, {
			let (control, on_pick) = (control.clone(), on_pick.clone());
			move |event, window, cx| {
				if control.released_on_row(event.position, cx) {
					if closes {
						control.close(window, cx);
					}
					on_pick(window, cx);
				}
			}
		})
		.on_click(keys::once(move |window, cx| {
			if closes {
				control.close(window, cx);
			}
			on_pick(window, cx);
		}));
	hold.wire_hover(row, move |over, cx| {
		if cursor.update(cx, |cursor, _| cursor.pointer(index, over, false)) {
			cx.notify(parent);
		}
	})
	.test_support()
	.into_any_element()
}

/// A list's head that takes no press: its square (a space's color) and its name at row size in
/// Medium, in a row's room.
pub(crate) fn head(id: &str, color: Option<usize>, label: SharedString, cx: &App) -> AnyElement {
	let ink = cx.look().tokens.bar.ink;
	let words = Words::new(label, Role::Ui, ink).named("menu", id).cut().medium();
	row_frame(cx).child(row_line().children(color.map(|color_index| square(color_index, cx))).child(div().flex_1().min_w_0().flex().child(words))).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::{MenuCursor, walked};

	#[test]
	fn the_pointer_lights_its_row_and_a_list_that_stays_keeps_it_lit_when_it_leaves() {
		let mut cursor = MenuCursor::default();
		assert!(cursor.pointer(2, true, false) && cursor.lit == Some(2), "the row under the pointer lights");
		assert!(cursor.pointer(2, false, false) && cursor.lit.is_none(), "a menu's row goes dark as the pointer leaves");
		cursor.pointer(2, true, true);
		assert!(!cursor.pointer(2, false, true) && cursor.lit == Some(2), "a list that stays keeps its row lit");
		cursor = MenuCursor { lit: Some(1), keyed: true, open_gen: 0 };
		assert!(!cursor.pointer(1, false, false) && cursor.lit == Some(1), "a row the keys lit stays lit as the pointer leaves");
	}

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
