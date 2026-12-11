//! The color part: a Hue strip and a Strength strip that pick any color at a lightness the app
//! holds, so the words stay readable on every hue, and for a space the eight space colors as quick
//! picks. Used for a space's own color (from the space tab's menu) and for a plain background
//! (Settings, Appearance). While a strip is dragged the window follows on the same frame; the pick
//! is saved when the strip is let go, clicked or stepped with the keys.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Bounds, Corners, ElementId, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Role as A11yRole, TestSupportExt as _,
	Toggled, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, px, rgb, size,
};
use gs_core::contracts::oklch::{Oklch, rgb_of};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::slider::OnStop;
use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;

/// The strips, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Strip {
	Hue,
	Strength,
}

impl Strip {
	const ALL: [Strip; 2] = [Strip::Hue, Strip::Strength];

	fn name(self) -> &'static str {
		match self {
			Strip::Hue => "Hue",
			Strip::Strength => "Strength",
		}
	}

	fn slug(self) -> &'static str {
		match self {
			Strip::Hue => "hue",
			Strip::Strength => "strength",
		}
	}

	/// Where on the strip `pick` sits, 0 at its left end to 1 at its right.
	fn place(self, pick: Oklch) -> f64 {
		match self {
			Strip::Hue => pick.hue / 360.,
			Strip::Strength => (pick.chroma / MOST_CHROMA).clamp(0., 1.),
		}
	}

	/// `pick` with this strip moved to `at`, 0 to 1.
	fn moved(self, pick: Oklch, at: f64) -> Oklch {
		let at = at.clamp(0., 1.);
		match self {
			// The right end is the left end's hue again, so it holds just short of 360.
			Strip::Hue => Oklch { hue: (at * 360.).min(359.9), ..pick },
			Strip::Strength => Oklch { chroma: at * MOST_CHROMA, ..pick },
		}
	}

	/// One press of an arrow key along the strip.
	fn step(self) -> f64 {
		match self {
			Strip::Hue => 3. / 360.,
			Strip::Strength => 0.01 / MOST_CHROMA,
		}
	}
}

/// Chroma at the Strength strip's right end; sRGB lowers it where it cannot show it.
const MOST_CHROMA: f64 = 0.25;
const STRIP_H: f32 = 28.;

/// How far a strip's press reaches past its drawn height, above and below, so it answers across a
/// key's height.
pub(crate) fn strip_reach(cx: &App) -> f32 {
	(f32::from(cx.look().tokens.size.key) - STRIP_H) / 2.
}
const STRIP_RADIUS: f32 = 8.;
/// Two-stop pieces per strip: gpui draws only two-stop gradients.
const PIECES: usize = 18;
const KNOB: f32 = 24.;
/// A quick pick's side.
const PICK_SIDE: f32 = 40.;
/// The square of color inside a quick pick.
const CHIP: f32 = 18.;
const PART_GAP: f32 = 16.;

/// Handles a pick.
pub(crate) type OnPick = Rc<dyn Fn(Oklch, &mut Window, &mut App)>;

/// The eight space colors as quick picks: which one is the color now, and what a press of one does.
pub(crate) struct QuickPicks {
	pub(crate) current: Option<usize>,
	pub(crate) on_pick: OnStop,
}

pub(crate) struct ColorPartSpec {
	/// The controls' page and the first part of their names (`ctl:<page>:<name>-hue`).
	pub(crate) page: &'static str,
	pub(crate) name: &'static str,
	/// The color now; its lightness is the one the strips hold.
	pub(crate) pick: Oklch,
	pub(crate) quick: Option<QuickPicks>,
	/// The pick while a strip is dragged: the window follows it.
	pub(crate) on_slide: OnPick,
	/// The pick once a strip is let go, clicked or stepped: it is saved.
	pub(crate) on_pick: OnPick,
}

/// A color as the part draws it.
fn drawn(pick: Oklch) -> Hsla {
	rgb(rgb_of(pick)).into()
}

/// The strips and the quick picks, as wide as their parent.
pub(crate) fn color_part(spec: ColorPartSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let strips: Vec<AnyElement> = Strip::ALL.into_iter().map(|strip| strip_control(&spec, strip, window, cx)).collect();
	let quick = spec.quick.map(|quick| {
		let tokens = &cx.look().tokens;
		let picks = tokens.spaces.iter().enumerate().map(|(index, colors)| {
			let on_pick = quick.on_pick.clone();
			swatch(ctl(spec.page, &format!("{}-pick-{}", spec.name, index + 1)), colors.fill, quick.current == Some(index), cx)
				.aria_label(format!("Color {}", index + 1))
				.on_click(move |_, window, cx| on_pick(index, window, cx))
				.into_any_element()
		});
		h_flex().w_full().justify_between().children(picks).into_any_element()
	});
	v_flex().id(reg(&format!("{}:{}", spec.page, spec.name))).w_full().gap(px(PART_GAP)).children(strips).children(quick).test_support().into_any_element()
}

/// One color as a key: a glass tile holding a square of the color, lit when it is the one picked.
/// The tile itself is never filled with the color, as no tile on glass is.
fn swatch(id: ElementId, color: Hsla, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(id, KeyKind::Tile)
		.role(A11yRole::RadioButton)
		.aria_toggled(if picked { Toggled::True } else { Toggled::False })
		.corner(tokens.radius.block)
		.size(px(PICK_SIDE))
		.p(px(0.))
		.justify_center()
		.selected(picked)
		.child(div().size(px(CHIP)).rounded(tokens.radius.mark_key).bg(color))
}

/// Which strip is being dragged, per part.
#[derive(Clone, Copy, Default)]
struct Drag(Option<Strip>);

fn strip_control(spec: &ColorPartSpec, strip: Strip, window: &mut Window, cx: &mut App) -> AnyElement {
	let pick = spec.pick;
	let key = format!("{}:{}", spec.page, spec.name);
	let drag = window.use_keyed_state(ElementId::Name(format!("color-part-drag:{key}").into()), cx, |_, _| Drag::default());
	let bounds = window.use_keyed_state(ElementId::Name(format!("color-part-strip:{key}:{}", strip.slug()).into()), cx, |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default()))).read(cx).clone();
	let stops: Vec<Hsla> = (0..=PIECES).map(|i| drawn(strip.moved(pick, i as f64 / PIECES as f64))).collect();
	let at = strip.place(pick) as f32;
	let knob = drawn(pick);
	let at_x = move |bounds: Bounds<Pixels>, x: Pixels| {
		let span = inner(bounds);
		f64::from(f32::from(x - span.left()) / f32::from(span.size.width).max(1.))
	};
	let (on_slide, on_pick) = (spec.on_slide.clone(), spec.on_pick.clone());
	let parent = window.current_view();
	let painted = {
		let bounds = bounds.clone();
		// Drawn its own height, in the middle of a hit area a key high.
		div().relative().w_full().h(px(STRIP_H)).child(canvas(move |laid, _, _| bounds.set(laid), move |laid, _, window, _| paint_strip(&stops, at, knob, laid, window)).absolute().inset_0())
	};
	let id = ctl(spec.page, &format!("{}-{}", spec.name, strip.slug()));
	// The hit area reaches over the room above and below the strip, so the part keeps its layout.
	let reach = strip_reach(cx);
	let (key_pick, down_drag, down_slide, down_bounds) = (on_pick.clone(), drag.clone(), on_slide.clone(), bounds.clone());
	let (move_drag, move_bounds, move_pick) = (drag.clone(), bounds.clone(), on_pick.clone());
	let (up_drag, up_pick, up_bounds) = (drag.clone(), on_pick.clone(), bounds.clone());
	let (out_drag, out_pick) = (drag, on_pick);
	// A drag ends where it is let go, on the strip or off it, and the color there is picked. A move
	// with the button no longer held (its release was missed) ends it with the color shown.
	let control = div()
		.id(id.clone())
		.relative()
		.w_full()
		.h(cx.look().tokens.size.key)
		.my(px(-reach))
		.flex()
		.items_center()
		.cursor_pointer()
		.role(A11yRole::Slider)
		.aria_label(strip.name())
		.aria_numeric_value(strip.place(pick))
		.aria_min_numeric_value(0.)
		.aria_max_numeric_value(1.)
		.child(painted)
		.test_support()
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			down_drag.update(cx, |drag, _| drag.0 = Some(strip));
			down_slide(strip.moved(pick, at_x(down_bounds.get(), event.position.x)), window, cx);
			cx.notify(parent);
		})
		.on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
			if move_drag.read(cx).0 != Some(strip) {
				return;
			}
			if event.pressed_button != Some(MouseButton::Left) {
				move_drag.update(cx, |drag, _| drag.0 = None);
				move_pick(pick, window, cx);
				cx.notify(parent);
				return;
			}
			on_slide(strip.moved(pick, at_x(move_bounds.get(), event.position.x)), window, cx);
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
			if up_drag.read(cx).0 == Some(strip) {
				up_drag.update(cx, |drag, _| drag.0 = None);
				up_pick(strip.moved(pick, at_x(up_bounds.get(), event.position.x)), window, cx);
				cx.notify(parent);
			}
		})
		.on_mouse_up_out(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
			if out_drag.read(cx).0 == Some(strip) {
				out_drag.update(cx, |drag, _| drag.0 = None);
				out_pick(strip.moved(pick, at_x(bounds.get(), event.position.x)), window, cx);
				cx.notify(parent);
			}
		})
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let now = strip.place(pick);
			let next = match event.keystroke.key.as_str() {
				"left" | "down" => now - strip.step(),
				"right" | "up" => now + strip.step(),
				"home" => 0.,
				"end" => 1.,
				_ => return,
			};
			cx.stop_propagation();
			key_pick(strip.moved(pick, next), window, cx);
		});
	focus::take(control, &id, px(STRIP_RADIUS), window, cx).into_any_element()
}

/// The strip's span between the knob's two farthest centers.
fn inner(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
	let half = px(KNOB / 2.);
	Bounds::new(point(bounds.left() + half, bounds.top()), size(bounds.size.width - half * 2., bounds.size.height))
}

/// A strip of short two-stop pieces, its ends rounded, with a round knob in the chosen color
/// inside a white ring at `at`.
fn paint_strip(stops: &[Hsla], at: f32, knob: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
	let piece = bounds.size.width / PIECES as f32;
	let radius = px(STRIP_RADIUS);
	for (i, pair) in stops.windows(2).enumerate() {
		let origin = point(bounds.left() + piece * i as f32, bounds.top());
		// Each piece overlaps the next by a point, so no seam shows between them.
		let width = if i == PIECES - 1 { piece } else { piece + px(1.) };
		let corners = Corners {
			top_left: if i == 0 { radius } else { px(0.) },
			bottom_left: if i == 0 { radius } else { px(0.) },
			top_right: if i == PIECES - 1 { radius } else { px(0.) },
			bottom_right: if i == PIECES - 1 { radius } else { px(0.) },
		};
		let gradient = linear_gradient(90., linear_color_stop(pair[0], 0.), linear_color_stop(pair[1], 1.));
		window.paint_quad(fill(Bounds::new(origin, size(width, bounds.size.height)), gradient).corner_radii(corners));
	}
	let span = inner(bounds);
	let center = point(span.left() + span.size.width * at, bounds.center().y);
	let knob_at = Bounds::new(point(center.x - px(KNOB / 2.), center.y - px(KNOB / 2.)), size(px(KNOB), px(KNOB)));
	window.paint_quad(fill(knob_at, knob).corner_radii(px(KNOB / 2.)).border_widths(px(2.)).border_color(gpui_kit::white().opacity(0.95)));
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_strip_moved_to_a_place_reads_back_there_and_holds_at_its_ends() {
		let pick = Oklch { lightness: 0.722, chroma: 0.1, hue: 120. };
		for strip in Strip::ALL {
			for at in [0., 0.25, 0.8] {
				assert!((strip.place(strip.moved(pick, at)) - at).abs() < 1e-9, "{strip:?} {at}");
			}
			assert_eq!(strip.moved(pick, 1.7), strip.moved(pick, 1.), "past the end holds at the end");
		}
		assert_eq!(Strip::Strength.moved(pick, 0.).chroma, 0., "the left end is gray");
		assert_eq!(Strip::Hue.moved(pick, 0.5).lightness, pick.lightness, "a strip keeps the held lightness");
	}
}
