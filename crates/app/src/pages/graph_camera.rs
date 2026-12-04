//! Constellation camera flight interpolation, wheel/pinch zoom, pointer drag-pan, topic/fact
//! picking, and canvas hit-testing for `GraphPage`.

use std::collections::HashMap;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Window};

use super::graph::{CachedScene, GraphPage};
use crate::derive::graph::{Cam, CamFrame, InView, between_cam, cam_on_topic, ease_out_cubic, home_cam, is_near, pan_by, pitch_of, project, top_zoom, view_rect, wheel_factor, zoom_at, zoomed};
use crate::derive::graph_figures::{CanvasHit, Figures, count_in_view, hit_test};
use crate::derive::graph_layout::Sky;

/// Duration of an automatic camera flight between views.
pub(crate) const FLIGHT_MS: u64 = 300;
/// Pointer drag threshold in points before a press becomes a pan instead of a click.
const DRAG_THRESHOLD: f32 = 4.;

/// Active camera flight interpolation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CameraFlight {
	pub(crate) from: Cam,
	pub(crate) to: Cam,
	pub(crate) started: Instant,
}

/// Deferred camera target resolved on the next render against the post-layout `CamFrame`.
#[derive(Clone, Debug)]
pub(crate) enum PendingFlight {
	Whole,
	Topic(SharedString),
}

/// Active pointer drag state on the constellation canvas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DragState {
	pub(crate) start_x: f32,
	pub(crate) start_y: f32,
	pub(crate) last_x: f32,
	pub(crate) last_y: f32,
	pub(crate) moved: bool,
}

impl GraphPage {
	/// Current camera evaluated for `frame`, resolving any deferred flight against the current
	/// layout and requesting another animation frame only while the flight is in progress.
	pub(crate) fn current_cam(&mut self, scene: &CachedScene, window: &mut Window, cx: &mut Context<Self>) -> Cam {
		let frame = scene.frame;
		if let Some(pending) = self.pending_flight.take() {
			let target = match pending {
				PendingFlight::Whole => Some(home_cam(frame)),
				PendingFlight::Topic(topic_id) => topic_target(scene, &topic_id),
			};
			if let Some(target) = target {
				let from = self.cam.unwrap_or_else(|| home_cam(frame));
				if cx.reduce_motion() {
					self.cam = Some(target);
					self.flight = None;
				} else {
					self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
				}
			}
		}
		let base = self.cam.unwrap_or_else(|| home_cam(frame));
		let Some(flight) = self.flight else {
			return base;
		};
		let reduce = cx.reduce_motion();
		let elapsed = cx.background_executor().now().saturating_duration_since(flight.started).as_secs_f32();
		let dur = FLIGHT_MS as f32 / 1000.;
		if reduce || elapsed >= dur {
			self.cam = Some(flight.to);
			self.flight = None;
			return flight.to;
		}
		let t = ease_out_cubic(elapsed / dur);
		let next = between_cam(flight.from, flight.to, t);
		self.cam = Some(next);
		window.request_animation_frame();
		next
	}

	/// Computes what is currently in view for the foot line; `None` at whole space.
	pub(crate) fn in_view(&self, sky: &Sky, frame: CamFrame, cam: Cam, nn: f32, figures: &Figures) -> Option<InView> {
		if !zoomed(cam) {
			return None;
		}
		let data = self.data.ready()?;
		let fact_by_id: HashMap<&str, &_> = data.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
		let near = is_near(pitch_of(cam, frame, nn), cam.z);
		let places = near.then_some(&figures.places);
		Some(count_in_view(sky, view_rect(cam, frame, 0.), &fact_by_id, places))
	}

	/// Starts a smooth flight (or instant jump under reduced motion) to `target`.
	pub(crate) fn start_flight(&mut self, target: Cam, cx: &mut Context<Self>) {
		let from = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame))).unwrap_or(target);
		if cx.reduce_motion() {
			self.cam = Some(target);
			self.flight = None;
		} else {
			self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
		}
		cx.notify();
	}

	/// Flies back out to the whole space.
	pub(crate) fn fly_whole(&mut self, cx: &mut Context<Self>) {
		self.pending_flight = Some(PendingFlight::Whole);
		cx.notify();
	}

	/// Picks or toggles a topic cluster, flying into it or flying back on deselect.
	pub(crate) fn pick_topic(&mut self, topic_id: Option<SharedString>, cx: &mut Context<Self>) {
		let closes = topic_id.is_none() || topic_id == self.selected_topic;
		self.selected_fact = None;
		self.links_expanded = false;
		self.source_error = None;
		if closes {
			let had = self.selected_topic.take().is_some();
			if had {
				let back = self.saved_back.take().or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
				if let Some(target) = back {
					self.start_flight(target, cx);
				}
			}
		} else if let Some(id) = topic_id {
			if self.selected_topic.is_none() {
				self.saved_back = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
			}
			self.selected_topic = Some(id.clone());
			self.fly_to_topic(&id, cx);
		}
		cx.notify();
	}

	fn fly_to_topic(&mut self, topic_id: &str, cx: &mut Context<Self>) {
		self.pending_flight = Some(PendingFlight::Topic(SharedString::from(topic_id.to_owned())));
		cx.notify();
	}

	/// Opens a fact panel (and picks its topic when grouped), flying into its topic if not already near.
	pub(crate) fn pick_fact(&mut self, fact_id: SharedString, cx: &mut Context<Self>) {
		self.links_expanded = false;
		self.source_error = None;
		let topic_info = self.data.ready().and_then(|d| {
			let waiting = crate::derive::graph::nothing_grouped(&d.topics);
			let f = d.facts.iter().find(|f| f.id == fact_id)?;
			(!waiting).then(|| f.topic_id.clone()).flatten()
		});
		if let Some(tid) = topic_info {
			if self.selected_topic.is_none() {
				self.saved_back = self.cam.or_else(|| self.last_scene.borrow().as_ref().map(|s| home_cam(s.frame)));
			}
			let already_near = self.last_scene.borrow().as_ref().is_some_and(|s| {
				let c = self.cam.unwrap_or_else(|| home_cam(s.frame));
				is_near(pitch_of(c, s.frame, s.nn), c.z) && self.selected_topic.as_ref() == Some(&tid)
			});
			self.selected_topic = Some(tid.clone());
			if !already_near {
				self.fly_to_topic(&tid, cx);
			}
		}
		self.selected_fact = Some(fact_id);
		cx.notify();
	}

	/// Returns from a Fact panel to its parent Topic panel.
	pub(crate) fn back_to_topic(&mut self, cx: &mut Context<Self>) {
		self.selected_fact = None;
		self.links_expanded = false;
		self.source_error = None;
		cx.notify();
	}

	/// Closes both Fact and Topic panels and flies back to the pre-pick view.
	pub(crate) fn close_panel(&mut self, cx: &mut Context<Self>) {
		self.pick_topic(None, cx);
	}

	/// Handles scroll wheel zoom on the constellation canvas toward `(sx, sy)`.
	pub(crate) fn wheel_zoom(&mut self, delta_y: f32, pinch: bool, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let next = {
			let guard = self.last_scene.borrow();
			guard.as_ref().map(|s| {
				let cur = self.cam.unwrap_or_else(|| home_cam(s.frame));
				let z_max = top_zoom(s.nn, s.frame);
				zoom_at(cur, s.frame, wheel_factor(delta_y, pinch), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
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
				let z_max = top_zoom(s.nn, s.frame);
				zoom_at(cur, s.frame, factor.max(0.01), sx, sy, z_max)
			})
		};
		if let Some(cam) = next {
			self.flight = None;
			self.pending_flight = None;
			self.cam = Some(cam);
			cx.notify();
		}
	}

	/// Starts a pointer press on the canvas (may become a pan drag or click).
	pub(crate) fn pointer_down(&mut self, sx: f32, sy: f32) {
		self.drag = Some(DragState { start_x: sx, start_y: sy, last_x: sx, last_y: sy, moved: false });
	}

	/// Clears active topic/fact hover when the pointer leaves the canvas.
	pub(crate) fn clear_hover(&mut self, cx: &mut Context<Self>) {
		if self.hovered_topic.take().is_some() || self.hovered_fact.take().is_some() {
			cx.notify();
		}
	}

	/// Cancels an active drag if the pointer button was released outside the canvas.
	pub(crate) fn cancel_drag(&mut self) {
		self.drag = None;
	}

	/// Handles pointer movement over the canvas: pans if dragging while zoomed, otherwise updates hover.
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
		let Some(mut drag) = self.drag else { return false };
		let dist = (sx - drag.start_x).hypot(sy - drag.start_y);
		if !drag.moved && dist < DRAG_THRESHOLD {
			return false;
		}
		let panned = self.pan_camera(sx - drag.last_x, sy - drag.last_y);
		drag.moved = true;
		drag.last_x = sx;
		drag.last_y = sy;
		self.drag = Some(drag);
		if let Some(cam) = panned {
			self.flight = None;
			self.pending_flight = None;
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
		Some(pan_by(cur, scene.frame, dx, dy, top_zoom(scene.nn, scene.frame)))
	}

	/// Finishes a pointer press: if it did not drag, picks the hit topic/fact or closes the open panel.
	pub(crate) fn pointer_up(&mut self, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let moved = self.drag.take().is_some_and(|d| d.moved);
		if moved {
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
		hit_test(&scene.sky, project(cam, scene.frame), near, &scene.figures.places, sx, sy)
	}
}

fn topic_target(s: &CachedScene, topic_id: &str) -> Option<Cam> {
	let k = s.sky.cluster(topic_id)?;
	let mut min_y = k.cy;
	let mut max_y = k.cy;
	let mut max_dx = k.r;
	for st in &k.stars {
		let (px, py) = s.figures.places.get(&st.id).copied().unwrap_or((st.cx, st.cy));
		min_y = min_y.min(py);
		max_y = max_y.max(py);
		max_dx = max_dx.max((px - k.cx).abs());
	}
	let fig_r = k.r.max(max_dx).max((max_y - min_y) / 2. + 12.);
	let fig_cy = (min_y + max_y) / 2.;
	let z_max = top_zoom(s.nn, s.frame);
	Some(cam_on_topic((k.cx, fig_cy), fig_r, min_y, k.text.len(), s.frame, (s.nn, z_max)))
}
