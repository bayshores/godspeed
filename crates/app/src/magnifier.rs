//! The page magnifier's camera math, mirroring `magnifier-model.ts` and `lib/camera.ts`.
//!
//! A trackpad pinch or `mod+scroll` over the page zooms about the point under the pointer while
//! keeping the shown part inside the page's room; while magnified a plain scroll moves the shown
//! part. State is transient per visit and resets when leaving a page or clicking the bar's size
//! word. `kit::pan_zoom::Through::page` draws the page through the camera, and `mini_map` shows the
//! shown part.

mod mini_map;

use gpui_kit::{PaintTransform, Pixels, Point, Size, point, px};

pub(crate) use mini_map::mini_map;

/// A view that pans and zooms: a room point `p` draws at `p * zoom + (x, y)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) zoom: f32,
}

/// The page area's dimensions in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
	pub(crate) w: f32,
	pub(crate) h: f32,
}

impl Room {
	/// The room a box of `size` gives.
	pub(crate) fn of(size: Size<Pixels>) -> Self {
		Self { w: f32::from(size.width), h: f32::from(size.height) }
	}
}

pub(crate) const UNMAGNIFIED: Camera = Camera { x: 0., y: 0., zoom: 1. };
pub(crate) const MOST: f32 = 4.;

/// The part of the room shown, as shares of the room from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Part {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

/// Zooms to `zoom`, keeping the point under the screen point `at` still.
pub(crate) fn zoom_at(cam: Camera, zoom: f32, at: (f32, f32)) -> Camera {
	let k = zoom / cam.zoom;
	Camera { zoom, x: at.0 - (at.0 - cam.x) * k, y: at.1 - (at.1 - cam.y) * k }
}

/// Keeps `cam` inside `room`; at 100% or less nothing is magnified.
pub(crate) fn keep_in_room(cam: Camera, room: Room) -> Camera {
	if !cam.zoom.is_finite() || cam.zoom <= 1. || room.w <= 0. || room.h <= 0. {
		return UNMAGNIFIED;
	}
	let zoom = cam.zoom.min(MOST);
	Camera {
		zoom,
		x: cam.x.clamp(room.w - room.w * zoom, 0.),
		y: cam.y.clamp(room.h - room.h * zoom, 0.),
	}
}

/// A pinch by factor `by` at `at`, a point in `room`'s coordinates: what is under `at` stays there.
pub(crate) fn pinch_at(cam: Camera, by: f32, at: (f32, f32), room: Room) -> Camera {
	if !by.is_finite() || by <= 0. {
		return keep_in_room(cam, room);
	}
	keep_in_room(zoom_at(cam, (cam.zoom * by).clamp(1., MOST), at), room)
}

/// A scroll by `dx`, `dy` moves the shown part; `None` at the room's edge in that direction, where
/// the scroll is the page's own. gpui's delta is how far the content moves (a browser's runs the
/// other way), so the room moves with it, as a scrolled page does.
pub(crate) fn pan_by(cam: Camera, dx: f32, dy: f32, room: Room) -> Option<Camera> {
	let next = keep_in_room(Camera { x: cam.x + dx, y: cam.y + dy, ..cam }, room);
	(next.x != cam.x || next.y != cam.y).then_some(next)
}

/// The shown part of `room`.
pub(crate) fn shown_part(cam: Camera, room: Room) -> Part {
	Part { x: -cam.x / (room.w * cam.zoom), y: -cam.y / (room.h * cam.zoom), w: 1. / cam.zoom, h: 1. / cam.zoom }
}

/// The shown part moved so its middle is at the shares `fx`, `fy` of the room.
pub(crate) fn center_on(cam: Camera, fx: f32, fy: f32, room: Room) -> Camera {
	keep_in_room(Camera { x: room.w / 2. - fx * room.w * cam.zoom, y: room.h / 2. - fy * room.h * cam.zoom, ..cam }, room)
}

/// How the page at `origin`, in window points, draws through `cam`: a room point `p` draws at
/// `p * zoom + (x, y)` from the room's corner.
pub(crate) fn transform(cam: Camera, origin: Point<Pixels>) -> PaintTransform {
	let offset = |at: Pixels, by: f32| at * (1. - cam.zoom) + px(by);
	PaintTransform { scale: cam.zoom, offset: point(offset(origin.x, cam.x), offset(origin.y, cam.y)) }
}

/// Formats `zoom` as a rounded percentage like `"100%"` or `"150%"`.
pub(crate) fn zoom_label(zoom: f32) -> String {
	format!("{}%", (zoom * 100.).round() as i32)
}

/// Zoom factor for one vertical scroll delta in pixels during `mod+scroll`.
pub(crate) fn scroll_zoom_factor(delta_y_px: f32) -> f32 {
	(delta_y_px / 300.).exp()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn near(a: f32, b: f32) -> bool {
		(a - b).abs() < 1e-3
	}

	#[test]
	fn pinch_keeps_point_under_fingers_still_and_clamps_zoom() {
		let room = Room { w: 800., h: 600. };
		let at = (300., 200.);
		let cam = pinch_at(UNMAGNIFIED, 1.25, at, room);
		let cam = pinch_at(cam, 1.25, at, room);
		assert!(near(cam.zoom, 1.5625), "two 1.25 steps zoom to 1.5625, got {}", cam.zoom);
		let under = ((at.0 - cam.x) / cam.zoom, (at.1 - cam.y) / cam.zoom);
		assert!(near(under.0, at.0) && near(under.1, at.1), "point under fingers drifted to {under:?}");

		let max = pinch_at(cam, 10., at, room);
		assert_eq!(max.zoom, MOST);
		let back = pinch_at(max, 0.05, at, room);
		assert_eq!(back, UNMAGNIFIED);
		assert_eq!(zoom_label(1.0), "100%");
		assert_eq!(zoom_label(1.5625), "156%");
	}

	#[test]
	fn a_scroll_pans_until_the_rooms_edge_and_the_map_centers_the_part() {
		let room = Room { w: 800., h: 600. };
		let cam = Camera { x: -400., y: -300., zoom: 2. };
		assert_eq!(pan_by(cam, -100., 50., room), Some(Camera { x: -500., y: -250., zoom: 2. }));
		let at_edge = Camera { x: -800., y: 0., zoom: 2. };
		assert_eq!(pan_by(at_edge, -30., 30., room), None, "a scroll past both edges is the page's");
		assert_eq!(pan_by(UNMAGNIFIED, 0., 40., room), None);

		assert_eq!(shown_part(cam, room), Part { x: 0.25, y: 0.25, w: 0.5, h: 0.5 });
		assert_eq!(center_on(UNMAGNIFIED, 0.9, 0.9, room), UNMAGNIFIED);
		let centered = center_on(cam, 0.5, 0.5, room);
		assert_eq!(shown_part(centered, room), Part { x: 0.25, y: 0.25, w: 0.5, h: 0.5 });
		let corner = center_on(cam, 1., 1., room);
		assert_eq!(shown_part(corner, room), Part { x: 0.5, y: 0.5, w: 0.5, h: 0.5 }, "the part stays in the room");
	}

	#[test]
	fn the_transform_draws_a_room_point_through_the_camera() {
		let origin = point(px(100.), px(40.));
		let cam = Camera { x: -30., y: -10., zoom: 2. };
		let t = transform(cam, origin);
		let room_point = (15., 25.);
		let drawn = t.apply(point(origin.x + px(room_point.0), origin.y + px(room_point.1)));
		assert_eq!(drawn, point(origin.x + px(room_point.0 * 2. - 30.), origin.y + px(room_point.1 * 2. - 10.)));
		assert!(transform(UNMAGNIFIED, origin).is_identity());
	}
}
