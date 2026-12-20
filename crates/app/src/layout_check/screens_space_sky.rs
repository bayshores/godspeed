//! Clean fog behind open panels + warm Knowledge Graph checks: verifies zero Graph canvas / stars
//! / hitboxes behind lessons and space overviews, warm instant `Cmd+G` reveal (`RevealSky` /
//! `CoverSky`) with zero loading flash, live lesson highlighting inside Graph when opened from a
//! lesson, clean return via `Esc` / `Cmd+G` / top-bar `Graph` / active space tab, 120 Hz film
//! smoothness + Reduce Motion, edge cases (0-topic space, `All spaces` close reset, Settings),
//! and full layout checks across all 5 target viewport shapes.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseButton, Pixels, point, px, size};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;
use gs_json::{Json, json};

use super::lesson_fixture::{CHAT_ID, SPACE};
use super::{check_frame_rules, frames_asked_at_rest, open_whole_in, settle, views};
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

fn has_graph_canvas(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| {
		window.elements().into_iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:graph:canvas")))
	})
	.unwrap()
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

/// Open panels sit on spotless clean fog (0 Graph canvas / stars / hitboxes on both 1440x900 and
/// 720x900 lessons), while Graph stays warm in memory, opens cleanly via Cmd+G with zero loading
/// flash, and returns straight to the open lesson via Esc, Cmd+G, top-bar Graph, or space tab.
#[test]
fn clean_fog_behind_panels_and_warm_graph_returns_to_lesson() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);

	// Spotless dark fog at rest: zero Graph canvas or sky text mounted behind panels.
	assert!(!has_graph_canvas(&mut cx, window), "1440x900 lesson must not mount reg:graph:canvas behind panels");
	let graph_texts = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter(|el| el.path().last().is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with("txt:graph:") || name.contains("sky:"))))
				.count()
		})
		.unwrap();
	assert_eq!(graph_texts, 0, "Lesson must mount zero Graph/sky text labels");
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().is_some()), "GraphPage must stay warm in memory for instant Cmd+G");

	// Clicking open fog margin or chat glass never opens Graph or triggers hover state.
	for pt in [point(px(30.), px(260.)), point(px(720.), px(450.))] {
		cx.update_window(window, |_, window, cx| {
			window.pointer_move(pt, None, cx);
			window.pointer_down(pt, MouseButton::Left, cx);
			window.pointer_up(pt, MouseButton::Left, cx);
		})
		.unwrap();
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).graph().read(cx).hovered_topic.is_none()));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()));
	}

	// Narrow (720x900) lesson also has zero Graph canvas mounted behind panels.
	let (mut cx_n, win_n, _frame_n) = open_calc1_lesson(720., 900.);
	assert!(!has_graph_canvas(&mut cx_n, win_n), "720x900 lesson must not mount reg:graph:canvas behind panels");
	assert_eq!(frames_asked_at_rest(&mut cx_n, win_n), 0);

	// 1. Cmd+G opens warm Graph cleanly with zero loading flash, and mounts reg:graph:canvas.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	cx.run_until_parked();
	draw(&mut cx, window);
	assert!(
		cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:graph:loading".into())).is_none()).unwrap(),
		"Warm Cmd+G must not flash Loading your graph"
	);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert!(has_graph_canvas(&mut cx, window), "Open Graph must mount reg:graph:canvas");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// Selecting a topic then pressing Esc once deselects it; Esc again returns to the open lesson.
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("c_lim".into()), cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("graph", "topic-close")).is_some()).unwrap());
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.is_none()));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Esc at whole-space Graph must return to the open lesson");
	assert!(!has_graph_canvas(&mut cx, window), "Returning to lesson must unmount reg:graph:canvas after CoverSky");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// 2. Cmd+G toggle returns to the open lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert!(has_graph_canvas(&mut cx, window));
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Cmd+G toggle must return to the open lesson");
	assert!(!has_graph_canvas(&mut cx, window));

	// 3. Top-bar Graph button returns to the open lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "space-graph"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Top-bar Graph button must return to the open lesson");
	assert!(!has_graph_canvas(&mut cx, window));

	// 4. Clicking the active space tab while on Graph returns to the open lesson.
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", &format!("space-{SPACE}")), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Active space tab click from Graph must return to the open lesson");
	assert!(!has_graph_canvas(&mut cx, window));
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
	assert!(!has_graph_canvas(&mut cx, window), "CoverSky must unmount Graph canvas once settled");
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
	assert!(!has_graph_canvas(&mut cx, window));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Reduce Motion CoverSky asked frames at rest");
}

/// Live lesson topic highlighting inside Graph when opened from a lesson, plus edge cases:
/// 0-topic space, `All spaces` close reset, and Settings.
#[test]
fn live_lesson_highlight_and_edge_cases() {
	let (mut cx, window, frame) = open_calc1_lesson(1440., 900.);

	// Open Graph from the Calc 1 lesson: live LessonFocus highlights Step 2 (c_lim) active and Step 1 (c_fn) done inside Graph!
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	let highlight = cx.update(|cx| {
		let focus = frame.read(cx).lesson().read(cx).sky_focus();
		let data = frame.read(cx).graph().read(cx).data.ready().expect("seeded graph data").clone();
		match_lesson_topics_slice(&data.topics, &focus)
	});
	assert!(highlight.active.contains("c_lim"), "Step 2 (c_lim) should be active in Graph: {highlight:?}");
	assert!(highlight.done.contains("c_fn"), "Step 1 (c_fn) should be done in Graph: {highlight:?}");

	// Edge case: All spaces on, then closing Graph resets to Spaces::One and returns to the lesson over clean fog.
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_all_spaces(true, cx));
	});
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).spaces), Spaces::All);
	cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()));
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).spaces), Spaces::One, "Closing Graph with All spaces on must reset to single-space warm state");
	assert!(!has_graph_canvas(&mut cx, window));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// Edge case: navigating to Settings keeps the sky canvas absent and rests quietly.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(!has_graph_canvas(&mut cx, window), "Settings must not mount reg:graph:canvas");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	// Edge case: 0-topic space keeps clean fog on overview and opens empty_graph on Cmd+G.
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
	assert!(!has_graph_canvas(&mut cx2, win2), "0-topic space overview must not mount reg:graph:canvas");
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
	assert!(!has_graph_canvas(&mut cx2, win2));
	assert_eq!(frames_asked_at_rest(&mut cx2, win2), 0);
}

/// Renders and layout-gates Clean-Fog Lesson, mid-transition (120 ms), and Full Graph across all 5
/// target viewport shapes (`720x900`, `1100x800`, `1440x560`, `720x600`, `1440x900`).
#[test]
fn multi_shape_visual_and_layout_gate() {
	let shapes = [(720., 900.), (1100., 800.), (1440., 560.), (720., 600.), (1440., 900.)];
	for (w, h) in shapes {
		let (mut cx, window, _frame) = open_calc1_lesson(w, h);
		let class = Width::of(px(w));
		assert!(!has_graph_canvas(&mut cx, window), "Lesson {w}x{h} must have clean fog with no reg:graph:canvas");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "Lesson {w}x{h} breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Lesson {w}x{h} asked frames at rest");
		headless::save_picture(&mut cx, window, &format!("clean-fog-{w:.0}x{h:.0}-lesson"));

		// Trigger RevealSky and capture mid-transition frame at 120 ms.
		cx.update_window(window, |_, window, cx| window.press("secondary-g", cx)).unwrap();
		draw(&mut cx, window);
		step_draw(&mut cx, window, 120);
		headless::save_picture(&mut cx, window, &format!("clean-fog-{w:.0}x{h:.0}-mid"));

		// Settle into Full Graph and verify layout gate + 0 frames at rest.
		settle(&mut cx, window);
		assert!(has_graph_canvas(&mut cx, window), "Full Graph {w}x{h} must mount reg:graph:canvas");
		let graph_breaches = check_frame_rules(&mut cx, window, class);
		assert!(graph_breaches.is_empty(), "Full Graph {w}x{h} breaches:\n{}", graph_breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Full Graph {w}x{h} asked frames at rest");
		headless::save_picture(&mut cx, window, &format!("clean-fog-{w:.0}x{h:.0}-graph"));
	}
}
