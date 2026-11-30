//! The page magnifier's camera math, mirroring `magnifier-model.ts` and `lib/camera.ts`.
//!
//! A trackpad pinch or `mod+scroll` over the page zooms about the point under the pointer while
//! keeping the shown part inside the page's room. State is transient per visit and resets when
//! leaving a page or clicking the reset indicator. GPUI cannot scale arbitrary element subtrees, so
//! the frame tracks camera state and the reset indicator for zoomable canvas surfaces without
//! blocking plain page scrolling.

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
}
