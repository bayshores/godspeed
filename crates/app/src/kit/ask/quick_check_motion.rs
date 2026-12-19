//! How a Quick check's parts change: a choice's fill glides to its next color, a verdict opens its
//! room and then rises in, and the count of "1 of 3" changes by one set of words fading in as the
//! other fades out, so no frame of it is empty.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, Window, div};

use super::PAGE;
use crate::kit::changing::Named;
use crate::kit::rise_in::rise_in_room;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::tint::mix;
use crate::motion::glide::glide_in;
use crate::motion::moment::Moment;
use crate::motion::words::{Pace, WordsChange};
use crate::motion::{Travel, seconds_since};

/// A choice's fill on its way from `from` to `target`, started when `since`.
#[derive(Clone, Copy)]
struct Filling {
	from: Hsla,
	target: Hsla,
	since: Moment,
}

/// The color of the choice named `id` now. It rests at `target`; a new `target` is reached on the
/// look's key move from where the fill was drawn, and a choice drawn for the first time starts at
/// `start`, the fill it had as the part it replaces.
pub(super) fn fill(id: &str, (start, target): (Hsla, Hsla), window: &mut Window, cx: &mut App) -> Hsla {
	let key = cx.look().moves.key;
	let state = window.use_keyed_state(ElementId::Name(format!("quick-fill:{id}").into()), cx, |_, cx| Filling { from: start, target, since: Moment::now(cx) });
	let mut now = *state.read(cx);
	if now.target != target {
		let here = mix(now.from, now.target, now.since.at(key, Duration::ZERO, Travel::Tone, window, cx));
		now = Filling { from: here, target, since: Moment::now(cx) };
		state.update(cx, |state, _| *state = now);
	}
	mix(now.from, now.target, now.since.at(key, Duration::ZERO, Travel::Tone, window, cx))
}

/// `part`, named `id`, as it comes into a card that is open: its room glides open and, once it is
/// open, the part rises in.
pub(super) fn arriving(id: &str, part: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let began = Moment::first_drawn(ElementId::Name(format!("quick-arrive:{id}").into()), window, cx);
	let rising = rise_in_room(div().w_full().child(part), began, window, cx);
	glide_in(&format!("quick:{id}"), true, rising, window, cx)
}

/// What the count shows, and how it came to: the words it changed from fade out as the new ones
/// fade in, in the same place.
struct Counted {
	change: WordsChange<SharedString>,
	epoch: Instant,
}

/// The count `words` ("2 of 3"), named `quick-count` in the page, in `tone`.
pub(super) fn count(words: SharedString, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let mv = cx.look().moves.key;
	let state = window.use_keyed_state(ElementId::Name("quick-count".into()), cx, |_, cx| Counted { change: WordsChange::settled(words.clone()), epoch: cx.background_executor().now() });
	let now = seconds_since(state.read(cx).epoch, cx);
	if *state.read(cx).change.words() != words {
		let reduced = cx.reduce_motion();
		let next = words.clone();
		state.update(cx, |state, _| state.change.go(words, 0., (reduced, Pace::Along(mv, |along| along)), now, move |left| *left == next));
	}
	let change = &state.read(cx).change;
	if change.moving(now) {
		window.request_animation_frame();
	}
	let layers = change.layers(now);
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative().flex_none();
	for (at, layer) in layers.iter().enumerate() {
		let named = Named::of(PAGE, layer, at == last);
		let part = div().opacity(layer.opacity).child(Words::new(layer.words.clone(), Role::Count, tone).named(&named.page, "quick-count"));
		place = place.child(if at == last { part } else { part.absolute().top_0().left_0() });
	}
	place.into_any_element()
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, VisualTestContext, black, white};

	use super::*;
	use crate::look::{Look, quiet};

	struct Probe {
		target: Hsla,
		drawn: Hsla,
	}

	impl Render for Probe {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.drawn = fill("probe", (black(), self.target), window, cx);
			div()
		}
	}

	/// One frame of a 120 Hz screen later, the lightness of what the probe draws.
	fn lightness_after_a_frame(view: &gpui_kit::Entity<Probe>, cx: &mut VisualTestContext) -> f32 {
		cx.executor().advance_clock(Duration::from_micros(8_333));
		cx.update(|window, cx| {
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx)
		});
		cx.update(|_, cx| view.read(cx).drawn.l)
	}

	/// A fill sent to a new color reaches it over several frames, by no more than a tenth of the
	/// way in one, and one sent back on the way turns from the color it was drawn in.
	#[gpui_kit::test]
	fn a_fill_glides_to_its_new_color_and_turns_back_from_where_it_is_drawn(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None }));
		let (view, cx) = cx.add_window_view(|_, _| Probe { target: black(), drawn: black() });
		let at_rest = lightness_after_a_frame(&view, cx);
		assert_eq!(at_rest, 0.);
		view.update(cx, |probe, cx| {
			probe.target = white();
			cx.notify();
		});
		let mut seen = vec![at_rest];
		for _ in 0..12 {
			seen.push(lightness_after_a_frame(&view, cx));
		}
		let turned = *seen.last().unwrap();
		assert!(turned > 0.2 && turned < 0.95, "the fill is at {turned} part way");
		view.update(cx, |probe, cx| {
			probe.target = black();
			cx.notify();
		});
		for _ in 0..60 {
			seen.push(lightness_after_a_frame(&view, cx));
		}
		let worst = seen.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0., f32::max);
		assert!(worst <= 0.1, "the fill changed by {worst} in one frame: {seen:?}");
		assert!(seen.iter().filter(|level| **level > 0.05 && **level < 0.95).count() >= 15, "the fill was between its colors on too few frames: {seen:?}");
		assert_eq!(seen.last(), Some(&0.), "the fill did not come back to its color");
	}
}
