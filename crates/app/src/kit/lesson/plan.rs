//! The lesson's plan, under the head. Folded, one short segment per step (done, the current one in
//! the space's color, still to come) and the current step's name; a click unfolds every step as a
//! cell with its number, name and bar. A step marked done lights: its row fills, stays lit for two
//! seconds, then goes out.

use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, Window, div, px};

use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::lesson::LessonPage;

/// Where the plan is: its steps, steps done, the current one, the one lit and since when.
#[derive(Clone, Copy)]
pub(crate) struct PlanAt<'a> {
	pub(crate) steps: &'a [SharedString],
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) open: bool,
	/// Show `"As printed"` at the end of the step line while a printed homework problem is open.
	pub(crate) printed_toggle: Option<bool>,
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
	if at.steps.is_empty() {
		return None;
	}
	let lit = lit_share(at.lit, window, cx);
	let tokens = &cx.look().tokens;
	let tone = |step: usize| {
		if step < at.done {
			tokens.text.one
		} else if Some(step) == at.current {
			color
		} else {
			tokens.surface.border
		}
	};
	let content = if at.open {
		let cells = at.steps.iter().enumerate().map(|(step, name)| {
			let is_current = Some(step) == at.current;
			let fill = lit.filter(|(lit, _)| *lit == step).map_or(gpui_kit::transparent_black(), |(_, share)| tokens.surface.selected.opacity(share));
			let check = (step < at.done).then(|| PixelIcon::new(PixelGlyph::Check).color(tokens.text.two));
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
			v_flex()
				.min_w(px(150.))
				.max_w(px(260.))
				.flex_1()
				.p(px(8.))
				.gap(px(6.))
				.rounded(tokens.radius.row)
				.bg(fill)
				.child(head)
				.child(Words::new(name.clone(), Role::Ui, name_color).named("lesson", &format!("plan-{step}")).wraps())
				.child(div().h(px(6.)).w_full().bg(tone(step)))
		});
		h_flex().w_full().flex_wrap().gap(px(12.)).children(cells).into_any_element()
	} else {
		let segments = at.steps.iter().enumerate().map(|(step, name)| {
			let tip = name.to_string();
			div().id(("plan-segment", step)).py(px(6.)).child(div().w(px(24.)).h(px(8.)).bg(tone(step))).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
		});
		// With every step done, the last one keeps its name in the row.
		let active_index = at.current.or(at.done.checked_sub(1)).unwrap_or(0);
		let step_badge = div()
			.relative()
			.h(px(24.))
			.min_w(px(28.))
			.px(px(6.))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.child(pixel::notched_backdrop(color, None))
			.child(Words::new((active_index + 1).to_string(), Role::Count, tokens.text.on_space).named("lesson", "plan-step-num"));
		let name = at.steps.get(active_index).map(|name| Words::new(name.clone(), Role::Ui, tokens.text.two).named("lesson", "plan-current").cut());
		let count = Words::new(format!("Step {} of {}", active_index + 1, at.steps.len()), Role::Count, tokens.text.two).named("lesson", "plan-count");
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two);
		h_flex()
			.w_full()
			.min_w_0()
			.gap(px(10.))
			.items_center()
			.child(h_flex().flex_none().gap(px(4.)).children(segments))
			.child(step_badge)
			.children(name)
			.child(div().flex_1())
			.child(count)
			.child(chevron)
			.into_any_element()
	};
	// Folded, the whole row lights, since its one name is the current step's.
	let fill = lit.filter(|_| !at.open).map_or(gpui_kit::transparent_black(), |(_, share)| tokens.surface.selected.opacity(share));
	let plan_page = page.clone();
	let lit_row = div().w_full().min_w_0().px(px(8.)).py(px(4.)).rounded(tokens.radius.row).bg(fill).child(content);
	let key = Key::new(ctl("lesson", "plan"), KeyKind::Flat).flex_1().min_w_0().child(lit_row).on_click(move |_, _, cx| plan_page.update(cx, LessonPage::toggle_plan));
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
