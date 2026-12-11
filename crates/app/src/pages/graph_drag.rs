//! Pointer interactions, direct cluster dragging, live collision nudging, eased settle/reset
//! glides, and `layout.json` persistence for `GraphPage`.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Window};

use super::graph::{CachedScene, GraphPage};
use crate::bridge;
use crate::derive::graph::{Cam, ease_out_cubic, home_cam, is_near, pan_by, pitch_of, project, wheel_factor, zoom_at, zoomed};
use crate::derive::graph_drag::{apply_cluster_positions, nudge_around_drag, resolve_custom_positions};
use crate::derive::graph_figures::{CanvasHit, Figures, hit_test, rest_lines};
use crate::derive::graph_layout::Sky;
use crate::records::graph::GraphTopicLink;

/// Duration of the eased cluster settle after dropping a dragged topic.
const SETTLE_MS: u64 = 150;
/// Duration of the eased cluster glide when resetting the layout.
const RESET_MS: u64 = 220;
/// Pointer drag threshold in points before a press becomes a pan or cluster drag instead of a click.
const DRAG_THRESHOLD: f32 = 4.;

/// Active topic cluster drag in far view.
#[derive(Clone, Debug)]
pub(crate) struct ClusterDrag {
	pub(crate) topic_id: String,
	pub(crate) grab_dx: f32,
	pub(crate) grab_dy: f32,
	pub(crate) base_sky: Rc<Sky>,
}

/// Active pointer drag state on the constellation canvas.
#[derive(Clone, Debug)]
pub(crate) struct DragState {
	pub(crate) start_x: f32,
	pub(crate) start_y: f32,
	pub(crate) last_x: f32,
	pub(crate) last_y: f32,
	pub(crate) moved: bool,
	pub(crate) cluster: Option<ClusterDrag>,
}

/// Smooth eased glide of cluster positions (on drop settle or Reset layout).
#[derive(Clone, Debug)]
pub(crate) struct ClusterGlide {
	pub(crate) from: HashMap<String, (f32, f32)>,
	pub(crate) to: HashMap<String, (f32, f32)>,
	pub(crate) started: Instant,
	pub(crate) dur_ms: u64,
}

pub(super) fn apply_scene_overrides(base: &Rc<CachedScene>, topic_links: &[GraphTopicLink], overrides: &HashMap<String, (f32, f32)>) -> Rc<CachedScene> {
	if overrides.is_empty() {
		return Rc::clone(base);
	}
	let sky = apply_cluster_positions(&base.sky, overrides);
	let mut figures = Figures::clone(&base.figures);
	for (orig, moved) in base.sky.clusters.iter().zip(sky.clusters.iter()) {
		let dx = moved.cx - orig.cx;
		let dy = moved.cy - orig.cy;
		if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
			for st in &orig.stars {
				if let Some(pos) = figures.places.get_mut(&st.id) {
					pos.0 += dx;
					pos.1 += dy;
				}
			}
		}
	}
	let rest_edges = rest_lines(&sky, topic_links);
	Rc::new(CachedScene { sky: Rc::new(sky), frame: base.frame, nn: base.nn, open_top: base.open_top, figures: Rc::new(figures), rest_edges, facts: Rc::clone(&base.facts) })
}

impl GraphPage {
	pub(super) fn active_cluster_overrides(&mut self, base_sky: &Sky, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> HashMap<String, (f32, f32)> {
		if let Some(live) = &self.drag_overrides {
			return live.clone();
		}
		if let Some(glide) = &self.cluster_glide {
			let elapsed_ms = now.saturating_duration_since(glide.started).as_secs_f32() * 1000.;
			if cx.reduce_motion() || elapsed_ms >= glide.dur_ms as f32 {
				self.cluster_glide = None;
			} else {
				let t = ease_out_cubic(elapsed_ms / glide.dur_ms as f32);
				let mut out = HashMap::with_capacity(glide.to.len());
				for (id, &(tx, ty)) in &glide.to {
					let (fx, fy) = glide.from.get(id).copied().unwrap_or((tx, ty));
					out.insert(id.clone(), (fx + (tx - fx) * t, fy + (ty - fy) * t));
				}
				window.request_animation_frame();
				return out;
			}
		}
		if self.custom_positions.is_empty() {
			HashMap::new()
		} else {
			resolve_custom_positions(base_sky, &self.custom_positions)
		}
	}

	/// Clears saved custom cluster positions and smoothly glides clusters back to auto-layout.
	pub(crate) fn reset_layout(&mut self, cx: &mut Context<Self>) {
		if self.custom_positions.is_empty() && self.drag_overrides.is_none() {
			return;
		}
		let from: HashMap<String, (f32, f32)> = self
			.last_scene
			.borrow()
			.as_ref()
			.map(|s| s.sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect())
			.unwrap_or_default();
		let to: HashMap<String, (f32, f32)> = self
			.scene_cache
			.borrow()
			.as_ref()
			.map(|(_, s)| s.sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect())
			.unwrap_or_default();
		self.custom_positions.clear();
		self.drag_overrides = None;
		if !cx.reduce_motion() && !from.is_empty() && !to.is_empty() {
			self.cluster_glide = Some(ClusterGlide { from, to, started: cx.background_executor().now(), dur_ms: RESET_MS });
		} else {
			self.cluster_glide = None;
		}
		if let Some(app) = self.app.clone() {
			let scope = self.scope.as_ref().map(|s| s.to_string());
			self._layout_save = bridge::read(
				cx,
				"clear-graph-layout",
				move || app.stores.graphs.clear_layout(scope.as_deref()),
				|_, res, _| {
					if let Ok(Err(why)) | Err(why) = res {
						eprintln!("[graph] clear layout failed: {why}");
					}
				},
			);
		}
		cx.notify();
	}

	fn persist_layout(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let scope = self.scope.as_ref().map(|s| s.to_string());
		let positions = self.custom_positions.clone();
		self._layout_save = bridge::read(
			cx,
			"save-graph-layout",
			move || app.stores.graphs.write_layout(scope.as_deref(), &positions),
			|_, res, _| {
				if let Ok(Err(why)) | Err(why) = res {
					eprintln!("[graph] save layout failed: {why}");
				}
			},
		);
	}

	/// Handles scroll wheel zoom on the constellation canvas toward `(sx, sy)`.
	pub(crate) fn wheel_zoom(&mut self, delta_y: f32, pinch: bool, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = {
			let guard = self.last_scene.borrow();
			guard.as_ref().map(|s| {
				let cur = self.cam.unwrap_or_else(|| home_cam(s.frame));
				let z_max = s.top_zoom();
				zoom_at(cur, s.frame, wheel_factor(delta_y, pinch), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
			self.cam_topic = None;
			self.cam = Some(cam);
			cx.notify();
		}
	}

	/// Handles trackpad pinch zoom on the constellation canvas toward `(sx, sy)`.
	pub(crate) fn pinch_zoom(&mut self, factor: f32, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = {
			let guard = self.last_scene.borrow();
			guard.as_ref().map(|s| {
				let cur = self.cam.unwrap_or_else(|| home_cam(s.frame));
				let z_max = s.top_zoom();
				zoom_at(cur, s.frame, factor.max(0.01), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
			self.cam_topic = None;
			self.cam = Some(cam);
			cx.notify();
		}
	}

	/// Starts a pointer press on the canvas (may become a cluster drag, pan drag, or click).
	pub(crate) fn pointer_down(&mut self, sx: f32, sy: f32) {
		let cluster = {
			let guard = self.last_scene.borrow();
			guard.as_ref().and_then(|scene| {
				let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
				let near = is_near(pitch_of(cam, scene.frame, scene.nn), cam.z);
				// All spaces keeps each space's own layout: its topics are not moved there.
				if near || !scene.sky.blocks.is_empty() {
					return None;
				}
				let proj = project(cam, scene.frame);
				let CanvasHit::Topic(topic_id) = hit_test(&scene.sky, proj, false, &scene.figures.places, sx, sy)? else {
					return None;
				};
				let k = scene.sky.cluster(&topic_id)?;
				let (lx, ly) = proj.layout(sx, sy);
				Some(ClusterDrag { topic_id, grab_dx: lx - k.cx, grab_dy: ly - k.cy, base_sky: scene.sky.clone() })
			})
		};
		self.cluster_glide = None;
		self.drag = Some(DragState { start_x: sx, start_y: sy, last_x: sx, last_y: sy, moved: false, cluster });
	}

	/// Clears active topic/fact hover when the pointer leaves the canvas.
	pub(crate) fn clear_hover(&mut self, cx: &mut Context<Self>) {
		if self.hovered_topic.take().is_some() || self.hovered_fact.take().is_some() {
			cx.notify();
		}
	}

	/// Cancels an active drag if the pointer button was released outside the canvas.
	pub(crate) fn cancel_drag(&mut self, cx: &mut Context<Self>) {
		self.drag = None;
		if self.drag_overrides.take().is_some() {
			cx.notify();
		}
	}

	/// Handles pointer movement over the canvas: drags a topic cluster in far view, pans if
	/// dragging empty space while zoomed, otherwise updates hover.
	pub(crate) fn pointer_move(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		if self.continue_drag(sx, sy, cx) {
			return;
		}
		let hit = self.hit_at(sx, sy);
		let (next_topic, next_fact) = match hit {
			Some(CanvasHit::Topic(id)) => (Some(SharedString::from(id)), None),
			Some(CanvasHit::Fact(id)) => (None, Some(SharedString::from(id))),
			None => (None, None),
		};
		if next_topic != self.hovered_topic || next_fact != self.hovered_fact {
			self.hovered_topic = next_topic;
			self.hovered_fact = next_fact;
			cx.notify();
		}
	}

	fn continue_drag(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) -> bool {
		let Some(mut drag) = self.drag.clone() else { return false };
		let dist = (sx - drag.start_x).hypot(sy - drag.start_y);
		if !drag.moved && dist < DRAG_THRESHOLD {
			return false;
		}
		if let Some(cd) = &drag.cluster {
			let layout_pt = {
				let guard = self.last_scene.borrow();
				guard.as_ref().map(|scene| {
					let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
					project(cam, scene.frame).layout(sx, sy)
				})
			};
			if let Some((lx, ly)) = layout_pt {
				let overrides = nudge_around_drag(&cd.base_sky, &cd.topic_id, lx - cd.grab_dx, ly - cd.grab_dy);
				self.drag_overrides = Some(overrides);
				self.hovered_topic = Some(SharedString::from(cd.topic_id.clone()));
				drag.moved = true;
				drag.last_x = sx;
				drag.last_y = sy;
				self.drag = Some(drag);
				cx.notify();
				return true;
			}
		}
		let panned = self.pan_camera(sx - drag.last_x, sy - drag.last_y);
		drag.moved = true;
		drag.last_x = sx;
		drag.last_y = sy;
		self.drag = Some(drag);
		if let Some(cam) = panned {
			self.flight = None;
			self.pending_flight = None;
			self.cam_topic = None;
			self.cam = Some(cam);
			cx.notify();
		}
		true
	}

	fn pan_camera(&self, dx: f32, dy: f32) -> Option<Cam> {
		let guard = self.last_scene.borrow();
		let scene = guard.as_ref()?;
		let cur = self.cam.unwrap_or_else(|| home_cam(scene.frame));
		if !zoomed(cur) {
			return None;
		}
		Some(pan_by(cur, scene.frame, dx, dy, scene.top_zoom()))
	}

	/// Finishes a pointer press: commits a cluster drag (with eased settle + auto-save), finishes a
	/// pan drag, or picks the hit topic/fact if the pointer did not drag.
	pub(crate) fn pointer_up(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let finished = self.drag.take();
		if finished.as_ref().is_some_and(|d| d.moved) {
			if let Some(cd) = finished.and_then(|d| d.cluster)
				&& let Some(live) = self.drag_overrides.take()
			{
				let dropped = live.get(&cd.topic_id).copied();
				let settled = if let Some((dx, dy)) = dropped {
					let live_sky = apply_cluster_positions(&cd.base_sky, &live);
					nudge_around_drag(&live_sky, &cd.topic_id, dx, dy)
				} else {
					live.clone()
				};
				let sky_w = cd.base_sky.width.max(1.);
				let sky_h = cd.base_sky.height.max(1.);
				for (id, &(cx_pos, cy_pos)) in &settled {
					let changed = cd.base_sky.cluster(id).is_some_and(|k| (k.cx - cx_pos).hypot(k.cy - cy_pos) > 1.0);
					if changed || id == &cd.topic_id || self.custom_positions.contains_key(id) {
						self.custom_positions.insert(id.clone(), [(cx_pos / sky_w).clamp(0.02, 0.98), (cy_pos / sky_h).clamp(0.02, 0.98)]);
					}
				}
				if !cx.reduce_motion() {
					self.cluster_glide = Some(ClusterGlide { from: live, to: settled, started: cx.background_executor().now(), dur_ms: SETTLE_MS });
				}
				self.persist_layout(cx);
				cx.notify();
			}
			return;
		}
		self.drag_overrides = None;
		match self.hit_at(sx, sy) {
			Some(CanvasHit::Topic(id)) => self.pick_topic(Some(SharedString::from(id)), cx),
			Some(CanvasHit::Fact(id)) => self.pick_fact(SharedString::from(id), cx),
			None => {
				if self.selected_fact.is_some() || self.selected_topic.is_some() {
					self.close_panel(cx);
				}
			}
		}
	}

	fn hit_at(&self, sx: f32, sy: f32) -> Option<CanvasHit> {
		let guard = self.last_scene.borrow();
		let scene = guard.as_ref()?;
		let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
		let near = is_near(pitch_of(cam, scene.frame, scene.nn), cam.z);
		let hit = hit_test(&scene.sky, project(cam, scene.frame), near, &scene.figures.places, sx, sy)?;
		let (CanvasHit::Topic(id) | CanvasHit::Fact(id)) = &hit;
		(!self.fading_out(id)).then_some(hit)
	}
}
