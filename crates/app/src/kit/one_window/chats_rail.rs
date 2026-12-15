//! Reusable `Space overview` row and `Chats` rail section inside a Space's left `296 px` column
//! (shared by Space overview and active Space chats).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Role as A11yRole, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::{KeyCallback, PAGE};
use crate::derive::one_window::LeftChatRow;
use crate::frame::Frame;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::{EarlierState, Place};
use crate::kit::pencil::stepped_list;

/// Inputs for a left `Chats` rail section (`Chats` header + `+ New chat` + `Find chats` +
/// filtered recent chats + `All N chats` toggle) of a space. `page` names the ids and `spot` is
/// the space's color.
pub(crate) struct ChatsRailSpec<'a> {
	pub(crate) page: &'static str,
	pub(crate) spot: Hsla,
	pub(crate) active_chat_id: Option<&'a SharedString>,
	pub(crate) chats: &'a [LeftChatRow],
	pub(crate) total_chats: usize,
	pub(crate) chats_expanded: bool,
	pub(crate) chats_expanded_at: Option<Moment>,
	/// The list's own `Find chats` field; none where the Find field stands in a sheet's head.
	pub(crate) chat_filter_input: Option<&'a Entity<InputState>>,
	pub(crate) chat_filter_query: &'a str,
	pub(crate) on_new_chat: OnPress,
	pub(crate) on_clear_chat_filter: OnPress,
	pub(crate) on_open_chat: KeyCallback,
	pub(crate) on_toggle_all_chats: OnPress,
	/// In the Chats and files sheet: its keys have a key's sides, where beside a chat they are
	/// snug, and every chat's name is in full ink, since none of them is the open one.
	pub(crate) in_sheet: bool,
}

/// Top `Space overview` navigation row (`36 px` tall, `surface.raised` active pill when on Space
/// overview with no active chat open).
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
		.h(px(36.))
		.px(px(10.))
		.gap(px(10.))
		.corner(tokens.radius.row)
		.child(square(space_color, cx))
		.child(div().flex_1().min_w_0().child(label))
		.on_click(move |_, window, cx| on_overview(window, cx));
	div()
		.id(reg("ow-files:overview"))
		.w_full()
		.flex_none()
		.rounded(tokens.radius.row)
		.when(active, |d| d.bg(tokens.surface.raised))
		.child(key)
		.test_support()
		.into_any_element()
}

/// Renders the `Chats` section: header + `+ New chat` key, rail-aligned `Find chats` well
/// a key high, recent chats with a `220 ms` sliding `surface.raised` active pill, and `All N chats`.
pub(crate) fn chats_section(spec: ChatsRailSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (page, spot) = (spec.page, spec.spot);

	let on_new = spec.on_new_chat.clone();
	let new_btn = if spec.in_sheet {
		keys::plain_plus(page, "new-chat", "New chat", cx)
	} else {
		Key::new(ctl(page, "new-chat"), KeyKind::Tile)
			.snug()
			.aria_label("New chat")
			.child(PixelIcon::new(PixelGlyph::Plus).size(px(12.)).color(tokens.text.two))
			.child(Words::new("New chat", Role::Key, tokens.text.one).named(page, "new-chat"))
	}
	.on_click(move |_, window, cx| on_new(window, cx));

	let header = h_flex()
		.w_full()
		.flex_none()
		.py(px(HEAD_ROOM))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.pl(px(ROW_SIDE))
		.child(Words::new("Chats", Role::Body, tokens.text.one).named(page, "chats-head"))
		.child(new_btn);

	let filtering = !spec.chat_filter_query.trim().is_empty();
	let filter = spec.chat_filter_input.map(|input| chat_filter_well(page, &format!("{page}:chat-filter"), input, FIND_CHATS, !spec.chat_filter_query.is_empty(), spec.on_clear_chat_filter.clone(), cx));

	// In the sheet no chat is the open one, so none is quieter than another.
	let rest_ink = if spec.in_sheet { tokens.text.one } else { tokens.text.two };
	let active_idx = spec
		.active_chat_id
		.and_then(|active_id| spec.chats.iter().position(|row| &row.id == active_id));
	let rows: Vec<AnyElement> = spec
		.chats
		.iter()
		.enumerate()
		.map(|(idx, row)| chat_row(page, row, active_idx == Some(idx), rest_ink, spot, &spec.on_open_chat, cx))
		.collect();

	let body: AnyElement = if spec.chats.is_empty() {
		let (tag, words) = if filtering { ("empty-chats-filter", "No matching chats.") } else { ("empty-chats", "No chats yet.") };
		div().w_full().px(px(ROW_SIDE)).py(px(8.)).child(Words::new(words, Role::Ui, tokens.text.three).named(page, tag)).into_any_element()
	} else {
		let displayed = if !filtering && spec.chats_expanded && spec.chats_expanded_at.is_some() {
			stepped_list(spec.chats_expanded_at, rows, window, cx)
		} else {
			rows
		};
		let list = v_flex().w_full().gap(px(ROW_GAP)).children(displayed);
		let slid = sliding(&format!("{page}-chats"), list, active_idx, cx.look().tokens.surface.raised, cx.look().tokens.radius.row, window, cx);
		// Suppress list height glide while filtering so each keystroke responds immediately.
		if filtering {
			slid
		} else {
			glide(&format!("{page}-chats-list"), div().w_full().child(slid), window, cx)
		}
	};

	let show_toggle = !filtering && (spec.total_chats > spec.chats.len() || spec.chats_expanded);
	let toggle_row = show_toggle.then(|| {
		h_flex().w_full().pt(px(2.)).child(all_chats_key(page, (spec.total_chats, spec.chats_expanded), !spec.in_sheet, spec.on_toggle_all_chats.clone(), cx))
	});

	v_flex()
		.id(reg(&format!("{page}:chats")))
		.w_full()
		.flex_none()
		.gap(px(UNDER_HEAD))
		.child(header)
		.children(filter)
		.child(body)
		.children(toggle_row)
		.test_support()
		.into_any_element()
}

/// Page name of the ids of a space's chat lists, the wide rail and the narrow `Earlier` section.
pub(crate) const SPACE_LISTS: &str = PAGE;

/// Opens a saved chat from a space's chat list.
pub(crate) fn open_chat(frame: &Entity<Frame>) -> KeyCallback {
	let frame = frame.clone();
	Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id), cx)))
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

/// The `All N chats` / `Show fewer` key at the foot of a chat list, shown by both rails.
pub(crate) fn all_chats_key(page: &'static str, (total, expanded): (usize, bool), snug: bool, on_toggle: OnPress, cx: &App) -> Key {
	let label: SharedString = if expanded { "Show fewer".into() } else { format!("All {total} chats").into() };
	let key = keys::plain(page, "all-sessions", label, cx);
	let key = if snug { key.snug() } else { key };
	key.on_click(move |_, window, cx| on_toggle(window, cx))
}

/// Clears a rail `Find chats` query string and resets its `InputState` value.
pub(crate) fn clear_chat_filter(query: &mut String, input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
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

/// What a rail's Find field says beside a chat: it finds only chats.
const FIND_CHATS: &str = "Find chats";

/// Where a field's own text starts inside it: the kit's side padding for a field of its size.
const FIELD_INSET: f32 = 10.;

/// The Find well of the rails and the Chats and files sheet, a key high. The well says `words`
/// itself while the field is empty, rather than the field's placeholder, because one field is drawn
/// in places that find different things, at times in the same frame.
pub(crate) fn chat_filter_well(page: &str, region_name: &str, input: &Entity<InputState>, words: &'static str, has_query: bool, on_clear: OnPress, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let empty = input.read(cx).value().is_empty();
	let clear_btn = has_query.then(|| keys::close(page, "chat-filter-clear", cx).tip("Clear filter").aria_label("Clear filter").on_click(move |_, window, cx| on_clear(window, cx)));

	h_flex()
		.id(reg(region_name))
		.relative()
		.w_full()
		.flex_none()
		.h(tokens.size.key)
		.px(px(10.))
		.gap(px(8.))
		.items_center()
		.child(pixel::notched_backdrop(tokens.surface.page_well, None))
		.child(Icon::new(IconName::Search).size(px(14.)).flex_none().text_color(tokens.text.three))
		.child(
			div()
				.id(ctl(page, "chat-filter"))
				.relative()
				.flex_1()
				.min_w_0()
				.h_full()
				.flex()
				.items_center()
				.test_support()
				.when(empty, |field| field.child(div().absolute().inset_0().pl(px(FIELD_INSET)).flex().items_center().child(Words::new(words, Role::Ui, tokens.text.two).named(page, "find-words").cut())))
				.child(
					Input::new(input)
						.aria_label(words)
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

/// One chat row of a rail, its name in `rest_ink` while it is not the open one.
fn chat_row(page: &'static str, row: &LeftChatRow, active: bool, rest_ink: Hsla, spot: Hsla, on_open: &KeyCallback, cx: &App) -> AnyElement {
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
		.into_any_element()
}
