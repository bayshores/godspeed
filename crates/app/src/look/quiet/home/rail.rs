//! Home left column (`296 pt`): the same `Chats` section a Space shows (header + `+ New chat`,
//! `Find chats`, the chats with no space, `All N chats`), in a scroller with the Space rail's
//! edge fades. Reused by both Home overview and open unspaced chats on Home.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::pages::Place;
use crate::kit::corner_room;
use crate::kit::one_window::chats_rail::{ChatsRailSpec, chats_section, clear_chat_filter};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::home::HomeModel;

/// Renders Home's reusable `296 pt` left `Chats` column for both Home overview (`active_chat_id:
/// None`) and open unspaced Home chats (`active_chat_id: Some(&chat_id)`).
pub(crate) fn home_left_column(
	model: &HomeModel,
	active_chat_id: Option<&SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let frame = model.frame.clone();
	let on_new_chat = Rc::new(move |window: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go_new_chat(None, true, window, cx)));
	let page_clear = model.page.clone();
	let on_clear_chat_filter = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear.update(cx, |p, cx| {
			clear_chat_filter(&mut p.chat_filter_query, &p.chat_filter, window, cx);
			cx.notify();
		});
	});
	let frame = model.frame.clone();
	let on_open_chat = Rc::new(move |chat_id: SharedString, _: &mut Window, cx: &mut App| frame.update(cx, |f, cx| f.go(Place::SavedLesson(chat_id), cx)));
	let page_toggle = model.page.clone();
	let on_toggle_all_chats = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_toggle.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});

	let chats = chats_section(
		ChatsRailSpec {
			page: PAGE,
			spot: cx.look().tokens.text.two,
			active_chat_id,
			chats: &model.chats,
			total_chats: model.total_chats,
			chats_expanded: model.earlier_expanded,
			chats_expanded_at: model.earlier_expanded_at,
			chat_filter_input: &model.chat_filter,
			chat_filter_query: &model.chat_filter_query,
			on_new_chat,
			on_clear_chat_filter,
			on_open_chat,
			on_toggle_all_chats,
		},
		window,
		cx,
	);

	let page_bg = cx.look().tokens.surface.page;
	let corner_h = corner_room::height(cx);
	let scroller = div()
		.id(reg("scroll:ow-home-left"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&model.left_scroll)
		.child(v_flex().w_full().pb(px(24.) + corner_h).child(chats))
		.test_support();
	let scrolled = with_edge_fades_past(scroller, &model.left_scroll, page_bg, EndRoom { top: px(0.), bottom: corner_h })
		.flex_1()
		.min_h_0();

	v_flex()
		.id(reg_fills("home:left-rail", "Home Chats column fills workspace height"))
		.w_full()
		.h_full()
		.min_w_0()
		.min_h_0()
		.pt(px(4.))
		.child(scrolled)
		.test_support()
		.into_any_element()
}
