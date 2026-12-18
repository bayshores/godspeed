//! The lesson's states for the layout check, each built on `LessonPage`'s real data types using
//! fixed snapshots from `lesson_fixture`: first turn, start again, arrival, picked, wait, writing,
//! verdicts, typed math band, approval card, continue, end and turn failure.

use std::time::Duration;

use gpui_kit::component::input::TextareaState;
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
use crate::pages::lesson_turns::Failed;

pub(super) const LESSON_ARMS: usize = 16;

pub(super) const LESSON_STATES: [LessonShows; LESSON_ARMS] = [
	LessonShows::First,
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
		LessonShows::StartAgain => (1, prep!(StartAgain), false),
		LessonShows::Arrival => (2, prep!(Arrival), false),
		LessonShows::Picked => (3, prep!(Picked), false),
		LessonShows::Wait => (4, prep!(Wait), true),
		LessonShows::Writing => (5, prep!(Writing), true),
		LessonShows::Right => (6, prep!(Right), false),
		LessonShows::Wrong => (7, prep!(Wrong), false),
		LessonShows::DidntKnow => (8, prep!(DidntKnow), false),
		LessonShows::TypedBand => (9, prep!(TypedBand), false),
		LessonShows::Allow => (10, prep!(Allow), true),
		LessonShows::TypedWrong => (11, prep!(TypedWrong), false),
		LessonShows::Continue => (12, prep!(Continue), false),
		LessonShows::End => (13, prep!(End), false),
		LessonShows::Error => (14, prep!(Error), false),
		LessonShows::ContinueTyped => (15, prep!(ContinueTyped), false),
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
	/// The last step written: "That was the last topic."
	End,
	/// A failed turn showing its error line and "Try again" key.
	Error,
}

impl LessonShows {
	pub(super) fn picture(self) -> &'static str {
		match self {
			LessonShows::First => "c-lesson-first",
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
			// As a teacher with every tool switched on.
			page.ideas = gs_core::contracts::ideas::IdeaPick::ALL.to_vec();
			page.following = false;
			page.column.scroll_to_top_of_item(1);
		});
	});
	page
}

/// Types `words` into the lesson's box, as the learner would.
pub(super) fn type_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, words: &str) {
	let input = cx.update(|cx| page.read(cx).writing.read(cx).input().clone());
	type_into(cx, window, &input, words);
}

pub(super) fn type_into(cx: &mut HeadlessAppContext, window: AnyWindowHandle, input: &Entity<TextareaState>, words: &str) {
	cx.update_window(window, |_, window, cx| {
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
			page.submit_answer(cx);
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
			// Long enough for the view's glide down to the reply to end, short of its last letters.
			play_for(cx, window, QUIET);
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
					page.set_fixture_waits(Waits::Nothing(Some(NextKey::Go("Continue".into()))), cx);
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
					page.at_end = true;
					page.set_fixture_waits(Waits::Nothing(None), cx);
				});
			});
			play_for(cx, window, QUIET);
		}
		LessonShows::Error => {
			cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_failure(Some(Failed::line("Couldn't reach your teacher.")), cx)));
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
	// Stop comes as the turn starts: its room opens, then it fades in.
	play_for(cx, window, QUIET);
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
	let answer_box = cx.update(|cx| page.read(cx).written_input.clone());
	type_into(cx, window, &answer_box, "\\frac{1}{3}");
	if matches!(shows, LessonShows::TypedBand) {
		play_for(cx, window, QUIET);
		let band = cx.update_window(window, |_, window, _| window.try_find("math-band").is_some()).unwrap();
		assert!(band, "the typed answer is not drawn as math above its box");
		return;
	}
	cx.update(|cx| page.update(cx, |page, cx| page.submit_answer(cx)));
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
