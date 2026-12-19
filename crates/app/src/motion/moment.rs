//! A `Moment` is a move that starts when something happens (the place changes, a read lands, a
//! digit changes) rather than when a value changes. It keeps only when it began; whoever draws it
//! asks how far along a move is, and the frames go on only while one runs. A move waiting for its
//! delay asks for none: the window wakes once, when the delay ends.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::{App, ElementId, Window, WindowId};

use super::{Travel, easing, under_reduced_motion};
use crate::look::moves::Move;

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(crate) struct Moment {
	began: Instant,
}

impl Moment {
	pub(crate) fn now(cx: &App) -> Moment {
		Moment { began: cx.background_executor().now() }
	}

	/// When the thing keyed `key` was first drawn. It is drawn anew, from now, after a frame
	/// without it, so its arrival plays again each time it comes back.
	pub(crate) fn first_drawn(key: ElementId, window: &mut Window, cx: &mut App) -> Moment {
		*window.use_keyed_state(key, cx, |_, cx| Moment::now(cx)).read(cx)
	}

	/// The moment `by` after this one.
	pub(crate) fn after(self, by: Duration) -> Moment {
		Moment { began: self.began + by }
	}

	/// How far `mv` is along, eased, from 0 to 1, when it starts `delay` after the moment. While it
	/// runs the window is asked for the next frame, and no longer once it has ended; before, it is
	/// woken when the delay ends. Under reduced motion nothing waits for its delay, so a place is at
	/// its end at once.
	pub(crate) fn at(&self, mv: Move, delay: Duration, travel: Travel, window: &mut Window, cx: &App) -> f32 {
		let delay = if cx.reduce_motion() { Duration::ZERO } else { delay };
		let mv = under_reduced_motion(mv, travel, cx);
		let (share, state) = progress(mv, delay, cx.background_executor().now().saturating_duration_since(self.began));
		match state {
			State::Waiting => wake_at(self.began + delay, window, cx),
			State::Running => window.request_animation_frame(),
			State::Ended => {}
		}
		share
	}

	/// How far `mv` had come at the moment `then`, as `at` reads it. It asks for no frame: it is a
	/// fact of the past, such as how far a sheet had grown when it was told to leave.
	pub(crate) fn share_at(&self, then: Moment, (mv, delay): (Move, Duration), travel: Travel, cx: &App) -> f32 {
		let delay = if cx.reduce_motion() { Duration::ZERO } else { delay };
		progress(under_reduced_motion(mv, travel, cx), delay, then.began.saturating_duration_since(self.began)).0
	}

	/// How far the Zen spring has come since the moment (0 to 1), settling after `ZEN_SETTLE`.
	/// Under reduced motion it returns `1.` at once and requests no frame.
	pub(crate) fn zen(&self, window: &mut Window, cx: &App) -> f32 {
		if cx.reduce_motion() {
			return 1.;
		}
		let elapsed = cx.background_executor().now().saturating_duration_since(self.began);
		if elapsed >= super::spring::ZEN_SETTLE {
			return 1.;
		}
		window.request_animation_frame();
		super::spring::ZEN.share(elapsed.as_secs_f64()) as f32
	}
}

/// Where a move is against its delay and its length.
#[derive(Debug, PartialEq, Eq)]
enum State {
	Waiting,
	Running,
	Ended,
}

/// The eased share of `mv` after `elapsed`, and where it is.
fn progress(mv: Move, delay: Duration, elapsed: Duration) -> (f32, State) {
	let Some(active) = elapsed.checked_sub(delay) else {
		return (0., State::Waiting);
	};
	if mv.length.is_zero() || active >= mv.length {
		return (1., State::Ended);
	}
	(easing(mv.curve).sample(active.as_secs_f32() / mv.length.as_secs_f32()), State::Running)
}

thread_local! {
	/// The wake each window waits for, so the moves waiting in it set one timer between them.
	static WAKES: RefCell<HashMap<WindowId, Instant>> = RefCell::default();
}

struct WakeGuard {
	id: WindowId,
	when: Instant,
}

impl Drop for WakeGuard {
	fn drop(&mut self) {
		WAKES.with_borrow_mut(|wakes| {
			if wakes.get(&self.id) == Some(&self.when) {
				wakes.remove(&self.id);
			}
		});
	}
}

/// Draws `window` again at `when`, unless it is already woken by then. A wake set for later still
/// draws a frame, which then finds nothing waiting.
pub(crate) fn wake_at(when: Instant, window: &Window, cx: &App) {
	let (id, now) = (window.window_handle().window_id(), cx.background_executor().now());
	let woken = WAKES.with_borrow_mut(|wakes| {
		let woken = wakes.get(&id).is_some_and(|at| *at > now && *at <= when);
		if !woken {
			wakes.insert(id, when);
		}
		woken
	});
	if woken {
		return;
	}
	let guard = WakeGuard { id, when };
	window
		.spawn(cx, async move |cx| {
			let _guard = guard;
			cx.background_executor().timer(when.saturating_duration_since(now)).await;
			// An error means the window has closed, and nothing is left to draw.
			cx.update(|window, _| window.refresh()).unwrap_or_default();
		})
		.detach();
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
		assert_eq!(progress(MOVE, delay, Duration::from_millis(20)), (0., State::Waiting));
		let (half, state) = progress(MOVE, delay, Duration::from_millis(150));
		assert!(state == State::Running && (half - 0.5).abs() < 1e-4, "half way is {half}");
		assert_eq!(progress(MOVE, delay, Duration::from_millis(250)), (1., State::Ended));
		assert_eq!(progress(Move::NONE, Duration::ZERO, Duration::ZERO), (1., State::Ended));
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
	fn a_move_in_its_delay_asks_for_no_frames_and_is_drawn_again_when_the_delay_ends(cx: &mut TestAppContext) {
		let (view, cx) = cx.add_window_view(|_, cx| Watched { moment: Moment::now(cx), travel: Travel::Tone, delay: Duration::from_millis(300), share: -1. });
		let asked = cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx)
		});
		assert_eq!(asked, 0, "a move waiting for its delay asked for frames");
		cx.executor().advance_clock(Duration::from_millis(310));
		cx.run_until_parked();
		// The wake marks the window to be drawn, which drawing it now does.
		cx.update(|window, cx| window.draw(cx).clear(cx));
		let share = cx.update(|_, cx| view.read(cx).share);
		assert!(share > 0., "the move is at {share} after its delay");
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
