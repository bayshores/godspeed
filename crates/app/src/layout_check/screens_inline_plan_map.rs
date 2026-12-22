//! Inline right-column branching Plan map: visual, behavioral, resize hysteresis, floating-pair
//! height invariance, and clean-fog glass clearance checks across all key states.

use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, ScrollDelta, SharedString, point, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, SPACE, after_choice_record, choice_question, plain_chat_record};
use super::lesson_views::{load_arrival, play_for};
use super::pixels::{max_channel_diff, pixels_in};
use super::reach::click_in_sight;
use super::screens_problem_choices::spin_problem;
use super::screens_space_sky::sky_data;
use super::{check_frame_rules, frames_asked_at_rest, open_in, open_whole_in, resize, settle, views};
use crate::derive::plan_window::PlanCardSize;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson::{KeptItem, LessonPlan, LessonRecord, PlanStep, StepJump};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_sheets::VisualFigure;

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

/// Realistic 16-step branching Machine Learning plan (12 ranks): too wide for horizontal LR in the
/// 368 pt column, so it switches automatically to top-to-bottom (`RankDir::TB`) once the Plan card
/// is compacted to leave vertical room below Step 7.
fn ml_sixteen_step_plan() -> LessonPlan {
	let titles = [
		"Vectors and dot products",
		"Partial derivatives",
		"Eigenvalues and matrices",
		"Probability and Bayes",
		"Linear regression",
		"k-Nearest Neighbors",
		"Loss functions and gradients",
		"Bias-variance and overfitting",
		"Decision trees",
		"Logistic regression",
		"Regularization (L1 and L2)",
		"Random forests and boosting",
		"Support vector machines",
		"Neural networks and backprop",
		"PCA and dimensionality reduction",
		"Model evaluation and cross-validation",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("ml_{i}")),
			title: SharedString::from(title),
			jump: (i == 0).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((2, 2)) }),
			visited: i == 0,
		})
		.collect();
	let links = vec![
		(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (3, 5), (4, 6), (5, 6),
		(6, 7), (7, 8), (7, 9), (8, 10), (9, 10), (10, 11), (10, 12),
		(11, 13), (12, 13), (13, 14), (14, 15),
	];
	LessonPlan { steps, done: 1, current: Some(1), links }
}

/// 14-step near-linear branching plan (13 ranks) verifying tall vertical TB routing.
fn fourteen_step_tb_plan() -> LessonPlan {
	let steps = (0..14)
		.map(|i| PlanStep {
			id: SharedString::from(format!("chain14_{i}")),
			title: SharedString::from(format!("Linear algebra topic {}", i + 1)),
			jump: (i == 0).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((1, 1)) }),
			visited: i < 2,
		})
		.collect();
	let mut links: Vec<(usize, usize)> = (0..12).map(|i| (i, i + 1)).collect();
	links.push((4, 13));
	links.push((13, 6));
	LessonPlan { steps, done: 2, current: Some(2), links }
}

const VECTOR_PLOT_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 420 200">
  <line x1="40" y1="165" x2="385" y2="165" stroke="#8a8f98" stroke-width="1.5"/>
  <line x1="40" y1="165" x2="40" y2="22" stroke="#8a8f98" stroke-width="1.5"/>
  <line x1="40" y1="165" x2="290" y2="62" stroke="#7fb3ff" stroke-width="2.5"/>
  <line x1="40" y1="165" x2="255" y2="145" stroke="#9be5b0" stroke-width="2.5"/>
  <line x1="290" y1="62" x2="284" y2="143" stroke="#d0d4dc" stroke-width="1.2" stroke-dasharray="4 4"/>
  <text x="298" y="58" fill="#e6e9ef" font-size="13">u = (3, 2)</text>
  <text x="262" y="148" fill="#9be5b0" font-size="13">v = (3, 0.4)</text>
  <text x="150" y="185" fill="#a8aeb8" font-size="12">Projection of u onto v</text>
</svg>"##;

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
	assert!(canvas.size.height >= px(84.) && canvas.size.height <= px(360.), "inline map well height out of range: {:?}", canvas.size.height);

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
/// and keeps clean fog behind the inline map card.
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
			analogy: None,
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

	// Wide floating pair (2200x1300) with short chat + 10-step branching plan over clean dark fog.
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
	let _map_card = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("inline map drawn on 2200x1300");
	assert!(chat_box.size.height < page_box.size.height - px(64.), "inline map must not stretch short floating pair: chat {:?} in page {:?}", chat_box.size.height, page_box.size.height);
	assert!(chat_box.size.height >= px(959.), "floating pair must keep PAIR_LEAST: {:?}", chat_box.size.height);
	let breaches = check_frame_rules(&mut cx, window, Width::VeryWide);
	assert!(breaches.is_empty(), "2200x1300 floating pair inline map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "2200x1300 floating pair asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-floating-2200");
}

/// Exact user scenario: 16-step branching Machine Learning plan compacted to 7 rows at 1440x900
/// alongside a vector plot and active quiz over spotless dark fog -> inline TB Plan map shows
/// cleanly below Step 7 and header Map button is omitted; expanding to all 16 rows hides the
/// inline map and restores the header Map button. Also verifies 14-step TB routing.
#[test]
fn sixteen_step_ml_plan_shows_inline_tb_map_when_compacted_and_hides_when_expanded() {
	let (mut cx, window, frame, page) = open_plan_in(1440., 900., ml_sixteen_step_plan(), true);
	// Attach a vector plot visual and an active multiple-choice quiz to match the real lesson screen.
	cx.update(|cx| {
		page.update(cx, |p, cx| {
			let mut r = plain_chat_record(CHAT_ID, "Machine learning foundations", Some(SPACE), false);
			r.plan_running = true;
			r.plan = ml_sixteen_step_plan();
			r.items = vec![
				RecordItem::Teacher("A dot product measures how much two feature vectors point in the same direction, $\\mathbf{u} \\cdot \\mathbf{v} = \\|\\mathbf{u}\\|\\|\\mathbf{v}\\|\\cos\\theta$.".into()),
				RecordItem::Visual(VisualFigure { tool_call_id: "vis_vec".into(), svg: VECTOR_PLOT_SVG.into(), failed: None }),
			];
			r.pending = Some(choice_question());
			p.apply_record(r, false, cx);
		});
		frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(true, 7), cx));
	});
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);

	// 1. Spotless clean fog: zero reg:graph:canvas mounted behind panels.
	let has_graph_canvas = cx
		.update_window(window, |_, window, _| {
			window.elements().into_iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("reg:graph:canvas")))
		})
		.unwrap();
	assert!(!has_graph_canvas, "16-step ML lesson must render clean fog with no reg:graph:canvas behind panels");

	// 2. Inline TB Plan map IS shown below Step 7 and header Map button is hidden.
	let plan_card = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card drawn");
	let map_card = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("16-step ML plan compacted to 7 rows must show inline TB Plan map");
	let canvas = bounds_of(&mut cx, window, reg("ow-right:plan-map-canvas")).expect("Inline TB map canvas drawn");
	assert!(map_card.top() >= plan_card.bottom(), "Inline TB Plan map must sit below Step 7 card");
	assert_eq!(count_of(&mut cx, window, ctl("lesson", "plan-map-open")), 1, "must have exactly one plan-map-open key");
	let expand = bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).expect("Enlarge key drawn");
	assert!(inside(expand, map_card), "Enlarge key must live inside inline map card, not Plan header");

	// Verify top-to-bottom orientation: rank 0 (node 0) sits well above final rank (node 15), and all 16 nodes stay inside canvas.
	let node0 = bounds_of(&mut cx, window, ElementId::Name("ow-right-map-node-0".into())).expect("node 0 drawn");
	let node15 = bounds_of(&mut cx, window, ElementId::Name("ow-right-map-node-15".into())).expect("node 15 drawn");
	assert!(node0.bottom() < node15.top(), "TB map must place node 0 above node 15: {node0:?} vs {node15:?}");
	for idx in 0..16 {
		let b = bounds_of(&mut cx, window, ElementId::Name(format!("ow-right-map-node-{idx}").into()))
			.unwrap_or_else(|| panic!("node {idx} missing in 16-step TB map"));
		assert!(inside(b, canvas), "node {idx} escaped inline TB map canvas: {b:?} vs {canvas:?}");
	}

	// Hover tether works on TB map nodes too.
	let row2 = bounds_of(&mut cx, window, reg("lesson:plan-2-cell")).expect("plan row 2 drawn");
	let node2 = bounds_of(&mut cx, window, ElementId::Name("ow-right-map-node-2".into())).expect("node 2 drawn");
	let rest_px = pixels_in(&headless::capture(&mut cx, window), node2);
	cx.update_window(window, |_, window, cx| window.pointer_move(row2.center(), None, cx)).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let hov_px = pixels_in(&headless::capture(&mut cx, window), node2);
	let diff = rest_px.iter().zip(&hov_px).map(|(a, b)| max_channel_diff(*a, *b)).max().unwrap_or(0);
	assert!(diff >= 6, "hovering Step 3 row did not brighten tethered TB node 2: diff {diff}");
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(10.), px(10.)), None, cx)).unwrap();
	settle(&mut cx, window);

	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "16-step ML compact-7 TB map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "16-step ML compact-7 asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-ml-16step-compact7-1440");

	// 3. Expanding Plan card to all 16 rows leaves too little room -> inline map hides & header Map button appears.
	cx.update(|cx| frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(false, 7), cx)));
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "Expanded 16-row ML plan must hide inline map");
	let exp_plan = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Expanded Plan card");
	let header_map = bounds_of(&mut cx, window, ctl("lesson", "plan-map-open")).expect("Header Map button must return when expanded");
	assert!(inside(header_map, exp_plan), "Header Map button must live in Plan header when expanded");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "16-step ML expanded breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "16-step ML expanded asked frames at rest");
	headless::save_picture(&mut cx, window, "inline-map-ml-16step-expanded-1440");

	// 4. 14-step near-linear branching plan (13 ranks) compacted to 3 rows -> inline TB map shown cleanly.
	let (mut cx14, win14, frame14, _page14) = open_plan_in(1440., 900., fourteen_step_tb_plan(), false);
	cx14.update(|cx| frame14.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(true, 3), cx)));
	play_for(&mut cx14, win14, 450);
	settle(&mut cx14, win14);
	assert!(bounds_of(&mut cx14, win14, reg("ow-right:plan-map")).is_some(), "14-step TB plan compacted to 3 rows must show inline TB map");
	let n0 = bounds_of(&mut cx14, win14, ElementId::Name("ow-right-map-node-0".into())).expect("14-step node 0");
	let n12 = bounds_of(&mut cx14, win14, ElementId::Name("ow-right-map-node-12".into())).expect("14-step node 12");
	assert!(n0.bottom() < n12.top(), "14-step TB map must lay out top-to-bottom");
	let breaches = check_frame_rules(&mut cx14, win14, Width::Wide);
	assert!(breaches.is_empty(), "14-step TB map breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx14, win14), 0, "14-step TB map asked frames at rest");
	headless::save_picture(&mut cx14, win14, "inline-map-14step-tb-1440");
}
