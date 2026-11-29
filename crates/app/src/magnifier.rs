//! The page magnifier's camera math, mirroring `magnifier-model.ts` and `lib/camera.ts`.
//!
//! A trackpad pinch or `mod+scroll` over the page zooms about the point under the pointer while
//! keeping the shown part inside the page's room, and plain scrolling while magnified pans until
//! reaching an edge. State is transient per visit and resets when leaving a page or clicking the
//! reset indicator.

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

/// The shown portion of the room, expressed as fractions from `0.0` to `1.0`.
#[cfg_attr(not(test), expect(dead_code, reason = "mini-map surfaces read this once zoomable pages land"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShownPart {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

pub(crate) const UNMAGNIFIED: Camera = Camera { x: 0., y: 0., zoom: 1. };
pub(crate) const MOST: f32 = 4.;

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

/// Pans by `(dx, dy)`; returns `None` when already at the room's edge so scrolling falls through.
pub(crate) fn pan_by(cam: Camera, dx: f32, dy: f32, room: Room) -> Option<Camera> {
	let next = keep_in_room(Camera { x: cam.x - dx, y: cam.y - dy, zoom: cam.zoom }, room);
	if next.x == cam.x && next.y == cam.y { None } else { Some(next) }
}

/// The shown part of the room, as fractions from `0.0` to `1.0`.
#[cfg_attr(not(test), expect(dead_code, reason = "mini-map surfaces read this once zoomable pages land"))]
pub(crate) fn shown_part(cam: Camera, room: Room) -> ShownPart {
	if room.w <= 0. || room.h <= 0. || cam.zoom <= 0. {
		return ShownPart { x: 0., y: 0., w: 1., h: 1. };
	}
	ShownPart {
		x: -cam.x / (room.w * cam.zoom),
		y: -cam.y / (room.h * cam.zoom),
		w: 1. / cam.zoom,
		h: 1. / cam.zoom,
	}
}

/// Moves the shown part so its middle sits at `(fx, fy)`, fractions of `room`.
#[cfg_attr(not(test), expect(dead_code, reason = "mini-map surfaces call this once zoomable pages land"))]
pub(crate) fn center_on(cam: Camera, fx: f32, fy: f32, room: Room) -> Camera {
	keep_in_room(Camera { x: room.w / 2. - fx * room.w * cam.zoom, y: room.h / 2. - fy * room.h * cam.zoom, zoom: cam.zoom }, room)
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
	}

	#[test]
	fn pan_stops_at_room_edges_and_returns_none() {
		let room = Room { w: 400., h: 300. };
		let zoomed = pinch_at(UNMAGNIFIED, 2., (200., 150.), room);
		assert!(near(zoomed.x, -200.) && near(zoomed.y, -150.));

		// Panning all the way to the top-left corner stops at (0, 0).
		let corner = pan_by(zoomed, -500., -500., room).expect("can pan toward top-left");
		assert_eq!((corner.x, corner.y), (0., 0.));
		assert_eq!(pan_by(corner, -10., 0., room), None, "past left edge returns None");
		assert_eq!(pan_by(corner, 0., -10., room), None, "past top edge returns None");

		// Panning all the way to the bottom-right corner stops at (-400, -300).
		let far = pan_by(corner, 900., 900., room).expect("can pan toward bottom-right");
		assert_eq!((far.x, far.y), (-400., -300.));
		assert_eq!(pan_by(far, 10., 0., room), None, "past right edge returns None");
		assert_eq!(pan_by(far, 0., 10., room), None, "past bottom edge returns None");
	}

	#[test]
	fn shown_part_and_center_on_match_magnifier_model() {
		let room = Room { w: 400., h: 200. };
		let cam = pinch_at(UNMAGNIFIED, 2., (200., 100.), room);
		let part = shown_part(cam, room);
		assert!(near(part.x, 0.25) && near(part.y, 0.25) && near(part.w, 0.5) && near(part.h, 0.5), "got {part:?}");

		let left = center_on(cam, 0., 0., room);
		assert_eq!((left.x, left.y), (0., 0.));
		let mid = center_on(cam, 0.75, 0.5, room);
		let mid_part = shown_part(mid, room);
		assert!(near(mid_part.x, 0.5) && near(mid_part.y, 0.25), "got {mid_part:?}");
		assert_eq!(zoom_label(1.0), "100%");
		assert_eq!(zoom_label(1.5625), "156%");
	}
}
