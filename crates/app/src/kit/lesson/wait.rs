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
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pencil::{BrailleSpinner, PencilLine, WorkStripes, stepped_list};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::{ctl, reg};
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

/// Drops any step text that already appears in a visible running background helper row ("Say it once").
pub(crate) fn visible_steps_without_jobs<'a>(steps: &'a [SharedString], jobs: &[BackgroundJob]) -> Vec<&'a SharedString> {
	if jobs.is_empty() {
		return steps.iter().collect();
	}
	steps.iter().filter(|step| !jobs.iter().any(|job| job.line == **step)).collect()
}

/// One crisp tonal row for a running background helper job, shared by Lesson and Study desks.
pub(crate) fn background_job_row(
	page: &'static str,
	at: usize,
	job: &BackgroundJob,
	is_stopping: bool,
	on_stop: impl Fn(&mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let stop_key = Key::new(ctl(page, &format!("stop-job-{}", job.id)), KeyKind::OnRaised)
		.h(px(30.))
		.px(px(12.))
		.disabled(is_stopping)
		.child(Words::new("Stop", Role::Key, tokens.text.one).named(page, &format!("stop-job-{}", job.id)))
		.on_click(move |_, window, cx| on_stop(window, cx));
	h_flex()
		.w_full()
		.px(px(12.))
		.py(px(8.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.well)
		.items_center()
		.gap(px(10.))
		.child(div().w(px(20.)).h(px(20.)).flex_none().flex().items_center().justify_center().child(BrailleSpinner::new(ElementId::Name(format!("{page}:job-braille-{}", job.id).into()), tokens.text.one).size(px(14.))))
		.child(div().flex_1().min_w_0().child(Words::new(job.line.clone(), Role::Ui, tokens.text.one).named(page, &format!("bg-job-{at}")).wraps()))
		.child(stop_key)
		.into_any_element()
}

/// The wait for `work`, with `steps` listed unless Activity lists them. Folded to nothing once the
/// teacher is done. `show_reading` is false while an open problem stands in `Left` or `Pinned`.
pub(crate) fn wait_block(page: &Entity<LessonPage>, work: Option<&Work>, steps: &[SharedString], teacher: &str, show: WaitShow, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = work.filter(|w| w.turn_live || !w.approvals.is_empty()).map(|work| {
		let moves = cx.look().moves.lesson;
		let risen = work.opened.at(moves.wait, Duration::ZERO, Travel::Place, window, cx);
		let faded = work.opened.at(moves.wait, Duration::ZERO, Travel::Tone, window, cx);
		let gone = work.writing.map_or(0., |began| began.at(moves.sentence, Duration::ZERO, Travel::Tone, window, cx));
		let shown_steps = visible_steps_without_jobs(steps, &work.jobs);
		let stripes = (work.turn_live && gone < 1.).then(|| WorkStripes::new("lesson:wait-stripes").height(px(4.)));
		let sentence = (work.turn_live && gone < 1.).then(|| {
			let tokens = &cx.look().tokens;
			h_flex()
				.w_full()
				.items_center()
				.gap(px(8.))
				.opacity(1. - gone)
				.child(BrailleSpinner::new("lesson:wait-braille", tokens.text.one).size(px(12.)))
				.child(div().flex_1().min_w_0().child(sentence(&wait_sentence(teacher, work.cause, !shown_steps.is_empty()), cx)))
		});
		let steps_el = (work.turn_live && show.steps_here && !shown_steps.is_empty()).then(|| step_rows(&shown_steps, work.opened, window, cx));
		let pencil_el = (work.turn_live && work.writing.is_some()).then(|| PencilLine::full("lesson:pencil-line"));
		let reading = work.reading.as_ref().filter(|_| work.turn_live && show.steps_here && show.show_reading).map(|figure| reading_row(figure, work.opened, window, cx));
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
			.children(cards)
			.test_support()
	});
	glide("lesson:wait", div().w_full().children(content), window, cx)
}

/// Crisp rows for background helpers running for this lesson, pinned at the foot of the reading sheet.
pub(crate) fn background_job_rows(page: &Entity<LessonPage>, jobs: &[BackgroundJob], opened: Moment, window: &mut Window, cx: &App) -> AnyElement {
	let stopping = &page.read(cx).stopping_jobs;
	let rows: Vec<AnyElement> = jobs
		.iter()
		.enumerate()
		.map(|(at, job)| {
			let is_stopping = stopping.contains(&job.id);
			let stop_page = page.clone();
			let id = job.id.clone();
			background_job_row(
				"lesson",
				at,
				job,
				is_stopping,
				move |_, cx| stop_page.update(cx, |p, cx| p.stop_background_job(id.clone(), cx)),
				cx,
			)
		})
		.collect();
	v_flex().id(reg("lesson:bg-jobs")).w_full().gap(px(6.)).children(stepped_list(Some(opened), rows, window, cx)).test_support().into_any_element()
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
/// the active step lies on a quiet tonal well tile with the compact `20×20px` `PencilLine::mark`.
fn step_rows(steps: &[&SharedString], opened: Moment, window: &mut Window, cx: &App) -> AnyElement {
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
			let words = Words::new((*step).clone(), Role::Ui, if current { tokens.text.one } else { tokens.text.three }).named("lesson", &format!("step-{at}")).wraps();
			let mut row = h_flex().w_full().px(px(12.)).items_center().gap(px(10.)).child(mark).child(div().flex_1().min_w_0().child(words));
			if current {
				row = row.py(px(6.)).rounded(tokens.radius.row).bg(tokens.surface.well);
			} else {
				row = row.py(px(2.));
			}
			row.into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(4.)).children(stepped_list(Some(opened), items, window, cx)).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn visible_steps_deduplicates_lines_already_shown_as_running_jobs() {
		let steps = vec![SharedString::from("Reading syllabus.pdf"), SharedString::from("Looking closely at page 29 of HW5.pdf")];
		let jobs = vec![BackgroundJob { id: "j1".into(), line: "Looking closely at page 29 of HW5.pdf".into() }];
		let kept = visible_steps_without_jobs(&steps, &jobs);
		assert_eq!(kept, vec![&SharedString::from("Reading syllabus.pdf")]);
	}
}
