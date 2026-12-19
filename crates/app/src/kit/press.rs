//! How every pressable part answers a press, the same as a key: it takes a tone step and squeezes
//! about its center to `tile_scale`, and nothing sinks, grows or bounces. A `Key` and a part that
//! cannot be a key (a menu's row, a switch, a picture) share the wiring, the move and the squeeze.

use gpui_kit::{App, ElementId, Entity, InteractiveElement, MouseButton, Window};

use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// Wires `hold` to the left button on `el`, so a part never stays held through a release outside
/// the window or over another part, a pointer that moves on with no button down, or a pointer that
/// leaves. With `stop_drag`, a press does not bubble up to a surrounding bar's window-drag band.
pub(super) fn wire<E: InteractiveElement>(el: E, hold: impl Fn(bool, &mut App) + Clone + 'static, stop_drag: bool) -> E {
	let (down, up, up_out, moved, exit) = (hold.clone(), hold.clone(), hold.clone(), hold.clone(), hold);
	el.on_mouse_down(MouseButton::Left, move |_, _, cx| {
		if stop_drag {
			cx.stop_propagation();
		}
		down(true, cx);
	})
	.capture_any_mouse_up(move |event, _, cx| {
		if event.button == MouseButton::Left {
			up(false, cx);
		}
	})
	.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(false, cx))
	.on_mouse_move(move |event, _, cx| {
		if event.pressed_button != Some(MouseButton::Left) {
			moved(false, cx);
		}
	})
	.on_mouse_exit(move |_, _, cx| exit(false, cx))
}

/// How far a press has come in, 0 at rest to 1 held down, in the look's press move. It keeps its
/// state under the element namespace the caller is in.
pub(super) fn amount(held: bool, window: &mut Window, cx: &mut App) -> f32 {
	let press = cx.look().moves.press;
	motion::to("press", if held { 1. } else { 0. }, if held { press.down } else { press.back }, Travel::Tone, window, cx).clamp(0., 1.)
}

/// How small a press of `amount` squeezes a part, the same for every part; none under Reduce Motion.
pub(crate) fn scale(amount: f32, cx: &App) -> f32 {
	if cx.reduce_motion() {
		return 1.;
	}
	1. - (1. - cx.look().tokens.glass.push.tile_scale) * amount
}

/// The white a press of `amount` adds over a part's tone under the pointer.
pub(crate) fn white_over_hover(amount: f32, cx: &App) -> f32 {
	let push = &cx.look().tokens.glass.push;
	(push.press - push.hover) * amount
}

/// A part's hold on the left button, for a part that is not a `Key` and keeps its own hover.
pub(crate) struct Hold {
	id: ElementId,
	held: Entity<bool>,
}

impl Hold {
	pub(crate) fn new(id: &ElementId, window: &mut Window, cx: &mut App) -> Hold {
		let held = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("held", cx, |_, _| false));
		Hold { id: id.clone(), held }
	}

	/// How far the press has come in, 0 to 1.
	pub(crate) fn amount(&self, window: &mut Window, cx: &mut App) -> f32 {
		let held = *self.held.read(cx);
		window.with_element_namespace(self.id.clone(), |window| amount(held, window, cx))
	}

	/// `el`, held while the left button is down on it.
	pub(crate) fn wire<E: InteractiveElement>(&self, el: E) -> E {
		let held = self.held.clone();
		wire(
			el,
			move |down, cx| {
				held.update(cx, |held, cx| {
					if *held != down {
						*held = down;
						cx.notify();
					}
				});
			},
			false,
		)
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use super::*;

	#[test]
	fn a_press_squeezes_every_part_to_the_zen_press_and_not_at_all_under_reduce_motion() {
		let mut cx = crate::headless::context();
		cx.update(|cx| {
			assert!((scale(1., cx) - 0.985).abs() < 1e-6);
			assert!((white_over_hover(1., cx) - 0.08).abs() < 1e-6);
			cx.set_reduce_motion(true);
			assert_eq!(scale(1., cx), 1.);
		});
	}
}
