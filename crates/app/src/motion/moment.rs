//! A `Moment` is a move that starts when something happens (the place changes, a read lands, a
//! digit changes) rather than when a value changes. It keeps only when it began; whoever draws it
//! asks how far along a move is, and the frames go on only while one runs.

use std::time::{Duration, Instant};

use gpui_kit::{App, Window};

use super::{Travel, easing, under_reduced_motion};
use crate::look::moves::Move;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
	began: Instant,
}

impl Moment {
	pub(crate) fn now(cx: &App) -> Moment {
		Moment { began: cx.background_executor().now() }
	}

	/// How far `mv` is along, eased, from 0 to 1, when it starts `delay` after the moment. While it
	/// runs the window is asked for the next frame, and no longer once it has ended. Under reduced
	/// motion nothing waits for its delay, so a place is at its end at once.
	pub(crate) fn at(&self, mv: Move, delay: Duration, travel: Travel, window: &mut Window, cx: &App) -> f32 {
		let delay = if cx.reduce_motion() { Duration::ZERO } else { delay };
		let mv = under_reduced_motion(mv, travel, cx);
		let (share, running) = progress(mv, delay, cx.background_executor().now().saturating_duration_since(self.began));
		if running {
			window.request_animation_frame();
		}
		share
	}
}

/// The eased share of `mv` after `elapsed`, and whether it is still running.
fn progress(mv: Move, delay: Duration, elapsed: Duration) -> (f32, bool) {
	let Some(active) = elapsed.checked_sub(delay) else {
		return (0., true);
	};
	if mv.length.is_zero() || active >= mv.length {
		return (1., false);
	}
	(easing(mv.curve).sample(active.as_secs_f32() / mv.length.as_secs_f32()), true)
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::moves::Curve;

	// Twice the reduced fade, so the reduced-motion test tells the two apart.
	const MOVE: Move = Move::ms(200, Curve::Linear);

	#[test]
	fn a_move_waits_for_its_delay_runs_and_ends() {
		let delay = Duration::from_millis(50);
		assert_eq!(progress(MOVE, delay, Duration::from_millis(20)), (0., true));
		let (half, running) = progress(MOVE, delay, Duration::from_millis(150));
		assert!(running && (half - 0.5).abs() < 1e-4, "half way is {half}");
		assert_eq!(progress(MOVE, delay, Duration::from_millis(250)), (1., false));
		assert_eq!(progress(Move::NONE, Duration::ZERO, Duration::ZERO), (1., false));
	}

	struct Watched {
		moment: Moment,
		travel: Travel,
		delay: Duration,
		share: f32,
	}

	impl Render for Watched {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.share = self.moment.at(MOVE, self.delay, self.travel, window, cx);
			div()
		}
	}

	/// The share after `ms` of the test clock of a move that waits `delay`, and how many frames
	/// were then asked for.
	fn after(cx: &mut TestAppContext, (travel, delay): (Travel, u64), reduced: bool, ms: u64) -> (f32, usize) {
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let delay = Duration::from_millis(delay);
		let (view, cx) = cx.add_window_view(|_, cx| Watched { moment: Moment::now(cx), travel, delay, share: -1. });
		cx.executor().advance_clock(Duration::from_millis(ms));
		// The frames asked for before now are not this draw's.
		cx.update(|window, cx| window.simulate_next_frame(cx));
		cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
			let asked = window.simulate_next_frame(cx);
			(view.read(cx).share, asked)
		})
	}

	#[gpui_kit::test]
	fn a_moment_asks_for_frames_only_while_it_runs(cx: &mut TestAppContext) {
		let (share, asked) = after(cx, (Travel::Tone, 0), false, 80);
		assert!((share - 0.4).abs() < 1e-3 && asked > 0, "at 80 ms the share is {share} and {asked} frames were asked for");
		let (share, asked) = after(cx, (Travel::Tone, 0), false, 240);
		assert!(share == 1. && asked == 0, "after its end the share is {share} and {asked} frames were asked for");
	}

	#[gpui_kit::test]
	fn under_reduced_motion_an_offset_is_at_its_end_and_a_tone_takes_100_ms(cx: &mut TestAppContext) {
		let (offset, asked) = after(cx, (Travel::Place, 0), true, 0);
		assert!(offset == 1. && asked == 0, "an offset is at {offset} at once, with {asked} frames asked for");
		let (tone, _) = after(cx, (Travel::Tone, 0), true, 50);
		assert!((tone - 0.5).abs() < 1e-3, "a tone is at {tone} after 50 of its 100 ms");
		let (waited, asked) = after(cx, (Travel::Place, 300), true, 0);
		assert!(waited == 1. && asked == 0, "an offset that waits 300 ms is at {waited} at once under reduced motion");
	}
}
