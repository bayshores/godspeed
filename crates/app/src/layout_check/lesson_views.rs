//! The lesson's states for the layout check, each built on `LessonPage`'s real data types using
//! fixed snapshots from `lesson_fixture`: first turn, start again, arrival, picked, wait, writing,
//! verdicts, typed math band, approval card, continue, end and turn failure.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString};
use gs_core::session::turn_cause::TurnCause;

use super::lesson_fixture::{self, CHAT_ID, REPLY_STREAM, SPACE, choice_right};
use super::screens::{Prepare, Screen};
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{LessonPage, Waits, Work};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::BoxAction;

pub(super) const LESSON_ARMS: usize = 17;

pub(super) const LESSON_STATES: [LessonShows; LESSON_ARMS] = [
	LessonShows::First,
	LessonShows::Start,
	LessonShows::StartAgain,
	LessonShows::Arrival,
	LessonShows::Picked,
	LessonShows::Wait,
	LessonShows::Writing,
	LessonShows::Right,
	LessonShows::Wrong,
	LessonShows::DidntKnow,
	LessonShows::TypedBand,
	LessonShows::Allow,
	LessonShows::TypedWrong,
	LessonShows::Continue,
	LessonShows::ContinueTyped,
	LessonShows::End,
	LessonShows::Error,
];

pub(super) fn lesson_screen(state: LessonShows) -> (usize, Screen) {
	macro_rules! prep {
		($variant:ident) => {
			|cx, w, f| prepare(LessonShows::$variant, cx, w, f)
		};
	}
	let (arm, prep, animating): (usize, Prepare, bool) = match state {
		LessonShows::First => (0, prep!(First), true),
		LessonShows::Start => (1, prep!(Start), false),
		LessonShows::StartAgain => (2, prep!(StartAgain), false),
		LessonShows::Arrival => (3, prep!(Arrival), false),
		LessonShows::Picked => (4, prep!(Picked), false),
		LessonShows::Wait => (5, prep!(Wait), true),
		LessonShows::Writing => (6, prep!(Writing), true),
		LessonShows::Right => (7, prep!(Right), false),
		LessonShows::Wrong => (8, prep!(Wrong), false),
		LessonShows::DidntKnow => (9, prep!(DidntKnow), false),
		LessonShows::TypedBand => (10, prep!(TypedBand), false),
		LessonShows::Allow => (11, prep!(Allow), true),
		LessonShows::TypedWrong => (12, prep!(TypedWrong), false),
		LessonShows::Continue => (13, prep!(Continue), false),
		LessonShows::End => (14, prep!(End), false),
		LessonShows::Error => (15, prep!(Error), false),
		LessonShows::ContinueTyped => (16, prep!(ContinueTyped), false),
	};
	(arm, Screen::lesson(state.picture(), Place::SavedLesson(CHAT_ID.into()), prep, animating))
}

pub(super) fn lesson_screens() -> Vec<Screen> {
	LESSON_STATES.into_iter().map(|state| lesson_screen(state).1).collect()
}

#[derive(Clone, Copy, Debug)]
pub(super) enum LessonShows {
	/// First turn waiting for the teacher's first step.
	First,
	/// Never-started lesson with no messages yet: "Start" without "Try asking".
	Start,
	/// First reply stopped before the first step landed: "Start again".
	StartAgain,
	/// Loaded lesson with its first choice question waiting.
	Arrival,
	/// A choice picked, and how sure.
	Picked,
	/// A wrong answer sent: the wait, with its steps and the page being read.
	Wait,
	/// The reply being written.
	Writing,
	Right,
	Wrong,
	DidntKnow,
	/// The typed question with math typed in the box, drawn in its band.
	TypedBand,
	/// The typed answer sent and an approval card waiting.
	Allow,
	/// The typed answer found wrong.
	TypedWrong,
	/// Both questions answered: "Continue".
	Continue,
	/// "Continue" with words typed in the box, so the ask key is the bright one.
	ContinueTyped,
	/// The last step written: "Done for today".
	End,
	/// A failed turn showing its error line and "Try again" key.
	Error,
}

impl LessonShows {
	pub(super) fn picture(self) -> &'static str {
		match self {
			LessonShows::First => "c-lesson-first",
			LessonShows::Start => "c-lesson-start",
			LessonShows::StartAgain => "c-lesson-start-again",
			LessonShows::Arrival => "c-lesson-arrival",
			LessonShows::Picked => "c-lesson-picked",
			LessonShows::Wait => "c-lesson-wait",
			LessonShows::Writing => "c-lesson-writing",
			LessonShows::Right => "c-lesson-right",
			LessonShows::Wrong => "c-lesson-wrong",
			LessonShows::DidntKnow => "c-lesson-didnt-know",
			LessonShows::TypedBand => "c-lesson-typed-band",
			LessonShows::Allow => "c-lesson-allow",
			LessonShows::TypedWrong => "c-lesson-typed-wrong",
			LessonShows::Continue => "c-lesson-continue",
			LessonShows::ContinueTyped => "c-lesson-continue-typed",
			LessonShows::End => "c-lesson-end",
			LessonShows::Error => "c-lesson-error",
		}
	}
}

/// Moves the test's clock on by `ms` in short steps so glides and sliding fills settle cleanly.
pub(super) fn play_for(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	for step in 1..=ms.div_ceil(20) {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		if step % 5 == 0 {
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
	}
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
}

pub(super) const QUIET: u64 = 700;

pub(super) fn load_arrival(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<LessonPage> {
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(lesson_fixture::arrival_record(), false, cx);
			page.following = false;
			page.column.scroll_to_top_of_item(1);
		});
	});
	page
}

/// Types `words` into the lesson's box, as the learner would.
pub(super) fn type_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, words: &str) {
	cx.update_window(window, |_, window, cx| {
		let input = page.read(cx).writing.read(cx).input().clone();
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input(words, cx);
	})
	.unwrap();
	play_for(cx, window, 100);
}

fn answer(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, at: usize) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.pick(at, cx);
			page.rate(4, cx);
			page.press(BoxAction::Submit, cx);
		});
	});
}

/// Drives the opened lesson to `shows` and lets its moves settle.
pub(super) fn prepare(shows: LessonShows, cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let page = load_arrival(cx, frame);
	let right = choice_right();
	let wrong = (right + 2) % 4;
	match shows {
		LessonShows::First => prepare_first(cx, window, &page),
		LessonShows::Start => {
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
			play_for(cx, window, QUIET);
		}
		LessonShows::StartAgain => {
			cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::empty_record(), false, cx)));
			play_for(cx, window, QUIET);
		}
		LessonShows::Arrival => play_for(cx, window, QUIET),
		LessonShows::Picked => {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.pick(right, cx);
					page.rate(3, cx);
				});
			});
			play_for(cx, window, QUIET);
		}
		LessonShows::Wait => prepare_wait(cx, window, &page, wrong),
		LessonShows::Writing => {
			answer(cx, &page, wrong);
			cx.update(|cx| page.update(cx, |page, cx| page.push_fixture_text(REPLY_STREAM, cx)));
			play_for(cx, window, 300);
		}
		LessonShows::Right => {
			answer(cx, &page, right);
			cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Right, Some(1), cx)));
			play_for(cx, window, QUIET);
		}
		LessonShows::Wrong => {
			answer(cx, &page, wrong);
			cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
			play_for(cx, window, QUIET);
		}
		LessonShows::DidntKnow => {
			cx.update(|cx| page.update(cx, LessonPage::dont_know));
			cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::DidntKnow, None, cx)));
			play_for(cx, window, QUIET);
		}
		LessonShows::TypedBand | LessonShows::Allow | LessonShows::TypedWrong => prepare_typed(shows, cx, window, &page),
		LessonShows::Continue | LessonShows::ContinueTyped => {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.apply_record(lesson_fixture::after_choice_record(), false, cx);
					page.set_fixture_waits(Waits::Nothing(Some(NextKey::Continue { stop_of: Some("c1".into()), words: "Continue".into(), line: Some("Base rates is next.".into()) })), cx);
				});
			});
			if matches!(shows, LessonShows::ContinueTyped) {
				type_in(cx, window, &page, "Why does the base rate matter?");
			}
			play_for(cx, window, QUIET);
		}
		LessonShows::End => {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.apply_record(lesson_fixture::after_choice_record(), false, cx);
					page.done = 4;
					page.current = None;
					page.set_fixture_waits(Waits::Nothing(Some(NextKey::DoneForToday)), cx);
				});
			});
			play_for(cx, window, QUIET);
		}
		LessonShows::Error => {
			cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_failure(Some(SharedString::from("Couldn't reach your teacher.")), cx)));
			play_for(cx, window, QUIET);
		}
	}
	let _ = SPACE;
}

fn prepare_first(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(lesson_fixture::empty_record(), true, cx);
			let work = Work { turn_live: true, cause: TurnCause::First, number: Some(1), opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), Vec::new(), cx);
		});
	});
	play_for(cx, window, 300);
}

fn prepare_wait(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, wrong: usize) {
	answer(cx, page, wrong);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: Some(lesson_fixture::figure_data()), jobs: Vec::new() };
			page.set_fixture_work(Some(work), vec![SharedString::from("Read Week 6 slides.pdf, p. 12")], cx);
		});
	});
	play_for(cx, window, QUIET);
}

fn prepare_typed(shows: LessonShows, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) {
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::after_choice_record(), false, cx)));
	type_in(cx, window, page, "\\frac{1}{3}");
	if matches!(shows, LessonShows::TypedBand) {
		play_for(cx, window, QUIET);
		return;
	}
	cx.update(|cx| page.update(cx, |page, cx| page.press(BoxAction::Submit, cx)));
	if matches!(shows, LessonShows::Allow) {
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::approval_item()], reading: None, jobs: Vec::new() };
				page.set_fixture_work(Some(work), vec![SharedString::from("Checked your fraction")], cx);
			});
		});
	} else {
		cx.update(|cx| page.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, None, cx)));
	}
	play_for(cx, window, QUIET);
}
