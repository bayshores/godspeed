//! Parts that change with the space on a tab switch, by the layers of a `motion::words` change:
//! the newest in their place, and over them the ones they replace on their way out.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, div, px};

use crate::motion::inert;
use crate::motion::words::Layer;

/// What a layer's parts are named in: the newest layer's, live, in the page; one a switch replaces
/// in a name of its own from the change that brought it, so no two parts of a frame share a name.
pub(crate) struct Named {
	pub(crate) live: bool,
	pub(crate) page: String,
}

impl Named {
	pub(crate) fn of<T>(page: &str, layer: &Layer<T>, live: bool) -> Named {
		let page = if live { page.to_owned() } else { format!("{page}-leaving-{}", layer.change) };
		Named { live, page }
	}
}

/// One place of parts changing by `layers`: the newest in its place, the ones it replaces over it,
/// each moved sideways by its shift and faded. Only the newest answers the pointer; `build` makes
/// the others with no keys, each named apart from `page`.
pub(crate) fn changing<T>(page: &str, layers: &[Layer<T>], mut build: impl FnMut(&T, &Named) -> Option<AnyElement>) -> Div {
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative().w_full();
	for (at, layer) in layers.iter().enumerate() {
		let Some(part) = build(&layer.words, &Named::of(page, layer, at == last)) else { continue };
		let moved = div().w_full().opacity(layer.opacity).child(part);
		place = place.child(if at == last {
			moved.relative().left(px(layer.shift))
		} else {
			inert(moved.absolute().top_0().left(px(layer.shift)).whitespace_nowrap())
		});
	}
	place
}
