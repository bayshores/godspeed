//! Shared discrete slider (`14×14 px` square thumb on a `2 px` track, optional `4×4 px` stop
//! ticks). Used by Settings -> Appearance (Text size) and the Model+Effort popover (Effort).
//! Clicks and arrow keys glide smoothly via `motion::to`; drags track the pointer live and settle
//! onto the nearest discrete stop on release.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Bounds, Div, ElementId, Entity, EntityId, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Stateful, TestSupportExt as _,
	Window, canvas, div, fill, point, px, size,
};

use crate::kit::{ctl, focus, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::{self, Travel};

/// Thumb side length (`14×14 px`), track thickness (`2 px`), and tick square (`4×4 px`).
pub(crate) const THUMB_SIZE: f32 = 14.;
const TRACK_HEIGHT: f32 = 2.;
const TICK_SIZE: f32 = 4.;
/// Pointer movement beyond this many points turns a press into a continuous drag.
const DRAG_THRESHOLD: f32 = 3.;

/// Callback when the learner picks a discrete stop index (`0..count`).
pub(crate) type OnStop = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Parameters for one discrete slider.
pub(crate) struct DiscreteSliderSpec {
	/// Unique key for drag state, bounds measurement, and glide transition.
	pub(crate) id: SharedString,
	/// Region name (`reg:<region>`) for layout checks.
	pub(crate) region: SharedString,
	/// Namespace for stop cell ids (`ctl:<cell_page>:<cell_prefix>-<i>`).
	pub(crate) cell_page: &'static str,
	pub(crate) cell_prefix: SharedString,
	pub(crate) count: usize,
	pub(crate) active_idx: usize,
	pub(crate) filled: Hsla,
	pub(crate) empty: Hsla,
	pub(crate) show_ticks: bool,
	/// Whether each stop cell takes its own tab focus (`true` on Settings, `false` inside a
	/// keyboard-managed popover where Left/Right step the slider directly).
	pub(crate) focus_cells: bool,
	/// Generation counter; bumping it (e.g., on popup reopen) clears drag state and places the
	/// thumb at rest immediately without sliding from a previous open.
	pub(crate) reset_gen: u64,
	pub(crate) on_pick: OnStop,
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
	draft_idx: Option<usize>,
	pointer_ratio: Option<f32>,
	emitted_on_down: Option<usize>,
}

fn track_canvas(ratio: f32, count: usize, show_ticks: bool, filled_color: Hsla, empty_color: Hsla, bounds_cell: Rc<Cell<Bounds<Pixels>>>) -> AnyElement {
	canvas(
		move |bounds, _, _| bounds_cell.set(bounds),
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= THUMB_SIZE || h <= 0. {
				return;
			}
			let half = THUMB_SIZE * 0.5;
			let usable = w - THUMB_SIZE;
			let thumb_cx = half + usable * ratio.clamp(0., 1.);
			let track_y = (h - TRACK_HEIGHT) * 0.5;
			let left_w = (thumb_cx - half).max(0.);
			let right_w = (w - half - thumb_cx).max(0.);
			if left_w > 0. {
				window.paint_quad(fill(Bounds::new(bounds.origin + point(px(half), px(track_y)), size(px(left_w), px(TRACK_HEIGHT))), filled_color));
			}
			if right_w > 0. {
				window.paint_quad(fill(Bounds::new(bounds.origin + point(px(thumb_cx), px(track_y)), size(px(right_w), px(TRACK_HEIGHT))), empty_color));
			}
			if show_ticks && count > 1 {
				let tick_half = TICK_SIZE * 0.5;
				let tick_y = (h - TICK_SIZE) * 0.5;
				for idx in 0..count {
					let stop_cx = half + usable * thumb_ratio(idx, count);
					let color = if stop_cx <= thumb_cx + 0.5 { filled_color } else { empty_color };
					let tick = Bounds::new(bounds.origin + point(px(stop_cx - tick_half), px(tick_y)), size(px(TICK_SIZE), px(TICK_SIZE)));
					window.paint_quad(fill(tick, color));
				}
			}
			let thumb = Bounds::new(bounds.origin + point(px(thumb_cx - half), px((h - THUMB_SIZE) * 0.5)), size(px(THUMB_SIZE), px(THUMB_SIZE)));
			window.paint_quad(fill(thumb, filled_color));
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

fn stop_cells(spec: &DiscreteSliderSpec, count: usize, drag: &Entity<SliderDrag>, parent: EntityId, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	(0..count)
		.map(|i| {
			let (on_click_pick, on_key_pick, d_click) = (spec.on_pick.clone(), spec.on_pick.clone(), drag.clone());
			let id = ctl(spec.cell_page, &format!("{}-{i}", spec.cell_prefix));
			let seg = div()
				.id(id.clone())
				.flex_1()
				.h_full()
				.cursor_pointer()
				.on_click(move |_, window, cx| {
					let emitted = d_click.update(cx, |d, _| {
						let prev = d.emitted_on_down.take();
						d.dragging = false;
						d.drag_moved = false;
						d.draft_idx = None;
						d.pointer_ratio = None;
						prev
					});
					if emitted != Some(i) {
						on_click_pick(i, window, cx);
					}
					cx.notify(parent);
				})
				.when(spec.focus_cells, |seg| {
					seg.on_key_down(move |event: &KeyDownEvent, window, cx| {
						let next = match event.keystroke.key.as_str() {
							"left" | "down" => Some(i.saturating_sub(1)),
							"right" | "up" => Some((i + 1).min(count - 1)),
							"enter" | "space" => Some(i),
							_ => None,
						};
						if let Some(idx) = next {
							cx.stop_propagation();
							on_key_pick(idx, window, cx);
						}
					})
				})
				.test_support();
			if spec.focus_cells { focus::take(seg, &id, px(0.), window, cx).into_any_element() } else { seg.into_any_element() }
		})
		.collect()
}

struct DragHost {
	drag: Entity<SliderDrag>,
	bounds: Rc<Cell<Bounds<Pixels>>>,
	on_pick: OnStop,
	count: usize,
	saved_idx: usize,
	parent: EntityId,
}

fn wire_drag(track: Stateful<Div>, host: DragHost) -> Stateful<Div> {
	let DragHost { drag, bounds, on_pick, count, saved_idx, parent } = host;
	let (d_down, b_down, p_down) = (drag.clone(), bounds.clone(), on_pick.clone());
	let (d_move, b_move, p_move) = (drag.clone(), bounds.clone(), on_pick.clone());
	let (d_up, b_up, p_up) = (drag.clone(), bounds, on_pick.clone());
	track
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			window.prevent_default();
			let b = b_down.get();
			let w = f32::from(b.size.width);
			if w <= THUMB_SIZE {
				return;
			}
			let local_x = f32::from(event.position.x - b.origin.x);
			let idx = stop_for_x(local_x, w, count);
			d_down.update(cx, |d, _| {
				*d = SliderDrag { open_gen: d.open_gen, dragging: true, drag_moved: false, down_x: local_x, draft_idx: Some(idx), pointer_ratio: None, emitted_on_down: Some(idx) };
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
				d_move.update(cx, |d, _| *d = SliderDrag { open_gen: d.open_gen, ..SliderDrag::default() });
				cx.notify(parent);
				return;
			}
			let b = b_move.get();
			let w = f32::from(b.size.width);
			if w <= THUMB_SIZE {
				return;
			}
			let local_x = f32::from(event.position.x - b.origin.x);
			if !(cur.drag_moved || (local_x - cur.down_x).abs() > DRAG_THRESHOLD) {
				return;
			}
			let ratio = ratio_for_x(local_x, w);
			let idx = stop_for_x(local_x, w, count);
			let changed = cur.draft_idx != Some(idx);
			d_move.update(cx, |d, _| {
				d.drag_moved = true;
				d.draft_idx = Some(idx);
				d.pointer_ratio = Some(ratio);
				d.emitted_on_down = Some(idx);
			});
			if changed {
				p_move(idx, window, cx);
			}
			cx.notify(parent);
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
			let cur = *d_up.read(cx);
			if !cur.dragging {
				return;
			}
			let b = b_up.get();
			let w = f32::from(b.size.width);
			let idx = if w > THUMB_SIZE { stop_for_x(f32::from(event.position.x - b.origin.x), w, count) } else { cur.draft_idx.unwrap_or(saved_idx) };
			let changed = cur.draft_idx != Some(idx);
			d_up.update(cx, |d, _| {
				d.dragging = false;
				d.drag_moved = false;
				d.draft_idx = None;
				d.pointer_ratio = None;
				d.emitted_on_down = Some(idx);
			});
			if changed {
				p_up(idx, window, cx);
			}
			cx.notify(parent);
		})
		.on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
			let cur = *drag.read(cx);
			if !cur.dragging {
				return;
			}
			drag.update(cx, |d, _| *d = SliderDrag { open_gen: d.open_gen, ..SliderDrag::default() });
			if let Some(idx) = cur.draft_idx
				&& idx != saved_idx
			{
				on_pick(idx, window, cx);
			}
			cx.notify(parent);
		})
}

/// Interactive discrete slider with `24 px` hit height, smooth click/arrow glide, and live pointer
/// drag tracking.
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
	let glide_move = if drag_state.drag_moved || just_reset { Move::NONE } else { cx.look().moves.turn };
	let drawn_ratio = window.with_element_namespace(ElementId::Name(format!("slider-motion:{}", spec.id).into()), |window| {
		motion::to("ratio", target_ratio, glide_move, Travel::Place, window, cx)
	});
	let canvas_el = track_canvas(drawn_ratio, count, spec.show_ticks, spec.filled, spec.empty, bounds_cell.clone());
	let parent = window.current_view();
	let stops = stop_cells(&spec, count, &drag, parent, window, cx);
	let track = div().id(reg(&spec.region)).relative().w_full().h(px(24.)).cursor_pointer();
	wire_drag(track, DragHost { drag, bounds: bounds_cell, on_pick: spec.on_pick, count, saved_idx, parent })
		.child(canvas_el)
		.child(h_flex().size_full().children(stops))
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
		}
		assert_eq!(stop_for_x(50., 220., 1), 0);
		assert_eq!(thumb_ratio(0, 1), 0.);
	}
}
