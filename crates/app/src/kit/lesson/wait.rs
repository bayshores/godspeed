//! The wait, at the end of the reading column while the teacher works: the shimmering sentence
//! (`1000ms` sweep), the wait's one live part (suppressed while an inline tool row is actively
//! shimmering so there is strictly one live element), the paper of the file the teacher reads
//! (`reading_row`), and any approval cards with Deny and Allow.

use std::time::Duration;

use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::approvals::approval_card;
use super::figure::reading_row;
use crate::derive::lesson::wait_sentence;
use crate::kit::error_line::field_error;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::rise_in::rise_list;
use crate::kit::{ctl, marks, reg};
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide_open_held;
use crate::motion::moment::Moment;
use crate::pages::lesson::{JobStop, LessonPage, Work};
use crate::records::lesson::BackgroundJob;

/// One sweep of the light across the sentence (`1000ms`, matching `globals.css:1566`).
pub(crate) const SWEEP: Duration = Duration::from_millis(1000);

/// One crisp tonal row for a running background helper job, shared by Lesson and Study desks. A Stop
/// that did not go through says so under the job's line.
pub(crate) fn background_job_row(
	page: &'static str,
	at: usize,
	job: &BackgroundJob,
	stop: Option<JobStop>,
	on_stop: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let failed = (stop == Some(JobStop::Failed)).then(|| "Stop didn't go through. Try again.".into());
	let why = field_error(page, &format!("stop-job-{}", job.id), failed, cx.look().tokens.error_ink(), window, cx);
	let tokens = &cx.look().tokens;
	let stop_key = Key::new(ctl(page, &format!("stop-job-{}", job.id)), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(12.))
		.disabled(stop == Some(JobStop::Asked))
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
		.child(div().w(px(20.)).h(px(20.)).flex_none().flex().items_center().justify_center().child(marks::spinner(tokens.text.one, px(14.))))
		.child(v_flex().flex_1().min_w_0().gap(px(4.)).child(Words::new(job.line.clone(), Role::Ui, tokens.text.one).named(page, &format!("bg-job-{at}")).wraps()).children(why))
		.child(stop_key)
		.into_any_element()
}

/// Filters background jobs that are already represented by a running inline `Block::ToolGroup`
/// during the active turn ("Say it once"). Jobs outliving the turn always remain visible.
pub(crate) fn visible_background_jobs(jobs: &[BackgroundJob], turn_live: bool, running_inline_tools: &std::collections::HashSet<SharedString>) -> Vec<BackgroundJob> {
	if !turn_live || running_inline_tools.is_empty() {
		return jobs.to_vec();
	}
	jobs.iter().filter(|job| !running_inline_tools.contains(&job.kind)).cloned().collect()
}

/// The wait for `work`. Suppresses the shimmering sentence while an inline tool row is actively
/// running so only one shimmering element shows at a time (`wait-one-live-element`). Folded to
/// nothing once nothing inside it needs to show.
pub(crate) fn wait_block(
	page: &Entity<LessonPage>,
	work: Option<&Work>,
	has_steps: bool,
	has_running_tool_group: bool,
	teacher: &str,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	// Only hold the wait box open when at least one child (sentence, reading paper, or approval card) shows.
	let active = work
		.filter(|work| work.is_waited_for())
		.filter(|work| {
			let shows_sentence = work.says_teacher_works(has_running_tool_group) && work.writing.is_none();
			let shows_reading = work.turn_live && work.reading.is_some();
			let shows_approvals = !work.approvals.is_empty();
			shows_sentence || shows_reading || shows_approvals
		})
		.map(|work| (work.clone(), has_steps, has_running_tool_group));
	glide_open_held(
		"lesson:wait",
		active,
		|(work, has_steps, tool_running), window, cx| {
			let work = &work;
			let moves = cx.look().moves.lesson;
			let risen = work.opened.at(moves.wait, Duration::ZERO, Travel::Place, window, cx);
			let faded = work.opened.at(moves.wait, Duration::ZERO, Travel::Tone, window, cx);
			let gone = work.writing.map_or(0., |began| began.at(moves.sentence, Duration::ZERO, Travel::Tone, window, cx));
			let sentence = (work.says_teacher_works(tool_running) && gone < 1.)
				.then(|| div().w_full().opacity(1. - gone).child(sentence(&wait_sentence(teacher, work.cause, has_steps), cx)));
			let reading = work.reading.as_ref().filter(|_| work.turn_live).map(|figure| reading_row(figure, work.opened, window, cx));
			let cards: Vec<AnyElement> = work.approvals.iter().enumerate().map(|(at, item)| approval_card(page, item, at, window, cx)).collect();
			v_flex()
				.id(reg("lesson:wait"))
				.w_full()
				.gap(px(12.))
				.pt(moves.rise * (1. - risen))
				.opacity(faded)
				.children(sentence)
				.children(reading)
				.children(cards)
				.test_support()
				.into_any_element()
		},
		window,
		cx,
	)
}

/// Crisp rows for background helpers running for this lesson, pinned at the foot of the reading sheet.
pub(crate) fn background_job_rows(page: &Entity<LessonPage>, jobs: &[BackgroundJob], opened: Moment, window: &mut Window, cx: &mut App) -> AnyElement {
	let stops = page.read(cx).job_stops.clone();
	let rows: Vec<AnyElement> = jobs
		.iter()
		.enumerate()
		.map(|(at, job)| {
			let stop_page = page.clone();
			let id = job.id.clone();
			background_job_row(
				"lesson",
				at,
				job,
				stops.get(&job.id).copied(),
				move |_, cx| stop_page.update(cx, |p, cx| p.stop_background_job(id.clone(), cx)),
				window,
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
		.role(gpui_kit::Role::Label)
		.aria_value(words.to_owned())
		.w_full()
		.child(ShimmerText::new(words.to_owned()).duration(SWEEP).highlight_color(tokens.text.one))
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn visible_background_jobs_hides_jobs_matching_running_inline_tools_during_live_turn() {
		let jobs = vec![
			BackgroundJob { id: "j1".into(), kind: "pdf".into(), line: "Reading HW5.pdf".into() },
			BackgroundJob { id: "j2".into(), kind: "research".into(), line: "Checking the web".into() },
		];
		let running: std::collections::HashSet<SharedString> = [SharedString::from("pdf")].into_iter().collect();
		let live = visible_background_jobs(&jobs, true, &running);
		assert_eq!(live.len(), 1);
		assert_eq!(live[0].id.as_ref(), "j2");
		let idle = visible_background_jobs(&jobs, false, &running);
		assert_eq!(idle.len(), 2, "jobs outliving the turn stay visible");
	}
}
