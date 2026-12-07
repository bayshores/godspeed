//! Home left column (`296 pt`): cross-space `Chats` header + `+ New chat`, rail-aligned `34 pt`
//! `Find chats` filter well (with clear `×` and instant unfiltered height glide suppression),
//! scrolling cross-space chat list with `220 ms` sliding active pill, and `All N chats`. Reused by
//! both Home overview and open unspaced chats on Home.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::{PAGE, all_chats_toggle, chat_row};
use crate::kit::corner_room;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::chats_rail::{chat_filter_well, clear_chat_filter};
use crate::kit::pencil::stepped_list;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::glide::glide;
use crate::pages::home::HomeModel;

/// Renders Home's reusable `296 pt` left `Chats` column for both Home overview (`active_chat_id:
/// None`) and open unspaced Home chats (`active_chat_id: Some(&chat_id)`).
pub(crate) fn home_left_column(
	model: &HomeModel,
	active_chat_id: Option<&SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let header = rail_header(model, cx);
	let page_clear = model.page.clone();
	let on_clear = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear.update(cx, |p, cx| {
			clear_chat_filter(&mut p.chat_filter_query, &p.chat_filter, window, cx);
			cx.notify();
		});
	});
	let filter = chat_filter_well(PAGE, "home:chat-filter-well", &model.chat_filter, !model.chat_filter_query.is_empty(), on_clear, cx);

	let filtering = !model.chat_filter_query.trim().is_empty();
	let active_idx = active_chat_id.and_then(|id| model.chats.iter().position(|row| &row.id == id));

	let row_els: Vec<AnyElement> = model
		.chats
		.iter()
		.map(|row| chat_row(row, active_chat_id == Some(&row.id), false, &model.frame, window, cx))
		.collect();

	let shown_rows = if !filtering && model.earlier_expanded && model.earlier_expanded_at.is_some() {
		stepped_list(model.earlier_expanded_at, row_els, window, cx)
	} else {
		row_els
	};

	let (pill_tone, pill_radius, empty_ink, page_bg) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.raised, tokens.radius.row, tokens.text.three, tokens.surface.page)
	};

	let list_rows: AnyElement = if shown_rows.is_empty() {
		let (tag, words) = if filtering {
			("empty-filter", "No matching chats.")
		} else {
			("empty-chats", "No chats yet.")
		};
		div()
			.w_full()
			.px(px(8.))
			.py(px(12.))
			.child(Words::new(words, Role::Ui, empty_ink).named(PAGE, tag))
			.into_any_element()
	} else {
		let stack = v_flex().w_full().gap(px(2.)).children(shown_rows);
		let slid = sliding("home-active-chat", stack, active_idx, pill_tone, pill_radius, window, cx);
		if filtering {
			slid
		} else {
			glide("home:chats-list", slid, window, cx)
		}
	};

	let toggle = (!filtering)
		.then(|| all_chats_toggle(model, false, cx))
		.flatten()
		.map(|btn| h_flex().w_full().pt(px(6.)).child(btn));

	let corner_h = corner_room::height(cx);
	let list_body = v_flex().w_full().pb(px(24.) + corner_h).child(list_rows).children(toggle);
	let scroller = div()
		.id(reg("scroll:ow-home-left"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&model.left_scroll)
		.child(list_body)
		.test_support();
	let scrolled = with_edge_fades_past(scroller, &model.left_scroll, page_bg, EndRoom { top: px(0.), bottom: corner_h })
		.flex_1()
		.min_h_0();

	v_flex()
		.id(reg_fills("home:left-rail", "Home cross-space Chats column fills workspace height"))
		.w_full()
		.h_full()
		.min_w_0()
		.min_h_0()
		.pt(px(4.))
		.gap(px(8.))
		.child(header)
		.child(filter)
		.child(scrolled)
		.test_support()
		.into_any_element()
}

fn rail_header(model: &HomeModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let frame = model.frame.clone();

	let new_chat = Key::new(ctl(PAGE, "new-chat"), KeyKind::Plain)
		.small()
		.px(px(10.))
		.gap(px(6.))
		.child(PixelIcon::new(PixelGlyph::Plus).size(px(12.)).color(tokens.text.two))
		.child(Words::new("New chat", Role::Key, tokens.text.one).named(PAGE, "new-chat"))
		.on_click(move |_, window, cx| frame.update(cx, |f, cx| f.go_new_chat(None, true, window, cx)));

	h_flex()
		.w_full()
		.flex_none()
		.h(px(34.))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Chats", Role::Body, tokens.text.one).named(PAGE, "chats-head"))
		.child(new_chat)
		.into_any_element()
}
