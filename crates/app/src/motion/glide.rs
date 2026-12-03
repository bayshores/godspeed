//! The height glide: a box whose content grows or shrinks glides to its new height with the look's
//! glide move, since gpui does not move a size to an automatic one. The content is measured as it
//! is laid out, so the glide starts one frame after the change; before its first measure the box
//! takes the content's own height.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div};

use super::{Travel, to};
use crate::look::ActiveLook as _;

/// `content` in a box named `id` that glides to its height.
pub(crate) fn glide(id: &str, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("glide:{id}").into());
	let mv = cx.look().moves.glide;
	let (height, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| None::<Pixels>);
		let height = (*measured.read(cx)).map(|target| to("height", target, mv, Travel::Place, window, cx));
		(height, measured)
	});
	// Neither part shrinks to the box, so the content is measured at its own height.
	let inner = div().flex_none().on_children_prepainted(move |children, _, cx| {
		let Some(own) = children.first().map(|child| child.size.height) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, cx| {
				*measured = Some(own);
				cx.notify();
			});
		}
	});
	let outer = div().id(id).overflow_hidden();
	outer.when_some(height, |outer, height| outer.h(height)).child(inner.child(div().flex_none().child(content))).test_support().into_any_element()
}
