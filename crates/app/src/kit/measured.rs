//! A part drawn at its whole height, which is written down after each layout so the parts laid
//! out before it can take that height on the next frame.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, div};

/// `part` at its whole height, which is written to `part_h` after each layout.
pub(crate) fn measured(part: AnyElement, part_h: Entity<Option<f32>>) -> AnyElement {
	v_flex()
		.w_full()
		.child(div().flex_none().w_full().child(part))
		.on_children_prepainted(move |children, window, cx| {
			let Some(drawn) = children.first().map(|part| f32::from(part.size.height)) else { return };
			if *part_h.read(cx) != Some(drawn) {
				part_h.update(cx, |part_h, _| {
					*part_h = Some(drawn);
				});
				crate::motion::redraw_next_frame(window);
			}
		})
		.into_any_element()
}
