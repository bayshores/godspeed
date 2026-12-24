//! Layout gate and pictures of the Graph at the four window shapes: a space's graph, a picked
//! topic framed in the room beside its floating panel (under the picture on a narrow window), and
//! an empty graph with New chat and Add files; a fact's question before a delete, and a picked
//! topic, in short rooms; and the foot, whose lines depend on the window's width alone.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, Point, ScrollDelta, point, px, size};
use gs_base::clock;

use super::pixels::differing_from;
use super::screens_graph::{assert_picked_cluster_in_room, check_settled, populated_graph_fixture, prepare_empty_graph, prepare_space_graph, regrouped};
use super::{click_and_settle, hide_sidebar, open_in, settle, views};
use crate::derive::graph::{Cam, CamFrame, PanelPlace, clamp_cam, home_cam, kept_view, panel_place, project, view_rect, zoomed};
use crate::derive::graph_layout::Cluster;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::graph::GraphData;
use crate::view_state::TEXT_SIZES;

const SPACE_ID: &str = "spc_prob";
/// The window shapes every Graph picture is taken at.
pub(super) const SHAPES: [(f32, f32); 4] = [(720., 900.), (1100., 800.), (1440., 900.), (2200., 1100.)];
/// Short rooms, with the place a panel takes in each: a window zoomed in leaves the page this
/// little. At 720 and 1100 the open space's long name puts the Graph's words on a second bar line.
pub(super) const SHORT: [((f32, f32), PanelPlace); 4] =
	[((1100., 608.), PanelPlace::Side), ((720., 760.), PanelPlace::Under), ((720., 608.), PanelPlace::Alone), ((1100., 440.), PanelPlace::Alone)];

pub(super) fn tag_of((width, height): (f32, f32)) -> String {
	format!("{}x{}", width as u32, height as u32)
}

pub(super) fn wait(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(cx, window);
}

/// Where the picked topic's middle sits on screen, and the room its panel leaves free.
pub(super) fn topic_on_screen(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str) -> (gpui_kit::Point<gpui_kit::Pixels>, crate::derive::graph::Rect) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let canvas = g.last_canvas_bounds.get();
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("the Graph drew a scene");
		// No camera yet is the whole picture, as the page reads it.
		let cam = g.cam.unwrap_or_else(|| home_cam(s.frame));
		let k = s.sky.cluster(topic_id).expect("the topic is drawn");
		let (sx, sy) = project(cam, s.frame).screen(k.cx, k.cy);
		(canvas.origin + point(px(sx), px(sy)), s.frame.room)
	})
}

#[test]
pub(super) fn the_graph_frames_a_picked_topic_beside_its_panel_at_four_shapes() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for shape in SHAPES {
		let (width, height) = shape;
		let class = Width::of(px(width));
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		hide_sidebar(&mut cx, window);
		check_settled(&mut cx, window, &frame, class, "graph-space");
		headless::save_picture(&mut cx, window, &format!("graph-space-{tag}"));

		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
		});
		wait(&mut cx, window);
		check_settled(&mut cx, window, &frame, class, "graph-topic");
		let (spot, room) = topic_on_screen(&mut cx, &frame, "t_bayes");
		let panel = cx.update_window(window, |_, window, _| window.find(reg("scroll:graph:topic-pane")).bounds()).unwrap();
		assert!(!panel.contains(&spot), "the picked topic sits under its panel at {spot:?}, panel {panel:?} ({tag})");
		let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
		let (x, y) = (f32::from(spot.x - canvas.origin.x), f32::from(spot.y - canvas.origin.y));
		assert!(x > room.x0 && x < room.x1 && y > room.y0 && y < room.y1, "the picked topic landed outside the free room {room:?} at ({x:.0}, {y:.0}) ({tag})");
		if width >= 1100. {
			assert!(panel.origin.x + panel.size.width < spot.x, "the panel does not float at the picture's left ({tag})");
		}
		headless::save_picture(&mut cx, window, &format!("graph-topic-{tag}"));

		// A fact's card: its strength mark, and the marks in its Builds on row.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_union".into(), cx));
		});
		wait(&mut cx, window);
		check_settled(&mut cx, window, &frame, class, "graph-fact");
		// The way back to the topic is a key like any other, a key high: never a pill.
		let back = cx.update_window(window, |_, window, _| window.find(ctl("graph", "topic-tab")).bounds()).unwrap();
		let key_h = cx.update(|cx| cx.look().tokens.size.key);
		assert_eq!(back.size.height, key_h, "the key back to the topic is {:?} high ({tag})", back.size.height);
		headless::save_picture(&mut cx, window, &format!("graph-fact-{tag}"));
	}
}

#[test]
pub(super) fn an_empty_graph_offers_a_new_chat_and_files_at_four_shapes() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for shape in SHAPES {
		let (width, height) = shape;
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_empty_graph(&mut cx, window, &frame, Some(SPACE_ID));
		check_settled(&mut cx, window, &frame, Width::of(px(width)), "graph-empty");
		for key in ["empty-new-chat", "empty-add-files"] {
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", key)).is_some()).unwrap(), "the empty graph has no {key} ({tag})");
		}
		headless::save_picture(&mut cx, window, &format!("graph-empty-{tag}"));
	}
}

#[test]
fn the_empty_unsorted_graph_takes_files_and_makes_no_chat() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::Graph);
	prepare_empty_graph(&mut cx, window, &frame, None);
	let has = |cx: &mut HeadlessAppContext, key: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("graph", key)).is_some()).unwrap();
	assert!(!has(&mut cx, "empty-new-chat"), "every chat is in a space, so Unsorted makes none");
	assert!(has(&mut cx, "empty-import-notes"), "Unsorted still takes notes");
	assert!(!has(&mut cx, "import-notes"), "Add files shows once on the empty graph, not on the bar as well");
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(None, GraphData { scope: None, ..populated_graph_fixture() }, cx));
	});
	settle(&mut cx, window);
	assert!(has(&mut cx, "import-notes"), "with facts on the graph, Add files is on the bar");
}

#[test]
pub(super) fn a_fact_and_its_question_stay_whole_in_short_rooms() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for (shape, panel_place) in SHORT {
		let (width, height) = shape;
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		hide_sidebar(&mut cx, window);
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_union".into(), cx));
		});
		wait(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("graph", "delete-fact"));
		wait(&mut cx, window);
		check_settled(&mut cx, window, &frame, Width::of(px(width)), "graph-short-ask");
		let mut found = |name: gpui_kit::ElementId| cx.update_window(window, |_, window, _| window.find(name).bounds()).unwrap();
		let (tab, confirm, foot, bar) = (found(ctl("graph", "topic-tab")), found(ctl("graph", "delete-confirm")), found(reg("graph:foot")), found(reg("top-bar")));
		// Beside the picture the panel's column is cut at the picture's top; elsewhere only the top bar is above it.
		let top = if panel_place == PanelPlace::Side { cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get()).top() } else { bar.bottom() };
		assert!(tab.top() >= top - px(1.), "the fact's tab is cut off at its top: tab {tab:?}, room from {top:?} ({tag})");
		assert!(confirm.top() > tab.bottom() && confirm.bottom() <= foot.top() + px(1.), "the question's Delete is out of sight: {confirm:?}, foot {foot:?} ({tag})");
		assert!(foot.bottom() <= px(height) + px(1.), "the foot runs past the window: {foot:?} ({tag})");
		// In the picture's place the question takes the card's place; elsewhere the card stays.
		let card_shown = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:graph:fact-name".into())).is_some()).unwrap();
		assert_eq!(card_shown, panel_place != PanelPlace::Alone, "the fact's card is {} under its question ({tag})", if card_shown { "squeezed" } else { "gone" });
		headless::save_picture(&mut cx, window, &format!("graph-short-ask-{tag}"));
	}
}

/// A picked topic's slip, with its facts' moons each a key high, keeps every layout rule in the
/// short rooms and in a window 720 by 600. Its keys are never cut, and it never covers its topic.
#[test]
fn a_picked_topic_keeps_the_rules_in_short_rooms() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for shape in SHORT.map(|(shape, _)| shape).into_iter().chain([(720., 600.)]) {
		let (width, height) = shape;
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
		});
		wait(&mut cx, window);
		check_settled(&mut cx, window, &frame, Width::of(px(width)), "graph-short-topic");
		let moons = cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "topic-moon-0")).is_some()).unwrap();
		assert!(moons, "the picked topic's slip shows no moon ({tag})");
		let (study, body, foot) = cx
			.update_window(window, |_, window, _| (window.find(ctl("graph", "study-topic")).bounds(), window.find(reg("scroll:graph:topic-pane")).bounds(), window.find(reg("graph:foot")).bounds()))
			.unwrap();
		assert!(study.top() >= body.bottom() - px(1.) || study.bottom() <= body.bottom() + px(1.), "Study is cut by the end of the slip's words: {study:?}, words {body:?} ({tag})");
		assert!(study.bottom() <= foot.top(), "Study runs into the foot: {study:?}, foot {foot:?} ({tag})");
		let place = cx.update(|cx| {
			let g = frame.read(cx).graph().read(cx);
			let scene = g.last_scene.borrow();
			let room = scene.as_ref().expect("the Graph drew a scene").frame;
			panel_place(room.w, room.base_room.y1)
		});
		if place != PanelPlace::Alone {
			let (spot, _) = topic_on_screen(&mut cx, &frame, "t_bayes");
			assert!(!body.contains(&spot), "the slip {body:?} covers its topic at {spot:?} ({tag})");
		}
		headless::save_picture(&mut cx, window, &format!("graph-short-topic-{tag}"));
	}
}

/// Flies the camera close into `topic_id` without picking it: the counts name the topic and Whole
/// space shows.
pub(super) fn fly_into(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, topic_id: &str) {
	start_flight_into(cx, frame, topic_id);
	wait(cx, window);
}

/// Starts the flight of `fly_into` and returns.
fn start_flight_into(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			let target = {
				let scene = g.last_scene.borrow();
				let s = scene.as_ref().expect("the Graph drew a scene");
				let k = s.sky.cluster(topic_id).expect("the topic is drawn");
				Cam { z: s.top_zoom(), x: k.cx, y: k.cy }
			};
			g.start_flight(target, cx);
		});
	});
}

/// Flies the camera in close with `topic_id` at `at` in the window, wherever that is.
fn fly_so_it_sits(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, topic_id: &str, at: Point<Pixels>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			let target = {
				let canvas = g.last_canvas_bounds.get();
				let scene = g.last_scene.borrow();
				let s = scene.as_ref().expect("the Graph drew a scene");
				let k = s.sky.cluster(topic_id).expect("the topic is drawn");
				let over_it = Cam { z: s.top_zoom(), x: k.cx, y: k.cy };
				let proj = project(over_it, s.frame);
				let (x, y) = proj.screen(k.cx, k.cy);
				let (right, down) = (f32::from(at.x - canvas.left()) - x, f32::from(at.y - canvas.top()) - y);
				Cam { x: over_it.x - right / proj.k, y: over_it.y - down / proj.k, ..over_it }
			};
			g.start_flight(target, cx);
		});
	});
	wait(cx, window);
	let (spot, _) = topic_on_screen(cx, frame, topic_id);
	assert!((spot.x - at.x).abs() <= px(1.) && (spot.y - at.y).abs() <= px(1.), "the topic flew to {spot:?}, not {at:?}");
}

/// The picture ends at the foot: no star, moon or line is drawn between or under the foot's keys.
#[test]
fn the_picture_never_runs_through_the_foot() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(720.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	hide_sidebar(&mut cx, window);
	wait(&mut cx, window);
	let foot = cx.update_window(window, |_, window, _| window.find(reg("graph:foot")).bounds()).unwrap();
	// The foot's empty strip under its keys, where the picture alone could change a pixel.
	let strip = Bounds::from_corners(point(foot.left(), foot.bottom() - px(14.)), foot.bottom_right());
	let rest = headless::picture(&mut cx, window, "graph-foot-strip-rest");
	fly_so_it_sits(&mut cx, window, &frame, "t_bayes", strip.center());
	let close = headless::picture(&mut cx, window, "graph-foot-strip-close");
	let drawn = differing_from(&rest, &close, strip, 8);
	assert_eq!(drawn, 0, "{drawn} pixels of the picture show under the foot's keys");
}

/// A panel lies over the picture: no topic, name or line under it shows through its glass.
#[test]
fn no_topic_shows_through_the_panel_over_it() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	hide_sidebar(&mut cx, window);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
	});
	wait(&mut cx, window);
	let panel = cx.update_window(window, |_, window, _| window.find(reg("scroll:graph:topic-pane")).bounds()).unwrap();
	let clear = headless::picture(&mut cx, window, "graph-panel-clear");
	fly_so_it_sits(&mut cx, window, &frame, "t_bayes", panel.center());
	let over = headless::picture(&mut cx, window, "graph-panel-over-topic");
	let through = differing_from(&clear, &over, panel, 8);
	assert_eq!(through, 0, "{through} pixels of the picture show through the panel");
}

/// The foot's counts change where they stand as the camera flies into a topic: the new words come up
/// from below their place, so they are never drawn in one frame, nor over the old ones in place.
#[test]
fn the_foots_counts_slide_up_as_the_camera_flies_into_a_topic() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(2200.), px(1200.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	wait(&mut cx, window);
	hide_sidebar(&mut cx, window);
	wait(&mut cx, window);
	start_flight_into(&mut cx, &frame, "t_bayes");
	let lit = ElementId::Name("txt:graph:in-view-lit".into());
	let mut tops = Vec::new();
	for _ in 0..240 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		tops.extend(cx.update_window(window, |_, window, _| window.try_find(lit.clone()).map(|found| f32::from(found.bounds().top()))).unwrap());
	}
	let rest = *tops.last().expect("the counts never named the topic in view");
	let lowest = tops.iter().map(|top| top - rest).fold(0., f32::max);
	assert!(lowest >= 10., "the new counts never came up from below their place (lowest {lowest:.1} points): {tops:.1?}");
}

/// Resizes `window` to `width` by `height` and draws one frame, the clock standing still.
fn resize(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, height: f32) {
	cx.update_window(window, |_, window, cx| {
		window.resize(size(px(width), px(height)));
		window.bounds_changed(cx);
		window.render_frame(cx);
	})
	.unwrap();
}

/// The foot's height and the picture's.
fn foot_and_picture_h(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> (Pixels, Pixels) {
	let foot = cx.update_window(window, |_, window, _| window.find(reg("graph:foot")).bounds()).unwrap();
	let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
	(foot.size.height, canvas.size.height)
}

#[test]
fn the_foot_keeps_its_height_as_the_view_changes_on_narrow_windows() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for width in [720., 900.] {
		let tag = tag_of((width, 900.));
		let (mut cx, window, frame) = open_in(size(px(width), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		wait(&mut cx, window);
		let rest = foot_and_picture_h(&mut cx, window, &frame);
		fly_into(&mut cx, window, &frame, "t_bayes");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "whole-space")).is_some()).unwrap(), "Whole space shows when the camera is in close ({tag})");
		assert_eq!(foot_and_picture_h(&mut cx, window, &frame), rest, "the foot and the picture changed height when the camera flew into a topic ({tag})");
		click_and_settle(&mut cx, window, ctl("graph", "zoom-out"));
		wait(&mut cx, window);
		assert_eq!(foot_and_picture_h(&mut cx, window, &frame), rest, "the foot and the picture changed height when the camera zoomed out ({tag})");
		click_and_settle(&mut cx, window, ctl("graph", "whole-space"));
		wait(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "whole-space")).is_none()).unwrap(), "Whole space goes when the whole space shows ({tag})");
		assert_eq!(foot_and_picture_h(&mut cx, window, &frame), rest, "the foot and the picture changed height when Whole space went ({tag})");
		let key_h = cx.update(|cx| f32::from(cx.look().tokens.size.key));
		if width < 800. {
			assert!(f32::from(rest.0) > 2. * key_h, "the foot of a narrow window holds its keys on more than one line ({tag})");
		}
		headless::save_picture(&mut cx, window, &format!("graph-foot-{tag}"));
	}
}

#[test]
fn the_foot_grows_a_line_with_an_ease_when_the_window_narrows() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	hide_sidebar(&mut cx, window);
	fly_into(&mut cx, window, &frame, "t_bayes");
	let places = |cx: &mut HeadlessAppContext| -> (Bounds<Pixels>, Bounds<Pixels>) {
		cx.update_window(window, |_, window, _| (window.find(ctl("graph", "zoom-in")).bounds(), window.find(ctl("graph", "all-spaces")).bounds())).unwrap()
	};
	let (zoom_wide, line_wide) = places(&mut cx);
	assert!((zoom_wide.top() - line_wide.top()).abs() <= px(1.), "on a wide window the zoom keys share the foot's line: {zoom_wide:?}, {line_wide:?}");

	resize(&mut cx, window, 720., 900.);
	let (zoom_first, line_first) = places(&mut cx);
	assert!((zoom_first.top() - zoom_wide.top()).abs() <= px(1.), "the zoom keys jumped when the window narrowed: from {zoom_wide:?} to {zoom_first:?}");
	assert!((line_first.top() - line_wide.top()).abs() <= px(1.), "the foot's line jumped when the window narrowed: from {line_wide:?} to {line_first:?}");

	let half = cx.update(|cx| cx.look().moves.glide.length) / 2;
	cx.background_executor.advance_clock(half);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let (zoom_mid, line_mid) = places(&mut cx);
	wait(&mut cx, window);
	let (zoom_end, line_end) = places(&mut cx);
	let key_h = cx.update(|cx| cx.look().tokens.size.key);
	assert!(line_end.top() <= line_wide.top() - key_h, "the zoom keys did not take a line of their own: the line above is at {line_end:?}");
	assert!(line_mid.top() < line_wide.top() - px(4.) && line_mid.top() > line_end.top() + px(4.), "the line above did not rise with an ease: {line_wide:?}, then {line_mid:?}, then {line_end:?}");
	for zoom in [zoom_mid, zoom_end] {
		assert!((zoom.top() - zoom_wide.top()).abs() <= px(1.), "the zoom keys left the window's foot on the way: {zoom:?}, first {zoom_wide:?}");
	}
	headless::save_picture(&mut cx, window, "graph-foot-narrowed-720x900");
}

/// The sky is laid out again for a new window shape, so a view zoomed in by hand keeps the topic it
/// was on, never the same spot of a sky that has moved.
#[test]
fn zoomed_in_the_camera_keeps_its_topic_when_the_window_narrows() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	fly_into(&mut cx, window, &frame, "t_bayes");
	resize(&mut cx, window, 720., 900.);
	wait(&mut cx, window);
	let (spot, _) = topic_on_screen(&mut cx, &frame, "t_bayes");
	let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
	assert!(canvas.contains(&spot), "the topic the camera was in on left the view when the window narrowed: at {spot:?}, the picture {canvas:?}");
	headless::save_picture(&mut cx, window, "graph-zoomed-narrowed-720x900");
}

/// The fixture with its first `n` topics alone.
pub(super) fn first_topics(n: usize) -> GraphData {
	let mut data = populated_graph_fixture();
	data.topics.truncate(n);
	let kept: HashSet<_> = data.topics.iter().map(|topic| topic.id.clone()).collect();
	data.facts.retain(|fact| fact.topic_id.as_ref().is_some_and(|id| kept.contains(id)));
	data.topic_links.retain(|link| kept.contains(&link.from) && kept.contains(&link.to));
	data
}

/// Saved places for topics land, each a share of the picture's width and height.
pub(super) fn place_topics(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, places: &[(&str, [f32; 2])]) {
	let layout: HashMap<String, [f32; 2]> = places.iter().map(|(id, at)| ((*id).to_owned(), *at)).collect();
	cx.update(|cx| {
		frame.read(cx).graph().clone().update(cx, |g, cx| {
			let topics = g.data.ready().expect("the fixture is read").topics.clone();
			g.land_layout(g.layout_read_at(), layout, &topics);
			cx.notify();
		});
	});
	wait(cx, window);
}

/// The camera, the frame it looks through, and where the topic's middle is in the picture.
fn view_of(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str) -> (Cam, CamFrame, (f32, f32)) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("the Graph drew a scene");
		let k = s.sky.cluster(topic_id).expect("the topic is drawn");
		(g.cam.unwrap_or_else(|| home_cam(s.frame)), s.frame, (k.cx, k.cy))
	})
}

fn pick(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, topic_id: Option<&str>) {
	let topic_id = topic_id.map(|id| id.to_owned().into());
	cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.pick_topic(topic_id, cx)));
	wait(cx, window);
}

/// A second topic landing moves the first aside while the picture keeps its size. The camera stays
/// on the first, whether its panel is open or the learner zoomed in by hand.
#[test]
fn zoomed_in_the_camera_keeps_its_topic_when_a_new_topic_lands() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for picked in [true, false] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		let graph = cx.update(|cx| frame.read(cx).graph().clone());
		cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), first_topics(1), cx)));
		hide_sidebar(&mut cx, window);
		wait(&mut cx, window);
		if picked {
			pick(&mut cx, window, &frame, Some("t_basics"));
		} else {
			fly_into(&mut cx, window, &frame, "t_basics");
		}
		let (_, frame_before, at_before) = view_of(&mut cx, &frame, "t_basics");
		let (spot_before, _) = topic_on_screen(&mut cx, &frame, "t_basics");

		cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(first_topics(2), Vec::new(), cx)));
		wait(&mut cx, window);
		let (cam, frame_after, at_after) = view_of(&mut cx, &frame, "t_basics");
		assert_eq!(frame_before, frame_after, "the picture changed size, so this checks nothing (picked: {picked})");
		assert!((at_after.0 - at_before.0).hypot(at_after.1 - at_before.1) > 10., "the topic did not move, so this checks nothing (picked: {picked})");
		if picked {
			assert_picked_cluster_in_room(&mut cx, &frame, "t_basics", "a new topic landed");
			// The view is the one a pick flies to in the new picture.
			pick(&mut cx, window, &frame, None);
			pick(&mut cx, window, &frame, Some("t_basics"));
			let (fresh, ..) = view_of(&mut cx, &frame, "t_basics");
			assert!((cam.z - fresh.z).abs() < 0.01 && (cam.x - fresh.x).abs() < 1. && (cam.y - fresh.y).abs() < 1., "the camera stayed at {cam:?} when its topic moved, a pick there gives {fresh:?}");
		} else {
			let (spot, _) = topic_on_screen(&mut cx, &frame, "t_basics");
			let moved = f32::from(spot.x - spot_before.x).hypot(f32::from(spot.y - spot_before.y));
			assert!(moved < 4., "the topic the learner zoomed in to moved {moved:.0} points on screen");
		}
	}
}

/// The topic a view zoomed in by hand is on leaves the graph: the nearest topic still there keeps
/// its place in the picture.
#[test]
fn zoomed_in_by_hand_the_camera_keeps_the_nearest_topic_left_when_its_own_is_gone() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), first_topics(2), cx)));
	hide_sidebar(&mut cx, window);
	wait(&mut cx, window);
	fly_into(&mut cx, window, &frame, "t_bayes");
	let (cam_before, frame_before, at_before) = view_of(&mut cx, &frame, "t_basics");

	cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(first_topics(1), Vec::new(), cx)));
	wait(&mut cx, window);
	let (cam, frame_after, at_after) = view_of(&mut cx, &frame, "t_basics");
	let z_max = cx.update(|cx| graph.read(cx).last_scene.borrow().as_ref().expect("the Graph drew a scene").top_zoom());
	let kept = clamp_cam(kept_view(cam_before, (frame_before, frame_after), (at_before, at_after)), frame_after, z_max);
	assert!((kept.x - cam_before.x).hypot(kept.y - cam_before.y) > 10., "the topic that is left did not move, so this checks nothing");
	assert!((cam.x - kept.x).abs() < 1. && (cam.y - kept.y).abs() < 1., "the view is at {cam:?}, and beside the topic that is left it is {kept:?}");
}

/// The topic whose panel is open leaves the graph: the camera flies back to the whole space, never
/// staying on the empty spot. A view the learner has zoomed by hand since keeps its zoom.
#[test]
fn the_camera_goes_back_to_the_whole_space_when_the_open_topic_is_gone() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for (gone_by, by_hand) in [("a new grouping", false), ("a new grouping", true), ("the delete of its last fact", false)] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		let graph = cx.update(|cx| frame.read(cx).graph().clone());
		if gone_by == "a new grouping" {
			pick(&mut cx, window, &frame, Some("t_bayes"));
			if by_hand {
				cx.update(|cx| graph.update(cx, |g, cx| g.zoom_out(cx)));
				wait(&mut cx, window);
			}
		} else {
			cx.update(|cx| {
				graph.update(cx, |g, cx| {
					g.set_fixture(Some(SPACE_ID.into()), regrouped(true), cx);
					g.pick_fact("f_prior".into(), cx);
				});
			});
			wait(&mut cx, window);
		}
		let (before, ..) = view_of(&mut cx, &frame, "t_bayes");
		assert!(zoomed(before), "the camera is not close to the topic, so this checks nothing ({gone_by}, by hand: {by_hand})");

		if gone_by == "a new grouping" {
			cx.update(|cx| graph.update(cx, |g, cx| g.land_fixture(regrouped(false), Vec::new(), cx)));
		} else {
			click_and_settle(&mut cx, window, ctl("graph", "delete-fact"));
			click_and_settle(&mut cx, window, ctl("graph", "delete-confirm"));
		}
		wait(&mut cx, window);
		assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), None, "the panel of a topic that is gone is still open ({gone_by})");
		let (after, sky, _) = view_of(&mut cx, &frame, "t_rv");
		if by_hand {
			assert!((after.z - before.z).abs() < 0.01, "the view the learner zoomed went from {before:?} to {after:?}");
		} else {
			let home = home_cam(sky);
			assert!((after.z - home.z).abs() < 0.01 && (after.x - home.x).abs() < 1. && (after.y - home.y).abs() < 1., "after {gone_by} the camera is at {after:?}, not at the whole space, {home:?}");
		}
	}
}

/// Opens the sample space's Graph with the keys in its picture.
fn open_with_keys() -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let keys = cx.update(|cx| frame.read(cx).graph().read(cx).keys.clone());
	cx.update_window(window, |_, window, cx| keys.focus(window, cx)).unwrap();
	wait(&mut cx, window);
	(cx, window, frame)
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	wait(cx, window);
}

/// The topic the keys are on, and the one whose panel is open.
fn keyed_and_open(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> (Option<String>, Option<String>) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.keyed_topic.as_ref().map(ToString::to_string), g.selected_topic.as_ref().map(ToString::to_string))
	})
}

/// Zoomed in beside an open panel, an arrow to a topic out of sight brings it into the free room at
/// the same zoom. The whole view stays where it is.
#[test]
fn an_arrow_brings_a_topic_out_of_sight_into_the_zoomed_view() {
	let (mut cx, window, frame) = open_with_keys();
	let (whole, ..) = view_of(&mut cx, &frame, "t_basics");
	press(&mut cx, window, "right");
	press(&mut cx, window, "left");
	assert_eq!(view_of(&mut cx, &frame, "t_basics").0, whole, "an arrow moved the whole view");
	press(&mut cx, window, "enter");
	let (_, open) = keyed_and_open(&mut cx, &frame);
	assert!(open.is_some(), "Enter opened no topic");

	let mut brought_in = 0;
	for _ in 0..3 {
		let (before, ..) = view_of(&mut cx, &frame, "t_basics");
		press(&mut cx, window, "right");
		let (keyed, still_open) = keyed_and_open(&mut cx, &frame);
		assert_eq!(still_open, open, "an arrow changed the open topic");
		let keyed = keyed.expect("the arrow reached a topic");
		let (after, sky, (x, y)) = view_of(&mut cx, &frame, &keyed);
		let shows = |cam: Cam| {
			let view = view_rect(cam, sky, 0.);
			(view.x0..view.x1).contains(&x) && (view.y0..view.y1).contains(&y)
		};
		assert!(shows(after), "the keys are on {keyed}, out of sight of {after:?}");
		assert!((after.z - before.z).abs() < 0.001, "an arrow zoomed from {} to {}", before.z, after.z);
		brought_in += usize::from(!shows(before));
	}
	assert!(brought_in > 0, "every topic was in sight already, so this checks nothing");
}

/// The keys go on from the topic opened last, whatever opened it: Enter closes it again.
#[test]
fn enter_closes_a_topic_that_a_click_opened_after_an_arrow() {
	let (mut cx, window, frame) = open_with_keys();
	for fact in [false, true] {
		press(&mut cx, window, "left");
		assert_ne!(keyed_and_open(&mut cx, &frame).0.as_deref(), Some("t_clt"), "the arrow stands on the topic to open, so this checks nothing");
		if fact {
			cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.pick_fact("f_clt".into(), cx)));
			wait(&mut cx, window);
		} else {
			pick(&mut cx, window, &frame, Some("t_clt"));
		}
		assert_eq!(keyed_and_open(&mut cx, &frame).1.as_deref(), Some("t_clt"));
		press(&mut cx, window, "enter");
		assert_eq!(keyed_and_open(&mut cx, &frame).1, None, "Enter opened another topic instead of closing the open one (a fact opened it: {fact})");
	}
}

/// Reset layout sends a topic dragged far away back to its place, and the camera goes with it.
#[test]
fn reset_layout_takes_the_camera_along_with_its_topic() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for picked in [true, false] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		hide_sidebar(&mut cx, window);
		wait(&mut cx, window);
		let (_, sky, home) = view_of(&mut cx, &frame, "t_bayes");
		let far = |at: f32, full: f32| if at < full / 2. { 1. } else { 0. };
		place_topics(&mut cx, window, &frame, &[("t_bayes", [far(home.0, sky.sky_w), far(home.1, sky.sky_h)])]);
		if picked {
			pick(&mut cx, window, &frame, Some("t_bayes"));
		} else {
			fly_into(&mut cx, window, &frame, "t_bayes");
		}
		assert_picked_cluster_in_room(&mut cx, &frame, "t_bayes", &format!("dragged away (picked: {picked})"));

		cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.reset_layout(cx)));
		wait(&mut cx, window);
		wait(&mut cx, window);
		let (_, _, back) = view_of(&mut cx, &frame, "t_bayes");
		assert!((back.0 - home.0).hypot(back.1 - home.1) < 2., "Reset layout left the topic at {back:?}, not {home:?} (picked: {picked})");
		assert_picked_cluster_in_room(&mut cx, &frame, "t_bayes", &format!("after Reset layout (picked: {picked})"));
	}
}

/// Reset layout under an open panel moves the topics. Closing the panel then goes back to the topic
/// the learner had zoomed in to, not to the spot it stood on.
#[test]
fn closing_a_panel_after_reset_layout_goes_back_to_the_topic_zoomed_in_to() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	hide_sidebar(&mut cx, window);
	wait(&mut cx, window);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	// The topic nearest the middle of the sky, where no edge pushes the view aside.
	let (topic, other) = cx.update(|cx| {
		let scene = graph.read(cx).last_scene.borrow();
		let sky = &scene.as_ref().expect("the Graph drew a scene").sky;
		let off = |k: &Cluster| (k.cx - sky.width / 2.).hypot(k.cy - sky.height / 2.);
		let topic = sky.clusters.iter().min_by(|a, b| off(a).total_cmp(&off(b))).expect("the fixture has topics").topic_id.clone();
		let other = sky.clusters.iter().find(|k| k.topic_id != topic).expect("the fixture has a second topic").topic_id.clone();
		(topic, other)
	});
	let apart = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
	let (_, sky, home) = view_of(&mut cx, &frame, &topic);
	let aside = |at: f32, full: f32| if at < full / 2. { 0.7 } else { 0.3 };
	place_topics(&mut cx, window, &frame, &[(topic.as_str(), [aside(home.0, sky.sky_w), aside(home.1, sky.sky_h)])]);
	let (_, _, moved) = view_of(&mut cx, &frame, &topic);
	assert!(apart(moved, home) > 50., "the topic hardly left its place, so this checks nothing");
	cx.update(|cx| {
		graph.update(cx, |g, cx| {
			let top = g.last_scene.borrow().as_ref().expect("the Graph drew a scene").top_zoom();
			g.cam = Some(Cam { z: top, x: moved.0, y: moved.1 });
			cx.notify();
		});
	});
	wait(&mut cx, window);
	let (before, ..) = view_of(&mut cx, &frame, &topic);

	pick(&mut cx, window, &frame, Some(&other));
	cx.update(|cx| graph.update(cx, |g, cx| g.reset_layout(cx)));
	wait(&mut cx, window);
	wait(&mut cx, window);
	pick(&mut cx, window, &frame, None);
	let (after, _, back) = view_of(&mut cx, &frame, &topic);
	assert!(apart(back, home) < 2., "Reset layout left the topic at {back:?}, not {home:?}");
	assert!((after.z - before.z).abs() < 0.01, "closing the panel zoomed from {} to {}", before.z, after.z);
	assert!(apart((after.x, after.y), back) < 2., "closing the panel went to {after:?}, but the topic the learner was on is at {back:?}");
}

/// A long file name on the key to a fact's source, and a long error under the keys, leave the fact's
/// and the topic's own name room to be read, under the picture and in its place, at the usual and
/// the largest text size.
#[test]
fn a_long_file_name_or_error_never_squeezes_a_panels_name() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let error = "Couldn't open the file. It may have been moved or renamed since its facts were read, so add it to the space again.";
	for (shape, scale) in [((860., 900.), 1.), ((1100., 440.), 1.), ((860., 900.), TEXT_SIZES[TEXT_SIZES.len() - 1])] {
		let (width, height) = shape;
		let tag = format!("{} at {scale}", tag_of(shape));
		let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), place.clone());
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(scale, cx)));
		hide_sidebar(&mut cx, window);
		let graph = cx.update(|cx| frame.read(cx).graph().clone());
		let mut data = populated_graph_fixture();
		let sources = &mut data.snapshot.as_mut().expect("the fixture has a snapshot").file_sources;
		sources.insert("src_notes".to_owned(), format!("/notes/{}.pdf", "lecture on counting ".repeat(5).trim_end()));
		cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), data, cx)));
		settle(&mut cx, window);

		for fact in [true, false] {
			cx.update(|cx| {
				graph.update(cx, |g, cx| {
					if fact { g.pick_fact("f_union".into(), cx) } else { g.pick_topic(Some("t_bayes".into()), cx) }
					g.source_error = Some(error.into());
					cx.notify();
				});
			});
			wait(&mut cx, window);
			let name = if fact { "fact-name" } else { "topic-name" };
			let (named, key) = cx
				.update_window(window, |_, window, _| {
					let named = window.find(ElementId::Name(format!("txt:graph:{name}").into())).bounds();
					(named, window.try_find(ctl("graph", "source-fact")).map(|key| key.bounds()))
				})
				.unwrap();
			assert!(named.size.width >= px(220.), "the {name} is squeezed to {:?} ({tag})", named.size.width);
			if let Some(key) = key.filter(|_| fact) {
				assert!(key.size.width <= px(340.), "the source key is {:?} wide ({tag})", key.size.width);
				assert!(named.right() <= key.left() || named.bottom() <= key.top(), "the source key {key:?} lies over the fact's name {named:?} ({tag})");
			}
			if scale == 1. {
				check_settled(&mut cx, window, &frame, Width::of(px(width)), "graph-long-names");
			}
		}
	}
}

/// The next fact or topic opens at its name, however far down the panel before it was scrolled,
/// and one that only grows by its folded chips stays where it is read.
#[test]
fn the_next_fact_or_topic_opens_at_its_name() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(720.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	hide_sidebar(&mut cx, window);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let mut data = populated_graph_fixture();
	for fact in &mut data.facts {
		fact.statement = "A statement that goes on for many lines. ".repeat(40).into();
	}
	for topic in &mut data.topics {
		topic.name = format!("{} {}", topic.name, "and all that follows from it ".repeat(20)).into();
	}
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), data, cx)));
	settle(&mut cx, window);

	for (pane, name, first, second) in [("fact-pane", "fact-name", "f_axioms", "f_union"), ("topic-pane", "topic-name", "t_bayes", "t_basics")] {
		let pane = reg(&format!("scroll:graph:{pane}"));
		let open = |cx: &mut HeadlessAppContext, id: &str| {
			cx.update(|cx| graph.update(cx, |g, cx| if name == "fact-name" { g.pick_fact(id.to_owned().into(), cx) } else { g.pick_topic(Some(id.to_owned().into()), cx) }));
			wait(cx, window);
		};
		let name_from_top = |cx: &mut HeadlessAppContext| {
			cx.update_window(window, |_, window, _| window.find(ElementId::Name(format!("txt:graph:{name}").into())).bounds().top() - window.find(pane.clone()).bounds().top()).unwrap()
		};
		open(&mut cx, first);
		let at_rest = name_from_top(&mut cx);
		cx.update_window(window, |_, window, cx| window.scroll(pane.clone(), ScrollDelta::Pixels(point(px(0.), px(-4000.))), cx)).unwrap();
		settle(&mut cx, window);
		let scrolled = name_from_top(&mut cx);
		assert!(scrolled < at_rest - px(40.), "the panel of {first} did not scroll: {scrolled:?}");
		cx.update(|cx| {
			graph.update(cx, |g, cx| {
				g.links_expanded = true;
				cx.notify();
			})
		});
		wait(&mut cx, window);
		assert_eq!(name_from_top(&mut cx), scrolled, "the panel of {first} lost its place");
		open(&mut cx, second);
		assert_eq!(name_from_top(&mut cx), at_rest, "the panel of {second} opened partway down");
	}
}
