//! The lesson's plan, under the head. Folded, one short segment per step (done, the current one in
//! the space's color, still to come) and the current step's name; a click unfolds every step as a
//! cell with its number, name and bar. A step marked done lights: its row fills, stays lit for two
//! seconds, then goes out.

use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, Window, div, px, relative};

use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::kit::keys::own_press;
use crate::kit::lesson::plan_map::mini_map;
use crate::pages::lesson::LessonPage;
use crate::records::lesson::StepJump;
use crate::records::lesson_sheets::{ProblemListItem, problem_title};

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
	/// Show `"As printed"` at the end of the step line while a printed homework problem is open.
	pub(crate) printed_toggle: Option<bool>,
	/// A lesson with a problem list shows its problems in place of steps.
	pub(crate) problems: Option<ProblemsAt<'a>>,
}

impl PlanAt<'_> {
	pub(crate) fn is_done(&self, step: usize) -> bool {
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
	let key = match at.problems {
		Some(problems) => problem_row(page, problems, at.open, color, cx)?,
		None if at.steps.is_empty() => return None,
		None => steps_row(page, at, color, window, cx),
	};
	let tokens = &cx.look().tokens;
	let printed_key = at.printed_toggle.map(|printed| {
		let page = page.clone();
		Key::new(ctl("lesson", "piece-printed"), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.selected(printed)
			.child(Words::new("As printed", Role::Key, tokens.text.one).named("lesson", "piece-printed"))
			.on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_printed))
	});
	let row = h_flex().w_full().min_w_0().gap(px(8.)).items_center().child(key).children(printed_key);
	Some(glide("lesson:plan", row, window, cx))
}

/// A step's color in the row: done in ink, the current one in the space's `color`, the rest light.
pub(crate) fn step_tone(at: PlanAt<'_>, step: usize, color: Hsla, tokens: &Tokens) -> Hsla {
	if at.is_done(step) {
		tokens.text.one
	} else if Some(step) == at.current {
		color
	} else {
		tokens.surface.border
	}
}

/// A plan lesson's row as the key that folds and unfolds it.
fn steps_row(page: &Entity<LessonPage>, at: PlanAt<'_>, color: Hsla, window: &mut Window, cx: &mut App) -> Key {
	let lit = lit_share(at.lit, window, cx);
	let map = if at.open { mini_map(page, at, color, cx) } else { None };
	let tokens = &cx.look().tokens;
	let tone = |step: usize| step_tone(at, step, color, tokens);
	let content = if at.open {
		let cells = at.steps.iter().enumerate().map(|(step, name)| -> AnyElement {
			let is_current = Some(step) == at.current;
			let fill = lit.filter(|(lit, _)| *lit == step).map_or(gpui_kit::transparent_black(), |(_, share)| tokens.surface.selected.opacity(share));
			let check = at.is_done(step).then(|| PixelIcon::new(PixelGlyph::Check).color(tokens.text.two));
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
				Words::new((step + 1).to_string(), Role::Count, tokens.text.two)
					.named("lesson", &format!("plan-{step}-number"))
					.into_any_element()
			};
			let head = h_flex().items_center().gap(px(6.)).children(check).child(num_el);
			let name_color = if is_current { tokens.text.one } else { tokens.text.two };
			let cell = v_flex()
				.min_w(px(150.))
				.max_w(px(260.))
				.flex_1()
				.p(px(8.))
				.gap(px(6.))
				.rounded(tokens.radius.row)
				.bg(fill)
				.child(head)
				.child(Words::new(name.clone(), Role::Ui, name_color).named("lesson", &format!("plan-{step}")).wraps())
				.child(div().h(px(6.)).w_full().bg(tone(step)));
			// A done step goes back to its first answer (`jumpTarget` in plan-row-model.ts).
			let Some(jump) = at.jumps.get(step).cloned().flatten().filter(|_| at.is_done(step)) else { return cell.into_any_element() };
			let tip = match jump.right {
				Some((right, graded)) => format!("{name}, {right} of {graded} right"),
				None => name.to_string(),
			};
			let jump_page = page.clone();
			let key = Key::new(ctl("lesson", &format!("plan-{step}-jump")), KeyKind::Flat)
				.w_full()
				.tip(tip)
				.child(cell.w_full().max_w_full())
				.on_click(move |_, _, cx| jump_page.update(cx, |page, cx| page.reveal_answer(jump.to.clone(), cx)));
			own_press(key).flex_1().min_w(px(150.)).max_w(px(260.)).into_any_element()
		});
		let cells = h_flex().flex_1().min_w_0().flex_wrap().gap(px(12.)).children(cells);
		h_flex().w_full().items_start().gap(px(24.)).child(cells).children(map).into_any_element()
	} else {
		// Folded, the steps run across the row as blocks, the current step's name and the count
		// after them (`StepsRow`).
		let segments = at.steps.iter().enumerate().map(|(step, name)| {
			let tip = name.to_string();
			div().id(("plan-segment", step)).flex_1().min_w_0().h(px(8.)).bg(tone(step)).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
		});
		// With every step done, the last one keeps its name in the row.
		let active_index = at.current.or(at.done.checked_sub(1)).unwrap_or(0);
		let name = at.steps.get(active_index).map(|name| div().max_w(relative(0.45)).min_w_0().flex().child(Words::new(name.clone(), Role::Ui, tokens.text.two).upright().named("lesson", "plan-current").cut()));
		let count = Words::new(format!("Step {} of {}", active_index + 1, at.steps.len()), Role::Count, tokens.text.two).named("lesson", "plan-count");
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two);
		h_flex()
			.w_full()
			.min_w_0()
			.gap(px(16.))
			.items_center()
			.child(h_flex().flex_1().min_w_0().gap(px(4.)).children(segments))
			.children(name)
			.child(div().flex_none().child(count))
			.child(chevron)
			.into_any_element()
	};
	// Folded, the whole row lights, since its one name is the current step's.
	let fill = lit.filter(|_| !at.open).map_or(gpui_kit::transparent_black(), |(_, share)| tokens.surface.selected.opacity(share));
	let plan_page = page.clone();
	let lit_row = div().w_full().min_w_0().px(px(8.)).py(px(4.)).rounded(tokens.radius.row).bg(fill).child(content);
	Key::new(ctl("lesson", "plan"), KeyKind::Flat).flex_1().min_w_0().child(lit_row).on_click(move |_, _, cx| plan_page.update(cx, LessonPage::toggle_plan))
}

/// A problem list's row (`problemListRow` in plan-row-model.ts): folded, one segment per problem
/// and the open one's number and title, or how many are done; open, every problem as a key that
/// opens it, or takes the learner to the work when it is the open one.
fn problem_row(page: &Entity<LessonPage>, problems: ProblemsAt<'_>, open: bool, color: Hsla, cx: &App) -> Option<Key> {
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
			tokens.surface.border
		}
	};
	let content = if open {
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
				let head = h_flex().items_baseline().gap(px(8.)).children(check).child(Words::new(p.number.clone(), Role::Count, ink).named("lesson", &format!("{thing}-number")));
				let name = (p.title != p.number).then(|| Words::new(p.title.clone(), Role::Ui, ink).named("lesson", &format!("{thing}-title")).wraps());
				let (pick_page, number) = (page.clone(), p.number.clone());
				let key = Key::new(ctl("lesson", &thing), KeyKind::Flat)
					.min_w(px(150.))
					.max_w(px(260.))
					.flex_1()
					.flex_col()
					.items_start()
					.p(px(8.))
					.gap(px(6.))
					.tip(tip)
					.child(head)
					.children(name)
					.child(div().mt_auto().h(px(6.)).w_full().bg(tone(p)))
					.on_click(move |_, window, cx| pick_page.update(cx, |page, cx| page.pick_problem(number.clone(), window, cx)));
				own_press(key).flex_1().min_w(px(150.)).max_w(px(260.)).into_any_element()
			})
			.collect();
		h_flex().w_full().flex_wrap().gap(px(12.)).children(cells).into_any_element()
	} else {
		let segments = problems.list.iter().enumerate().map(|(at, p)| {
			let tip = p.title.to_string();
			div().id(("problem-segment", at)).py(px(6.)).child(div().w(px(24.)).h(px(8.)).bg(tone(p))).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
		});
		let line: AnyElement = match problems.list.iter().find(|p| current(p)) {
			Some(p) => h_flex()
				.min_w_0()
				.gap(px(10.))
				.items_center()
				.child(Words::new(problem_title(&p.number), Role::Count, tokens.text.two).named("lesson", "plan-count"))
				.children((p.title != p.number).then(|| Words::new(p.title.clone(), Role::Ui, tokens.text.two).named("lesson", "plan-current").cut()))
				.into_any_element(),
			None => {
				let done = problems.list.iter().filter(|p| p.done).count();
				Words::new(format!("{done} of {} done", problems.list.len()), Role::Count, tokens.text.two).named("lesson", "plan-count").into_any_element()
			}
		};
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two);
		h_flex()
			.w_full()
			.min_w_0()
			.gap(px(10.))
			.items_center()
			.child(h_flex().flex_none().gap(px(4.)).children(segments))
			.child(line)
			.child(div().flex_1())
			.child(chevron)
			.into_any_element()
	};
	let plan_page = page.clone();
	let lit_row = div().w_full().min_w_0().px(px(8.)).py(px(4.)).child(content);
	Some(Key::new(ctl("lesson", "plan"), KeyKind::Flat).flex_1().min_w_0().child(lit_row).on_click(move |_, _, cx| plan_page.update(cx, LessonPage::toggle_plan)))
}
