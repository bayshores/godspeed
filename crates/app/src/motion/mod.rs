//! The shared moves. The look names a `Move` of its `Moves`; the kit turns it into GPUI Base's value
//! transitions and springs, or a `Moment`, and keeps the reduced-motion rule in one place: a place,
//! size or offset is at its end at once, and a tone (an opacity or a color) still fades, briefly.

pub(crate) mod fill;
pub(crate) mod glide;
pub(crate) mod moment;
pub(crate) mod room;
pub(crate) mod rows;
pub(crate) mod scroll;
pub(crate) mod spring;
pub(crate) mod swap;
pub(crate) mod travel;
pub(crate) mod words;

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::{Easing, Interpolate, ReducedMotion, Transition, TransitionId, transition};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Window};

use crate::look::moves::{Curve, Move, Press};

/// Under reduced motion a tone still fades, this long at most.
const REDUCED_FADE: Duration = Duration::from_millis(100);

/// What fades out in its place leaves on: 110 ms, evenly, which is under a tenth of its look in a
/// frame at 120 a second (the look's own leave curve, in a time this short, would take more than
/// a tenth in one).
pub(crate) const FADE_OUT: Move = Move::ms(110, Curve::Linear);

/// Draws an animated slot's content, passing its current width on screen while a growing control
/// travels (`None` at rest).
pub(crate) type SlotDraw = Rc<dyn Fn(Option<f32>, &mut Window, &mut App) -> AnyElement>;

/// Seconds from `epoch` to now on the app's clock, which tests drive: the time a spring or a slide
/// reads.
pub(crate) fn seconds_since(epoch: Instant, cx: &App) -> f64 {
	cx.background_executor().now().saturating_duration_since(epoch).as_secs_f64()
}

/// What kind of value travels, which decides what reduced motion does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Travel {
	/// A place, a size or an offset: at its end at once.
	Place,
	/// An opacity or a color: a short fade.
	Tone,
}

/// The curve as GPUI Base samples it. The look's curves are checked to build in a test, so the
/// straight line here is never what the look gets.
pub(crate) fn easing(curve: Curve) -> Easing {
	match curve {
		Curve::Bezier(x1, y1, x2, y2) => Easing::cubic_bezier(x1, y1, x2, y2).unwrap_or(Easing::Linear),
		Curve::Linear => Easing::Linear,
	}
}

/// How long into `mv` it has come `share` (0 to 1) of the way: when a room that opens on `mv` is
/// open enough for what it holds to start to show.
pub(crate) fn time_to(mv: Move, share: f32) -> Duration {
	let curve = easing(mv.curve);
	let (mut low, mut high) = (0_f32, 1_f32);
	for _ in 0..24 {
		let middle = (low + high) / 2.;
		if curve.sample(middle) < share {
			low = middle;
		} else {
			high = middle;
		}
	}
	mv.length.mul_f32(high)
}

/// `mv` as it plays for a value of kind `travel`, with the system's Reduce motion taken into account.
fn under_reduced_motion(mv: Move, travel: Travel, cx: &App) -> Move {
	if !cx.reduce_motion() || mv.length.is_zero() {
		return mv;
	}
	match travel {
		Travel::Place => Move::NONE,
		Travel::Tone => Move { length: mv.length.min(REDUCED_FADE), curve: Curve::Linear },
	}
}

/// A value that travels to `target` with `mv`. Its first target is taken at once, so a new
/// element appears at rest. Call it while drawing, under the element whose value it is.
pub(crate) fn to<T>(id: impl Into<TransitionId>, target: T, mv: Move, travel: Travel, window: &mut Window, cx: &mut App) -> T
where
	T: Interpolate + PartialEq + 'static,
{
	let mv = under_reduced_motion(mv, travel, cx);
	// The reduced form is already chosen, so GPUI Base plays it as given.
	let policy = Transition::new(mv.length).easing(easing(mv.curve)).reduced_motion(ReducedMotion::Continue);
	transition(id, target, policy, window, cx)
}

/// `now`, kept under `id` while there is one, or the last one kept: what leaves draws as it last
/// stood while it goes.
pub(crate) fn held<T: Clone + 'static>(id: &str, now: Option<T>, window: &mut Window, cx: &mut App) -> Option<T> {
	let kept = window.use_keyed_state(ElementId::Name(format!("held:{id}").into()), cx, |_, _| None::<T>);
	if let Some(now) = &now {
		kept.update(cx, |kept, _| *kept = Some(now.clone()));
	}
	now.or_else(|| kept.read(cx).clone())
}

/// Requests one redraw on the next frame. Inside `on_prepaint` / `on_children_prepainted`, GPUI
/// drops both `window.refresh()` (`not_drawing()` is false) and `cx.notify()` (`draw_phase !=
/// DrawPhase::None`), so any layout measurement that changed must wake the next frame this way.
pub(crate) fn redraw_next_frame(window: &Window) {
	window.on_next_frame(|window, _| window.refresh());
}

/// Blocks pointer presses on an exiting surface so leaving pop-ups, dialogs, slips, folds and
/// outgoing pages take no click while their exit plays.
pub(crate) fn inert(el: Div) -> Div {
	el.capture_any_mouse_down(|_, window, cx| {
		window.prevent_default();
		cx.stop_propagation();
	})
	.capture_any_mouse_up(|_, window, cx| {
		window.prevent_default();
		cx.stop_propagation();
	})
}

/// How far a key is pressed, from 0 at rest to 1 held down: it eases down with `press.down` and
/// releases with `press.back` (non-bouncing ease-out). Under reduced motion it snaps at once.
pub(crate) fn pressed(held: bool, press: &Press, window: &mut Window, cx: &mut App) -> f32 {
	let target = if held { 1. } else { 0. };
	let mv = if held { press.down } else { press.back };
	to("press", target, mv, Travel::Place, window, cx)
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::quiet;

	struct Moving {
		travel: Travel,
		target: f32,
		value: f32,
	}

	impl Render for Moving {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.value = to("value", self.target, Move::ms(400, Curve::Linear), self.travel, window, cx);
			div()
		}
	}

	/// A value of kind `travel` sent from 0 to 1 under reduced motion, read 50 ms on.
	fn reduced_after_50_ms(cx: &mut TestAppContext, travel: Travel) -> f32 {
		cx.update(|cx| cx.set_reduce_motion(true));
		let (view, cx) = cx.add_window_view(|_, _| Moving { travel, target: 0., value: -1. });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		draw(cx);
		view.update(cx, |moving, _| moving.target = 1.);
		draw(cx);
		cx.executor().advance_clock(Duration::from_millis(50));
		draw(cx);
		cx.update(|_, cx| view.read(cx).value)
	}

	#[gpui_kit::test]
	fn under_reduced_motion_an_offset_jumps_and_an_opacity_fades_for_100_ms(cx: &mut TestAppContext) {
		let offset = reduced_after_50_ms(cx, Travel::Place);
		assert!(offset == 1., "an offset is at {offset}, not at its end");
		let opacity = reduced_after_50_ms(cx, Travel::Tone);
		assert!((opacity - 0.5).abs() < 0.02, "an opacity is at {opacity} after 50 of 100 ms");
	}

	#[gpui_kit::test]
	fn under_reduced_motion_a_fade_shorter_than_100_ms_keeps_its_length(cx: &mut TestAppContext) {
		let short = Move::ms(80, Curve::Linear);
		cx.update(|cx| {
			cx.set_reduce_motion(true);
			assert_eq!(under_reduced_motion(short, Travel::Tone, cx).length, short.length);
			assert_eq!(under_reduced_motion(Move::ms(400, Curve::Linear), Travel::Tone, cx).length, REDUCED_FADE);
		});
	}

	struct Pressing {
		held: bool,
		value: f32,
	}

	impl Render for Pressing {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.value = pressed(self.held, &quiet::moves().press, window, cx);
			div()
		}
	}

	#[gpui_kit::test]
	fn under_reduced_motion_a_key_lets_go_at_once(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_reduce_motion(true));
		let (view, cx) = cx.add_window_view(|_, _| Pressing { held: true, value: -1. });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		draw(cx);
		assert_eq!(cx.update(|_, cx| view.read(cx).value), 1.);
		view.update(cx, |pressing, _| pressing.held = false);
		draw(cx);
		assert_eq!(cx.update(|_, cx| view.read(cx).value), 0., "the key's words do not spring back");
	}

	#[gpui_kit::test]
	fn press_eases_down_and_releases_in_100_ms_without_bounce_or_overshoot(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_reduce_motion(false));
		let (view, cx) = cx.add_window_view(|_, _| Pressing { held: false, value: -1. });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		draw(cx);
		assert_eq!(cx.update(|_, cx| view.read(cx).value), 0.);
		view.update(cx, |p, _| p.held = true);
		draw(cx);
		for step in 0..6 {
			cx.executor().advance_clock(Duration::from_millis(20));
			draw(cx);
			let val = cx.update(|_, cx| view.read(cx).value);
			assert!((0. ..=1.).contains(&val), "press down step {step} overshot range: {val}");
		}
		assert!((cx.update(|_, cx| view.read(cx).value) - 1.).abs() < 1e-4, "press down should finish by 100 ms");
		view.update(cx, |p, _| p.held = false);
		draw(cx);
		let mut prev = 1.0_f32;
		for step in 0..6 {
			cx.executor().advance_clock(Duration::from_millis(20));
			draw(cx);
			let val = cx.update(|_, cx| view.read(cx).value);
			assert!((0. ..=1.).contains(&val), "press release step {step} bounced out of range: {val}");
			assert!(val <= prev + 1e-4, "press release bounced upward from {prev} to {val}");
			prev = val;
		}
		assert!(cx.update(|_, cx| view.read(cx).value).abs() < 1e-4, "press release should settle at 0 by 100 ms");
	}

	#[test]
	fn a_move_is_a_share_of_the_way_at_the_time_that_names_it() {
		let linear = time_to(Move::ms(100, Curve::Linear), 0.5);
		assert!((linear.as_secs_f64() - 0.05).abs() < 1e-4, "{linear:?}");
		let glide = quiet::moves().glide;
		let at = time_to(glide, 0.88);
		let share = easing(glide.curve).sample(at.as_secs_f32() / glide.length.as_secs_f32());
		assert!(at > Duration::ZERO && at < glide.length && (share - 0.88).abs() < 0.001, "{at:?} is {share} of the way");
	}

	#[test]
	fn the_looks_curves_build() {
		let moves = quiet::moves();
		let home = [moves.meter.first, moves.meter.glide, moves.done.check, moves.glide, moves.focus, moves.key, moves.arrive, moves.rise.enter, moves.next.enter];
		let frame = [moves.hover.enter, moves.hover.leave, moves.press.down, moves.press.back, moves.page.leave, moves.page.enter, moves.placeholder.reveal, moves.fill, moves.column_open, moves.column_close, moves.restack];
		for mv in frame.into_iter().chain(home) {
			if let Curve::Bezier(x1, y1, x2, y2) = mv.curve {
				assert!(Easing::cubic_bezier(x1, y1, x2, y2).is_ok(), "a curve does not build: {mv:?}");
			}
		}
		assert_eq!(moves.press.down.length, Duration::from_millis(100));
		assert_eq!(moves.press.back.length, Duration::from_millis(100));
		assert_eq!(moves.hover.enter.length, Duration::from_millis(100));
		assert_eq!(moves.fill.length, Duration::from_millis(220));
		assert_eq!(moves.meter.glide.length, Duration::from_millis(420));
	}

	/// What comes or goes whole changes its look by no more than a tenth in a frame at 120 a
	/// second, so the eye sees it come rather than appear.
	#[test]
	fn what_comes_and_goes_changes_a_tenth_a_frame_at_most() {
		let moves = quiet::moves();
		for (name, mv) in [("key", moves.key), ("rise", moves.rise.enter), ("wait", moves.lesson.wait), ("step leave", travel::STEP_LEAVE), ("fade out", FADE_OUT)] {
			let length = mv.length.as_secs_f64();
			let at = |frame: f64| easing(mv.curve).sample((frame / 120. / length).min(1.) as f32);
			let step = (1..=(length * 120.).ceil() as u32).map(|frame| at(f64::from(frame)) - at(f64::from(frame - 1))).fold(0., f32::max);
			assert!(step <= 0.1, "{name} changes {step:.3} of its look in one frame");
		}
	}
}
