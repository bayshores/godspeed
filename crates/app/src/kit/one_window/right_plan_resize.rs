//! Interactive resize state, continuous drag aperture, tucked-step rail cues, and bottom drag
//! handle for the right-column Plan card.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	AlignItems, AnyElement, App, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, Entity, FlexDirection, GlobalElementId,
	InspectorElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintTransform, Pixels, Style,
	TestSupportExt as _, Window, canvas, div, fill, point, px, relative, size,
};

use crate::derive::plan_window::{PlanCardSize, PlanWindow, drag_aperture, drag_rows_from_heights, window_knots};
use crate::kit::backdrop::{self, Drawn};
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

/// Active phase of the Plan card's vertical resize interaction.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum DragPhase {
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

/// Chat-scoped resize state held across frames for one Plan card.
pub(super) struct PlanDragState {
	pub(super) phase: DragPhase,
	/// Measured `(top, bottom)` spans of all `total` rows relative to row 0's top.
	pub(super) all_spans: Rc<RefCell<Vec<(f32, f32)>>>,
	/// Measured height of the currently visible rows container while in `Idle`.
	pub(super) idle_rows_h: Rc<Cell<Option<f32>>>,
	/// Incremented when `Settling` hands off to `Idle` so `listed` starts cleanly at rest.
	pub(super) drag_gen: u64,
	/// True once pointer movement during an active drag exceeded the click deadband.
	pub(super) moved: bool,
	last_total: usize,
	last_plan_size: PlanCardSize,
}

impl Default for PlanDragState {
	fn default() -> Self {
		Self {
			phase: DragPhase::Idle,
			all_spans: Rc::new(RefCell::new(Vec::new())),
			idle_rows_h: Rc::new(Cell::new(None)),
			drag_gen: 0,
			moved: false,
			last_total: 0,
			last_plan_size: PlanCardSize::default(),
		}
	}
}

/// Current render mode resolved from `PlanDragState` for this frame.
pub(super) enum RowsMode {
	Idle { drag_gen: u64, idle_rows_h: Rc<Cell<Option<f32>>> },
	Aperture { aperture_h: f32, focus: usize, settled_view_y: Option<f32>, spans: Rc<RefCell<Vec<(f32, f32)>>>, dragging: bool },
}

/// Loads and advances `PlanDragState` for the current frame, resetting safely if `total` changes
/// mid-drag, cancelling `Settling` on external toggles, and handing off `Settling -> Idle` at rest.
pub(super) fn resolve_drag_mode(
	total: usize,
	plan_size: PlanCardSize,
	plan_dragging: Option<&Entity<bool>>,
	window: &mut Window,
	cx: &mut App,
) -> (Entity<PlanDragState>, RowsMode) {
	let state = window.use_keyed_state("ow-right:plan-drag-state", cx, |_, _| PlanDragState::default());
	let mv = cx.look().moves.key;
	let mut clear_external_drag = false;
	let mode = state.update(cx, |s, cx| {
		let total_changed = s.last_total != 0 && s.last_total != total;
		let size_changed = s.last_plan_size != plan_size;
		if total <= 1 || (total_changed && !matches!(s.phase, DragPhase::Idle)) {
			s.phase = DragPhase::Idle;
			s.moved = false;
			s.all_spans.borrow_mut().clear();
			clear_external_drag = true;
		} else if size_changed && matches!(s.phase, DragPhase::Settling { .. }) {
			// An external toggle or keyboard step overrides any in-flight drag settle.
			s.phase = DragPhase::Idle;
		}
		if total_changed {
			s.all_spans.borrow_mut().clear();
		}
		s.last_total = total;
		s.last_plan_size = plan_size;

		match s.phase {
			DragPhase::Idle => RowsMode::Idle { drag_gen: s.drag_gen, idle_rows_h: s.idle_rows_h.clone() },
			DragPhase::Dragging { live_h, focus, .. } => {
				RowsMode::Aperture { aperture_h: live_h, focus, settled_view_y: None, spans: s.all_spans.clone(), dragging: true }
			}
			DragPhase::Settling { from_h, from_y, to_h, to_y, focus, started } => {
				let t = started.at(mv, Duration::ZERO, Travel::Place, window, cx);
				if t >= 1. {
					s.phase = DragPhase::Idle;
					s.drag_gen = s.drag_gen.wrapping_add(1);
					RowsMode::Idle { drag_gen: s.drag_gen, idle_rows_h: s.idle_rows_h.clone() }
				} else {
					let cur_h = from_h + (to_h - from_h) * t;
					let cur_y = from_y + (to_y - from_y) * t;
					RowsMode::Aperture { aperture_h: cur_h, focus, settled_view_y: Some(cur_y), spans: s.all_spans.clone(), dragging: false }
				}
			}
		}
	});
	if clear_external_drag && let Some(flag) = plan_dragging && *flag.read(cx) {
		flag.update(cx, |dragging, _| *dragging = false);
	}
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
	pub(super) plan_dragging: Option<Entity<bool>>,
	pub(super) is_dragging: bool,
}

/// Bottom `14 px` drag handle (`ctl:lesson:plan-resize`) with centered glass capsule grip pill,
/// hover lift, double-click toggle, and keyboard stepping (`ArrowUp`/`ArrowDown`/`Home`/`End`/`Enter`/`Space`).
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

	let on_down_state = spec.drag_state.clone();
	let on_down_flag = spec.plan_dragging.clone();
	let on_down_size = spec.on_plan_size.clone();
	let on_key_size = spec.on_plan_size.clone();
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
					s.moved = false;
				});
				if let Some(flag) = &on_down_flag {
					flag.update(cx, |d, _| *d = false);
				}
				on_down_size(plan_size.toggled(), window, cx);
				return;
			}
			let pointer_y = f32::from(event.position.y);
			let start_k = win_len.clamp(1, total);
			on_down_state.update(cx, |s, cx| {
				let start_h = s.idle_rows_h.get().unwrap_or_else(|| {
					let spans = s.all_spans.borrow();
					if spans.len() == total {
						window_knots(&spans, focus)[start_k - 1].0
					} else {
						start_k as f32 * 40.
					}
				});
				s.phase = DragPhase::Dragging { start_pointer_y: pointer_y, start_h, live_h: start_h, committed_k: start_k, focus };
				s.moved = false;
				cx.notify();
			});
			if let Some(flag) = &on_down_flag {
				flag.update(cx, |d, _| *d = true);
			}
			window.refresh();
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
/// keeping `CursorStyle::ResizeUpDown` active and ensuring releases outside the card never stick.
pub(super) fn plan_drag_capture(spec: &DragHandleSpec) -> Option<AnyElement> {
	if !spec.is_dragging {
		return None;
	}
	let (total, plan_size) = (spec.total, spec.plan_size);
	let state_move = spec.drag_state.clone();
	let state_up = spec.drag_state.clone();
	let flag_move = spec.plan_dragging.clone();
	let flag_up = spec.plan_dragging.clone();
	let on_size_move = spec.on_plan_size.clone();
	let on_size_up = spec.on_plan_size.clone();

	let layer = canvas(
		|_, _, _| {},
		move |_, (), window, _| {
			window.set_window_cursor_style(CursorStyle::ResizeUpDown);
			let (st_m, fl_m, sz_m) = (state_move.clone(), flag_move.clone(), on_size_move.clone());
			window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
				if phase != DispatchPhase::Capture {
					return;
				}
				if event.pressed_button != Some(MouseButton::Left) {
					finish_drag(&st_m, fl_m.as_ref(), &sz_m, plan_size, total, window, cx);
					return;
				}
				let pointer_y = f32::from(event.position.y);
				let mut snapped = false;
				let updated = st_m.update(cx, |s, _| {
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
					true
				});
				if snapped {
					haptic::snap();
				}
				if updated {
					window.refresh();
				}
			});
			let (st_u, fl_u, sz_u) = (state_up.clone(), flag_up.clone(), on_size_up.clone());
			window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
				if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
					return;
				}
				if finish_drag(&st_u, fl_u.as_ref(), &sz_u, plan_size, total, window, cx) {
					cx.stop_propagation();
				}
			});
		},
	)
	.absolute()
	.size_0()
	.into_any_element();
	Some(layer)
}

fn finish_drag(
	state: &Entity<PlanDragState>,
	plan_dragging: Option<&Entity<bool>>,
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
				s.drag_gen = s.drag_gen.wrapping_add(1);
			} else {
				s.phase = DragPhase::Settling { from_h: cur_h, from_y: cur_y, to_h, to_y, focus, started: now };
			}
		} else {
			s.phase = DragPhase::Idle;
			s.drag_gen = s.drag_gen.wrapping_add(1);
		}
		s.last_plan_size = next_size;
		Some(Some(next_size))
	});
	let Some(maybe_size) = committed else {
		return false;
	};
	if let Some(flag) = plan_dragging {
		flag.update(cx, |d, _| *d = false);
	}
	if let Some(next_size) = maybe_size {
		on_plan_size(next_size, window, cx);
	}
	redraw_next_frame(window);
	true
}
