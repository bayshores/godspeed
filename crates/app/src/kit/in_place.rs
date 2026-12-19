//! Words that change where they stand (a step's label, a "Step N" head, a count): the new ones fade
//! in over the old ones as these fade out, on the look's key move, with nothing traveling. Both are
//! drawn on every frame (`motion/words.rs`), so no frame is empty. Under Reduce Motion the fade is
//! brief.

use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Window, div};

use crate::kit::words::Words;
use crate::look::ActiveLook as _;
use crate::motion::seconds_since;
use crate::motion::words::{Pace, WordsChange};

/// What a place of changing words has shown, and where its clock starts.
struct Slot<T> {
	change: WordsChange<T>,
	epoch: Instant,
}

/// `now` drawn by `build`, named `page:thing`, the place's own state kept under `id`. When `now`
/// differs from what the place showed, the old words stay under the new ones while they cross-fade.
/// The old copy is left unnamed, so no two words of a frame share a name or a place for the layout
/// gate. A change while one runs carries on from what was drawn, and a change back turns back.
pub(crate) fn in_place<T: Clone + PartialEq + 'static>(id: &str, (page, thing): (&str, &str), now: T, build: impl Fn(&T) -> Words, window: &mut Window, cx: &mut App) -> AnyElement {
	let slot: Entity<Slot<T>> = window.use_keyed_state(ElementId::Name(format!("in-place:{id}").into()), cx, |_, cx| Slot { change: WordsChange::settled(now.clone()), epoch: cx.background_executor().now() });
	let pace = Pace::Along(cx.look().moves.key, |along| along);
	let (layers, moving) = slot.update(cx, |slot, cx| {
		let at = seconds_since(slot.epoch, cx);
		if *slot.change.words() != now {
			slot.change.go(now.clone(), 0., (cx.reduce_motion(), pace), at, |left| *left == now);
		}
		(slot.change.layers(at), slot.change.moving(at))
	});
	if moving {
		window.request_animation_frame();
	}
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative();
	for (at, layer) in layers.iter().enumerate() {
		let words = build(&layer.words);
		let shown = div().opacity(layer.opacity);
		place = place.child(if at == last { shown.child(words.named(page, thing)) } else { shown.absolute().top_0().left_0().w_full().child(words) });
	}
	place.into_any_element()
}
