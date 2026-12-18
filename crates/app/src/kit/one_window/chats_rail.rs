//! The Find well and the `Chats` list of a space's sidebar, and the symbol each of its rows starts
//! with.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::{KeyCallback, PAGE, SpaceRows};
use crate::derive::one_window::LeftChatRow;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::changing::{Named, changing_box, changing_unless_same, newest};
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::words::Layer;
use crate::pages::EarlierState;
use crate::kit::rise_in::rise_list;

/// Inputs for the `Chats` list of a space's sidebar (`Chats` header with its + key, the chats found
/// and the `Show all N` row).
pub(crate) struct ChatsRailSpec<'a> {
	/// The rows of the space shown, last, and of those it replaces while they leave.
	pub(crate) rows: &'a [Layer<SpaceRows<'a>>],
	/// Whether the sidebar's Find field holds words, which the chats are found by.
	pub(crate) finding: bool,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
}

/// Renders the `Chats` list: header with its + key, recent chats with a `220 ms` sliding
/// `surface.raised` active pill, and `Show all N`. On a tab switch the header holds still and the
/// rows slide with the page's words, in a box as tall as them (`changing_box`).
pub(crate) fn chats_section(spec: ChatsRailSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let on_new = spec.on_new_chat.clone();
	let new_btn = head_plus("new-chat", "New chat", cx).on_click(move |_, window, cx| on_new(window, cx));
	let header = h_flex()
		.w_full()
		.flex_none()
		.py(px(HEAD_ROOM))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.pl(px(ROW_SIDE))
		.child(Words::new("Chats", Role::Body, tokens.text.one).named(PAGE, "chats-head"))
		.child(new_btn);
	// Each keystroke of Find shows the space's chats at once, and none of the space left.
	let layers = if spec.finding { newest(spec.rows) } else { spec.rows };
	// Two spaces with no chats say so in the same words, which hold still.
	let rows = changing_unless_same(PAGE, layers, |one, other| one.chats.is_empty() && other.chats.is_empty(), |rows, named| Some(chats_list(&spec, rows, named, window, cx)));
	let rows = if spec.finding { rows.into_any_element() } else { changing_box(PAGE, "chats-list", layers, rows, window, cx) };
	v_flex().id(reg(&format!("{PAGE}:chats"))).w_full().flex_none().gap(px(UNDER_HEAD)).child(header).child(rows).test_support().into_any_element()
}

/// One space's chats under the head, and its `Show all N` row, taking no press while they leave.
fn chats_list(spec: &ChatsRailSpec<'_>, rows: &SpaceRows<'_>, named: &Named, window: &mut Window, cx: &mut App) -> AnyElement {
	let (page, leaving) = (named.page.as_str(), !named.live);
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[rows.space_color % tokens.spaces.len()].spot;
	let filtering = spec.finding;
	// With no chat open, none is quieter than another.
	let rest_ink = if rows.active_chat_id.is_some() { tokens.text.two } else { tokens.text.one };
	let active_idx = rows.active_chat_id.and_then(|active_id| rows.chats.iter().position(|row| &row.id == active_id));
	let body: AnyElement = if rows.chats.is_empty() {
		let (tag, words) = if filtering { ("empty-chats-filter", "No matching chats.") } else { ("empty-chats", "No chats yet.") };
		div().w_full().px(px(ROW_SIDE)).py(px(8.)).child(Words::new(words, Role::Ui, tokens.text.three).named(page, tag)).into_any_element()
	} else {
		let listed: Vec<AnyElement> = rows.chats.iter().enumerate().map(|(idx, row)| chat_row(page, row, active_idx == Some(idx), rest_ink, spot, &spec.on_open_chat, cx).leaving(leaving).into_any_element()).collect();
		let displayed = if !filtering && rows.chats_expanded && rows.chats_expanded_at.is_some() { rise_list(rows.chats_expanded_at, listed, window, cx) } else { listed };
		let list = v_flex().w_full().gap(px(ROW_GAP)).children(displayed);
		sliding(&format!("{page}-chats"), list, active_idx, tokens.surface.raised, tokens.radius.row, window, cx)
	};
	let show_toggle = !filtering && (rows.total_chats > rows.chats.len() || rows.chats_expanded);
	let toggle_row = show_toggle.then(|| all_chats_row(page, (rows.total_chats, rows.chats_expanded), spec.on_toggle_all_chats.clone(), cx).leaving(leaving));
	v_flex().w_full().gap(px(UNDER_HEAD)).child(body).children(toggle_row).into_any_element()
}

/// Shows all of a page's chats, or fewer, from any of its chat lists. `earlier` finds the page's
/// `EarlierState`.
pub(crate) fn toggle_all_chats<P: 'static>(page: &Entity<P>, earlier: fn(&mut P) -> &mut EarlierState) -> OnPress {
	let page = page.clone();
	Rc::new(move |_: &mut Window, cx: &mut App| {
		page.update(cx, |p, cx| {
			earlier(p).toggle(cx);
			cx.notify();
		});
	})
}

/// The `Show all N` / `Show fewer` row at the foot of the chats list, in the list's own look.
fn all_chats_row(page: &str, (total, expanded): (usize, bool), on_toggle: OnPress, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let label: SharedString = if expanded { "Show fewer".into() } else { format!("Show all {total}").into() };
	Key::new(ctl(page, "all-sessions"), KeyKind::Row)
		.list_row()
		.aria_label(label.clone())
		.aria_expanded(expanded)
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.corner(tokens.radius.row)
		.child(Words::new(label, Role::Ui, tokens.text.two).named(page, "all-sessions"))
		.on_click(move |_, window, cx| on_toggle(window, cx))
}

/// Empties the Find field: its words and its `InputState` value.
pub(crate) fn clear_find(query: &mut String, input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
	query.clear();
	input.update(cx, |state, cx| state.set_value("", window, cx));
}

/// A chat row's least height, and the gap under the chats' head.
pub(crate) const CHAT_ROW: f32 = 34.;
pub(crate) const UNDER_HEAD: f32 = 6.;
/// From a list row's edge to its words, and to its head's words, so the two start on one line.
pub(crate) const ROW_SIDE: f32 = 10.;

/// How big the symbol a row starts with is, and from it to the row's name.
const SYMBOL: f32 = 14.;
pub(crate) const AFTER_SYMBOL: f32 = 8.;

/// The symbol a sidebar row starts with, which says what the row is, level with its first line.
pub(crate) fn row_symbol(icon: IconName, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div().flex_none().h(tokens.type_.ui.line).flex().items_center().child(Icon::new(icon).size(px(SYMBOL)).text_color(tokens.text.three)).into_any_element()
}

/// The + alone on a glass tile a key high, at the right end of a list's head, which its tip names.
pub(super) fn head_plus(thing: &str, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(PAGE, thing), KeyKind::Tile).size(tokens.size.key).justify_center().tip(tip).child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.one))
}

/// Above and below the key in a list's head, so the heads of two lists side by side are one height.
pub(crate) const HEAD_ROOM: f32 = 4.;

/// Where a field's own text starts inside it: the kit's side padding for a field of its size.
const FIELD_INSET: f32 = 10.;

/// What the sidebar's Find field says while empty: it finds the space's chats and files.
const FIND: &str = "Find";

/// The sidebar's Find well, a key high or as high as larger text needs. The well says its words
/// itself while the field is empty, rather than the field's placeholder, so they are cut where the
/// well is narrow.
pub(super) fn find_well(page: &str, input: &Entity<InputState>, has_query: bool, on_clear: OnPress, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let empty = input.read(cx).value().is_empty();
	let clear_btn = has_query.then(|| keys::close(page, "find-clear", cx).tip("Clear").aria_label("Clear").on_click(move |_, window, cx| on_clear(window, cx)));

	h_flex()
		.id(reg(&format!("{page}:find")))
		.relative()
		.w_full()
		.flex_none()
		.min_h(tokens.size.key)
		.px(px(10.))
		.gap(px(8.))
		.items_center()
		.child(pixel::notched_backdrop(tokens.surface.page_well, None))
		.child(Icon::new(IconName::Search).size(px(14.)).flex_none().text_color(tokens.text.three))
		.child(
			div()
				.id(ctl(page, "find"))
				.relative()
				.flex_1()
				.min_w_0()
				.self_stretch()
				.flex()
				.items_center()
				.test_support()
				.when(empty, |field| field.child(div().absolute().inset_0().pl(px(FIELD_INSET)).flex().items_center().child(Words::new(FIND, Role::Ui, tokens.text.two).named(page, "find-words").cut())))
				.child(
					Input::new(input)
						.aria_label(FIND)
						.appearance(false)
						.text_size(tokens.type_.ui.size)
						.line_height(tokens.type_.ui.line)
						.text_color(tokens.text.one),
				),
		)
		.children(clear_btn)
		.test_support()
		.into_any_element()
}

/// One chat row, its name in `rest_ink` while it is not the open one.
fn chat_row(page: &str, row: &LeftChatRow, active: bool, rest_ink: Hsla, spot: Hsla, on_open: &KeyCallback, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let chat_id = row.id.clone();
	let open = on_open.clone();
	let title_ink = if active { tokens.text.one } else { rest_ink };
	let title = Words::new(row.title.clone(), Role::Ui, title_ink).named(page, &format!("chat-{}", row.id)).cut().publish_cut();
	let title = if active { title.medium() } else { title };
	let steps = (row.steps_total > 0).then(|| {
		Words::new(format!("{} of {}", row.steps_done, row.steps_total), Role::Count, spot).named(page, &format!("chat-steps-{}", row.id))
	});
	Key::new(ctl(page, &format!("chat-{}", row.id)), KeyKind::Row)
		.list_row()
		.slid(active)
		.cut_tip(row.title.clone(), format!("{page}:chat-{}", row.id), TipPlace::AboveWithin)
		.w_full()
		.min_w_0()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.py(px(5.))
		.gap(px(AFTER_SYMBOL))
		.corner(tokens.radius.row)
		.child(row_symbol(IconName::MessageCircle, cx))
		.child(div().flex_1().min_w_0().flex().child(title))
		.children(steps)
		.on_click(move |_, window, cx| open(chat_id.clone(), window, cx))
}
