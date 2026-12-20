//! Step and homework row renderers for the right-column Plan card: resting interactive rows
//! animated through `motion::rows::listed` + `Presence::row_in_list` + `motion::fill::sliding`,
//! and lightweight visual rows rendered inside `DragAperture` during active drag/settle.

use std::cell::Cell;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::KeyCallback;
use super::right_plan::{HoveredStep, RightHomeworkItem, RightPlanData, RightPlanStep};
use super::right_plan_resize::ROW_GAP;
use crate::derive::plan_window::PlanWindow;
use crate::kit::changing::crossing;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::look::tint::mix;
use crate::motion::fill::sliding;
use crate::motion::rows::listed;
use crate::motion::{Travel, to};

/// Shared styling and hover/jump hooks for step rows in the Plan card.
#[derive(Clone, Copy)]
pub(super) struct StepRowStyle<'a> {
	pub(super) space_fill: Hsla,
	pub(super) num_w: Option<Pixels>,
	pub(super) tether_hover: bool,
	pub(super) hovered: &'a Entity<HoveredStep>,
	pub(super) on_jump: Option<&'a KeyCallback>,
}

/// Renders the resting (`Idle`) visible slice `win.start..win.end` through `listed` and
/// `Presence::row_in_list` inside `sliding("plan-lit")`.
pub(super) fn render_idle_rows(
	plan: &RightPlanData,
	(homework, win, drag_gen): (bool, PlanWindow, u64),
	style: StepRowStyle<'_>,
	(well, radius_row): (Hsla, Pixels),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let scope = SharedString::from(format!("g{drag_gen}-{}", if homework { "hw" } else { "st" }));
	let moving = Cell::new(false);
	let mut above = 0_f32;
	let (boxed, lit): (Vec<AnyElement>, Option<usize>) = if homework {
		let visible: Vec<RightHomeworkItem> = plan.problems[win.start..win.end].to_vec();
		let now: Vec<(&RightHomeworkItem, bool)> = visible.iter().map(|item| (item, true)).collect();
		let room_id = |id: &SharedString| ElementId::Name(format!("room:plan-hw:{id}").into());
		let slots = listed(("ow-right-plan", &scope, true, false), &now, |item| item.number.clone(), room_id, &moving, window, cx);
		let lit = slots.iter().position(|slot| slot.shown && slot.row.open);
		let boxed = slots
			.iter()
			.filter_map(|slot| {
				let el = homework_row(&slot.row, plan.problems_blocked, style.space_fill, plan.on_pick_problem.as_ref(), !slot.shown, window, cx);
				slot.room.following().row_in_list(&room_id(&slot.row.number), px(ROW_GAP), el, &mut above, window, cx)
			})
			.collect();
		(boxed, lit)
	} else {
		let visible: Vec<(usize, RightPlanStep)> = (win.start..win.end).map(|idx| (idx, plan.steps[idx].clone())).collect();
		let now: Vec<(&(usize, RightPlanStep), bool)> = visible.iter().map(|item| (item, true)).collect();
		let room_id = |id: &SharedString| ElementId::Name(format!("room:plan-st:{id}").into());
		let slots = listed(("ow-right-plan", &scope, true, false), &now, |(_, step)| step.id.clone(), room_id, &moving, window, cx);
		let lit = slots.iter().position(|slot| slot.shown && slot.row.1.current);
		let boxed = slots
			.iter()
			.filter_map(|slot| {
				let (idx, step) = &slot.row;
				let el = plan_step_row(*idx, step, style, !slot.shown, window, cx);
				slot.room.following().row_in_list(&room_id(&step.id), px(ROW_GAP), el, &mut above, window, cx)
			})
			.collect();
		(boxed, lit)
	};
	sliding("plan-lit", v_flex().w_full().gap(px(ROW_GAP)).children(boxed), lit, well, radius_row, window, cx)
}

/// Renders all `total` lightweight visual rows for `DragAperture` (matching exact resting row
/// geometry, directly styling the lit row with `well` for zero drag lag and zero clipped `ctl:`s).
pub(super) fn render_visual_rows(plan: &RightPlanData, homework: bool, style: StepRowStyle<'_>, (well, radius_row): (Hsla, Pixels), cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let (one, two, edge) = (tokens.text.one, tokens.text.two, tokens.surface.edge);
	let static_mark = |state: Mark| {
		let inner: AnyElement = match state {
			Mark::Done => PixelIcon::new(PixelGlyph::Check).size(px(13.)).color(two).into_any_element(),
			Mark::Current => div().size(px(8.)).flex_none().rounded_full().bg(style.space_fill).into_any_element(),
			Mark::Upcoming => div().size(px(8.)).flex_none().rounded_full().bg(edge).into_any_element(),
		};
		div().w(px(16.)).h(px(24.)).flex_none().flex().items_center().justify_center().child(inner)
	};
	if homework {
		plan.problems
			.iter()
			.map(|item| {
				let state = if item.done { Mark::Done } else if item.open { Mark::Current } else { Mark::Upcoming };
				let ink = if item.open { one } else { two };
				let title = (item.title != item.number).then(|| {
					let w = Words::new(item.title.clone(), Role::Ui, ink).wraps();
					if item.open { w.medium() } else { w }
				});
				h_flex()
					.w_full()
					.min_w_0()
					.items_start()
					.px(px(8.))
					.py(px(6.))
					.gap(px(10.))
					.when(item.open, |el| el.rounded(radius_row).bg(well))
					.child(static_mark(state))
					.child(div().flex_none().pt(px(2.)).child(Words::new(item.number.clone(), Role::Count, ink)))
					.children(title.map(|w| div().flex_1().min_w_0().child(w)))
					.into_any_element()
			})
			.collect()
	} else {
		plan.steps
			.iter()
			.enumerate()
			.map(|(idx, step)| {
				let state = if step.done { Mark::Done } else if step.current { Mark::Current } else { Mark::Upcoming };
				let ink = if step.current || (step.done && step.jump_to.is_some()) { one } else { two };
				let num_ink = tokens.panel_ink(if step.current { one } else { two }, tokens.glass.panel.fill, tokens.surface.placeholder);
				let words = Words::new(step.title.clone(), Role::Ui, ink).wraps();
				let title = if step.current { words.medium() } else { words };
				h_flex()
					.w_full()
					.min_w_0()
					.items_start()
					.px(px(8.))
					.py(px(6.))
					.gap(px(10.))
					.when(step.current, |el| el.rounded(radius_row).bg(well))
					.child(static_mark(state))
					.children(style.num_w.map(|w| div().w(w).flex_none().pt(px(2.)).child(Words::new((idx + 1).to_string(), Role::Count, num_ink))))
					.child(div().flex_1().min_w_0().child(title))
					.into_any_element()
			})
			.collect()
	}
}

/// What a step's or problem's mark shows.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	Done,
	Current,
	Upcoming,
}

/// A step's or problem's mark: a check when done, a dot in the space's color when current, a dot
/// at the edge's tone after.
fn mark(id: &str, state: Mark, space_fill: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let (edge, check_ink, key) = (cx.look().tokens.surface.edge, cx.look().tokens.text.two, cx.look().moves.key);
	let (done, lit) = window.with_element_namespace(ElementId::Name(format!("plan-mark:{id}").into()), |window| {
		let wanted = if state == Mark::Current { 1. } else { 0. };
		let kept = window.use_keyed_state("lit", cx, |_, _| wanted);
		let lit = if state == Mark::Done { *kept.read(cx) } else { wanted };
		kept.update(cx, |kept, _| *kept = lit);
		let done = to("done", if state == Mark::Done { 1. } else { 0. }, key, Travel::Tone, window, cx);
		(done, to("lit", lit, key, Travel::Tone, window, cx))
	});
	let centered = || div().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
	let check = (done > 0.).then(|| centered().opacity(done).child(PixelIcon::new(PixelGlyph::Check).size(px(13.)).color(check_ink)));
	let dot = (done < 1.).then(|| centered().opacity(1. - done).child(div().size(px(8.)).flex_none().rounded_full().bg(mix(edge, space_fill, lit))));
	div().relative().w(px(16.)).h(px(24.)).flex_none().children(check).children(dot).into_any_element()
}

/// How a step's or problem's words stand.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
	/// The lit row's, in Medium.
	Lit,
	Bright,
	Quiet,
}

/// A step's or problem's words: cross-fades where they stand when text changes; ink eases and
/// weight changes at once so no second wrapped copy lies over a row.
fn label(id: &str, thing: &str, title: SharedString, ink: Ink, window: &mut Window, cx: &mut App) -> AnyElement {
	let (one, two, key) = (cx.look().tokens.text.one, cx.look().tokens.text.two, cx.look().moves.key);
	let lit = window.with_element_namespace(ElementId::Name(format!("plan-label:{id}").into()), |window| to("lit", if ink == Ink::Quiet { 0. } else { 1. }, key, Travel::Tone, window, cx));
	let color = mix(two, one, lit);
	crossing(
		"lesson",
		id,
		&title,
		move |title, named| {
			let words = Words::new(title.clone(), Role::Ui, color).wraps();
			Some(named.words(if ink == Ink::Lit { words.medium() } else { words }, thing))
		},
		window,
		cx,
	)
}

fn plan_step_row(idx: usize, step: &RightPlanStep, style: StepRowStyle<'_>, leaving: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = if step.done { Mark::Done } else if step.current { Mark::Current } else { Mark::Upcoming };
	let marker_slot = mark(&step.id, state, style.space_fill, window, cx);
	let ink = if step.current { Ink::Lit } else if step.done && step.jump_to.is_some() { Ink::Bright } else { Ink::Quiet };
	let title = label(&format!("plan-title:{}", step.id), &format!("plan-{idx}"), step.title.clone(), ink, window, cx);
	let (num_ink, hover_fill, radius_row) = {
		let tokens = &cx.look().tokens;
		let base = if step.current { tokens.text.one } else { tokens.text.two };
		(tokens.panel_ink(base, tokens.glass.panel.fill, tokens.surface.placeholder), tokens.surface.hover, tokens.radius.row)
	};
	let number_slot = style.num_w.map(|w| {
		div().w(w).flex_none().pt(px(2.)).child(Words::new((idx + 1).to_string(), Role::Count, num_ink).named("lesson", &format!("plan-{idx}-num")))
	});
	let clickable_jump = step.done && step.jump_to.is_some() && style.on_jump.is_some();
	let hovered_val = *style.hovered.read(cx);
	let show_tether_wash = style.tether_hover && !step.current && match hovered_val {
		Some((i, from_map)) if i == idx => from_map || !clickable_jump,
		_ => false,
	};

	let mut row = h_flex()
		.id(reg(&format!("lesson:plan-{idx}-cell")))
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.when(show_tether_wash, |el| el.rounded(radius_row).bg(hover_fill))
		.child(marker_slot)
		.children(number_slot)
		.child(div().flex_1().min_w_0().child(title));

	if style.tether_hover {
		let hovered = style.hovered.clone();
		row = row.on_hover(move |over, _, cx| {
			let next = if *over {
				Some((idx, false))
			} else if *hovered.read(cx) == Some((idx, false)) {
				None
			} else {
				return;
			};
			if *hovered.read(cx) != next {
				hovered.update(cx, |slot, cx| {
					*slot = next;
					cx.notify();
				});
			}
		});
	}
	let row = row.test_support();

	if step.done && let Some(target) = step.jump_to.clone() && let Some(cb) = style.on_jump {
		let on_jump = cb.clone();
		let tip = match step.graded_right {
			Some((right, graded)) => format!("{}, {right} of {graded} right", step.title),
			None => step.title.to_string(),
		};
		return Key::new(ctl("lesson", &format!("plan-{idx}-jump")), KeyKind::Row)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
			.leaving(leaving)
			.child(row)
			.on_click(move |_, window, cx| on_jump(target.clone(), window, cx))
			.into_any_element();
	}
	row.into_any_element()
}

fn homework_row(
	item: &RightHomeworkItem,
	blocked: Option<&'static str>,
	space_fill: Hsla,
	on_pick: Option<&KeyCallback>,
	leaving: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let state = if item.done { Mark::Done } else if item.open { Mark::Current } else { Mark::Upcoming };
	let marker_slot = mark(&format!("problem-{}", item.number), state, space_fill, window, cx);
	let ink = if item.open { Ink::Lit } else { Ink::Quiet };
	let (one, two, key) = (cx.look().tokens.text.one, cx.look().tokens.text.two, cx.look().moves.key);
	let lit = window.with_element_namespace(ElementId::Name(format!("plan-number:{}", item.number).into()), |window| to("lit", if item.open { 1. } else { 0. }, key, Travel::Tone, window, cx));
	let number_ink = mix(two, one, lit);
	let num = Words::new(item.number.clone(), Role::Count, number_ink).named("lesson", &format!("problem-{}-number", item.number));
	let name = (item.title != item.number).then(|| label(&format!("problem-title:{}", item.number), &format!("problem-{}-title", item.number), item.title.clone(), ink, window, cx));
	let tip = match blocked {
		Some(why) if !item.open => format!("{}. {why}", item.title),
		_ => item.title.to_string(),
	};
	let content = h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.child(marker_slot)
		.child(div().flex_none().pt(px(2.)).child(num))
		.children(name.map(|el| div().flex_1().min_w_0().child(el)));

	if let Some(cb) = on_pick {
		let on_pick = cb.clone();
		let number = item.number.clone();
		Key::new(ctl("lesson", &format!("problem-{}", item.number)), KeyKind::Row)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
			.leaving(leaving)
			.child(content)
			.on_click(move |_, window, cx| on_pick(number.clone(), window, cx))
			.into_any_element()
	} else {
		content.into_any_element()
	}
}
