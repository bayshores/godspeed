//! Quiet's Chats column for the Ask page: heading with "New chat", newest-first list of talk
//! chats, optional agent suffix when both agents have chats, and live status ("needs you",
//! "working", or relative time).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::talk::{ChatRowState, agent_label, chat_state};
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::placeholder;
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill;
use crate::pages::Place;
use crate::pages::ask::AskModel;
use crate::records::Read;

/// Renders the Ask Chats panel. On narrow screens it caps its height so NewChat stays visible
/// below; on wide screens it stretches beside the chat column.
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
		.flex_none()
		.items_center()
		.gap(px(8.))
		.child(Words::new("Chats", Role::Title, tokens.text.one).named(PAGE, "chats-head"))
		.child(div().flex_1())
		.child(new_btn)
		.test_support();

	let body: AnyElement = match &model.chats {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(8.))
			.child(placeholder::block(px(200.), px(32.), cx))
			.child(placeholder::block(px(170.), px(32.), cx))
			.child(placeholder::block(px(190.), px(32.), cx))
			.into_any_element(),
		Read::Failed(_) => Words::new("Couldn't load your chats.", Role::Ui, tokens.status.wrong).named(PAGE, "chats-failed").wraps().into_any_element(),
		Read::Ready(list) if list.is_empty() => Words::new("No chats yet.", Role::Ui, tokens.text.three).named(PAGE, "chats-empty").wraps().into_any_element(),
		Read::Ready(list) => {
			let picked = model.chat_id.as_ref().and_then(|id| list.iter().position(|chat| &chat.id == id));
			let rows: Vec<AnyElement> = list
				.iter()
				.enumerate()
				.map(|(at, chat)| {
					let is_picked = Some(at) == picked;
					let title: SharedString = if model.chats_mixed {
						format!("{}, {}", chat.title, agent_label(&chat.agent)).into()
					} else {
						chat.title.clone()
					};
					let (status_text, status_color) = match chat_state(chat.running, chat.asking) {
						ChatRowState::NeedsYou => (SharedString::from("needs you"), tokens.status.soon),
						ChatRowState::Working => (SharedString::from("working"), tokens.text.two),
						ChatRowState::Idle => (model.chat_age(chat.updated_at), tokens.text.three),
					};
					let title_color = if is_picked { tokens.text.one } else { tokens.text.two };
					Key::new(ctl(PAGE, &format!("chat-{at}")), KeyKind::Flat)
						.slid(is_picked)
						.w_full()
						.h(px(36.))
						.px(px(10.))
						.gap(px(8.))
						.tip(chat.title.clone())
						.child(div().flex_1().min_w_0().flex().child(Words::new(title, Role::Ui, title_color).named(PAGE, &format!("chat-title-{at}")).cut()))
						.child(div().flex_none().child(Words::new(status_text, Role::Ui, status_color).named(PAGE, &format!("chat-status-{at}"))))
						.on_click(go_to(&model.frame, Place::Ask(Some(chat.id.clone())), window))
						.into_any_element()
				})
				.collect();
			let list_el = v_flex().w_full().gap(px(2.)).children(rows);
			let tone = cx.look().tokens.surface.selected;
			fill::sliding("ask-chats", list_el, picked, tone, window, cx)
		}
	};

	let surface = cx.look().tokens.surface.page;
	let scroll = div()
		.id(reg_fills("scroll:ask:chats", "scrolls the list of Ask chats"))
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&model.chats_scroll)
		.child(body)
		.test_support();
	let list_wrap = with_edge_fades(scroll, &model.chats_scroll, surface).flex_1();

	let col = v_flex().id(reg_fills("ask:chats", "fills the Chats column beside the active Ask chat")).gap(px(12.)).child(head).child(list_wrap).test_support();
	match width {
		Some(w) => col.w(w).h_full().flex_none().into_any_element(),
		None => col.w_full().max_h(px(260.)).flex_none().into_any_element(),
	}
}
