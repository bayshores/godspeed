//! Right-column `Plan` card (vertical step list or homework problem list with `Plan map` and
//! `End plan`) and separate hug-content `Kept` takeaways card.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, div, px};

use super::files_column::KeyCallback;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::{inset, sheet};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::records::lesson::KeptItem;

/// One step rendered inside the right-column `Plan` card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightPlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) current: bool,
	/// True on the upcoming step while the chat is paused at a topic checkpoint.
	pub(crate) next_up: bool,
	pub(crate) jump_to: Option<SharedString>,
	pub(crate) graded_right: Option<(usize, usize)>,
}

/// One homework problem rendered in the right-column `Plan` slot when working on a problem set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightHomeworkItem {
	pub(crate) number: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) open: bool,
}

/// Data and callbacks for the right-column `Plan` tab (study plan steps or homework problems).
#[derive(Clone)]
pub(crate) struct RightPlanData {
	pub(crate) steps: Vec<RightPlanStep>,
	pub(crate) done: usize,
	pub(crate) total: usize,
	pub(crate) current: Option<usize>,
	pub(crate) at_checkpoint: bool,
	pub(crate) is_homework: bool,
	pub(crate) problems: Vec<RightHomeworkItem>,
	pub(crate) problems_blocked: Option<&'static str>,
	/// Show the `Plan map` button when the plan has branching links.
	pub(crate) show_map: bool,
	pub(crate) busy: bool,
	pub(crate) on_map: Option<OnPress>,
	pub(crate) on_end_plan: Option<OnPress>,
	pub(crate) on_jump_step: Option<KeyCallback>,
	pub(crate) on_pick_problem: Option<KeyCallback>,
}

impl RightPlanData {
	/// Compact `done/total` progress badge for the `Plan` switcher tab, when counts exist.
	pub(crate) fn badge_text(&self) -> Option<SharedString> {
		let (done, total) = if self.is_homework && !self.problems.is_empty() {
			(self.problems.iter().filter(|p| p.done).count(), self.problems.len())
		} else {
			(self.done, self.total)
		};
		(total > 0).then(|| SharedString::from(format!("{done}/{total}")))
	}

	/// Header word inside the `Plan` card (`Step N`, `Checkpoint`, or `Problems`), never
	/// repeating `Plan` or the `done/total` count shown in the switcher tab above.
	fn header_label(&self) -> SharedString {
		if self.is_homework && !self.problems.is_empty() {
			return if let Some(open) = self.problems.iter().find(|p| p.open) {
				crate::records::lesson_sheets::problem_title(&open.number).into()
			} else {
				SharedString::from("Problems")
			};
		}
		if self.at_checkpoint {
			return SharedString::from("Checkpoint");
		}
		let step_n = self.current.map(|i| i + 1).unwrap_or_else(|| (self.done + 1).min(self.total.max(1)));
		SharedString::from(format!("Step {step_n}"))
	}
}

/// Renders the `Plan` tab body: hug-content `Plan` card plus separate hug-content `Kept` card
/// beneath it whenever kept takeaways exist.
pub(crate) fn right_plan_tab_body(plan: &RightPlanData, kept: &[KeptItem], space_color: Option<usize>, cx: &App) -> AnyElement {
	v_flex()
		.w_full()
		.gap(px(12.))
		.child(right_plan_card(plan, space_color, cx))
		.children(right_kept_card(kept, cx))
		.into_any_element()
}

/// Renders the hug-content `Plan` card (`Step N` or `Checkpoint` header, optional `Plan map`,
/// permanent `End plan`, and aligned vertical step or homework problem rows).
pub(crate) fn right_plan_card(plan: &RightPlanData, space_color: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let space_fill = space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill);
	let spot = tokens.spot(space_color);

	let map_btn = (!plan.is_homework && plan.show_map)
		.then(|| {
			let on_map = plan.on_map.as_ref()?.clone();
			Some(
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::OnRaised)
					.small()
					.px(px(10.))
					.gap(px(6.))
					.child(PixelIcon::new(PixelGlyph::Branch).size(px(13.)).color(tokens.text.two))
					.child(Words::new("Plan map", Role::Key, tokens.text.one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| on_map(window, cx)),
			)
		})
		.flatten();

	let end_btn = plan.on_end_plan.as_ref().map(|cb| {
		let on_end = cb.clone();
		let mut k = Key::new(ctl("lesson", "end-plan"), KeyKind::OnRaised)
			.small()
			.px(px(10.))
			.disabled(plan.busy)
			.child(Words::new("End plan", Role::Key, tokens.text.one).named("lesson", "end-plan"));
		if !plan.busy {
			k = k.on_click(move |_, window, cx| on_end(window, cx));
		}
		k
	});

	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new(plan.header_label(), Role::Section, tokens.text.one).named("ow-right", "plan-head"))
		.child(h_flex().flex_none().items_center().gap(px(6.)).children(map_btn).children(end_btn));

	let rows: Vec<AnyElement> = if plan.is_homework && !plan.problems.is_empty() {
		plan.problems
			.iter()
			.map(|item| homework_row(item, plan.problems_blocked, space_fill, spot, plan.on_pick_problem.as_ref(), cx))
			.collect()
	} else {
		plan.steps
			.iter()
			.enumerate()
			.map(|(idx, step)| plan_step_row(idx, step, space_fill, spot, plan.on_jump_step.as_ref(), cx))
			.collect()
	};

	sheet(space_color, cx)
		.id(reg("ow-right:plan"))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.flex()
		.flex_col()
		.child(head)
		.child(v_flex().w_full().gap(px(4.)).children(rows))
		.test_support()
		.into_any_element()
}

fn plan_step_row(
	idx: usize,
	step: &RightPlanStep,
	space_fill: Hsla,
	spot: Hsla,
	on_jump: Option<&KeyCallback>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let marker: AnyElement = if step.done {
		PixelIcon::new(PixelGlyph::Check).size(px(13.)).color(tokens.text.two).into_any_element()
	} else if step.current {
		div().size(px(8.)).flex_none().rounded_full().bg(space_fill).into_any_element()
	} else {
		let dot_bg = if step.next_up { spot } else { tokens.surface.edge };
		div().size(px(8.)).flex_none().rounded_full().bg(dot_bg).into_any_element()
	};
	let marker_slot = div().w(px(16.)).h(px(24.)).flex_none().flex().items_center().justify_center().child(marker);

	let active = step.current || step.next_up;
	let ink = if active || (step.done && step.jump_to.is_some()) { tokens.text.one } else { tokens.text.two };
	let title = Words::new(step.title.clone(), Role::Ui, ink).named("lesson", &format!("plan-{idx}")).wraps();
	let title = if active { title.medium() } else { title };

	let next_badge = step.next_up.then(|| {
		div()
			.flex_none()
			.h(px(22.))
			.px(px(7.))
			.rounded(px(4.))
			.bg(tokens.surface.selected)
			.flex()
			.items_center()
			.child(Words::new("Next", Role::Small, spot).named("lesson", &format!("plan-{idx}-next")))
	});

	let row = h_flex()
		.id(reg(&format!("lesson:plan-{idx}-cell")))
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.rounded(tokens.radius.row)
		.when(step.current, |d| d.bg(tokens.surface.well))
		.child(marker_slot)
		.child(div().flex_1().min_w_0().child(title))
		.children(next_badge)
		.test_support();

	if step.done
		&& let Some(target) = step.jump_to.clone()
		&& let Some(cb) = on_jump
	{
		let on_jump = cb.clone();
		let tip = match step.graded_right {
			Some((right, graded)) => format!("{}, {right} of {graded} right", step.title),
			None => step.title.to_string(),
		};
		return Key::new(ctl("lesson", &format!("plan-{idx}-jump")), KeyKind::Flat)
			.row_accent(spot)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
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
	spot: Hsla,
	on_pick: Option<&KeyCallback>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let marker: AnyElement = if item.done {
		PixelIcon::new(PixelGlyph::Check).size(px(13.)).color(tokens.text.two).into_any_element()
	} else if item.open {
		div().size(px(8.)).flex_none().rounded_full().bg(space_fill).into_any_element()
	} else {
		div().size(px(8.)).flex_none().rounded_full().bg(tokens.surface.edge).into_any_element()
	};
	let marker_slot = div().w(px(16.)).h(px(24.)).flex_none().flex().items_center().justify_center().child(marker);
	let ink = if item.open { tokens.text.one } else { tokens.text.two };
	let num = Words::new(item.number.clone(), Role::Count, ink).named("lesson", &format!("problem-{}-number", item.number));
	let name = (item.title != item.number).then(|| {
		let w = Words::new(item.title.clone(), Role::Ui, ink).named("lesson", &format!("problem-{}-title", item.number)).wraps();
		if item.open { w.medium() } else { w }
	});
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
		.rounded(tokens.radius.row)
		.when(item.open, |d| d.bg(tokens.surface.well))
		.child(marker_slot)
		.child(div().flex_none().pt(px(2.)).child(num))
		.children(name.map(|el| div().flex_1().min_w_0().child(el)));

	if let Some(cb) = on_pick {
		let on_pick = cb.clone();
		let number = item.number.clone();
		Key::new(ctl("lesson", &format!("problem-{}", item.number)), KeyKind::Flat)
			.row_accent(spot)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
			.child(content)
			.on_click(move |_, window, cx| on_pick(number.clone(), window, cx))
			.into_any_element()
	} else {
		content.into_any_element()
	}
}

/// Separate hug-content `Kept` card showing earned takeaway sentences; hidden completely at 0 items.
pub(crate) fn right_kept_card(kept: &[KeptItem], cx: &App) -> Option<AnyElement> {
	if kept.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let rows: Vec<AnyElement> = kept
		.iter()
		.enumerate()
		.map(|(idx, item)| {
			let phrase = item
				.phrase
				.as_ref()
				.filter(|p| !p.trim().is_empty())
				.map(|p| Words::new(p.clone(), Role::Ui, tokens.text.one).medium().named("ow-right", &format!("kept-phrase-{idx}")).wraps());
			let body_ink = if phrase.is_some() { tokens.text.two } else { tokens.text.one };
			let text = Words::new(item.text.clone(), Role::Body, body_ink).named("ow-right", &format!("kept-{idx}")).wraps();
			inset(cx)
				.w_full()
				.px(px(12.))
				.py(px(10.))
				.flex()
				.flex_col()
				.gap(px(4.))
				.children(phrase)
				.child(text)
				.into_any_element()
		})
		.collect();

	Some(
		sheet(None, cx)
			.id(reg("ow-right:kept"))
			.w_full()
			.p(px(16.))
			.gap(px(10.))
			.flex()
			.flex_col()
			.child(Words::new("Kept", Role::Section, tokens.text.one).named("ow-right", "kept-head"))
			.child(v_flex().w_full().gap(px(8.)).children(rows))
			.test_support()
			.into_any_element(),
	)
}
