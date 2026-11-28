//! The sliding fill: a list's picked row or tab has one fill behind the list, which slides to the
//! next pick with the look's fill move. The list's children are measured as they are laid out, so
//! the fill follows a change of layout one frame later. A fill that had nothing picked before is
//! drawn at once where it lands.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, Window, div};

use super::{Travel, to};
use crate::look::ActiveLook as _;

/// `list` with a fill in `tone` behind its child `picked`. The list's first child must sit at its
/// top left, since the others are measured from it.
pub(crate) fn sliding(id: &str, list: Div, picked: Option<usize>, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name(format!("fill:{id}").into());
	let (radius, mv) = (cx.look().tokens.radius.key, cx.look().moves.fill);
	let (fill, measured) = window.with_element_namespace(id.clone(), |window| {
		let measured = window.use_keyed_state("measured", cx, |_, _| Vec::<Bounds<Pixels>>::new());
		let target = picked.and_then(|at| measured.read(cx).get(at).copied());
		let fill = target.map(|target| {
			let at = to("slide", target, mv, Travel::Place, window, cx);
			div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height).rounded(radius).bg(tone)
		});
		(fill, measured)
	});
	let list = list.on_children_prepainted(move |children, _, cx| {
		let Some(first) = children.first().map(|child| child.origin) else { return };
		let children: Vec<Bounds<Pixels>> = children.iter().map(|child| Bounds { origin: child.origin - first, size: child.size }).collect();
		if *measured.read(cx) != children {
			measured.update(cx, |measured, cx| {
				*measured = children;
				cx.notify();
			});
		}
	});
	div().id(id).relative().children(fill).child(list).into_any_element()
}
