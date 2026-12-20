//! Inline right-column branching Plan map: visual, behavioral, resize hysteresis, floating-pair
//! height invariance, and Space Sky glass clearance checks across all key states.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, SPACE, after_choice_record, plain_chat_record};
use super::lesson_views::{load_arrival, play_for};
use super::pixels::{max_channel_diff, pixels_in};
use super::reach::click_in_sight;
use super::screens_problem_choices::spin_problem;
use super::screens_space_sky::sky_data;
use super::{check_frame_rules, frames_asked_at_rest, open_in, open_whole_in, resize, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::marks::{Noted, take_noted};
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson::{KeptItem, LessonPlan, LessonRecord, PlanStep, StepJump};

fn calc_ten_step_plan() -> LessonPlan {
	let titles = [
		"Functions and graphs",
		"Limits and limit laws",
		"Continuity and IVT",
		"Derivative definition",
		"Differentiation rules",
		"Chain rule and implicit",
		"Related rates",
		"Mean value theorem",
		"Curve sketching and extrema",
		"Optimization and L'Hopital",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("calc_{i}")),
			title: SharedString::from(title),
			jump: (i == 0).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((2, 2)) }),
			visited: i < 1,
		})
		.collect();
	let links = vec![(0, 1), (1, 2), (1, 3), (2, 4), (3, 4), (4, 5), (4, 6), (5, 7), (6, 7), (7, 8), (8, 9)];
	LessonPlan { steps, done: 1, current: Some(1), links }
}

fn tall_sixteen_step_plan() -> LessonPlan {
	let steps = (0..16)
		.map(|i| PlanStep {
			id: SharedString::from(format!("tall_{i}")),
			title: SharedString::from(format!("Calculus topic {}: techniques and proofs", i + 1)),
			jump: (i == 0).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((1, 1)) }),
			visited: i < 2,
		})
		.collect();
	let mut links: Vec<(usize, usize)> = (0..14).map(|i| (i, i + 1)).collect();
	links.push((2, 15));
	links.push((15, 4));
	LessonPlan { steps, done: 2, current: Some(2), links }
}

fn chain_five_step_plan() -> LessonPlan {
	let steps = ["Definitions", "Examples", "Core theorem", "Edge cases", "Practice"]
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep { id: SharedString::from(format!("chain_{i}")), title: SharedString::from(title), jump: None, visited: i == 0 })
		.collect();
	LessonPlan { steps, done: 1, current: Some(1), links: vec![(0, 1), (1, 2), (2, 3), (3, 4)] }
}

fn record_with_plan(plan: LessonPlan) -> LessonRecord {
	let mut record = after_choice_record();
	record.plan = plan;
	record.pending = None;
	record
}

fn open_plan_in(w: f32, h: f32, plan: LessonPlan, with_sky: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, Entity<LessonPage>) {
	let (mut cx, window, frame) = if with_sky {
		open_whole_in(size(px(w), px(h)), |_| sky_data(clock::now_ms(), None), Place::SavedLesson(CHAT_ID.into()))
	} else {
		open_in(size(px(w), px(h)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()))
	};
	let page = load_arrival(&mut cx, &frame);
	let record = if with_sky {
		let mut r = plain_chat_record(CHAT_ID, "Calculus 1 study plan", Some(SPACE), false);
		r.plan_running = true;
		r.plan = plan;
		r
	} else {
		record_with_plan(plan)
	};
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	(cx, window, frame, page)
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(id).filter(|el| el.visible()).map(|el| el.bounds())).unwrap()
}

fn count_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> usize {
	cx.update_window(window, |_, window, _| window.find_all(id).into_iter().filter(|el| el.visible()).count()).unwrap()
}

fn inside(child: Bounds<Pixels>, parent: Bounds<Pixels>) -> bool {
	child.left() >= parent.left() - px(1.) && child.right() <= parent.right() + px(1.) && child.top() >= parent.top() - px(1.) && child.bottom() <= parent.bottom() + px(1.)
}

fn stars(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Noted> {
	take_noted();
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.draw(cx).clear(cx);
	})
	.unwrap();
	take_noted().into_iter().filter(|mark| mark.name == "star" && mark.shown.size.width > px(0.) && mark.shown.size.height > px(0.)).collect()
}

/// 10-step branching Calculus-like plan with room below shows the inline map card, omits the
/// duplicate header button, aligns edges cleanly, supports hover + visited jump + Expand modal,
/// and rests at 0 frames.
#[test]
fn ten_step_branching_plan_shows_inline_map_jumps_and_expands() {
	let (mut cx, window, _frame, page) = open_plan_in(1440., 900., calc_ten_step_plan(), false);
	let plan_card = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card drawn");
	let map_card = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("Inline Plan map card drawn");
	let canvas = bounds_of(&mut cx, window, reg("ow-right:plan-map-canvas")).expect("Inline map canvas drawn");
	assert!((plan_card.left() - map_card.left()).abs() < px(1.), "Plan and inline map left edges differ: {plan_card:?} vs {map_card:?}");
	assert!((plan_card.right() - map_card.right()).abs() < px(1.), "Plan and inline map right edges differ: {plan_card:?} vs {map_card:?}");
	assert!(canvas.size.height >= px(84.) && canvas.size.height <= px(260.), "inline map well height out of range: {:?}", canvas.size.height);

	// Exactly one `ctl:lesson:plan-map-open`, living on the inline map card (not duplicated in Plan header).
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1, "must have exactly one plan-map-open key");
	let expand = bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).expect("Expand key drawn");
	assert!(inside(expand, map_card), "Expand key must sit inside the inline map card: {expand:?} vs {map_card:?}");
	assert!(!inside(expand, plan_card), "Plan header must not keep a duplicate Plan map button while inline map shows");

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "10-step inline plan map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "10-step inline plan map asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-calc-10step-1440");

	// Hovering an upcoming Plan row repaints and brightens its tethered inline node without manual
	// `window.refresh()`, and moving off onto blank background restores its resting pixels cleanly.
	let node2 = bounds_of(&mut cx, window, ElementId::Name("ow-right-map-node-2".into())).expect("node 2 drawn");
	let row2 = bounds_of(&mut cx, window, reg("lesson:plan-2-cell")).expect("plan row 2 drawn");
	let rest_pixels = pixels_in(&headless::capture(&mut cx, window), node2);
	cx.update_window(window, |_, window, cx| window.pointer_move(row2.center(), None, cx)).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let hovered_pixels = pixels_in(&headless::capture(&mut cx, window), node2);
	let hover_diff = rest_pixels.iter().zip(&hovered_pixels).map(|(a, b)| max_channel_diff(*a, *b)).max().unwrap_or(0);
	assert!(hover_diff >= 6, "hovering upcoming Plan row 2 did not brighten tethered inline node 2: max channel diff {hover_diff}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "hovering upcoming Plan row asked frames at rest");
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(10.), px(10.)), None, cx)).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let cleared_pixels = pixels_in(&headless::capture(&mut cx, window), node2);
	let clear_diff = rest_pixels.iter().zip(&cleared_pixels).map(|(a, b)| max_channel_diff(*a, *b)).max().unwrap_or(0);
	assert!(clear_diff <= 2, "moving pointer off Plan row 2 left tethered node 2 highlighted: max channel diff {clear_diff}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "clearing Plan row hover asked frames at rest");

	// Hovering visited node 0 highlights cleanly and rests without requesting extra frames.
	let node0 = bounds_of(&mut cx, window, ElementId::Name("ow-right-map-node-0".into())).expect("node 0 drawn");
	assert!(inside(node0, canvas), "node 0 escaped canvas: {node0:?} vs {canvas:?}");
	cx.update_window(window, |_, window, cx| window.pointer_move(node0.center(), None, cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "hovering inline node asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-calc-hover-1440");

	// Clicking visited node 0 jumps to its answered check in the reading column.
	cx.update(|cx| page.update(cx, |p, _| p.following = true));
	click_in_sight(&mut cx, window, ElementId::Name("ow-right-map-node-0".into()));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| (page.read(cx).following, page.read(cx).homework.scrolled_up)), (false, true), "clicking visited inline node did not jump to step 0");

	// Clicking Expand opens "The plan" modal cleanly.
	click_in_sight(&mut cx, window, ctl("lesson", "plan-map-open"));
	play_for(&mut cx, window, 400);
	assert!(cx.update(|cx| matches!(page.read(cx).enlarged, Some((Enlarged::Plan, _, _)))), "Expand did not open The plan modal");
}

/// Small 4-step diamond branching plan hugs content instead of stretching into a hollow box.
#[test]
fn small_four_step_branching_plan_hugs_content() {
	let (mut cx, window, _frame, _page) = open_plan_in(1440., 900., super::lesson_fixture::plan(1, Some(1)), false);
	let canvas = bounds_of(&mut cx, window, reg("ow-right:plan-map-canvas")).expect("4-step inline map canvas drawn");
	assert!(canvas.size.height <= px(120.), "4-step diamond stretched too tall: {:?}", canvas.size.height);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "4-step inline plan map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "4-step inline plan map asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-4step-1440");
}

/// Tall 16-step branching plan and open problem + plan fall back to the Plan header button.
#[test]
fn tall_plan_and_open_problem_fall_back_to_header_button() {
	// 3a: 16-step branching plan -> too tall/dense for inline map -> header button opens modal.
	let (mut cx, window, _frame, page) = open_plan_in(1440., 900., tall_sixteen_step_plan(), false);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "16-step plan must hide inline map");
	let plan_card = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card drawn");
	let btn = bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).expect("fallback Plan map header button drawn");
	assert!(inside(btn, plan_card), "fallback Plan map button must live in Plan header: {btn:?} vs {plan_card:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "16-step fallback breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "16-step fallback asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-16step-fallback-1440");

	click_in_sight(&mut cx, window, ctl("lesson", "plan-map-open"));
	play_for(&mut cx, window, 400);
	assert!(cx.update(|cx| matches!(page.read(cx).enlarged, Some((Enlarged::Plan, _, _)))), "fallback Plan map button did not open modal");

	// 3b: Open problem + 4-step branching plan -> open problem consumes room -> header button shown.
	let (mut cx, window, _frame, page) = open_plan_in(1440., 900., super::lesson_fixture::plan(1, Some(1)), false);
	cx.update(|cx| page.update(cx, |p, cx| p.set_fixture_open_problem(Some(spin_problem()), cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	// Scroll the right column down past the tall open problem so the Plan card is in sight.
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("scroll:ow-right"), ScrollDelta::Pixels(point(px(0.), px(-600.))), cx);
		window.render_frame(cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "open problem + plan must hide inline map");
	let plan_card = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card drawn below open problem");
	let btn = bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).expect("open problem fallback must show Plan map header button");
	assert!(inside(btn, plan_card), "open problem fallback button must sit in Plan header: {btn:?} vs {plan_card:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "open problem fallback asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-open-problem-fallback-1440");
}

/// Non-branching chain plan shows neither inline map nor Plan map header button.
#[test]
fn non_branching_chain_shows_neither_inline_map_nor_button() {
	let (mut cx, window, _frame, _page) = open_plan_in(1440., 900., chain_five_step_plan(), false);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "chain plan must not show inline map");
	assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).is_none(), "chain plan must not show Plan map button");
	assert!(bounds_of(&mut cx, window, ElementId::Name("txt:lesson:plan-0-num".into())).is_none(), "chain plan must not show branching step numbers");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "chain plan breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "chain plan asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-chain-1440");
}

/// Resizing across the room threshold and adding/removing Kept transition cleanly without
/// oscillation or duplicate control ids, and a 2200x1300 floating pair never stretches a short chat
/// or lets Space Sky paint behind the inline map card.
#[test]
fn resize_kept_floating_pair_and_space_sky_behave_cleanly() {
	// Resize across room threshold on the 10-step Calculus plan.
	let (mut cx, window, _frame, page) = open_plan_in(1440., 900., calc_ten_step_plan(), false);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "inline map starts visible at 1440x900");

	// Shrink window height so the 10-step plan leaves too little room -> hides inline map, shows header button.
	resize(&mut cx, window, size(px(1440.), px(620.)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "inline map must hide when window shrinks to 620 tall");
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1, "fallback header button must appear once");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "shrunk window asked frames at rest");

	// Grow back to 900 -> inline map returns cleanly, header button leaves.
	resize(&mut cx, window, size(px(1440.), px(900.)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "inline map must return at 1440x900");
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1, "must stay a single plan-map-open after restore");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "restored window asked frames at rest");

	// Adding enough Kept items to consume the room smoothly hides the inline map; clearing restores it.
	let kept_items: Vec<KeptItem> = (0..4)
		.map(|i| KeptItem {
			tool_call_id: format!("k{i}").into(),
			node_id: format!("n{i}").into(),
			phrase: Some(format!("Key idea {}", i + 1).into()),
			text: "The derivative measures instantaneous rate of change along a smooth curve.".into(),
			source: None,
		})
		.collect();
	cx.update(|cx| {
		page.update(cx, |p, cx| {
			let mut r = record_with_plan(calc_ten_step_plan());
			r.kept = kept_items;
			p.apply_record(r, false, cx);
		});
	});
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "4 Kept cards must push inline map to header fallback");
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Kept fallback asked frames at rest");

	// Clearing Kept restores the inline map cleanly at 0 frames at rest.
	cx.update(|cx| {
		page.update(cx, |p, cx| {
			p.apply_record(record_with_plan(calc_ten_step_plan()), false, cx);
		});
	});
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "clearing Kept must restore inline map");
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "restored inline map after clearing Kept asked frames at rest");

	// Wide floating pair (2200x1300) with short chat + 10-step branching plan + Space Sky.
	let (mut cx, window, _frame, _page) = open_plan_in(2200., 1300., calc_ten_step_plan(), true);
	let page_box = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:ow:lesson:very-wide|")))
				.map(|el| el.bounds())
		})
		.unwrap()
		.expect("very-wide lesson page");
	let chat_box = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:ow:lesson:middle|")))
				.map(|el| el.bounds())
		})
		.unwrap()
		.expect("chat column");
	let map_card = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("inline map drawn on 2200x1300");
	assert!(chat_box.size.height < page_box.size.height - px(64.), "inline map must not stretch short floating pair: chat {:?} in page {:?}", chat_box.size.height, page_box.size.height);
	assert!(chat_box.size.height >= px(959.), "floating pair must keep PAIR_LEAST: {:?}", chat_box.size.height);
	// Space Sky stars must never paint behind the inline Plan map card.
	let shown_stars = stars(&mut cx, window);
	assert!(!shown_stars.is_empty(), "Space Sky must draw stars at 2200x1300");
	for star in &shown_stars {
		assert!(!star.shown.intersects(&map_card), "Space Sky star {:?} painted behind inline Plan map card {map_card:?}", star.shown);
	}
	let breaches = check_frame_rules(&mut cx, window, Width::VeryWide);
	assert!(breaches.is_empty(), "2200x1300 floating pair inline map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "2200x1300 floating pair asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-floating-2200");
}
