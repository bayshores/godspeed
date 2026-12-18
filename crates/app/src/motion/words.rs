//! How a page's words change when a tab switch brings another space's: the old words travel 24 out
//! and fade while the new ones travel 24 in from the same side, together, on the Zen spring. Under
//! Reduce Motion they cross-fade in 0.1 s and nothing travels. Every layer is drawn on every frame
//! of the change, so no frame is empty, and a switch while one runs carries each layer on from where
//! it was drawn: words switched back to before they are gone turn back. Parts the same on both pages
//! are not words here and hold still.

use super::easing;
use super::spring::{ZEN, ZEN_SETTLE};
use crate::look::moves::Move;

/// How far the words travel, in points.
pub(crate) const SLIDE_DISTANCE: f32 = 24.;
const REDUCED_CROSS: f64 = 0.1;

/// One set of words at a moment: whose, how opaque, how far from its place along the change's way,
/// in points, and the change that brought them (0 for the first), which keeps their parts' names
/// apart from every other layer's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layer<T> {
	pub(crate) words: T,
	pub(crate) opacity: f32,
	pub(crate) shift: f32,
	pub(crate) change: u32,
}

/// One value of a page over a change's layers, such as how far a part shows: the newest words give
/// their own value, and words a change sent away keep the value they had on their last frame as the
/// newest, mid-glide or not, so a change carries on from what was drawn. Values mixed over the same
/// layers move as one.
#[derive(Default)]
pub(crate) struct Mixed {
	/// The newest words' change, and their own value on the last frame.
	newest: Option<(u32, f32)>,
	/// The value each layer on its way out had as the newest, by its change.
	kept: Vec<(u32, f32)>,
}

impl Mixed {
	/// The value to draw: each layer's value weighted by how opaque it is, `own` the newest's.
	pub(crate) fn at<T>(&mut self, layers: &[Layer<T>], own: f32) -> f32 {
		let Some((newest, leaving)) = layers.split_last() else { return own };
		if let Some(was) = self.newest.filter(|(change, _)| *change != newest.change) {
			self.kept.push(was);
		}
		self.newest = Some((newest.change, own));
		self.kept.retain(|(change, _)| leaving.iter().any(|layer| layer.change == *change));
		let (mut all, mut sum) = (newest.opacity, newest.opacity * own);
		for layer in leaving {
			if let Some((_, value)) = self.kept.iter().find(|(change, _)| *change == layer.change) {
				all += layer.opacity;
				sum += layer.opacity * value;
			}
		}
		// The first frame of a change can draw every layer clear; the newest words decide then.
		if all <= f32::EPSILON { own } else { sum / all }
	}
}

/// Words on their way out, from how they were drawn when a switch sent them.
struct Leaving<T> {
	words: T,
	change: u32,
	opacity: f32,
	shift: f32,
	start: f64,
	/// 1 when the words that replace them come from the right, -1 from the left.
	way: f32,
	reduced: bool,
	/// The pace of the change that sent them.
	pace: Pace,
}

/// The words shown, when the change that brought them began, how opaque and how far from their
/// place they came in from, and the words on their way out.
pub(crate) struct WordsChange<T> {
	leaving: Vec<Leaving<T>>,
	to: T,
	change: u32,
	start: f64,
	from: (f32, f32),
	reduced: bool,
	pace: Pace,
}

/// How a change runs while motion is not reduced.
#[derive(Clone, Copy)]
pub(crate) enum Pace {
	/// On the Zen spring: a tab switch's words.
	Zen,
	/// On a move, how far along it is reshaped by a function that keeps 0 and 1: the words of a
	/// switch whose layout travels change as its parts go (`pages::space_page`). It reshapes in
	/// double precision, so a share a step from 0 or 1 is still told from it.
	Along(Move, fn(f64) -> f64),
}

impl Pace {
	fn seconds(self, reduced: bool) -> f64 {
		match (reduced, self) {
			(true, _) => REDUCED_CROSS,
			(false, Pace::Zen) => ZEN_SETTLE.as_secs_f64(),
			(false, Pace::Along(mv, _)) => mv.length.as_secs_f64(),
		}
	}

	/// How far along a change that began `t` ago is, 0 to 1.
	fn along(self, t: f64, reduced: bool) -> f64 {
		let length = self.seconds(reduced);
		if t >= length {
			return 1.;
		}
		let t = t.max(0.);
		match (reduced, self) {
			(true, _) => t / length,
			(false, Pace::Zen) => ZEN.share(t),
			(false, Pace::Along(mv, shape)) => shape(f64::from(easing(mv.curve).sample((t / length) as f32))),
		}
	}
}

impl<T> Leaving<T> {
	/// How opaque the words are at `now`, and how far from their place.
	fn drawn(&self, now: f64) -> (f32, f32) {
		let e = self.pace.along(now - self.start, self.reduced);
		let shift = if self.reduced { self.shift } else { self.shift - e as f32 * self.way * SLIDE_DISTANCE };
		// What is left of it is taken in double precision, so its last sliver is still drawn.
		((f64::from(self.opacity) * (1. - e)) as f32, shift)
	}
}

impl<T: Clone> WordsChange<T> {
	pub(crate) fn settled(words: T) -> Self {
		Self { leaving: Vec::new(), to: words, change: 0, start: f64::NEG_INFINITY, from: (0., 0.), reduced: false, pace: Pace::Zen }
	}

	/// Words that come where none were shown, as a change brings them in, with none leaving.
	pub(crate) fn coming(words: T, way: f32, (reduced, pace): (bool, Pace), now: f64) -> Self {
		Self { leaving: Vec::new(), to: words, change: 0, start: now, from: (0., way * SLIDE_DISTANCE), reduced, pace }
	}

	/// Changes to `to`: the words shown leave from where they are drawn now, and words already on
	/// their way out go on as they were, each at its own pace. Words on their way out that `back`
	/// names, the same as `to`, turn back from where they are drawn, so none are drawn twice.
	pub(crate) fn go(&mut self, to: T, way: f32, (reduced, pace): (bool, Pace), now: f64, back: impl Fn(&T) -> bool) {
		let (opacity, shift) = self.entering(now);
		self.leaving.retain(|layer| now - layer.start < layer.pace.seconds(layer.reduced));
		let from = match self.leaving.iter().position(|layer| back(&layer.words)) {
			Some(at) => self.leaving.remove(at).drawn(now),
			None => (0., way * SLIDE_DISTANCE),
		};
		let words = std::mem::replace(&mut self.to, to);
		self.leaving.push(Leaving { words, change: self.change, opacity, shift, start: now, way, reduced, pace });
		self.change += 1;
		(self.start, self.from, self.reduced, self.pace) = (now, from, reduced, pace);
	}

	/// The words shown, or on their way in.
	pub(crate) fn words(&self) -> &T {
		&self.to
	}

	/// The same words, newer (a reread of the same space): no change starts.
	pub(crate) fn renew(&mut self, to: T) {
		self.to = to;
	}

	pub(crate) fn moving(&self, now: f64) -> bool {
		now - self.start < self.pace.seconds(self.reduced) || self.leaving.iter().any(|layer| now - layer.start < layer.pace.seconds(layer.reduced))
	}

	/// How far the change that brought the words shown has gone at `now`, 0 to 1, from wherever
	/// they were drawn as it began.
	pub(crate) fn along(&self, now: f64) -> f64 {
		self.pace.along(now - self.start, self.reduced)
	}

	/// How opaque the words shown are at `now`, and how far from their place.
	fn entering(&self, now: f64) -> (f32, f32) {
		let e = self.along(now);
		let (opacity, shift) = self.from;
		((f64::from(opacity) + (1. - f64::from(opacity)) * e) as f32, if self.reduced { 0. } else { (1. - e) as f32 * shift })
	}

	/// What shows at `now`, the words shown last so they are drawn on top.
	pub(crate) fn layers(&self, now: f64) -> Vec<Layer<T>> {
		let out = self.leaving.iter().filter(|layer| now - layer.start < layer.pace.seconds(layer.reduced)).map(|layer| {
			let (opacity, shift) = layer.drawn(now);
			Layer { words: layer.words.clone(), opacity, shift, change: layer.change }
		});
		let (opacity, shift) = self.entering(now);
		out.chain(std::iter::once(Layer { words: self.to.clone(), opacity, shift, change: self.change })).collect()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn change() -> WordsChange<&'static str> {
		let mut change = WordsChange::settled("Math");
		change.go("Spanish", 1., (false, Pace::Zen), 0., |left| *left == "Spanish");
		change
	}

	fn layer(words: &'static str, opacity: f32, change: u32) -> Layer<&'static str> {
		Layer { words, opacity, shift: 0., change }
	}

	fn near(value: f32, to: f32) -> bool {
		(value - to).abs() < 1e-5
	}

	#[test]
	fn a_change_carries_a_mixed_value_on_from_where_it_was_drawn() {
		let mut mixed = Mixed::default();
		assert!(near(mixed.at(&[layer("Math", 1., 0)], 0.5), 0.5));
		// The change's first frame draws the value drawn last: the new words are still clear.
		assert!(near(mixed.at(&[layer("Math", 1., 0), layer("Spanish", 0., 1)], 1.), 0.5));
		assert!(near(mixed.at(&[layer("Math", 0.5, 0), layer("Spanish", 0.5, 1)], 1.), 0.75));
		assert!(near(mixed.at(&[layer("Spanish", 1., 1)], 1.), 1.));
	}

	#[test]
	fn a_second_change_keeps_each_layers_own_value() {
		let mut mixed = Mixed::default();
		mixed.at(&[layer("Math", 1., 0)], 0.);
		mixed.at(&[layer("Math", 1., 0), layer("Spanish", 0., 1)], 1.);
		assert!(near(mixed.at(&[layer("Math", 0.6, 0), layer("Spanish", 0.4, 1)], 1.), 0.4));
		// Spanish leaves with its own value, 1, not the 0.4 drawn, so nothing jumps.
		assert!(near(mixed.at(&[layer("Math", 0.6, 0), layer("Spanish", 0.4, 1), layer("Art", 0., 2)], 0.), 0.4));
	}

	#[test]
	fn values_mixed_over_the_same_layers_move_as_one() {
		let (mut room, mut part) = (Mixed::default(), Mixed::default());
		room.at(&[layer("Math", 1., 0)], 160.);
		part.at(&[layer("Math", 1., 0)], 0.);
		for step in 0..=10u8 {
			let e = f32::from(step) / 10.;
			let layers = [layer("Math", 1. - e, 0), layer("Spanish", e, 1)];
			let (room_at, part_at) = (room.at(&layers, 0.), part.at(&layers, 1.));
			assert!(near((160. - room_at) / 160., part_at), "{e}: the room is {room_at} and the part {part_at}");
		}
	}

	#[test]
	fn a_change_on_a_move_runs_its_length_on_its_curve_reshaped() {
		let mv = Move::ms(400, crate::look::moves::Curve::Linear);
		let mut change = WordsChange::settled("Math");
		change.go("Spanish", 1., (false, Pace::Along(mv, |along| along * along)), 0., |left| *left == "Spanish");
		let newest = |at: f64| change.layers(at).last().map(|layer| layer.opacity).unwrap_or_default();
		assert!(near(newest(0.2), 0.25), "half way along, the shape draws a quarter: {}", newest(0.2));
		assert!(change.moving(0.39) && !change.moving(0.4));
		assert_eq!(change.layers(0.4).len(), 1);
	}

	#[test]
	fn no_frame_of_a_change_is_empty() {
		let change = change();
		let least = (0..60).map(|step| change.layers(f64::from(step) / 120.).iter().map(|layer| layer.opacity).sum::<f32>()).fold(f32::MAX, f32::min);
		assert!(least >= 0.5, "{least}");
	}

	#[test]
	fn old_and_new_move_the_same_way_at_once_and_rest_after_a_third_of_a_second() {
		let change = change();
		let layers = change.layers(0.08);
		assert_eq!((layers[0].words, layers[1].words), ("Math", "Spanish"));
		assert!(layers[0].shift < 0. && layers[1].shift > 0., "{layers:?}");
		assert!(layers.iter().all(|layer| layer.opacity > 0.2));
		assert!(change.moving(0.3) && !change.moving(0.34));
		assert_eq!(change.layers(0.34), vec![Layer { words: "Spanish", opacity: 1., shift: 0., change: 1 }]);
	}

	#[test]
	fn under_reduce_motion_nothing_travels_and_the_fade_takes_a_tenth_of_a_second() {
		let mut change = WordsChange::settled("Math");
		change.go("Spanish", -1., (true, Pace::Zen), 0., |left| *left == "Spanish");
		assert!(change.layers(0.05).iter().all(|layer| layer.shift == 0.));
		assert!(!change.moving(0.1));
	}

	#[test]
	fn a_second_change_mid_slide_carries_every_layer_on_from_where_it_was_drawn() {
		let mut change = WordsChange::settled("Math");
		change.go("Spanish", 1., (false, Pace::Zen), 0., |left| *left == "Spanish");
		let before = change.layers(0.1);
		change.go("Art", 1., (false, Pace::Zen), 0.1, |left| *left == "Art");
		let after = change.layers(0.1);
		for layer in &before {
			let same = after.iter().find(|drawn| drawn.words == layer.words);
			assert!(
				same.is_some_and(|same| (same.opacity - layer.opacity).abs() < 0.02 && (same.shift - layer.shift).abs() < 0.5),
				"a layer jumped at the second change: {before:?} then {after:?}"
			);
		}
		let mut last = after;
		for step in 1..60 {
			let now = 0.1 + f64::from(step) / 120.;
			let drawn = change.layers(now);
			for layer in &drawn {
				if let Some(was) = last.iter().find(|was| was.words == layer.words) {
					assert!((was.opacity - layer.opacity).abs() < 0.2 && (was.shift - layer.shift).abs() < 5., "{} jumped at {now}: {was:?} to {layer:?}", layer.words);
				}
			}
			last = drawn;
		}
	}

	#[test]
	fn newer_words_of_the_same_space_start_no_change() {
		let mut change = WordsChange::settled("Math");
		change.renew("Math, reread");
		assert!(!change.moving(0.));
		assert_eq!(change.layers(0.).len(), 1);
	}

	#[test]
	fn words_switched_back_to_before_they_are_gone_turn_back_and_are_drawn_once() {
		let mut change = change();
		let before = change.layers(0.05);
		change.go("Math", -1., (false, Pace::Zen), 0.05, |left| *left == "Math");
		let mut last = change.layers(0.05);
		for layer in &before {
			let same = last.iter().find(|drawn| drawn.words == layer.words);
			assert!(same.is_some_and(|same| near(same.opacity, layer.opacity) && (same.shift - layer.shift).abs() < 0.01), "a layer jumped as the switch turned back: {before:?} then {last:?}");
		}
		for step in 1..60 {
			let now = 0.05 + f64::from(step) / 120.;
			let drawn = change.layers(now);
			assert_eq!(drawn.iter().filter(|layer| layer.words == "Math").count(), 1, "Math is drawn twice at {now}: {drawn:?}");
			for layer in &drawn {
				if let Some(was) = last.iter().find(|was| was.words == layer.words) {
					assert!((was.opacity - layer.opacity).abs() < 0.2 && (was.shift - layer.shift).abs() < 5., "{} jumped at {now}: {was:?} to {layer:?}", layer.words);
				}
			}
			last = drawn;
		}
		assert_eq!(change.layers(1.), vec![Layer { words: "Math", opacity: 1., shift: 0., change: 2 }]);
	}
}
