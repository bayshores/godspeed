//! A chip that names a thing: a small rounded tonal block whose
//! words wrap, ending closer to its edge when a remove key ends it.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Hsla, SharedString, px};

use super::keys::{Key, KeyKind};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::{ctl, pixel};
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
