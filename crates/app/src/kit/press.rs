//! How every pressable part answers a press, the same as a key: a glass part takes white over its
//! fill and a solid lit part steps toward the glass, and the part squeezes about its center, the
//! ends of its longer side coming in by `press_in` points, so a wide part and a small one show the
//! same press. Nothing sinks, grows or bounces. A `Key` and a part that cannot be a key (a menu's
//! row, a switch, a picture) share the wiring, the move and the squeeze.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, InteractiveElement, MouseButton, MouseMoveEvent, StatefulInteractiveElement, Window, canvas};

use super::glass::Squeeze;
use crate::look::ActiveLook as _;
use crate::look::tint::mix;
use crate::motion::{self, Travel};

/// Wires `held` to the left button on `el`: `held(true)` on a press, `held(false)` when the button
/// goes up anywhere, when the pointer moves on with no button down, or when it leaves the window.
/// `inside` follows whether the pointer is within the part while the button is down, and the caller
/// shows the press only while the part is both held and `inside`: a press dragged off a part lets
/// go and, dragged back on, is held again. With `stop_drag`, a press does not bubble up to a
/// surrounding bar's window-drag band.
pub(super) fn wire<E: InteractiveElement + ParentElement>(
	el: E,
	(held, inside): (impl Fn(bool, &mut App) + Clone + 'static, impl Fn(bool, &mut App) + Clone + 'static),
	stop_drag: bool,
) -> E {
	let (down, up, up_out, moved, exit) = (held.clone(), held.clone(), held.clone(), held.clone(), held);
	let (down_in, move_in, watch_in) = (inside.clone(), inside.clone(), inside);
	el.on_mouse_down(MouseButton::Left, move |_, _, cx| {
		if stop_drag {
			cx.stop_propagation();
		}
		down(true, cx);
		down_in(true, cx);
	})
	.capture_any_mouse_up(move |event, _, cx| {
		if event.button == MouseButton::Left {
			up(false, cx);
		}
	})
	.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(false, cx))
	.on_mouse_move(move |event, _, cx| {
		// This part is under the pointer, so a pointer that is down on it is inside it.
		if event.pressed_button == Some(MouseButton::Left) {
			move_in(true, cx);
		} else {
			moved(false, cx);
		}
	})
	.on_mouse_exit(move |_, _, cx| exit(false, cx))
	.child(watch(watch_in))
}

/// A child that follows the pointer while the left button is down and tells `inside` whether it is
/// within the part's box, which is how a press learns it was dragged off. A hover listener cannot
/// say: gpui keeps it off for a part under a press.
fn watch(inside: impl Fn(bool, &mut App) + 'static) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, _, window, _| {
			window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
				if phase.capture() && event.pressed_button == Some(MouseButton::Left) {
					inside(bounds.contains(&event.position), cx);
				}
			});
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// How far a press has come in, 0 at rest to 1 held down, in the look's press move. It keeps its
/// state under the element namespace the caller is in.
pub(crate) fn amount(held: bool, window: &mut Window, cx: &mut App) -> f32 {
	let press = cx.look().moves.press;
	motion::to("press", if held { 1. } else { 0. }, if held { press.down } else { press.back }, Travel::Tone, window, cx).clamp(0., 1.)
}

/// How far a press of `amount` squeezes a part, the same for every part; none under Reduce Motion.
pub(crate) fn scale(amount: f32, cx: &App) -> Squeeze {
	if cx.reduce_motion() {
		return Squeeze::default();
	}
	Squeeze(cx.look().tokens.glass.push.press_in * amount)
}

/// The white a press of `amount` adds over a part's tone under the pointer.
pub(crate) fn white_over_hover(amount: f32, cx: &App) -> f32 {
	let push = &cx.look().tokens.glass.push;
	(push.press - push.hover) * amount
}

/// `fill` with a press of `amount` over it: it moves toward `hover_fill` with the press's white
/// added, for a glass part.
pub(crate) fn pressed_fill(fill: Hsla, hover_fill: Hsla, amount: f32, cx: &App) -> Hsla {
	mix(fill, Hsla { a: hover_fill.a + white_over_hover(1., cx), ..hover_fill }, amount)
}

/// `solid` with a press of `amount` over it, for a solid lit part where white cannot show: it gives
/// way toward the glass behind it by the look's `solid_step`.
pub(crate) fn solid_step(solid: Hsla, amount: f32, cx: &App) -> Hsla {
	solid.opacity(1. - cx.look().tokens.glass.push.solid_step * amount)
}

/// The white a press of `amount` lays over a part that draws its own surface.
pub(crate) fn white(amount: f32, cx: &App) -> Hsla {
	gpui_kit::white().opacity(cx.look().tokens.glass.push.press * amount)
}

/// Where a part's pointer is, kept between frames for a key and for every other part: over it, the
/// left button down on it, and that press still inside it.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Grip {
	pub(super) over: bool,
	pub(super) held: bool,
	pub(super) inside: bool,
}

impl Grip {
	/// Whether the pointer is over the part; one holding it, inside it, is over it though gpui
	/// reports no hover under a press.
	pub(super) fn over(self) -> bool {
		self.over || self.pressed()
	}

	/// Whether the part shows pressed: a press dragged off it has let go.
	pub(super) fn pressed(self) -> bool {
		self.held && self.inside
	}
}

/// `change` applied to `grip`, which redraws only when something changed.
pub(super) fn set(grip: &Entity<Grip>, change: fn(&mut Grip, bool), on: bool, cx: &mut App) {
	grip.update(cx, |grip, cx| {
		let before = *grip;
		change(grip, on);
		if *grip != before {
			cx.notify();
		}
	});
}

/// `wire` with `grip` kept: the button down, and the pointer inside the part while it is down.
pub(super) fn wire_grip<E: InteractiveElement + ParentElement>(el: E, grip: &Entity<Grip>, stop_drag: bool) -> E {
	let (held, inside) = (grip.clone(), grip.clone());
	wire(el, (move |on, cx| set(&held, |grip, on| grip.held = on, on, cx), move |at, cx| set(&inside, |grip, on| grip.inside = on, at, cx)), stop_drag)
}

/// A part's hold on the left button, for a part that is not a `Key`.
pub(crate) struct Hold {
	id: ElementId,
	grip: Entity<Grip>,
}

impl Hold {
	pub(crate) fn new(id: &ElementId, window: &mut Window, cx: &mut App) -> Hold {
		let grip = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("grip", cx, |_, _| Grip::default()));
		Hold { id: id.clone(), grip }
	}

	/// How far the press has come in, 0 to 1: a press dragged off the part has let go.
	pub(crate) fn amount(&self, window: &mut Window, cx: &mut App) -> f32 {
		let pressed = self.grip.read(cx).pressed();
		window.with_element_namespace(self.id.clone(), |window| amount(pressed, window, cx))
	}

	/// Whether the pointer is over the part.
	pub(crate) fn over(&self, cx: &App) -> bool {
		self.grip.read(cx).over()
	}

	/// `el`, held while the left button is down on it.
	pub(crate) fn wire<E: StatefulInteractiveElement + ParentElement>(&self, el: E) -> E {
		self.wire_hover(el, |_, _| {})
	}

	/// `wire`, and `hover` hears the pointer coming and going (the part's own hover, since a part
	/// has one hover listener and this is it).
	pub(crate) fn wire_hover<E: StatefulInteractiveElement + ParentElement>(&self, el: E, hover: impl Fn(bool, &mut App) + 'static) -> E {
		let over = self.grip.clone();
		wire_grip(el, &self.grip, false).on_hover(move |on, _, cx| {
			set(&over, |grip, on| grip.over = on, *on, cx);
			hover(*on, cx);
		})
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::time::Duration;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, IntoElement, Render, div};

	use super::*;

	struct Pressing {
		held: bool,
		value: f32,
	}

	impl Render for Pressing {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.value = amount(self.held, window, cx);
			div()
		}
	}


	#[test]
	fn a_press_squeezes_every_part_by_one_point_and_not_at_all_under_reduce_motion() {
		let mut cx = crate::headless::context();
		cx.update(|cx| {
			// A 40 point key and a 400 point tab: their ends come in by the same point.
			assert_eq!(scale(1., cx), Squeeze(1.));
			assert!((scale(1., cx).of(40.) - 0.95).abs() < 1e-6 && (scale(1., cx).of(400.) - 0.995).abs() < 1e-6);
			assert!((white_over_hover(1., cx) - 0.08).abs() < 1e-6);
			let lit = gpui_kit::white().opacity(0.9);
			assert!((solid_step(lit, 1., cx).a - 0.9 * 0.82).abs() < 1e-6 && solid_step(lit, 0., cx) == lit);
			cx.set_reduce_motion(true);
			assert_eq!(scale(1., cx), Squeeze::default());
		});
	}

	#[test]
	fn a_press_eases_down_and_releases_in_100_ms_without_bounce_or_overshoot() {
		let mut cx = crate::headless::context();
		cx.update(|cx| cx.set_reduce_motion(false));
		let (window, view) = crate::headless::open(&mut cx, gpui_kit::size(gpui_kit::px(100.), gpui_kit::px(100.)), |_, cx| cx.new(|_| Pressing { held: false, value: -1. }));
		let draw = |cx: &mut gpui_kit::HeadlessAppContext| {
			cx.update_window(window, |_, window, cx| {
				window.refresh();
				window.render_frame(cx);
			})
			.unwrap();
			cx.update(|cx| view.read(cx).value)
		};
		assert_eq!(draw(&mut cx), 0.);
		cx.update(|cx| view.update(cx, |pressing, _| pressing.held = true));
		draw(&mut cx);
		for step in 0..6 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			let value = draw(&mut cx);
			assert!((0. ..=1.).contains(&value), "press down step {step} overshot range: {value}");
		}
		assert!((draw(&mut cx) - 1.).abs() < 1e-4, "press down should finish by 100 ms");
		cx.update(|cx| view.update(cx, |pressing, _| pressing.held = false));
		draw(&mut cx);
		let mut previous = 1.0_f32;
		for step in 0..6 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			let value = draw(&mut cx);
			assert!((0. ..=1.).contains(&value), "press release step {step} bounced out of range: {value}");
			assert!(value <= previous + 1e-4, "press release bounced upward from {previous} to {value}");
			previous = value;
		}
		assert!(draw(&mut cx).abs() < 1e-4, "press release should settle at 0 by 100 ms");
	}
}
