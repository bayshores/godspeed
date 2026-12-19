//! Right-column `Plan` tab: the open problem's card, the `Plan` card (vertical step list or
//! homework problem list with `Plan map` and `End plan`) and the hug-content `Kept` takeaways card.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::KeyCallback;
use crate::kit::changing::crossing;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::{inset, sheet};
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::tint::mix;
use crate::motion::fill::sliding;
use crate::motion::room::Room;
use crate::motion::{Travel, to};
use crate::records::lesson::KeptItem;

/// One step rendered inside the right-column `Plan` card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightPlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) current: bool,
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

	/// Header word inside the `Plan` card (`Step N`, or `Problems`: the open one's card above
	/// names it), never repeating `Plan` or the `done/total` count shown in the switcher tab above.
	fn header_label(&self) -> SharedString {
		if self.is_homework && !self.problems.is_empty() {
			return SharedString::from("Problems");
		}
		let step_n = self.current.map(|i| i + 1).unwrap_or_else(|| (self.done + 1).min(self.total.max(1)));
		SharedString::from(format!("Step {step_n}"))
	}
}

/// Renders the `Plan` tab body: the open problem's card, the `Plan` card, and the `Kept` card
/// beneath them, whose room opens as the first takeaway is kept and the card fades in once it is
/// open; as the last goes the card fades out and then its room shuts (`motion/room.rs`).
pub(crate) fn right_plan_tab_body(problem: Option<AnyElement>, plan: Option<&RightPlanData>, kept: &[KeptItem], space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ElementId::Name("ow-right:kept-room".into());
	let room = Room::of(&id, !kept.is_empty(), window, cx);
	// A card on its way out keeps the takeaways it had, held only when they change.
	let last = window.use_keyed_state("ow-right:kept-last", cx, |_, _| Vec::<KeptItem>::new());
	if !kept.is_empty() && last.read(cx).as_slice() != kept {
		last.update(cx, |last, _| *last = kept.to_vec());
	}
	let going = (kept.is_empty() && room.drawn()).then(|| last.read(cx).clone());
	let items = if kept.is_empty() { going.as_deref().unwrap_or_default() } else { kept };
	let kept = room.drawn().then(|| right_kept_card(items, window, cx)).flatten().and_then(|card| room.row(&id, px(12.), card, window, cx));
	v_flex().w_full().gap(px(12.)).children(problem).children(plan.map(|plan| right_plan_card(plan, space_color, window, cx))).children(kept).into_any_element()
}

/// Renders the hug-content `Plan` card (`Step N` header, optional `Plan map`,
/// permanent `End plan`, and aligned vertical step or homework problem rows). The lit row's fill
/// slides to the next as the current step moves on.
pub(crate) fn right_plan_card(plan: &RightPlanData, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (one, two, space_fill, well, radius_row) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.two, space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill), tokens.surface.well, tokens.radius.row)
	};

	let map_btn = (!plan.is_homework && plan.show_map)
		.then(|| {
			let on_map = plan.on_map.as_ref()?.clone();
			Some(
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::Tile)
					.snug()
					.px(px(10.))
					.gap(px(6.))
					.child(PixelIcon::new(PixelGlyph::Branch).size(px(13.)).color(two))
					.child(Words::new("Plan map", Role::Key, one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| on_map(window, cx)),
			)
		})
		.flatten();

	let end_btn = plan.on_end_plan.as_ref().map(|cb| {
		let on_end = cb.clone();
		let mut k = Key::new(ctl("lesson", "end-plan"), KeyKind::Tile)
			.snug()
			.px(px(10.))
			.disabled(plan.busy)
			.child(Words::new("End plan", Role::Key, one).named("lesson", "end-plan"));
		if !plan.busy {
			k = k.on_click(move |_, window, cx| on_end(window, cx));
		}
		k
	});

	let head_words = crossing("ow-right", "plan-head", &plan.header_label(), |text, named| Some(named.words(Words::new(text.clone(), Role::Section, one), "plan-head")), window, cx);
	// The words take their own width, so the keys beside them stay on their line.
	let head_words = div().flex_none().child(head_words);
	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(head_words)
		.child(h_flex().flex_none().items_center().gap(px(6.)).children(map_btn).children(end_btn));

	let homework = plan.is_homework && !plan.problems.is_empty();
	let (rows, lit): (Vec<AnyElement>, Option<usize>) = if homework {
		let rows = plan.problems.iter().map(|item| homework_row(item, plan.problems_blocked, space_fill, plan.on_pick_problem.as_ref(), window, cx)).collect();
		(rows, plan.problems.iter().position(|item| item.open))
	} else {
		let rows = plan.steps.iter().enumerate().map(|(idx, step)| plan_step_row(idx, step, space_fill, plan.on_jump_step.as_ref(), window, cx)).collect();
		(rows, plan.steps.iter().position(|step| step.current))
	};
	let rows = sliding("plan-lit", v_flex().w_full().gap(px(4.)).children(rows), lit, well, radius_row, window, cx);

	sheet(cx)
		.id(reg("ow-right:plan"))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.flex()
		.flex_col()
		.child(head)
		.child(rows)
		.test_support()
		.into_any_element()
}

/// What a step's or problem's mark shows.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	Done,
	Current,
	Upcoming,
}

/// A step's or problem's mark: a check when done, a dot in the space's color when current, a dot
/// at the edge's tone after. A change fades from one to the other, never in one frame, mixing the
/// dot's color channel by channel so it moves evenly. The dot is drawn over the check, so where
/// they overlap the pixels change by one fade's share a frame, not two. A dot that gives way to the
/// check keeps its color, so it fades out in one move and not two.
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

/// A step's or problem's words. They cross-fade where they stand when their text changes; their ink
/// eases and their weight changes at once, so no second copy of a title is ever drawn in the other
/// weight, which could wrap onto the next row.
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
	.into_any_element()
}

fn plan_step_row(
	idx: usize,
	step: &RightPlanStep,
	space_fill: Hsla,
	on_jump: Option<&KeyCallback>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let state = if step.done {
		Mark::Done
	} else if step.current {
		Mark::Current
	} else {
		Mark::Upcoming
	};
	let marker_slot = mark(&step.id, state, space_fill, window, cx);

	let ink = if step.current {
		Ink::Lit
	} else if step.done && step.jump_to.is_some() {
		Ink::Bright
	} else {
		Ink::Quiet
	};
	let title = label(&format!("plan-title:{}", step.id), &format!("plan-{idx}"), step.title.clone(), ink, window, cx);

	let row = h_flex()
		.id(reg(&format!("lesson:plan-{idx}-cell")))
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.child(marker_slot)
		.child(div().flex_1().min_w_0().child(title))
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
		return Key::new(ctl("lesson", &format!("plan-{idx}-jump")), KeyKind::Row)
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
	on_pick: Option<&KeyCallback>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let state = if item.done {
		Mark::Done
	} else if item.open {
		Mark::Current
	} else {
		Mark::Upcoming
	};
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
			.child(content)
			.on_click(move |_, window, cx| on_pick(number.clone(), window, cx))
			.into_any_element()
	} else {
		content.into_any_element()
	}
}

/// Separate hug-content `Kept` card showing earned takeaway sentences; hidden completely at 0 items.
pub(crate) fn right_kept_card(kept: &[KeptItem], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if kept.is_empty() {
		return None;
	}
	let (one, two) = (cx.look().tokens.text.one, cx.look().tokens.text.two);
	let rows: Vec<AnyElement> = kept
		.iter()
		.enumerate()
		.map(|(idx, item)| {
			let phrase = item
				.phrase
				.as_ref()
				.filter(|p| !p.trim().is_empty())
				.map(|p| Words::new(p.clone(), Role::Ui, one).medium().named("ow-right", &format!("kept-phrase-{idx}")).wraps());
			let body_ink = if phrase.is_some() { two } else { one };
			let text = tool_words("ow-right", &format!("kept-{idx}"), &item.text, (Role::Body, body_ink), window, cx);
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
		sheet(cx)
			.id(reg("ow-right:kept"))
			.w_full()
			.p(px(16.))
			.gap(px(10.))
			.flex()
			.flex_col()
			.child(Words::new("Kept", Role::Section, one).named("ow-right", "kept-head"))
			.child(v_flex().w_full().gap(px(8.)).children(rows))
			.test_support()
			.into_any_element(),
	)
}
