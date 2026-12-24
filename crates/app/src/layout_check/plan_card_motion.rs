//! The right column's Plan card in motion, frame by frame in the drawn window at 120 frames a
//! second: the lit step's fill slides to the step the plan moves on to, a step's mark fades to its
//! new look, the words that change where they stand cross-fade with no empty frame, and the Kept
//! card glides open and shut. Nothing asks for frames at rest, and under Reduce Motion places
//! change at once while tones fade briefly.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Context, ElementId, Entity, HeadlessAppContext, IntoElement, Pixels, Render, ScrollHandle, SharedString, Window, div, point, px, size};
use image::Rgba;

use super::pixels::{drawn_middle, max_channel_diff, pixels_in};
use super::screens_one_window_p2::apply_zoom;
use super::{frames_asked_at_rest, heard, settle, step_frame};
use crate::derive::plan_window::PlanCardSize;
use crate::headless::{self, Picture};
use crate::kit::one_window::right_plan::{RightPlanData, RightPlanStep};
use crate::kit::one_window::right_plan_resize::OnPlanSize;
use crate::kit::one_window::right_switcher::{RightWorkspaceModel, right_workspace_column};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::records::lesson::KeptItem;
use crate::view_state::RightTab;

const TITLES: [&str; 4] = ["False positives", "Bayes' rule", "Base rates", "Updating twice"];

/// A plan of four steps, the first `current` done and the next one current.
fn plan(current: usize) -> RightPlanData {
	let steps = TITLES
		.iter()
		.enumerate()
		.map(|(at, title)| RightPlanStep { id: format!("step-{at}").into(), title: (*title).into(), done: at < current, current: at == current, jump_to: None, graded_right: None })
		.collect();
	RightPlanData {
		steps,
		links: vec![(0, 1), (0, 2), (1, 3), (2, 3)],
		done: current,
		total: TITLES.len(),
		current: Some(current),
		is_homework: false,
		problems: Vec::new(),
		problems_blocked: None,
		on_map: Some(Rc::new(|_, _| {})),
		on_jump_step: None,
		on_pick_problem: None,
	}
}

/// A plan with every step done and none current, so no step is lit and no fill is under the marks.
fn finished() -> RightPlanData {
	let mut done = plan(TITLES.len());
	done.current = None;
	done
}

fn kept(text: &str) -> KeptItem {
	KeptItem { tool_call_id: text.to_owned().into(), node_id: text.to_owned().into(), text: SharedString::from(text.to_owned()), phrase: None, analogy: None, source: None }
}

struct Probe {
	plan: RightPlanData,
	plan_size: PlanCardSize,
	kept: Vec<KeptItem>,
	urgent_deadline_badge: Option<SharedString>,
	scroll: ScrollHandle,
}

impl Render for Probe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		// Gray, not the look's black, so the lit fill (a darker well) shows in a picture.
		let page = gpui_kit::hsla(0.6, 0.1, 0.5, 1.);
		let view = cx.entity();
		let on_plan_size: OnPlanSize = Rc::new(move |size, _, cx| {
			view.update(cx, |probe, cx| {
				probe.plan_size = size;
				cx.notify();
			});
		});
		let column = right_workspace_column(
			RightWorkspaceModel {
				workspace_key: "spc_probe".into(),
				space_color: Some(0),
				active_tab: RightTab::Plan,
				plan: Some(self.plan.clone()),
				has_plan: true,
				problem: None,
				kept: &self.kept,
				open_file: None,
				deadlines_body: div().into_any_element(),
				has_deadlines: true,
				leaving: false,
				urgent_deadline_badge: self.urgent_deadline_badge.clone(),
				on_select_tab: Rc::new(|_, _, _| {}),
				scroll: &self.scroll,
				scrollable: false,
				plan_viewport_h: None,
				non_map_h: None,
				plan_size: self.plan_size,
				on_plan_size,
			},
			window,
			cx,
		);
		v_flex().size_full().p(px(16.)).bg(page).child(column)
	}
}

type Open = (HeadlessAppContext, AnyWindowHandle, Entity<Probe>);

fn open_probe(current: usize, reduce: bool) -> Open {
	let mut cx = headless::context();
	cx.update(|cx| cx.set_reduce_motion(reduce));
	let (window, view) = headless::open(&mut cx, size(px(400.), px(720.)), |_, cx| {
		cx.new(|_| Probe { plan: plan(current), plan_size: PlanCardSize::default(), kept: Vec::new(), urgent_deadline_badge: None, scroll: ScrollHandle::new() })
	});
	settle(&mut cx, window);
	(cx, window, view)
}

fn change(cx: &mut HeadlessAppContext, view: &Entity<Probe>, with: impl FnOnce(&mut Probe)) {
	cx.update(|cx| view.update(cx, |probe, cx| {
		with(probe);
		cx.notify();
	}));
}

/// Keeps the card's top `points` of `picture` as frame `at` of the film `name`, for a person to look at.
fn keep_frame(picture: &Picture, name: &str, at: usize, points: f32) {
	let height = ((points * picture.scale) as u32).min(picture.image.height());
	headless::keep(&image::imageops::crop_imm(&picture.image, 0, 0, picture.image.width(), height).to_image(), &format!("{name}-{at:02}"));
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
	let id = id.into();
	cx.update_window(window, |_, window, _| window.try_find(id).map(|found| found.bounds())).unwrap()
}

fn cell(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: usize) -> Bounds<Pixels> {
	bounds_of(cx, window, reg(&format!("lesson:plan-{at}-cell"))).expect("the step's row")
}

/// Where the lit fill's middle is, down a column at `x` where only the fill can be drawn: the rows'
/// right edge. The ground is what the row `bare` shows there, one the fill is not on.
fn lit_middle(picture: &Picture, rows: &[Bounds<Pixels>], bare: usize, x: Pixels) -> Option<f32> {
	let last = rows.last()?;
	let ground = super::pixels::sample_pixel(picture, x, rows[bare].center().y);
	let (top, bottom) = (f32::from(rows[0].top()) - 2., f32::from(last.bottom()) + 2.);
	let lit: Vec<f32> = (0..((bottom - top) * 2.) as u32).map(|step| top + step as f32 / 2.).filter(|y| max_channel_diff(super::pixels::sample_pixel(picture, x, px(*y)), ground) > 3).collect();
	Some((lit.first()? + lit.last()?) / 2.)
}

fn rows_now(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Bounds<Pixels>> {
	(0..TITLES.len()).map(|at| cell(cx, window, at)).collect()
}

/// The middle of the lit fill on each of `frames` frames after the change.
fn film_fill(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frames: usize) -> Vec<f32> {
	let rows = rows_now(cx, window);
	let x = rows[0].right() - px(4.);
	let mut middles = Vec::new();
	for _ in 0..frames {
		step_frame(cx, window);
		let picture = headless::capture(cx, window);
		if middles.len() % 4 == 0 {
			keep_frame(&picture, "plan-fill", middles.len(), 260.);
		}
		if let Some(middle) = lit_middle(&picture, &rows, 3, x) {
			middles.push(middle);
		}
	}
	middles
}

fn middle_of(row: Bounds<Pixels>) -> f32 {
	f32::from(row.center().y)
}

/// The number of a step is read first, also when its grade holds the same number.
#[test]
fn a_graded_step_is_read_with_its_number_first() {
	let (mut cx, window, view) = open_probe(3, true);
	change(&mut cx, &view, |probe| {
		probe.plan.steps[2].jump_to = Some("answer".into());
		probe.plan.steps[2].graded_right = Some((2, 3));
		probe.plan.on_jump_step = Some(Rc::new(|_, _, _| {}));
	});
	settle(&mut cx, window);
	assert_eq!(heard(&mut cx, window, &ctl("lesson", "plan-2-jump")).as_deref(), Some("3, Base rates, 2 of 3 right"));
}

#[test]
fn a_done_step_that_goes_back_to_its_answer_is_as_tall_as_one_that_does_not() {
	let (mut cx, window, view) = open_probe(2, true);
	change(&mut cx, &view, |probe| {
		probe.plan.steps[0].jump_to = Some("answer".into());
		probe.plan.on_jump_step = Some(Rc::new(|_, _, _| {}));
	});
	settle(&mut cx, window);
	let pressed = bounds_of(&mut cx, window, ctl("lesson", "plan-0-jump")).expect("the row that can be pressed").size.height;
	let plain = cell(&mut cx, window, 1).size.height;
	assert!((pressed - plain).abs() < px(0.5), "a row that can be pressed is {pressed:?} tall and a plain one {plain:?}");
}

/// A step's mark stands at the middle of its name's first line, however large the words are.
#[test]
fn a_steps_mark_stands_on_its_names_line_at_every_text_size() {
	for text_size in [1., 1.25] {
		let (mut cx, window, _) = open_probe(1, true);
		apply_zoom(&mut cx, window, text_size);
		let row = cell(&mut cx, window, 1);
		let line = cx.update(|cx| cx.look().tokens.type_.ui.line);
		let picture = headless::picture(&mut cx, window, &format!("plan-mark-line-{text_size}"));
		let beside_line = Bounds { origin: row.origin + point(px(8.), px(6.)), size: size(px(16.), line) };
		let dot = drawn_middle(&picture, beside_line).expect("the current step's dot");
		let middle = f32::from(beside_line.center().y);
		assert!((dot - middle).abs() < 1., "the dot's middle is at {dot} and its line's at {middle}, with words {text_size} times as large");
	}
}

#[test]
fn the_lit_fill_slides_to_the_step_the_plan_moves_on_to() {
	let (mut cx, window, view) = open_probe(0, false);
	let rows = rows_now(&mut cx, window);
	let x = rows[0].right() - px(4.);
	let first = headless::capture(&mut cx, window);
	let before = lit_middle(&first, &rows, 3, x).expect("the lit fill before the move");
	assert!((before - middle_of(rows[0])).abs() < 2., "the fill starts on the current step: {before} against {}", middle_of(rows[0]));

	change(&mut cx, &view, |probe| probe.plan = plan(2));
	let middles = film_fill(&mut cx, window, 60);
	let (from, to) = (middle_of(rows[0]), middle_of(rows[2]));
	let last = *middles.last().unwrap();
	assert!((last - to).abs() < 2., "the fill ends on the step it moved on to: {last} against {to}");
	assert!(middles.windows(2).all(|pair| pair[1] >= pair[0] - 0.5), "the fill never turns back: {middles:?}");
	let step = middles.windows(2).map(|pair| pair[1] - pair[0]).fold(0., f32::max);
	assert!(step < (to - from) * 0.3, "the fill jumped {step} of {} in one frame: {middles:?}", to - from);
	let on_the_way = middles.iter().filter(|middle| **middle > from + 2. && **middle < to - 2.).count();
	assert!(on_the_way >= 8, "the fill was seen on the way in only {on_the_way} frames: {middles:?}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the plan asks for frames at rest");
}

#[test]
fn under_reduce_motion_the_fill_is_at_its_step_at_once() {
	let (mut cx, window, view) = open_probe(0, true);
	let rows = rows_now(&mut cx, window);
	change(&mut cx, &view, |probe| probe.plan = plan(2));
	// One frame draws the change and the next draws the fill measured at its new row.
	let middles = film_fill(&mut cx, window, 8);
	let (from, to) = (middle_of(rows[0]), middle_of(rows[2]));
	assert!(middles.iter().all(|middle| (middle - from).abs() < 2. || (middle - to).abs() < 2.), "under Reduce Motion the fill was seen between its steps: {middles:?}");
	assert!(middles.last().is_some_and(|middle| (middle - to).abs() < 2.), "under Reduce Motion the fill is on its step by the eighth frame: {middles:?}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// How far the lit fill's color is from the bare ground, at the last row's edge, on each of `frames`
/// frames after the change, with where the fill's middle was seen while it was strong enough to see.
fn film_fill_strength(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frames: usize) -> (Vec<u8>, Vec<f32>) {
	let rows = rows_now(cx, window);
	let x = rows[0].right() - px(4.);
	let (mut strengths, mut middles) = (Vec::new(), Vec::new());
	for _ in 0..frames {
		step_frame(cx, window);
		let picture = headless::capture(cx, window);
		let ground = super::pixels::sample_pixel(&picture, x, rows[0].center().y);
		let strength = max_channel_diff(super::pixels::sample_pixel(&picture, x, rows[3].center().y), ground);
		strengths.push(strength);
		// A fill nearly gone is too faint to find the edges of.
		if strength >= 8 {
			middles.extend(lit_middle(&picture, &rows, 0, x));
		}
	}
	(strengths, middles)
}

/// A fill that is on its way in or out goes by a tenth of its strength a frame at most, in one
/// direction, through at least eight frames.
fn fades(strengths: &[u8], going_in: bool) {
	let (full, bare) = (*strengths.iter().max().unwrap(), *strengths.iter().min().unwrap());
	assert!(full > 12 && bare <= 3, "the fill did not come and go: {strengths:?}");
	let steps: Vec<i16> = strengths.windows(2).map(|pair| i16::from(pair[1]) - i16::from(pair[0])).collect();
	let way = if going_in { 1 } else { -1 };
	assert!(steps.iter().all(|step| step * way >= -1), "the fill turned back: {strengths:?}");
	assert!(f32::from(steps.iter().map(|step| step.abs()).max().unwrap()) <= f32::from(full) * 0.1 * 1.15 + 1., "the fill changed too fast: {strengths:?}");
	assert!(strengths.iter().filter(|level| **level > 3 && **level < full - 3).count() >= 8, "the fill was seen on its way for too few frames: {strengths:?}");
}

/// The fill was seen at least once, and always in one place, within a step's height of `row`.
fn assert_in_place(middles: &[f32], row: Bounds<Pixels>, said: &str) {
	let first = *middles.first().expect("the fill was never strong enough to see");
	assert!(middles.iter().all(|middle| (middle - first).abs() < 1.), "{said}: {middles:?}");
	assert!((first - middle_of(row)).abs() < f32::from(row.size.height), "the fill is not on its step: {first} against {}", middle_of(row));
}

#[test]
fn the_lit_fill_fades_out_in_place_when_the_last_step_is_done() {
	let (mut cx, window, view) = open_probe(3, false);
	let rows = rows_now(&mut cx, window);
	change(&mut cx, &view, |probe| probe.plan = finished());
	let (strengths, middles) = film_fill_strength(&mut cx, window, 60);
	fades(&strengths, false);
	assert_in_place(&middles, rows[3], "the fill left its step as it faded");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the plan asks for frames at rest");
}

#[test]
fn the_lit_fill_fades_in_where_the_first_step_turns_current() {
	let (mut cx, window, view) = open_probe(3, false);
	change(&mut cx, &view, |probe| probe.plan = finished());
	let _ = film_fill_strength(&mut cx, window, 60);
	settle(&mut cx, window);
	let rows = rows_now(&mut cx, window);
	change(&mut cx, &view, |probe| probe.plan = plan(3));
	let (strengths, middles) = film_fill_strength(&mut cx, window, 60);
	fades(&strengths, true);
	assert_in_place(&middles, rows[3], "the fill slid in from elsewhere");
}

/// The most any pixel changes from one frame to the next, and the most any changes from the first
/// frame to another.
fn steps_in(films: &[Vec<Rgba<u8>>]) -> (u8, u8) {
	let step = films.windows(2).flat_map(|pair| pair[0].iter().zip(&pair[1]).map(|(a, b)| max_channel_diff(*a, *b))).max().unwrap_or(0);
	let range = films.iter().flat_map(|film| films[0].iter().zip(film).map(|(a, b)| max_channel_diff(*a, *b))).max().unwrap_or(0);
	(step, range)
}

/// Each frame's pixels inside `region` for `frames` frames after the change.
fn film_region(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: Bounds<Pixels>, frames: usize) -> Vec<Vec<Rgba<u8>>> {
	(0..frames)
		.map(|_| {
			step_frame(cx, window);
			pixels_in(&headless::capture(cx, window), region)
		})
		.collect()
}

/// No pixel of `films` changes by more than a tenth of its whole change in one frame.
fn a_tenth_at_most(what: &str, films: &[Vec<Rgba<u8>>]) {
	let (step, range) = steps_in(films);
	assert!(range > 20, "{what} did not change: {range}");
	assert!(f32::from(step) <= f32::from(range) * 0.1 * 1.15 + 3., "{what} changed {step} of {range} levels in one frame");
}

fn mark_region(row: Bounds<Pixels>) -> Bounds<Pixels> {
	Bounds { origin: point(row.left() + px(8.), row.top() + px(6.)), size: size(px(16.), px(24.)) }
}

/// The middle of a mark, where its dot stands whole. The well sliding in under the quiet dot still
/// shows faintly through it, which the allowance in `a_tenth_at_most` covers.
fn dot_middle(row: Bounds<Pixels>) -> Bounds<Pixels> {
	Bounds { origin: point(row.left() + px(14.), row.top() + px(16.)), size: size(px(4.), px(4.)) }
}

#[test]
fn a_steps_mark_fades_to_done_and_to_current_by_a_tenth_a_frame_at_most() {
	let (mut cx, window, view) = open_probe(0, false);
	let rows = rows_now(&mut cx, window);
	// The step coming to be current is filmed at its dot, which the fill sliding to its row never
	// shows through. The last step turning done is filmed whole, with no fill near it.
	let current = dot_middle(rows[1]);
	let done = mark_region(rows[3]);
	change(&mut cx, &view, |probe| probe.plan = plan(1));
	let film = film_region(&mut cx, window, current, 40);
	a_tenth_at_most("the mark of the step now current", &film);
	settle(&mut cx, window);
	change(&mut cx, &view, |probe| probe.plan = finished());
	let mut film = Vec::new();
	for frame in 0..40 {
		step_frame(&mut cx, window);
		let picture = headless::capture(&mut cx, window);
		if frame % 3 == 0 {
			keep_frame(&picture, "plan-mark", frame, 260.);
		}
		film.push(pixels_in(&picture, done));
	}
	a_tenth_at_most("the mark of the step turning done", &film);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

#[test]
fn a_step_marked_done_fades_within_a_tenth_of_a_second_under_reduce_motion() {
	let (mut cx, window, view) = open_probe(0, true);
	let rows = rows_now(&mut cx, window);
	let done = mark_region(rows[3]);
	change(&mut cx, &view, |probe| probe.plan = finished());
	let film = film_region(&mut cx, window, done, 20);
	let (step, range) = steps_in(&film);
	assert!(range > 20, "the mark did not change under Reduce Motion");
	assert!(step < range, "under Reduce Motion the mark fades, and is not switched in one frame: {step} of {range}");
	assert_eq!(film[film.len() - 1], film[film.len() - 2], "the brief fade has ended within twenty frames");
}

/// Pixels in `region` that differ from the ground in the picture's corner by more than a hair.
fn ink(picture: &Picture, region: Bounds<Pixels>) -> usize {
	let ground = *picture.image.get_pixel(0, 0);
	pixels_in(picture, region).iter().filter(|pixel| max_channel_diff(**pixel, ground) > 12).count()
}

/// Words that change where they stand slide as a tab's do, up: the new come from 24 points below to
/// their place while the old go up, together, on the frames the window asks for, and no frame has
/// neither.
fn words_slide_where_they_stand(words: &str, then: impl FnOnce(&mut Probe), film: &str) {
	let (mut cx, window, view) = open_probe(1, false);
	let id = ElementId::Name(words.to_owned().into());
	change(&mut cx, &view, then);
	let mut offsets = Vec::new();
	let mut frames = Vec::new();
	for at in 0..120 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		let picture = headless::capture(&mut cx, window);
		if at % 4 == 0 {
			keep_frame(&picture, &format!("plan-words-{film}"), at, 260.);
		}
		offsets.push(bounds_of(&mut cx, window, id.clone()).map(|now| f32::from(now.top())));
		frames.push(picture);
	}
	let rest = bounds_of(&mut cx, window, id).expect("the words after the change");
	let top = f32::from(rest.top());
	let drawn: Vec<f32> = offsets.iter().flatten().map(|at| at - top).collect();
	assert!(drawn.len() >= 20, "the change was drawn on {} frames only", drawn.len());
	assert!(drawn[0] >= 10., "the new words did not start below their place: {:.1} points on the first frame: {drawn:.1?}", drawn[0]);
	assert!(drawn.windows(2).all(|pair| pair[1] <= pair[0] + 0.5), "the new words turned back on their way up: {drawn:.1?}");
	assert!(drawn.last().is_some_and(|last| last.abs() < 0.5), "the new words did not come to their place: {drawn:.1?}");
	// Words in a small box travel no further than the box is tall, so it is never near empty.
	let height = f32::from(rest.size.height);
	assert!(drawn[0] <= height + 1., "the new words started {:.1} points below their place, past the box's own {height:.1}: {drawn:.1?}", drawn[0]);
	let last = frames.len();
	assert!(last < 70, "the change took {last} frames");
	// A frame on the way shows neither the old words nor the new alone: it differs from the first
	// frame and from the last, in the words' own place.
	let region = Bounds { origin: rest.origin - point(px(2.), px(2.)), size: rest.size + size(px(4.), px(4.)) };
	let (first, middle, end) = (pixels_in(&frames[0], region), pixels_in(&frames[last / 8], region), pixels_in(frames.last().unwrap(), region));
	let differs = |one: &[Rgba<u8>], other: &[Rgba<u8>]| one.iter().zip(other).any(|(a, b)| max_channel_diff(*a, *b) > 12);
	assert!(differs(&middle, &first) && differs(&middle, &end), "the words were not seen sliding");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the card asks for frames at rest");
}

#[test]
fn the_step_head_slides_where_it_stands() {
	words_slide_where_they_stand("txt:ow-right:plan-head", |probe| probe.plan = plan(2), "head");
}

#[test]
fn the_plan_tabs_count_slides_where_it_stands() {
	words_slide_where_they_stand("txt:ow-right:tab-plan-badge", |probe| probe.plan = plan(2), "count");
}

#[test]
fn a_steps_label_slides_where_it_stands() {
	words_slide_where_they_stand("txt:lesson:plan-3", |probe| probe.plan.steps[3].title = "Counting two ways".into(), "label");
}

/// A badge's count that gets narrower slides up and cross-fades inside its pill, which glides to
/// the new count's width: the old count is not cut at its right end, the pill does not snap to the
/// new width in a frame, and the box is never near empty.
#[test]
fn a_badge_count_that_gets_narrower_slides_in_a_pill_that_glides_to_its_width() {
	a_badge_gets_narrower(
		false,
		"txt:ow-right:tab-plan-badge",
		"plan-badge",
		|probe| probe.plan.total = 10,
		|probe| probe.plan.total = 4,
	);
}

/// Under Reduce Motion a badge that gets shorter ("today" to "3d", or "1/10" to "1/4") holds its
/// pill at the wider width while the old word fades out, then takes the narrower width once faded:
/// no ink shows past the pill or cut at its edge, and the pill never glides between widths.
#[test]
fn under_reduce_motion_a_badge_that_gets_narrower_stays_inside_its_pill() {
	a_badge_gets_narrower(
		true,
		"txt:ow-right:tab-deadlines-badge",
		"deadline-badge-reduced",
		|probe| probe.urgent_deadline_badge = Some("today".into()),
		|probe| probe.urgent_deadline_badge = Some("3d".into()),
	);
	a_badge_gets_narrower(
		true,
		"txt:ow-right:tab-plan-badge",
		"plan-badge-reduced",
		|probe| probe.plan.total = 10,
		|probe| probe.plan.total = 4,
	);
}

fn a_badge_gets_narrower(
	reduce: bool,
	badge_name: &'static str,
	film_name: &'static str,
	start_with: impl FnOnce(&mut Probe),
	narrow_to: impl FnOnce(&mut Probe),
) {
	let (mut cx, window, view) = open_probe(1, reduce);
	change(&mut cx, &view, start_with);
	settle(&mut cx, window);
	let badge = ElementId::Name(badge_name.into());
	let old = bounds_of(&mut cx, window, badge.clone()).expect("the badge before");
	let start = headless::capture(&mut cx, window);
	change(&mut cx, &view, narrow_to);
	let mut frames = Vec::new();
	for at in 0..120 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		let picture = headless::capture(&mut cx, window);
		if at % 3 == 0 {
			keep_frame(&picture, film_name, at, 120.);
		}
		frames.push(picture);
	}
	let new = bounds_of(&mut cx, window, badge).expect("the badge after");
	assert!(frames.len() >= if reduce { 4 } else { 12 }, "the change was drawn on {} frames only", frames.len());
	// The pill's width: from the middle of its count along the row through it, out to the key's own
	// color, which lies a few points past its ends.
	let (y, middle) = (f32::from(old.center().y), f32::from(new.center().x));
	let key = super::pixels::sample_pixel(&start, old.right() + px(14.), old.center().y);
	let pictures: Vec<&Picture> = std::iter::once(&start).chain(&frames).collect();
	let reach: Vec<(f32, f32)> = pictures.iter().map(|picture| pill_reach(picture, key, middle, y)).collect();
	let widths: Vec<f32> = reach.iter().map(|(left, right)| left + right).collect();
	let (from, to) = (widths[0], *widths.last().unwrap());
	assert!(from - to > 4., "the pill did not get narrower: {widths:.1?}");
	let between = widths.iter().filter(|width| **width > to + 1. && **width < from - 1.).count();
	if reduce {
		assert_eq!(between, 0, "under Reduce Motion the pill glided through {between} intermediate widths: {widths:.1?}");
	} else {
		let step = widths.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0., f32::max);
		assert!(step < (from - to) * 0.5, "the pill's width jumped {step} of {} in one frame: {widths:.1?}", from - to);
		assert!(between >= 4, "the pill was seen between its widths on {between} frames: {widths:.1?}");
	}
	// The old words are drawn whole as the change begins: what lies past the new words' right end,
	// where the old ones reached, is as inked on the first frames as before.
	let strip = Bounds { origin: point(new.right() + px(1.), old.top()), size: size(old.right() - new.right() - px(1.), old.size.height) };
	let ground = pixels_in(frames.last().unwrap(), strip);
	let inked = |picture: &Picture| pixels_in(picture, strip).iter().zip(&ground).filter(|(a, b)| max_channel_diff(**a, **b) > 60).count();
	let before = inked(&start);
	assert!(before > 0, "the old words did not reach past the new ones");
	for (at, picture) in frames.iter().enumerate().take(3) {
		assert!(inked(picture) * 2 >= before, "the old words were cut at their right end on frame {at}: {} inked pixels against {before}", inked(picture));
	}
	// No ink of the old words reaches the pill's edge, even faintly, on any frame: in the last
	// point and a half of the pill and past it, a pixel is neither the pill's color nor the key's.
	let wash = super::pixels::sample_pixel(&start, old.right() + px(3.), old.center().y);
	for (at, ((_, right), picture)) in reach.iter().zip(&pictures).enumerate().skip(1) {
		let from = px(middle + right - 1.5);
		let past = Bounds { origin: point(from, old.top() + px(2.)), size: size((old.right() + px(6.) - from).max(px(0.)), old.size.height - px(4.)) };
		let inked = pixels_in(picture, past).iter().filter(|pixel| max_channel_diff(**pixel, key) > 14 && max_channel_diff(**pixel, wash) > 14).count();
		assert_eq!(inked, 0, "ink of the old words reaches the pill's edge on frame {at}: {inked} pixels");
	}
	// Not near empty on the way: the badge's place (spanning both its old and new centered boxes)
	// keeps at least a third of the ink it rests with.
	let span = old.union(&new);
	let rest = Bounds { origin: span.origin - point(px(2.), px(2.)), size: span.size + size(px(4.), px(4.)) };
	let wash = super::pixels::sample_pixel(frames.last().unwrap(), new.right() + px(3.), new.center().y);
	let ink_of = |picture: &Picture| pixels_in(picture, rest).iter().filter(|pixel| max_channel_diff(**pixel, wash) > 60).count();
	let at_rest = ink_of(frames.last().unwrap());
	let least = frames.iter().map(ink_of).min().unwrap();
	assert!(least * 3 >= at_rest, "the badge's place was near empty on a frame: {least} inked pixels against {at_rest} at rest");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the card asks for frames at rest");
}

/// How far the pill under the point (`x`, `y`) reaches to the left and to the right of it, in
/// points: the way along the row to the first pixel of `key`, the color around the pill.
fn pill_reach(picture: &Picture, key: Rgba<u8>, x: f32, y: f32) -> (f32, f32) {
	let edge = |way: f32| (1..400).find(|n| max_channel_diff(super::pixels::sample_pixel(picture, px(x + way * *n as f32 * 0.5), px(y)), key) <= 5).unwrap_or(0) as f32 * 0.5;
	(edge(-1.), edge(1.))
}

/// The height of Kept's room and how many pixels of its card show, on each of `frames` frames.
fn film_kept(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, frames: usize) -> Vec<(f32, usize)> {
	(0..frames)
		.map(|frame| {
			step_frame(cx, window);
			let picture = headless::capture(cx, window);
			if frame % 4 == 0 {
				keep_frame(&picture, &format!("plan-kept-{name}"), frame, 420.);
			}
			let room = bounds_of(cx, window, ElementId::Name("ow-right:kept-room".into())).filter(|room| room.size.height > px(0.5));
			(room.map_or(0., |room| f32::from(room.size.height)), room.map_or(0, |room| ink(&picture, room)))
		})
		.collect()
}

#[test]
fn the_kept_card_glides_open_with_the_first_takeaway_and_shut_with_the_last() {
	let (mut cx, window, view) = open_probe(1, false);
	let none = bounds_of(&mut cx, window, ElementId::Name("ow-right:kept-room".into())).map_or(0., |glide| f32::from(glide.size.height));
	assert!(none < 1., "a shut Kept takes {none} points");
	change(&mut cx, &view, |probe| probe.kept = vec![kept("A positive test is less sure than it sounds.")]);
	let opening = film_kept(&mut cx, window, "open", 60);
	let heights: Vec<f32> = opening.iter().map(|(height, _)| *height).collect();
	let full = *heights.last().unwrap();
	assert!(full > 40., "the Kept card did not come: {heights:?}");
	assert!(heights.windows(2).all(|pair| pair[1] >= pair[0] - 0.5), "Kept opens one way: {heights:?}");
	let step = heights.windows(2).map(|pair| pair[1] - pair[0]).fold(0., f32::max);
	assert!(step < full * 0.4, "Kept opened {step} of {full} in one frame: {heights:?}");
	assert!(heights.iter().filter(|height| **height > 2. && **height < full - 2.).count() >= 6, "Kept was seen opening in too few frames: {heights:?}");
	// Its letters never show cut by the room still opening: nothing is drawn until it is nearly open.
	assert!(opening.iter().filter(|(height, _)| *height < full * 0.85).all(|(_, drawn)| *drawn == 0), "the card showed in a room still opening: {opening:?}");
	assert!(opening.last().is_some_and(|(_, drawn)| *drawn > 200), "the card did not come in once the room was open: {opening:?}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "an open Kept asks for frames at rest");

	change(&mut cx, &view, |probe| probe.kept.clear());
	let shutting = film_kept(&mut cx, window, "shut", 60);
	let heights: Vec<f32> = shutting.iter().map(|(height, _)| *height).collect();
	assert!(heights.windows(2).all(|pair| pair[1] <= pair[0] + 0.5), "Kept shuts one way: {heights:?}");
	assert!(heights.iter().filter(|height| **height > 2. && **height < full - 2.).count() >= 6, "Kept was seen shutting in too few frames: {heights:?}");
	// The card fades out in its whole room, and only then does the room close.
	assert!(shutting.iter().filter(|(height, _)| *height < full - 2.).all(|(_, drawn)| *drawn == 0), "the card still showed as its room closed: {shutting:?}");
	assert!(shutting.iter().any(|(height, drawn)| *height >= full - 2. && *drawn > 0), "the card was not seen in its whole room as it began to go: {shutting:?}");
	assert!(*heights.last().unwrap() < 1., "Kept did not shut: {heights:?}");
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("ow-right:kept")).is_none(), "a shut Kept still draws its card");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a shut Kept asks for frames at rest");
}

/// The head's words and its two keys (`Map`, compact toggle) stand on one line
/// across text scales `1.0x`, `1.25x`, `1.5x`, and `2.0x`.
#[test]
fn the_head_keeps_plan_map_and_compact_toggle_on_its_line() {
	for scale in [1.0_f32, 1.25, 1.5, 2.0] {
		let mut cx = headless::context();
		cx.update(|cx| {
			crate::look::apply_appearance(&crate::look::derive_theme::AppearanceSpec { text_size: scale, ..Default::default() }, cx);
		});
		let col_w = cx.update(|cx| crate::kit::one_window::right_col_w(cx));
		let (window, view) = headless::open(&mut cx, size(px(col_w + 32.), px(720.)), |_, cx| {
			cx.new(|_| Probe { plan: plan(1), plan_size: PlanCardSize::default(), kept: Vec::new(), urgent_deadline_badge: None, scroll: ScrollHandle::new() })
		});
		// Stress with a two-digit step number (`Step 16`).
		change(&mut cx, &view, |probe| {
			probe.plan.total = 16;
			probe.plan.current = Some(15);
		});
		settle(&mut cx, window);
		let head = bounds_of(&mut cx, window, ElementId::Name("txt:ow-right:plan-head".into())).expect("the head's words");
		assert!(bounds_of(&mut cx, window, ctl("lesson", "end-plan")).is_none(), "Plan header must not render End plan");
		for key in ["plan-map-open", "plan-toggle-compact"] {
			let at = bounds_of(&mut cx, window, ctl("lesson", key)).unwrap_or_else(|| panic!("scale {scale}: missing {key} key"));
			assert!(
				at.top() < head.bottom() && head.top() < at.bottom(),
				"scale {scale}: {key} wrapped onto another line than the head's words: {at:?} against {head:?}"
			);
		}
		if (scale - 1.0).abs() < 0.01 {
			keep_frame(&headless::capture(&mut cx, window), "plan-head", 0, 220.);
		}
	}
}

/// Compacting and expanding a 10-step plan via the header toggle glides smoothly at 120 Hz, slides
/// the lit fill across a step advance in the compacted 3-row window, snaps under Reduce Motion,
/// and asks for 0 frames at rest.
#[test]
fn compact_toggle_and_step_advance_in_compact_window_animate_smoothly_and_rest() {
	let make_ten = |current: usize| {
		let steps = (0..10)
			.map(|at| RightPlanStep {
				id: format!("step-{at}").into(),
				title: format!("Step topic {}", at + 1).into(),
				done: at < current,
				current: at == current,
				jump_to: None,
				graded_right: None,
			})
			.collect();
		RightPlanData { steps, links: vec![(0, 1), (0, 2), (1, 3)], done: current, total: 10, current: Some(current), ..plan(0) }
	};

	// Normal motion: toggle compact -> shrinks smoothly -> step advance slides lit fill -> expand.
	let (mut cx, window, view) = open_probe(0, false);
	change(&mut cx, &view, |probe| probe.plan = make_ten(4));
	settle(&mut cx, window);
	let expanded_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("expanded plan card").size.height;

	// Click compact toggle: card shrinks smoothly over multiple frames to 3 visible rows (indices 3, 4, 5).
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "plan-toggle-compact"), cx)).unwrap();
	let mut heights = Vec::new();
	for _ in 0..80 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		if let Some(b) = bounds_of(&mut cx, window, reg("ow-right:plan")) {
			heights.push(f32::from(b.size.height));
		}
	}
	settle(&mut cx, window);
	let compact_h = bounds_of(&mut cx, window, reg("ow-right:plan")).expect("compacted plan card").size.height;
	assert!(compact_h < expanded_h - px(150.), "compacting 10 steps to 3 must shrink card substantially: {compact_h:?} vs {expanded_h:?}");
	assert!(heights.iter().filter(|h| **h > f32::from(compact_h) + 4. && **h < f32::from(expanded_h) - 4.).count() >= 4, "compact toggle jumped instead of gliding: {heights:.1?}");
	for idx in 3..=5 {
		assert!(bounds_of(&mut cx, window, reg(&format!("lesson:plan-{idx}-cell"))).is_some(), "expected step {idx} visible in 3-row window around step 4");
	}
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-0-cell")).is_none(), "step 0 should be tucked");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "compacted card asked for frames at rest");

	// Advance Step 5 -> Step 6 (index 4 -> 5) inside the 3-row window: window slides to 4..=6 and rests at 0 frames.
	change(&mut cx, &view, |probe| probe.plan = make_ten(5));
	let mut slide_frames = 0;
	for _ in 0..80 {
		if !super::step_asked(&mut cx, window) {
			break;
		}
		slide_frames += 1;
	}
	assert!(slide_frames >= 6, "step advance inside compact window animated in only {slide_frames} frames");
	settle(&mut cx, window);
	for idx in 4..=6 {
		assert!(bounds_of(&mut cx, window, reg(&format!("lesson:plan-{idx}-cell"))).is_some(), "expected step {idx} visible after advancing to step 5");
	}
	assert!(bounds_of(&mut cx, window, reg("lesson:plan-3-cell")).is_none(), "step 3 should have left after advancing to step 5");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "compacted card asked for frames at rest after step advance");

	// Reduce Motion: toggle snaps cleanly to final height and rests at 0 frames.
	let (mut cx_r, win_r, view_r) = open_probe(0, true);
	change(&mut cx_r, &view_r, |probe| probe.plan = make_ten(4));
	settle(&mut cx_r, win_r);
	let exp_r = bounds_of(&mut cx_r, win_r, reg("ow-right:plan")).expect("expanded card (RM)").size.height;
	cx_r.update_window(win_r, |_, window, cx| window.click(ctl("lesson", "plan-toggle-compact"), cx)).unwrap();
	settle(&mut cx_r, win_r);
	let cmp_r = bounds_of(&mut cx_r, win_r, reg("ow-right:plan")).expect("compacted card (RM)").size.height;
	assert!(cmp_r < exp_r - px(150.), "Reduce Motion compact did not shrink card: {cmp_r:?} vs {exp_r:?}");
	assert_eq!(frames_asked_at_rest(&mut cx_r, win_r), 0, "Reduce Motion compacted card asked for frames at rest");
}

/// How far from the first pixel of `region` any pixel of it is: what a mark draws in a flat place.
fn spread(picture: &Picture, region: Bounds<Pixels>) -> u8 {
	let pixels = pixels_in(picture, region);
	pixels.iter().map(|pixel| max_channel_diff(*pixel, pixels[0])).max().unwrap_or(0)
}

/// The current step's mark, a dot on the lit fill, becomes a check as the step is done, with the dot
/// and the check never both gone and by a tenth a frame at most.
#[test]
fn a_current_steps_mark_fades_to_done_with_no_empty_frame() {
	let (mut cx, window, view) = open_probe(3, false);
	let rows = rows_now(&mut cx, window);
	let region = mark_region(rows[3]);
	let start = spread(&headless::capture(&mut cx, window), region);
	change(&mut cx, &view, |probe| probe.plan = finished());
	let (mut films, mut spreads) = (Vec::new(), Vec::new());
	for frame in 0..40 {
		step_frame(&mut cx, window);
		let picture = headless::capture(&mut cx, window);
		if frame % 3 == 0 {
			keep_frame(&picture, "plan-mark-lit", frame, 260.);
		}
		films.push(pixels_in(&picture, region));
		spreads.push(spread(&picture, region));
	}
	let end = *spreads.last().unwrap();
	let least = *spreads.iter().min().unwrap();
	assert!(u32::from(least) * 10 >= u32::from(start.min(end)) * 3, "a frame of the change shows next to no mark: {least} against {start} and {end}: {spreads:?}");
	a_tenth_at_most("the mark of the current step turning done", &films);
}

/// A title of the first step that fits its row on one line in the regular weight and wraps in Medium,
/// found by drawing longer ones.
fn wraps_only_in_medium() -> String {
	let mut title = String::new();
	for word in "Counting the outcomes of two a in to by of or at on as if so we do it up".split(' ') {
		title = if title.is_empty() { word.to_owned() } else { format!("{title} {word}") };
		let (mut cx, window, view) = open_probe(0, false);
		change(&mut cx, &view, |probe| probe.plan.steps[0].title = title.clone().into());
		settle(&mut cx, window);
		let medium = cell(&mut cx, window, 0).size.height;
		change(&mut cx, &view, |probe| {
			probe.plan = plan(1);
			probe.plan.steps[0].title = title.clone().into();
		});
		settle(&mut cx, window);
		if medium > cell(&mut cx, window, 0).size.height {
			return title;
		}
	}
	panic!("no title wraps only in Medium");
}

/// Pixels in `region` that differ from the region's own first pixel by more than a hair, so a fill
/// fading under the words does not count as words.
fn local_ink(picture: &Picture, region: Bounds<Pixels>) -> usize {
	let pixels = pixels_in(picture, region);
	pixels.iter().filter(|pixel| max_channel_diff(**pixel, pixels[0]) > 12).count()
}

/// A step that is done sets its label in the regular weight at once, so no second copy of the label,
/// wrapped as it was in Medium, is drawn over its own row's label or the next row's.
#[test]
fn a_label_that_wraps_in_medium_is_never_drawn_twice_as_its_step_is_done() {
	let title = wraps_only_in_medium();
	let (mut cx, window, view) = open_probe(0, false);
	change(&mut cx, &view, |probe| probe.plan.steps[0].title = title.clone().into());
	settle(&mut cx, window);
	change(&mut cx, &view, |probe| {
		probe.plan = finished();
		probe.plan.steps[0].title = title.clone().into();
	});
	let label_of = |cx: &mut HeadlessAppContext, at: usize| {
		let row = cell(cx, window, at);
		Bounds { origin: row.origin + point(px(32.), px(0.)), size: size(row.size.width - px(40.), row.size.height) }
	};
	let mut inks = Vec::new();
	for frame in 0..60 {
		step_frame(&mut cx, window);
		let picture = headless::capture(&mut cx, window);
		if frame % 4 == 0 {
			keep_frame(&picture, "plan-label-weight", frame, 260.);
		}
		inks.push([local_ink(&picture, label_of(&mut cx, 0)), local_ink(&picture, label_of(&mut cx, 1))]);
	}
	let end = *inks.last().unwrap();
	for (row, rest) in end.iter().enumerate() {
		let held: Vec<usize> = inks.iter().map(|frame| frame[row]).collect();
		assert!(held.iter().all(|inked| inked.abs_diff(*rest) * 10 <= rest + 40), "row {row}'s label had more or less ink than it rests with, so another copy lay over it: {held:?}");
	}
}
