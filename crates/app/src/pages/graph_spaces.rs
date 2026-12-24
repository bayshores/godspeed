//! All spaces: the Graph widened from the open space to every open space and Unsorted (the facts in no space), and back.
//! The camera carries the picture across each change, so nothing in the open space jumps: it
//! flies out to the whole picture as the other spaces fade in, and back to the open space as they
//! fade out, before the open space is drawn alone.

use std::time::{Duration, Instant};

use gpui_kit::{App, Context, Window};

use super::graph::{CachedScene, GraphPage};
use super::graph_camera::FLIGHT_MS;
use crate::derive::graph::{Cam, CamFrame, ease_out_cubic, home_cam};
use crate::derive::graph_layout::{Sky, open_space_fit};
use crate::records::graph::GraphData;

/// Whether the Graph shows the open space alone or every space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Spaces {
	#[default]
	One,
	/// Every space, asked for or shown.
	All,
	/// Flying back to the open space, before it is drawn alone.
	Narrowing,
}

/// The camera before a change between one space and all of them, which the next picture takes
/// so the open space stays where it was.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Carry {
	/// The data version whose picture takes it.
	pub(super) version: u64,
	cam: Cam,
	scale: f32,
	/// The open space's corner in the picture being left.
	origin: (f32, f32),
}

impl Carry {
	/// The same view in `frame`, whose open space's corner is `origin`.
	pub(super) fn into_frame(self, frame: CamFrame, origin: (f32, f32)) -> Cam {
		Cam { z: self.scale * self.cam.z / frame.scale.max(1e-4), x: self.cam.x - self.origin.0 + origin.0, y: self.cam.y - self.origin.1 + origin.1 }
	}
}

/// The open space's corner in `sky`: its block's in All spaces, else the picture's own.
pub(super) fn anchor_origin(sky: &Sky, scope: Option<&str>) -> (f32, f32) {
	sky.anchor(scope).map_or((0., 0.), |block| (block.page.0, block.page.1))
}

impl GraphPage {
	/// True while every space is drawn.
	pub(super) fn shows_all(&self) -> bool {
		self.data.ready().is_some_and(|data| !data.blocks.is_empty())
	}

	/// True on the way back from all spaces, while their picture is still drawn.
	pub(super) fn on_way_back(&self) -> bool {
		self.spaces != Spaces::All && self.shows_all()
	}

	/// Turns All spaces on or off from the foot's key.
	pub(crate) fn set_all_spaces(&mut self, on: bool, cx: &mut Context<Self>) {
		let now = cx.background_executor().now();
		if !on {
			self.unread.clear();
		}
		match (on, self.spaces) {
			(true, Spaces::One | Spaces::Narrowing) => {
				self.spaces = Spaces::All;
				if self.shows_all() {
					// Pressed again on the way back: the other spaces are still drawn.
					self.fade = Some((now, true));
					self.fly_whole(cx);
				} else {
					self.reload(cx);
				}
			}
			(false, Spaces::All) if self.shows_all() => {
				self.spaces = Spaces::Narrowing;
				self.fade = Some((now, false));
				if !self.fly_to_open_space(cx) {
					self.narrowed(cx);
				}
				self.finish_narrowing(now, cx);
			}
			// The read of every space still out is dropped when it lands.
			(false, Spaces::All) => self.spaces = Spaces::One,
			_ => {}
		}
		cx.notify();
	}

	/// Flies to the open space's part of the whole picture; false when the picture does not hold it.
	pub(super) fn fly_to_open_space(&mut self, cx: &mut Context<Self>) -> bool {
		self.cam_topic = None;
		self.pending_flight = None;
		let target = self.last_scene.borrow().as_ref().and_then(|scene| self.open_space_view(scene));
		if let Some(target) = target {
			self.start_flight(target, cx);
		}
		target.is_some()
	}

	/// The view of the whole picture that frames the open space as its own page does.
	fn open_space_view(&self, scene: &CachedScene) -> Option<Cam> {
		let block = scene.sky.anchor(self.scope.as_deref())?;
		let frame = scene.frame;
		let (x, y, w, h) = block.page;
		let fit = open_space_fit(block, (frame.base_room.width(), frame.base_room.height()));
		let (bx, by) = frame.base_room.center();
		let scale = fit.max(1e-4);
		Some(Cam {
			z: fit / frame.scale.max(1e-4),
			x: x + w / 2. + (frame.w / 2. - bx) / scale,
			y: y + h / 2. + (frame.h / 2. - by) / scale,
		})
	}

	/// The way back ends once the camera stands, by the flight's end or by a wheel, pinch or drag
	/// that stopped it, and the other spaces have faded out by `now`.
	pub(super) fn finish_narrowing(&mut self, now: Instant, cx: &mut Context<Self>) {
		if self.spaces == Spaces::Narrowing && self.flight.is_none() && !self.fading(now, cx) {
			self.narrowed(cx);
		}
	}

	/// After the way back, or a read of every space with no facts: the open space is read again and
	/// drawn alone.
	pub(super) fn narrowed(&mut self, cx: &mut Context<Self>) {
		self.spaces = Spaces::One;
		self.reload(cx);
	}

	/// Notes the view before `next` replaces the data when it changes between one space and all,
	/// and starts the flight out when all spaces arrive.
	pub(super) fn carry_view(&mut self, next: &GraphData, version: u64, now: Instant) {
		let (was_all, all) = (self.shows_all(), !next.blocks.is_empty());
		if was_all == all || self.data.ready().is_none() {
			return;
		}
		if let Some(scene) = self.last_scene.borrow().as_ref() {
			let cam = self.cam.unwrap_or_else(|| home_cam(scene.frame));
			self.carry = Some(Carry { version, cam, scale: scene.frame.scale, origin: anchor_origin(&scene.sky, self.scope.as_deref()) });
		}
		self.flight = None;
		// A glide runs in the picture being left, in its units.
		self.cam_motion.stop();
		self.cam_topic = None;
		// So is the view a panel's close would fly back to: closing it now flies whole.
		self.saved_back = None;
		if all {
			self.fade = Some((now, true));
			self.pending_flight = Some(super::graph_camera::PendingFlight::Whole);
		} else {
			self.fade = None;
		}
	}

	/// True from a press of All spaces until the picture it asks for is drawn and the camera has
	/// landed. The foot then shows the counts it will show at the end, never a Whole space key
	/// that is gone again a moment later.
	pub(crate) fn changing_spaces(&self, now: Instant, cx: &App) -> bool {
		let drawn = match self.spaces {
			Spaces::One => !self.shows_all(),
			Spaces::All => self.shows_all(),
			Spaces::Narrowing => false,
		};
		!drawn || self.fading(now, cx)
	}

	/// True while the other spaces fade in or out at `now`. One draw passes every part the same
	/// `now`, so no two parts of it disagree about whether the fade is over.
	fn fading(&self, now: Instant, cx: &App) -> bool {
		self.fade.is_some_and(|(began, _)| !cx.reduce_motion() && now.saturating_duration_since(began) < Duration::from_millis(FLIGHT_MS))
	}

	/// True when `id` is drawn in a space fading out on the way back, which takes no clicks.
	pub(super) fn fading_out(&self, id: &str) -> bool {
		self.spaces == Spaces::Narrowing && self.home_of(id) != self.scope
	}

	/// How much of the other spaces shows: they fade in on the way out to all spaces and out on
	/// the way back.
	pub(crate) fn others_shown(&self, now: Instant, window: &mut Window, cx: &App) -> f32 {
		let Some((began, show)) = self.fade else { return 1. };
		let t = if cx.reduce_motion() { 1. } else { (now.saturating_duration_since(began).as_secs_f32() * 1000. / FLIGHT_MS as f32).min(1.) };
		if t < 1. {
			window.request_animation_frame();
		}
		let eased = ease_out_cubic(t);
		if show { eased } else { 1. - eased }
	}
}
