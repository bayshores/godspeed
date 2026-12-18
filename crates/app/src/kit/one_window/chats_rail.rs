//! The `Space overview` row, the Find well and the `Chats` list of a space's sidebar.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Role as A11yRole, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::{KeyCallback, PAGE, SpaceRows};
use crate::derive::one_window::LeftChatRow;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::changing::{Named, changing_box, changing_unless_same, newest};
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::words::Layer;
use crate::pages::EarlierState;
use crate::kit::rise_in::rise_list;

/// Inputs for the `Chats` list of a space's sidebar (`Chats` header + `+ New chat` + the chats
/// found + `All N chats` toggle).
pub(crate) struct ChatsRailSpec<'a> {
	/// The rows of the space shown, last, and of those it replaces while they leave.
	pub(crate) rows: &'a [Layer<SpaceRows<'a>>],
	/// Whether the sidebar's Find field holds words, which the chats are found by.
	pub(crate) finding: bool,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
}

/// Top `Space overview` navigation row (at least `36 px` tall, `surface.raised` active pill when
/// on Space overview with no active chat open).
pub(crate) fn space_overview_row(space_color: usize, active: bool, on_overview: OnPress, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let ink = if active { tokens.text.one } else { tokens.text.two };
	let label = Words::new("Space overview", Role::Ui, ink).named(PAGE, "overview");
	let label = if active { label.medium() } else { label };
	let key = Key::new(ctl(PAGE, "overview"), KeyKind::Row)
		.list_row()
		.role(A11yRole::Tab)
		.aria_label("Space overview")
		.slid(active)
		.w_full()
		.min_h(px(36.))
		.px(px(10.))
		.gap(px(10.))
		.corner(tokens.radius.row)
		.child(square(space_color, cx))
		.child(div().flex_1().min_w_0().child(label))
		.on_click(move |_, window, cx| on_overview(window, cx));
	div()
		.id(reg("sidebar:overview"))
		.w_full()
		.flex_none()
		.rounded(tokens.radius.row)
		.when(active, |d| d.bg(tokens.surface.raised))
		.child(key)
		.test_support()
		.into_any_element()
}

/// Renders the `Chats` list: header + `+ New chat` key, recent chats with a `220 ms` sliding
/// `surface.raised` active pill, and `All N chats`. On a tab switch the header holds still and the
/// rows slide with the page's words, in a box as tall as them (`changing_box`).
pub(crate) fn chats_section(spec: ChatsRailSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let on_new = spec.on_new_chat.clone();
	let new_btn = keys::plain_plus(PAGE, "new-chat", "New chat", cx).on_click(move |_, window, cx| on_new(window, cx));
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

/// One space's chats under the head, and its `All N chats` key, taking no press while they leave.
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
	let toggle_row = show_toggle.then(|| h_flex().w_full().pt(px(2.)).child(all_chats_key(page, (rows.total_chats, rows.chats_expanded), spec.on_toggle_all_chats.clone(), cx).leaving(leaving)));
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

/// The `All N chats` / `Show fewer` key at the foot of the chats list.
fn all_chats_key(page: &str, (total, expanded): (usize, bool), on_toggle: OnPress, cx: &App) -> Key {
	let label: SharedString = if expanded { "Show fewer".into() } else { format!("All {total} chats").into() };
	keys::plain(page, "all-sessions", label, cx).on_click(move |_, window, cx| on_toggle(window, cx))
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
		.gap(px(8.))
		.justify_between()
		.corner(tokens.radius.row)
		.child(div().flex_1().min_w_0().flex().child(title))
		.children(steps)
		.on_click(move |_, window, cx| open(chat_id.clone(), window, cx))
}
