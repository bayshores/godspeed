//! The slider: the round knob of `kit::knob` on a rounded track, filled up to the knob, with a dot
//! at each stop worth marking. Used by Settings, Appearance (Text size, Darkness) and the model
//! menu (Effort). A press on the knob holds it where it was grabbed, a press on the track brings
//! the knob there, and a drag follows the pointer wherever it goes until it is let go, then settles
//! on the nearest stop. Clicks and arrow keys glide.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Bounds, Div, ElementId, Entity, EntityId, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, Role as A11yRole, SharedString, Stateful, TestSupportExt as _, Window,
	canvas, div, fill, point, px, relative, size,
};

use crate::derive::haptic::slider_lands_on_mark;
use crate::kit::knob::{self, OnDrag, OnLost};
use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::{self, Travel};
use crate::os::haptic;

/// The knob's side, the track's height and a stop's dot.
pub(crate) const THUMB_SIZE: f32 = 20.;
const TRACK_HEIGHT: f32 = 8.;
const TICK_SIZE: f32 = 4.;
/// Pointer movement beyond this many points turns a press into a continuous drag.
const DRAG_THRESHOLD: f32 = 3.;

/// Callback when the learner picks a discrete stop index (`0..count`).
pub(crate) type OnStop = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Which stops show a tick.
#[derive(Clone, Copy)]
pub(crate) enum Ticks {
	Every,
	/// Only these stops, as marks for good values on a long slider.
	At(&'static [usize]),
}

impl Ticks {
	fn shows(self, stop: usize) -> bool {
		match self {
			Ticks::Every => true,
			Ticks::At(stops) => stops.contains(&stop),
		}
	}
}

/// Parameters for one discrete slider.
pub(crate) struct DiscreteSliderSpec {
	/// Unique key for drag state, bounds measurement, and glide transition.
	pub(crate) id: SharedString,
	/// Region name (`reg:<region>`) for layout checks.
	pub(crate) region: SharedString,
	/// Namespace for stop cell ids (`ctl:<cell_page>:<cell_prefix>-<i>`).
	pub(crate) cell_page: &'static str,
	pub(crate) cell_prefix: SharedString,
	/// Accessible name for screen readers (for example `"Text size"` or `"Effort"`).
	pub(crate) label: SharedString,
	/// Human-readable current value announced by screen readers (for example `"100%"` or `"High"`).
	pub(crate) value_text: SharedString,
	pub(crate) count: usize,
	pub(crate) active_idx: usize,
	pub(crate) filled: Hsla,
	pub(crate) empty: Hsla,
	pub(crate) ticks: Ticks,
	/// Whether the slider takes Tab focus and handles Left/Right/Up/Down/Home/End directly
	/// (`true` on Settings, `false` inside a keyboard-managed popover where the popover owns keys).
	pub(crate) focusable: bool,
	/// Generation counter; bumping it (e.g., on popup reopen) clears drag state and places the
	/// thumb at rest immediately without sliding from a previous open.
	pub(crate) reset_gen: u64,
	pub(crate) on_pick: OnStop,
	/// The stop under the pointer while the thumb is dragged, when the drag is only shown and the
	/// stop it is let go at is picked. None picks each stop the drag passes.
	pub(crate) on_slide: Option<OnStop>,
}

/// Maps a local pointer x position along a slider track of width `track_w` to a normalized
/// thumb center ratio (`0.0..=1.0`).
pub(crate) fn ratio_for_x(local_x: f32, track_w: f32) -> f32 {
	if track_w <= THUMB_SIZE {
		return 0.;
	}
	let half = THUMB_SIZE * 0.5;
	let usable = (track_w - THUMB_SIZE).max(1.);
	((local_x - half) / usable).clamp(0., 1.)
}

/// Maps a local pointer x position along a slider track of width `track_w` to its nearest stop in
/// `0..count`.
pub(crate) fn stop_for_x(local_x: f32, track_w: f32, count: usize) -> usize {
	let max_idx = count.saturating_sub(1);
	if max_idx == 0 || track_w <= THUMB_SIZE {
		return 0;
	}
	(ratio_for_x(local_x, track_w) * max_idx as f32).round() as usize
}

/// Returns the normalized thumb center ratio (`0.0..=1.0`) for `stop_idx` out of `count` stops.
pub(crate) fn thumb_ratio(stop_idx: usize, count: usize) -> f32 {
	let max_idx = count.saturating_sub(1);
	if max_idx == 0 { 0. } else { (stop_idx.min(max_idx) as f32) / (max_idx as f32) }
}

#[derive(Clone, Copy, Default)]
struct SliderDrag {
	open_gen: u64,
	dragging: bool,
	drag_moved: bool,
	down_x: f32,
	/// How far from the knob's center it was grabbed, kept for the whole drag so the knob never
	/// jumps under the pointer. Zero after a press on the track.
	grab: f32,
	draft_idx: Option<usize>,
	pointer_ratio: Option<f32>,
	hovered_track: bool,
	hovered_stop: Option<usize>,
	last_hovered_stop: Option<usize>,
}

impl SliderDrag {
	fn cleared_drag(&mut self) {
		self.dragging = false;
		self.drag_moved = false;
		self.draft_idx = None;
		self.pointer_ratio = None;
	}
}

struct TrackDraw {
	ratio: f32,
	count: usize,
	ticks: Ticks,
	filled: Hsla,
	empty: Hsla,
	hover: f32,
	press: f32,
	hovered_tick: Option<(usize, f32)>,
}

/// The track, its dots and the knob. While `drag` is set the pointer is followed from here, over
/// the slider or off it.
fn track_canvas(draw: TrackDraw, bounds_cell: Rc<Cell<Bounds<Pixels>>>, drag: Option<(OnDrag, OnDrag, OnLost)>) -> AnyElement {
	canvas(
		move |bounds, _, _| bounds_cell.set(bounds),
		move |bounds, (), window, _| {
			if let Some((on_move, on_up, on_lost)) = drag {
				knob::follow_drag(on_move, on_up, on_lost, window);
			}
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= THUMB_SIZE || h <= 0. {
				return;
			}
			let half = THUMB_SIZE * 0.5;
			let thumb_cx = half + (w - THUMB_SIZE) * draw.ratio.clamp(0., 1.);
			let track_y = (h - TRACK_HEIGHT) * 0.5;
			let bar = |from: f32, to: f32| Bounds::new(bounds.origin + point(px(from), px(track_y)), size(px(to - from), px(TRACK_HEIGHT)));
			window.paint_quad(fill(bar(0., w), draw.empty).corner_radii(px(TRACK_HEIGHT * 0.5)));
			window.paint_quad(fill(bar(0., thumb_cx), draw.filled).corner_radii(px(TRACK_HEIGHT * 0.5)));
			if draw.count > 1 {
				let tick_y = (h - TICK_SIZE) * 0.5;
				for idx in (0..draw.count).filter(|idx| draw.ticks.shows(*idx)) {
					// A dot sits where the knob's center rests on that stop.
					let stop_cx = half + (w - THUMB_SIZE) * thumb_ratio(idx, draw.count);
					// Dark on the filled part and light on the empty part, so it shows on both.
					let base = if stop_cx <= thumb_cx { gpui_kit::black().opacity(0.45) } else { draw.filled.opacity(0.55) };
					let color = match draw.hovered_tick {
						Some((hi, t)) if hi == idx && stop_cx > thumb_cx => draw.filled.opacity(0.55 + 0.45 * t),
						_ => base,
					};
					let tick = Bounds::new(bounds.origin + point(px(stop_cx - TICK_SIZE * 0.5), px(tick_y)), size(px(TICK_SIZE), px(TICK_SIZE)));
					window.paint_quad(fill(tick, color).corner_radii(px(TICK_SIZE * 0.5)));
				}
			}
			knob::paint(bounds.origin + point(px(thumb_cx), px(h * 0.5)), THUMB_SIZE, gpui_kit::white(), draw.hover, draw.press, window);
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

fn stop_cells(spec: &DiscreteSliderSpec, count: usize, drag: &Entity<SliderDrag>, parent: EntityId) -> Vec<AnyElement> {
	let spans = count.saturating_sub(1) as f32;
	(0..count)
		.map(|i| {
			let d_hover = drag.clone();
			let id = ctl(spec.cell_page, &format!("{}-{i}", spec.cell_prefix));
			// Voronoi-aligned widths (half-width ends, full-width interior) so a cell's hover zone
			// matches `stop_for_x` across the track.
			let cell = if count <= 1 {
				div().flex_1()
			} else if i == 0 || i + 1 == count {
				div().w(relative(0.5 / spans))
			} else {
				div().w(relative(1.0 / spans))
			};
			cell
				.id(id)
				.h_full()
				.cursor_pointer()
				.on_hover(move |over, _, cx| {
					let cur = d_hover.read(cx).hovered_stop;
					let next = if *over { Some(i) } else if cur == Some(i) { None } else { cur };
					if next != cur {
						d_hover.update(cx, |d, _| {
							d.hovered_stop = next;
							if let Some(stop) = next {
								d.last_hovered_stop = Some(stop);
							}
						});
						cx.notify(parent);
					}
				})
				.test_support()
				.into_any_element()
		})
		.collect()
}

#[derive(Clone)]
struct DragHost {
	drag: Entity<SliderDrag>,
	bounds: Rc<Cell<Bounds<Pixels>>>,
	on_pick: OnStop,
	on_slide: Option<OnStop>,
	count: usize,
	ticks: Ticks,
	/// The stop the knob shows as the press lands.
	shown_idx: usize,
	parent: EntityId,
}

impl DragHost {
	/// Where the knob's center would be for the pointer at `at`, along the track: its x from the
	/// track's left edge, its ratio and its nearest stop. None before the track is laid out.
	fn stop_at(&self, at: Point<Pixels>, grab: f32) -> Option<(f32, f32, usize)> {
		let b = self.bounds.get();
		let w = f32::from(b.size.width);
		(w > THUMB_SIZE).then(|| {
			let local_x = f32::from(at.x - b.origin.x) - grab;
			(local_x, ratio_for_x(local_x, w), stop_for_x(local_x, w, self.count))
		})
	}

	/// A tap on the trackpad when the knob comes onto a different marked stop than the one it showed.
	fn tap_on_mark(&self, shown: Option<usize>, idx: usize) {
		if slider_lands_on_mark(shown, idx, self.ticks.shows(idx)) {
			haptic::snap();
		}
	}

	/// With `on_slide`, a press and a drag only show the stop, and letting go picks it.
	fn shown(&self) -> OnStop {
		self.on_slide.clone().unwrap_or_else(|| self.on_pick.clone())
	}

	/// The pointer moved with the button held.
	fn moved(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
		let cur = *self.drag.read(cx);
		if !cur.dragging {
			return;
		}
		let Some((local_x, ratio, idx)) = self.stop_at(at, cur.grab) else { return };
		if !(cur.drag_moved || (local_x - cur.down_x).abs() > DRAG_THRESHOLD) {
			return;
		}
		self.drag.update(cx, |d, _| (d.drag_moved, d.draft_idx, d.pointer_ratio) = (true, Some(idx), Some(ratio)));
		if cur.draft_idx != Some(idx) {
			self.tap_on_mark(cur.draft_idx, idx);
			self.shown()(idx, window, cx);
		}
		cx.notify(self.parent);
	}

	/// The button was let go at `at`, anywhere, and the stop under the knob is picked; or, with no
	/// `at`, the release was lost and the stop the knob shows is.
	fn let_go(&self, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
		let cur = *self.drag.read(cx);
		if !cur.dragging {
			return;
		}
		let shown = cur.draft_idx.unwrap_or(self.shown_idx);
		// A press never dragged ends on the stop it showed, wherever the pointer drifted to.
		let idx = at.filter(|_| cur.drag_moved).and_then(|at| self.stop_at(at, cur.grab)).map_or(shown, |(_, _, idx)| idx);
		self.drag.update(cx, |d, _| d.cleared_drag());
		self.tap_on_mark(cur.draft_idx, idx);
		if self.on_slide.is_some() || cur.draft_idx != Some(idx) {
			(self.on_pick)(idx, window, cx);
		}
		cx.notify(self.parent);
	}
}

fn wire_drag(track: Stateful<Div>, host: DragHost) -> Stateful<Div> {
	let (d_hover, parent, up, up_out) = (host.drag.clone(), host.parent, host.clone(), host.clone());
	track
		// A press let go before a frame was painted: the drag's own listeners are not there yet.
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| up.let_go(Some(event.position), window, cx))
		.on_mouse_up_out(MouseButton::Left, move |event: &MouseUpEvent, window, cx| up_out.let_go(Some(event.position), window, cx))
		.on_hover(move |over, _, cx| {
			if d_hover.read(cx).hovered_track != *over {
				d_hover.update(cx, |d, _| {
					d.hovered_track = *over;
					if !*over {
						d.hovered_stop = None;
					}
				});
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			window.prevent_default();
			let Some((local_x, _, idx)) = host.stop_at(event.position, 0.) else { return };
			let w = f32::from(host.bounds.get().size.width);
			let knob_cx = THUMB_SIZE * 0.5 + (w - THUMB_SIZE) * thumb_ratio(host.shown_idx, host.count);
			let held = knob::grab(local_x - knob_cx, THUMB_SIZE);
			let (grab, idx) = held.map_or((0., idx), |grab| (grab, host.shown_idx));
			host.drag.update(cx, |d, _| {
				(d.dragging, d.drag_moved, d.down_x, d.grab, d.draft_idx, d.pointer_ratio) = (true, false, local_x - grab, grab, Some(idx), None);
			});
			if held.is_none() {
				host.tap_on_mark(Some(host.shown_idx), idx);
				host.shown()(idx, window, cx);
			}
			cx.notify(host.parent);
		})
}

/// A slider a key high: one Tab stop (`Role::Slider`, stepped with Left/Right/Up/Down/Home/End),
/// the knob gliding to a click or a key's stop and following a drag.
pub(crate) fn discrete_slider(spec: DiscreteSliderSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let count = spec.count.max(1);
	let saved_idx = spec.active_idx.min(count - 1);
	let drag = window.use_keyed_state(ElementId::Name(format!("slider-drag:{}", spec.id).into()), cx, |_, _| SliderDrag { open_gen: spec.reset_gen, ..SliderDrag::default() });
	let bounds_cell = window.use_keyed_state(ElementId::Name(format!("slider-bounds:{}", spec.id).into()), cx, |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default()))).read(cx).clone();
	let just_reset = drag.read(cx).open_gen != spec.reset_gen;
	if just_reset {
		drag.update(cx, |d, _| *d = SliderDrag { open_gen: spec.reset_gen, ..SliderDrag::default() });
	}
	let drag_state = *drag.read(cx);
	let shown_idx = drag_state.draft_idx.unwrap_or(saved_idx).min(count - 1);
	let target_ratio = drag_state.pointer_ratio.unwrap_or_else(|| thumb_ratio(shown_idx, count));
	let (glide_move, hover_move, press_moves) = {
		let moves = &cx.look().moves;
		(if drag_state.drag_moved || just_reset { Move::NONE } else { moves.turn }, if just_reset { Move::NONE } else { moves.hover.enter }, moves.press)
	};
	let (drawn_ratio, hover_t, press_t, tick_hover_t) = window.with_element_namespace(ElementId::Name(format!("slider-motion:{}", spec.id).into()), |window| {
		let ratio = motion::to("ratio", target_ratio, glide_move, Travel::Place, window, cx);
		let hover = motion::to("hover", if drag_state.hovered_track || drag_state.dragging { 1. } else { 0. }, hover_move, Travel::Tone, window, cx);
		let press = if just_reset { motion::to("press", 0., Move::NONE, Travel::Place, window, cx) } else { motion::pressed(drag_state.dragging, &press_moves, window, cx) };
		let tick_hover = motion::to("tick-hover", if drag_state.hovered_stop.is_some() { 1. } else { 0. }, hover_move, Travel::Tone, window, cx);
		(ratio, hover, press, tick_hover)
	});
	let hovered_tick = drag_state.hovered_stop.or(drag_state.last_hovered_stop).filter(|_| tick_hover_t > 0.01).map(|idx| (idx, tick_hover_t));
	let draw = TrackDraw { ratio: drawn_ratio, count, ticks: spec.ticks, filled: spec.filled, empty: spec.empty, hover: hover_t, press: press_t, hovered_tick };
	let parent = window.current_view();
	let host = DragHost { drag: drag.clone(), bounds: bounds_cell.clone(), on_pick: spec.on_pick.clone(), on_slide: spec.on_slide.clone(), count, ticks: spec.ticks, shown_idx, parent };
	let follow = drag_state.dragging.then(|| {
		let (moved, let_go, lost) = (host.clone(), host.clone(), host.clone());
		let on_move: OnDrag = Rc::new(move |at, window, cx| moved.moved(at, window, cx));
		let on_up: OnDrag = Rc::new(move |at, window, cx| let_go.let_go(Some(at), window, cx));
		let on_lost: OnLost = Rc::new(move |window, cx| lost.let_go(None, window, cx));
		(on_move, on_up, on_lost)
	});
	let canvas_el = track_canvas(draw, bounds_cell, follow);
	let stops = stop_cells(&spec, count, &drag, parent);
	let slider_id = ctl(spec.cell_page, &spec.cell_prefix);
	let on_key_pick = spec.on_pick.clone();
	let slider_ctl = div()
		.id(slider_id.clone())
		.relative()
		.size_full()
		.role(A11yRole::Slider)
		.aria_label(spec.label)
		.aria_numeric_value(shown_idx as f64)
		.aria_min_numeric_value(0.)
		.aria_max_numeric_value(count.saturating_sub(1) as f64)
		.aria_numeric_value_step(1.)
		.aria_value(spec.value_text)
		.when(spec.focusable, |el| {
			el.on_key_down(move |event: &KeyDownEvent, window, cx| {
				if event.keystroke.modifiers.modified() {
					return;
				}
				let next = match event.keystroke.key.as_str() {
					"left" | "down" => Some(shown_idx.saturating_sub(1)),
					"right" | "up" => Some((shown_idx + 1).min(count - 1)),
					"home" => Some(0),
					"end" => Some(count - 1),
					_ => None,
				};
				if let Some(idx) = next {
					cx.stop_propagation();
					if idx != shown_idx {
						on_key_pick(idx, window, cx);
					}
				}
			})
		})
		.child(canvas_el)
		.child(h_flex().size_full().children(stops))
		.test_support();
	let slider_el = if spec.focusable {
		focus::take(slider_ctl, &slider_id, cx.look().tokens.radius.key, window, cx).into_any_element()
	} else {
		slider_ctl.into_any_element()
	};
	let track = div().id(reg(&spec.region)).relative().w_full().h(cx.look().tokens.size.key).cursor_pointer();
	wire_drag(track, host).child(slider_el)
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn discrete_slider_maps_pointer_positions_and_ratios_cleanly_for_any_stop_count() {
		for count in [2usize, 4, 6, 8] {
			assert_eq!(stop_for_x(0., 220., count), 0);
			assert_eq!(stop_for_x(7., 220., count), 0);
			assert_eq!(stop_for_x(213., 220., count), count - 1);
			assert_eq!(stop_for_x(999., 220., count), count - 1);
			assert!((thumb_ratio(0, count) - 0.).abs() < 1e-4);
			assert!((thumb_ratio(count - 1, count) - 1.).abs() < 1e-4);
			for i in 0..count {
				let track_w = 220.;
				let x = THUMB_SIZE * 0.5 + (track_w - THUMB_SIZE) * thumb_ratio(i, count);
				assert_eq!(stop_for_x(x, track_w, count), i, "stop {i} of {count} should round-trip");
			}
			// Voronoi-weighted cell centers also round-trip to their exact stop index.
			let spans = (count - 1) as f32;
			let track_w = 214.;
			for i in 0..count {
				let center = if i == 0 {
					track_w * (0.25 / spans)
				} else if i + 1 == count {
					track_w * (1. - 0.25 / spans)
				} else {
					track_w * (i as f32 / spans)
				};
				assert_eq!(stop_for_x(center, track_w, count), i, "cell {i} of {count} center should map cleanly");
			}
		}
		assert_eq!(stop_for_x(50., 220., 1), 0);
		assert_eq!(thumb_ratio(0, 1), 0.);
	}
}
