//! Constellation camera flight interpolation and topic/fact picking for `GraphPage`.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{Context, SharedString, Window};

use super::graph::{CachedScene, GraphPage};
use super::graph_spaces::anchor_origin;
use crate::derive::graph::{Cam, CamFrame, InView, ZOOM_STEP, between_cam, cam_on_sketched_topic, cam_on_topic, clamp_cam, ease_out_cubic, home_cam, is_near, kept_view, nothing_grouped, pitch_of, view_rect, zoom_centered, zoomed};
use crate::derive::graph_figures::{Figures, count_in_view};
use crate::derive::graph_layout::{Cluster, Sky};
use crate::records::graph::GraphData;

/// Duration of an automatic camera flight between views.
pub(crate) const FLIGHT_MS: u64 = 300;

/// Active camera flight interpolation.
#[derive(Clone, Debug)]
pub(crate) struct CameraFlight {
	pub(crate) from: Cam,
	pub(crate) to: Cam,
	pub(crate) target: Option<PendingFlight>,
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
	/// another animation frame while a flight, a cluster spring, a pan's coast or a zoom's glide is in progress.
	pub(crate) fn current_cam(&mut self, scene: &Rc<CachedScene>, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> (Cam, Rc<CachedScene>) {
		let effective = self.effective_scene(scene, now, window, cx);
		let before = self.last_scene.borrow_mut().replace(Rc::clone(&effective));

		let frame = effective.frame;
		let new_sky = self.cam_drawn.replace((frame, self.data_version)) != Some((frame, self.data_version));
		let z_max = effective.top_zoom();
		// Across a change between one space and all of them, the new picture takes the old view.
		let carried = match self.carry.take() {
			Some(carry) if carry.version == self.data_version => {
				self.cam = Some(carry.into_frame(frame, anchor_origin(&effective.sky, self.scope.as_deref())));
				true
			}
			kept => {
				self.carry = kept;
				false
			}
		};
		let relaid = new_sky && !carried;
		if let Some(pending) = self.pending_flight.take() {
			let target = resolve_target(&effective, &pending);
			if let Some(target) = target {
				self.cam_topic = match &pending {
					PendingFlight::Topic(id) => Some(id.clone()),
					PendingFlight::Whole => None,
				};
				let from = self.cam.map_or_else(|| home_cam(frame), |c| if relaid { clamp_cam(c, frame, z_max) } else { c });
				if cx.reduce_motion() || same_cam(from, target) {
					self.cam = Some(target);
					self.flight = None;
				} else {
					self.flight = Some(CameraFlight { from, to: target, target: Some(pending), started: now });
				}
			}
		} else if relaid {
			// When the bottom slip opens or closes, the window resizes or new data lands, the sky is
			// laid out again; retarget any active flight or focused topic to the new coordinates.
			// The topics jump to their new places, so the camera does too, never flying after them.
			if let Some(flight) = self.flight.as_mut() {
				flight.from = clamp_cam(flight.from, frame, z_max);
				flight.to = flight
					.target
					.as_ref()
					.and_then(|t| resolve_target(&effective, t))
					.unwrap_or_else(|| clamp_cam(flight.to, frame, z_max));
			} else if let Some(tid) = self.cam_topic.clone()
				&& self.selected_topic.as_ref() == Some(&tid)
				&& let Some(target) = topic_target(&effective, &tid)
			{
				self.cam = Some(target);
			} else if let Some(cur) = self.cam {
				// The sky moved, so a view zoomed in by hand follows the topic it was on, not its old spot.
				let kept = before.as_deref().and_then(|before| view_on_new_sky(cur, before, &effective)).unwrap_or(cur);
				self.cam = Some(if zoomed(cur) { clamp_cam(kept, frame, z_max) } else { home_cam(frame) });
			}
		}
		let base = self.cam.unwrap_or_else(|| home_cam(frame));
		let Some(flight) = self.flight.clone() else {
			let glided = self.glide_camera(base, frame, z_max, now, window, cx);
			if glided != base {
				self.cam = Some(glided);
			}
			self.finish_narrowing(now, cx);
			return (glided, effective);
		};
		self.cam_motion.stop();
		let reduce = cx.reduce_motion();
		let elapsed = now.saturating_duration_since(flight.started).as_secs_f32();
		let dur = FLIGHT_MS as f32 / 1000.;
		if reduce || elapsed >= dur {
			self.cam = Some(flight.to);
			self.flight = None;
			self.finish_narrowing(now, cx);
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
		let fact_by_id: HashMap<&str, &_> = data.facts.iter().filter(|f| !data.fact_is_sketched(f)).map(|f| (f.id.as_ref(), f)).collect();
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
			self.flight = Some(CameraFlight { from, to: target, target: None, started: cx.background_executor().now() });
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
				let base = self.flight.as_ref().map(|f| f.to).or(self.cam).unwrap_or_else(|| home_cam(s.frame));
				let z_max = s.top_zoom();
				let next = zoom_centered(base, s.frame, factor, z_max);
				(!same_cam(base, next)).then_some(next)
			})
		};
		if let Some(target) = target {
			self.fly_by_hand(target, cx);
		}
	}

	/// Flies to a view the learner's own keys asked for, which follows no topic.
	pub(super) fn fly_by_hand(&mut self, view: Cam, cx: &mut Context<Self>) {
		self.pending_flight = None;
		self.cam_topic = None;
		self.start_flight(view, cx);
	}

	/// Flies back out to the whole space. On the way back from all spaces, whose picture is still
	/// drawn, the whole is the open space's part of it: the camera carries over to the open space alone.
	pub(crate) fn fly_whole(&mut self, cx: &mut Context<Self>) {
		if self.on_way_back() && self.fly_to_open_space(cx) {
			return;
		}
		self.cam_topic = None;
		self.pending_flight = Some(PendingFlight::Whole);
		cx.notify();
	}

	/// Flies with the topics as they glide to their places in `to`: to the followed topic's new
	/// place, or keeping a view zoomed in by hand on the topic it is on.
	pub(super) fn fly_with_layout(&mut self, to: &CachedScene, cx: &mut Context<Self>) {
		let followed = self.cam_topic.as_deref().and_then(|id| topic_target(to, id));
		let target = followed.or_else(|| {
			let cur = self.flight.as_ref().map(|f| f.to).or(self.cam).filter(|c| zoomed(*c))?;
			let kept = view_on_new_sky(cur, self.last_scene.borrow().as_deref()?, to)?;
			Some(clamp_cam(kept, to.frame, to.top_zoom()))
		});
		if let Some(target) = target {
			self.start_flight(target, cx);
		}
	}

	/// Before the first topic is picked: keeps the view that closing its panel flies back to. While
	/// the view is still to be carried between one space and all, it is in the old picture's units.
	fn keep_way_back(&mut self) {
		if self.selected_topic.is_none() && self.carry.is_none() {
			self.saved_back = self.last_scene.borrow().as_ref().map(|s| (self.cam.unwrap_or_else(|| home_cam(s.frame)), Rc::clone(s)));
		}
	}

	/// The view a closing panel flies back to, on the topic it showed also when the sky was laid out
	/// again under the panel. None when that view was the whole space, or none of its topics is left.
	fn way_back(&mut self) -> Option<Cam> {
		let (back, seen_on) = self.saved_back.take().filter(|(back, _)| zoomed(*back))?;
		let scene = self.last_scene.borrow().clone()?;
		let kept = view_on_new_sky(back, &seen_on, &scene)?;
		Some(clamp_cam(kept, scene.frame, scene.top_zoom()))
	}

	/// Picks or toggles a topic cluster, flying into it or flying back on deselect.
	pub(crate) fn pick_topic(&mut self, topic_id: Option<SharedString>, cx: &mut Context<Self>) {
		let closes = topic_id.is_none() || topic_id == self.selected_topic;
		self.drop_panel_ask();
		self.selected_fact = None;
		self.links_expanded = false;
		self.source_error = None;
		if closes {
			self.cam_topic = None;
			let had = self.selected_topic.take().is_some();
			if had {
				match self.way_back() {
					Some(back) => self.start_flight(back, cx),
					None => self.fly_whole(cx),
				}
			}
		} else if let Some(id) = topic_id {
			self.keep_way_back();
			self.selected_topic = Some(id.clone());
			self.keyed_topic = Some(id.clone());
			self.fly_to_topic(&id, cx);
		}
		cx.notify();
	}

	fn fly_to_topic(&mut self, topic_id: &str, cx: &mut Context<Self>) {
		self.pending_flight = Some(PendingFlight::Topic(SharedString::from(topic_id.to_owned())));
		cx.notify();
	}

	/// Opens a fact panel (and picks its topic when grouped), flying into its topic if not already near.
	/// Synthetic stars of a sketched-only path topic open their topic panel instead.
	pub(crate) fn pick_fact(&mut self, fact_id: SharedString, cx: &mut Context<Self>) {
		if let Some(data) = self.data.ready()
			&& let Some(fact) = data.facts.iter().find(|f| f.id == fact_id)
			&& data.fact_is_sketched(fact)
		{
			if let Some(tid) = fact.topic_id.clone() {
				self.pick_topic(Some(tid), cx);
			}
			return;
		}
		self.drop_panel_ask();
		self.links_expanded = false;
		self.source_error = None;
		if let Some(tid) = self.data.ready().and_then(|data| topic_of_fact(data, &fact_id)) {
			self.keep_way_back();
			let already_near = self.last_scene.borrow().as_ref().is_some_and(|s| {
				let c = self.cam.unwrap_or_else(|| home_cam(s.frame));
				is_near(pitch_of(c, s.frame, s.nn), c.z) && self.selected_topic.as_ref() == Some(&tid)
			});
			self.selected_topic = Some(tid.clone());
			self.keyed_topic = Some(tid.clone());
			if !already_near {
				self.fly_to_topic(&tid, cx);
			}
		}
		self.selected_fact = Some(fact_id);
		cx.notify();
	}

	/// Keeps the open fact's panel under the topic `data` has the fact in, which a new grouping may
	/// have changed. A camera on the old topic, or on its way there, flies to the new one; a view
	/// the learner moved by hand stays.
	pub(super) fn follow_open_fact(&mut self, data: &GraphData, cx: &mut Context<Self>) {
		let Some(topic) = self.selected_fact.as_deref().and_then(|id| topic_of_fact(data, id)) else { return };
		self.keep_way_back();
		let Some(old) = self.selected_topic.replace(topic.clone()).filter(|old| *old != topic) else { return };
		// Keys that an arrow took to another topic stay there.
		if self.keyed_topic.as_ref() == Some(&old) {
			self.keyed_topic = Some(topic.clone());
		}
		if self.cam_topic.as_ref() == Some(&old) || matches!(&self.pending_flight, Some(PendingFlight::Topic(id)) if *id == old) {
			self.fly_to_topic(&topic, cx);
		}
	}

	/// Returns from a Fact panel to its parent Topic panel.
	pub(crate) fn back_to_topic(&mut self, cx: &mut Context<Self>) {
		self.drop_panel_ask();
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

/// The topic a fact's panel opens under: the fact's own, or none while nothing is grouped yet.
fn topic_of_fact(data: &GraphData, fact_id: &str) -> Option<SharedString> {
	if nothing_grouped(&data.topics) {
		return None;
	}
	data.facts.iter().find(|f| f.id.as_ref() == fact_id)?.topic_id.clone()
}

fn same_cam(a: Cam, b: Cam) -> bool {
	(a.z - b.z).abs() < 1e-4 && (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
}

fn resolve_target(s: &CachedScene, pending: &PendingFlight) -> Option<Cam> {
	match pending {
		PendingFlight::Whole => Some(home_cam(s.frame)),
		PendingFlight::Topic(topic_id) => topic_target(s, topic_id),
	}
}

/// `cur` as it looked on `before`, carried to `after`, whose sky was laid out anew: of the topics
/// `after` still has, the one nearest its middle keeps its place in the canvas.
fn view_on_new_sky(cur: Cam, before: &CachedScene, after: &CachedScene) -> Option<Cam> {
	let off = |k: &Cluster| (k.cx - cur.x).hypot(k.cy - cur.y);
	let kept = before.sky.clusters.iter().filter_map(|k| Some((k, after.sky.cluster(&k.topic_id)?)));
	let (near, moved) = kept.min_by(|(a, _), (b, _)| off(a).total_cmp(&off(b)))?;
	Some(kept_view(cur, (before.frame, after.frame), ((near.cx, near.cy), (moved.cx, moved.cy))))
}

fn topic_target(s: &CachedScene, topic_id: &str) -> Option<Cam> {
	let k = s.sky.cluster(topic_id)?;
	let z_max = s.top_zoom();
	if s.sketched_topics.contains(topic_id) {
		return Some(cam_on_sketched_topic((k.cx, k.cy), k.r, k.text.len(), s.frame, (s.nn, z_max)));
	}
	let (mut min_x, mut max_x, mut min_y, mut max_y) = if let Some(first) = k.stars.first() {
		let (fx, fy) = s.figures.places.get(&first.id).copied().unwrap_or((first.cx, first.cy));
		(fx, fx, fy, fy)
	} else {
		(k.cx, k.cx, k.cy, k.cy)
	};
	for st in &k.stars {
		let (px, py) = s.figures.places.get(&st.id).copied().unwrap_or((st.cx, st.cy));
		min_x = min_x.min(px);
		max_x = max_x.max(px);
		min_y = min_y.min(py);
		max_y = max_y.max(py);
	}
	let fig_cx = (min_x + max_x) / 2.;
	let fig_cy = (min_y + max_y) / 2.;
	let fig_r = k.r.max((max_x - min_x) / 2. + 12.).max((max_y - min_y) / 2. + 12.);
	let z_max = s.top_zoom();
	Some(cam_on_topic((fig_cx, fig_cy), fig_r, min_y, k.text.len(), s.frame, (s.nn, z_max)))
}
