//! The lesson's plan, under the head. Folded, one short segment per step (done, the current one in
//! the space's color, still to come), the current step's name, and a direct Plan map button when
//! the plan branches. Unfolded, a unified single-row strip with grouped Hide plan and Plan map
//! controls, equal-height stretched step cells, aligned progress bars, and horizontal scroll with
//! dither edge fades and arrow controls when steps overflow.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, Point, ScrollHandle, SharedString, TestSupportExt as _, Window, div, point, px, relative};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::plan_map::plan_map_key;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{cut_edges, edge_fades};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::motion::{Travel, redraw_next_frame};
use crate::motion::moment::Moment;
use crate::pages::lesson::LessonPage;
use crate::records::lesson::StepJump;
use crate::records::lesson_sheets::{ProblemListItem, next_problem, problem_title};

/// Minimum width of a step cell inside the horizontal scroll strip, and gap between cells.
const STEP_MIN_W: f32 = 176.;
const STEP_MAX_W: f32 = 260.;
const STEP_GAP: f32 = 10.;
/// Distance scrolled horizontally per chevron button click.
const STEP_SCROLL_BY: f32 = STEP_MIN_W + STEP_GAP;

/// Where the plan is: its steps, steps done, the current one, the one lit and since when.
#[derive(Clone, Copy)]
pub(crate) struct PlanAt<'a> {
	pub(crate) steps: &'a [SharedString],
	/// Where each step goes back to once done.
	pub(crate) jumps: &'a [Option<StepJump>],
	/// The plan's links between steps, for its map.
	pub(crate) links: &'a [(usize, usize)],
	/// Which steps are done, the one flag the plan's map reads too.
	pub(crate) visited: &'a [bool],
	/// How many steps are done.
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) open: bool,
	/// The row is a key that folds and unfolds the plan; before the lesson starts it only shows it.
	pub(crate) folds: bool,
	/// A lesson with a problem list shows its problems in place of steps.
	pub(crate) problems: Option<ProblemsAt<'a>>,
}

impl PlanAt<'_> {
	fn is_done(&self, step: usize) -> bool {
		self.visited.get(step).copied().unwrap_or(false)
	}
}

/// A lesson's problem list: every problem in order, the open one, and why none can open yet.
#[derive(Clone, Copy)]
pub(crate) struct ProblemsAt<'a> {
	pub(crate) list: &'a [ProblemListItem],
	pub(crate) open: Option<&'a str>,
	pub(crate) blocked: Option<&'static str>,
}

/// Cached horizontal scroll overflow flags so flanking arrows appear only when needed with zero
/// redraw loops at rest.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ScrollOverflow {
	left: bool,
	right: bool,
}

impl ScrollOverflow {
	fn of(offset: Point<Pixels>, max_offset: Point<Pixels>) -> Self {
		let edges = cut_edges(offset, max_offset, Default::default());
		Self { left: edges[2].1, right: edges[3].1 }
	}
}

/// How lit the step marked done last is, 0 to 1: in, held, then out.
fn lit_share(lit: Option<(usize, Moment)>, window: &mut Window, cx: &App) -> Option<(usize, f32)> {
	let (step, moment) = lit?;
	let moves = cx.look().moves.lesson;
	let into = moment.at(moves.lit_in, Duration::ZERO, Travel::Tone, window, cx);
	let out = moment.at(moves.lit_out, moves.lit_in.length + moves.lit_held, Travel::Tone, window, cx);
	let share = into * (1. - out);
	(share > 0.).then_some((step, share))
}

/// The plan's row, folded or open, in `color` for the current step. None when the lesson has no plan.
pub(crate) fn plan(page: &Entity<LessonPage>, at: PlanAt<'_>, color: Hsla, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let content: AnyElement = match at.problems {
		Some(problems) => problem_row(page, problems, at, color, cx)?,
		None if at.steps.is_empty() => return None,
		None => steps_row(page, at, color, window, cx),
	};
	let row: AnyElement = if at.folds && !at.open {
		let plan_page = page.clone();
		let toggle = Key::new(ctl("lesson", "plan"), KeyKind::Flat)
			.flex_1()
			.min_w_0()
			.child(content)
			.on_click(move |_, _, cx| plan_page.update(cx, LessonPage::toggle_plan));
		let map_key = if at.problems.is_none() { plan_map_key(page, at, cx) } else { None };
		h_flex().w_full().min_w_0().items_center().gap(px(8.)).child(toggle).children(map_key).into_any_element()
	} else {
		content
	};
	// The lesson's outer `glide("lesson:step-line", ...)` owns the height transition; wrapping a
	// second glide here nests two height clips that fight each other on fold/unfold.
	Some(h_flex().w_full().min_w_0().child(row).into_any_element())
}

/// The compact single-line header inside an unfolded plan or problem container: collapse key and
/// optional Plan map key grouped side-by-side on the left so nothing floats orphaned at the far end.
fn open_header(page: &Entity<LessonPage>, collapse_label: &'static str, collapse_tip: &'static str, beside: Option<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let plan_page = page.clone();
	let collapse = Key::new(ctl("lesson", "plan"), KeyKind::OnRaised)
		.h(px(32.))
		.px(px(12.))
		.gap(px(6.))
		.tip(collapse_tip)
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(270).color(tokens.text.two))
		.child(Words::new(collapse_label, Role::Key, tokens.text.one).named("lesson", "plan-collapse"))
		.on_click(move |_, _, cx| plan_page.update(cx, LessonPage::toggle_plan));
	h_flex().w_full().min_w_0().items_center().gap(px(8.)).child(collapse).children(beside).into_any_element()
}

/// A step's color in the row: done in ink, current in the space's `color`, upcoming in WCAG-safe edge.
fn step_tone(at: PlanAt<'_>, step: usize, color: Hsla, tokens: &Tokens) -> Hsla {
	if at.is_done(step) {
		tokens.text.one
	} else if Some(step) == at.current {
		color
	} else {
		tokens.surface.edge
	}
}

/// Builds one equal-height step cell for the unfolded plan.
fn step_cell(page: &Entity<LessonPage>, at: PlanAt<'_>, (step, name): (usize, &SharedString), color: Hsla, lit: Option<(usize, f32)>, horizontal: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let is_current = Some(step) == at.current;
	let done = at.is_done(step);
	let jump = at.jumps.get(step).cloned().flatten().filter(|_| done);
	let fill = lit.filter(|(lit, _)| *lit == step).map_or(gpui_kit::transparent_black(), |(_, share)| tokens.surface.selected.opacity(share));
	let check = done.then(|| PixelIcon::new(PixelGlyph::Check).color(tokens.text.two));
	let num_el: AnyElement = if is_current {
		div()
			.relative()
			.h(px(22.))
			.min_w(px(26.))
			.px(px(6.))
			.flex()
			.items_center()
			.justify_center()
			.child(pixel::notched_backdrop(color, None))
			.child(Words::new((step + 1).to_string(), Role::Count, tokens.text.on_space).named("lesson", &format!("plan-{step}-number")))
			.into_any_element()
	} else {
		Words::new((step + 1).to_string(), Role::Count, tokens.text.two).named("lesson", &format!("plan-{step}-number")).into_any_element()
	};
	let head = h_flex().h(px(22.)).items_center().gap(px(6.)).children(check).child(num_el);
	let name_color = if is_current || jump.is_some() { tokens.text.one } else { tokens.text.two };
	let title = Words::new(name.clone(), Role::Ui, name_color).upright().named("lesson", &format!("plan-{step}")).wraps();
	let title = if is_current { title.medium() } else { title };
	let cell = v_flex()
		.id(reg(&format!("lesson:plan-{step}-cell")))
		.p(px(8.))
		.gap(px(6.))
		.rounded(tokens.radius.row)
		.bg(fill)
		.child(head)
		.child(title)
		.child(div().mt_auto().h(px(6.)).w_full().rounded(px(2.)).bg(step_tone(at, step, color, tokens)));
	let Some(jump) = jump else {
		let sized = if horizontal {
			cell.min_w(px(STEP_MIN_W)).max_w(px(STEP_MAX_W)).flex_1().flex_shrink(0.)
		} else {
			cell.min_w(px(150.)).max_w(px(STEP_MAX_W)).flex_1()
		};
		return sized.test_support().into_any_element();
	};
	let tip = match jump.right {
		Some((right, graded)) => format!("{name}, {right} of {graded} right"),
		None => name.to_string(),
	};
	let jump_page = page.clone();
	let key = Key::new(ctl("lesson", &format!("plan-{step}-jump")), KeyKind::Flat)
		.items_stretch()
		.tip(tip)
		.child(cell.w_full().h_full().test_support())
		.on_click(move |_, _, cx| jump_page.update(cx, |page, cx| page.reveal_answer(jump.to.clone(), cx)));
	if horizontal {
		key.min_w(px(STEP_MIN_W)).max_w(px(STEP_MAX_W)).flex_1().flex_shrink(0.).into_any_element()
	} else {
		key.min_w(px(150.)).max_w(px(STEP_MAX_W)).flex_1().into_any_element()
	}
}

/// Horizontally scrolling single-row strip with dither fades and flanking scroll arrows when clipped.
fn horizontal_steps(cells: Vec<AnyElement>, current: Option<usize>, surface: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let handle = window.use_keyed_state(ElementId::Name("lesson:plan-scroll".into()), cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let overflow = window.use_keyed_state(ElementId::Name("lesson:plan-scroll-overflow".into()), cx, |_, _| Rc::new(Cell::new(ScrollOverflow::default()))).read(cx).clone();
	let scrolled_to = window.use_keyed_state(ElementId::Name("lesson:plan-scroll-current".into()), cx, |_, _| Rc::new(Cell::new(None::<usize>))).read(cx).clone();
	let flags = overflow.get();
	let track_handle = handle.clone();
	let track_overflow = overflow.clone();
	let track_scrolled = scrolled_to.clone();
	let scroller = div()
		.id(reg("sideways:lesson-plan"))
		.flex()
		.flex_row()
		.items_stretch()
		.w_full()
		.min_w_0()
		.overflow_x_scroll()
		.track_scroll(&handle)
		.gap(px(STEP_GAP))
		.on_prepaint(move |bounds, window, _| {
			let mut moved = false;
			if let Some(step) = current
				&& track_scrolled.get() != Some(step)
			{
				let view_w = f32::from(bounds.size.width);
				let max_x = f32::from(track_handle.max_offset().x);
				if view_w > 0. && max_x > 1. {
					let prev_x = f32::from(track_handle.offset().x);
					let step_left = (step as f32) * (STEP_MIN_W + STEP_GAP);
					let next_x = -(step_left - (view_w - STEP_MIN_W) * 0.5).clamp(0., max_x);
					track_handle.set_offset(point(px(next_x), px(0.)));
					track_scrolled.set(Some(step));
					moved = (next_x - prev_x).abs() > 0.5;
				}
			}
			let next = ScrollOverflow::of(track_handle.offset(), track_handle.max_offset());
			if moved || track_overflow.replace(next) != next {
				redraw_next_frame(window);
			}
		})
		.children(cells)
		.test_support();
	let strip = div().relative().flex_1().min_w_0().child(scroller).child(edge_fades(&handle, surface));
	let bar_key = cx.look().tokens.size.bar_key;
	let muted = cx.look().tokens.text.two;
	let scroll_btn = |thing: &'static str, rot: i32, tip: &'static str, delta: f32| {
		let h = handle.clone();
		let ov = overflow.clone();
		Key::new(ctl("lesson", thing), KeyKind::Flat)
			.flex_none()
			.size(bar_key)
			.justify_center()
			.tip(tip)
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(rot).color(muted))
			.on_click(move |_, window, _| {
				let cur = f32::from(h.offset().x);
				let max = h.max_offset();
				let next_x = (cur + delta).clamp(-f32::from(max.x), 0.);
				let next_offset = point(px(next_x), px(0.));
				h.set_offset(next_offset);
				ov.set(ScrollOverflow::of(next_offset, max));
				window.refresh();
			})
	};
	let left_btn = flags.left.then(|| scroll_btn("plan-scroll-left", 180, "Previous steps", STEP_SCROLL_BY));
	let right_btn = flags.right.then(|| scroll_btn("plan-scroll-right", 0, "More steps", -STEP_SCROLL_BY));
	h_flex().w_full().min_w_0().items_center().gap(px(4.)).children(left_btn).child(strip).children(right_btn).into_any_element()
}

/// A plan lesson's row, folded or open.
fn steps_row(page: &Entity<LessonPage>, at: PlanAt<'_>, color: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = lit_share(at.lit, window, cx);
	let map = if at.open && at.folds { plan_map_key(page, at, cx) } else { None };
	let (surface_sheet, radius_raised, radius_row, selected, muted) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.sheet, tokens.radius.raised, tokens.radius.row, tokens.surface.selected, tokens.text.two)
	};
	if at.open {
		let horizontal = at.folds;
		let cells: Vec<AnyElement> = at.steps.iter().enumerate().map(|(step, name)| step_cell(page, at, (step, name), color, lit, horizontal, cx)).collect();
		let header = at.folds.then(|| open_header(page, "Hide plan", "Hide the lesson plan", map, cx));
		let body: AnyElement = if horizontal {
			horizontal_steps(cells, at.current, surface_sheet, window, cx)
		} else {
			div().flex().flex_row().items_stretch().w_full().min_w_0().flex_wrap().gap(px(12.)).children(cells).into_any_element()
		};
		let box_el = v_flex().w_full().min_w_0().gap(px(8.)).children(header).child(body);
		if at.folds {
			return box_el.id(reg("lesson:plan-strip")).px(px(12.)).py(px(10.)).rounded(radius_raised).bg(surface_sheet).test_support().into_any_element();
		}
		return div().w_full().min_w_0().px(px(8.)).py(px(4.)).child(box_el).into_any_element();
	}
	// Folded, the steps run across the row from the left edge as clear rounded segments, followed
	// by the current step's name and step count.
	let tokens = &cx.look().tokens;
	let segments = at.steps.iter().enumerate().map(|(step, name)| {
		let tip = name.to_string();
		div().id(("plan-segment", step)).flex_1().min_w(px(4.)).h(px(7.)).rounded(px(3.)).bg(step_tone(at, step, color, tokens)).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
	});
	// With every step done, the last one keeps its name in the row.
	let active_index = at.current.or(at.done.checked_sub(1)).unwrap_or(0);
	let name = at.steps.get(active_index).map(|name| div().max_w(relative(0.38)).min_w_0().flex().child(Words::new(name.clone(), Role::Ui, muted).upright().named("lesson", "plan-current").cut()));
	let count = Words::new(format!("Step {} of {}", active_index + 1, at.steps.len()), Role::Count, muted).named("lesson", "plan-count");
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(muted);
	let content = h_flex()
		.w_full()
		.min_w_0()
		.gap(px(14.))
		.items_center()
		.child(h_flex().flex_1().min_w(px(64.)).gap(px(5.)).children(segments))
		.children(name)
		.child(div().flex_none().child(count))
		.when(at.folds, |row| row.child(chevron));
	let fill = lit.map_or(gpui_kit::transparent_black(), |(_, share)| selected.opacity(share));
	div().w_full().min_w_0().px(px(4.)).py(px(4.)).rounded(radius_row).bg(fill).child(content).into_any_element()
}

/// A problem list's row: folded, one segment per problem
/// and the open one's number and title, or how many are done; open, every problem as a key that
/// opens it, or takes the learner to the work when it is the open one.
fn problem_row(page: &Entity<LessonPage>, problems: ProblemsAt<'_>, at: PlanAt<'_>, color: Hsla, cx: &App) -> Option<AnyElement> {
	if problems.list.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let current = |p: &ProblemListItem| problems.open == Some(p.number.as_ref());
	let tone = |p: &ProblemListItem| {
		if current(p) {
			color
		} else if p.done {
			tokens.text.one
		} else {
			tokens.surface.edge
		}
	};
	if at.open {
		let cells: Vec<AnyElement> = problems
			.list
			.iter()
			.map(|p| {
				let is_current = current(p);
				let ink = if is_current { tokens.text.one } else { tokens.text.two };
				let check = p.done.then(|| PixelIcon::new(PixelGlyph::Check).color(tokens.text.two));
				let thing = format!("problem-{}", p.number);
				let tip = match problems.blocked {
					Some(why) if !is_current => format!("{}. {why}", p.title),
					_ => p.title.to_string(),
				};
				let head = h_flex().h(px(22.)).items_center().gap(px(8.)).children(check).child(Words::new(p.number.clone(), Role::Count, ink).named("lesson", &format!("{thing}-number")));
				let name = (p.title != p.number).then(|| Words::new(p.title.clone(), Role::Ui, ink).upright().named("lesson", &format!("{thing}-title")).wraps());
				let (pick_page, number) = (page.clone(), p.number.clone());
				Key::new(ctl("lesson", &thing), KeyKind::Flat)
					.min_w(px(150.))
					.max_w(px(STEP_MAX_W))
					.flex_1()
					.flex_col()
					.items_start()
					.p(px(8.))
					.gap(px(6.))
					.tip(tip)
					.child(head)
					.children(name)
					.child(div().mt_auto().h(px(6.)).w_full().rounded(px(2.)).bg(tone(p)))
					.on_click(move |_, window, cx| pick_page.update(cx, |page, cx| page.pick_problem(number.clone(), window, cx)))
					.into_any_element()
			})
			.collect();
		let header = at.folds.then(|| open_header(page, "Hide problems", "Hide the problem list", None, cx));
		let cells = div().flex().flex_row().items_stretch().w_full().min_w_0().flex_wrap().gap(px(12.)).children(cells);
		let body = v_flex().w_full().min_w_0().gap(px(8.)).children(header).child(cells);
		if at.folds {
			return Some(div().w_full().min_w_0().px(px(12.)).py(px(10.)).rounded(tokens.radius.raised).bg(tokens.surface.sheet).child(body).into_any_element());
		}
		return Some(div().w_full().min_w_0().px(px(8.)).py(px(4.)).child(body).into_any_element());
	}
	let segments = problems.list.iter().enumerate().map(|(at, p)| {
		let tip = p.title.to_string();
		div().id(("problem-segment", at)).py(px(6.)).child(div().w(px(24.)).h(px(7.)).rounded(px(3.)).bg(tone(p))).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
	});
	// The problem being worked on, else the next one to do; with all done, the count.
	let line: AnyElement = match problems.list.iter().find(|p| current(p)).or_else(|| next_problem(problems.list)) {
		Some(p) => h_flex()
			.min_w_0()
			.gap(px(10.))
			.items_center()
			.child(Words::new(problem_title(&p.number), Role::Count, tokens.text.two).named("lesson", "plan-count"))
			.children((p.title != p.number).then(|| Words::new(p.title.clone(), Role::Ui, tokens.text.two).upright().named("lesson", "plan-current").cut()))
			.into_any_element(),
		None => {
			let done = problems.list.iter().filter(|p| p.done).count();
			Words::new(format!("{done} of {} done", problems.list.len()), Role::Count, tokens.text.two).named("lesson", "plan-count").into_any_element()
		}
	};
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two);
	let content = h_flex()
		.w_full()
		.min_w_0()
		.gap(px(10.))
		.items_center()
		.child(h_flex().flex_none().gap(px(4.)).children(segments))
		.child(line)
		.child(div().flex_1())
		.when(at.folds, |row| row.child(chevron));
	Some(div().w_full().min_w_0().px(px(4.)).py(px(4.)).child(content).into_any_element())
}
