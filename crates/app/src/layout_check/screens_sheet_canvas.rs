//! Headless checks of the cheat sheet canvas: it opens fitted to the newest version, a drag and a
//! scroll pan, Ctrl and a scroll or a pinch zoom about the pointer, the keys step and reset the
//! zoom, Fit shows every version, a version the chat asks for is shown, and pointing turns a box
//! dragged on a page into the part sent with the next message.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, Modifiers, PlatformInput, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px};

use super::screens_cheat_sheet::{open_studio, sample_pages_png, studio_fixture};
use super::screens_magnified::{down, scroll, send, to, up};
use super::screens_state::pinch_event;
use super::{click_and_settle, settle};
use crate::derive::sheet_canvas::{Rect, artboards, bounds, fit_camera};
use crate::kit::cheat_sheet::PAGE;
use crate::kit::ctl;
use crate::magnifier::Camera;

fn near(a: f32, b: f32) -> bool {
	(a - b).abs() < 1e-2
}

/// The world point under `at`, a point of the canvas.
fn under(cam: Camera, at: (f32, f32)) -> (f32, f32) {
	((at.0 - cam.x) / cam.zoom, (at.1 - cam.y) / cam.zoom)
}

fn send_and_settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle, events: impl IntoIterator<Item = PlatformInput>) {
	send(cx, window, events);
	settle(cx, window);
}

fn control_scroll(at: Point<Pixels>, dy: f32) -> PlatformInput {
	let modifiers = Modifiers { control: true, ..Modifiers::none() };
	PlatformInput::Scroll(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), modifiers, touch_phase: TouchPhase::Moved, source: ScrollSource::Pointer })
}

#[test]
fn the_sheet_canvas_pans_zooms_fits_shows_a_version_and_points() {
	let (mut cx, window, frame) = open_studio(1500., studio_fixture(), sample_pages_png(), None);
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	let cam = |cx: &mut HeadlessAppContext| cx.update(|cx| sheet.read(cx).canvas_camera());
	let plane: Bounds<Pixels> = cx.update_window(window, |_, window, _| window.find(crate::kit::reg("pan:cheat-sheet:plane")).bounds()).unwrap();
	let (w, h) = (f32::from(plane.size.width), f32::from(plane.size.height));
	let view = studio_fixture();
	let versions: Vec<(usize, &[_])> = view.versions.iter().map(|v| (v.n, v.pages.as_slice())).collect();
	let groups = artboards(&versions, false);
	let free = Rect { x: 0., y: 0., w, h: h - 58. };

	// It opens on the newest version, which lies on the left.
	let start = cam(&mut cx);
	assert_eq!(groups[0].n, 2);
	assert_eq!(start, fit_camera(groups[0].frame, free), "the canvas did not open fitted to the newest version");
	assert!(start.zoom <= 1., "the fit went past 100%");

	// A drag pans by as much as the pointer moved.
	let at = plane.origin + point(px(w * 0.5), px(h * 0.4));
	let local = (w * 0.5, h * 0.4);
	let end = at + point(px(60.), px(40.));
	send_and_settle(&mut cx, window, [down(at), to(at + point(px(30.), px(20.)), true), to(end, true), up(end)]);
	let dragged = cam(&mut cx);
	assert!(near(dragged.x, start.x + 60.) && near(dragged.y, start.y + 40.) && dragged.zoom == start.zoom, "a drag of 60, 40 moved the canvas to {dragged:?} from {start:?}");

	// A plain scroll pans; Ctrl and a scroll, or a pinch, zoom about the pointer.
	send_and_settle(&mut cx, window, [scroll(at, -100.)]);
	let scrolled = cam(&mut cx);
	assert!(near(scrolled.y, dragged.y - 100.) && scrolled.zoom == dragged.zoom, "a scroll did not pan: {scrolled:?}");
	send_and_settle(&mut cx, window, [control_scroll(at, 150.)]);
	let zoomed = cam(&mut cx);
	assert!(zoomed.zoom > scrolled.zoom * 1.5, "Ctrl and a scroll up did not zoom in: {zoomed:?}");
	let (before, after) = (under(scrolled, local), under(zoomed, local));
	assert!(near(before.0, after.0) && near(before.1, after.1), "the point under the pointer moved from {before:?} to {after:?}");
	send_and_settle(&mut cx, window, [pinch_event(at, -0.5, TouchPhase::Moved)]);
	let pinched = cam(&mut cx);
	assert!(near(pinched.zoom, zoomed.zoom * 0.5), "a pinch of -0.5 zoomed to {} from {}", pinched.zoom, zoomed.zoom);
	let (before, after) = (under(zoomed, local), under(pinched, local));
	assert!(near(before.0, after.0) && near(before.1, after.1), "the point under the fingers moved");

	// The keys: 100%, a step in, and Fit, which shows every version.
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-reset"));
	assert_eq!(cam(&mut cx).zoom, 1.);
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-in"));
	assert_eq!(cam(&mut cx).zoom, 1.25);
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-fit"));
	let all = bounds(groups.iter().map(|g| g.frame)).unwrap();
	assert_eq!(cam(&mut cx), fit_camera(all, free), "Fit did not show every version");

	// A version the chat asks for is shown fitted.
	cx.update(|cx| sheet.update(cx, |page, cx| page.show_version(1, cx)));
	settle(&mut cx, window);
	assert_eq!(cam(&mut cx), fit_camera(groups[1].frame, free), "asking for version 1 did not show it");

	// Pointing: a box dragged on the front of version 1 is the part sent next.
	click_and_settle(&mut cx, window, ctl(PAGE, "point"));
	let shown = cam(&mut cx);
	let front = groups[1].pages[0].at;
	let on_front = |sx: f32, sy: f32| plane.origin + point(px(shown.x + (front.x + front.w * sx) * shown.zoom), px(shown.y + (front.y + front.h * sy) * shown.zoom));
	send_and_settle(&mut cx, window, [down(on_front(0.2, 0.1)), to(on_front(0.5, 0.3), true), to(on_front(0.7, 0.5), true), up(on_front(0.7, 0.5))]);
	let pointed = cx.update(|cx| sheet.read(cx).pointed.as_ref().map(|p| p.region)).expect("the box drawn was not pointed at");
	assert_eq!((pointed.n, pointed.page), (1, 1));
	assert!(near(pointed.x, 0.2) && near(pointed.y, 0.1) && near(pointed.w, 0.5) && near(pointed.h, 0.4), "the part pointed at is {pointed:?}");
	assert!(cx.update(|cx| !sheet.read(cx).pointing), "pointing did not end once the part was taken");
	let picture = crate::headless::picture(&mut cx, window, "sheet-canvas-pointed-1500");
	assert!(crate::headless::ink_in(&picture, plane) > 5000, "the canvas drew too little");

	// A box started off every page says so.
	click_and_settle(&mut cx, window, ctl(PAGE, "point"));
	let off = plane.origin + point(px(shown.x + (front.x + front.w + 20.) * shown.zoom), px(shown.y + 10.));
	send_and_settle(&mut cx, window, [down(off), up(off)]);
	assert_eq!(cx.update(|cx| sheet.read(cx).point_error.clone()).as_deref(), Some("Start the box on a page."));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| !sheet.read(cx).pointing), "Esc did not end pointing");
}
