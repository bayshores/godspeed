//! The color part: a Hue strip and a Strength strip, each under its name, that pick any color at a lightness the app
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
	AnyElement, App, Bounds, Corners, ElementId, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Role as A11yRole, TestSupportExt as _, Toggled, Window, canvas, div, fill,
	linear_color_stop, linear_gradient, point, px, rgb, size,
};
use gs_core::contracts::oklch::{Oklch, most_chroma, rgb_of};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::knob::{self, OnDrag, OnLost};
use crate::kit::slider::OnStop;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;
use crate::look::tint::held_lightness;
use crate::motion::{self, Travel};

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

	/// Where on the strip `pick` sits, 0 at its left end to 1 at its right. The Strength strip runs
	/// from gray to the strongest color a screen shows at that hue, so its whole length is of use.
	fn place(self, pick: Oklch) -> f64 {
		match self {
			Strip::Hue => pick.hue / 360.,
			Strip::Strength => (pick.chroma / most_chroma(pick.lightness, pick.hue).max(1e-6)).clamp(0., 1.),
		}
	}

	/// `pick` with this strip moved to `at`, 0 to 1.
	fn moved(self, pick: Oklch, at: f64) -> Oklch {
		let at = at.clamp(0., 1.);
		match self {
			// The right end is the left end's hue again, so it holds just short of 360.
			// The strength keeps its place on its own strip, whatever the new hue can show.
			Strip::Hue => {
				let hue = (at * 360.).min(359.9);
				Oklch { hue, chroma: Strip::Strength.place(pick) * most_chroma(pick.lightness, hue), ..pick }
			}
			Strip::Strength => Oklch { chroma: at * most_chroma(pick.lightness, pick.hue), ..pick },
		}
	}

	/// One press of an arrow key along the strip.
	fn step(self) -> f64 {
		match self {
			Strip::Hue => 3. / 360.,
			Strip::Strength => 0.02,
		}
	}
}

const STRIP_H: f32 = 28.;

/// How far a strip's press reaches past its drawn height, above and below, so it answers across a
/// key's usual height (40). The strip and its knob keep their size at every text size, so neither
/// does its reach, which stays in the room between it and the names above and below it.
pub(crate) const STRIP_REACH: f32 = (40. - STRIP_H) / 2.;
const STRIP_RADIUS: f32 = 8.;
/// Two-stop pieces per strip: gpui draws only two-stop gradients.
const PIECES: usize = 18;
const KNOB: f32 = 24.;
/// The square of color inside a quick pick.
const CHIP: f32 = 18.;
const PART_GAP: f32 = 16.;
/// Between a strip's name and the strip.
const LABEL_GAP: f32 = 8.;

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

/// `pick` as a strip shows it: its hue and its place on the Strength strip at the lightness the
/// space colors are held at, so the strips of a color held dark (a plain background) still read.
fn bright(pick: Oklch) -> Hsla {
	let lightness = held_lightness();
	drawn(Oklch { lightness, chroma: Strip::Strength.place(pick) * most_chroma(lightness, pick.hue), hue: pick.hue })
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
		.size(tokens.size.key)
		.p(px(0.))
		.justify_center()
		.selected(picked)
		.child(div().size(px(CHIP)).rounded(tokens.radius.mark_key).bg(color))
}

/// What the pointer does to a part's strips.
#[derive(Clone, Copy, Default)]
struct Drag {
	/// The strip being dragged, and how far from its knob's center the knob was grabbed (zero after
	/// a press on the strip itself).
	held: Option<(Strip, f32)>,
	/// The strip under the pointer.
	over: Option<Strip>,
}

/// Where `key` takes `strip`'s knob along the strip, 0 to 1, or nothing for a key that moves none.
fn stepped(strip: Strip, pick: Oklch, key: &str) -> Option<f64> {
	let now = strip.place(pick);
	Some(match key {
		"left" | "down" => now - strip.step(),
		"right" | "up" => now + strip.step(),
		"home" => 0.,
		"end" => 1.,
		_ => return None,
	})
}

/// The strip drawn its own height, in the middle of a hit area a key high, with its knob at `at`
/// along it in `tone` and under the pointer's `hover` and `press`. While `follow` is given, its
/// drag is followed across the window.
fn painted_strip(bounds: Rc<Cell<Bounds<Pixels>>>, stops: Vec<Hsla>, at: f32, tone: Hsla, hover: f32, press: f32, follow: Option<(OnDrag, OnDrag, OnLost)>) -> gpui_kit::Div {
	div().relative().w_full().h(px(STRIP_H)).child(
		canvas(
			move |laid, _, _| bounds.set(laid),
			move |laid, _, window, _| {
				if let Some((on_move, on_up, on_lost)) = follow {
					knob::follow_drag(on_move, on_up, on_lost, window);
				}
				paint_strip(&stops, laid, window);
				let span = inner(laid);
				knob::paint(point(span.left() + span.size.width * at, laid.center().y), KNOB, tone, hover, press, window);
			},
		)
		.absolute()
		.inset_0(),
	)
}

fn strip_control(spec: &ColorPartSpec, strip: Strip, window: &mut Window, cx: &mut App) -> AnyElement {
	let pick = spec.pick;
	let key = format!("{}:{}", spec.page, spec.name);
	let drag = window.use_keyed_state(ElementId::Name(format!("color-part-drag:{key}").into()), cx, |_, _| Drag::default());
	let bounds = window.use_keyed_state(ElementId::Name(format!("color-part-strip:{key}:{}", strip.slug()).into()), cx, |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default()))).read(cx).clone();
	let stops: Vec<Hsla> = (0..=PIECES).map(|i| bright(strip.moved(pick, i as f64 / PIECES as f64))).collect();
	let at = strip.place(pick) as f32;
	let tone = drawn(pick);
	let state = *drag.read(cx);
	let held = state.held.is_some_and(|(held, _)| held == strip);
	let (hover, press) = window.with_element_namespace(ElementId::Name(format!("color-part-motion:{key}:{}", strip.slug()).into()), |window| {
		let moves = &cx.look().moves;
		let (enter, press) = (moves.hover.enter, moves.press);
		(motion::to("hover", if held || state.over == Some(strip) { 1. } else { 0. }, enter, Travel::Tone, window, cx), motion::pressed(held, &press, window, cx))
	});
	// The pointer's place along the strip, 0 to 1, for a knob grabbed `grab` points off its center.
	let at_x = move |bounds: Bounds<Pixels>, x: Pixels, grab: f32| {
		let span = inner(bounds);
		f64::from((f32::from(x - span.left()) - grab) / f32::from(span.size.width).max(1.))
	};
	let (on_slide, on_pick) = (spec.on_slide.clone(), spec.on_pick.clone());
	let parent = window.current_view();
	// A drag is followed wherever the pointer goes, and ends where it is let go with the color the
	// knob shows there. One whose release was lost ends with the color shown.
	let let_go = {
		let (bounds, drag, on_pick) = (bounds.clone(), drag.clone(), on_pick);
		Rc::new(move |at: Option<Pixels>, window: &mut Window, cx: &mut App| {
			let Some((_, grab)) = drag.read(cx).held.filter(|(held, _)| *held == strip) else { return };
			drag.update(cx, |drag, _| drag.held = None);
			on_pick(at.map_or(pick, |x| strip.moved(pick, at_x(bounds.get(), x, grab))), window, cx);
			cx.notify(parent);
		})
	};
	let follow = state.held.filter(|_| held).map(|(_, grab)| {
		let (move_bounds, up, lost) = (bounds.clone(), let_go.clone(), let_go.clone());
		let on_move: OnDrag = Rc::new(move |at, window, cx| on_slide(strip.moved(pick, at_x(move_bounds.get(), at.x, grab)), window, cx));
		let on_up: OnDrag = Rc::new(move |at, window, cx| up(Some(at.x), window, cx));
		let on_lost: OnLost = Rc::new(move |window, cx| lost(None, window, cx));
		(on_move, on_up, on_lost)
	});
	let painted = painted_strip(bounds.clone(), stops, at, tone, hover, press, follow);
	let id = ctl(spec.page, &format!("{}-{}", spec.name, strip.slug()));
	// The hit area reaches over the room above and below the strip, so the part keeps its layout.
	let (key_pick, down_drag, down_slide, down_bounds, over_drag, up, up_out) = (spec.on_pick.clone(), drag.clone(), spec.on_slide.clone(), bounds, drag, let_go.clone(), let_go);
	let control = div()
		.id(id.clone())
		.relative()
		.w_full()
		.h(px(STRIP_H + 2. * STRIP_REACH))
		.my(px(-STRIP_REACH))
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
		.on_hover(move |over, _, cx| {
			let now = over_drag.read(cx).over;
			let next = if *over { Some(strip) } else if now == Some(strip) { None } else { now };
			if next != now {
				over_drag.update(cx, |drag, _| drag.over = next);
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			window.prevent_default();
			let span = inner(down_bounds.get());
			let from_knob = f32::from(event.position.x - span.left()) - f32::from(span.size.width) * at;
			let held = knob::grab(from_knob, KNOB);
			let grab = held.unwrap_or(0.);
			down_drag.update(cx, |drag, _| drag.held = Some((strip, grab)));
			if held.is_none() {
				down_slide(strip.moved(pick, at_x(down_bounds.get(), event.position.x, 0.)), window, cx);
			}
			cx.notify(parent);
		})
		// A press let go before a frame was painted: the drag's own listeners are not there yet.
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| up(Some(event.position.x), window, cx))
		.on_mouse_up_out(MouseButton::Left, move |event: &MouseUpEvent, window, cx| up_out(Some(event.position.x), window, cx))
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let Some(next) = stepped(strip, pick, event.keystroke.key.as_str()) else { return };
			cx.stop_propagation();
			key_pick(strip.moved(pick, next), window, cx);
		});
	let name = Words::new(strip.name(), Role::Ui, cx.look().tokens.text.one).named(spec.page, &format!("{}-{}-lbl", spec.name, strip.slug()));
	v_flex().w_full().gap(px(LABEL_GAP)).child(name).child(focus::take(control, &id, px(STRIP_RADIUS), window, cx)).into_any_element()
}

/// The strip's span between the knob's two farthest centers.
fn inner(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
	let half = px(KNOB / 2.);
	Bounds::new(point(bounds.left() + half, bounds.top()), size(bounds.size.width - half * 2., bounds.size.height))
}

/// A strip of short two-stop pieces, its ends rounded.
fn paint_strip(stops: &[Hsla], bounds: Bounds<Pixels>, window: &mut Window) {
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

	/// The whole Strength strip is of use on a color held dark, where a screen shows little
	/// strength: a saved pick reads back where it was let go, and the knob keeps its place as the
	/// hue changes.
	#[test]
	fn strength_runs_to_what_the_screen_shows_and_keeps_its_place_across_hues() {
		use gs_core::contracts::oklch::oklch_of;

		for hue in [30., 140., 260., 330.] {
			let dark = Oklch { lightness: 0.28, chroma: 0., hue };
			for at in [0.5, 1.] {
				let picked = Strip::Strength.moved(dark, at);
				let saved = Oklch { lightness: dark.lightness, ..oklch_of(rgb_of(picked)) };
				assert!((Strip::Strength.place(saved) - at).abs() < 0.06, "hue {hue}: let go at {at}, read back at {}", Strip::Strength.place(saved));
				let turned = Strip::Hue.moved(picked, 0.7);
				assert!((Strip::Strength.place(turned) - at).abs() < 1e-6, "hue {hue}: the knob moved from {at} when the hue changed");
			}
		}
	}
}
