//! The shared moves. A look names a `Move` of its `Moves`; the kit turns it into GPUI Base's value
//! transitions and springs, or a `Moment`, and keeps the reduced-motion rule in one place: a place,
//! size or offset is at its end at once, and a tone (an opacity or a colour) still fades, briefly.

pub(crate) mod fill;
pub(crate) mod glide;
pub(crate) mod moment;
pub(crate) mod swap;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Easing, Interpolate, ReducedMotion, Spring, Transition, TransitionId, spring, transition};
use gpui_kit::{App, Window, ease_out_quint};

use crate::look::moves::{Back, Curve, Move, Press, SpringSpec};

/// Under reduced motion a tone still fades, this long.
const REDUCED_FADE: Duration = Duration::from_millis(100);

/// What kind of value travels, which decides what reduced motion does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Travel {
	/// A place, a size or an offset: at its end at once.
	Place,
	/// An opacity or a colour: a short fade.
	Tone,
}

/// `mv`'s curve as GPUI Base samples it. Every look's curves are checked to build in a test, so
/// the straight line here is never what a look gets.
pub(crate) fn easing(mv: Move) -> Easing {
	match mv.curve {
		Curve::Bezier(x1, y1, x2, y2) => Easing::cubic_bezier(x1, y1, x2, y2).unwrap_or(Easing::Linear),
		Curve::Quint => Easing::Custom(Rc::new(ease_out_quint())),
		Curve::Linear => Easing::Linear,
		Curve::Spring(spec) => Easing::Custom(Rc::new(spring_curve(spec, mv.length))),
	}
}

/// A spring as an easing over `settle`, as the design files write it: with ω = √(k/m),
/// ζ = c / (2√(km)) and ω_d = ω√(1 − ζ²), 1 − e^(−ζωTt)·(cos(ω_d·T·t) + (ζω/ω_d)·sin(ω_d·T·t)).
fn spring_raw(spec: SpringSpec, settle: Duration) -> impl Fn(f32) -> f32 {
	let omega = (spec.stiffness / spec.mass).sqrt();
	let ratio = spec.damping / (2. * (spec.stiffness * spec.mass).sqrt());
	let damped = omega * (1. - ratio * ratio).sqrt();
	let length = settle.as_secs_f32();
	move |t| {
		let at = length * t;
		1. - (-ratio * omega * at).exp() * ((damped * at).cos() + ratio * omega / damped * (damped * at).sin())
	}
}

/// The spring with what it still lacks or overshoots at its end spread over its length, so it ends
/// exactly where it is going: a value at rest is then its target, not a hair past it.
fn spring_curve(spec: SpringSpec, settle: Duration) -> impl Fn(f32) -> f32 {
	let raw = spring_raw(spec, settle);
	let left = 1. - raw(1.);
	move |t| raw(t) + left * t
}

/// `mv` as it plays for a value of kind `travel`, with the system's Reduce motion taken into account.
fn under_reduced_motion(mv: Move, travel: Travel, cx: &App) -> Move {
	if !cx.reduce_motion() || mv.length.is_zero() {
		return mv;
	}
	match travel {
		Travel::Place => Move::NONE,
		Travel::Tone => Move { length: REDUCED_FADE, curve: Curve::Linear },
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
	let policy = Transition::new(mv.length).easing(easing(mv)).reduced_motion(ReducedMotion::Continue);
	transition(id, target, policy, window, cx)
}

/// GPUI Base's spring takes a response time and a damping ratio; the design files give stiffness,
/// damping and mass. The response is 2π·√(m/k) and the ratio c / (2·√(k·m)).
fn response_and_ratio(spec: SpringSpec) -> (Duration, f32) {
	let response = std::f32::consts::TAU * (spec.mass / spec.stiffness).sqrt();
	let ratio = spec.damping / (2. * (spec.stiffness * spec.mass).sqrt());
	(Duration::from_secs_f32(response), ratio)
}

/// How far a key is pressed, from 0 at rest to 1 held down: it goes down with the press's `down`
/// move and comes back with its `back`. The key's content sinks and its fill darkens by this share.
pub(crate) fn pressed(held: bool, press: &Press, window: &mut Window, cx: &mut App) -> f32 {
	let target = if held { 1. } else { 0. };
	match press.back {
		Back::Move(back) => to("press", target, if held { press.down } else { back }, Travel::Place, window, cx),
		Back::Spring(spec) => {
			let down = to("press", target, if held { press.down } else { Move::NONE }, Travel::Place, window, cx);
			// Held, the spring rests at the bottom without travelling, so on release it springs
			// back from where the key is.
			let (response, ratio) = response_and_ratio(spec);
			let back = spring("press-back", target, Spring::new(response).with_damping(ratio).with_travel(!held), window, cx);
			if held { down } else { back }
		}
	}
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, IntoElement, Render, SpringConfig, TestAppContext, div};

	use super::*;
	use crate::look::LookKind;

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

	#[test]
	fn a_spring_keeps_its_physical_values_through_the_conversion() {
		let spec = SpringSpec { stiffness: 700., damping: 38., mass: 1. };
		let (response, ratio) = response_and_ratio(spec);
		// GPUI Base builds its config as SpringConfig::new(ω², 2ζω, 1) with ω = 2π / response.
		let omega = std::f32::consts::TAU / response.as_secs_f32();
		let built = SpringConfig::new(omega * omega, 2. * ratio * omega, 1.).canonical();
		let wanted = SpringConfig::new(spec.stiffness, spec.damping, spec.mass).canonical();
		assert!((built.0 - wanted.0).abs() < 1e-3 && (built.1 - wanted.1).abs() < 1e-4, "{built:?} is not {wanted:?}");
		let ms = response.as_secs_f32() * 1000.;
		assert!((ms - 237.5).abs() < 0.1 && (ratio - 0.718).abs() < 1e-3, "Quiet's press spring is {ms} ms at {ratio}");
	}

	#[test]
	fn every_looks_curves_build() {
		for kind in LookKind::ALL {
			let moves = kind.moves();
			let home = [moves.meter.first, moves.meter.glide, moves.done.check, moves.done.strike, moves.glide, moves.focus, moves.arrive, moves.next.enter];
			let frame = [moves.hover.enter, moves.hover.leave, moves.press.down, moves.page.leave, moves.page.enter, moves.placeholder.reveal, moves.roll.step, moves.fill, moves.slide, moves.activity.width];
			for mv in frame.into_iter().chain(home) {
				match mv.curve {
					Curve::Bezier(x1, y1, x2, y2) => assert!(Easing::cubic_bezier(x1, y1, x2, y2).is_ok(), "{kind:?} has a curve that does not build: {mv:?}"),
					// A spring cut off long before it settles would be bent out of its shape to end in place.
					Curve::Spring(spec) => {
						let end = spring_raw(spec, mv.length)(1.);
						assert!((end - 1.).abs() < 0.005, "{kind:?} has a spring that is {end} of its way at its end: {mv:?}");
						assert!((spring_curve(spec, mv.length)(1.) - 1.).abs() < 1e-6, "{kind:?}'s spring does not end where it goes: {mv:?}");
					}
					Curve::Quint | Curve::Linear => {}
				}
			}
		}
	}
}
