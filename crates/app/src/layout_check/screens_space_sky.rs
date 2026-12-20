//! The sky behind a chat in a space: its stars stand only in the fog around the glass, on both
//! sides, and stay still once they have arrived; a window with no room beside the glass draws
//! none; active lesson topics light up in the space's accent color with completed plan steps lit
//! gently as done and connected links brightened; hovering an unnamed star shows only its quiet
//! topic name in the fog (never a card or button) and disappears on leave; clicking any star opens
//! that topic focused in the space's Graph without ending the current lesson.

use std::collections::HashMap;

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, MouseButton, Pixels, SharedString, point, px, size};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;
use gs_json::{Json, json};

use super::lesson_fixture::{CHAT_ID, SPACE, plain_chat_record};
use super::screens_chat_first_shots::space_chat_record;
use super::{HEIGHT, frames_asked_at_rest, open_in, open_whole_in, resize, settle, show_sidebar, views};
use crate::derive::graph_layout::StarTone;
use crate::frame::Frame;
use crate::headless;
use crate::kit::graph::star_hsla;
use crate::kit::marks::{Noted, take_noted};
use crate::kit::space_sky::last_hover_name;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::graph::GraphData;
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

/// The map the teacher sketched for the same space: eight topics, each building on the one
/// before. The first has the name of the first Graph topic, the second was answered on the path.
fn sketched_path() -> Json {
	let topics: Vec<Json> = (0..8)
		.map(|at| match at {
			0 => json!({ "id": "pth_0", "name": "Sample spaces", "covers": "Outcomes.", "graphTopicId": "t_0" }),
			1 => json!({ "id": "pth_1", "name": "Step 1", "covers": "What it covers.", "rate": 0.6, "after": ["pth_0"] }),
			_ => json!({ "id": format!("pth_{at}"), "name": format!("Step {at}"), "covers": "What it covers.", "after": [format!("pth_{}", at - 1)] }),
		})
		.collect();
	json!({ "goal": "probability", "topics": topics, "nextId": "pth_1" })
}

/// A path of two topics: the first lit by the Graph topic of its name, then `dim`, not yet learned.
fn path_with_dim(dim: Json) -> Json {
	json!({ "goal": "probability", "topics": [{ "id": "pth_0", "name": "Sample spaces", "covers": "Outcomes.", "graphTopicId": "t_0" }, dim], "nextId": "pth_1" })
}

/// The chat open in a window `width` wide, its sky drawn and at rest.
fn open_sky(width: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_sky_of(width, None, "Quick question")
}

/// The same with the space on `path` and chat `title`.
fn open_sky_of(width: f32, path: Option<Json>, title: &str) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| sky_data(clock::now_ms(), path), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(plain_chat_record(CHAT_ID, title, Some(SPACE), false), false, cx)));
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The stars the next frame paints, where they show.
fn stars(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Noted> {
	take_noted();
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.draw(cx).clear(cx);
	})
	.unwrap();
	take_noted().into_iter().filter(|mark| mark.name == "star" && mark.shown.size.width > px(0.) && mark.shown.size.height > px(0.)).collect()
}

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| matches!(el.path().last(), Some(gpui_kit::ElementId::Name(name)) if name.starts_with(prefix)))
			.map(|el| el.bounds())
	})
	.unwrap()
}

fn click_point(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: gpui_kit::Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.pointer_move(at, None, cx);
		window.pointer_down(at, MouseButton::Left, cx);
		window.pointer_up(at, MouseButton::Left, cx);
	})
	.unwrap();
	settle(cx, window);
}

#[test]
fn the_sky_stands_in_the_fog_beside_the_glass_and_rests() {
	let (mut cx, window, _frame) = open_sky(1800.);
	let shown = stars_in_the_fog(&mut cx, window, "1800");
	let glass = glass(&mut cx, window);
	assert!(shown.iter().any(|star| star.shown.right() <= glass[0].left()), "no star stands left of the chat");
	let right_edge = glass.iter().map(|glass| glass.right()).fold(px(0.), Pixels::max);
	assert!(shown.iter().any(|star| star.shown.left() >= right_edge), "no star stands right of the glass");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sky at rest still asks for frames");
	headless::save_picture(&mut cx, window, "space-sky-1800");

	// Narrowed until the chat and its right column leave too little room beside them, the sky fades
	// out, while the two still stand side by side.
	resize(&mut cx, window, size(px(1400.), px(HEIGHT)));
	settle(&mut cx, window);
	assert!(drawn(&mut cx, window, "reg:ow:lesson:right|").is_some(), "the right column left the chat's side at 1440");
	assert!(stars(&mut cx, window).is_empty(), "a sky is drawn with no room beside the chat and its right column");

	// A window too narrow for the right column beside the chat draws no sky either.
	let (mut cx, window, _frame) = open_sky(1100.);
	assert!(stars(&mut cx, window).is_empty(), "a sky is drawn with no room beside the glass");
}

/// The glass a chat in a space stands: the chat's column, and while its right column shows, that
/// column down to the end of its cards.
fn glass(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Bounds<Pixels>> {
	let chat = drawn(cx, window, "reg:ow:lesson:middle|").expect("the chat's column is drawn");
	let right = drawn(cx, window, "reg:ow:lesson:right|").map(|column| {
		let cards = cx
			.update_window(window, |_, window, _| {
				let in_cards = |id: &gpui_kit::ElementId| matches!(id, gpui_kit::ElementId::Name(name) if name.starts_with("reg:scroll:ow-right"));
				window.elements().into_iter().filter(|el| el.path().iter().rev().skip(1).any(in_cards)).map(|el| el.bounds().bottom()).fold(column.top(), Pixels::max)
			})
			.unwrap();
		Bounds::from_corners(column.origin, point(column.right(), cards.min(column.bottom())))
	});
	std::iter::once(chat).chain(right).collect()
}

/// Where `glass` starts and ends across the window.
fn across(glass: &[Bounds<Pixels>]) -> (Pixels, Pixels) {
	(glass.iter().map(|g| g.left()).fold(px(f32::MAX), Pixels::min), glass.iter().map(|g| g.right()).fold(px(0.), Pixels::max))
}

/// Asserts that stars of `shown` stand left of `glass` and right of it.
fn on_both_sides(shown: &[Noted], glass: &[Bounds<Pixels>], label: &str) {
	let (left, right) = across(glass);
	assert!(shown.iter().any(|star| star.shown.right() <= left), "{label}: no star stands left of the glass");
	assert!(shown.iter().any(|star| star.shown.left() >= right), "{label}: no star stands right of the glass");
}

/// The stars drawn now, each in the fog: none under the glass.
fn stars_in_the_fog(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) -> Vec<Noted> {
	let glass = glass(cx, window);
	let shown = stars(cx, window);
	for star in &shown {
		for glass in &glass {
			assert!(!star.shown.intersects(glass), "{label}: a star at {:?} is drawn under the glass at {glass:?}", star.shown);
		}
	}
	shown
}

/// The chat `record` open at `(width, height)` with the space's sidebar shut, on `data`.
fn open_sky_whole(width: f32, height: f32, data: fn(i64) -> Snapshot, record: LessonRecord) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_whole_in(size(px(width), px(height)), move |_| data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);
	// A space whose right column opens only once `apply_record` brings a plan runs four sequential
	// moves at 2200 wide (right column -> floating pair height -> sky rest -> sky glide).
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The sky's data with nothing for the space's right column: no deadline and no question.
fn chat_alone_data(now: i64) -> Snapshot {
	let mut data = sky_data(now, None);
	if let Read::Ready(deadlines) = &mut data.deadlines {
		deadlines.open.retain(|deadline| deadline.space_id.as_ref() != SPACE);
		deadlines.gaps.retain(|gap| gap.space_id != SPACE);
	}
	data
}

fn lesson_data(now: i64) -> Snapshot {
	sky_data(now, None)
}

/// A kind of chat the pictures show: its name, its data and its record.
type Kind = (&'static str, fn(i64) -> Snapshot, fn() -> LessonRecord);

/// The pictures of the sky at four window sizes, plus hovering a dim star to show only its quiet
/// topic name with zero hover card or button.
#[test]
fn the_sky_pictures_at_four_window_sizes() {
	let chat = || plain_chat_record(CHAT_ID, "Bayes' rule with a medical test", Some(SPACE), false);
	let kinds: [Kind; 2] = [("chat", chat_alone_data, chat), ("lesson", lesson_data, || space_chat_record(None, None))];
	for (kind, data, record) in kinds {
		for (width, height) in [(1440., 900.), (1100., 760.), (2200., 1300.)] {
			let label = format!("sky2-{kind}-{width}");
			let (mut cx, window, _frame) = open_sky_whole(width, height, data, record());
			assert_eq!(glass(&mut cx, window).len(), if kind == "chat" { 1 } else { 2 }, "{label}: the right column shows as it should not");
			let shown = stars_in_the_fog(&mut cx, window, &label);
			let stood = glass(&mut cx, window);
			let (left, _) = across(&stood);
			// The fog beside the glass holds a sky from 100 points wide.
			if left >= px(100.) {
				on_both_sides(&shown, &stood, &label);
			} else {
				assert!(shown.is_empty(), "{label}: a sky is drawn in {left:?} of fog beside the glass");
			}
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{label}: the sky at rest still asks for frames");
			headless::save_picture(&mut cx, window, &format!("sky2-{kind}-{}", width as u32));
			if width == 1440. {
				show_sidebar(&mut cx, window);
				let chat_mid = stood[0].center();
				cx.update_window(window, |_, window, cx| window.pointer_move(chat_mid, None, cx)).unwrap();
				settle(&mut cx, window);
				let label = format!("{label} with the sidebar");
				let shown = stars_in_the_fog(&mut cx, window, &label);
				on_both_sides(&shown, &glass(&mut cx, window), &label);
				headless::save_picture(&mut cx, window, &format!("sky2-{kind}-1440-sidebar"));
			}
		}
	}
	// Hovering a dim star shows ONLY a quiet topic name in the fog, never a card or button.
	let (mut cx, window, _frame) = open_sky_whole(1440., 900., chat_alone_data, chat());
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window)
		.into_iter()
		.filter(|star| star.ink == dim)
		.min_by(|a, b| (f32::from(a.shown.center().y) - 450.).abs().total_cmp(&(f32::from(b.shown.center().y) - 450.).abs()))
		.expect("a topic not yet learned is drawn");
	assert!(last_hover_name().is_none(), "hover name shows before pointer moves over a star");
	cx.update_window(window, |_, window, cx| window.pointer_move(star.shown.center(), None, cx)).unwrap();
	settle(&mut cx, window);
	assert!(drawn(&mut cx, window, "sky:").is_none(), "no floating card element should exist on Space Sky");
	let label = last_hover_name().expect("quiet hover name appears beside hovered dim star");
	assert!(!label.text.is_empty());
	assert!(!label.bounds.intersects(&star.shown), "hover name {:?} overlaps its star {:?}", label.bounds, star.shown);
	for g in glass(&mut cx, window) {
		assert!(!label.bounds.intersects(&g), "hover name {:?} overlaps glass {g:?}", label.bounds);
	}
	assert!(label.bounds.left() >= px(10.) && label.bounds.right() <= px(1430.) && label.bounds.bottom() <= px(890.));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "hover label at rest asked for frames");
	headless::save_picture(&mut cx, window, "sky2-hover-1440");

	// Moving pointer away clears the quiet hover name cleanly.
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(720.), px(4.)), None, cx)).unwrap();
	settle(&mut cx, window);
	assert!(last_hover_name().is_none(), "hover name stayed visible after mouse leave");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "after mouse leave the sky asked for frames");
}

/// Real-app Calculus 1 lesson with Step 1 ("Functions and graphs") DONE and Step 2 ("Limits and
/// limit laws") CURRENT, and 0 graded Graph facts yet: Step 2 lights unmistakably in the space's
/// accent color, Step 1 lights gently as done, connected links brighten, and dim stars stay quiet.
#[test]
fn calc1_live_lesson_lights_active_topic_done_step_and_connected_links() {
	for (width, height, tag) in [(1440., 900., "sky-calc1-live-1440"), (2200., 1300., "sky-calc1-live-2200")] {
		let (mut cx, window, _frame) = open_sky_whole(width, height, calc1_data, calc1_lesson_record());
		let shown = stars_in_the_fog(&mut cx, window, tag);
		on_both_sides(&shown, &glass(&mut cx, window), tag);
		let (active_ink, studied_ink, dim_ink) = cx.update(|cx| {
			let tokens = &cx.look().tokens;
			let active = ensure_contrast(tokens.active_spot, &[tokens.page()], 3.05, tokens.page());
			(active, star_hsla(StarTone::Studied, cx), star_hsla(StarTone::NotStudied, cx))
		});
		let active_stars = shown.iter().filter(|s| s.ink == active_ink).count();
		let done_stars = shown.iter().filter(|s| s.ink == studied_ink).count();
		let dim_stars = shown.iter().filter(|s| s.ink == dim_ink).count();
		assert_eq!(active_stars, 5, "{tag}: Step 2 active topic should paint all 5 stars in the space accent color");
		assert_eq!(done_stars, 5, "{tag}: Step 1 done topic should paint all 5 stars in studied tone");
		assert_eq!(dim_stars, 6 * 2, "{tag}: remaining 6 unstudied topics should stay 2 dim stars each");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{tag}: sky asked for frames at rest");
		headless::save_picture(&mut cx, window, tag);

		if width == 1440. {
			// Hover a dim star in the Calc 1 lesson: shows quiet minimal topic name only, clear of Study Plan glass.
			let dim_star = shown
				.iter()
				.filter(|s| s.ink == dim_ink)
				.min_by(|a, b| (f32::from(a.shown.center().y) - 450.).abs().total_cmp(&(f32::from(b.shown.center().y) - 450.).abs()))
				.expect("dim star drawn in Calc 1 lesson");
			cx.update_window(window, |_, window, cx| window.pointer_move(dim_star.shown.center(), None, cx)).unwrap();
			settle(&mut cx, window);
			let hover = last_hover_name().expect("quiet hover name appears on dim Calc 1 star");
			for g in glass(&mut cx, window) {
				assert!(!hover.bounds.intersects(&g), "Calc 1 hover name {:?} overlaps glass {g:?}", hover.bounds);
			}
			headless::save_picture(&mut cx, window, "sky-calc1-hover-1440");
			cx.update_window(window, |_, window, cx| window.pointer_move(point(px(720.), px(4.)), None, cx)).unwrap();
			settle(&mut cx, window);
			assert!(last_hover_name().is_none(), "Calc 1 hover name stayed after leaving");
		}
	}
}

/// Clicking any star in Space Sky opens that exact topic focused in Graph (`SpacePage::Graph`)
/// WITHOUT destroying the active lesson (pressing Back returns straight to the active lesson).
#[test]
fn clicking_a_sky_star_opens_that_topic_in_graph_without_ending_the_lesson() {
	let (mut cx, window, frame) = open_in(size(px(1800.), px(HEIGHT)), move |_| sky_data(clock::now_ms(), None), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(space_chat_record(None, None), false, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).has_active_plan()), "study plan is active before clicking a star");

	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window).into_iter().find(|s| s.ink == dim).expect("dim star drawn");
	click_point(&mut cx, window, star.shown.center());

	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph }, "clicking a sky star opens the space's Graph");
	let picked = cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()).expect("Graph selected the clicked sky topic");
	assert!(picked.starts_with("t_"), "selected topic id should be a Graph topic id, got {picked}");

	// Delivering GraphData through the real reload path keeps the clicked topic selected and flies to it.
	let graph_payload = cx.update(|_| {
		let sky = sky_data(clock::now_ms(), None);
		let Read::Ready(prog) = sky.progress.get(SPACE).unwrap() else { panic!("progress ready") };
		GraphData {
			topics: prog.sky.graph.topics.clone(),
			facts: prog.sky.graph.facts.clone(),
			topic_links: prog.sky.graph.links.clone(),
			..GraphData::default()
		}
	});
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.deliver_fixture_data(graph_payload, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()), Some(picked.clone()));
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).cam_topic.clone()), Some(picked.clone()), "Graph camera flew to the clicked topic");

	// Pressing Back returns directly to the exact active lesson without losing the chat or study plan.
	cx.update(|cx| frame.update(cx, |f, cx| f.back(cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()), "Back returned to the exact active lesson");
	assert!(cx.update(|cx| frame.read(cx).lesson().read(cx).has_active_plan()), "active study plan stayed intact after inspecting Graph");

	// Clicking a lit star when Graph is already loaded focuses that topic immediately without toggling off.
	let lit_star = stars(&mut cx, window).into_iter().find(|s| s.ink != dim).expect("lit star drawn");
	click_point(&mut cx, window, lit_star.shown.center());
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	let second = cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()).expect("Graph focused the lit topic");
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).cam_topic.clone()), Some(second));
}

/// A space on a path draws the path's topics, not its Graph topics: the one the Graph topic of its
/// name lights with that topic's five facts, the one answered on the path with five stars of its
/// own, and the six not yet learned with two small stars each.
#[test]
fn a_space_on_a_path_draws_the_map_the_teacher_sketched() {
	let (mut cx, window, _frame) = open_sky_of(1800., Some(sketched_path()), "Quick question");
	let shown = stars(&mut cx, window);
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	assert_eq!(shown.len(), 5 + 5 + 6 * 2, "the sky does not draw the path's eight topics");
	assert_eq!(shown.iter().filter(|star| star.ink == dim).count(), 6 * 2, "the path's topics not yet learned are not two dim stars each");
	headless::save_picture(&mut cx, window, "space-sky-path");
}

/// Clicking a dim path topic opens the space's Graph focused on its linked Graph topic when one
/// exists, or on its own path topic id otherwise (and falls back cleanly to the path id if Graph
/// absorbed the linked Graph topic under the path id).
#[test]
fn clicking_a_path_topic_focuses_its_graph_topic_or_path_id_in_graph() {
	let on_graph = json!({ "id": "pth_1", "name": "Expectation", "covers": "Means.", "graphTopicId": "t_6", "after": ["pth_0"] });
	let on_path = json!({ "id": "pth_1", "name": "Step 1", "covers": "What it covers.", "after": ["pth_0"] });
	for (dim, expected) in [(on_graph.clone(), "t_6"), (on_path, "pth_1")] {
		let (mut cx, window, frame) = open_sky_of(1800., Some(path_with_dim(dim)), "Quick question");
		let dim_ink = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
		let star = stars(&mut cx, window).into_iter().find(|star| star.ink == dim_ink).expect("the path topic not yet learned is drawn");
		click_point(&mut cx, window, star.shown.center());
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
		assert_eq!(
			cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()),
			Some(SharedString::from(expected)),
			"clicking a path star focused the wrong Graph topic"
		);
	}
	// If GraphData absorbed "t_6" under "pth_1", delivering that data falls back to "pth_1".
	let (mut cx, window, frame) = open_sky_of(1800., Some(path_with_dim(on_graph)), "Quick question");
	let dim_ink = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window).into_iter().find(|star| star.ink == dim_ink).expect("the path topic not yet learned is drawn");
	click_point(&mut cx, window, star.shown.center());
	let absorbed = cx.update(|_| {
		let sky = sky_data(clock::now_ms(), Some(path_with_dim(json!({ "id": "pth_1", "name": "Expectation", "covers": "Means.", "graphTopicId": "t_6", "after": ["pth_0"] }))));
		let Read::Ready(prog) = sky.progress.get(SPACE).unwrap() else { panic!("progress ready") };
		GraphData {
			topics: prog.sky.graph.topics.clone(),
			facts: prog.sky.graph.facts.clone(),
			topic_links: prog.sky.graph.links.clone(),
			..GraphData::default()
		}
	});
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.deliver_fixture_data(absorbed, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).graph().read(cx).selected_topic.clone()), Some(SharedString::from("pth_1")));
	assert_eq!(cx.update(|cx| graph.read(cx).cam_topic.clone()), Some(SharedString::from("pth_1")), "camera did not fly to fallback path topic after Graph absorbed its linked Graph topic");
}

/// Hovering a dim star in a narrow 100 px band beside the open sidebar wraps/fits cleanly inside
/// the fog band with zero overlap against the sidebar, chat, or Study Plan glass, and moving the
/// pointer straight onto the glass clears the quiet hover name immediately.
#[test]
fn narrow_sidebar_band_hover_stays_clear_of_glass_and_clears_on_glass_entry() {
	let (mut cx, window, _frame) = open_sky_whole(1440., 900., lesson_data, space_chat_record(None, None));
	show_sidebar(&mut cx, window);
	let panels = glass(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.pointer_move(panels[0].center(), None, cx)).unwrap();
	settle(&mut cx, window);

	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let panels = glass(&mut cx, window);
	let sidebar = drawn(&mut cx, window, "reg:sidebar|").expect("sidebar drawn");
	let dim_stars: Vec<Noted> = stars(&mut cx, window).into_iter().filter(|s| s.ink == dim).collect();
	assert!(!dim_stars.is_empty(), "dim stars drawn beside open sidebar");
	// Prefer a dim star sitting inside a narrow side band beside the glass if present, else any dim star.
	let (left_glass, right_glass) = across(&panels);
	let star = dim_stars
		.iter()
		.find(|s| s.shown.right() <= left_glass || s.shown.left() >= right_glass)
		.unwrap_or(&dim_stars[0]);
	cx.update_window(window, |_, window, cx| window.pointer_move(star.shown.center(), None, cx)).unwrap();
	settle(&mut cx, window);
	let hover = last_hover_name().expect("quiet hover name appears beside narrow-band dim star");
	assert!(!hover.bounds.intersects(&sidebar), "hover name {:?} overlaps sidebar {sidebar:?}", hover.bounds);
	for g in &panels {
		assert!(!hover.bounds.intersects(g), "hover name {:?} overlaps glass {g:?}", hover.bounds);
	}
	assert!(hover.bounds.left() >= px(2.) && hover.bounds.right() <= px(1438.), "hover name {:?} left window", hover.bounds);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	headless::save_picture(&mut cx, window, "sky-sidebar-hover-1440");

	// Moving the pointer straight from the hovered dim star onto the chat/Study Plan glass clears hover cleanly.
	let target_glass = panels.last().unwrap_or(&panels[0]).center();
	cx.update_window(window, |_, window, cx| window.pointer_move(target_glass, None, cx)).unwrap();
	settle(&mut cx, window);
	assert!(last_hover_name().is_none(), "hover name stayed visible after moving onto glass");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// Clicking a newly added sky star when Graph holds stale cached data (and has `All facts` / `Find`
/// left open from a previous visit) closes those overlays, preserves the pending focus across stale
/// frames, and flies cleanly to the topic once updated `GraphData` lands.
#[test]
fn clicking_a_new_sky_star_with_stale_cached_graph_and_open_overlays_focuses_it_on_reload() {
	let (mut cx, window, frame) = open_in(size(px(1800.), px(HEIGHT)), move |_| sky_data(clock::now_ms(), None), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(space_chat_record(None, None), false, cx)));
	settle(&mut cx, window);

	// Pre-populate Graph with stale cached data missing topics t_6..t_11, plus All facts & Find open.
	let (stale, fresh) = cx.update(|_| {
		let sky = sky_data(clock::now_ms(), None);
		let Read::Ready(prog) = sky.progress.get(SPACE).unwrap() else { panic!("progress ready") };
		let fresh = GraphData {
			topics: prog.sky.graph.topics.clone(),
			facts: prog.sky.graph.facts.clone(),
			topic_links: prog.sky.graph.links.clone(),
			..GraphData::default()
		};
		let stale_topics: Vec<_> = fresh.topics.iter().take(6).cloned().collect();
		let stale_facts: Vec<_> = fresh.facts.iter().filter(|f| f.topic_id.as_deref().is_some_and(|id| stale_topics.iter().any(|t| t.id.as_ref() == id))).cloned().collect();
		let stale = GraphData { topics: stale_topics, facts: stale_facts, topic_links: Vec::new(), ..GraphData::default() };
		(stale, fresh)
	});
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update_window(window, |_, window, cx| {
		graph.update(cx, |g, cx| {
			g.set_fixture(Some(SPACE.into()), stale, cx);
			g.open_all_facts(window, cx);
			g.find_open = true;
			g.find_query = "stale".into();
		});
	})
	.unwrap();

	// Click a dim star (t_6..t_11, absent from stale GraphData).
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window).into_iter().find(|s| s.ink == dim).expect("dim star drawn");
	click_point(&mut cx, window, star.shown.center());

	// Overlays closed immediately, and a full render on stale data does not drop pending focus.
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	assert!(cx.update(|cx| graph.read(cx).all_facts.is_none()), "All facts overlay stayed open on sky star click");
	assert!(!cx.update(|cx| graph.read(cx).find_open), "Find stayed open on sky star click");
	let clicked = cx.update(|cx| graph.read(cx).selected_topic.clone()).expect("pending topic selected");
	assert!(clicked.as_ref() >= "t_6", "expected a topic absent from stale data, got {clicked}");

	// Now deliver the fresh GraphData: pending focus re-arms flight and zooms straight to the topic.
	cx.update(|cx| graph.update(cx, |g, cx| g.deliver_fixture_data(fresh, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), Some(clicked.clone()));
	assert_eq!(cx.update(|cx| graph.read(cx).cam_topic.clone()), Some(clicked), "camera did not fly to topic after stale reload landed");
}

/// Clicking a Space Sky star on a sketched-only 0-file path focuses that sketched topic cleanly in
/// Graph via `cam_on_sketched_topic`, showing its description and `Teach me` with zero synthetic
/// fact moons or `All facts` sheet.
#[test]
fn clicking_a_sketched_only_sky_star_focuses_it_in_graph_via_sketched_camera() {
	use crate::derive::graph::{is_near, pitch_of};
	use crate::derive::space_sky::graph_topics;
	use crate::records::graph::TopicGraph;

	let (mut cx, window, frame) = open_sky_whole(1440., 900., calc1_data, calc1_lesson_record());
	let dim = cx.update(|cx| star_hsla(StarTone::NotStudied, cx));
	let star = stars(&mut cx, window).into_iter().find(|s| s.ink == dim).expect("sketched dim star drawn");
	click_point(&mut cx, window, star.shown.center());

	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPACE.into(), page: SpacePage::Graph });
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let clicked = cx.update(|cx| graph.read(cx).selected_topic.clone()).expect("sketched topic selected on click");

	// Deliver Track C's merged sketched-only GraphData (0 real facts, all path topics sketched).
	let sketched_data = cx.update(|_| {
		let snap = calc1_data(clock::now_ms());
		let Read::Ready(prog) = snap.progress.get(SPACE).unwrap() else { panic!("progress ready") };
		let merged = graph_topics(prog.path.as_ref(), TopicGraph::default());
		GraphData {
			scope: Some(SPACE.into()),
			topics: merged.graph.topics,
			topic_links: merged.graph.links,
			facts: merged.graph.facts,
			path_topics: merged.path_topics,
			..GraphData::default()
		}
	});
	cx.update(|cx| graph.update(cx, |g, cx| g.deliver_fixture_data(sketched_data, cx)));
	settle(&mut cx, window);

	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), Some(clicked.clone()));
	assert_eq!(cx.update(|cx| graph.read(cx).cam_topic.clone()), Some(clicked.clone()), "camera did not fly to sketched topic");
	// Verify `cam_on_sketched_topic` kept the camera at cluster overview zoom (never zoomed into synthetic fact stars).
	let (cam, scene) = cx.update(|cx| {
		let g = graph.read(cx);
		(g.cam.expect("camera settled"), g.last_scene.borrow().clone().expect("scene cached"))
	});
	assert!(scene.sketched_topics.contains(clicked.as_ref()), "clicked topic must be marked sketched in CachedScene");
	assert!(!is_near(pitch_of(cam, scene.frame, scene.nn), cam.z), "sketched topic camera zoomed into synthetic fact stars: {cam:?}");
	assert!(cx.update_window(window, |_, window, _| window.try_find(crate::kit::reg("scroll:graph:topic-pane")).is_some()).unwrap(), "topic panel open");
	assert!(cx.update_window(window, |_, window, _| window.try_find(crate::kit::ctl("graph", "study-topic")).is_some()).unwrap(), "Teach me button shown");
	assert!(cx.update_window(window, |_, window, _| window.try_find(crate::kit::ctl("graph", "topic-moon-0")).is_none()).unwrap(), "no synthetic fact moons");
	assert!(cx.update_window(window, |_, window, _| window.try_find(crate::kit::ctl("graph", "all-facts")).is_none()).unwrap(), "All facts hidden when 0 real facts");
}
