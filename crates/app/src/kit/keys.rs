//! Keys. A flat row key has no fill at rest, the look's hover fill under the pointer and its
//! selected fill while it is the place you are.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, ElementId, Hsla, Pixels, Stateful, div};

use crate::look::ActiveLook as _;

/// A row key `height` tall; `selected` is the fill while it is picked, if it is.
pub(crate) fn flat_row(id: ElementId, height: Pixels, selected: Option<Hsla>, cx: &App) -> Stateful<Div> {
	let tokens = &cx.look().tokens;
	let (hover, pressed) = (tokens.surface.hover, tokens.surface.selected);
	let row = div().id(id).flex().items_center().flex_none().h(height).rounded(tokens.radius.key).cursor_pointer();
	match selected {
		Some(fill) => row.bg(fill),
		None => row.hover(move |style| style.bg(hover)).active(move |style| style.bg(pressed)),
	}
}
