//! Minimizable and draggable right-column Plan card: header toggle, bottom vertical resize drag
//! with zero frame-0 jump, frozen floating-pair height and inline Plan map during drag, inline
//! Plan map reveal after compacting, keyboard stepping, single-step hiding, short-plan dead-click
//! protection, and full window-shape layout gate checks (`720x900`, `1100x800`, `1440x560`,
//! `720x600`, `1440x900`, `2200x1300`).

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, SharedString, point, px, size};
use gs_base::clock;
use gs_core::session::tool_activity::ToolCategory;

use super::lesson_fixture::{CHAT_ID, SPACE, after_choice_record, plain_chat_record};
use super::lesson_views::{load_arrival, play_for};
use super::reach::click_in_sight;
use super::screens_haptics::{drag_to, let_go, press};
use super::screens_space_sky::sky_data;
use super::{check_frame_rules, frames_asked_at_rest, open_in, open_whole_in, settle, tab_to, views};
use crate::derive::plan_window::PlanCardSize;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::os::haptic::taps;
use crate::pages::Place;
use crate::pages::lesson::LessonPage;
use crate::records::lesson::{LessonPlan, PlanStep, StepJump};
use crate::records::lesson_items::{RecordItem, ToolCallItem, ToolGroupRecord};

fn sixteen_step_branching_plan() -> LessonPlan {
	let titles = [
		"Functions and graphs",
		"Limits and limit laws",
		"Continuity and intermediate value theorem",
		"Derivative definition from first principles",
		"Differentiation rules",
		"Chain rule and implicit differentiation",
		"Related rates",
		"Mean value theorem",
		"Curve sketching and extrema",
		"Optimization and L'Hopital",
		"Antiderivatives and area",
		"Definite integrals and Riemann sums",
		"Fundamental theorem of calculus",
		"Substitution and symmetry",
		"Integration by parts",
		"Improper integrals and convergence",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("step16_{i}")),
			title: SharedString::from(title),
			jump: (i < 5).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((1, 1)) }),
			visited: i < 5,
		})
		.collect();
	let mut links: Vec<(usize, usize)> = (0..15).map(|i| (i, i + 1)).collect();
	links.push((2, 5));
	links.push((5, 8));
	LessonPlan { steps, done: 5, current: Some(5), links }
}

fn ten_step_branching_plan() -> LessonPlan {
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
			jump: (i < 4).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((1, 1)) }),
			visited: i < 4,
		})
		.collect();
	let links = vec![(0, 1), (1, 2), (1, 3), (2, 4), (3, 4), (4, 5), (4, 6), (5, 7), (6, 7), (7, 8), (8, 9)];
	LessonPlan { steps, done: 4, current: Some(4), links }
}

fn short_plan(count: usize) -> LessonPlan {
	let steps = (0..count)
		.map(|i| PlanStep { id: SharedString::from(format!("short_{i}")), title: SharedString::from(format!("Topic {}", i + 1)), jump: None, visited: i == 0 && count > 1 })
		.collect();
	LessonPlan { steps, done: usize::from(count > 1), current: Some(usize::from(count > 1).min(count.saturating_sub(1))), links: Vec::new() }
}

fn open_plan(w: f32, h: f32, plan: LessonPlan, with_sky: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, Entity<LessonPage>) {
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
		let mut r = after_choice_record();
		r.plan = plan;
		r.pending = None;
		r
	};
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	(cx, window, frame, page)
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(id).filter(|el| el.visible()).map(|el| el.bounds())).unwrap()
}

fn region_bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with(prefix)))
			.map(|el| el.bounds())
	})
	.unwrap()
}

/// Compacting a tall 10-step branching plan on a short `1440x560` window or a 16-step plan at
/// `1440x900` frees vertical room and reveals the inline `Plan map` card below `Kept`, and every
/// required window shape passes all layout rules at 0 frames at rest.
#[test]
fn header_toggle_compacts_reveals_inline_map_and_passes_all_window_shapes() {
	// 1. 1440x620 with 10-step branching plan: expanded hides inline map, and compacting to 3 rows
	//    frees vertical room and smoothly reveals the inline Plan map card below!
	let (mut cx, window, frame, _page) = open_plan(1440., 620., ten_step_branching_plan(), false);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "expanded 10-step plan at 1440x620 must hide inline map");
	let exp_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card").size.height;
	headless::save_picture(&mut cx, window, "plan-resize-expanded-1440x620");

	click_in_sight(&mut cx, window, ctl("lesson", "plan-toggle-compact"));
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	let cmp_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("compacted Plan card").size.height;
	assert!(cmp_h < exp_h - px(120.), "compacting must shrink Plan card height: {cmp_h:?} vs {exp_h:?}");
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(true, 3));
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "compacting on 1440x620 must reveal inline Plan map");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "compact 1440x620 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "compact 1440x620 asked frames at rest");
	headless::save_picture(&mut cx, window, "plan-resize-compact-3row-map-1440x620");

	// 1b. Short 1440x560 window shape: expanded and compact 3-row both pass with 0 breaches.
	let (mut cx, window, _frame, _page) = open_plan(1440., 560., ten_step_branching_plan(), false);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "expanded 1440x560 breaches:\n{}", breaches.join("\n"));
	click_in_sight(&mut cx, window, ctl("lesson", "plan-toggle-compact"));
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "compact 1440x560 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "compact 1440x560 asked frames at rest");
	headless::save_picture(&mut cx, window, "plan-resize-compact-3row-1440x560");

	// 2. 1440x900 with 16-step branching plan: expanded -> compact 3-row -> inline map check.
	let (mut cx, window, _frame, _page) = open_plan(1440., 900., sixteen_step_branching_plan(), false);
	let exp_16_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("16-step Plan card").size.height;
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "expanded 16-step 1440x900 breaches:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "plan-resize-expanded-1440x900");

	click_in_sight(&mut cx, window, ctl("lesson", "plan-toggle-compact"));
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	let cmp_16_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("compacted 16-step Plan card").size.height;
	assert!(cmp_16_h < exp_16_h - px(300.), "16-step compact did not shrink card enough: {cmp_16_h:?} vs {exp_16_h:?}");
	for idx in 4..=6 {
		assert!(bounds_of(&mut cx, window, reg(&format!("lesson:plan-{idx}-cell"))).is_some(), "step {idx} missing in 3-row window around step 5");
	}
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-0-cell")).is_none());
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-15-cell")).is_none());
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "compact 3-row 1440x900 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "compact 3-row 1440x900 asked frames at rest");
	headless::save_picture(&mut cx, window, "plan-resize-compact-3row-1440x900");

	// 3. Remaining required window shapes: 1100x800, 720x900, 720x600.
	for (w, h, width_class, tag, expect_right) in [
		(1100., 800., Width::Medium, "plan-resize-1100x800", true),
		(720., 900., Width::Narrow, "plan-resize-720x900", false),
		(720., 600., Width::Narrow, "plan-resize-720x600", false),
	] {
		let (mut cx, window, frame, _page) = open_plan(w, h, ten_step_branching_plan(), false);
		if expect_right {
			cx.update(|cx| frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(true, 3), cx)));
			play_for(&mut cx, window, 400);
			settle(&mut cx, window);
			assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-toggle-compact")).is_some(), "{tag} must show compact toggle");
			assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).is_some(), "{tag} must show resize handle");
		} else {
			assert!(bounds_of(&mut cx, window, reg("lesson:narrow-plan-bar")).is_some(), "{tag} must keep narrow_plan_bar");
			assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).is_none(), "{tag} must not show right-column resize handle");
		}
		let breaches = check_frame_rules(&mut cx, window, width_class);
		assert!(breaches.is_empty(), "{tag} breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{tag} asked frames at rest");
		headless::save_picture(&mut cx, window, tag);
	}
}

/// Active drag on `2200x1300` keeps `y0` (floating pair vertical centering) and `inline_map_slot`
/// frozen (zero cursor-fighting / zero flicker), snaps to 1 row when dragged past min (never 0,
/// single active step unclipped), promotes back to Expanded when dragged past `N`, and settles
/// cleanly with 0 breaches.
#[test]
fn bottom_handle_drag_freezes_floating_pair_clamps_to_one_and_expands_at_full() {
	let (mut cx, window, frame, _page) = open_plan(2200., 1300., ten_step_branching_plan(), true);
	let chat_before = region_bounds(&mut cx, window, "reg:ow:lesson:middle|").expect("chat column");
	let plan_before = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card");
	let map_before = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("inline map starts visible at 2200x1300");
	let handle = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("bottom drag handle");
	let start = handle.center();
	let taps_before = taps::so_far();

	// Press handle: frame 0 must have 0.0 px jump in Plan card height!
	press(&mut cx, window, start);
	let plan_on_down = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("Plan card on mouse_down");
	assert!(
		(plan_on_down.size.height - plan_before.size.height).abs() < px(1.0),
		"Frame-0 mouse_down jump: before {:?}, on_down {:?}",
		plan_before.size.height,
		plan_on_down.size.height
	);

	// Drag upward in steps past 1 row -> card shrinks continuously, chat.top() stays frozen, inline map stays frozen!
	let mut mid_saved = false;
	for step in 1..=20 {
		let y = start.y - px(step as f32 * 26.);
		drag_to(&mut cx, window, point(start.x, y));
		let chat_now = region_bounds(&mut cx, window, "reg:ow:lesson:middle|").expect("chat mid-drag");
		assert!(
			(chat_now.top() - chat_before.top()).abs() < px(1.0),
			"floating pair y0 shifted mid-drag (cursor fighting): before {:?}, now {:?}",
			chat_before.top(),
			chat_now.top()
		);
		assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "inline map flickered off mid-drag at step {step}");
		if step == 8 && !mid_saved {
			headless::save_picture(&mut cx, window, "plan-resize-mid-drag-2200x1300");
			mid_saved = true;
		}
	}
	assert!(taps::so_far() > taps_before, "haptic snap did not fire across row transitions during drag");

	// Release past 1 row -> clamps cleanly to 1 visible row (never 0), single active step legible and unclipped!
	let_go(&mut cx, window, point(start.x, start.y - px(520.)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(true, 1));
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-4-cell")).is_some(), "single active step 4 must stay visible at k = 1");
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-3-cell")).is_none(), "neighbor step 3 must be tucked at k = 1");
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-5-cell")).is_none(), "neighbor step 5 must be tucked at k = 1");
	let map_after = bounds_of(&mut cx, window, reg("ow-right:plan-map")).expect("inline map visible after 1-row settle");
	assert!(map_after.top() < map_before.top() - px(100.), "inline map did not glide up into freed space");
	let breaches = check_frame_rules(&mut cx, window, Width::VeryWide);
	assert!(breaches.is_empty(), "1-row settled 2200x1300 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "1-row settled 2200x1300 asked frames at rest");
	headless::save_picture(&mut cx, window, "plan-resize-compact-1row-2200x1300");

	// Drag down past all 10 rows -> promotes back to Expanded (`compact == false`) while preserving `compact_rows == 1`.
	let handle2 = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle at 1 row").center();
	press(&mut cx, window, handle2);
	for step in 1..=20 {
		drag_to(&mut cx, window, point(handle2.x, handle2.y + px(step as f32 * 30.)));
	}
	let_go(&mut cx, window, point(handle2.x, handle2.y + px(600.)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(false, 1));
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-0-cell")).is_some(), "all steps visible after dragging past total");
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-9-cell")).is_some(), "last step visible after dragging past total");
	let breaches = check_frame_rules(&mut cx, window, Width::VeryWide);
	assert!(breaches.is_empty(), "re-expanded 2200x1300 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "re-expanded 2200x1300 asked frames at rest");

	// Also capture 1440x900 1-row and mid-drag pictures for visual inspection.
	let (mut cx, window, _frame, _page) = open_plan(1440., 900., ten_step_branching_plan(), false);
	let h1440 = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle 1440").center();
	press(&mut cx, window, h1440);
	for step in 1..=10 {
		drag_to(&mut cx, window, point(h1440.x, h1440.y - px(step as f32 * 24.)));
	}
	headless::save_picture(&mut cx, window, "plan-resize-mid-drag-1440x900");
	for step in 11..=22 {
		drag_to(&mut cx, window, point(h1440.x, h1440.y - px(step as f32 * 24.)));
	}
	let_go(&mut cx, window, point(h1440.x, h1440.y - px(528.)));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "1-row 1440x900 breaches:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "plan-resize-compact-1row-1440x900");
}

/// 1-step plan hides both toggle and drag handle; short 3-step plan with saved `compact_rows = 5`
/// shrinks cleanly without clobbering `5`; keyboard keys and double-click on `ctl:lesson:plan-resize`
/// step and toggle cleanly.
#[test]
fn single_step_hides_controls_short_plan_has_no_dead_click_and_keyboard_steps_work() {
	// 1-step plan: neither toggle nor drag handle renders.
	let (mut cx, window, _frame, _page) = open_plan(1440., 900., short_plan(1), false);
	assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-toggle-compact")).is_none(), "1-step plan must hide compact toggle");
	assert!(bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).is_none(), "1-step plan must hide resize handle");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "1-step plan breaches:\n{}", breaches.join("\n"));

	// 3-step plan with saved `compact_rows = 5`: clicking Compact shrinks to 2 rows and preserves 5!
	let (mut cx, window, frame, _page) = open_plan(1440., 900., short_plan(3), false);
	cx.update(|cx| frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(false, 5), cx)));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", "plan-toggle-compact"));
	play_for(&mut cx, window, 400);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(true, 5));
	let visible_count = (0..3).filter(|i| bounds_of(&mut cx, window, reg(&format!("lesson:plan-{i}-cell"))).is_some()).count();
	assert_eq!(visible_count, 2, "3-step plan with saved compact_rows=5 must shrink to 2 rows (zero dead click)");

	// Keyboard stepping on focused `ctl:lesson:plan-resize`: Home -> 1 row, End -> expanded, Up -> 2 rows.
	let handle_id = ctl("lesson", "plan-resize");
	tab_to(&mut cx, window, &handle_id);
	cx.update_window(window, |_, window, cx| window.press("home", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(true, 1));
	cx.update_window(window, |_, window, cx| window.press("end", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(false, 1));
	cx.update_window(window, |_, window, cx| window.press("up", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(true, 2));

	// Double-click on drag handle toggles back to expanded.
	let at = bounds_of(&mut cx, window, handle_id).expect("handle").center();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().plan_card_size()), PlanCardSize::new(false, 2));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "keyboard/double-click plan resize asked frames at rest");
}

/// Fast click (press + release before a paint) never sticks in `Dragging`, dragging up on
/// `1440x620` keeps `ow-right:plan-map-room` `Presence` alive so the newly revealed inline map
/// glides open across frames, and re-grabbing mid-settle starts from the live settling height.
#[test]
fn fast_click_never_sticks_drag_preserves_inline_map_presence_and_mid_settle_regrab_has_no_jump() {
	// 1. Fast press + release without an intervening render frame must exit `Dragging` cleanly.
	let (mut cx, window, _frame, _page) = open_plan(1440., 900., ten_step_branching_plan(), false);
	let at = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle").center();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-4-cell")).is_some(), "fast click left Plan card stuck in DragAperture");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "fast click asked frames at rest");

	// 2. Dragging up on `1440x620` keeps `ow-right:plan-map-room` `Presence` alive so on release
	//    the newly revealed inline Plan map glides open over multiple frames rather than snapping.
	let (mut cx, window, _frame, _page) = open_plan(1440., 620., ten_step_branching_plan(), false);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "expanded 10-step hides inline map at 1440x620");
	let start = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle 620").center();
	press(&mut cx, window, start);
	for step in 1..=12 {
		drag_to(&mut cx, window, point(start.x, start.y - px(step as f32 * 22.)));
	}
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_none(), "inline map stayed frozen hidden during drag");
	// Dispatch raw MouseUp without `settle` so we film the real 120 Hz Presence glide frame by frame.
	let release_at = point(start.x, start.y - px(264.));
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: release_at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	let mut map_heights = Vec::new();
	for _ in 0..70 {
		super::step_frame(&mut cx, window);
		if let Some(b) = bounds_of(&mut cx, window, ElementId::Name("ow-right:plan-map-room".into())) {
			map_heights.push(f32::from(b.size.height));
		}
	}
	let full = *map_heights.last().expect("inline map appeared after drag release");
	let intermediate = map_heights.iter().filter(|h| **h > 2. && **h < full - 4.).count();
	assert!(intermediate >= 4, "inline map popped instead of gliding via Presence after drag release: {map_heights:.1?}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "inline map after drag release asked frames at rest");

	// 3. Re-grabbing while `DragPhase::Settling` is in flight starts from live settling height,
	//    never jumping back to stale pre-drag `idle_rows_h`.
	let (mut cx, window, _frame, _page) = open_plan(1440., 900., ten_step_branching_plan(), false);
	let start = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle 900").center();
	press(&mut cx, window, start);
	for step in 1..=7 {
		drag_to(&mut cx, window, point(start.x, start.y - px(step as f32 * 25.)));
	}
	let release_900 = point(start.x, start.y - px(175.));
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: release_900, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	// Step 2 frames into `Settling`, measure live card height, then grab the handle again.
	super::step_frame(&mut cx, window);
	super::step_frame(&mut cx, window);
	let mid_settle_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("card mid-settle").size.height;
	let grab_at = bounds_of(&mut cx, window, ctl("lesson", "plan-resize")).expect("handle mid-settle").center();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: grab_at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	super::step_frame(&mut cx, window);
	let on_regrab_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("card on mid-settle regrab").size.height;
	assert!(
		(on_regrab_h - mid_settle_h).abs() < px(2.0),
		"mid-settle regrab jumped from {mid_settle_h:?} to {on_regrab_h:?} (stale idle_rows_h)"
	);
	let_go(&mut cx, window, grab_at);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "mid-settle regrab asked frames at rest");
}

/// Combined 5-track smoke check: unified Space Sky behind floating glass panels, duplicate title
/// hidden then distinct topic title shown, compacted 3-row Plan card revealing the inline Plan
/// map below, and an inline collapsible glass tool row (collapsed and unfolded) in the chat stream.
#[test]
fn combined_five_tracks_render_harmoniously_at_1440_and_2200() {
	let tool_group = ToolGroupRecord {
		first_call_id: "call_pack5_1".into(),
		items: vec![
			ToolCallItem {
				call_id: "call_pack5_1".into(),
				tool_name: "read_space".into(),
				category: ToolCategory::Space,
				running_label: "Looking at Probability".into(),
				settled_label: "Checked Probability".into(),
				running: false,
				is_error: false,
				input_preview: Some("Probability".into()),
				input_is_code: false,
				copy_text: None,
				output_preview: Some("Topics: 12\nFiles: 3".into()),
				output_trimmed: false,
			},
			ToolCallItem {
				call_id: "call_pack5_2".into(),
				tool_name: "read_passage".into(),
				category: ToolCategory::File,
				running_label: "Reading Lecture 4.pdf".into(),
				settled_label: "Read Lecture 4.pdf".into(),
				running: false,
				is_error: false,
				input_preview: Some("Lecture 4.pdf, p. 4".into()),
				input_is_code: false,
				copy_text: None,
				output_preview: Some("Bayes' rule: P(A|B) = P(B|A) P(A) / P(B).".into()),
				output_trimmed: false,
			},
		],
	};

	// 1. 1440x900: unified Sky + duplicate title ("Probability") hidden + compact 3-row Plan + inline map + collapsed inline tool row.
	let (mut cx, window, frame, page) = open_plan(1440., 900., ten_step_branching_plan(), true);
	let make_record = |title: &str| {
		let mut r = plain_chat_record(CHAT_ID, title, Some(SPACE), false);
		r.plan_running = true;
		r.plan = ten_step_branching_plan();
		r.items = vec![
			RecordItem::Learner("Walk me through Bayes' rule and differentiation rules.".into(), Vec::new()),
			RecordItem::Teacher("Let me check your space and lecture notes first.".into()),
			RecordItem::ToolGroup(tool_group.clone()),
			RecordItem::Teacher("Start with the joint probability $P(A \\cap B) = P(A \\mid B) P(B)$, then invert to get Bayes' rule.".into()),
		];
		r
	};
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(true, 3), cx));
		page.update(cx, |p, cx| p.apply_record(make_record("Introduction to probability and statistical inference"), false, cx));
	});
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, ctl("head", "title")).is_none(), "duplicate space title must be hidden");
	assert!(bounds_of(&mut cx, window, ctl("head", "more")).is_some(), "More key stays visible when duplicate title hides");
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "inline Plan map shows under compacted 3-row Plan card");
	assert!(bounds_of(&mut cx, window, ctl("lesson", "tool-group-2")).is_some(), "inline glass tool row must render");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "combined hidden-title 1440 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "combined hidden-title 1440 asked frames at rest");
	headless::save_picture(&mut cx, window, "pack5-combined-hidden-title-1440");

	// 2. Distinct topic title fades in + unfold the inline glass tool row in place.
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(make_record("Bayes' rule and limits"), false, cx)));
	play_for(&mut cx, window, 350);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, ctl("head", "title")).is_some(), "distinct topic title must appear");
	click_in_sight(&mut cx, window, ctl("lesson", "tool-group-2"));
	play_for(&mut cx, window, 350);
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "combined distinct-unfolded 1440 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "combined distinct-unfolded 1440 asked frames at rest");
	headless::save_picture(&mut cx, window, "pack5-combined-distinct-unfolded-1440");

	// 3. 2200x1300 floating pair: unified Sky visible all around + distinct title + compact Plan + inline Plan map + inline tool row.
	let (mut cx, window, frame, page) = open_plan(2200., 1300., ten_step_branching_plan(), true);
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.set_plan_card_size(PlanCardSize::new(true, 3), cx));
		page.update(cx, |p, cx| p.apply_record(make_record("Bayes' rule and limits"), false, cx));
	});
	play_for(&mut cx, window, 450);
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:plan-map")).is_some(), "inline Plan map shows at 2200x1300");
	assert!(bounds_of(&mut cx, window, ctl("lesson", "tool-group-2")).is_some(), "inline tool row shows at 2200x1300");
	let breaches = check_frame_rules(&mut cx, window, Width::VeryWide);
	assert!(breaches.is_empty(), "combined floating 2200 breaches:\n{}", breaches.join("\n"));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "combined floating 2200 asked frames at rest");
	headless::save_picture(&mut cx, window, "pack5-combined-floating-2200");
}
