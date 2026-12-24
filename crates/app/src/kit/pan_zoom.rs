//! Pan and zoom over a picture, for the enlarged diagram, the figure and
//! the plan: fully zoomed out is the fit, a drag pans above it, and a wheel or pinch zooms about the
//! pointer up to the magnifier's most. The camera and its zoom about a point are the page
//! magnifier's. `Through` draws a child through a camera, for these views and the page magnifier,
//! and `FitView` is the fitted view with its bar.

mod fit_view;
mod through;

pub(crate) use fit_view::{FitPicture, FitView, fit_view, fit_view_with_overlay};
#[cfg(all(test, target_os = "macos"))]
pub(crate) use fit_view::view_id;
pub(crate) use through::Through;

use crate::magnifier::{Camera, MOST, Room, zoom_at};

/// Room left around a fitted picture.
const FIT_PAD: f32 = 16.;
/// The fit never zooms a small picture in past this.
const FIT_MOST: f32 = 1.5;
/// Below this a zoom only guards a view too small to fit anything.
const FIT_LEAST: f32 = 0.02;
/// How far one key press zooms.
pub(crate) const STEP: f32 = 1.25;
/// How far one arrow press pans when zoomed above fit.
pub(crate) const PAN_STEP: f32 = 48.;
/// How far the pointer moves in a press, in points, before the press is a drag and not a click.
pub(crate) const DRAG_THRESHOLD: f32 = 4.;

/// The zoom that fits `picture` in `view`, never past `FIT_MOST`.
pub(crate) fn fit_zoom(picture: Room, view: Room) -> f32 {
	if view.w <= 0. || view.h <= 0. || picture.w <= 0. {
		return 1.;
	}
	((view.w - FIT_PAD) / picture.w).min((view.h - FIT_PAD) / picture.h.max(1.)).clamp(FIT_LEAST, FIT_MOST)
}

/// `picture` at `zoom`, centered in `view`.
pub(crate) fn fitted(picture: Room, view: Room, zoom: f32) -> Camera {
	Camera { zoom, x: (view.w - picture.w * zoom) / 2., y: (view.h - picture.h * zoom) / 2. }
}

/// Zooms by `by` about `at`, a point of the view, between the fit `floor` and `MOST`. At the floor
/// the picture is fitted and centered again, since there is nothing to move there.
pub(crate) fn zoomed(cam: Camera, by: f32, floor: f32, at: (f32, f32), picture: Room, view: Room) -> Camera {
	let zoom = (cam.zoom * by).clamp(floor, MOST.max(floor));
	if zoom == cam.zoom {
		return cam;
	}
	if zoom <= floor {
		return fitted(picture, view, floor);
	}
	zoom_at(cam, zoom, at)
}

/// The zoom factor of a wheel's vertical move, in points as gpui gives it: up is positive (the
/// browser's `deltaY` the other way round) and zooms in.
pub(crate) fn wheel_factor(dy: f32) -> f32 {
	(dy * 0.0015).exp()
}

/// Whether `zoom` is at the fit `floor`, where a drag has nothing to move.
pub(crate) fn at_floor(zoom: f32, floor: f32) -> bool {
	zoom <= floor + 1e-6
}

#[cfg(test)]
mod tests {
	use super::*;

	const PICTURE: Room = Room { w: 400., h: 200. };
	const VIEW: Room = Room { w: 816., h: 616. };

	#[test]
	fn the_fit_fills_the_binding_axis_with_its_pad_and_never_blows_a_small_picture_up() {
		assert_eq!(fit_zoom(PICTURE, VIEW), 1.5, "a small picture stops at 1.5x");
		let wide = Room { w: 1600., h: 200. };
		assert_eq!(fit_zoom(wide, VIEW), 0.5, "the width binds: (816 - 16) / 1600");
		assert_eq!(fit_zoom(PICTURE, Room { w: 0., h: 300. }), 1., "an unmeasured view zooms nothing");
		assert_eq!(fitted(wide, VIEW, 0.5), Camera { zoom: 0.5, x: 8., y: 258. }, "centered both ways");
	}

	#[test]
	fn a_zoom_keeps_the_point_under_the_pointer_and_stops_at_the_floor_and_the_most() {
		let floor = fit_zoom(Room { w: 1600., h: 200. }, VIEW);
		let picture = Room { w: 1600., h: 200. };
		let start = fitted(picture, VIEW, floor);
		let at = (300., 250.);
		let cam = zoomed(start, 2., floor, at, picture, VIEW);
		assert_eq!(cam.zoom, 1.);
		let before = ((at.0 - start.x) / start.zoom, (at.1 - start.y) / start.zoom);
		let after = ((at.0 - cam.x) / cam.zoom, (at.1 - cam.y) / cam.zoom);
		assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3, "the point under the pointer moved from {before:?} to {after:?}");
		assert_eq!(zoomed(cam, 100., floor, at, picture, VIEW).zoom, MOST);
		assert_eq!(zoomed(cam, 0.01, floor, at, picture, VIEW), start, "back at the floor it is fitted again");
		assert_eq!(zoomed(start, 0.5, floor, at, picture, VIEW), start, "nothing is under the floor");
		assert!(at_floor(start.zoom, floor) && !at_floor(cam.zoom, floor));
	}

	#[test]
	fn a_wheel_down_zooms_out_and_up_zooms_in() {
		assert!(wheel_factor(-100.) < 1. && wheel_factor(100.) > 1.);
		assert_eq!(wheel_factor(0.), 1.);
	}
}
