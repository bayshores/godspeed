//! Constellation camera flight interpolation and topic/fact picking for `GraphPage`.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Window};

use super::graph::{CachedScene, GraphPage};
use super::graph_drag::apply_scene_overrides;
use crate::derive::graph::{Cam, CamFrame, InView, ZOOM_STEP, between_cam, cam_on_topic, ease_out_cubic, home_cam, is_near, pitch_of, top_zoom, view_rect, zoom_centered, zoomed};
use crate::derive::graph_figures::{Figures, count_in_view};
use crate::derive::graph_layout::Sky;
use crate::records::graph::GraphTopicLink;

/// Duration of an automatic camera flight between views.
pub(crate) const FLIGHT_MS: u64 = 300;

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

impl GraphPage {
	/// Evaluates the effective scene (applying any custom/dragged/gliding cluster positions) and
	/// current camera for `frame`, storing the effective scene in `last_scene` and requesting
	/// another animation frame while a flight or cluster glide is in progress.
	pub(crate) fn current_cam(&mut self, scene: &Rc<CachedScene>, topic_links: &[GraphTopicLink], window: &mut Window, cx: &mut Context<Self>) -> (Cam, Rc<CachedScene>) {
		let overrides = self.active_cluster_overrides(&scene.sky, window, cx);
		let effective = apply_scene_overrides(scene, topic_links, &overrides);
		*self.last_scene.borrow_mut() = Some(Rc::clone(&effective));

		let frame = effective.frame;
		if let Some(pending) = self.pending_flight.take() {
			let target = match pending {
				PendingFlight::Whole => Some(home_cam(frame)),
				PendingFlight::Topic(topic_id) => topic_target(&effective, &topic_id),
			};
			if let Some(target) = target {
				let from = self.cam.unwrap_or_else(|| home_cam(frame));
				if cx.reduce_motion() || same_cam(from, target) {
					self.cam = Some(target);
					self.flight = None;
				} else {
					self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
				}
			}
		}
		let base = self.cam.unwrap_or_else(|| home_cam(frame));
		let Some(flight) = self.flight else {
			return (base, effective);
		};
		let reduce = cx.reduce_motion();
		let elapsed = cx.background_executor().now().saturating_duration_since(flight.started).as_secs_f32();
		let dur = FLIGHT_MS as f32 / 1000.;
		if reduce || elapsed >= dur {
			self.cam = Some(flight.to);
			self.flight = None;
			return (flight.to, effective);
		}
		let t = ease_out_cubic(elapsed / dur);
		let next = between_cam(flight.from, flight.to, t);
		self.cam = Some(next);
		window.request_animation_frame();
		(next, effective)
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
		if cx.reduce_motion() || same_cam(from, target) {
			self.cam = Some(target);
			self.flight = None;
		} else {
			self.flight = Some(CameraFlight { from, to: target, started: cx.background_executor().now() });
		}
		cx.notify();
	}

	/// Smoothly zooms in one step about the canvas center.
	pub(crate) fn zoom_in(&mut self, cx: &mut Context<Self>) {
		self.step_zoom(ZOOM_STEP, cx);
	}

	/// Smoothly zooms out one step about the canvas center.
	pub(crate) fn zoom_out(&mut self, cx: &mut Context<Self>) {
		self.step_zoom(1. / ZOOM_STEP, cx);
	}

	fn step_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
		let target = {
			let guard = self.last_scene.borrow();
			guard.as_ref().and_then(|s| {
				let base = self.flight.map(|f| f.to).or(self.cam).unwrap_or_else(|| home_cam(s.frame));
				let z_max = top_zoom(s.nn, s.frame);
				let next = zoom_centered(base, s.frame, factor, z_max);
				(!same_cam(base, next)).then_some(next)
			})
		};
		if let Some(target) = target {
			self.pending_flight = None;
			self.start_flight(target, cx);
		}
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
}

fn same_cam(a: Cam, b: Cam) -> bool {
	(a.z - b.z).abs() < 1e-4 && (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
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
