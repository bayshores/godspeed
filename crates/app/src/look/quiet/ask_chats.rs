//! `v0.6.83` Chats `.lh-sheet` card for the Ask page: `.lh-card-head` (`28 px` Literata Light
//! `"Chats"` + `"New chat"` key), newest-first scrolling list of talk chats inside the sheet,
//! highlighted `"needs you"` chip, `"working"` label, and DotGothic16 relative timestamps.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::talk::{ChatRowState, agent_label, chat_state};
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::placeholder;
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill;
use crate::pages::Place;
use crate::pages::ask::AskModel;
use crate::records::Read;

/// Renders the Ask Chats `.lh-sheet` card. On narrow screens it caps its height so NewChat stays
/// visible below; on wide screens it stretches top-to-bottom beside the chat column.
pub(super) fn chats_column(model: &AskModel, width: Option<Pixels>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let new_btn = Key::new(ctl(PAGE, "new-chat"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.child(Words::new("New chat", Role::Key, tokens.text.one).named(PAGE, "new-chat"))
		.on_click(go_to(&model.frame, Place::Ask(None), window));

	let head = h_flex()
		.id(reg("ask:chats-head"))
		.w_full()
		.min_h(px(48.))
		.flex_none()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Chats", Role::Display, tokens.text.one).named(PAGE, "chats-head"))
		.child(new_btn)
		.test_support();

	let body: AnyElement = match &model.chats {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(8.))
			.child(placeholder::block(px(200.), px(34.), cx))
			.child(placeholder::block(px(170.), px(34.), cx))
			.child(placeholder::block(px(190.), px(34.), cx))
			.into_any_element(),
		Read::Failed(_) => Words::new("Couldn't load your chats.", Role::Ui, tokens.status.wrong).named(PAGE, "chats-failed").wraps().into_any_element(),
		Read::Ready(list) if list.is_empty() => Words::new(format!("Your chats with {} are kept here.", model.teacher), Role::Ui, tokens.text.two)
			.named(PAGE, "chats-empty")
			.wraps()
			.into_any_element(),
		Read::Ready(list) => {
			let picked = model.chat_id.as_ref().and_then(|id| list.iter().position(|chat| &chat.id == id));
			let rows: Vec<AnyElement> = list.iter().enumerate().map(|(at, chat)| chat_row(model, chat, at, Some(at) == picked, window, cx)).collect();
			let list_el = v_flex().w_full().gap(px(4.)).children(rows);
			let tone = cx.look().tokens.surface.selected;
			fill::sliding("ask-chats", list_el, picked, tone, window, cx)
		}
	};

	let surface = cx.look().tokens.surface.sheet;
	let scroll = div()
		.id(reg_fills("scroll:ask:chats", "scrolls the list of Ask chats"))
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&model.chats_scroll)
		.child(body)
		.test_support();
	// The rows reach 12 px past the card's sides, so their words line up with its title.
	let list_wrap = with_edge_fades(scroll, &model.chats_scroll, surface).flex_1().w_auto().mx(px(-12.));

	let card = sheet(None, cx)
		.id(reg_fills("ask:chats", "fills the Chats card beside the active Ask chat"))
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(12.))
		.child(head)
		.child(list_wrap)
		.test_support();
	match width {
		Some(w) => card.w(w).h_full().flex_none().into_any_element(),
		None => card.w_full().max_h(px(260.)).flex_none().into_any_element(),
	}
}

fn chat_row(model: &AskModel, chat: &crate::records::ask::TalkChatSummary, at: usize, is_picked: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let title: SharedString = if model.chats_mixed {
		format!("{}, {}", chat.title, agent_label(&chat.agent)).into()
	} else {
		chat.title.clone()
	};
	let status_el: AnyElement = match chat_state(chat.running, chat.asking) {
		ChatRowState::NeedsYou => div()
			.flex_none()
			.px(px(6.))
			.py(px(1.))
			.rounded(tokens.radius.block)
			.bg(tokens.surface.highlight)
			.child(Words::new("needs you", Role::Small, tokens.text.one).named(PAGE, &format!("chat-status-{at}")).medium())
			.into_any_element(),
		ChatRowState::Working => div()
			.flex_none()
			.child(Words::new("working", Role::Ui, tokens.text.two).named(PAGE, &format!("chat-status-{at}")))
			.into_any_element(),
		ChatRowState::Idle => div()
			.flex_none()
			.child(Words::new(model.chat_age(chat.updated_at), Role::Count, tokens.text.two).named(PAGE, &format!("chat-status-{at}")))
			.into_any_element(),
	};
	Key::new(ctl(PAGE, &format!("chat-{at}")), KeyKind::Flat)
		.row_accent(tokens.active_spot)
		.slid(is_picked)
		.w_full()
		.h_auto()
		.px(px(12.))
		.py(px(8.))
		.gap(px(12.))
		.tip(chat.title.clone())
		.child(div().flex_1().min_w_0().flex().child(Words::new(title, Role::Ui, tokens.text.one).named(PAGE, &format!("chat-title-{at}")).cut()))
		.child(status_el)
		.on_click(go_to(&model.frame, Place::Ask(Some(chat.id.clone())), window))
		.into_any_element()
}
