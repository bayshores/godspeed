//! Parts that change with the space on a tab switch, by the layers of a `motion::words` change:
//! the newest in their place, and over them the ones they replace on their way out.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, TestSupportExt as _, Window, div, px};

use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::words::{Layer, Mixed};
use crate::motion::{self, Travel, redraw_next_frame};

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
/// each moved sideways by its shift and faded. Only the newest answers the pointer: `build` makes
/// the others with their keys `leaving`, each named apart from `page`, and nothing else in them
/// takes a press, so a press on the newest's parts under them reaches those from the first frame.
pub(crate) fn changing<T>(page: &str, layers: &[Layer<T>], mut build: impl FnMut(&T, &Named) -> Option<AnyElement>) -> Div {
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative().w_full();
	for (at, layer) in layers.iter().enumerate() {
		let Some(part) = build(&layer.words, &Named::of(page, layer, at == last)) else { continue };
		let moved = div().w_full().opacity(layer.opacity).child(part);
		place = place.child(if at == last { moved.relative().left(px(layer.shift)) } else { moved.absolute().top_0().left(px(layer.shift)).whitespace_nowrap() });
	}
	place
}

/// The newest of `layers` alone, for a place that shows only what is live.
pub(crate) fn newest<T>(layers: &[Layer<T>]) -> &[Layer<T>] {
	layers.split_last().map_or(layers, |(last, _)| std::slice::from_ref(last))
}

/// As `changing`, but when every layer's parts are the same as the newest's by `same`, they hold
/// still: the newest is drawn alone, at rest.
pub(crate) fn changing_unless_same<T: Clone>(page: &str, layers: &[Layer<T>], same: impl Fn(&T, &T) -> bool, build: impl FnMut(&T, &Named) -> Option<AnyElement>) -> Div {
	match layers.split_last() {
		Some((newest, leaving)) if !leaving.is_empty() && leaving.iter().all(|layer| same(&layer.words, &newest.words)) => {
			changing(page, &[Layer { opacity: 1., shift: 0., ..newest.clone() }], build)
		}
		_ => changing(page, layers, build),
	}
}

/// A value of `page` named `name` on its way to `target`: it glides on a resting page, and on a tab
/// switch it moves with the switch's words from the value each space's words had, so what it sizes
/// moves as one with them.
pub(crate) fn with_the_words<T>(page: &str, name: &str, target: f32, layers: &[Layer<T>], window: &mut Window, cx: &mut App) -> f32 {
	let mv = if layers.len() > 1 { Move::NONE } else { cx.look().moves.glide };
	let own = motion::to(format!("{page}-{name}"), target, mv, Travel::Place, window, cx);
	let mixed = window.use_keyed_state(ElementId::Name(format!("{page}:{name}-mixed").into()), cx, |_, _| Mixed::default());
	mixed.update(cx, |mixed, _| mixed.at(layers, own))
}

/// `content`, a place `changing` draws by `layers`, in a box named `name` as tall as the newest
/// layer's parts, by `with_the_words`: on a switch the box's edge cuts the parts on their way out no
/// sooner than they fade.
pub(crate) fn changing_box<T>(page: &str, name: &str, layers: &[Layer<T>], content: Div, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = window.use_keyed_state(ElementId::Name(format!("{page}:{name}-measured").into()), cx, |_, _| None::<f32>);
	let height = (*measured.read(cx)).map(|own| with_the_words(page, name, own, layers, window, cx));
	let inner = div().w_full().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(own) = children.first().map(|child| f32::from(child.size.height)) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, _| *measured = Some(own));
			redraw_next_frame(window);
		}
	});
	div()
		.id(ElementId::Name(format!("{page}:{name}").into()))
		.w_full()
		.flex_none()
		.overflow_hidden()
		.when_some(height, |boxed, height| boxed.h(px(height)))
		.child(inner.child(content))
		.test_support()
		.into_any_element()
}
