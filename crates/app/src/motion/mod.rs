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
pub(crate) mod way_back;
pub(crate) mod words;

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::{Easing, Interpolate, ReducedMotion, Transition, TransitionId, transition};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Div, ElementId, Pixels, Window, point};

use crate::look::moves::{Curve, Move};

/// Under reduced motion a tone still fades, this long at most.
const REDUCED_FADE: Duration = Duration::from_millis(100);

/// Draws an animated slot's content, passing its `Way` while a growing control travels (`None` at
/// rest).
pub(crate) type SlotDraw = Rc<dyn Fn(Option<way_back::Way>, &mut Window, &mut App) -> AnyElement>;

/// Seconds from `epoch` to now on the app's clock, which tests drive: the time a spring or a slide
/// reads.
pub(crate) fn seconds_since(epoch: Instant, cx: &App) -> f64 {
	spring::seconds_between(epoch, cx.background_executor().now())
}

/// `at` on the nearest whole pixel of a screen that draws `scale` pixels a point: `Window::pixel_snap`
/// for code whose window is busy with something else. The window rounds a
/// box's left edge and its width apart, so a moving box whose right edge must not step back a pixel
/// takes its width from two edges rounded here.
pub(crate) fn on_a_pixel(at: Pixels, scale: f32) -> Pixels {
	(at * scale).round() / scale
}

/// `at` with each of its four edges on a whole pixel (`on_a_pixel`).
pub(crate) fn on_pixels(at: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
	let corner = |x, y| point(on_a_pixel(x, scale), on_a_pixel(y, scale));
	Bounds::from_corners(corner(at.left(), at.top()), corner(at.right(), at.bottom()))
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

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, Hsla, IntoElement, Render, TestAppContext, div, px};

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

	#[test]
	fn a_gliding_box_never_steps_its_still_right_edge_back() {
		let right = 823.3;
		let mut rounded_apart = false;
		for step in 0..100 {
			let left = 400. + step as f32 * 0.37;
			let at = Bounds::from_corners(point(px(left), px(10.2)), point(px(right), px(50.7)));
			let drawn = on_pixels(at, 2.);
			assert_eq!((drawn.right(), drawn.bottom()), (px(823.5), px(50.5)), "left at {left}");
			rounded_apart |= on_a_pixel(at.left(), 2.) + on_a_pixel(at.size.width, 2.) != px(823.5);
		}
		assert!(rounded_apart, "rounding the width by itself never moved the edge, so this proves nothing");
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

	struct Coloring {
		target: Hsla,
		value: Hsla,
	}

	impl Render for Coloring {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.value = to("color", self.target, Move::ms(160, Curve::Linear), Travel::Tone, window, cx);
			div()
		}
	}

	/// A slightly blue gray, as a switch's knob is off, goes to black and back: no frame of it is more
	/// colorful than the gray, so no teal or green shows on the way.
	#[gpui_kit::test]
	fn a_color_glide_from_a_tinted_gray_to_black_never_turns_colorful(cx: &mut TestAppContext) {
		let gray = gpui_kit::hsla(0.6, 0.1, 0.6, 1.);
		let (view, cx) = cx.add_window_view(|_, _| Coloring { target: gray, value: gray });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		let colorful = |color: Hsla| {
			let rgb = color.to_rgb();
			rgb.r.max(rgb.g).max(rgb.b) - rgb.r.min(rgb.g).min(rgb.b)
		};
		draw(cx);
		let most = colorful(gray) + 1e-3;
		for target in [gpui_kit::hsla(0., 0., 0., 1.), gray] {
			view.update(cx, |coloring, _| coloring.target = target);
			for frame in 0..24 {
				draw(cx);
				cx.executor().advance_clock(Duration::from_micros(8333));
				let seen = cx.update(|_, cx| view.read(cx).value);
				assert!(colorful(seen) <= most, "frame {frame} of the glide to {target:?} is {seen:?}, more colorful than the gray");
			}
		}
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
		for (name, mv) in [("key", moves.key), ("check", moves.done.check), ("tip", moves.tip), ("rise", moves.rise.enter), ("wait", moves.lesson.wait), ("step leave", travel::STEP_LEAVE), ("room leave", room::LEAVE), ("room close", room::CLOSE), ("pop enter", moves.pop.enter), ("pop leave", moves.pop.leave), ("sheet enter", moves.dialog.enter), ("sheet dim", moves.dialog.dim), ("sheet leave", moves.dialog.leave)] {
			let length = mv.length.as_secs_f64();
			let at = |frame: f64| easing(mv.curve).sample((frame / 120. / length).min(1.) as f32);
			let step = (1..=(length * 120.).ceil() as u32).map(|frame| at(f64::from(frame)) - at(f64::from(frame - 1))).fold(0., f32::max);
			assert!(step <= 0.1, "{name} changes {step:.3} of its look in one frame");
		}
	}
}
