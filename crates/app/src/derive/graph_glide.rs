//! The maths of the Graph camera's glides: how far a coast carries a pan and when it ends, how the
//! pointer's speed is followed, whether a let-go pan coasts at all, and where a zoom aims.

/// A coast loses its speed by a factor of e (about 0.37) every this many seconds, as a trackpad's
/// scroll does.
const COAST_TAU: f32 = 0.32;
/// Slower than this, in points a second, a coast has come to rest.
const COAST_REST: f32 = 10.;
/// A release slower than this, in points a second, is a placed hand and does not coast.
const COAST_MIN: f32 = 90.;
/// A hand that held still this long, in seconds, before it let go has stopped.
const HELD_STILL: f32 = 0.08;
/// How long, in seconds, the pointer's recent speed is averaged over.
const SPEED_WINDOW: f32 = 0.05;

/// A pan carrying on at the speed the pointer let go with, in points a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Coast {
	pub(crate) vx: f32,
	pub(crate) vy: f32,
}

impl Coast {
	/// How far the coast moved in `secs`, and whether it still goes on. The distance is the area under
	/// the speed's decay, so it is the same at any frame rate.
	pub(crate) fn step(&mut self, secs: f32) -> ((f32, f32), bool) {
		let left = (-secs.max(0.) / COAST_TAU).exp();
		let travel = COAST_TAU * (1. - left);
		let moved = (self.vx * travel, self.vy * travel);
		self.vx *= left;
		self.vy *= left;
		(moved, self.vx.hypot(self.vy) >= COAST_REST)
	}
}

/// The pointer's speed after it moved `step` points in `secs`: the average over `SPEED_WINDOW`, so
/// the rate its events come at makes no difference.
pub(crate) fn follow_speed(speed: (f32, f32), secs: f32, (dx, dy): (f32, f32)) -> (f32, f32) {
	let secs = secs.max(1. / 1000.);
	let share = 1. - (-secs / SPEED_WINDOW).exp();
	(speed.0 + (dx / secs - speed.0) * share, speed.1 + (dy / secs - speed.1) * share)
}

/// The coast a pan lets go with, if any: the drag moved the camera, the hand moved within the last
/// `HELD_STILL` seconds (`idle` is how long ago), and it was fast enough.
pub(crate) fn coast_on_release(speed: (f32, f32), idle: f32, panned: bool) -> Option<Coast> {
	(panned && idle <= HELD_STILL && speed.0.hypot(speed.1) >= COAST_MIN).then_some(Coast { vx: speed.0, vy: speed.1 })
}

/// The natural log of the zoom a wheel or pinch of `factor` aims for from `target` (the log it aims
/// at the moment), kept between the whole picture and the closest view `z_max`.
pub(crate) fn zoom_target(target: f64, factor: f32, z_max: f32) -> f64 {
	(target + f64::from(factor.ln())).clamp(0., f64::from(z_max.max(1.).ln()))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_coast_carries_the_same_distance_at_any_frame_rate_and_ends_below_the_rest_speed() {
		let run = |frame: f32| {
			let (mut coast, mut x, mut secs) = (Coast { vx: 500., vy: 0. }, 0., 0.);
			loop {
				let ((dx, _), going) = coast.step(frame);
				x += dx;
				secs += frame;
				if !going {
					return (x, secs);
				}
			}
		};
		let (at_120, secs) = run(1. / 120.);
		let (at_30, _) = run(1. / 30.);
		assert!((at_120 - 500. * COAST_TAU).abs() < 8., "carried {at_120}");
		assert!((at_120 - at_30).abs() < 8., "{at_120} against {at_30}");
		assert!(secs < 1.5, "took {secs} s");
	}

	#[test]
	fn a_coast_only_slows() {
		let mut coast = Coast { vx: -300., vy: 120. };
		let mut last = f32::MAX;
		for _ in 0..200 {
			coast.step(1. / 120.);
			let speed = coast.vx.hypot(coast.vy);
			assert!(speed <= last);
			last = speed;
		}
	}

	#[test]
	fn the_speed_follows_the_pointer_whatever_rate_its_events_come_at() {
		let after = |events: u32| {
			let mut speed = (0., 0.);
			for _ in 0..events {
				speed = follow_speed(speed, 0.4 / events as f32, (-500. * 0.4 / events as f32, 0.));
			}
			speed.0
		};
		assert!((after(12) + 500.).abs() < 8., "{}", after(12));
		assert!((after(12) - after(48)).abs() < 8.);
	}

	#[test]
	fn only_a_fast_hand_that_moved_the_camera_and_did_not_rest_coasts() {
		let fast = (-400., 0.);
		assert_eq!(coast_on_release(fast, 0.01, true), Some(Coast { vx: -400., vy: 0. }));
		assert_eq!(coast_on_release(fast, 0.01, false), None, "the camera did not move");
		assert_eq!(coast_on_release(fast, 0.2, true), None, "the hand rested");
		assert_eq!(coast_on_release((-60., 0.), 0.01, true), None, "too slow");
	}

	#[test]
	fn a_zoom_aims_by_the_factor_between_the_whole_picture_and_the_closest_view() {
		assert!((zoom_target(0., 1.35, 10.) - 1.35f64.ln()).abs() < 1e-6);
		assert!((zoom_target(1., 1.35, 10.) - (1. + 1.35f64.ln())).abs() < 1e-6, "notches add up");
		assert_eq!(zoom_target(0.2, 0.1, 10.), 0., "no further out than the whole picture");
		assert!((zoom_target(2., 100., 4.) - 4f64.ln()).abs() < 1e-6, "no closer than the closest view");
	}
}
