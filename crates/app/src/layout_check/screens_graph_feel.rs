//! The Graph's camera and topics under the hand: a pan coasts on after the pointer lets go and eases
//! to a stop, a wheel zoom glides to its target about the pointer, and a press squeezes the topic it
//! is on and turns it whiter.

use std::time::Duration;

use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, Pixels, Point, point, px, size};
use gs_base::clock;

use super::screens_graph::prepare_space_graph;
use super::screens_graph_shapes::topic_on_screen;
use super::screens_magnified::{down, scroll, send, to, up};
use super::{frames_asked_at_rest, open_in, settle, step_frame, views};
use crate::derive::graph::{Cam, home_cam, project};
use crate::frame::Frame;
use crate::headless;
use crate::kit::marks::{Noted, take_noted};
use crate::pages::{Place, SpacePage};

const SPACE_ID: &str = "spc_prob";

type Opened = (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, Bounds<Pixels>);

/// The Graph of a space with data, the whole picture.
fn open_graph() -> Opened {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
	(cx, window, frame, canvas)
}

/// As `open_graph`, zoomed halfway in about the middle of the sky, where a pan has room on every side.
fn open_zoomed() -> Opened {
	let (mut cx, window, frame, canvas) = open_graph();
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			let (top, home) = {
				let scene = g.last_scene.borrow();
				let s = scene.as_ref().expect("the Graph drew a scene");
				(s.top_zoom(), home_cam(s.frame))
			};
			g.cam = Some(Cam { z: 1. + (top - 1.) * 0.5, ..home });
			cx.notify();
		});
	});
	settle(&mut cx, window);
	(cx, window, frame, canvas)
}

fn cam(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Cam {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		g.cam.unwrap_or_else(|| home_cam(g.last_scene.borrow().as_ref().expect("the Graph drew a scene").frame))
	})
}

/// A point of the picture where a press begins a pan: no topic is under it.
fn empty_spot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, canvas: Bounds<Pixels>) -> Point<Pixels> {
	for row in 1..8 {
		for column in 1..10 {
			let at = canvas.origin + point(canvas.size.width * (column as f32 / 10.), canvas.size.height * (row as f32 / 8.));
			send(cx, window, [down(at)]);
			let free = cx.update(|cx| frame.read(cx).graph().read(cx).drag.as_ref().is_some_and(|d| d.cluster.is_none() && d.pressed.is_none()));
			send(cx, window, [up(at)]);
			if free {
				return at;
			}
		}
	}
	panic!("no part of the picture is free of topics");
}

/// Drags left from `from` at 500 points a second (8 points every 16 ms), then holds still for `hold`
/// before letting go.
fn flick_left(cx: &mut HeadlessAppContext, window: AnyWindowHandle, from: Point<Pixels>, hold: Duration) {
	send(cx, window, [down(from)]);
	let mut at = from;
	for _ in 0..8 {
		cx.background_executor.advance_clock(Duration::from_millis(16));
		at.x -= px(8.);
		send(cx, window, [to(at, true)]);
	}
	cx.background_executor.advance_clock(hold);
	send(cx, window, [up(at)]);
}

/// The camera's x after each of `frames` frames at 120 Hz, from where it stood.
fn play_xs(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, frames: usize) -> Vec<f32> {
	(0..frames)
		.map(|_| {
			step_frame(cx, window);
			cam(cx, frame).x
		})
		.collect()
}

#[test]
fn a_pan_coasts_on_after_release_and_eases_to_a_stop() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO);
	let (at_release, k) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let cam = g.cam.expect("the pan set the camera");
		(cam.x, project(cam, scene.as_ref().expect("a scene").frame).k)
	});
	let mut xs = Vec::new();
	for at in 0..400 {
		xs.extend(play_xs(&mut cx, window, &frame, 1));
		if [0, 8, 16, 32, 64].contains(&at) {
			headless::save_picture(&mut cx, window, &format!("graph-feel-coast-{at:03}"));
		}
	}
	let steps: Vec<f32> = std::iter::once(at_release).chain(xs.iter().copied()).collect::<Vec<_>>().windows(2).map(|w| w[1] - w[0]).collect();

	assert!(steps[..20].iter().all(|s| *s > 0.), "the camera stopped at once: {:?}", &steps[..20]);
	assert!(steps.windows(2).all(|w| w[1] <= w[0] + 1e-4), "the coast sped up on its way");
	let travel = (xs[xs.len() - 1] - at_release) * k;
	// The release was near 500 points a second, which a coast of 0.32 s carries about 160 points.
	assert!((100. ..190.).contains(&travel), "the coast carried {travel:.0} points");
	assert!(steps[steps.len() - 30..].iter().all(|s| *s == 0.), "the camera was still creeping after three seconds");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a coast that ended asks for more frames");
}

#[test]
fn a_press_stops_a_coast_at_once() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO);
	play_xs(&mut cx, window, &frame, 10);
	send(&mut cx, window, [down(spot)]);
	let held = cam(&mut cx, &frame);
	let after = play_xs(&mut cx, window, &frame, 30);
	assert!(after.iter().all(|x| *x == held.x), "the coast went on under a press");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a stopped coast asks for frames");
}

#[test]
fn a_hand_that_held_still_before_letting_go_does_not_coast() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::from_millis(200));
	let released = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 30).iter().all(|x| *x == released), "the camera coasted after the hand rested");
}

#[test]
fn under_reduce_motion_a_pan_does_not_coast() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	cx.update(|cx| cx.set_reduce_motion(true));
	flick_left(&mut cx, window, spot, Duration::ZERO);
	let released = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 30).iter().all(|x| *x == released), "the camera coasted under Reduce Motion");
}

/// A wheel up at the picture's middle, a little off it, whose place in the picture it gives.
fn wheel_up(cx: &mut HeadlessAppContext, window: AnyWindowHandle, canvas: Bounds<Pixels>) -> (f32, f32) {
	let local = (f32::from(canvas.size.width) / 2. + 40., f32::from(canvas.size.height) / 2. + 30.);
	send(cx, window, [scroll(canvas.origin + point(px(local.0), px(local.1)), 120.)]);
	local
}

#[test]
fn a_wheel_zoom_glides_to_its_target_and_keeps_the_point_under_the_pointer() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let before = cam(&mut cx, &frame);
	let local = wheel_up(&mut cx, window, canvas);
	let layout_under = |cx: &mut HeadlessAppContext| {
		let cam = cam(cx, &frame);
		let scene = cx.update(|cx| frame.read(cx).graph().read(cx).last_scene.borrow().as_ref().expect("a scene").frame);
		project(cam, scene).layout(local.0, local.1)
	};
	let (target, anchor) = (before.z * 1.35, {
		// The anchor, as it stood before the wheel.
		let scene = cx.update(|cx| frame.read(cx).graph().read(cx).last_scene.borrow().as_ref().expect("a scene").frame);
		project(before, scene).layout(local.0, local.1)
	});
	assert!(cam(&mut cx, &frame).z < before.z * 1.02, "the zoom jumped on the wheel's own frame");
	let mut zs = vec![before.z];
	for at in 0..60 {
		step_frame(&mut cx, window);
		if [0, 3, 6, 9, 12, 20].contains(&at) {
			headless::save_picture(&mut cx, window, &format!("graph-feel-zoom-{at:03}"));
		}
		zs.push(cam(&mut cx, &frame).z);
		let held = layout_under(&mut cx);
		assert!((held.0 - anchor.0).hypot(held.1 - anchor.1) < 0.5, "the point under the pointer moved to {held:?} from {anchor:?}");
	}
	assert!(zs.windows(2).all(|w| w[1] >= w[0]), "the zoom turned back on its way in");
	assert!(zs.windows(2).all(|w| w[1] / w[0] < 1.06), "the zoom stepped by more than 6% in one frame");
	assert!(zs.iter().filter(|z| **z > before.z * 1.01 && **z < target * 0.99).count() >= 8, "the zoom was not spread over frames");
	assert!((zs[zs.len() - 1] / target - 1.).abs() < 0.005, "the zoom ended at {} and not {target}", zs[zs.len() - 1]);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a zoom that arrived asks for more frames");
}

#[test]
fn under_reduce_motion_a_wheel_zoom_jumps() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let before = cam(&mut cx, &frame);
	cx.update(|cx| cx.set_reduce_motion(true));
	wheel_up(&mut cx, window, canvas);
	let after = cam(&mut cx, &frame).z;
	assert!((after / (before.z * 1.35) - 1.).abs() < 0.005, "the zoom is at {after}, not {}", before.z * 1.35);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a zoom that jumped asks for frames");
}

/// The stars painted on the next frame.
fn stars(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Noted> {
	take_noted();
	step_frame(cx, window);
	take_noted().into_iter().filter(|mark| mark.name == "star").collect()
}

#[test]
fn a_topic_answers_a_press_like_a_key_squeezed_and_whiter() {
	let (mut cx, window, frame, canvas) = open_graph();
	let at_rest = stars(&mut cx, window);
	let side = f32::from(at_rest[0].bounds.size.width);
	assert!(at_rest.iter().all(|s| (f32::from(s.bounds.size.width) - side).abs() < 1e-3), "stars at rest differ in size");

	headless::save_picture(&mut cx, window, "graph-feel-rest");
	let (spot, _) = topic_on_screen(&mut cx, &frame, "t_bayes");
	send(&mut cx, window, [down(spot)]);
	for _ in 0..40 {
		step_frame(&mut cx, window);
	}
	headless::save_picture(&mut cx, window, "graph-feel-press");
	let pressed = stars(&mut cx, window);
	let squeezed: Vec<&Noted> = pressed.iter().filter(|s| f32::from(s.bounds.size.width) < side - 1e-3).collect();
	let cluster = cx.update(|cx| frame.read(cx).graph().read(cx).last_scene.borrow().as_ref().expect("a scene").sky.cluster("t_bayes").expect("the topic").stars.len());
	assert!(!squeezed.is_empty() && squeezed.len() <= cluster, "{} stars squeezed of the topic's {cluster}", squeezed.len());
	for star in &squeezed {
		assert!((f32::from(star.bounds.size.width) / side - 0.985).abs() < 0.002, "a star squeezed to {} of its size", f32::from(star.bounds.size.width) / side);
		let rest = at_rest
			.iter()
			.min_by(|a, b| distance(a, star).total_cmp(&distance(b, star)))
			.expect("a star at rest");
		assert!(distance(rest, star) < 3., "a star moved {} points under the press", distance(rest, star));
		assert!(star.ink.l > rest.ink.l + 0.01, "the pressed star is not whiter: {} from {}", star.ink.l, rest.ink.l);
	}

	// The pointer is back in the picture with no button down: the press is over, and nothing is picked.
	send(&mut cx, window, [to(canvas.origin + point(px(20.), px(20.)), false)]);
	for _ in 0..60 {
		step_frame(&mut cx, window);
	}
	assert!(stars(&mut cx, window).iter().all(|s| (f32::from(s.bounds.size.width) - side).abs() < 1e-3), "a squeeze stayed after the press ended");
}

fn distance(a: &Noted, b: &Noted) -> f32 {
	f32::from(a.bounds.center().x - b.bounds.center().x).hypot(f32::from(a.bounds.center().y - b.bounds.center().y))
}
