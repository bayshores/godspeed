//! The Find well and the `Chats` list of a space's sidebar, and the symbol each of its rows starts
//! with.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::{KeyCallback, PAGE, SpaceRows};
use crate::derive::leaving_rows::with_leaving;
use crate::derive::one_window::LeftChatRow;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::changing::{Named, changing_box, changing_unless_same, crossing, newest};
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::held;
use crate::motion::room::Room;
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
	let moving = Cell::new(false);
	let rows = changing_unless_same(PAGE, layers, |one, other| one.chats.is_empty() && other.chats.is_empty(), |rows, named| Some(chats_list(&spec, rows, named, &moving, window, cx)));
	let rows = if spec.finding { rows.into_any_element() } else { changing_box(PAGE, "chats-list", layers, moving.get(), rows, window, cx) };
	v_flex().id(reg(&format!("{PAGE}:chats"))).w_full().flex_none().gap(px(UNDER_HEAD)).child(header).child(rows).test_support().into_any_element()
}

/// One space's chats under the head, and its `Show all N` row, taking no press while they leave. A
/// chat that leaves the list (deleted, moved or filtered out) fades where it stands and then its
/// room closes, so the rows below glide up (`Room`).
fn chats_list(spec: &ChatsRailSpec<'_>, rows: &SpaceRows<'_>, named: &Named, moving: &Cell<bool>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (page, leaving) = (named.page.as_str(), !named.live);
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[rows.space_color % tokens.spaces.len()].spot;
	let (quiet_ink, raised, radius) = (tokens.text.three, tokens.surface.raised, tokens.radius.row);
	let filtering = spec.finding;
	// With no chat open, none is quieter than another.
	let rest_ink = if rows.active_chat_id.is_some() { tokens.text.two } else { tokens.text.one };
	let drawn = chats_drawn(rows, named, window, cx);
	let body: AnyElement = if drawn.is_empty() {
		let (tag, words) = if filtering { ("empty-chats-filter", "No matching chats.") } else { ("empty-chats", "No chats yet.") };
		div().w_full().px(px(ROW_SIDE)).py(px(8.)).child(Words::new(words, Role::Ui, quiet_ink).named(page, tag)).into_any_element()
	} else {
		let listed: Vec<AnyElement> = drawn
			.iter()
			.map(|(row, shown)| chat_row(page, row, rows.active_chat_id == Some(&row.id), rest_ink, spot, &spec.on_open_chat, cx).leaving(leaving || !shown).into_any_element())
			.collect();
		let listed = if !filtering && rows.chats_expanded && rows.chats_expanded_at.is_some() { rise_list(rows.chats_expanded_at, listed, window, cx) } else { listed };
		let (kept, boxed): (Vec<LeftChatRow>, Vec<AnyElement>) = drawn
			.into_iter()
			.zip(listed)
			.filter_map(|((row, shown), element)| {
				let id = ElementId::Name(format!("room:{page}:{}:chat-{}", rows.space, row.id).into());
				let room = Room::of(&id, shown, window, cx);
				moving.set(moving.get() || room.moving());
				room.row(&id, px(ROW_GAP), element, window, cx).map(|boxed| (row, boxed))
			})
			.unzip();
		if named.live {
			remember_chats(rows.space, kept.clone(), window, cx);
		}
		let active_idx = rows.active_chat_id.and_then(|active_id| kept.iter().position(|row| &row.id == active_id));
		let list = v_flex().w_full().gap(px(ROW_GAP)).children(boxed);
		sliding(&format!("{page}-chats"), list, active_idx, raised, radius, window, cx)
	};
	let show_toggle = !filtering && (rows.total_chats > rows.chats.len() || rows.chats_expanded);
	let toggle_row = all_chats_row(page, rows.space, show_toggle.then_some((rows.total_chats, rows.chats_expanded)), spec.on_toggle_all_chats.clone(), (leaving, moving), window, cx);
	v_flex().w_full().gap(px(UNDER_HEAD)).child(body).children(toggle_row).into_any_element()
}

/// The rows of a space's list as last drawn, which the rows leaving it are told from.
type DrawnChats = (SharedString, Vec<LeftChatRow>);

/// The chats to draw: those of the list now, each shown, and those drawn last frame that have left
/// it, not shown, until their room has closed. A layer a switch sends away has none leaving.
fn chats_drawn(rows: &SpaceRows<'_>, named: &Named, window: &mut Window, cx: &mut App) -> Vec<(LeftChatRow, bool)> {
	if !named.live {
		return rows.chats.iter().cloned().map(|row| (row, true)).collect();
	}
	let last = window.use_keyed_state(ElementId::Name(format!("{PAGE}:chats-drawn").into()), cx, |_, _| DrawnChats::default());
	let was = last.read(cx);
	// Another space's rows are replaced by a switch, not left.
	let was: &[LeftChatRow] = if &was.0 == rows.space { &was.1 } else { &[] };
	with_leaving(was, rows.chats, |one, other| one.id == other.id)
}

/// Keeps the chats drawn this frame for the next to tell the rows that leave by.
fn remember_chats(space: &SharedString, drawn: Vec<LeftChatRow>, window: &mut Window, cx: &mut App) {
	let last = window.use_keyed_state(ElementId::Name(format!("{PAGE}:chats-drawn").into()), cx, |_, _| DrawnChats::default());
	last.update(cx, |last, _| *last = (space.clone(), drawn));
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

/// The `Show all N` / `Show fewer` row at the foot of the chats list, in the list's own look, or
/// none while `toggle` is none. It comes and goes with its room, so the rows around it glide, and
/// its count changes in place without an empty frame.
fn all_chats_row(page: &str, space: &SharedString, toggle: Option<(usize, bool)>, on_toggle: OnPress, (leaving, moving): (bool, &Cell<bool>), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let id = ElementId::Name(format!("room:{page}:{space}:all-sessions").into());
	let room = Room::of(&id, toggle.is_some(), window, cx);
	moving.set(moving.get() || room.moving());
	// It leaves with the words it last showed.
	let (total, expanded) = held(&format!("{page}:{space}:all-sessions"), toggle, window, cx)?;
	let label: SharedString = if expanded { "Show fewer".into() } else { format!("Show all {total}").into() };
	let tokens = &cx.look().tokens;
	let (ink, radius) = (tokens.text.two, tokens.radius.row);
	let words = crossing(page, "all-sessions-words", &label, |label, named| Some(Words::new(label.clone(), Role::Ui, ink).named(&named.page, "all-sessions").into_any_element()), window, cx);
	let key = Key::new(ctl(page, "all-sessions"), KeyKind::Row)
		.list_row()
		.aria_label(label)
		.aria_expanded(expanded)
		.w_full()
		.min_h(px(CHAT_ROW))
		.px(px(ROW_SIDE))
		.corner(radius)
		.child(words)
		.on_click(move |_, window, cx| on_toggle(window, cx))
		.leaving(leaving || toggle.is_none());
	room.row(&id, px(UNDER_HEAD), key.into_any_element(), window, cx)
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
