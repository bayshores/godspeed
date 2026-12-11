//! The cheat sheet canvas's math: each version's pages as artboards on
//! a plane, newest on the left, and the camera that pans and zooms over them. World units are
//! points at 100% (a PDF point is 4/3 of one); the screen shows a world point p at
//! p × zoom + (x, y), the page magnifier's camera.

use super::P;
use super::cheat_sheet::SheetPageSize;
use crate::magnifier::{Camera, zoom_at};

/// Points per PDF point.
pub(crate) const PX_PER_PT: f32 = 96. / 72.;
/// Between pages of one version, and between versions.
const PAGE_GAP: f32 = 48.;
const GROUP_GAP: f32 = 200.;
pub(crate) const MIN_ZOOM: f32 = 0.1;
pub(crate) const MAX_ZOOM: f32 = 8.;
/// The steps the zoom keys move between.
const STEPS: [f32; 14] = [0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1., 1.25, 1.5, 2., 3., 4., 6., 8.];
/// A canvas narrower than this has no room for a version's pages side by side.
const STACK_BELOW: f32 = 640.;
/// The smallest box worth pointing at, in points at 100%.
const MIN_POINT: f32 = 8.;

/// A box, in points from the top left of the plane or page it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

/// One page on the plane: its version's number and its place in the version (from 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Artboard {
	pub(crate) n: usize,
	pub(crate) page: usize,
	pub(crate) at: Rect,
}

/// One version's pages and the box around them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ArtboardGroup {
	pub(crate) n: usize,
	pub(crate) frame: Rect,
	pub(crate) pages: Vec<Artboard>,
}

/// Whether a canvas `view_w` wide puts a version's pages one under another. Before it is measured
/// (width 0) it does not.
pub(crate) fn stacks_pages(view_w: f32) -> bool {
	view_w > 0. && view_w < STACK_BELOW
}

/// Newest version first, left to right; each version's pages side by side with their tops lined up,
/// or one under another when `stacked`. `versions` is oldest first, as the record keeps them.
pub(crate) fn artboards(versions: &[(usize, &[SheetPageSize])], stacked: bool) -> Vec<ArtboardGroup> {
	let mut x = 0.;
	versions
		.iter()
		.rev()
		.filter(|(_, pages)| !pages.is_empty())
		.map(|&(n, pages)| {
			let mut y = 0.;
			let boards: Vec<Artboard> = pages
				.iter()
				.enumerate()
				.map(|(page, size)| {
					let at = Rect { x, y, w: size.width_pt * PX_PER_PT, h: size.height_pt * PX_PER_PT };
					if stacked { y += at.h + PAGE_GAP } else { x += at.w + PAGE_GAP }
					Artboard { n, page, at }
				})
				.collect();
			let frame = bounds(boards.iter().map(|b| b.at)).unwrap_or_default();
			x = frame.x + frame.w + GROUP_GAP;
			ArtboardGroup { n, frame, pages: boards }
		})
		.collect()
}

/// The rectangle around several, or none for none.
pub(crate) fn bounds(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
	rects.into_iter().reduce(|a, b| {
		let (x, y) = (a.x.min(b.x), a.y.min(b.y));
		Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
	})
}

fn clamp_zoom(zoom: f32) -> f32 {
	zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The camera that fills the view's width with `frame`, its top in view, for a narrow canvas.
pub(crate) fn fit_width_camera(frame: Rect, view: Rect) -> Camera {
	let pad = 16.;
	let zoom = clamp_zoom((view.w - 2. * pad) / frame.w);
	Camera { zoom, x: view.x + (view.w - frame.w * zoom) / 2. - frame.x * zoom, y: view.y + pad - frame.y * zoom }
}

/// The camera that shows `frame` whole and centered in the part of the view the toolbar leaves
/// free, never past 100%.
pub(crate) fn fit_camera(frame: Rect, view: Rect) -> Camera {
	let pad = 64.;
	let zoom = clamp_zoom(1_f32.min((view.w - 2. * pad) / frame.w).min((view.h - 2. * pad) / frame.h));
	Camera { zoom, x: view.x + (view.w - frame.w * zoom) / 2. - frame.x * zoom, y: view.y + (view.h - frame.h * zoom) / 2. - frame.y * zoom }
}

/// The world point under a point of the view.
pub(crate) fn to_world(cam: Camera, p: P) -> P {
	((p.0 - cam.x) / cam.zoom, (p.1 - cam.y) / cam.zoom)
}

/// Where a world rectangle is in the view.
pub(crate) fn on_screen(cam: Camera, r: Rect) -> Rect {
	Rect { x: r.x * cam.zoom + cam.x, y: r.y * cam.zoom + cam.y, w: r.w * cam.zoom, h: r.h * cam.zoom }
}

/// The page a world point is on.
pub(crate) fn page_at(groups: &[ArtboardGroup], p: P) -> Option<Artboard> {
	groups.iter().flat_map(|g| &g.pages).find(|b| p.0 >= b.at.x && p.0 <= b.at.x + b.at.w && p.1 >= b.at.y && p.1 <= b.at.y + b.at.h).copied()
}

/// The box dragged between two world points on `page`, as shares of the page cut to its edges, or
/// none when it is too small to mean anything.
pub(crate) fn page_region(a: P, b: P, page: Rect) -> Option<Rect> {
	let (left, top) = (page.x.max(a.0.min(b.0)), page.y.max(a.1.min(b.1)));
	let (right, bottom) = ((page.x + page.w).min(a.0.max(b.0)), (page.y + page.h).min(a.1.max(b.1)));
	(right - left >= MIN_POINT && bottom - top >= MIN_POINT).then(|| Rect { x: (left - page.x) / page.w, y: (top - page.y) / page.h, w: (right - left) / page.w, h: (bottom - top) / page.h })
}

/// The next step in (`dir > 0`) or out from `zoom`.
pub(crate) fn zoom_step(zoom: f32, dir: i8) -> f32 {
	let eps = 0.001;
	if dir > 0 { STEPS.into_iter().find(|&s| s > zoom + eps).unwrap_or(MAX_ZOOM) } else { STEPS.into_iter().rev().find(|&s| s < zoom - eps).unwrap_or(MIN_ZOOM) }
}

/// A scroll by `dx`, `dy` as gpui gives it (up and left positive): with Ctrl or ⌘ it zooms toward
/// `at`, else it pans.
pub(crate) fn wheel_camera(cam: Camera, (dx, dy): P, zooms: bool, at: P) -> Camera {
	if zooms {
		return zoom_at(cam, clamp_zoom(cam.zoom * (dy / 300.).exp()), at);
	}
	Camera { x: cam.x + dx, y: cam.y + dy, ..cam }
}

/// A pinch by the factor `by` about `at`.
pub(crate) fn pinch_camera(cam: Camera, by: f32, at: P) -> Camera {
	zoom_at(cam, clamp_zoom(cam.zoom * by), at)
}

/// The dot grid's spacing at `zoom`: 16 points at 100%, never closer than 12 on screen.
pub(crate) fn dot_step(zoom: f32) -> f32 {
	let mut step = 16. * zoom;
	while step < 12. {
		step *= 2.;
	}
	step
}

#[cfg(test)]
mod tests {
	use super::*;

	const LETTER: SheetPageSize = SheetPageSize { width_pt: 612., height_pt: 792. };

	#[test]
	fn versions_lie_newest_first_with_their_pages_side_by_side_or_stacked() {
		let two = [LETTER, LETTER];
		let groups = artboards(&[(1, &two[..1]), (2, &two)], false);
		assert_eq!(groups.iter().map(|g| g.n).collect::<Vec<_>>(), [2, 1], "the newest is on the left");
		assert_eq!(groups[0].pages[1].at, Rect { x: 816. + 48., y: 0., w: 816., h: 1056. });
		assert_eq!(groups[1].frame.x, 816. * 2. + 48. + 200.);
		let stacked = artboards(&[(2, &two)], true);
		assert_eq!(stacked[0].pages[1].at, Rect { x: 0., y: 1056. + 48., w: 816., h: 1056. });
		assert!(stacks_pages(600.) && !stacks_pages(0.) && !stacks_pages(900.));
	}

	#[test]
	fn the_fit_shows_the_whole_box_centered_and_never_past_100_percent() {
		let frame = Rect { x: 0., y: 0., w: 816., h: 1056. };
		let view = Rect { x: 0., y: 0., w: 1000., h: 600. };
		let cam = fit_camera(frame, view);
		assert!((cam.zoom - (600. - 128.) / 1056.).abs() < 1e-5, "the height binds");
		assert!((cam.x - (1000. - 816. * cam.zoom) / 2.).abs() < 1e-3 && (cam.y - 64.).abs() < 1e-3);
		assert_eq!(fit_camera(Rect { w: 100., h: 100., ..frame }, view).zoom, 1., "a small box stays at 100%");
		let narrow = fit_width_camera(frame, Rect { x: 0., y: 24., w: 400., h: 600. });
		assert!((narrow.zoom - 368. / 816.).abs() < 1e-5 && (narrow.y - 40.).abs() < 1e-3);
	}

	#[test]
	fn pointing_finds_the_page_and_cuts_the_box_to_it() {
		let groups = artboards(&[(3, &[LETTER, LETTER][..])], false);
		let back = page_at(&groups, (816. + 60., 10.)).expect("on the back");
		assert_eq!((back.n, back.page), (3, 1));
		assert_eq!(page_at(&groups, (830., 10.)), None, "the gap between pages is no page");
		let part = page_region((816. + 48. - 20., 105.6), (816. + 48. + 408., 528.), back.at).expect("a real box");
		assert!((part.x - 0.).abs() < 1e-5 && (part.y - 0.1).abs() < 1e-5 && (part.w - 0.5).abs() < 1e-5 && (part.h - 0.4).abs() < 1e-5, "{part:?}");
		assert_eq!(page_region((10., 10.), (14., 300.), back.at), None, "a sliver means nothing");
	}

	#[test]
	fn keys_step_the_zoom_a_wheel_pans_and_a_modified_wheel_or_pinch_zooms_about_the_pointer() {
		assert_eq!(zoom_step(1., 1), 1.25);
		assert_eq!(zoom_step(1., -1), 0.75);
		assert_eq!(zoom_step(8., 1), MAX_ZOOM);
		assert_eq!(zoom_step(0.1, -1), MIN_ZOOM);
		let cam = Camera { x: 10., y: 20., zoom: 1. };
		assert_eq!(wheel_camera(cam, (5., -30.), false, (0., 0.)), Camera { x: 15., y: -10., zoom: 1. });
		let at = (200., 100.);
		let zoomed = wheel_camera(cam, (0., 300.), true, at);
		assert!(zoomed.zoom > 2.7 && to_world(zoomed, at).0 - to_world(cam, at).0 < 1e-3, "{zoomed:?}");
		assert_eq!(pinch_camera(cam, 100., at).zoom, MAX_ZOOM);
		assert_eq!(dot_step(1.), 16.);
		assert_eq!(dot_step(0.25), 16., "4 on screen doubles to 8, then 16");
	}
}
