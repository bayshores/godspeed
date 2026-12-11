//! A chip that names a thing: a small rounded tonal block whose
//! words wrap, ending closer to its edge when a remove key ends it.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Hsla, SharedString, div, px};

use super::keys::{Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::{ctl, pixel};
use crate::derive::settings_agent::saved_day_label;
use crate::look::ActiveLook as _;

/// An item chip's sides: its words' start, its end, and above and below.
const START: f32 = 12.;
const END: f32 = 6.;
pub(crate) const ABOVE: f32 = 4.;
/// Where the × at a chip's end draws: in a 24-point square before the chip's end.
const CROSS_SLOT: f32 = 24.;

/// An item chip on `fill`, its parts in a row 8 px apart.
pub(crate) fn item_chip(fill: Hsla) -> Div {
	h_flex().relative().max_w_full().min_h(px(32.)).items_center().gap(px(8.)).pl(px(START)).pr(px(END)).py(px(ABOVE)).child(pixel::notched_backdrop(fill, None))
}

/// "Saved by" and who saved the rule, after a rule's words. Its day shows on hover.
pub(crate) fn saved_by(page: &str, words: &str, tip: &str, teacher: &str, iso: &str, ink: Hsla) -> AnyElement {
	let day = SharedString::from(saved_day_label(iso));
	div()
		.id(ctl(page, tip))
		.flex_none()
		.child(Words::new(format!("Saved by {teacher}"), Role::Ui, ink).named(page, words))
		.tooltip(move |window, cx| super::words::tip(day.clone(), window, cx))
		.into_any_element()
}

/// The × that ends an item chip and removes it, drawn in `ink`. Its glyph keeps its small square,
/// and it answers across the chip's whole height and a key's width: the square widens evenly over
/// the room before it and the chip's end, so the chip looks as it did.
pub(crate) fn remove_key(page: &str, thing: &str, tip: impl Into<SharedString>, ink: Hsla, cx: &App) -> Key {
	let wide = f32::from(cx.look().tokens.size.key);
	let reach = (wide - CROSS_SLOT) / 2.;
	let tip = tip.into();
	Key::new(ctl(page, thing), KeyKind::Row)
		.list_row()
		.held(px(ABOVE))
		.w(px(wide))
		.mx(px(-reach))
		.justify_center()
		.tip(tip.clone())
		.aria_label(tip)
		.child(PixelIcon::new(PixelGlyph::Close).color(ink))
}
