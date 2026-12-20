//! Pointer interactions, direct cluster dragging, live collision nudging, spring-driven
//! neighbor/settle/reset motion, and `layout.json` persistence for `GraphPage`.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Window};

use super::graph::{CachedScene, GraphPage};
use crate::bridge;
use crate::derive::graph::{Cam, home_cam, is_near, pan_by, pitch_of, project, zoomed};
use crate::derive::graph_drag::{apply_cluster_positions, nudge_around_drag, resolve_custom_positions};
use crate::derive::graph_figures::{CanvasHit, Figures, hit_test, update_rest_edges};
use crate::derive::graph_layout::Sky;
use crate::derive::haptic::cluster_moved;
use crate::motion::spring::{Channel, Spring, ZEN, seconds_between};
use crate::os::haptic;

/// Critically damped spring for neighboring clusters gliding aside during a drag and settling on drop.
const NUDGE_SPRING: Spring = Spring { response: 0.18, damping: 1.0 };
/// Layout-unit rest threshold for cluster spring channels.
const SPRING_REST: f64 = 0.15;
/// Pointer drag threshold in points before a press becomes a pan or cluster drag instead of a click.
const DRAG_THRESHOLD: f32 = 4.;

/// Active topic cluster drag in far view.
#[derive(Clone, Debug)]
pub(crate) struct ClusterDrag {
	pub(crate) topic_id: String,
	pub(crate) grab_dx: f32,
	pub(crate) grab_dy: f32,
	/// Resting sky (with previously saved custom positions applied) used as neighbor home anchors.
	pub(crate) base_sky: Rc<Sky>,
	/// Latest solved target positions, carried frame to frame so neighbors slide smoothly instead of flipping sides.
	pub(crate) last_targets: HashMap<String, (f32, f32)>,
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
	/// The topic the press began on, which shows pressed until the pointer lets go or the press turns into a pan.
	pub(crate) pressed: Option<String>,
	/// The pointer's recent speed in points a second, and when it last moved, for a pan's coast.
	pub(crate) speed: (f32, f32),
	pub(crate) moved_at: Instant,
	/// Whether the drag moved the camera, which a coast carries on.
	pub(crate) panned: bool,
	/// This press stopped a coast: it is no click, and picks and presses nothing.
	pub(crate) stopped_coast: bool,
}

/// Spring-driven cluster positions shared by live drag nudging, drop settle, and layout reset.
#[derive(Clone, Debug)]
pub(crate) struct ClusterSprings {
	epoch: Instant,
	sky_size: (u32, u32),
	channels: HashMap<String, (Channel, Channel)>,
}

fn sky_size_key(sky: &Sky) -> (u32, u32) {
	(sky.width.round() as u32, sky.height.round() as u32)
}

impl ClusterSprings {
	fn from_positions(now: Instant, sky_size: (u32, u32), start: &HashMap<String, (f32, f32)>) -> Self {
		let channels = start
			.iter()
			.map(|(id, &(x, y))| (id.clone(), (Channel::at(f64::from(x), SPRING_REST, 0.), Channel::at(f64::from(y), SPRING_REST, 0.))))
			.collect();
		Self { epoch: now, sky_size, channels }
	}

	fn set_targets(&mut self, now: Instant, targets: &HashMap<String, (f32, f32)>, pinned: Option<&str>, spring: Option<Spring>) {
		let t = seconds_between(self.epoch, now);
		for (id, &(tx, ty)) in targets {
			let sp = if pinned == Some(id.as_str()) { None } else { spring };
			let entry = self
				.channels
				.entry(id.clone())
				.or_insert_with(|| (Channel::at(f64::from(tx), SPRING_REST, t), Channel::at(f64::from(ty), SPRING_REST, t)));
			entry.0.to(f64::from(tx), sp, t);
			entry.1.to(f64::from(ty), sp, t);
		}
	}

	fn sample(&mut self, now: Instant, reduced: bool) -> (HashMap<String, (f32, f32)>, bool) {
		let t = seconds_between(self.epoch, now);
		let mut out = HashMap::with_capacity(self.channels.len());
		let mut moving = false;
		for (id, (cx, cy)) in &mut self.channels {
			if reduced {
				cx.to(cx.target(), None, t);
				cy.to(cy.target(), None, t);
			}
			let x = cx.advance(t) as f32;
			let y = cy.advance(t) as f32;
			if cx.moving() || cy.moving() {
				moving = true;
			}
			out.insert(id.clone(), (x, y));
		}
		(out, moving)
	}
}

pub(super) fn apply_scene_overrides(base: &Rc<CachedScene>, overrides: &HashMap<String, (f32, f32)>, shift_figures: bool) -> Rc<CachedScene> {
	if overrides.is_empty() {
		return Rc::clone(base);
	}
	let sky = apply_cluster_positions(&base.sky, overrides);
	let figures = if shift_figures {
		let mut next = Figures::clone(&base.figures);
		for (orig, moved) in base.sky.clusters.iter().zip(sky.clusters.iter()) {
			let dx = moved.cx - orig.cx;
			let dy = moved.cy - orig.cy;
			if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
				for st in &orig.stars {
					if let Some(pos) = next.places.get_mut(&st.id) {
						pos.0 += dx;
						pos.1 += dy;
					}
				}
			}
		}
		Rc::new(next)
	} else {
		Rc::clone(&base.figures)
	};
	let rest_edges = update_rest_edges(&base.sky, &sky, &base.rest_edges);
	Rc::new(CachedScene { sky: Rc::new(sky), frame: base.frame, nn: base.nn, open_top: base.open_top, figures, rest_edges, facts: Rc::clone(&base.facts), sketched_topics: Rc::clone(&base.sketched_topics) })
}

impl GraphPage {
	/// Evaluates the active scene with any live drag/spring overrides or saved custom positions,
	/// caching the settled scene at rest so hovering does not re-clone or re-route.
	pub(super) fn effective_scene(&mut self, base: &Rc<CachedScene>, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> Rc<CachedScene> {
		let active_drag = self.drag.as_ref().is_some_and(|d| d.moved && d.cluster.is_some());
		let base_size = sky_size_key(&base.sky);
		if self.cluster_springs.as_ref().is_some_and(|s| s.sky_size != base_size) {
			self.cluster_springs = None;
		}
		if let Some(springs) = self.cluster_springs.as_mut() {
			let (overrides, moving) = springs.sample(now, cx.reduce_motion());
			if moving {
				window.request_animation_frame();
			} else if !active_drag {
				self.cluster_springs = None;
			}
			// Shift figures whenever the pointer is up so clicking or zooming during settle agrees with `sky`.
			return apply_scene_overrides(base, &overrides, !active_drag);
		}
		if self.custom_positions.is_empty() {
			self.settled_scene = None;
			return Rc::clone(base);
		}
		if let Some((cached_base, effective)) = &self.settled_scene
			&& Rc::ptr_eq(cached_base, base)
		{
			return Rc::clone(effective);
		}
		let overrides = resolve_custom_positions(&base.sky, &self.custom_positions);
		let effective = apply_scene_overrides(base, &overrides, true);
		self.settled_scene = Some((Rc::clone(base), Rc::clone(&effective)));
		effective
	}

	/// Clears saved custom cluster positions and smoothly glides clusters back to auto-layout.
	pub(crate) fn reset_layout(&mut self, cx: &mut Context<Self>) {
		if self.custom_positions.is_empty() && self.cluster_springs.is_none() {
			return;
		}
		let from: HashMap<String, (f32, f32)> = self
			.last_scene
			.borrow()
			.as_ref()
			.map(|s| s.sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect())
			.unwrap_or_default();
		let (to, to_size): (HashMap<String, (f32, f32)>, (u32, u32)) = self
			.scene_cache
			.borrow()
			.as_ref()
			.map(|(_, s)| (s.sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect(), sky_size_key(&s.sky)))
			.unwrap_or_default();
		self.custom_positions.clear();
		self.settled_scene = None;
		self.lit_bow_signs.borrow_mut().1.clear();
		if !cx.reduce_motion() && !from.is_empty() && !to.is_empty() {
			let now = cx.background_executor().now();
			let mut springs = ClusterSprings::from_positions(now, to_size, &from);
			springs.set_targets(now, &to, None, Some(ZEN));
			self.cluster_springs = Some(springs);
		} else {
			self.cluster_springs = None;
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

	/// Starts a pointer press on the canvas (may become a cluster drag, pan drag, or click).
	pub(crate) fn pointer_down(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		// A press takes the camera back from a glide at once, and one that stops a coast does nothing else.
		let stopped_coast = self.cam_motion.coast.is_some();
		self.cam_motion.stop();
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
				// Anchor neighbors to their resting sky (base + saved custom positions), while
				// carrying current visual positions so grabbing mid-glide never jumps.
				let resting_sky = self
					.scene_cache
					.borrow()
					.as_ref()
					.map(|(_, cached)| {
						if self.custom_positions.is_empty() {
							Rc::clone(&cached.sky)
						} else {
							let resolved = resolve_custom_positions(&cached.sky, &self.custom_positions);
							Rc::new(apply_cluster_positions(&cached.sky, &resolved))
						}
					})
					.unwrap_or_else(|| Rc::clone(&scene.sky));
				let live_pos: HashMap<String, (f32, f32)> = scene.sky.clusters.iter().map(|c| (c.topic_id.clone(), (c.cx, c.cy))).collect();
				Some(ClusterDrag { topic_id, grab_dx: lx - k.cx, grab_dy: ly - k.cy, base_sky: resting_sky, last_targets: live_pos })
			})
		};
		let pressed = match self.hit_at(sx, sy) {
			Some(CanvasHit::Topic(id)) if !stopped_coast => Some(id),
			_ => None,
		};
		let cluster = cluster.filter(|_| !stopped_coast);
		let now = cx.background_executor().now();
		self.drag = Some(DragState { start_x: sx, start_y: sy, last_x: sx, last_y: sy, moved: false, cluster, pressed, speed: (0., 0.), moved_at: now, panned: false, stopped_coast });
		cx.notify();
	}

	/// What a press that ends leaves behind: a pan's coast, and its topic easing back from pressed.
	fn end_press(&mut self, drag: &DragState, cx: &mut Context<Self>) {
		if drag.moved && drag.cluster.is_none() {
			self.begin_coast(drag, cx);
		}
		if drag.pressed.is_some() {
			cx.notify();
		}
	}

	/// Clears active topic/fact hover when the pointer leaves the canvas.
	pub(crate) fn clear_hover(&mut self, cx: &mut Context<Self>) {
		self.pointer = None;
		if self.hovered_topic.take().is_some() || self.hovered_fact.take().is_some() {
			cx.notify();
		}
	}

	/// Cancels an active drag if the pointer button was released outside the canvas.
	pub(crate) fn cancel_drag(&mut self, cx: &mut Context<Self>) {
		let cancelled = self.drag.take();
		// Let go past the picture: the pointer is not on it.
		self.pointer = None;
		if let Some(drag) = &cancelled {
			self.end_press(drag, cx);
		}
		if let Some(drag) = cancelled
			&& drag.moved
			&& let Some(cd) = drag.cluster
		{
			let rest: HashMap<String, (f32, f32)> = cd.base_sky.clusters.iter().map(|k| (k.topic_id.clone(), (k.cx, k.cy))).collect();
			if cx.reduce_motion() {
				self.cluster_springs = None;
			} else {
				let now = cx.background_executor().now();
				let size = sky_size_key(&cd.base_sky);
				let springs = self.cluster_springs.get_or_insert_with(|| ClusterSprings::from_positions(now, size, &cd.last_targets));
				springs.set_targets(now, &rest, None, Some(NUDGE_SPRING));
			}
			cx.notify();
		}
	}

	/// Handles pointer movement over the canvas: drags a topic cluster in far view, pans if
	/// dragging empty space while zoomed, otherwise updates hover.
	pub(crate) fn pointer_move(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		self.pointer = Some((sx, sy));
		if self.continue_drag(sx, sy, cx) {
			return;
		}
		if self.refresh_hover() {
			cx.notify();
		}
	}

	/// Sets the topic or fact the pointer is on from what is drawn under it now (none when it is off
	/// the picture), and whether that changed.
	pub(super) fn refresh_hover(&mut self) -> bool {
		let (next_topic, next_fact) = match self.pointer.and_then(|(sx, sy)| self.hit_at(sx, sy)) {
			Some(CanvasHit::Topic(id)) => (Some(SharedString::from(id)), None),
			Some(CanvasHit::Fact(id)) => (None, Some(SharedString::from(id))),
			None => (None, None),
		};
		let changed = next_topic != self.hovered_topic || next_fact != self.hovered_fact;
		self.hovered_topic = next_topic;
		self.hovered_fact = next_fact;
		changed
	}

	fn continue_drag(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) -> bool {
		let Some(mut drag) = self.drag.take() else { return false };
		let dist = (sx - drag.start_x).hypot(sy - drag.start_y);
		if !drag.moved && dist < DRAG_THRESHOLD {
			self.drag = Some(drag);
			return false;
		}
		if let Some(cd) = drag.cluster.as_mut() {
			let layout_pt = {
				let guard = self.last_scene.borrow();
				guard.as_ref().map(|scene| {
					let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
					project(cam, scene.frame).layout(sx, sy)
				})
			};
			if let Some((lx, ly)) = layout_pt {
				let now = cx.background_executor().now();
				let start_pos = cd.last_targets.clone();
				let targets = nudge_around_drag(&cd.base_sky, &cd.last_targets, &cd.topic_id, lx - cd.grab_dx, ly - cd.grab_dy);
				cd.last_targets = targets.clone();
				let spring = (!cx.reduce_motion()).then_some(NUDGE_SPRING);
				let size = sky_size_key(&cd.base_sky);
				let springs = self.cluster_springs.get_or_insert_with(|| ClusterSprings::from_positions(now, size, &start_pos));
				springs.set_targets(now, &targets, Some(&cd.topic_id), spring);
				self.hovered_topic = Some(SharedString::from(cd.topic_id.clone()));
				drag.moved = true;
				drag.last_x = sx;
				drag.last_y = sy;
				self.drag = Some(drag);
				cx.notify();
				return true;
			}
		}
		// A press that turns into a pan picks nothing, so its topic lets go, as a key dragged off does.
		if drag.pressed.take().is_some() {
			cx.notify();
		}
		let step = (sx - drag.last_x, sy - drag.last_y);
		let panned = self.pan_camera(step.0, step.1);
		drag.track_speed(cx.background_executor().now(), step);
		drag.panned |= panned.is_some();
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

	/// Finishes a pointer press: commits a cluster drag (letting springs finish settling +
	/// auto-save), finishes a pan drag, or picks the hit topic/fact if the pointer did not drag.
	pub(crate) fn pointer_up(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let finished = self.drag.take();
		self.pointer = Some((sx, sy));
		if let Some(drag) = &finished {
			self.end_press(drag, cx);
		}
		if finished.as_ref().is_some_and(|d| d.moved) {
			if let Some(cd) = finished.and_then(|d| d.cluster)
				&& !cd.last_targets.is_empty()
			{
				let settled = cd.last_targets;
				let sky_w = cd.base_sky.width.max(1.);
				let sky_h = cd.base_sky.height.max(1.);
				for (id, &(cx_pos, cy_pos)) in &settled {
					let changed = cd.base_sky.cluster(id).is_some_and(|k| cluster_moved((k.cx, k.cy), (cx_pos, cy_pos)));
					if changed || id == &cd.topic_id || self.custom_positions.contains_key(id) {
						self.custom_positions.insert(id.clone(), [(cx_pos / sky_w).clamp(0., 1.), (cy_pos / sky_h).clamp(0., 1.)]);
					}
				}
				self.settled_scene = None;
				if let (Some(began), Some(&ended)) = (cd.base_sky.cluster(&cd.topic_id), settled.get(&cd.topic_id))
					&& cluster_moved((began.cx, began.cy), ended)
				{
					haptic::snap();
				}
				if cx.reduce_motion() {
					self.cluster_springs = None;
				} else if let Some(springs) = self.cluster_springs.as_mut() {
					let now = cx.background_executor().now();
					springs.set_targets(now, &settled, None, Some(NUDGE_SPRING));
				}
				self.persist_layout(cx);
				cx.notify();
			}
			return;
		}
		// The press that stopped a coast was no click.
		if finished.as_ref().is_some_and(|d| d.stopped_coast) {
			return;
		}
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
		let hit = match hit {
			CanvasHit::Fact(fid) => match scene.sky.star(&fid) {
				Some(star) if scene.sketched_topics.contains(&star.topic_id) => CanvasHit::Topic(star.topic_id.clone()),
				_ => CanvasHit::Fact(fid),
			},
			other => other,
		};
		let (CanvasHit::Topic(id) | CanvasHit::Fact(id)) = &hit;
		(!self.fading_out(id)).then_some(hit)
	}

	/// Ambient-mode far-view cluster hit-test (never hits facts or triggers drag/pan).
	fn ambient_topic_at(&self, sx: f32, sy: f32) -> Option<SharedString> {
		let guard = self.last_scene.borrow();
		let scene = guard.as_ref()?;
		let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
		match hit_test(&scene.sky, project(cam, scene.frame), false, &scene.figures.places, sx, sy)? {
			CanvasHit::Topic(id) => Some(SharedString::from(id)),
			CanvasHit::Fact(_) => None,
		}
	}

	/// Updates ambient star hover glow without dimming other clusters or tracking drag/pan.
	pub(crate) fn ambient_pointer_move(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = self.ambient_topic_at(sx, sy);
		if next != self.hovered_topic || self.hovered_fact.is_some() {
			self.hovered_topic = next;
			self.hovered_fact = None;
			cx.notify();
		}
	}

	/// Records a left press on an ambient star; opens Graph only if released on that star.
	pub(crate) fn ambient_pointer_down(&mut self, sx: f32, sy: f32) {
		self.ambient_press = self.ambient_topic_at(sx, sy).map(|id| (sx, sy, id));
	}

	/// Opens Graph focused on the clicked ambient star without ending the active lesson.
	pub(crate) fn ambient_pointer_up(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let Some((x0, y0, started)) = self.ambient_press.take() else { return };
		if (sx - x0).hypot(sy - y0) > 8. {
			return;
		}
		if self.ambient_topic_at(sx, sy).as_ref() != Some(&started) {
			return;
		}
		let Some(space) = self.scope.clone() else { return };
		self.hovered_topic = None;
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.open_space_graph_topic(space, started, cx));
			});
		}
	}

	/// Clears ambient hover and any pending ambient press when the pointer leaves the open sky.
	pub(crate) fn ambient_clear_hover(&mut self, cx: &mut Context<Self>) {
		self.ambient_press = None;
		self.clear_hover(cx);
	}
}
