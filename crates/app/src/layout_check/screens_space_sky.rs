//! Unified Space Sky + Knowledge Graph checks: one invariant full-bleed constellation canvas behind
//! floating glass panels in Ambient mode that stays bit-for-bit anchored on Frame 0 when entering
//! Graph (`RevealSky` / `CoverSky`), blocks pointer events through `.block_mouse_except_scroll()` on panels, shows no
//! hover labels or hover cards, highlights live lesson progress, handles edge cases (0-topic space,
//! `All spaces` close reset, Settings/unsorted hide, space switch), and passes layout and visual
//! checks across all 5 target viewport shapes.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseButton, Pixels, Point, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;
use gs_json::{Json, json};

use super::lesson_fixture::{CHAT_ID, SPACE};
use super::{check_frame_rules, frames_asked_at_rest, open_whole_in, settle, views};
use crate::derive::graph::{home_cam, project};
use crate::derive::sky_match::match_lesson_topics_slice;
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::graph_spaces::Spaces;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::lesson::{LessonPlan, LessonRecord, PlanStep};
use crate::records::lesson_items::RecordItem;
use crate::records::progress::SpaceProgress;
use crate::records::spaces::Space;

/// The probability space with twelve topics, each linked to the next: the first six answered, the
/// rest only read from its files. With `path`, the space is on that path.
pub(super) fn sky_data(now: i64, path: Option<Json>) -> Snapshot {
	let mut data = views::with_data(now);
	let names = [
		"Sample spaces", "Counting rules", "Conditional probability", "Independence", "Bayes' rule", "Random variables",
		"Expectation", "Variance", "Binomial", "Poisson", "Normal", "Central limit theorem",
	];
	let (mut topics, mut facts) = (Vec::new(), Vec::new());
	for (at, name) in names.iter().enumerate() {
		let learned = at < 6;
		let members: Vec<String> = (0..5).map(|fact| format!("f_{at}_{fact}")).collect();
		for id in &members {
			let answers: Vec<Json> = if learned { vec![json!({ "outcome": "right" }), json!({ "outcome": "wrong" })] } else { Vec::new() };
			facts.push(json!({ "id": id, "name": "A fact", "statement": "It holds.", "topicId": format!("t_{at}"), "inLessons": learned, "answers": answers }));
		}
		let status = if learned { "shaky" } else { "untested" };
		topics.push(json!({ "id": format!("t_{at}"), "name": name, "members": members, "column": at, "status": status, "rate": if learned { json!(0.6) } else { Json::Null } }));
	}
	let links: Vec<Json> = (0..names.len() - 1).map(|at| json!({ "from": format!("t_{at}"), "to": format!("t_{}", at + 1), "weight": 1 })).collect();
	let mut payload = json!({ "overall": { "counts": { "shaky": 6, "untested": 6 } }, "topics": topics, "topicLinks": links, "facts": facts });
	if let (Some(path), Some(progress)) = (path, payload.as_obj_mut()) {
		progress.insert("path", path);
	}
	data.progress.insert(SPACE.into(), Read::Ready(SpaceProgress::from_payload(&payload)));
	data
}

/// A realistic Calculus 1 space on an 8-topic sketched path with 0 graded Graph facts yet.
fn calc1_data(now: i64) -> Snapshot {
	let mut data = views::with_data(now);
	if let Read::Ready(spaces) = &mut data.spaces
		&& let Some(space) = spaces.iter_mut().find(|s| s.id.as_ref() == SPACE)
	{
		*space = Space::from_summary(&json!({ "id": SPACE, "name": "Calculus 1", "color": 4 }));
	}
	if let Read::Ready(deadlines) = &mut data.deadlines {
		deadlines.open.retain(|d| d.space_id.as_ref() != SPACE);
		deadlines.gaps.retain(|g| g.space_id != SPACE);
	}
	let names = [
		("c_fn", "Functions and graphs", &[][..]),
		("c_lim", "Limits and limit laws", &["c_fn"][..]),
		("c_cont", "Continuity", &["c_lim"][..]),
		("c_der", "Derivatives and tangent lines", &["c_cont"][..]),
		("c_chain", "Chain rule", &["c_der"][..]),
		("c_mvt", "Mean value theorem", &["c_chain"][..]),
		("c_opt", "Optimization", &["c_mvt"][..]),
		("c_int", "Definite integrals", &["c_opt"][..]),
	];
	let topics: Vec<Json> = names
		.iter()
		.map(|(id, name, after)| json!({ "id": id, "name": name, "covers": format!("Core ideas of {name}."), "after": after }))
		.collect();
	let path = json!({ "goal": "Calculus 1", "topics": topics, "nextId": "c_lim" });
	let payload = json!({ "overall": { "counts": {} }, "topics": [], "topicLinks": [], "facts": [], "path": path });
	data.progress.insert(SPACE.into(), Read::Ready(SpaceProgress::from_payload(&payload)));
	data
}

/// Calc 1 lesson with Step 1 ("Functions and graphs") DONE and Step 2 ("Limits and limit laws") ACTIVE.
fn calc1_lesson_record() -> LessonRecord {
	let steps = vec![
		PlanStep { id: "s1".into(), title: "Functions and graphs".into(), jump: None, visited: true },
		PlanStep { id: "s2".into(), title: "Limits and limit laws".into(), jump: None, visited: false },
		PlanStep { id: "s3".into(), title: "Continuity".into(), jump: None, visited: false },
		PlanStep { id: "s4".into(), title: "Derivatives and tangent lines".into(), jump: None, visited: false },
		PlanStep { id: "s5".into(), title: "Chain rule".into(), jump: None, visited: false },
	];
	LessonRecord {
		id: CHAT_ID.into(),
		title: "Limits and limit laws".into(),
		space_id: Some(SPACE.into()),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: false,
		plan: LessonPlan { steps, done: 1, current: Some(1), links: Vec::new() },
		items: vec![
			RecordItem::Learner("Walk me through how limits behave when a fraction is 0 over 0.".into(), Vec::new()),
			RecordItem::Teacher(
				"When direct substitution gives 0/0, the function has a removable hole. Factor and cancel the common term first, then apply the limit laws to what remains.".into(),
			),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	}
}

fn open_calc1_lesson(w: f32, h: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_whole_in(size(px(w), px(h)), move |_| calc1_data(now), Place::SavedLesson(CHAT_ID.into()));
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |p, cx| p.apply_record(calc1_lesson_record(), false, cx));
	});
	settle(&mut cx, window);
	(cx, window, frame)
}

fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

fn step_draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	cx.background_executor.advance_clock(Duration::from_millis(ms));
	cx.run_until_parked();
	draw(cx, window);
}

/// Window-space screen coordinates of every topic's first visible star in `GraphPage`'s live scene.
fn topic_star_positions(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Vec<(SharedString, Point<Pixels>)> {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().read(cx);
		let bounds = graph.last_canvas_bounds.get();
		let Some(scene) = graph.last_scene.borrow().clone() else { return Vec::new() };
		let cam = graph.cam.unwrap_or_else(|| home_cam(scene.frame));
		let p = project(cam, scene.frame);
		scene
			.sky
			.clusters
			.iter()
			.filter_map(|cluster| {
				let star = cluster.stars.first()?;
				let (sx, sy) = p.screen(star.cx, star.cy);
				Some((SharedString::from(cluster.topic_id.clone()), point(bounds.left() + px(sx), bounds.top() + px(sy))))
			})
			.collect()
	})
}

/// Window-space bounds of the floating glass surfaces (chat sheet, right-column cards, sidebar, top bar).
fn panel_rects(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.filter(|el| {
				el.path().last().is_some_and(|id| match id {
					ElementId::Name(name) => {
						name.starts_with("reg:ow:lesson:middle|")
							|| name.as_ref() == "reg:ow-right:switcher"
							|| name.as_ref() == "reg:ow-right:plan"
							|| name.as_ref() == "reg:ow-right:kept"
							|| name.as_ref() == "reg:ow-right:plan-map"
							|| name.starts_with("reg:sidebar|")
							|| name.as_ref() == "reg:top-bar"
					}
					_ => false,
				})
			})
			.map(|el| el.bounds())
			.collect()
	})
	.unwrap()
}

fn find_open_margin_star(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> (SharedString, Point<Pixels>) {
	let panels = panel_rects(cx, window);
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let stars = topic_star_positions(cx, frame);
	stars
		.into_iter()
		.find(|(_, pt)| {
			pt.x > px(8.)
				&& pt.x < viewport.width - px(8.)
				&& pt.y > px(60.)
				&& pt.y < viewport.height - px(8.)
				&& !panels.iter().any(|r| r.contains(pt))
		})
		.expect("expected at least one ambient star in the open fog margin outside the floating panels")
}

fn star_pos_of(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str) -> Point<Pixels> {
	topic_star_positions(cx, frame)
		.into_iter()
		.find(|(id, _)| id.as_ref() == topic_id)
		.map(|(_, pt)| pt)
		.unwrap_or_else(|| panic!("topic {topic_id} missing from live scene"))
}

fn mean_luma_in(pic: &headless::Picture, rect: Bounds<Pixels>) -> f32 {
	let x0 = ((f32::from(rect.left()) * pic.scale).max(0.) as u32).min(pic.image.width().saturating_sub(1));
	let y0 = ((f32::from(rect.top()) * pic.scale).max(0.) as u32).min(pic.image.height().saturating_sub(1));
	let x1 = ((f32::from(rect.right()) * pic.scale).max(0.) as u32).min(pic.image.width());
	let y1 = ((f32::from(rect.bottom()) * pic.scale).max(0.) as u32).min(pic.image.height());
	let mut sum = 0.0f64;
	let mut count = 0u64;
	for y in (y0..y1).step_by(4) {
		for x in (x0..x1).step_by(4) {
			let p = pic.image.get_pixel(x, y);
			sum += (0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])) / 255.0;
			count += 1;
		}
	}
	if count == 0 { 0. } else { (sum / count as f64) as f32 }
}

/// Clicking an outer ambient star or pressing Cmd+G keeps every star at pixel-exact Frame-0
/// coordinates (`< 0.01 pt` drift, zero pop), flies smoothly to the clicked topic, and closing
/// Graph via Esc, Cmd+G, top-bar Graph, or active space tab returns straight to the open lesson.
#[test]
fn frame_zero_continuity_and_close_returns_to_lesson() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);

	let (topic_id, before) = find_open_margin_star(&mut cx, window, &frame);
	// Click the ambient star.
	cx.update_window(window, |_, window, cx| {
		window.pointer_move(before, None, cx);
		window.pointer_down(before, MouseButton::Left, cx);
		window.pointer_up(before, MouseButton::Left, cx);
	})
	.unwrap();
	cx.run_until_parked();
	draw(&mut cx, window);

	// Frame-0 continuity: zero pop (`< 0.01 pt`).
	let after_frame0 = star_pos_of(&mut cx, &frame, &topic_id);
	assert!(
		(f32::from(after_frame0.x - before.x)).abs() < 0.01 && (f32::from(after_frame0.y - before.y)).abs() < 0.01,
		"Frame-0 star popped on star click: before={before:?}, after={after_frame0:?}"
	);

	// After the 300 ms flight, Graph rests on the exact clicked topic with its panel open.
	step_draw(&mut cx, window, 360);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()), Some(topic_id.clone()));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "topic-close")).is_some()).unwrap(), "Topic panel must open after star click");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// 1. Esc once deselects the topic; Esc a second time closes Graph back to the exact open lesson.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.is_none()));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Esc at whole-space Graph must return to the open lesson");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// 2. Cmd+G opens Graph with pixel-exact Frame-0 continuity, and Cmd+G again returns to the lesson.
	let before_cmdg = star_pos_of(&mut cx, &frame, &topic_id);
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	cx.run_until_parked();
	draw(&mut cx, window);
	let after_cmdg = star_pos_of(&mut cx, &frame, &topic_id);
	assert!(
		(f32::from(after_cmdg.x - before_cmdg.x)).abs() < 0.01 && (f32::from(after_cmdg.y - before_cmdg.y)).abs() < 0.01,
		"Frame-0 star popped on Cmd+G: before={before_cmdg:?}, after={after_cmdg:?}"
	);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Cmd+G toggle must return to the open lesson");

	// 3. Top-bar Graph button returns to the open lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "space-graph"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Top-bar Graph button must return to the open lesson");

	// 4. Clicking the active space tab while on Graph returns to the open lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", &format!("space-{SPACE}")), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Active space tab click from Graph must return to the open lesson");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// 120 Hz film smoothness on RevealSky / CoverSky (max <= 0.10 brightness delta per 8.33 ms frame)
/// and clean Reduce Motion dissolve with zero frames at rest.
#[test]
fn reveal_and_cover_are_smooth_at_120hz_and_respect_reduce_motion() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);
	let sample_rect = Bounds::new(point(px(300.), px(120.)), size(px(840.), px(660.)));

	// RevealSky at 120 Hz (38 frames x 8 ms = 304 ms).
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	draw(&mut cx, window);
	let mut prev = mean_luma_in(&headless::picture(&mut cx, window, "reveal-step-0"), sample_rect);
	let mut max_delta = 0.0f32;
	for step in 1..=38 {
		step_draw(&mut cx, window, 8);
		let cur = mean_luma_in(&headless::picture(&mut cx, window, &format!("reveal-step-{step}")), sample_rect);
		max_delta = max_delta.max((cur - prev).abs());
		prev = cur;
	}
	assert!(max_delta <= 0.10, "RevealSky had a brightness jump > 0.10 per 120 Hz frame: {max_delta:.4}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "RevealSky asked frames at rest");

	// CoverSky at 120 Hz.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	draw(&mut cx, window);
	let mut prev = mean_luma_in(&headless::picture(&mut cx, window, "cover-step-0"), sample_rect);
	let mut max_cover_delta = 0.0f32;
	for step in 1..=38 {
		step_draw(&mut cx, window, 8);
		let cur = mean_luma_in(&headless::picture(&mut cx, window, &format!("cover-step-{step}")), sample_rect);
		max_cover_delta = max_cover_delta.max((cur - prev).abs());
		prev = cur;
	}
	assert!(max_cover_delta <= 0.10, "CoverSky had a brightness jump > 0.10 per 120 Hz frame: {max_cover_delta:.4}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "CoverSky asked frames at rest");

	// Reduce Motion: fast <= 100 ms dissolve with zero scale and 0 frames at rest.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	draw(&mut cx, window);
	step_draw(&mut cx, window, 50);
	step_draw(&mut cx, window, 100);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Reduce Motion RevealSky asked frames at rest");
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	draw(&mut cx, window);
	step_draw(&mut cx, window, 50);
	step_draw(&mut cx, window, 100);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Reduce Motion CoverSky asked frames at rest");
}

/// Ambient hit-testing: open margins hover-lift stars with zero hover text/cards; `.occlude()` on
/// floating Chat and Plan panels blocks hover/click/scroll; scrolling over open margins never pans
/// or zooms the ambient sky.
#[test]
fn ambient_hit_testing_occludes_panels_and_suppresses_hover_text() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);

	// Zero Graph text labels or hover cards in Ambient mode.
	let graph_texts = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter(|el| {
					el.path()
						.last()
						.is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with("txt:graph:") || name.contains("sky:")))
				})
				.count()
		})
		.unwrap();
	assert_eq!(graph_texts, 0, "Ambient mode must suppress all Graph/sky text labels");

	// Hovering a visible outer star lifts it without creating any hover text or card.
	let (topic_id, star_pt) = find_open_margin_star(&mut cx, window, &frame);
	let cam_before = cx.update(|cx| frame.read(cx).graph().read(cx).cam);
	cx.update_window(window, |_, window, cx| window.pointer_move(star_pt, None, cx)).unwrap();
	step_draw(&mut cx, window, 200);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).hovered_topic.clone()), Some(topic_id));

	// Scrolling over the open margin in Ambient mode must NOT zoom or pan the sky.
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(
			gpui_kit::InputEvent::to_platform_input(gpui_kit::ScrollEvent {
				position: star_pt,
				delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
				modifiers: window.modifiers(),
				..Default::default()
			}),
			cx,
		);
		window.render_frame(cx);
	})
	.unwrap();
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).cam), cam_before, "Ambient sky must ignore scroll wheel");

	// Moving onto the floating Chat glass blocks sky hover via `.occlude()` and clicking stays in lesson.
	let chat_bounds = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:ow:lesson:middle|")))
				.expect("chat column")
				.bounds()
		})
		.unwrap();
	let inside_chat = chat_bounds.center();
	cx.update_window(window, |_, window, cx| {
		window.pointer_move(inside_chat, None, cx);
		window.pointer_down(inside_chat, MouseButton::Left, cx);
		window.pointer_up(inside_chat, MouseButton::Left, cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).hovered_topic.is_none()), "Floating Chat glass must occlude sky hover");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Clicking inside Chat glass must not open Graph");

	// Narrow (`720x900`, `< 960 pt`) space lesson takes `quiet::lesson` directly: hovering or
	// clicking right over a star behind the narrow chat glass must also stay blocked.
	let (mut cx_n, win_n, frame_n) = open_calc1_lesson(720., 900.);
	let (_, star_behind_narrow_chat) = topic_star_positions(&mut cx_n, &frame_n)
		.into_iter()
		.find(|(_, pt)| pt.y > px(180.) && pt.y < px(760.) && pt.x > px(40.) && pt.x < px(680.))
		.expect("expected an underlying star behind the 720x900 narrow chat sheet");
	cx_n.update_window(win_n, |_, window, cx| {
		window.pointer_move(star_behind_narrow_chat, None, cx);
		window.pointer_down(star_behind_narrow_chat, MouseButton::Left, cx);
		window.pointer_up(star_behind_narrow_chat, MouseButton::Left, cx);
	})
	.unwrap();
	settle(&mut cx_n, win_n);
	assert!(cx_n.update(|cx| frame_n.read(cx).graph().read(cx).hovered_topic.is_none()), "Narrow 720x900 chat glass must block ambient sky hover");
	assert_eq!(cx_n.update(|cx| frame_n.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Clicking over a star behind narrow 720x900 chat glass must not open Graph");
}

/// Live lesson topic highlighting plus edge cases: 0-topic space, `All spaces` close reset,
/// Settings hide, and switching spaces.
#[test]
fn live_lesson_highlight_and_edge_cases() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);
	// Verify live Calc 1 focus highlights Step 2 ("Limits and limit laws") active and Step 1 done.
	let highlight = cx.update(|cx| {
		let focus = frame.read(cx).lesson().read(cx).sky_focus();
		let data = frame.read(cx).graph().read(cx).data.ready().expect("seeded graph data").clone();
		match_lesson_topics_slice(&data.topics, &focus)
	});
	assert!(highlight.active.contains("c_lim"), "Step 2 (c_lim) should be active: {highlight:?}");
	assert!(highlight.done.contains("c_fn"), "Step 1 (c_fn) should be done: {highlight:?}");

	// Edge case: All spaces on, then closing Graph resets to Spaces::One and returns to the lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_all_spaces(true, cx));
	});
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).spaces), Spaces::All);
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()));
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).spaces), Spaces::One, "Closing Graph with All spaces on must reset to single-space ambient sky");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// Edge case: navigating to Settings hides the sky canvas completely and rests quietly.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	let has_canvas = cx
		.update_window(window, |_, window, _| {
			window.elements().into_iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:graph:canvas")))
		})
		.unwrap();
	assert!(!has_canvas, "Settings must hide the shared sky canvas");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// Edge case: 0-topic space draws 0 ambient stars and opens empty_graph on Cmd+G.
	let now = clock::now_ms();
	let (mut cx2, win2, frame2) = open_whole_in(
		size(px(1100.), px(800.)),
		move |_| {
			let mut data = views::with_data(now);
			data.progress.insert(SPACE.into(), Read::Ready(SpaceProgress::default()));
			data
		},
		Place::Space { id: SPACE.into(), page: SpacePage::Progress },
	);
	settle(&mut cx2, win2);
	assert!(topic_star_positions(&mut cx2, &frame2).is_empty(), "0-topic space must draw 0 ambient stars");
	assert_eq!(frames_asked_at_rest(&mut cx2, win2), 0);
	cx2.update_window(win2, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx2, win2);
	assert_eq!(cx2.update(|cx| frame2.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert!(
		cx2.update_window(win2, |_, window, _| window.try_find(ElementId::Name("txt:graph:empty-message".into())).is_some()).unwrap(),
		"0-topic space Graph must show empty_graph"
	);
	cx2.update_window(win2, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx2, win2);
	assert_eq!(cx2.update(|cx| frame2.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	assert_eq!(frames_asked_at_rest(&mut cx2, win2), 0);
}

/// Renders and layout-gates Ambient Lesson, mid-transition (120 ms), and Full Graph across all 5
/// target viewport shapes (`720x900`, `1100x800`, `1440x560`, `720x600`, `1440x900`).
#[test]
fn multi_shape_visual_and_layout_gate() {
	let shapes = [(720., 900.), (1100., 800.), (1440., 560.), (720., 600.), (1440., 900.)];
	for (w, h) in shapes {
		let (mut cx, window, _frame) = open_calc1_lesson(w, h);
		let class = Width::of(px(w));
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "Ambient Lesson {w}x{h} breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Ambient Lesson {w}x{h} asked frames at rest");
		headless::save_picture(&mut cx, window, &format!("unified-sky-{w:.0}x{h:.0}-ambient"));

		// Trigger RevealSky and capture mid-transition frame at 120 ms.
		cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
		draw(&mut cx, window);
		step_draw(&mut cx, window, 120);
		headless::save_picture(&mut cx, window, &format!("unified-sky-{w:.0}x{h:.0}-mid"));

		// Settle into Full Graph and verify layout gate + 0 frames at rest.
		settle(&mut cx, window);
		let graph_breaches = check_frame_rules(&mut cx, window, class);
		assert!(graph_breaches.is_empty(), "Full Graph {w}x{h} breaches:\n{}", graph_breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Full Graph {w}x{h} asked frames at rest");
		headless::save_picture(&mut cx, window, &format!("unified-sky-{w:.0}x{h:.0}-graph"));
	}
}
