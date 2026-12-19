//! The Graph camera's two glides: a pan that coasts on after the pointer lets go, and a wheel or
//! pinch zoom that eases to its target about the pointer. Both end at rest and ask no more frames.

use std::time::Instant;

use gpui_kit::{Context, Window};

use super::graph::GraphPage;
use super::graph_drag::DragState;
use crate::derive::graph::{Cam, CamFrame, home_cam, pan_by, project, zoom_at};
use crate::motion::spring::{Channel, Spring, seconds_between};

/// A coast loses its speed by a factor of e (about 0.37) every this many seconds, as a trackpad's
/// scroll does.
const COAST_TAU: f32 = 0.32;
/// Slower than this, in points a second, a coast has come to rest.
const COAST_REST: f32 = 10.;
/// A release slower than this, in points a second, is a placed hand and does not coast.
const COAST_MIN: f32 = 90.;
/// A hand that held still this long, in seconds, before it let go has stopped.
const HELD_STILL: f32 = 0.08;
/// How long, in seconds, the pointer's recent speed is averaged over.
const SPEED_WINDOW: f32 = 0.05;
/// The zoom's spring: short, so a wheel notch reads as one glide and a fast scroll keeps up.
const ZOOM_SPRING: Spring = Spring { response: 0.14, damping: 1. };
/// The zoom's level, as its natural log, is at rest this close to its target.
const ZOOM_REST: f64 = 0.0005;

/// A pan carrying on at the speed the pointer let go with, in points a second.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Coast {
	vx: f32,
	vy: f32,
	last: Instant,
	/// Where the pointer let go, in the picture, which the hover follows as the picture moves under it.
	at: (f32, f32),
}

impl Coast {
	/// How far the coast moved since it was last stepped, as of `now`, and whether it still goes on.
	fn step(&mut self, now: Instant) -> ((f32, f32), bool) {
		let secs = now.saturating_duration_since(self.last).as_secs_f32();
		self.last = now;
		let left = (-secs / COAST_TAU).exp();
		// The area under the speed's decay: the same distance at any frame rate.
		let travel = COAST_TAU * (1. - left);
		let moved = (self.vx * travel, self.vy * travel);
		self.vx *= left;
		self.vy *= left;
		(moved, self.vx.hypot(self.vy) >= COAST_REST)
	}
}

/// A zoom on its way to its target level, about the screen point it is aimed at.
#[derive(Clone, Debug)]
pub(crate) struct ZoomGlide {
	epoch: Instant,
	anchor: (f32, f32),
	/// The natural log of the zoom, so a notch up and a notch down are as far apart in every view.
	level: Channel,
}

impl ZoomGlide {
	fn at(now: Instant, zoom: f32) -> Self {
		Self { epoch: now, anchor: (0., 0.), level: Channel::at(f64::from(zoom.max(1.).ln()), ZOOM_REST, 0.) }
	}

	/// Aims `factor` further than the target is now, about `anchor`, and no further than the views allow.
	fn aim(&mut self, now: Instant, factor: f32, anchor: (f32, f32), z_max: f32) {
		let target = (self.level.target() + f64::from(factor.ln())).clamp(0., f64::from(z_max.max(1.).ln()));
		self.anchor = anchor;
		self.level.to(target, Some(ZOOM_SPRING), seconds_between(self.epoch, now));
	}
}

/// What the camera is doing on its own between the pointer's moves.
#[derive(Clone, Debug, Default)]
pub(crate) struct CamMotion {
	pub(super) coast: Option<Coast>,
	pub(super) zoom: Option<ZoomGlide>,
}

impl CamMotion {
	/// Stops both: a press, a flight or a new view takes the camera by hand.
	pub(crate) fn stop(&mut self) {
		*self = Self::default();
	}
}

impl DragState {
	/// Follows the pointer's speed over its last moves: the average over `SPEED_WINDOW`, so the
	/// rate its events come at makes no difference.
	pub(super) fn track_speed(&mut self, now: Instant, (dx, dy): (f32, f32)) {
		let secs = now.saturating_duration_since(self.moved_at).as_secs_f32().max(1. / 1000.);
		let share = 1. - (-secs / SPEED_WINDOW).exp();
		self.speed = (self.speed.0 + (dx / secs - self.speed.0) * share, self.speed.1 + (dy / secs - self.speed.1) * share);
		self.moved_at = now;
	}
}

impl GraphPage {
	/// Lets a pan that ends now carry on with the speed it had, unless the hand held still before
	/// letting go, or motion is reduced.
	pub(super) fn begin_coast(&mut self, drag: &DragState, cx: &mut Context<Self>) {
		let now = cx.background_executor().now();
		let (vx, vy) = drag.speed;
		let still = now.saturating_duration_since(drag.moved_at).as_secs_f32() > HELD_STILL;
		if !drag.panned || still || cx.reduce_motion() || vx.hypot(vy) < COAST_MIN {
			return;
		}
		self.cam_motion.coast = Some(Coast { vx, vy, last: now, at: (drag.last_x, drag.last_y) });
		cx.notify();
	}

	/// Zooms by `factor` about the screen point `(sx, sy)`: the view glides to its target level and the
	/// point under the pointer stays under it (at once under Reduce Motion, in `glide_camera`).
	pub(crate) fn zoom_by(&mut self, factor: f32, sx: f32, sy: f32, cx: &mut Context<Self>) {
		let Some((cur, z_max)) = self.last_scene.borrow().as_ref().map(|s| (self.cam.unwrap_or_else(|| home_cam(s.frame)), s.top_zoom())) else { return };
		self.flight = None;
		self.pending_flight = None;
		self.cam_topic = None;
		self.cam_motion.coast = None;
		let now = cx.background_executor().now();
		self.cam_motion.zoom.get_or_insert_with(|| ZoomGlide::at(now, cur.z)).aim(now, factor, (sx, sy), z_max);
		cx.notify();
	}

	/// The camera after this frame's glides: `cam` carried on by a coast and eased toward a zoom's
	/// target. Asks for the next frame only while either is still moving.
	pub(super) fn glide_camera(&mut self, mut cam: Cam, frame: CamFrame, z_max: f32, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> Cam {
		let mut moving = false;
		if let Some(coast) = self.cam_motion.coast.as_mut() {
			let ((dx, dy), mut going) = coast.step(now);
			let next = pan_by(cam, frame, dx, dy, z_max);
			// The sky's edge stops the coast on the side it holds the camera back.
			let k = project(cam, frame).k;
			if (next.x - (cam.x - dx / k)).abs() > 1e-3 {
				coast.vx = 0.;
			}
			if (next.y - (cam.y - dy / k)).abs() > 1e-3 {
				coast.vy = 0.;
			}
			going &= (coast.vx != 0. || coast.vy != 0.) && !cx.reduce_motion();
			cam = next;
			moving = going;
			let at = coast.at;
			// The picture moves under a pointer that stands still, so what it is on is read again.
			self.cam = Some(cam);
			self.refresh_hover(at.0, at.1);
			if !going {
				self.cam_motion.coast = None;
			}
		}
		if let Some(glide) = self.cam_motion.zoom.as_mut() {
			let t = seconds_between(glide.epoch, now);
			if cx.reduce_motion() {
				glide.level.to(glide.level.target(), None, t);
			}
			let zoom = (glide.level.advance(t) as f32).exp();
			cam = zoom_at(cam, frame, zoom / cam.z, glide.anchor.0, glide.anchor.1, z_max);
			if glide.level.moving() {
				moving = true;
			} else {
				self.cam_motion.zoom = None;
			}
		}
		if moving {
			window.request_animation_frame();
		}
		cam
	}
}
