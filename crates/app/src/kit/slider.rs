//! Shared discrete slider (`14×14 px` square thumb on an edge-to-edge `2 px` track, optional
//! `4×4 px` flush-aligned stop ticks). Used by Settings -> Appearance (Text size, Dark layer) and
//! the Model+Effort popover (Effort). Clicks and arrow keys glide smoothly via `motion::to`, hover
//! and press respond in `moves.hover` / `moves.press`, and drags track the pointer live before
//! settling onto the nearest discrete stop on release.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Bounds, Div, ElementId, Entity, EntityId, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Role as A11yRole, SharedString, Stateful,
	TestSupportExt as _, Window, canvas, div, fill, point, px, relative, size,
};

use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::look::tint::mix;
use crate::motion::{self, Travel};

/// Thumb side length (`14×14 px`), track thickness (`3 px`), and tick square (`4×4 px`).
pub(crate) const THUMB_SIZE: f32 = 14.;
const TRACK_HEIGHT: f32 = 3.;
const TICK_SIZE: f32 = 4.;
/// Pointer movement beyond this many points turns a press into a continuous drag.
const DRAG_THRESHOLD: f32 = 3.;

/// Callback when the learner picks a discrete stop index (`0..count`).
pub(crate) type OnStop = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Which stops show a tick.
#[derive(Clone, Copy)]
pub(crate) enum Ticks {
	None,
	Every,
	/// Only these stops, as marks for good values on a long slider.
	At(&'static [usize]),
}

impl Ticks {
	fn shows(self, stop: usize) -> bool {
		match self {
			Ticks::None => false,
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

/// Tactile highlight tone for `filled` under hover or drag (`t` in `0.0..=1.0`): a light fill
/// brightens, a dark one deepens.
fn active_thumb_tone(filled: Hsla, t: f32) -> Hsla {
	if t <= 0.001 {
		return filled;
	}
	if filled.l >= 0.5 { filled.blend(Hsla::white().opacity(0.28 * t)) } else { filled.blend(Hsla::black().opacity(0.32 * t)) }
}

#[derive(Clone, Copy, Default)]
struct SliderDrag {
	open_gen: u64,
	dragging: bool,
	drag_moved: bool,
	down_x: f32,
	draft_idx: Option<usize>,
	pointer_ratio: Option<f32>,
	emitted_on_down: Option<usize>,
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
	thumb_tone: Hsla,
	press_offset: f32,
	hovered_tick: Option<(usize, f32)>,
}

fn track_canvas(draw: TrackDraw, bounds_cell: Rc<Cell<Bounds<Pixels>>>) -> AnyElement {
	canvas(
		move |bounds, _, _| bounds_cell.set(bounds),
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= THUMB_SIZE || h <= 0. {
				return;
			}
			let half = THUMB_SIZE * 0.5;
			let thumb_cx = half + (w - THUMB_SIZE) * draw.ratio.clamp(0., 1.);
			let track_y = (h - TRACK_HEIGHT) * 0.5;
			// Edge-to-edge 2 px track spanning [0, w] so it shares exact edges with the header labels.
			let left_w = thumb_cx.clamp(0., w);
			let right_w = (w - thumb_cx).max(0.);
			if left_w > 0. {
				window.paint_quad(fill(Bounds::new(bounds.origin + point(px(0.), px(track_y)), size(px(left_w), px(TRACK_HEIGHT))), draw.filled));
			}
			if right_w > 0. {
				window.paint_quad(fill(Bounds::new(bounds.origin + point(px(thumb_cx), px(track_y)), size(px(right_w), px(TRACK_HEIGHT))), draw.empty));
			}
			if !matches!(draw.ticks, Ticks::None) && draw.count > 1 {
				let tick_half = TICK_SIZE * 0.5;
				let tick_span = (w - TICK_SIZE).max(0.);
				let tick_y = (h - TICK_SIZE) * 0.5;
				for idx in (0..draw.count).filter(|idx| draw.ticks.shows(*idx)) {
					let stop_cx = tick_half + tick_span * thumb_ratio(idx, draw.count);
					let base = if stop_cx <= thumb_cx + 0.5 { draw.filled } else { draw.empty };
					let color = match draw.hovered_tick {
						Some((hi, t)) if hi == idx && t > 0.01 => mix(base, draw.thumb_tone, 0.85 * t),
						_ => base,
					};
					let tick = Bounds::new(bounds.origin + point(px(stop_cx - tick_half), px(tick_y)), size(px(TICK_SIZE), px(TICK_SIZE)));
					window.paint_quad(fill(tick, color));
				}
			}
			let thumb_y = (h - THUMB_SIZE) * 0.5 + draw.press_offset;
			let thumb = Bounds::new(bounds.origin + point(px(thumb_cx - half), px(thumb_y)), size(px(THUMB_SIZE), px(THUMB_SIZE)));
			window.paint_quad(fill(thumb, draw.thumb_tone));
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
			let on_click_pick = spec.on_pick.clone();
			let (d_click, d_hover) = (drag.clone(), drag.clone());
			let id = ctl(spec.cell_page, &format!("{}-{i}", spec.cell_prefix));
			// Voronoi-aligned widths (half-width ends, full-width interior) so cell hit/hover zones
			// match `stop_for_x` across the track.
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
				.on_click(move |_, window, cx| {
					// Pointer clicks are emitted once by `wire_drag`; only synthetic activations
					// (where `emitted_on_down` is None) emit from the cell itself.
					let emitted = d_click.update(cx, |d, _| {
						let prev = d.emitted_on_down.take();
						d.cleared_drag();
						prev
					});
					if emitted.is_none() {
						on_click_pick(i, window, cx);
					}
					cx.notify(parent);
				})
				.test_support()
				.into_any_element()
		})
		.collect()
}

struct DragHost {
	drag: Entity<SliderDrag>,
	bounds: Rc<Cell<Bounds<Pixels>>>,
	on_pick: OnStop,
	on_slide: Option<OnStop>,
	count: usize,
	saved_idx: usize,
	parent: EntityId,
}

fn wire_drag(track: Stateful<Div>, host: DragHost) -> Stateful<Div> {
	let DragHost { drag, bounds, on_pick, on_slide, count, saved_idx, parent } = host;
	// With `on_slide`, a press and a drag only show the stop, and letting go picks it.
	let sliding = on_slide.is_some();
	let shown = on_slide.unwrap_or_else(|| on_pick.clone());
	let (d_hover, d_down, b_down, p_down) = (drag.clone(), drag.clone(), bounds.clone(), shown.clone());
	// A drag whose release was lost picks the stop it shows, as letting go would.
	let (d_move, b_move, p_move, p_lost) = (drag.clone(), bounds.clone(), shown, sliding.then(|| on_pick.clone()));
	let (d_up, b_up, p_up) = (drag.clone(), bounds, on_pick.clone());
	let stop_at = move |b: Bounds<Pixels>, x: Pixels| {
		let w = f32::from(b.size.width);
		(w > THUMB_SIZE).then(|| {
			let local_x = f32::from(x - b.origin.x);
			(local_x, ratio_for_x(local_x, w), stop_for_x(local_x, w, count))
		})
	};
	track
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
			let Some((local_x, _, idx)) = stop_at(b_down.get(), event.position.x) else { return };
			d_down.update(cx, |d, _| {
				(d.dragging, d.drag_moved, d.down_x, d.draft_idx, d.pointer_ratio, d.emitted_on_down) = (true, false, local_x, Some(idx), None, Some(idx));
			});
			p_down(idx, window, cx);
			cx.notify(parent);
		})
		.on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
			let cur = *d_move.read(cx);
			if !cur.dragging {
				return;
			}
			if event.pressed_button != Some(MouseButton::Left) {
				d_move.update(cx, |d, _| {
					d.cleared_drag();
					d.emitted_on_down = None;
				});
				if let (Some(pick), Some(idx)) = (&p_lost, cur.draft_idx) {
					pick(idx, window, cx);
				}
				cx.notify(parent);
				return;
			}
			let Some((local_x, ratio, idx)) = stop_at(b_move.get(), event.position.x) else { return };
			if !(cur.drag_moved || (local_x - cur.down_x).abs() > DRAG_THRESHOLD) {
				return;
			}
			d_move.update(cx, |d, _| {
				(d.drag_moved, d.draft_idx, d.pointer_ratio, d.emitted_on_down) = (true, Some(idx), Some(ratio), Some(idx));
			});
			if cur.draft_idx != Some(idx) {
				p_move(idx, window, cx);
			}
			cx.notify(parent);
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
			let cur = *d_up.read(cx);
			if !cur.dragging {
				return;
			}
			let idx = stop_at(b_up.get(), event.position.x).map_or_else(|| cur.draft_idx.unwrap_or(saved_idx), |(_, _, idx)| idx);
			d_up.update(cx, |d, _| {
				d.cleared_drag();
				d.emitted_on_down = Some(idx);
			});
			if sliding || cur.draft_idx != Some(idx) {
				p_up(idx, window, cx);
			}
			cx.notify(parent);
		})
		.on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
			let cur = *drag.read(cx);
			if !cur.dragging {
				return;
			}
			drag.update(cx, |d, _| {
				d.cleared_drag();
				d.emitted_on_down = None;
			});
			if let Some(idx) = cur.draft_idx
				&& (sliding || idx != saved_idx)
			{
				on_pick(idx, window, cx);
			}
			cx.notify(parent);
		})
}

/// Interactive discrete slider with `28 px` hit height, single Tab stop (`Role::Slider` with
/// Left/Right/Up/Down/Home/End keyboard steps), smooth click/arrow glide, hover/press response,
/// and live pointer drag tracking.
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
	let draw = TrackDraw {
		ratio: drawn_ratio,
		count,
		ticks: spec.ticks,
		filled: spec.filled,
		empty: spec.empty,
		thumb_tone: active_thumb_tone(spec.filled, hover_t),
		press_offset: press_t,
		hovered_tick,
	};
	let canvas_el = track_canvas(draw, bounds_cell.clone());
	let parent = window.current_view();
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
		focus::take(slider_ctl, &slider_id, px(0.), window, cx).into_any_element()
	} else {
		slider_ctl.into_any_element()
	};
	let track = div().id(reg(&spec.region)).relative().w_full().h(cx.look().tokens.size.key).cursor_pointer();
	wire_drag(track, DragHost { drag, bounds: bounds_cell, on_pick: spec.on_pick, on_slide: spec.on_slide, count, saved_idx, parent })
		.child(slider_el)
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
