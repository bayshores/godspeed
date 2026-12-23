//! All spaces at the four window shapes and the short rooms: the foot's key widens the Graph to
//! every open space and Unsorted (the facts in no space) last, the open space holding still on the
//! frame the change lands, and back; leaving the Graph turns it off.

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, point, px, size};
use gs_base::clock;
use gs_core::study::progress::TopicStatus;

use super::reach::click_in_sight;
use super::screens_graph::{ans, assert_picked_cluster_in_room, check_settled, fact, populated_graph_fixture, prepare_space_graph, ungrouped};
use super::screens_graph_feel::stars;
use super::screens_graph_shapes::{SHAPES, SHORT, first_topics, fly_into, place_topics, tag_of, topic_on_screen, wait};
use super::screens_magnified::{down, scroll, send, to, up};
use super::screens_space_sky::sky_data;
use super::{click_and_settle, frames_asked_at_rest, open_in, settle, step_frame, ticked, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::graph::GraphModel;
use crate::pages::graph_camera::FLIGHT_MS;
use crate::pages::graph_spaces::Spaces;
use crate::pages::{Place, SpacePage};
use crate::derive::graph::home_cam;
use crate::derive::graph_layout::fit_spaces;
use crate::records::graph::{GraphData, GraphTopicRecord};
use crate::records::graph_spaces::join_spaces;
use crate::records::space_study::Outcome;

const SPACE_ID: &str = "spc_prob";

/// The id the service gives every space's topic of facts not yet grouped.
const LOOSE: &str = "ungrouped";

fn topic(id: &str, name: &str, members: &[&str], column: i32) -> GraphTopicRecord {
	GraphTopicRecord { id: id.into(), name: name.into(), members: members.iter().map(|m| (*m).into()).collect(), ungrouped: id == LOOSE, column, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, partial: 0, answered: 0, sure_misses: 0 }
}

/// A small graph of the space `scope` whose topics are `(id, name, facts)`.
fn small_space(scope: Option<&str>, topics: &[(&str, &str, &[&str])]) -> GraphData {
	let now = Some(clock::now_ms());
	let mut facts = Vec::new();
	for (tid, _, members) in topics {
		for (at, id) in members.iter().enumerate() {
			let answers = if at % 2 == 0 { vec![ans(Outcome::Right, now, Some(4))] } else { Vec::new() };
			facts.push(fact(id, tid, &id.replace('_', " "), "Holds.", "chat_x", at % 3 != 2, answers));
		}
	}
	let topics = topics.iter().enumerate().map(|(at, (id, name, members))| topic(id, name, members, at as i32)).collect();
	GraphData { scope: scope.map(Into::into), topics, facts, min_facts_for_topics: 10, ..GraphData::default() }
}

/// The probability space with Linear algebra and Unsorted beside it, as All spaces reads them.
fn all_spaces_fixture() -> GraphData {
	join_spaces(Some(SPACE_ID.into()), [vec![populated_graph_fixture()], other_spaces()].concat())
}

/// The spaces All spaces reads after the probability space.
fn other_spaces() -> Vec<GraphData> {
	let linear = small_space(
		Some("spc_lin"),
		&[("la_vec", "Vectors", &["la_span", "la_basis", "la_dim", "la_indep"]), ("la_mat", "Matrices", &["la_mult", "la_inverse", "la_rank"]), ("la_eig", "Eigenvalues", &["la_charpoly", "la_diag"])],
	);
	let loose = small_space(None, &[("ns_notes", "Reading notes", &["ns_skim", "ns_recall", "ns_space"])]);
	// Spanish, between the two in the tabs, has no facts yet.
	let spanish = GraphData { scope: Some("spc_span".into()), ..GraphData::default() };
	vec![spanish, linear, loose]
}

fn graph_spaces(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Spaces {
	cx.update(|cx| frame.read(cx).graph().read(cx).spaces)
}

/// `data` lands, and the first frame that draws it is drawn with the clock held, before any flight.
fn land(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, data: GraphData) {
	land_missing(cx, window, frame, data, Vec::new());
}

/// `data` lands without the spaces in `unread`, whose read failed.
fn land_missing(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, data: GraphData, unread: Vec<Option<SharedString>>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.land_fixture(data, unread, cx));
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// The open space's topic `t_bayes` sits where it sat, within half a point.
fn holds_still(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, before: gpui_kit::Point<gpui_kit::Pixels>, what: &str) {
	let (now, _) = topic_on_screen(cx, frame, "t_bayes");
	let moved = f32::from(now.x - before.x).hypot(f32::from(now.y - before.y));
	assert!(moved < 0.5, "{what}: the open space's topic jumped {moved:.1} points");
}

#[test]
pub(super) fn all_spaces_widens_and_narrows_without_a_jump_at_every_shape() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	for shape in SHAPES.into_iter().chain(SHORT.map(|(shape, _)| shape)) {
		let class = Width::of(px(shape.0));
		let tag = tag_of(shape);
		let (mut cx, window, frame) = open_in(size(px(shape.0), px(shape.1)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-one-space");
		let (alone, _) = topic_on_screen(&mut cx, &frame, "t_bayes");

		click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
		assert_eq!(graph_spaces(&mut cx, &frame), Spaces::All, "the key turns All spaces on ({tag})");
		assert_eq!(ticked(&mut cx, window, ctl("graph", "all-spaces")), Some(true), "the key says All spaces is on ({tag})");
		land(&mut cx, window, &frame, all_spaces_fixture());
		holds_still(&mut cx, &frame, alone, &format!("widening, the first frame ({tag})"));
		check_settled(&mut cx, window, &frame, class, "graph-all-spaces");
		let blocks = cx.update(|cx| frame.read(cx).graph().read(cx).last_scene.borrow().as_ref().map(|scene| scene.sky.blocks.iter().map(|block| block.space.clone()).collect::<Vec<_>>()));
		let open_first_unsorted_last = Some(vec![Some(SPACE_ID.to_owned()), Some("spc_span".to_owned()), Some("spc_lin".to_owned()), None]);
		assert_eq!(blocks, open_first_unsorted_last, "the open space first, then Spanish and Linear algebra as in the tabs, then Unsorted ({tag})");
		headless::save_picture(&mut cx, window, &format!("graph-all-spaces-{tag}"));

		click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
		wait(&mut cx, window);
		assert_eq!(graph_spaces(&mut cx, &frame), Spaces::One, "after the flight back the open space is read alone ({tag})");
		assert_eq!(ticked(&mut cx, window, ctl("graph", "all-spaces")), Some(false), "the key says All spaces is off ({tag})");
		holds_still(&mut cx, &frame, alone, &format!("the flight back ({tag})"));
		land(&mut cx, window, &frame, populated_graph_fixture());
		holds_still(&mut cx, &frame, alone, &format!("narrowing, the first frame alone ({tag})"));
		check_settled(&mut cx, window, &frame, class, "graph-narrowed");
	}
}

/// Three spaces and Unsorted, each with facts in no topic yet, the third with nothing else.
fn loose_facts_fixture() -> GraphData {
	let mut open = populated_graph_fixture();
	let loose = small_space(Some(SPACE_ID), &[(LOOSE, "Ungrouped", &["p_loose_a", "p_loose_b"])]);
	open.topics.extend(loose.topics);
	open.facts.extend(loose.facts);
	let linear = small_space(Some("spc_lin"), &[("la_vec", "Vectors", &["la_span", "la_basis", "la_dim", "la_indep"]), (LOOSE, "Ungrouped", &["la_loose"])]);
	let biology = small_space(Some("spc_bio"), &[(LOOSE, "Ungrouped", &["bio_cell", "bio_gene"])]);
	let unsorted = small_space(None, &[(LOOSE, "Ungrouped", &["ns_skim", "ns_recall"])]);
	join_spaces(Some(SPACE_ID.into()), vec![open, linear, biology, unsorted])
}

#[test]
fn every_space_draws_its_loose_facts_and_a_pick_flies_to_its_space() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, loose_facts_fixture());
	wait(&mut cx, window);
	let (stars, facts) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let stars: std::collections::BTreeSet<String> = scene.as_ref().expect("the Graph drew a scene").sky.clusters.iter().flat_map(|k| k.stars.iter().map(|star| star.id.clone())).collect();
		let facts: std::collections::BTreeSet<String> = g.data.ready().expect("the data landed").facts.iter().map(|fact| fact.id.to_string()).collect();
		(stars, facts)
	});
	assert_eq!(stars, facts, "every fact the foot counts has its star");

	cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.pick_fact("bio_gene".into(), cx)));
	wait(&mut cx, window);
	let (topic, home) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let topic = g.selected_topic.clone().expect("the pick opens its topic");
		let home = g.data.ready().and_then(|data| data.home(&topic));
		(topic, home)
	});
	assert_eq!(home.as_deref(), Some("spc_bio"), "the pick opens Biology's own facts in no topic");
	assert_picked_cluster_in_room(&mut cx, &frame, &topic, "the pick flies to Biology");
}

/// Opens All spaces, starts the way back, and stops its flight with the wheel 100 ms in.
fn wheel_on_the_way_back() -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, Bounds<Pixels>) {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	cx.update_window(window, |_, window, cx| {
		window.click(ctl("graph", "all-spaces"), cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::Narrowing, "the key starts the way back");
	cx.background_executor.advance_clock(Duration::from_millis(100));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
	send(&mut cx, window, [scroll(canvas.center(), -80.)]);
	(cx, window, frame, canvas)
}

#[test]
fn a_wheel_on_the_way_back_still_lands_on_the_open_space() {
	let (mut cx, window, frame, canvas) = wheel_on_the_way_back();
	let picked = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone());
	// The wheel's zoom glides: it is nearly there after a tenth of a second.
	for _ in 0..12 {
		step_frame(&mut cx, window);
	}

	let (fading, _) = topic_on_screen(&mut cx, &frame, "la_vec");
	assert!(canvas.contains(&fading), "Linear algebra's Vectors is still in the picture");
	send(&mut cx, window, [down(fading), up(fading)]);
	assert_eq!(picked(&mut cx), None, "a space fading out takes no clicks");

	wait(&mut cx, window);
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::One, "the way back ends though the wheel stopped its flight");
	land(&mut cx, window, &frame, populated_graph_fixture());
	wait(&mut cx, window);
	let changing = cx.update(|cx| frame.read(cx).graph().read(cx).changing_spaces(cx.background_executor().now(), cx));
	assert!(!changing, "the foot shows its in-view line and Whole space again");
	let (bayes, _) = topic_on_screen(&mut cx, &frame, "t_bayes");
	assert!(canvas.contains(&bayes), "the open space's Bayes topic is in the picture");
	send(&mut cx, window, [down(bayes), up(bayes)]);
	assert_eq!(picked(&mut cx).as_deref(), Some("t_bayes"), "a topic of the open space opens");
}

/// A glide the wheel started runs in the picture being left, in its units: it stops as the open
/// space's picture lands, so the carried view does not jump.
#[test]
fn a_zoom_glide_still_running_as_the_open_space_lands_does_not_move_the_zoom() {
	let (mut cx, window, frame, canvas) = wheel_on_the_way_back();
	send(&mut cx, window, [scroll(canvas.center(), 120.)]);
	land(&mut cx, window, &frame, populated_graph_fixture());
	let zoom = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).graph().read(cx).cam.map(|c| c.z));
	let landed = zoom(&mut cx);
	for _ in 0..30 {
		step_frame(&mut cx, window);
	}
	assert_eq!(zoom(&mut cx), landed, "the zoom moved after the open space's picture landed");
}

#[test]
fn the_way_back_ends_on_the_frame_its_fade_ends() {
	let (mut cx, window, frame, _) = wheel_on_the_way_back();
	let began = cx.update(|cx| frame.read(cx).graph().read(cx).fade.map(|(began, _)| began)).expect("the other spaces fade out");
	let end = began + Duration::from_millis(FLIGHT_MS);
	let to = |cx: &mut HeadlessAppContext, at: Instant| {
		let now = cx.background_executor.now();
		cx.background_executor.advance_clock(at.saturating_duration_since(now));
	};

	to(&mut cx, end - Duration::from_millis(1));
	assert!(frames_asked_at_rest(&mut cx, window) > 0, "a frame is asked while the fade runs");
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::Narrowing);

	// The clock lands exactly on the fade's end: one frame, with no input, ends the way back.
	to(&mut cx, end);
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::One, "the way back waits for no input once the fade is over");
}

/// All spaces moves no topic, so a drag from one pans or does nothing and picks nothing: the
/// topic lets go of its press once the drag begins, as a key dragged off does.
#[test]
fn a_press_on_a_topic_that_turns_into_a_drag_lets_go() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	let side = f32::from(stars(&mut cx, window)[0].bounds.size.width);
	let squeezed = |cx: &mut HeadlessAppContext| stars(cx, window).iter().filter(|star| f32::from(star.bounds.size.width) < side - 1e-3).count();
	let (spot, _) = topic_on_screen(&mut cx, &frame, "t_bayes");
	send(&mut cx, window, [down(spot)]);
	wait(&mut cx, window);
	assert!(squeezed(&mut cx) > 0, "the pressed topic does not show its press");
	let off = spot + point(px(80.), px(0.));
	send(&mut cx, window, [to(off, true)]);
	wait(&mut cx, window);
	assert_eq!(squeezed(&mut cx), 0, "a topic still shows its press once the press turned into a drag");
	send(&mut cx, window, [up(off)]);
	wait(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.is_none()), "the drag picked the topic");
}

#[test]
fn an_open_space_with_no_facts_yet_is_named_in_all_spaces() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	let (names, spanish) = cx.update(|cx| {
		let f = frame.read(cx);
		let model = GraphModel::new(f.feed().read(cx), frame.clone(), f.graph().clone(), cx);
		let scene = f.graph().read(cx).last_scene.borrow().clone().expect("the picture is drawn");
		let spanish = scene.sky.blocks.iter().find(|block| block.space.as_deref() == Some("spc_span")).map(|block| block.clusters.is_empty());
		(model.space_names.iter().map(|name| name.name.to_string()).collect::<Vec<_>>(), spanish)
	});
	assert_eq!(names, ["Introduction to probability and statistical inference", "Spanish", "Linear algebra", "Unsorted"].map(str::to_owned), "every open space is named in the tabs' order");
	assert_eq!(spanish, Some(true), "Spanish has a place of its own, with no topics in it");
	headless::save_picture(&mut cx, window, "graph-all-spaces-empty-space-1440x900");
}

/// The read after a delete took the open space's last fact while All spaces was on: the other
/// spaces keep the stars' size they have without it, and the zoom ceiling is the normal one.
#[test]
fn the_open_space_emptied_while_all_spaces_is_on_leaves_the_others_as_they_are() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	let emptied = GraphData { scope: Some(SPACE_ID.into()), ..GraphData::default() };
	land(&mut cx, window, &frame, join_spaces(Some(SPACE_ID.into()), [vec![emptied], other_spaces()].concat()));
	wait(&mut cx, window);
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::All, "All spaces stays on while another space has facts");
	let scene = cx.update(|cx| frame.read(cx).graph().read(cx).last_scene.borrow().clone().expect("the picture is drawn"));
	assert!(scene.open_top == 0., "the empty open space sets a zoom ceiling of {}", scene.open_top);
	let with_facts: Vec<GraphData> = other_spaces().into_iter().filter(|part| !part.facts.is_empty()).collect();
	let (without, _) = fit_spaces(&join_spaces(Some("spc_lin".into()), with_facts), scene.frame.w, scene.frame.h);
	for id in ["la_vec", "ns_notes"] {
		let (r, alone_r) = (scene.sky.clusters[scene.sky.by_topic[id]].r, without.clusters[without.by_topic[id]].r);
		assert!((r - alone_r).abs() < 1e-3, "{id} is drawn {r} across beside the emptied open space and {alone_r} without it");
	}
	headless::save_picture(&mut cx, window, "graph-all-spaces-open-emptied-1440x900");
}

/// The first line over the picture, if any, as the page draws it.
fn error_line(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Option<String> {
	let drawn = cx.update_window(window, |_, window, _| window.try_find("txt:graph:error-0").is_some()).unwrap();
	let lines = cx.update(|cx| {
		let f = frame.read(cx);
		GraphModel::new(f.feed().read(cx), frame.clone(), f.graph().clone(), cx).errors
	});
	assert_eq!(drawn, !lines.is_empty(), "the lines the page holds are drawn");
	lines.first().map(ToString::to_string)
}

#[test]
fn a_space_all_spaces_cannot_read_is_named_and_none_read_turns_it_off() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);

	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	let read = join_spaces(Some(SPACE_ID.into()), vec![populated_graph_fixture()]);
	land_missing(&mut cx, window, &frame, read, vec![Some("spc_lin".into())]);
	wait(&mut cx, window);
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::All, "the spaces that were read show");
	assert_eq!(error_line(&mut cx, window, &frame).as_deref(), Some("Linear algebra could not be read, so it is not shown."));

	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	wait(&mut cx, window);
	land(&mut cx, window, &frame, populated_graph_fixture());
	wait(&mut cx, window);
	assert_eq!(error_line(&mut cx, window, &frame), None, "back on one space the line is gone");

	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land_missing(&mut cx, window, &frame, join_spaces(Some(SPACE_ID.into()), Vec::new()), vec![Some(SPACE_ID.into()), Some("spc_lin".into())]);
	wait(&mut cx, window);
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::One, "with nothing read the key turns off");
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().is_some_and(|data| data.blocks.is_empty())), "the open space stays drawn alone");
	assert!(error_line(&mut cx, window, &frame).is_some_and(|line| line.ends_with("could not be read, so it is not shown.")), "the line says why");
	// The open space is then read again alone, and the line still says why the key turned off.
	land(&mut cx, window, &frame, populated_graph_fixture());
	wait(&mut cx, window);
	assert!(error_line(&mut cx, window, &frame).is_some_and(|line| line.ends_with("could not be read, so it is not shown.")), "the open space's own read wiped the line that says why");
}

#[test]
fn a_delete_question_goes_when_its_fact_is_no_longer_drawn() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	cx.update(|cx| graph.update(cx, |g, cx| g.pick_fact("la_span".into(), cx)));
	wait(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "delete-fact"));
	let asked = cx.update(|cx| graph.read(cx).delete_ask.as_ref().map(|ask| ask.nodes.iter().map(|fact| fact.space.clone()).collect::<Vec<_>>()));
	assert_eq!(asked, Some(vec![Some("spc_lin".to_owned())]), "the question keeps the space the fact is in when asked");

	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	wait(&mut cx, window);
	land(&mut cx, window, &frame, populated_graph_fixture());
	wait(&mut cx, window);
	assert!(cx.update(|cx| graph.read(cx).delete_ask.is_none()), "a question about a fact no longer drawn goes with it, so Esc is never spent on it");
}

#[test]
pub(super) fn all_spaces_is_not_kept_past_the_graph() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);

	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(place, cx)));
	settle(&mut cx, window);
	let (spaces, wide) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		(g.spaces, g.data.ready().is_some_and(|data| !data.blocks.is_empty()))
	});
	assert_eq!((spaces, wide), (Spaces::One, false), "coming back, the Graph reads the open space alone");
}

/// The Graph left with All spaces on opens again on the whole of the open space, never at the small
/// size the space had among the others.
#[test]
fn left_from_all_spaces_the_open_space_is_whole_again() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| sky_data(clock::now_ms(), None), place.clone());
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);

	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.open_at(place, cx)));
	wait(&mut cx, window);
	assert_whole(&mut cx, &frame, false, "opened again");
}

/// All of the picture shows: the open space alone, or every space when `all`.
fn assert_whole(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, all: bool, what: &str) {
	let (cam, home) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		assert!(g.data.ready().is_some_and(|data| data.blocks.is_empty() != all && !data.facts.is_empty()), "{what}: the wrong spaces are drawn (all: {all})");
		let scene = g.last_scene.borrow();
		let home = home_cam(scene.as_ref().expect("the Graph drew a scene").frame);
		(g.cam.unwrap_or(home), home)
	});
	assert!((cam.z - home.z).abs() < 0.01 && (cam.x - home.x).abs() < 1. && (cam.y - home.y).abs() < 1., "{what}: the picture is not whole: {cam:?}, whole is {home:?}");
}

/// Escape pressed again while the camera flies back from all spaces still ends on the whole open space.
#[test]
fn escape_twice_in_all_spaces_ends_on_the_whole_open_space() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
	land(&mut cx, window, &frame, all_spaces_fixture());
	wait(&mut cx, window);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	for press in ["first", "second"] {
		let took = cx.update_window(window, |_, window, cx| graph.update(cx, |g, cx| g.escape(window, cx))).unwrap();
		assert!(took, "the {press} Escape did nothing");
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(100));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(graph_spaces(&mut cx, &frame), Spaces::Narrowing, "the {press} Escape is not on the way back");
	}
	wait(&mut cx, window);
	assert_eq!(graph_spaces(&mut cx, &frame), Spaces::One, "the way back ends");
	land(&mut cx, window, &frame, populated_graph_fixture());
	wait(&mut cx, window);
	assert_whole(&mut cx, &frame, false, "after Escape twice");
}

/// A panel open across a change between one space and all closes onto the whole picture: the view
/// it was opened from was a view of the other picture.
#[test]
fn a_panel_kept_across_all_spaces_closes_onto_the_whole_picture() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	// The last start has no topics yet, so its open fact gets one only as all spaces land.
	for (widens, grouped) in [(true, true), (false, true), (true, false)] {
		let what = format!("widens: {widens}, grouped: {grouped}");
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		let graph = cx.update(|cx| frame.read(cx).graph().clone());
		let open = if grouped { populated_graph_fixture() } else { ungrouped() };
		cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), open.clone(), cx)));
		wait(&mut cx, window);
		let all = join_spaces(Some(SPACE_ID.into()), [vec![open.clone()], other_spaces()].concat());
		if !widens {
			click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
			land(&mut cx, window, &frame, all.clone());
			wait(&mut cx, window);
		}
		cx.update(|cx| graph.update(cx, |g, cx| g.zoom_in(cx)));
		wait(&mut cx, window);
		cx.update(|cx| {
			graph.update(cx, |g, cx| if grouped { g.pick_topic(Some("t_bayes".into()), cx) } else { g.pick_fact("f_bayes".into(), cx) });
		});
		wait(&mut cx, window);

		click_and_settle(&mut cx, window, ctl("graph", "all-spaces"));
		wait(&mut cx, window);
		land(&mut cx, window, &frame, if widens { all } else { open });
		wait(&mut cx, window);
		assert!(cx.update(|cx| graph.read(cx).selected_topic.is_some()), "no panel is open under a topic ({what})");
		cx.update(|cx| graph.update(cx, |g, cx| g.close_panel(cx)));
		wait(&mut cx, window);
		assert_whole(&mut cx, &frame, widens, &what);
	}
}

/// Ungrouped is no topic: Find never matches its name, and the foot counts its facts alone, never
/// after "0 topics" or as "1 topic".
#[test]
fn the_foot_counts_facts_in_no_topic_alone() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let mut data = first_topics(1);
	let loose = small_space(Some(SPACE_ID), &[(LOOSE, "Ungrouped", &["p_loose_a", "p_loose_b"])]);
	data.topics.extend(loose.topics);
	data.facts.extend(loose.facts);
	// What the learner types, or None for a camera in close on the loose facts; what shows; what does not.
	let cases = [(Some("loose"), "match-facts-n", "match-topics-n"), (Some("group"), "no-match", "match-topics-n"), (None, "in-view-facts-n", "in-view-topics-n")];
	for (typed, shows, never) in cases {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), place.clone());
		cx.update(|cx| frame.read(cx).graph().clone().update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), data.clone(), cx)));
		wait(&mut cx, window);
		if let Some(word) = typed {
			click_in_sight(&mut cx, window, ctl("graph", "find"));
			wait(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.input(word, cx)).unwrap();
			cx.run_until_parked();
		} else {
			place_topics(&mut cx, window, &frame, &[("t_basics", [0., 0.]), (LOOSE, [1., 1.])]);
			fly_into(&mut cx, window, &frame, LOOSE);
		}
		wait(&mut cx, window);
		let mut drawn = |name: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("txt:graph:{name}").into())).is_some()).unwrap();
		assert!(drawn(shows), "{typed:?}: the foot does not show {shows}");
		assert!(!drawn(never), "{typed:?}: the foot shows {never} for facts in no topic");
	}
}
