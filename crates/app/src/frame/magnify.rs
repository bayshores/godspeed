//! The page magnifier's camera: a pinch or `mod+scroll` over the page area zooms about the
//! pointer, a plain scroll while magnified pans, the mini-map centers the shown part, and the bar's
//! size word puts it back to 100%. The camera math is in `crate::magnifier`.

use gpui_kit::{Context, PinchEvent, Pixels, Point, ScrollEvent, px};

use super::Frame;
#[cfg(all(test, target_os = "macos"))]
use crate::magnifier::Camera;
use crate::magnifier::{self, Room};

impl Frame {
	/// The page area's room, from its bounds in the last frame.
	fn page_room(&self) -> Room {
		let size = self.page_bounds.get().size;
		Room { w: f32::from(size.width), h: f32::from(size.height) }
	}

	/// `at`, a window point, as a point of the page's room.
	fn in_page_room(&self, at: Point<Pixels>) -> (f32, f32) {
		let origin = self.page_bounds.get().origin;
		(f32::from(at.x - origin.x), f32::from(at.y - origin.y))
	}

	fn set_camera(&mut self, next: magnifier::Camera, cx: &mut Context<Self>) -> bool {
		if next == self.magnifier {
			return false;
		}
		self.magnifier = next;
		cx.notify();
		true
	}

	/// Zooms the page magnifier about the fingers on a trackpad pinch over the page area.
	pub(crate) fn pinch_page(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
		let next = magnifier::pinch_at(self.magnifier, (1. + event.delta).max(0.01), self.in_page_room(event.position), self.page_room());
		self.set_camera(next, cx);
	}

	/// Zooms on `mod+scroll` over the page area. A plain scroll is the page's, or pans while
	/// magnified (`magnifier::Magnified`).
	pub(crate) fn scroll_page(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
		if !event.modifiers.secondary(cx) {
			return;
		}
		let delta = event.delta.pixel_delta(px(20.));
		let by = magnifier::scroll_zoom_factor(f32::from(delta.y));
		let next = magnifier::pinch_at(self.magnifier, by, self.in_page_room(event.position), self.page_room());
		self.set_camera(next, cx);
		cx.stop_propagation();
	}

	/// Moves the shown part by a scroll of `delta`; false at the room's edge, where the scroll is
	/// the page's own.
	pub(crate) fn pan_page(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) -> bool {
		match magnifier::pan_by(self.magnifier, f32::from(delta.x), f32::from(delta.y), self.page_room()) {
			Some(next) => self.set_camera(next, cx),
			None => false,
		}
	}

	/// Moves the shown part's middle to the shares `fx`, `fy` of the page, from the mini-map.
	pub(crate) fn center_page(&mut self, fx: f32, fy: f32, cx: &mut Context<Self>) {
		let next = magnifier::center_on(self.magnifier, fx, fy, self.page_room());
		self.set_camera(next, cx);
	}

	/// Resets the page magnifier back to 100%.
	pub(crate) fn reset_magnifier(&mut self, cx: &mut Context<Self>) {
		self.set_camera(magnifier::UNMAGNIFIED, cx);
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn magnifier(&self) -> Camera {
		self.magnifier
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_magnifier(&mut self, cam: Camera, cx: &mut Context<Self>) {
		self.set_camera(cam, cx);
	}
}
