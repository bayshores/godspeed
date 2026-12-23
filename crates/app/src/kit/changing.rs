//! Parts that change with the space on a tab switch, by the layers of a `motion::words` change:
//! the newest in their place, and over them the ones they replace on their way out.

use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, TestSupportExt as _, Window, div, px};

use crate::kit::clipping;
use crate::kit::words::Words;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::words::{Layer, Mixed, Pace, SLIDE_DISTANCE, WordsChange};
use crate::motion::{self, Travel, inert, redraw_next_frame, seconds_since};

/// What a layer's parts are named in: the newest layer's, live, in the page; one a switch replaces
/// in a name of its own from the change that brought it, so no two parts of a frame share a name.
/// Words a layer on its way out draws go through `words`, which leaves them unnamed: old and new
/// words that cross where they stand lie over each other, which the layout gate would count as text
/// over text.
pub(crate) struct Named {
	pub(crate) live: bool,
	pub(crate) page: String,
}

impl Named {
	pub(crate) fn of<T>(page: &str, layer: &Layer<T>, live: bool) -> Named {
		let page = if live { page.to_owned() } else { format!("{page}-leaving-{}", layer.change) };
		Named { live, page }
	}

	/// `words` as this layer draws them: named `thing` in the page when live, unnamed when leaving.
	pub(crate) fn words(&self, words: Words, thing: &str) -> AnyElement {
		if self.live { words.named(&self.page, thing).into_any_element() } else { words.into_any_element() }
	}
}

/// Which way a place's old and new parts travel as they change.
#[derive(Clone, Copy)]
enum Slide {
	/// A tab's words: sideways.
	Across,
	/// Words that change where they stand: up, by this share of the picked distance.
	Up(f32),
}

/// One place of parts changing by `layers`: the newest in its place, the ones it replaces over it,
/// each moved sideways by its shift and faded. Only the newest answers the pointer: `build` makes
/// the others with their keys `leaving`, each named apart from `page`, and nothing else in them
/// takes a press, so a press on the newest's parts under them reaches those from the first frame.
pub(crate) fn changing<T>(page: &str, layers: &[Layer<T>], build: impl FnMut(&T, &Named) -> Option<AnyElement>) -> Div {
	slid(page, layers, Slide::Across, build)
}

fn slid<T>(page: &str, layers: &[Layer<T>], slide: Slide, mut build: impl FnMut(&T, &Named) -> Option<AnyElement>) -> Div {
	let last = layers.len().saturating_sub(1);
	// Up's box takes its width from its words, which is how it can hold the wider of two.
	let mut place = div().relative().when(matches!(slide, Slide::Across), |place| place.w_full());
	for (at, layer) in layers.iter().enumerate() {
		let Some(part) = build(&layer.words, &Named::of(page, layer, at == last)) else { continue };
		// Words that go up hold the box as wide as they are, drawn unseen with no height.
		if at != last
			&& matches!(slide, Slide::Up(_))
			&& let Some(strut) = build(&layer.words, &Named::of(page, layer, false))
		{
			place = place.child(div().h_0().whitespace_nowrap().invisible().child(strut));
		}
		let moved = div().w_full().opacity(layer.opacity).child(part);
		let moved = match (at == last, slide) {
			(true, Slide::Across) => moved.relative().left(px(layer.shift)),
			(true, Slide::Up(share)) => moved.relative().top(px(layer.shift * share)),
			(false, Slide::Across) => moved.absolute().top_0().left(px(layer.shift)).whitespace_nowrap(),
			(false, Slide::Up(share)) => moved.absolute().left_0().top(px(layer.shift * share)).whitespace_nowrap(),
		};
		place = place.child(moved);
	}
	place
}

/// A place of `words` that change where they stand, as a tab switch's words do but up: the old
/// travel up and fade while the new travel up from below to their place, together on the Zen
/// spring, so a count that turns is never empty for a frame. They travel the picked distance or
/// the place's own height, whichever is less, so a small place is never left near empty. Under
/// Reduce Motion nothing travels and they cross-fade where they stand. The box cuts them only at
/// its top and foot only because it is as wide as the wider of the old and the new words, so
/// neither is cut at the side. `id` names it in `page`.
pub(crate) fn crossing<T: Clone + PartialEq + 'static>(page: &str, id: &str, words: &T, build: impl FnMut(&T, &Named) -> Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let crossing = window.use_keyed_state(ElementId::Name(format!("{page}:{id}-crossing").into()), cx, |_, cx| (WordsChange::settled(words.clone()), cx.background_executor().now()));
	let (layers, moving) = crossing.update(cx, |(change, epoch): &mut (WordsChange<T>, Instant), cx| {
		if change.words() != words {
			change.go(words.clone(), 1., (cx.reduce_motion(), Pace::Zen), seconds_since(*epoch, cx), |left| left == words);
		}
		layers_now(change, *epoch, cx)
	});
	if moving {
		window.request_animation_frame();
	}
	// The height of the newest words as last drawn, kept without a redraw: a change reads it.
	let height = window.use_keyed_state(ElementId::Name(format!("{page}:{id}-height").into()), cx, |_, _| SLIDE_DISTANCE);
	let share = (*height.read(cx)).min(SLIDE_DISTANCE) / SLIDE_DISTANCE;
	let place = slid(page, &layers, Slide::Up(share), build).on_children_prepainted(move |children, _, cx| {
		if let Some(own) = children.last().map(|child| f32::from(child.size.height)).filter(|own| *own > 0.) {
			height.update(cx, |height, _| *height = own);
		}
	});
	clipping(place, &format!("{page}:{id}-slide")).test_support().into_any_element()
}

/// What `change`, its clock started at `epoch`, shows now, and whether it still runs.
pub(crate) fn layers_now<T: Clone>(change: &WordsChange<T>, epoch: Instant, cx: &App) -> (Vec<Layer<T>>, bool) {
	let now = seconds_since(epoch, cx);
	(change.layers(now), change.moving(now))
}

/// A pop-up's list that becomes another in place, from the `layers` of its change, `moving` while
/// it runs: the lists on their way out lie under the one coming in and take no press. `build` draws
/// one, ending every name in it with the tail it is given, so no name is drawn twice.
pub(crate) fn changing_list<T>((layers, moving): (Vec<Layer<T>>, bool), mut build: impl FnMut(&T, &str, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> Div {
	if moving {
		window.request_animation_frame();
	}
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative().w_full();
	for (at, list) in layers.iter().enumerate() {
		let shown = div().w_full().opacity(list.opacity);
		place = place.child(if at < last {
			let body = build(&list.words, &format!("-was{}", list.change), window, cx);
			inert(shown.absolute().top_0().left(px(list.shift))).child(body)
		} else {
			shown.relative().left(px(list.shift)).child(build(&list.words, "", window, cx))
		});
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
	following(page, name, target, layers, false, window, cx)
}

/// `with_the_words`, taking the target at once while `follows`: for what sizes parts that move by
/// themselves, so it never lags behind them.
fn following<T>(page: &str, name: &str, target: f32, layers: &[Layer<T>], follows: bool, window: &mut Window, cx: &mut App) -> f32 {
	let mv = if layers.len() > 1 || follows { Move::NONE } else { cx.look().moves.glide };
	let own = motion::to(format!("{page}-{name}"), target, mv, Travel::Place, window, cx);
	let mixed = window.use_keyed_state(ElementId::Name(format!("{page}:{name}-mixed").into()), cx, |_, _| Mixed::default());
	mixed.update(cx, |mixed, _| mixed.at(layers, own))
}

/// `content`, a place `changing` draws by `layers`, in a box named `name` as tall as the newest
/// layer's parts, by `with_the_words` (`follows` as it says): on a switch the box's edge cuts the parts
/// on their way out no sooner than they fade.
pub(crate) fn changing_box<T>(page: &str, name: &str, layers: &[Layer<T>], follows: bool, content: Div, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = window.use_keyed_state(ElementId::Name(format!("{page}:{name}-measured").into()), cx, |_, _| None::<f32>);
	// Rooms of their own size what it holds while `follows`, so the box takes the content's height
	// as laid out, with no frame of lag, rather than as measured on the frame before.
	let height = (*measured.read(cx)).map(|own| following(page, name, own, layers, follows, window, cx)).filter(|_| !(follows && layers.len() <= 1));
	let inner = div().w_full().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(own) = children.first().map(|child| f32::from(child.size.height)) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, _| *measured = Some(own));
			redraw_next_frame(window);
		}
	});
	clipping(div(), &format!("{page}:{name}"))
		.w_full()
		.flex_none()
		.when_some(height, |boxed, height| boxed.h(px(height)))
		.child(inner.child(content))
		.test_support()
		.into_any_element()
}
