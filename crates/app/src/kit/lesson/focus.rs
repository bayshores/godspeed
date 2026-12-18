//! A diagram, figure, page or problem enlarged over the lesson: it covers
//! the lesson area, names what it shows, and closes with Close or Esc.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::dialog::Open;
use crate::kit::glass;
use crate::look::glass::Glass;
use crate::kit::keymap::Dismiss;
use crate::kit::keys;
use crate::kit::words::{Role, Words};
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;

const PAD: f32 = 16.;
const HEAD_GAP: f32 = 8.;

/// What an enlarged view shows: its name for ids and the word over it.
pub(crate) struct Shows {
	pub(crate) name: &'static str,
	pub(crate) title: SharedString,
}

/// Covers a lesson `room_h` tall with `body`, which is drawn `height` tall under the title row.
pub(crate) fn focus_over(
	open: &Open,
	shows: Shows,
	room_h: Pixels,
	body: impl FnOnce(Pixels, &mut Window, &mut App) -> AnyElement,
	close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let shown = open.shown(window, cx);
	let (cover, ink, key_h) = {
		let tokens = &cx.look().tokens;
		(Glass { radius: px(0.), shadow: false, ..tokens.glass.panel }, tokens.text.one, tokens.size.key)
	};
	let close = Rc::new(close);
	let on_key = close.clone();
	let close_key = keys::close(shows.name, "close", cx).on_click(move |_, window, cx| on_key(window, cx));
	let height = (room_h - px(PAD * 2. + HEAD_GAP) - key_h).max(px(120.));
	div()
		.id(reg_fills(&format!("focus:{}", shows.name), "covers the lesson while a picture is enlarged"))
		.absolute()
		.inset_0()
		.flex()
		.flex_col()
		.p(px(PAD))
		.gap(px(HEAD_GAP))
		.opacity(shown)
		.occlude()
		.track_focus(&open.keys())
		.on_action(move |_: &Dismiss, window, cx| close(window, cx))
		.child(glass::over_words(cover))
		.child(h_flex().w_full().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(Words::new(shows.title, Role::Ui, ink).named(shows.name, "title"))).child(close_key))
		.child(body(height, window, cx))
		.test_support()
		.into_any_element()
}
