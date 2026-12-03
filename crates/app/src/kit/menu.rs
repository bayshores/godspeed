//! Menus: the app menu, `+` menu, each space's More menu, and open-spaces choosers. Built on
//! `popup`, using bar-dark tones on every theme (including Paper light), one notched highlight that
//! glides to the row under the pointer or the keys, and top-bar hanging menus with concave stepped
//! nooks, 220 ms top-down clip reveal (110 ms exit), and staggered child rows.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{ElementExt as _, Selectable};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Div, ElementId, KeyDownEvent, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::marks::square;
use super::pixel::{self, NOOK_SIZE, NookKind, SHEET_STEP};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::{self, HostSpec, OnAction, OnKey, PopupControl, PopupPhase};
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::{Travel, fill};
use crate::pages::home::SpaceRef;

#[derive(Clone, Copy)]
pub(crate) enum MenuLead {
	Icon(IconName),
	Pixel(PixelGlyph),
	Square(usize),
	Blank,
}

pub(crate) struct MenuItem {
	pub(crate) id: SharedString,
	pub(crate) lead: MenuLead,
	pub(crate) label: SharedString,
	pub(crate) hint: Option<SharedString>,
	pub(crate) tip: Option<SharedString>,
	pub(crate) danger: bool,
	pub(crate) on_pick: OnAction,
}

/// A menu or item name as the part of its id: "Check for Updates…" is `check-for-updates`.
pub(crate) fn slug(name: &str) -> String {
	name.trim_end_matches('…').to_lowercase().replace(' ', "-")
}

/// How a menu hangs and groups its items.
#[derive(Clone)]
enum MenuKind {
	Plain,
	/// The items from this one on are a group under a quiet word.
	Headed(usize, SharedString),
	/// Flush under the top bar.
	Hanging,
}

struct MenuCursor {
	picked: usize,
}

fn cursor_key(id: &str) -> ElementId {
	ElementId::Name(format!("menu-cursor:{id}").into())
}

/// An anchored floating menu named `id` hanging from `trigger` with `items`.
pub(crate) fn menu<T>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
	menu_with(id, trigger, anchor, items, MenuKind::Plain, window, cx)
}

/// A menu like `menu` whose items from the one at `heading.0` on are a group under the quiet word
/// `heading.1`, which is not an item: the keys and the highlight pass over it.
pub(crate) fn menu_headed<T>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, heading: (usize, SharedString), window: &mut Window, cx: &mut App) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
	menu_with(id, trigger, anchor, items, MenuKind::Headed(heading.0, heading.1), window, cx)
}

/// A top-bar hanging menu flush under the bar with concave side nooks, 220 ms grow-down clip
/// reveal (110 ms exit), and staggered child rows.
pub(crate) fn hanging<T>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
	menu_with(id, trigger, anchor, items, MenuKind::Hanging, window, cx)
}

fn menu_with<T>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, items: Vec<MenuItem>, kind: MenuKind, window: &mut Window, cx: &mut App) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
	let hang = matches!(kind, MenuKind::Hanging);
	let id = id.into();
	let cursor = window.use_keyed_state(cursor_key(&id), cx, |_, _| MenuCursor { picked: 0 });
	let full_h = window.use_keyed_state(ElementId::Name(format!("menu-h:{id}").into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let count = items.len();
	let actions: Vec<OnAction> = items.iter().map(|item| item.on_pick.clone()).collect();
	let parent = window.current_view();
	let on_open: OnAction = Rc::new({
		let cursor = cursor.clone();
		move |_, cx| cursor.update(cx, |cursor, _| cursor.picked = 0)
	});
	let on_key: OnKey = Rc::new({
		let cursor = cursor.clone();
		move |event: &KeyDownEvent, control, window, cx| {
			if count == 0 || event.keystroke.modifiers.modified() {
				return;
			}
			match event.keystroke.key.as_str() {
				"down" => {
					cx.stop_propagation();
					window.prevent_default();
					cursor.update(cx, |cursor, _| cursor.picked = (cursor.picked + 1) % count);
					cx.notify(parent);
				}
				"up" => {
					cx.stop_propagation();
					window.prevent_default();
					cursor.update(cx, |cursor, _| cursor.picked = (cursor.picked + count - 1) % count);
					cx.notify(parent);
				}
				"enter" | "space" => {
					cx.stop_propagation();
					window.prevent_default();
					let at = cursor.read(cx).picked.min(count - 1);
					control.close(window, cx);
					actions[at](window, cx);
				}
				_ => {}
			}
		}
	});
	let reg_id = ElementId::Name(format!("reg:menu:{id}").into());
	let menu_ns = id.clone();
	popup::host(
		HostSpec { id, anchor, hang, on_open: Some(on_open), on_key: Some(on_key) },
		trigger,
		move |control, phase, window, cx| {
			let picked = cursor.read(cx).picked.min(count.saturating_sub(1));
			let host = RowHost { cursor: &cursor, control: &control, parent, stagger: hang.then_some(phase) };
			let mut rows: Vec<AnyElement> = items
				.into_iter()
				.enumerate()
				.map(|(index, item)| menu_row(&host, index, item, window, cx))
				.collect();
			let picked_row = add_heading(&mut rows, &kind, picked, &menu_ns, cx);
			let row_hover = cx.look().tokens.menu.row_hover;
			let rows = fill::sliding_hover(&format!("menu:{menu_ns}"), v_flex().w_full().children(rows), Some(picked_row), row_hover, window, cx);
			let (fill, rim_color, padding, width, enter_mv, leave_mv) = {
				let look = cx.look();
				let m = &look.tokens.menu;
				let max_w = (window.viewport_size().width - px(16.)).max(px(140.));
				(m.fill, m.rim, m.padding, m.width.min(max_w), look.moves.dialog.enter, look.moves.pop.leave)
			};
			let corners = if hang { [0., 0., SHEET_STEP, SHEET_STEP] } else { [SHEET_STEP; 4] };
			let rim = (!hang && rim_color != fill).then_some(rim_color);
			let (reveal, nook_share) = if hang {
				hang_progress(phase, enter_mv, leave_mv, window, cx)
			} else {
				(1., 1.)
			};
			let measured = full_h.get();
			let measure_slot = full_h.clone();
			let body = v_flex()
				.relative()
				.w(width)
				.p(padding)
				.child(pixel::stepped_popup_backdrop(fill, rim, corners))
				.child(rows)
				.on_prepaint(move |bounds, _, _| {
					measure_slot.set(Some(bounds.size.height));
				});
			if !hang {
				return body.id(reg_id).test_support().into_any_element();
			}
			let clipped = if reveal < 0.999 {
				let h = measured.unwrap_or(px(count as f32 * 34. + 12.)) * reveal;
				div().id(reg_id).w(width).h(h).overflow_hidden().child(body).test_support()
			} else {
				div().id(reg_id).w(width).child(body).test_support()
			};
			let nook_h = px(NOOK_SIZE * nook_share);
			let left_nook = (nook_share > 0.01).then(|| div().absolute().top_0().left(px(-NOOK_SIZE)).h(nook_h).overflow_hidden().child(pixel::nook(NookKind::TopRight, fill)));
			let right_nook = (nook_share > 0.01).then(|| div().absolute().top_0().right(px(-NOOK_SIZE)).h(nook_h).overflow_hidden().child(pixel::nook(NookKind::TopLeft, fill)));
			div().relative().children(left_nook).children(right_nook).child(clipped).into_any_element()
		},
		window,
		cx,
	)
}

fn hang_progress(phase: PopupPhase, enter_mv: crate::look::moves::Move, leave_mv: crate::look::moves::Move, window: &mut Window, cx: &App) -> (f32, f32) {
	if !phase.open {
		let left = phase.closing.map_or(1., |m| m.at(leave_mv, Duration::ZERO, Travel::Place, window, cx));
		let nook = phase.closing.map_or(1., |m| m.at(leave_mv, Duration::ZERO, Travel::Tone, window, cx));
		return (1. - left, 1. - nook);
	}
	let Some(opened) = phase.opened else { return (1., 1.) };
	let reveal = opened.at(enter_mv, Duration::ZERO, Travel::Place, window, cx);
	let nook = opened.at(cx.look().moves.hover.enter, Duration::ZERO, Travel::Place, window, cx);
	(reveal, nook)
}

/// Puts the heading before its item, if it has one, and gives the picked item's place in the list,
/// where the highlight finds a row and the heading takes one place.
fn add_heading(rows: &mut Vec<AnyElement>, kind: &MenuKind, picked: usize, menu: &str, cx: &App) -> usize {
	match kind {
		MenuKind::Headed(at, word) if *at < rows.len() => {
			rows.insert(*at, menu_heading(menu, word.clone(), cx));
			picked + usize::from(picked >= *at)
		}
		_ => picked,
	}
}

/// A group's word, in a row's frame behind a blank lead, so it lines up with the rows' words.
fn menu_heading(menu: &str, word: SharedString, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = Words::new(word, Role::Key, tokens.bar.muted).named("menu", &format!("{menu}-heading"));
	row_frame(tokens.menu.row).child(row_line().child(blank_lead()).child(words)).into_any_element()
}

/// A row's box: its height and side room.
fn row_frame(height: Pixels) -> Div {
	div().relative().w_full().h(height).px(px(10.)).flex().items_center()
}

/// A row's line of lead, words and hint.
fn row_line() -> Div {
	h_flex().relative().w_full().items_center().gap(px(8.))
}

fn blank_lead() -> Div {
	div().size(px(15.)).flex_none()
}

struct RowHost<'a> {
	cursor: &'a gpui_kit::Entity<MenuCursor>,
	control: &'a PopupControl,
	parent: gpui_kit::EntityId,
	stagger: Option<PopupPhase>,
}

fn menu_row(host: &RowHost<'_>, index: usize, item: MenuItem, window: &mut Window, cx: &mut App) -> AnyElement {
	let (stagger, cursor, control, parent) = (host.stagger, host.cursor, host.control, host.parent);
	let (row_h, word_color, icon_color, muted) = {
		let tokens = &cx.look().tokens;
		let wc = if item.danger { tokens.bar.wrong } else { tokens.bar.ink };
		let ic = if item.danger { tokens.bar.wrong } else { tokens.bar.muted };
		(tokens.menu.row, wc, ic, tokens.bar.muted)
	};
	let lead = match item.lead {
		MenuLead::Icon(icon) => Icon::new(icon).size(px(15.)).flex_none().text_color(icon_color).into_any_element(),
		MenuLead::Pixel(glyph) => div().size(px(15.)).flex_none().flex().items_center().justify_center().child(PixelIcon::new(glyph).color(icon_color)).into_any_element(),
		MenuLead::Square(color_index) => square(color_index, cx).into_any_element(),
		MenuLead::Blank => blank_lead().into_any_element(),
	};
	let hint = item.hint.map(|hint| div().flex_none().child(Words::new(hint, Role::Small, muted).named("menu", &format!("{}-key", item.id))));
	let cursor = cursor.clone();
	let control = control.clone();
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
		.child(lead)
		.child(div().flex_1().min_w_0().flex().child(Words::new(item.label, Role::Key, word_color).named("menu", &item.id).cut()))
		.children(hint);
	let mut row = row_frame(row_h)
		.id(ctl("menu", &item.id))
		.cursor_pointer()
		.child(inner)
		.on_hover(move |over, _, cx| {
			if *over && cursor.read(cx).picked != index {
				cursor.update(cx, |cursor, _| cursor.picked = index);
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_click(move |_, window, cx| {
			control.close(window, cx);
			on_pick(window, cx);
		});
	if let Some(tip) = item.tip {
		row = row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
	}
	row.test_support().into_any_element()
}

/// A menu of the open spaces hanging from `trigger`.
pub(crate) fn spaces<T>(
	id: &str,
	trigger: T,
	spaces: &[SpaceRef],
	pick: impl Fn(SharedString, &mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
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
				lead: MenuLead::Square(space.color_index),
				label: space.name.clone(),
				hint: None,
				tip: None,
				danger: false,
				on_pick: Rc::new(move |window, cx| pick(space_id.clone(), window, cx)),
			}
		})
		.collect()
}
