//! A value that springs toward a target. A new target is taken from where the value is and at the
//! speed it has, so an interrupted move never snaps. Time is in seconds, as the caller counts it.

use std::time::Duration;

/// A spring as SwiftUI names it: `response` is the seconds of one swing; `damping` 1 settles
/// without overshoot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spring {
	pub(crate) response: f64,
	pub(crate) damping: f64,
}

/// The Zen browser's spring: critically damped, one swing in 0.30 s, so a move is about done in a
/// quarter second. The top bar's lit glass glides on it and its tiles travel on it.
pub(crate) const ZEN: Spring = Spring { response: 0.30, damping: 1. };
/// The Zen spring is within 1% of its target after 330 ms.
pub(crate) const ZEN_SETTLE: Duration = Duration::from_millis(330);

impl Spring {
	/// How far a move from rest has come `elapsed` seconds after it began, 0 to 1, for a move that
	/// starts on a moment rather than a target. Every spring the app uses settles without
	/// overshoot (`damping` 1), whose way has this closed form.
	pub(crate) fn share(self, elapsed: f64) -> f64 {
		let x = std::f64::consts::TAU / self.response * elapsed.max(0.);
		1. - (1. + x) * (-x).exp()
	}
}

/// Seconds from `epoch` to `now`: the time a `Channel` counts in.
pub(crate) fn seconds_between(epoch: std::time::Instant, now: std::time::Instant) -> f64 {
	now.saturating_duration_since(epoch).as_secs_f64()
}

/// The longest step a spring takes at once, for a steady integration at any frame rate.
const STEP: f64 = 1. / 1000.;
/// After this long any spring the app uses has arrived, so a later frame finds it at rest.
const DONE_AFTER: f64 = 1.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Channel {
	value: f64,
	velocity: f64,
	target: f64,
	/// The spring it moves on; none while at rest.
	spring: Option<Spring>,
	/// The time of the last advance.
	last: f64,
	/// Closer than this to the target and slower than twenty times this a second, it is at rest.
	rest: f64,
}

impl Channel {
	/// At rest at `value` from `now`.
	pub(crate) fn at(value: f64, rest: f64, now: f64) -> Self {
		Self { value, velocity: 0., target: value, spring: None, last: now, rest }
	}

	pub(crate) fn moving(&self) -> bool {
		self.spring.is_some()
	}

	pub(crate) fn target(&self) -> f64 {
		self.target
	}

	/// Sends the value toward `target` from where it is at `now`: on `spring`, or there at once
	/// with none (Reduce Motion).
	pub(crate) fn to(&mut self, target: f64, spring: Option<Spring>, now: f64) {
		self.advance(now);
		// With no spring it is there at once, even when Reduce Motion comes on mid-way to the same target.
		if spring.is_none() {
			self.target = target;
			self.settle();
			return;
		}
		if target == self.target {
			return;
		}
		self.target = target;
		self.spring = spring;
	}

	/// Moves the value and its target `by` as much at `now`, as what it is measured against moves:
	/// at rest it is at its new place at once, and on its way it keeps its way and its speed.
	pub(crate) fn slide(&mut self, by: f64, now: f64) {
		self.advance(now);
		self.value += by;
		self.target += by;
	}

	/// The value at `now`.
	pub(crate) fn advance(&mut self, now: f64) -> f64 {
		let gap = (now - self.last).max(0.);
		self.last = now;
		let Some(spring) = self.spring else { return self.value };
		if gap >= DONE_AFTER {
			self.settle();
			return self.value;
		}
		let omega = std::f64::consts::TAU / spring.response;
		let (stiffness, friction) = (omega * omega, 2. * spring.damping * omega);
		let mut left = gap;
		while left > 0. {
			let dt = left.min(STEP);
			let pull = -stiffness * (self.value - self.target) - friction * self.velocity;
			self.velocity += pull * dt;
			self.value += self.velocity * dt;
			left -= dt;
		}
		if (self.value - self.target).abs() < self.rest && self.velocity.abs() < self.rest * 20. {
			self.settle();
		}
		self.value
	}

	fn settle(&mut self) {
		self.value = self.target;
		self.velocity = 0.;
		self.spring = None;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const FRAME: f64 = 1. / 120.;

	/// Plays `channel` at 120 frames a second from `from` for `seconds`, giving each frame's value.
	fn play(channel: &mut Channel, from: f64, seconds: f64) -> Vec<f64> {
		let frames = (seconds / FRAME).round() as usize;
		(1..=frames).map(|i| channel.advance(from + i as f64 * FRAME)).collect()
	}

	#[test]
	fn the_zen_spring_arrives_without_overshoot_within_six_tenths_of_a_second() {
		let mut c = Channel::at(0., 0.05, 0.);
		c.to(100., Some(ZEN), 0.);
		let values = play(&mut c, 0., 0.6);
		assert!(values.iter().all(|v| *v <= 100.), "never past the target");
		assert!(values.windows(2).all(|w| w[1] >= w[0]), "one way only");
		assert!(!c.moving(), "at rest by 0.6 s");
		// Half way in about 80 ms and nine tenths in about 186 ms, as the lab's Zen spring.
		let at = |s: f64| values[(s / FRAME).round() as usize - 1];
		assert!((at(0.08) - 50.).abs() < 3. && (at(0.186) - 90.).abs() < 3., "{} {}", at(0.08), at(0.186));
	}

	#[test]
	fn a_move_from_a_moment_follows_the_same_way_as_a_channel() {
		let mut c = Channel::at(0., 0.0001, 0.);
		c.to(1., Some(ZEN), 0.);
		for (i, value) in play(&mut c, 0., 0.5).into_iter().enumerate() {
			let at = (i + 1) as f64 * FRAME;
			// The channel steps frame by frame, so the two part by under a hundredth on the way.
			assert!((ZEN.share(at) - value).abs() < 1e-2, "{at}: {} {value}", ZEN.share(at));
		}
	}

	#[test]
	fn an_interrupted_move_goes_on_from_where_it_is_at_its_speed() {
		let mut c = Channel::at(0., 0.05, 0.);
		c.to(100., Some(ZEN), 0.);
		let before = play(&mut c, 0., 0.1);
		let at = before[before.len() - 1];
		c.to(0., Some(ZEN), 0.1);
		let next = c.advance(0.1 + FRAME);
		let step = (before[before.len() - 1] - before[before.len() - 2]).abs();
		assert!((next - at).abs() < step * 1.5, "jumped from {at} to {next}");
	}

	#[test]
	fn reduce_motion_coming_on_mid_way_to_the_same_target_settles_at_once() {
		let mut c = Channel::at(0., 0.5, 0.);
		c.to(100., Some(ZEN), 0.);
		c.advance(0.1);
		c.to(100., None, 0.1);
		assert!(!c.moving());
		assert_eq!(c.advance(0.1), 100.);
	}

	#[test]
	fn with_no_spring_it_is_there_at_once_and_after_a_long_stall_it_has_arrived() {
		let mut c = Channel::at(0., 0.05, 0.);
		c.to(40., None, 0.);
		assert_eq!(c.advance(0.), 40.);
		assert!(!c.moving());
		let mut a = Channel::at(0., 0.05, 0.);
		a.to(1., Some(ZEN), 0.);
		let mut b = a;
		// One late frame lands where steady frames would.
		assert!((a.advance(0.25) - play(&mut b, 0., 0.25)[29]).abs() < 1e-3);
		assert_eq!(a.advance(5.), 1.);
		assert!(!a.moving());
	}
}
