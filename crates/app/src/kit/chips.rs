//! A chip that names a thing (`chip(tone, "item")` in `ui/chip.ts`): a small notched block whose
//! words wrap, ending closer to its edge when a remove key ends it.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Div, Hsla, px};

use super::pixel;

/// An item chip on `fill`, its parts in a row 8 px apart.
pub(crate) fn item_chip(fill: Hsla) -> Div {
	h_flex().relative().max_w_full().min_h(px(32.)).items_center().gap(px(8.)).pl(px(12.)).pr(px(6.)).py(px(4.)).child(pixel::notched_backdrop(fill, None))
}
