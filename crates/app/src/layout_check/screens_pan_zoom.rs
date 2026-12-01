//! Headless checks of the fitted pan and zoom views: the enlarged diagram opens fitted and
//! centered, a wheel and a pinch zoom about the pointer, a drag pans, the bar's keys step the zoom,
//! and Fit puts the fit back. The figure opens fitted the same way.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, Pixels, Point, TouchPhase, point, px};

use super::screens_diagrams::{DIAGRAM_PASSAGE, find_by_prefix, open_lesson_with_passage};
use super::screens_magnified::{down, scroll, send, to, up};
use super::screens_state::pinch_event;
use super::{click_and_settle, settle};
use crate::frame::Frame;
use crate::kit::ctl;
use crate::kit::pan_zoom::{FitView, view_id};
use crate::magnifier::{Camera, MOST};

fn near(a: f32, b: f32) -> bool {
	(a - b).abs() < 1e-2
}

/// The point of the picture under `at`, a point of the view.
fn under(cam: Camera, at: (f32, f32)) -> (f32, f32) {
	((at.0 - cam.x) / cam.zoom, (at.1 - cam.y) / cam.zoom)
}

fn enlarged_view(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<FitView> {
	cx.update(|cx| frame.read(cx).lesson().read(cx).enlarged.as_ref().map(|(_, _, view)| view.clone())).expect("nothing is enlarged")
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(view_id(name)).bounds()).unwrap()
}

/// Sends `events` and lets the glides they start end.
fn send_and_settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle, events: impl IntoIterator<Item = gpui_kit::PlatformInput>) {
	send(cx, window, events);
	settle(cx, window);
}

#[test]
fn the_enlarged_diagram_pans_zooms_about_the_pointer_and_fits_again() {
	let (mut cx, window, frame) = open_lesson_with_passage(1500., DIAGRAM_PASSAGE);
	let expand = find_by_prefix(&mut cx, window, "ctl:reading:mermaid-expand-");
	super::reach::click_in_sight(&mut cx, window, expand[0].clone());
	cx.background_executor.advance_clock(Duration::from_millis(200));
	cx.run_until_parked();
	settle(&mut cx, window);
	let view = enlarged_view(&mut cx, &frame);
	let aim = |cx: &mut HeadlessAppContext| cx.update(|cx| view.read(cx).aim());
	let bounds = bounds_of(&mut cx, window, "mermaid-focus");
	let (view_w, view_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));

	let fit = aim(&mut cx);
	assert!(fit.zoom > 0. && fit.zoom <= 1.5, "the fit zoom {} is past 1.5x", fit.zoom);
	// Centered with at least half the 16 point pad on each side.
	assert!(fit.x >= 7.9 && fit.y >= 7.9 && fit.x < view_w / 2. && fit.y < view_h / 2., "the fitted diagram is not centered inside the view: {fit:?}");

	// At the fit a drag has nothing to move.
	let at = bounds.origin + point(px(view_w * 0.3), px(view_h * 0.4));
	// The picture's room starts inside the view's 1 point border.
	let local = (view_w * 0.3 - 1., view_h * 0.4 - 1.);
	send_and_settle(&mut cx, window, [down(at), to(at + point(px(60.), px(40.)), true), up(at + point(px(60.), px(40.)))]);
	assert_eq!(aim(&mut cx), fit, "a drag at the fit moved the diagram");

	// A wheel up zooms in about the pointer.
	send_and_settle(&mut cx, window, [scroll(at, -200.)]);
	let wheeled = aim(&mut cx);
	assert!(wheeled.zoom > fit.zoom * 1.2, "a wheel up did not zoom in: {} from {}", wheeled.zoom, fit.zoom);
	let (before, after) = (under(fit, local), under(wheeled, local));
	assert!(near(before.0, after.0) && near(before.1, after.1), "the point under the pointer moved from {before:?} to {after:?}");

	// A drag pans by as much as the pointer moved.
	let end: Point<Pixels> = at + point(px(60.), px(40.));
	send_and_settle(&mut cx, window, [down(at), to(at + point(px(20.), px(10.)), true), to(end, true), up(end)]);
	let dragged = aim(&mut cx);
	assert!(near(dragged.x, wheeled.x + 60.) && near(dragged.y, wheeled.y + 40.) && dragged.zoom == wheeled.zoom, "a drag of 60, 40 moved the diagram to {dragged:?} from {wheeled:?}");

	// A pinch zooms about the fingers, up to the most.
	send_and_settle(&mut cx, window, [pinch_event(at, 0.5, TouchPhase::Moved)]);
	let pinched = aim(&mut cx);
	assert!(near(pinched.zoom, (dragged.zoom * 1.5).min(MOST)), "a pinch of 0.5 zoomed to {} from {}", pinched.zoom, dragged.zoom);
	let (before, after) = (under(dragged, local), under(pinched, local));
	assert!(near(before.0, after.0) && near(before.1, after.1), "the point under the fingers moved from {before:?} to {after:?}");
	send_and_settle(&mut cx, window, [pinch_event(at, 20., TouchPhase::Moved)]);
	assert_eq!(aim(&mut cx).zoom, MOST, "a pinch zooms no further than {MOST}x");

	// Fit puts the fit back, and the keys step the zoom about the middle.
	click_and_settle(&mut cx, window, ctl("mermaid-focus", "fit"));
	assert_eq!(aim(&mut cx), fit, "Fit did not put the fit back");
	click_and_settle(&mut cx, window, ctl("mermaid-focus", "zoom-in"));
	let stepped = aim(&mut cx);
	assert!(near(stepped.zoom, fit.zoom * 1.25), "Zoom in stepped to {} from {}", stepped.zoom, fit.zoom);
	let middle = (view_w / 2. - 1., view_h / 2. - 1.);
	let (before, after) = (under(fit, middle), under(stepped, middle));
	assert!(near(before.0, after.0) && near(before.1, after.1), "Zoom in did not keep the middle still");
	click_and_settle(&mut cx, window, ctl("mermaid-focus", "zoom-out"));
	assert_eq!(aim(&mut cx), fit, "Zoom out from one step in did not land on the fit");
	crate::headless::picture(&mut cx, window, "pan-zoom-diagram-fitted-1500");
}
