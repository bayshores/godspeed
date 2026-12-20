//! Interactive resize state, continuous drag aperture, tucked-step rail cues, and bottom drag
//! handle for the right-column Plan card.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	AlignItems, AnyElement, App, Bounds, ContentMask, CursorStyle, Element, ElementId, Entity, FlexDirection, GlobalElementId, InspectorElementId,
	KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, PaintTransform, Pixels, Point, Style, TestSupportExt as _, Window, canvas, div, fill, point,
	px, relative, size,
};

use crate::derive::plan_window::{PlanCardSize, PlanWindow, drag_aperture, drag_rows_from_heights, window_knots};
use crate::kit::backdrop::{self, Drawn};
use crate::kit::knob::{OnDrag, OnLost, follow_drag};
use crate::kit::pixel::{DitherEdge, paint_panel_fade};
use crate::kit::words::tip;
use crate::kit::{ctl, focus};
use crate::look::ActiveLook as _;
use crate::look::ground::Backdrop;
use crate::look::tint::mix;
use crate::motion::moment::Moment;
use crate::motion::{Travel, redraw_next_frame, to};
use crate::os::haptic;

/// Callback fired whenever the learner toggles compact/expand or finishes a resize drag/key step.
pub(crate) type OnPlanSize = Rc<dyn Fn(PlanCardSize, &mut Window, &mut App)>;

/// Height of the bottom drag handle hit strip inside the Plan card.
pub(super) const HANDLE_H: f32 = 14.;
/// Vertical gap between consecutive step or homework rows inside the Plan card.
pub(super) const ROW_GAP: f32 = 4.;
/// Key for the single chat-scoped `PlanDragState` owner in the `chat:{id}` namespace.
const DRAG_STATE_KEY: &str = "ow-right:plan-drag-state";

/// Active phase of the Plan card's vertical resize interaction.
#[derive(Clone, Copy, PartialEq)]
enum DragPhase {
	Idle,
	Dragging {
		start_pointer_y: f32,
		start_h: f32,
		live_h: f32,
		committed_k: usize,
		focus: usize,
	},
	Settling {
		from_h: f32,
		from_y: f32,
		to_h: f32,
		to_y: f32,
		focus: usize,
		started: Moment,
	},
}

/// Chat-scoped resize state held across frames for one Plan card (the single owner of active
/// drag state in the `chat:{id}` namespace).
pub(super) struct PlanDragState {
	phase: DragPhase,
	/// Measured `(top, bottom)` spans of all `total` rows relative to row 0's top.
	all_spans: Rc<RefCell<Vec<(f32, f32)>>>,
	/// Measured height of the currently visible rows container while in `Idle`.
	idle_rows_h: Rc<Cell<Option<f32>>>,
	/// Last drawn aperture height during `Dragging` or `Settling` so re-grabbing mid-settle starts
	/// seamlessly from the live drawn height instead of stale `idle_rows_h`.
	last_aperture_h: Option<f32>,
	/// True for the single unmeasured `Idle` frame right after `DragAperture` hands off, so the
	/// active row paints its `well` fill directly while `sliding("plan-lit")` re-measures.
	handoff_lit: bool,
	/// Incremented when `Settling` hands off to `Idle` so `listed` starts cleanly at rest.
	drag_gen: u64,
	/// True once pointer movement during an active drag exceeded the click deadband.
	moved: bool,
	last_total: usize,
	last_plan_size: PlanCardSize,
}

impl Default for PlanDragState {
	fn default() -> Self {
		Self {
			phase: DragPhase::Idle,
			all_spans: Rc::new(RefCell::new(Vec::new())),
			idle_rows_h: Rc::new(Cell::new(None)),
			last_aperture_h: None,
			handoff_lit: false,
			drag_gen: 0,
			moved: false,
			last_total: 0,
			last_plan_size: PlanCardSize::default(),
		}
	}
}

impl PlanDragState {
	/// True while the learner is actively dragging the Plan card's bottom resize handle.
	pub(super) fn is_dragging(&self) -> bool {
		matches!(self.phase, DragPhase::Dragging { .. })
	}
}

/// Returns the single chat-scoped `PlanDragState` entity in the active `chat:{id}` namespace.
pub(super) fn plan_drag_state(window: &mut Window, cx: &mut App) -> Entity<PlanDragState> {
	window.use_keyed_state(DRAG_STATE_KEY, cx, |_, _| PlanDragState::default())
}

/// True while the current chat's Plan card is actively being dragged (single source of truth for
/// `lesson_workspace.rs` to freeze `RightHeight::PlanNeeded(None)`).
pub(crate) fn plan_drag_active(window: &mut Window, cx: &mut App) -> bool {
	plan_drag_state(window, cx).read(cx).is_dragging()
}

/// Resets any active or settling Plan card drag when switching away from the `Plan` tab.
pub(crate) fn cancel_plan_drag(window: &mut Window, cx: &mut App) {
	let state = plan_drag_state(window, cx);
	if !matches!(state.read(cx).phase, DragPhase::Idle) {
		state.update(cx, |s, _| {
			s.phase = DragPhase::Idle;
			s.last_aperture_h = None;
			s.handoff_lit = false;
			s.moved = false;
		});
	}
}

/// Current render mode resolved from `PlanDragState` for this frame.
pub(super) enum RowsMode {
	Idle { drag_gen: u64, idle_rows_h: Rc<Cell<Option<f32>>>, handoff_lit: bool },
	Aperture { aperture_h: f32, focus: usize, settled_view_y: Option<f32>, spans: Rc<RefCell<Vec<(f32, f32)>>>, dragging: bool },
}

/// Loads and advances `PlanDragState` for the current frame, resetting safely if `total` changes
/// mid-drag, cancelling `Settling` on external toggles, and handing off `Settling -> Idle` at rest.
pub(super) fn resolve_drag_mode(total: usize, plan_size: PlanCardSize, window: &mut Window, cx: &mut App) -> (Entity<PlanDragState>, RowsMode) {
	let state = plan_drag_state(window, cx);
	let mv = cx.look().moves.key;
	let mode = state.update(cx, |s, cx| {
		let total_changed = s.last_total != 0 && s.last_total != total;
		let size_changed = s.last_plan_size != plan_size;
		if total <= 1 || (total_changed && !matches!(s.phase, DragPhase::Idle)) {
			s.phase = DragPhase::Idle;
			s.last_aperture_h = None;
			s.handoff_lit = false;
			s.moved = false;
			s.all_spans.borrow_mut().clear();
		} else if size_changed && matches!(s.phase, DragPhase::Settling { .. }) {
			// An external toggle or keyboard step overrides any in-flight drag settle.
			s.phase = DragPhase::Idle;
			s.last_aperture_h = None;
			s.handoff_lit = true;
		}
		if total_changed {
			s.all_spans.borrow_mut().clear();
		}
		s.last_total = total;
		s.last_plan_size = plan_size;

		match s.phase {
			DragPhase::Idle => {
				s.last_aperture_h = None;
				let handoff_lit = std::mem::take(&mut s.handoff_lit);
				RowsMode::Idle { drag_gen: s.drag_gen, idle_rows_h: s.idle_rows_h.clone(), handoff_lit }
			}
			DragPhase::Dragging { live_h, focus, .. } => {
				s.last_aperture_h = Some(live_h);
				RowsMode::Aperture { aperture_h: live_h, focus, settled_view_y: None, spans: s.all_spans.clone(), dragging: true }
			}
			DragPhase::Settling { from_h, from_y, to_h, to_y, focus, started } => {
				let t = started.at(mv, Duration::ZERO, Travel::Place, window, cx);
				if t >= 1. {
					s.phase = DragPhase::Idle;
					s.last_aperture_h = None;
					s.drag_gen = s.drag_gen.wrapping_add(1);
					RowsMode::Idle { drag_gen: s.drag_gen, idle_rows_h: s.idle_rows_h.clone(), handoff_lit: true }
				} else {
					let cur_h = from_h + (to_h - from_h) * t;
					let cur_y = from_y + (to_y - from_y) * t;
					s.last_aperture_h = Some(cur_h);
					RowsMode::Aperture { aperture_h: cur_h, focus, settled_view_y: Some(cur_y), spans: s.all_spans.clone(), dragging: false }
				}
			}
		}
	});
	(state, mode)
}

/// Continuous drag aperture wrapping all `total` visual rows: measures exact wrapped row spans in
/// `prepaint`, then clips and translates via `PaintTransform` in `paint` on the very same frame so
/// `mouse_down` and `Settling -> Idle` have 0.000 px vertical jump.
pub(super) struct DragAperture {
	child: AnyElement,
	aperture_h: f32,
	focus: usize,
	settled_view_y: Option<f32>,
	spans: Rc<RefCell<Vec<(f32, f32)>>>,
	drawn: Option<Drawn>,
}

impl DragAperture {
	pub(super) fn new(
		visual_rows: Vec<AnyElement>,
		aperture_h: f32,
		focus: usize,
		settled_view_y: Option<f32>,
		spans: Rc<RefCell<Vec<(f32, f32)>>>,
		cx: &App,
	) -> Self {
		let spans_measure = spans.clone();
		let child = v_flex()
			.w_full()
			.flex_none()
			.gap(px(ROW_GAP))
			.children(visual_rows)
			.on_children_prepainted(move |children, _, _| {
				let Some(top0) = children.first().map(|c| f32::from(c.origin.y)) else { return };
				let measured: Vec<(f32, f32)> = children
					.iter()
					.map(|c| {
						let t = f32::from(c.origin.y) - top0;
						(t, t + f32::from(c.size.height))
					})
					.collect();
				let mut slot = spans_measure.borrow_mut();
				if *slot != measured {
					*slot = measured;
				}
			})
			.into_any_element();
		let drawn = (!matches!(cx.look().backdrop, Backdrop::SeeThrough)).then(|| backdrop::drawn(cx));
		Self { child, aperture_h, focus, settled_view_y, spans, drawn }
	}
}

impl Element for DragAperture {
	type RequestLayoutState = ();
	type PrepaintState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		let child = self.child.request_layout(window, cx);
		let style = Style {
			size: size(relative(1.).into(), px(self.aperture_h).into()),
			flex_direction: FlexDirection::Column,
			align_items: Some(AlignItems::Stretch),
			..Default::default()
		};
		(window.request_layout(style, [child], cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
		self.child.prepaint(window, cx);
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
		let (view_y, full_h, min_h) = {
			let spans = self.spans.borrow();
			if spans.is_empty() {
				(0., self.aperture_h, self.aperture_h)
			} else {
				let full_h = spans.last().map_or(self.aperture_h, |s| s.1);
				let min_h = spans.get(self.focus).map_or(0., |(t, b)| (b - t).max(0.));
				let view_y = self.settled_view_y.unwrap_or_else(|| drag_aperture(&spans, self.focus, self.aperture_h).1);
				(view_y, full_h, min_h)
			}
		};
		let mask = Some(ContentMask { bounds });
		let xform = PaintTransform { scale: 1., offset: point(px(0.), px(-view_y)) };
		let child = &mut self.child;
		window.with_content_mask(mask, |window| window.with_paint_transform(xform, |window| child.paint(window, cx)));
		// Soft edge fades dissolve partially uncovered neighbor rows during drag, skipped at k == 1
		// so a single visible active step is never dimmed.
		if let Some(drawn) = &self.drawn && self.aperture_h > min_h + 4. {
			let fade_h = px(14.).min(bounds.size.height * 0.35);
			if view_y > 0.5 {
				let top_band = Bounds::new(bounds.origin, size(bounds.size.width, fade_h));
				paint_panel_fade(top_band, DitherEdge::Top, (drawn, 1.), window);
			}
			if view_y + self.aperture_h < full_h - 0.5 {
				let bot_band = Bounds::new(bounds.origin + point(px(0.), bounds.size.height - fade_h), size(bounds.size.width, fade_h));
				paint_panel_fade(bot_band, DitherEdge::Bottom, (drawn, 1.), window);
			}
		}
	}
}

/// Subtle `2 x 10 px` fading vertical continuation stems aligned on the step-mark column center
/// (`left: 15 px`) above and below the rows when steps are tucked out of sight. Positioned in the
/// surrounding card spacing so rows never shift and `k == 1` stays 100% crisp.
pub(super) fn tucked_rail_cues(win: PlanWindow, active: bool, window: &mut Window, cx: &mut App) -> (Option<AnyElement>, Option<AnyElement>) {
	let (key_mv, tone) = (cx.look().moves.key, cx.look().tokens.text.three);
	let above = to("plan-rail-above", if active && win.has_above { 1. } else { 0. }, key_mv, Travel::Tone, window, cx);
	let below = to("plan-rail-below", if active && win.has_below { 1. } else { 0. }, key_mv, Travel::Tone, window, cx);
	let stem = |fade_up: bool, alpha: f32| {
		(alpha > 0.01).then(|| {
			let base = tone.opacity(tone.a * alpha * 0.7);
			let paint = canvas(
				|_, _, _| {},
				move |bounds, (), window, _| {
					let segs = 5usize;
					let seg_h = f32::from(bounds.size.height) / segs as f32;
					for i in 0..segs {
						let share = if fade_up { (i + 1) as f32 / segs as f32 } else { (segs - i) as f32 / segs as f32 };
						let rect = Bounds::new(bounds.origin + point(px(0.), px(i as f32 * seg_h)), size(bounds.size.width, px(seg_h + 0.5)));
						window.paint_quad(fill(rect, base.opacity(base.a * share)));
					}
				},
			)
			.size_full();
			let placed = div().absolute().left(px(15.)).w(px(2.)).h(px(10.)).child(paint);
			if fade_up { placed.top(px(-10.)) } else { placed.bottom(px(-10.)) }.into_any_element()
		})
	};
	(stem(true, above), stem(false, below))
}

/// Inputs for the bottom drag handle and window-wide pointer capture of the Plan card.
pub(super) struct DragHandleSpec {
	pub(super) total: usize,
	pub(super) focus: usize,
	pub(super) win_len: usize,
	pub(super) plan_size: PlanCardSize,
	pub(super) on_plan_size: OnPlanSize,
	pub(super) drag_state: Entity<PlanDragState>,
	pub(super) is_dragging: bool,
}

/// Bottom `14 px` drag handle (`ctl:lesson:plan-resize`) with centered glass capsule grip pill,
/// hover lift, double-click toggle, own mouse-up release handling (for fast clicks before the next
/// paint), and keyboard stepping (`ArrowUp`/`ArrowDown`/`Home`/`End`/`Enter`/`Space`).
pub(super) fn plan_drag_handle(spec: &DragHandleSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl("lesson", "plan-resize");
	let hovered = window.use_keyed_state("ow-right:plan-resize-hover", cx, |_, _| false);
	let active = *hovered.read(cx) || spec.is_dragging;
	let (hover_mv, rest_tone, active_tone) = {
		let look = cx.look();
		(look.moves.hover, look.tokens.surface.edge.opacity(0.45), look.tokens.text.two)
	};
	let mv = if active { hover_mv.enter } else { hover_mv.leave };
	let lift = window.with_element_namespace(id.clone(), |window| to("grip-lift", if active { 1. } else { 0. }, mv, Travel::Tone, window, cx));
	let grip_w = 32. + 8. * lift;
	let grip_tone = mix(rest_tone, active_tone, lift);

	let keys = focus::handle(&id, window, cx);
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, px(6.), window, cx);
	let (total, focus, win_len, plan_size) = (spec.total, spec.focus, spec.win_len, spec.plan_size);

	let (on_down_state, on_up_state, on_up_out_state) = (spec.drag_state.clone(), spec.drag_state.clone(), spec.drag_state.clone());
	let (on_down_size, on_up_size, on_up_out_size, on_key_size) = (spec.on_plan_size.clone(), spec.on_plan_size.clone(), spec.on_plan_size.clone(), spec.on_plan_size.clone());
	let on_hover_flag = hovered.clone();

	div()
		.id(id)
		.relative()
		.w_full()
		.h(px(HANDLE_H))
		.flex()
		.items_center()
		.justify_center()
		.cursor_row_resize()
		.tooltip(|window, cx| tip("Drag to resize plan", window, cx))
		.on_hover(move |over, _, cx| {
			if *on_hover_flag.read(cx) != *over {
				on_hover_flag.update(cx, |slot, cx| {
					*slot = *over;
					cx.notify();
				});
			}
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			cx.stop_propagation();
			if event.click_count >= 2 {
				on_down_state.update(cx, |s, _| {
					s.phase = DragPhase::Idle;
					s.last_aperture_h = None;
					s.moved = false;
				});
				on_down_size(plan_size.toggled(), window, cx);
				return;
			}
			let pointer_y = f32::from(event.position.y);
			let fallback_k = win_len.clamp(1, total);
			on_down_state.update(cx, |s, cx| {
				// Re-grabbing during `Settling` starts from the live drawn aperture height so the
				// card never jumps back to stale `idle_rows_h`.
				let (start_h, start_k) = if matches!(s.phase, DragPhase::Settling { .. }) && let Some(live) = s.last_aperture_h {
					let spans = s.all_spans.borrow();
					let k = if spans.len() == total { drag_rows_from_heights(&spans, focus, live, fallback_k) } else { fallback_k };
					(live, k)
				} else {
					let h = s.idle_rows_h.get().unwrap_or_else(|| {
						let spans = s.all_spans.borrow();
						if spans.len() == total { window_knots(&spans, focus)[fallback_k - 1].0 } else { fallback_k as f32 * 40. }
					});
					(h, fallback_k)
				};
				s.phase = DragPhase::Dragging { start_pointer_y: pointer_y, start_h, live_h: start_h, committed_k: start_k, focus };
				s.last_aperture_h = Some(start_h);
				s.moved = false;
				cx.notify();
			});
			window.refresh();
		})
		.on_mouse_up(MouseButton::Left, move |_, window, cx| {
			if finish_drag(&on_up_state, &on_up_size, plan_size, total, window, cx) {
				cx.stop_propagation();
			}
		})
		.on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
			finish_drag(&on_up_out_state, &on_up_out_size, plan_size, total, window, cx);
		})
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let next = match event.keystroke.key.as_str() {
				"up" => Some(plan_size.step_by_keys(-1, total)),
				"down" => Some(plan_size.step_by_keys(1, total)),
				"home" => Some(plan_size.after_drag(1, total)),
				"end" => Some(plan_size.after_drag(total, total)),
				"enter" | "space" => Some(plan_size.toggled()),
				_ => None,
			};
			if let Some(next) = next {
				cx.stop_propagation();
				window.prevent_default();
				on_key_size(next, window, cx);
			}
		})
		.child(div().w(px(grip_w)).h(px(4.)).rounded_full().bg(grip_tone))
		.children(ring)
		.test_support()
		.track_focus(&keys)
		.into_any_element()
}

/// Window-wide mouse move and mouse up capture active only while dragging the Plan card handle,
/// delegating to `kit::knob::follow_drag` while keeping `CursorStyle::ResizeUpDown` active.
pub(super) fn plan_drag_capture(spec: &DragHandleSpec) -> Option<AnyElement> {
	if !spec.is_dragging {
		return None;
	}
	let (total, plan_size) = (spec.total, spec.plan_size);
	let (state_move, state_up, state_lost) = (spec.drag_state.clone(), spec.drag_state.clone(), spec.drag_state.clone());
	let (on_size_up, on_size_lost) = (spec.on_plan_size.clone(), spec.on_plan_size.clone());

	let on_move: OnDrag = Rc::new(move |pos: Point<Pixels>, window, cx| {
		let pointer_y = f32::from(pos.y);
		let mut snapped = false;
		let updated = state_move.update(cx, |s, _| {
			let DragPhase::Dragging { start_pointer_y, start_h, ref mut live_h, ref mut committed_k, focus } = s.phase else {
				return false;
			};
			let dy = pointer_y - start_pointer_y;
			if dy.abs() > 2. {
				s.moved = true;
			}
			let raw_h = start_h + dy;
			let spans = s.all_spans.borrow();
			if spans.len() == total {
				let (clamped_h, _) = drag_aperture(&spans, focus, raw_h);
				let next_k = drag_rows_from_heights(&spans, focus, clamped_h, *committed_k);
				if next_k != *committed_k {
					*committed_k = next_k;
					snapped = true;
				}
				*live_h = clamped_h;
			} else {
				*live_h = raw_h.max(24.);
			}
			s.last_aperture_h = Some(*live_h);
			true
		});
		if snapped {
			haptic::snap();
		}
		if updated {
			window.refresh();
		}
	});
	let on_up: OnDrag = Rc::new(move |_, window, cx| {
		if finish_drag(&state_up, &on_size_up, plan_size, total, window, cx) {
			cx.stop_propagation();
		}
	});
	let on_lost: OnLost = Rc::new(move |window, cx| {
		finish_drag(&state_lost, &on_size_lost, plan_size, total, window, cx);
	});

	let layer = canvas(
		|_, _, _| {},
		move |_, (), window, _| {
			window.set_window_cursor_style(CursorStyle::ResizeUpDown);
			follow_drag(on_move.clone(), on_up.clone(), on_lost.clone(), window);
		},
	)
	.absolute()
	.size_0()
	.into_any_element();
	Some(layer)
}

fn finish_drag(
	state: &Entity<PlanDragState>,
	on_plan_size: &OnPlanSize,
	plan_size: PlanCardSize,
	total: usize,
	window: &mut Window,
	cx: &mut App,
) -> bool {
	let reduced = cx.reduce_motion();
	let now = Moment::now(cx);
	let committed = state.update(cx, |s, _| {
		let DragPhase::Dragging { live_h, committed_k, focus, .. } = s.phase else {
			return None;
		};
		let moved = s.moved;
		s.moved = false;
		if !moved {
			s.phase = DragPhase::Idle;
			s.last_aperture_h = None;
			s.handoff_lit = true;
			return Some(None);
		}
		let next_size = plan_size.after_drag(committed_k, total);
		let spans = s.all_spans.borrow();
		if spans.len() == total {
			let (cur_h, cur_y) = drag_aperture(&spans, focus, live_h);
			let knots = window_knots(&spans, focus);
			let (to_h, to_y) = knots[committed_k.clamp(1, total) - 1];
			if reduced || ((cur_h - to_h).abs() < 0.5 && (cur_y - to_y).abs() < 0.5) {
				s.phase = DragPhase::Idle;
				s.last_aperture_h = None;
				s.handoff_lit = true;
				s.drag_gen = s.drag_gen.wrapping_add(1);
			} else {
				s.phase = DragPhase::Settling { from_h: cur_h, from_y: cur_y, to_h, to_y, focus, started: now };
				s.last_aperture_h = Some(cur_h);
			}
		} else {
			s.phase = DragPhase::Idle;
			s.last_aperture_h = None;
			s.handoff_lit = true;
			s.drag_gen = s.drag_gen.wrapping_add(1);
		}
		s.last_plan_size = next_size;
		Some(Some(next_size))
	});
	let Some(maybe_size) = committed else {
		return false;
	};
	if let Some(next_size) = maybe_size {
		on_plan_size(next_size, window, cx);
	}
	redraw_next_frame(window);
	true
}
