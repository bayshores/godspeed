//! The wait, at the end of the reading column while the teacher works: `WorkStripes` top edge,
//! `BrailleSpinner` beside the shimmering sentence (`1000ms` sweep), staggered `stepped_list`
//! teacher steps with compact `PencilLine::mark` on the active step, `PencilLine::full` at the
//! foot of streaming replies or initial waits, `.lh-paper` desk slip with `900ms` `.lh-read-mark`,
//! and any approval cards with Deny and Allow.

use std::time::Duration;

use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::approvals::approval_card;
use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::keys;
use crate::kit::pencil::{BrailleSpinner, PencilLine, WorkStripes, stepped_list};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonPage, Work};
use crate::records::lesson::BackgroundJob;

/// One sweep of the light across the sentence (`1000ms`, matching `globals.css:1566`).
pub(crate) const SWEEP: Duration = Duration::from_millis(1000);

/// Controls which parts of the wait block appear inline vs in Activity / open problem pane.
#[derive(Clone, Copy)]
pub(crate) struct WaitShow {
	pub(crate) steps_here: bool,
	pub(crate) show_reading: bool,
}

/// The wait for `work`, with `steps` listed unless Activity lists them. Folded to nothing once the
/// teacher is done. `show_reading` is false while an open problem stands in `Left` or `Pinned`.
pub(crate) fn wait_block(page: &Entity<LessonPage>, work: Option<&Work>, steps: &[SharedString], teacher: &str, show: WaitShow, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = work.map(|work| {
		let moves = cx.look().moves.lesson;
		let risen = work.opened.at(moves.wait, Duration::ZERO, Travel::Place, window, cx);
		let faded = work.opened.at(moves.wait, Duration::ZERO, Travel::Tone, window, cx);
		let gone = work.writing.map_or(0., |began| began.at(moves.sentence, Duration::ZERO, Travel::Tone, window, cx));
		let stripes = (work.turn_live && gone < 1.).then(|| WorkStripes::new("lesson:wait-stripes").height(px(4.)));
		let sentence = (work.turn_live && gone < 1.).then(|| {
			let tokens = &cx.look().tokens;
			h_flex()
				.w_full()
				.items_center()
				.gap(px(8.))
				.opacity(1. - gone)
				.child(BrailleSpinner::new("lesson:wait-braille", tokens.text.one).size(px(12.)))
				.child(div().flex_1().min_w_0().child(sentence(&wait_sentence(teacher, work.cause, !steps.is_empty()), cx)))
		});
		let steps_el = (work.turn_live && show.steps_here && !steps.is_empty()).then(|| step_rows(steps, work.opened, window, cx));
		let pencil_el = (work.turn_live && work.writing.is_some()).then(|| PencilLine::full("lesson:pencil-line"));
		let reading = work.reading.as_ref().filter(|_| work.turn_live && show.steps_here && show.show_reading).map(|figure| reading_row(figure, work.opened, window, cx));
		let bg_jobs_el = (!work.turn_live && !work.jobs.is_empty()).then(|| background_job_rows(page, &work.jobs, cx));
		let cards: Vec<AnyElement> = work.approvals.iter().enumerate().map(|(at, item)| approval_card(page, item, at, window, cx)).collect();
		v_flex()
			.id(reg("lesson:wait"))
			.w_full()
			.gap(px(12.))
			.pt(moves.rise * (1. - risen))
			.opacity(faded)
			.children(stripes)
			.children(sentence)
			.children(steps_el)
			.children(pencil_el)
			.children(reading)
			.children(bg_jobs_el)
			.children(cards)
			.test_support()
	});
	glide("lesson:wait", div().w_full().children(content), window, cx)
}

/// Calm inline rows for background helpers running while no main teacher turn is active.
fn background_job_rows(page: &Entity<LessonPage>, jobs: &[BackgroundJob], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let stopping = &page.read(cx).stopping_jobs;
	let rows: Vec<AnyElement> = jobs
		.iter()
		.enumerate()
		.map(|(at, job)| {
			let is_stopping = stopping.contains(&job.id);
			let stop_key = {
				let mut key = keys::quiet("lesson", &format!("stop-job-{}", job.id), "Stop", cx).small();
				if is_stopping {
					key = key.opacity(0.45);
				} else {
					let page = page.clone();
					let id = job.id.clone();
					key = key.on_click(move |_, _, cx| page.update(cx, |p, cx| p.stop_background_job(id.clone(), cx)));
				}
				key
			};
			h_flex()
				.w_full()
				.items_center()
				.gap(px(8.))
				.child(BrailleSpinner::new(ElementId::Name(format!("lesson:job-braille-{}", job.id).into()), tokens.text.two).size(px(12.)))
				.child(div().flex_1().min_w_0().child(Words::new(job.line.clone(), Role::Ui, tokens.text.two).italic().named("lesson", &format!("bg-job-{at}")).wraps()))
				.child(stop_key)
				.into_any_element()
		})
		.collect();
	v_flex().id(reg("lesson:bg-jobs")).w_full().gap(px(6.)).children(rows).test_support().into_any_element()
}

/// The wait's sentence, with the light sweeping across it every `1000ms` unless motion is reduced.
fn sentence(words: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let line = Words::new(words.to_owned(), Role::Talk, tokens.text.two).italic().named("lesson", "wait-sentence").wraps();
	if cx.reduce_motion() {
		return line.into_any_element();
	}
	in_role(Role::Talk, tokens.text.two, cx)
		.id(ElementId::Name("txt:lesson:wait-sentence".into()))
		.w_full()
		.child(ShimmerText::new(words.to_owned()).duration(SWEEP).highlight_color(tokens.text.one))
		.test_support()
		.into_any_element()
}

/// The desk steps: stepped in `30ms` apart via `stepped_list`; done ones carry a crisp check, and
/// the active step carries the compact `20×20px` `PencilLine::mark`.
fn step_rows(steps: &[SharedString], opened: Moment, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let newest = steps.len().checked_sub(1);
	let items: Vec<AnyElement> = steps
		.iter()
		.enumerate()
		.map(|(at, step)| {
			let current = Some(at) == newest;
			let mark: AnyElement = if current {
				PencilLine::mark(ElementId::Name(format!("lesson:step-pencil-{at}").into())).into_any_element()
			} else {
				div()
					.w(px(20.))
					.h(px(20.))
					.flex_none()
					.flex()
					.items_center()
					.justify_center()
					.child(PixelIcon::new(PixelGlyph::Check).color(tokens.text.three))
					.into_any_element()
			};
			let words = Words::new(step.clone(), Role::Ui, if current { tokens.text.one } else { tokens.text.three }).named("lesson", &format!("step-{at}")).wraps();
			h_flex().w_full().items_center().gap(px(8.)).child(mark).child(div().flex_1().min_w_0().child(words)).into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(6.)).children(stepped_list(Some(opened), items, window, cx)).into_any_element()
}
