//! Ask desk: what the teacher is doing during a turn (steps list), active background helpers with
//! inline Stop controls, plus waiting permission and interactive Plan approval cards delegated to
//! `kit::lesson::approvals::approval_card_for`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::kit::lesson::approvals::approval_card_for;
use crate::kit::lesson::wait::{background_job_row, visible_steps_without_jobs};
use crate::kit::pencil::BrailleSpinner;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::ask::AskModel;
use crate::records::ask::AskDesk;

/// Renders the Ask desk: heading sentence, live tool steps, active background helper rows, and any
/// waiting approval or Plan Cards, gliding smoothly in height as items arrive or finish.
pub(crate) fn desk_block(model: &AskModel, desk: &AskDesk, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let shown_steps = visible_steps_without_jobs(&desk.steps, &desk.jobs);
	let head = desk.live.then(|| {
		let line = if shown_steps.is_empty() && desk.jobs.is_empty() {
			format!("{} is working on it.", model.teacher)
		} else {
			format!("{} is working on your request.", model.teacher)
		};
		h_flex()
			.w_full()
			.pl(px(12.))
			.items_center()
			.gap(px(8.))
			.child(BrailleSpinner::new("study:desk-braille", tokens.text.one).size(px(12.)))
			.child(div().flex_1().min_w_0().child(Words::new(line, Role::Ui, tokens.text.two).named(PAGE, "desk-head").wraps()))
	});

	let last_step = shown_steps.len().checked_sub(1);
	let steps: Vec<AnyElement> = shown_steps
		.iter()
		.enumerate()
		.map(|(at, text)| {
			let active = desk.live && Some(at) == last_step;
			let mark: AnyElement = if active {
				BrailleSpinner::new(ElementId::Name(format!("study:step-braille-{at}").into()), tokens.text.one).size(px(14.)).into_any_element()
			} else {
				PixelIcon::new(PixelGlyph::Check).color(tokens.text.three).into_any_element()
			};
			let mut row = h_flex()
				.w_full()
				.px(px(12.))
				.items_center()
				.gap(px(10.))
				.child(div().size(px(20.)).flex_none().flex().items_center().justify_center().child(mark))
				.child(div().flex_1().min_w_0().child(Words::new((*text).clone(), Role::Ui, if active { tokens.text.one } else { tokens.text.three }).named(PAGE, &format!("desk-step-{at}")).wraps()));
			if active {
				row = row.py(px(6.)).rounded(tokens.radius.row).bg(tokens.surface.well);
			} else {
				row = row.py(px(2.));
			}
			row.into_any_element()
		})
		.collect();

	let bg_jobs_el = (!desk.jobs.is_empty()).then(|| {
		let stopping = &model.ask.read(cx).stopping_jobs;
		let rows: Vec<AnyElement> = desk
			.jobs
			.iter()
			.enumerate()
			.map(|(at, job)| {
				let is_stopping = stopping.contains(&job.id);
				let ask = model.ask.clone();
				let id = job.id.clone();
				background_job_row(
					PAGE,
					at,
					job,
					is_stopping,
					move |_, cx| ask.update(cx, |p, cx| p.stop_background_job(id.clone(), cx)),
					cx,
				)
			})
			.collect();
		v_flex().id(reg("study:bg-jobs")).w_full().gap(px(6.)).children(rows).test_support()
	});

	let approvals: Vec<AnyElement> = desk
		.approvals
		.iter()
		.enumerate()
		.map(|(at, card)| approval_card_for(PAGE, &model.ask, card, at, window, cx))
		.collect();

	let inner = v_flex()
		.id(reg("study:desk"))
		.w_full()
		.gap(px(10.))
		.children(head)
		.when(!steps.is_empty(), |col| col.child(v_flex().w_full().gap(px(4.)).children(steps)))
		.children(bg_jobs_el)
		.when(!approvals.is_empty(), |col| col.child(v_flex().w_full().gap(px(12.)).children(approvals)))
		.test_support();
	glide("study:desk", inner, window, cx)
}
