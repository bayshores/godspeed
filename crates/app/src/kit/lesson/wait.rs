//! The wait, at the end of the reading column while the teacher works: `WorkStripes` top edge,
//! a turning spinner beside the shimmering sentence (`1000ms` sweep), the teacher's steps rising
//! in with compact `PencilLine::mark` on the active step, `PencilLine::full` at the foot of
//! streaming replies or initial waits, `.lh-paper` desk slip with `900ms` `.lh-read-mark`, and any
//! approval cards with Deny and Allow.

use std::time::Duration;

use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::approvals::approval_card;
use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pencil::{PencilLine, WorkStripes};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::rise_in::{rise_from, rise_list, stagger};
use crate::kit::{ctl, reg};
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::fill::sliding;
use crate::motion::glide::glide_open;
use crate::motion::held;
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonPage, Work};
use crate::records::lesson::BackgroundJob;

/// One sweep of the light across the sentence (`1000ms`, matching `globals.css:1566`).
pub(crate) const SWEEP: Duration = Duration::from_millis(1000);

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
	let stop_key = Key::new(ctl(page, &format!("stop-job-{}", job.id)), KeyKind::Tile)
		.h(tokens.size.key)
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
		.child(div().w(px(20.)).h(px(20.)).flex_none().flex().items_center().justify_center().child(Spinner::new().color(tokens.text.one).with_size(px(14.))))
		.child(div().flex_1().min_w_0().child(Words::new(job.line.clone(), Role::Ui, tokens.text.one).named(page, &format!("bg-job-{at}")).wraps()))
		.child(stop_key)
		.into_any_element()
}

/// The wait for `work`, with `steps` listed unless a job row lists them. Folded to nothing once the
/// teacher is done. `show_reading` is false while an open problem stands in `Left` or `Pinned`.
pub(crate) fn wait_block(page: &Entity<LessonPage>, work: Option<&Work>, steps: &[SharedString], teacher: &str, show_reading: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	// Folding, it keeps what it last showed.
	let work = work.filter(|work| work.is_waited_for());
	let open = work.is_some();
	let held_work = held("lesson:wait", work.map(|work| (work.clone(), steps.to_vec())), window, cx);
	let content = held_work.as_ref().map(|(work, steps)| {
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
				.child(Spinner::new().color(tokens.text.one).with_size(px(12.)))
				.child(div().flex_1().min_w_0().child(sentence(&wait_sentence(teacher, work.cause, !shown_steps.is_empty()), cx)))
		});
		let steps_el = (work.turn_live && !shown_steps.is_empty()).then(|| step_rows(&shown_steps, work.opened, window, cx));
		let pencil_el = (work.turn_live && work.writing.is_some()).then(|| PencilLine::full("lesson:pencil-line"));
		let reading = work.reading.as_ref().filter(|_| work.turn_live && show_reading).map(|figure| reading_row(figure, work.opened, window, cx));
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
	glide_open("lesson:wait", open, div().w_full().children(content), window, cx)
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
	v_flex().id(reg("lesson:bg-jobs")).w_full().gap(px(6.)).children(rise_list(Some(opened), rows, window, cx)).test_support().into_any_element()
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

/// The desk steps, rising in 30 ms apart as the desk opens and each later one as it comes; done
/// ones carry a crisp check, and the active step lies on a quiet tonal well, which slides to each
/// new step, with the compact `20×20px` `PencilLine::mark`.
fn step_rows(steps: &[&SharedString], opened: Moment, window: &mut Window, cx: &mut App) -> AnyElement {
	let (ink, faint, well, row_radius) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.three, tokens.surface.well, tokens.radius.row)
	};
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
					.child(PixelIcon::new(PixelGlyph::Check).color(faint))
					.into_any_element()
			};
			let words = Words::new((*step).clone(), Role::Ui, if current { ink } else { faint }).named("lesson", &format!("step-{at}")).wraps();
			let row = h_flex().w_full().px(px(12.)).py(px(if current { 6. } else { 2. })).items_center().gap(px(10.)).child(mark).child(div().flex_1().min_w_0().child(words));
			// Steps only ever join at the end, so a step's place names it.
			let came = Moment::first_drawn(ElementId::Name(format!("lesson:step-came-{at}").into()), window, cx);
			let slot = opened.after(stagger(at));
			rise_from(row, if came > slot { came } else { slot }, window, cx).into_any_element()
		})
		.collect();
	sliding("lesson:steps-lit", v_flex().w_full().gap(px(4.)).children(items), newest, well, row_radius, window, cx)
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
