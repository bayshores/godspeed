//! The Graph's camera and topics under the hand: a pan coasts on after the pointer lets go and eases
//! to a stop, a wheel zoom glides to its target about the pointer, and a press squeezes the topic it
//! is on and turns it whiter.

use std::time::Duration;

use gpui_kit::{AnyWindowHandle, Bounds, Entity, Font, HeadlessAppContext, Pixels, Point, TouchPhase, point, px, size};
use gs_base::clock;

use super::screens_graph::{large_space_graph_fixture, prepare_space_graph};
use super::screens_graph_shapes::{topic_on_screen, wait};
use super::screens_magnified::{down, scroll, send, to, up};
use super::screens_state::pinch_event;
use super::{frames_asked_at_rest, open_in, settle, step_frame, views};
use crate::derive::graph::{Cam, home_cam, project};
use crate::derive::graph_layout::{MARK_W, NAME_PX};
use crate::frame::Frame;
use crate::headless;
use crate::kit::marks::{Noted, take_noted};
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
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
/// before letting go, where it stands or at `release`.
fn flick_left(cx: &mut HeadlessAppContext, window: AnyWindowHandle, from: Point<Pixels>, hold: Duration, release: Option<Point<Pixels>>) {
	send(cx, window, [down(from)]);
	let mut at = from;
	for _ in 0..8 {
		cx.background_executor.advance_clock(Duration::from_millis(16));
		at.x -= px(8.);
		send(cx, window, [to(at, true)]);
	}
	cx.background_executor.advance_clock(hold);
	send(cx, window, [up(release.unwrap_or(at))]);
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
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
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
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	play_xs(&mut cx, window, &frame, 10);
	send(&mut cx, window, [down(spot)]);
	let held = cam(&mut cx, &frame);
	let after = play_xs(&mut cx, window, &frame, 30);
	assert!(after.iter().all(|x| *x == held.x), "the coast went on under a press");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a stopped coast asks for frames");
}

/// The press after one that stopped a coast is counted as a double-click's second when it comes soon,
/// and it is the first that picks.
#[test]
fn the_press_after_one_that_stopped_a_coast_opens_its_topic() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	play_xs(&mut cx, window, &frame, 10);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let topic = cx.update(|cx| graph.read(cx).last_scene.borrow().as_ref().expect("the picture is drawn").sky.clusters[0].topic_id.clone());
	let press = |cx: &mut HeadlessAppContext, click_count: usize| {
		let at = topic_on_screen(cx, &frame, &topic).0 - canvas.origin;
		cx.update(|cx| {
			graph.update(cx, |g, cx| {
				g.pointer_down(at.x.into(), at.y.into(), cx);
				g.pointer_up(at.x.into(), at.y.into(), click_count, cx);
				g.selected_topic.clone()
			})
		})
	};
	assert_eq!(press(&mut cx, 1), None, "the press that stopped the coast picked a topic");
	assert_eq!(press(&mut cx, 2).as_deref(), Some(topic.as_str()), "the press after it was lost");
	assert_eq!(press(&mut cx, 3).as_deref(), Some(topic.as_str()), "one more press of the same run closed the topic again");
}

#[test]
fn a_hand_that_held_still_before_letting_go_does_not_coast() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::from_millis(200), None);
	let released = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 30).iter().all(|x| *x == released), "the camera coasted after the hand rested");
}

#[test]
fn under_reduce_motion_a_pan_does_not_coast() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	cx.update(|cx| cx.set_reduce_motion(true));
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	let released = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 30).iter().all(|x| *x == released), "the camera coasted under Reduce Motion");
}

#[test]
fn a_pan_let_go_past_the_picture_still_coasts() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, Some(canvas.origin - point(px(10.), px(10.))));
	let released = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 10).iter().any(|x| *x != released), "the pan stopped dead when it was let go past the picture");
}

#[test]
fn reduce_motion_coming_on_mid_coast_stops_it() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	let xs = play_xs(&mut cx, window, &frame, 5);
	assert!(xs[4] != xs[3], "the coast was not going");
	cx.update(|cx| cx.set_reduce_motion(true));
	step_frame(&mut cx, window);
	let held = cam(&mut cx, &frame).x;
	assert!(play_xs(&mut cx, window, &frame, 30).iter().all(|x| *x == held), "the coast went on after Reduce Motion came on");
}

#[test]
fn the_hover_follows_the_picture_as_a_coast_moves_it() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, _| g.hovered_topic = Some("stale".into())));
	play_xs(&mut cx, window, &frame, 10);
	let hovered = cx.update(|cx| frame.read(cx).graph().read(cx).hovered_topic.clone());
	assert_ne!(hovered.as_deref(), Some("stale"), "the hover stayed on what was under the pointer before the coast");
}

/// The place of the star nearest the picture's middle, in the window.
fn a_star_near_the_middle(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, canvas: Bounds<Pixels>) -> Point<Pixels> {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("a scene");
		let proj = project(g.cam.expect("the camera was set"), s.frame);
		let middle = (f32::from(canvas.size.width) / 2., f32::from(canvas.size.height) / 2.);
		let places = s.sky.clusters.iter().flat_map(|k| k.stars.iter()).map(|star| s.figures.places.get(&star.id).copied().unwrap_or((star.cx, star.cy)));
		let nearest = places.map(|(x, y)| proj.screen(x, y)).min_by(|a, b| (a.0 - middle.0).hypot(a.1 - middle.1).total_cmp(&(b.0 - middle.0).hypot(b.1 - middle.1))).expect("stars");
		canvas.origin + point(px(nearest.0), px(nearest.1))
	})
}

/// What the pointer is on, as the page shows it.
fn hover(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> (Option<String>, Option<String>) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.hovered_topic.as_ref().map(ToString::to_string), g.hovered_fact.as_ref().map(ToString::to_string))
	})
}

#[test]
fn a_pointer_that_moves_during_a_coast_sets_the_hover_and_the_coast_keeps_it() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	let star = a_star_near_the_middle(&mut cx, &frame, canvas);
	send(&mut cx, window, [to(star, false)]);
	assert_ne!(hover(&mut cx, &frame), (None, None), "the pointer is on a star and nothing is hovered");
	// Each coast frame reads the hover from where the pointer is, never from where it let go: the
	// pointer saying the same again changes nothing.
	for frame_at in 0..40 {
		step_frame(&mut cx, window);
		let drawn = hover(&mut cx, &frame);
		send(&mut cx, window, [to(star, false)]);
		assert_eq!(hover(&mut cx, &frame), drawn, "the hover flipped between two targets on coast frame {frame_at}");
	}
	// The pointer leaves the picture and the coast ends: nothing stays hovered.
	send(&mut cx, window, [to(canvas.origin - point(px(10.), px(10.)), false)]);
	play_xs(&mut cx, window, &frame, 300);
	assert_eq!(hover(&mut cx, &frame), (None, None), "a topic stayed hovered with the pointer off the picture");
}

#[test]
fn the_press_that_stops_a_coast_picks_nothing() {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let spot = empty_spot(&mut cx, window, &frame, canvas);
	flick_left(&mut cx, window, spot, Duration::ZERO, None);
	let xs = play_xs(&mut cx, window, &frame, 10);
	assert!(xs[9] != xs[8], "the coast was not going");
	let on_a_star = a_star_near_the_middle(&mut cx, &frame, canvas);
	send(&mut cx, window, [down(on_a_star), up(on_a_star)]);
	let (topic, fact) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.selected_topic.clone(), g.selected_fact.clone())
	});
	assert!(topic.is_none() && fact.is_none(), "the press that stopped the coast picked {topic:?} {fact:?}");
	// The next press is a click again.
	send(&mut cx, window, [down(on_a_star), up(on_a_star)]);
	let picked = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		g.selected_topic.is_some() || g.selected_fact.is_some()
	});
	assert!(picked, "a press with no coast to stop did not pick the star under it");
}

/// A zoom in by 1.35 at the picture's middle, a little off it, by a wheel or a pinch, whose place in the
/// picture it gives.
fn zoom_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, canvas: Bounds<Pixels>, pinch: bool) -> (f32, f32) {
	let local = (f32::from(canvas.size.width) / 2. + 40., f32::from(canvas.size.height) / 2. + 30.);
	let at = canvas.origin + point(px(local.0), px(local.1));
	send(cx, window, [if pinch { pinch_event(at, 1.35 - 1., TouchPhase::Moved) } else { scroll(at, 120.) }]);
	local
}

#[test]
fn a_wheel_zoom_glides_to_its_target_and_keeps_the_point_under_the_pointer() {
	zoom_glides(false);
}

#[test]
fn a_pinch_zoom_glides_to_its_target_and_keeps_the_point_under_the_pointer() {
	zoom_glides(true);
}

fn zoom_glides(pinch: bool) {
	let (mut cx, window, frame, canvas) = open_zoomed();
	let before = cam(&mut cx, &frame);
	let local = zoom_in(&mut cx, window, canvas, pinch);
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
	zoom_in(&mut cx, window, canvas, false);
	let after = cam(&mut cx, &frame).z;
	assert!((after / (before.z * 1.35) - 1.).abs() < 0.005, "the zoom is at {after}, not {}", before.z * 1.35);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a zoom that jumped asks for frames");
}

/// The stars painted on the next frame.
pub(super) fn stars(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Noted> {
	marks_of(cx, window, "star")
}

/// The marks called `name`, as the next frame paints them.
fn marks_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Vec<Noted> {
	take_noted();
	step_frame(cx, window);
	take_noted().into_iter().filter(|mark| mark.name == name).collect()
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
	// The topic squeezes as a key does, its ends coming in by the press's points, so every star by one scale.
	let scale = f32::from(squeezed[0].bounds.size.width) / side;
	assert!(scale > 0.9, "a star squeezed to {scale} of its size");
	for star in &squeezed {
		assert!((f32::from(star.bounds.size.width) / side - scale).abs() < 0.002, "a star squeezed to {} of its size, another to {scale}", f32::from(star.bounds.size.width) / side);
		let rest = at_rest
			.iter()
			.min_by(|a, b| distance(a, star).total_cmp(&distance(b, star)))
			.expect("a star at rest");
		assert!(distance(rest, star) < 3., "a star moved {} points under the press", distance(rest, star));
		assert!(star.ink.l > rest.ink.l + 0.01, "the pressed star is not whiter: {} from {}", star.ink.l, rest.ink.l);
	}

	// The press is let go past the picture: it is over there and then, and nothing is picked.
	send(&mut cx, window, [up(canvas.origin - point(px(10.), px(10.)))]);
	for _ in 0..60 {
		step_frame(&mut cx, window);
	}
	assert!(stars(&mut cx, window).iter().all(|s| (f32::from(s.bounds.size.width) - side).abs() < 1e-3), "a squeeze stayed after the press ended");
}

/// How wide the first line of the topic's name is drawn, where nothing points at the topic.
fn first_line_width(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, topic_id: &str) -> Pixels {
	let (line, k) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let scene = scene.as_ref().expect("the Graph drew a scene");
		let cam = g.cam.unwrap_or_else(|| home_cam(scene.frame));
		(scene.sky.cluster(topic_id).expect("the topic is drawn").text[0].clone(), project(cam, scene.frame).k)
	});
	cx.update_window(window, |_, window, cx| {
		let font = Font { family: cx.look().tokens.fonts.ui.into(), ..Font::default() };
		let size = ((NAME_PX * k).clamp(11., 14.) * 2.).round() * 0.5;
		shape_single_line(&line, px(size), font, gpui_kit::black(), window).width
	})
	.unwrap()
}

#[test]
fn a_topics_status_square_hangs_left_of_its_centered_name() {
	let (mut cx, window, frame, _) = open_graph();
	let squares = marks_of(&mut cx, window, "topic");
	let (middle, _) = topic_on_screen(&mut cx, &frame, "t_exp");
	let words = first_line_width(&mut cx, window, &frame, "t_exp");
	let off = |square: &Noted| f32::from(square.bounds.center().x - middle.x).hypot(f32::from(square.bounds.center().y - middle.y));
	let square = squares.iter().min_by(|a, b| off(a).total_cmp(&off(b))).expect("a named topic shows its status square");
	let gap = f32::from(middle.x - words / 2. - square.bounds.left());
	assert!((gap - MARK_W).abs() < 0.6, "the square starts {gap} points left of the centered words, not {MARK_W}");
}

/// A name takes the pointer where it is drawn: on its status square far out, where its letters stay
/// large while the sky shrinks, and not beside it close in, where they stay small while the sky grows.
#[test]
fn a_topics_name_takes_the_pointer_where_it_is_drawn() {
	let (mut cx, window, frame, _) = open_graph();
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), large_space_graph_fixture(), cx)));
	wait(&mut cx, window);
	wait(&mut cx, window);
	for scale in [0.7f32, 2.] {
		cx.update(|cx| {
			graph.update(cx, |g, cx| {
				let view = {
					let scene = g.last_scene.borrow();
					let s = scene.as_ref().expect("the Graph drew a scene");
					Cam { z: (scale / s.frame.scale).clamp(1., s.top_zoom()), ..home_cam(s.frame) }
				};
				g.cam = Some(view);
				cx.notify();
			});
		});
		wait(&mut cx, window);
		let squares = marks_of(&mut cx, window, "topic");
		let (canvas, topics) = cx.update(|cx| {
			let g = graph.read(cx);
			let scene = g.last_scene.borrow();
			let s = scene.as_ref().expect("the Graph drew a scene");
			let proj = project(g.cam.unwrap_or_else(|| home_cam(s.frame)), s.frame);
			let topics: Vec<_> = s.sky.clusters.iter().map(|k| (k.topic_id.clone(), proj.screen(k.cx, k.cy), k.r * proj.k + 8.)).collect();
			(g.last_canvas_bounds.get().origin, topics)
		});
		let starts: Vec<f32> = topics.iter().map(|(id, (x, _), _)| x - f32::from(first_line_width(&mut cx, window, &frame, id)) / 2. - MARK_W).collect();
		let mut checked = 0;
		for square in squares {
			let (left, y) = (f32::from(square.bounds.left() - canvas.x), f32::from(square.bounds.center().y - canvas.y));
			// The squares of any topic win over a name drawn on them.
			if topics.iter().any(|(_, (mid_x, mid_y), reach)| (left + 4. - mid_x).hypot(y - mid_y) <= *reach) {
				continue;
			}
			let lined_up = topics.iter().zip(&starts).filter(|(_, start)| (**start - left).abs() < 0.6).map(|(topic, _)| topic);
			let (named, ..) = lined_up.min_by(|a, b| (a.1.1 - y).abs().total_cmp(&(b.1.1 - y).abs())).expect("a status square hangs left of a topic's name");
			let (on, on_a_fact, beside) = cx.update(|cx| {
				graph.update(cx, |g, cx| {
					g.pointer_move(left + 4., y, cx);
					let (on, on_a_fact) = (g.hovered_topic.clone(), g.hovered_fact.is_some());
					g.pointer_move(left - 20., y, cx);
					let beside = g.hovered_topic.clone();
					g.pointer_move(-1000., -1000., cx);
					(on, on_a_fact, beside)
				})
			});
			// Close in, a fact's star can lie on a name, and takes the pointer first.
			if on_a_fact {
				continue;
			}
			assert_eq!(on.as_deref(), Some(named.as_str()), "the status square of {named} takes no pointer at a scale of {scale}");
			assert_ne!(beside.as_deref(), Some(named.as_str()), "the empty room 20 points beside the name of {named} takes the pointer at a scale of {scale}");
			checked += 1;
		}
		assert!(checked > 0, "no name is clear of the squares at a scale of {scale}, so this checks nothing");
	}
}

fn distance(a: &Noted, b: &Noted) -> f32 {
	f32::from(a.bounds.center().x - b.bounds.center().x).hypot(f32::from(a.bounds.center().y - b.bounds.center().y))
}
