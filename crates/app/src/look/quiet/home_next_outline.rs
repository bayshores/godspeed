//! Home's next card for an outline picked in the week, as Tauri's `NextGap`: the outline of the
//! deadline that looks missing, dashed in its space's color with no sheet, the time left to the day
//! it was expected in a grey block, its name and line, and its keys: the answer that waves it off,
//! "Add it myself", and asking the teacher.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::home_next_card::{CARD_STRIP_BELOW, count_block};
use crate::frame::go_to;
use crate::kit::home_gap::dashed_outline;
use crate::kit::keys::{self, KeyKind};
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::home::{Card, HomeModel, color_index_of};
use crate::pages::{Place, SpacePage};

pub(super) fn next_outline_sheet(model: &HomeModel, key: &SharedString, column: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let Some(Card::Outline { space_id, title, line, answer, asks, left }) = model.week.ready()?.cards.get(key) else { return None };
	let narrow = column < CARD_STRIP_BELOW;
	let tokens = &cx.look().tokens;
	let outline_color = tokens.spaces[color_index_of(&model.open, space_id)].fill;
	let block = count_block(left, None, narrow, "outline", cx);
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(4.))
		.child(Words::new(title.clone(), Role::Ask, tokens.text.one).named("home", "outline-title").wraps())
		.child(Words::new(line.clone(), Role::Section, tokens.text.two).named("home", "outline-line").wraps());

	let feed = model.frame.read(cx).feed().clone();
	let wave_key = key.clone();
	let wave = keys::quiet("home", "outline-answer", answer.clone(), cx).on_click(move |_, _, cx| feed.update(cx, |feed, cx| feed.wave(&wave_key, cx)));
	let add = keys::plain("home", "outline-add", "Add it myself", cx).on_click(go_to(&model.frame, Place::Space { id: space_id.clone(), page: SpacePage::Deadlines }, window));
	let (frame, asks) = (model.frame.clone(), asks.clone());
	let ask = keys::big(KeyKind::Main, "home", "outline-ask", format!("Ask {}", model.teacher), cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_teacher(asks.clone(), cx)));
	let row = h_flex().flex_wrap().items_center().gap(px(8.)).child(wave).child(add).child(ask);

	let body = if narrow {
		v_flex().w_full().px(px(20.)).py(px(16.)).gap(px(12.)).child(words).child(row).into_any_element()
	} else {
		h_flex().flex_1().min_w_0().items_center().gap(px(24.)).px(px(24.)).py(px(12.)).child(words).child(div().flex_none().child(row)).into_any_element()
	};
	let base = div().id(reg("home:outline")).relative().w_full().min_h(px(104.)).flex().child(dashed_outline(outline_color));
	let base = if narrow { base.flex_col() } else { base.flex_row().items_stretch() };
	Some(base.child(block).child(body).test_support().into_any_element())
}
