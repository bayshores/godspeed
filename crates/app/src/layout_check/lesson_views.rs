//! The lesson's states for the layout check, each reached by playing the scripted teacher as a
//! learner would get there: an answer picked and sent, the wait at its steps, the reply being
//! written, each verdict, the request to search, the typed math answer and what comes after it.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext};

use super::screens::{Prepare, Screen};
use crate::frame::Frame;
use crate::pages::Place;
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_state::BoxAction;
use crate::trial::recorded::CHOICE;
use crate::trial::teacher::{self, Event, Turn};

/// The space the lesson frames are opened from.
pub(super) const SPACE: &str = "spc_prob";
pub(super) const LESSON_ARMS: usize = 14;

pub(super) const LESSON_STATES: [LessonShows; LESSON_ARMS] = [
	LessonShows::First, LessonShows::StartAgain, LessonShows::Arrival, LessonShows::Picked, LessonShows::Wait,
	LessonShows::Writing, LessonShows::Right, LessonShows::Wrong, LessonShows::DidntKnow, LessonShows::TypedBand,
	LessonShows::Allow, LessonShows::TypedWrong, LessonShows::Continue, LessonShows::End,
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
	};
	(arm, Screen::lesson(state.picture(), Place::Lesson(Some(SPACE.into())), prep, animating))
}

pub(super) fn lesson_screens() -> Vec<Screen> {
	LESSON_STATES.into_iter().map(|state| lesson_screen(state).1).collect()
}

#[derive(Clone, Copy, Debug)]
pub(super) enum LessonShows {
	/// A topic typed on Home: the teacher getting the first step ready.
	First,
	/// First reply stopped before the first step landed: "Start again".
	StartAgain,
	/// The recorded lesson as every key opens it, its first question waiting.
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
	/// The typed answer sent and the request to search waiting.
	Allow,
	/// The typed answer found wrong.
	TypedWrong,
	/// Both questions answered: "Continue".
	Continue,
	/// The last step written: "Done for today".
	End,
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
			LessonShows::End => "c-lesson-end",
		}
	}
}

/// Moves the test's clock on by `ms` in short steps, so each event of the script runs at its
/// time and the next one waits from there. A frame is drawn every 100 ms, since a height glide
/// starts only once a frame has laid its content out, and twice at the end, since a sliding fill
/// is measured on one frame and drawn on the next.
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

/// When the script sends the first event `is` in `turn`, in milliseconds from its start.
pub(super) fn when(turn: Turn, is: fn(&Event) -> bool) -> u64 {
	let at = teacher::turn(turn).into_iter().find(|(_, event)| is(event)).map(|(at, _)| at);
	at.and_then(|at| u64::try_from(at.as_millis()).ok()).expect("the script sends the event")
}

pub(super) fn is_end(event: &Event) -> bool {
	matches!(event, Event::End)
}

fn is_next(event: &Event) -> bool {
	matches!(event, Event::Next)
}

/// Long enough for a move started by the last event to end, and short of the next event.
pub(super) const QUIET: u64 = 700;

fn lesson(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<LessonPage> {
	cx.update(|cx| frame.read(cx).lesson().clone())
}

/// Types `words` into the lesson's box, as the learner would: the box takes the keys, and the
/// words come as typed.
pub(super) fn type_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, words: &str) {
	cx.update_window(window, |_, window, cx| {
		let input = page.read(cx).writing.read(cx).input().clone();
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input(words, cx);
	})
	.unwrap();
	play_for(cx, window, 100);
}

/// Picks `at`, rates it, and sends it.
fn answer(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, at: usize) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.pick(at, cx);
			page.rate(4, cx);
			page.press(BoxAction::Submit, cx);
		});
	});
}

/// Drives the opened lesson to `shows`, and lets its moves end.
pub(super) fn prepare(shows: LessonShows, cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let page = lesson(cx, frame);
	let wrong = (CHOICE.right + 2) % CHOICE.choices.len();
	let first = Turn::Answer { second: false, right: false };
	let reads = when(first, |event| matches!(event, Event::Step { reads: true, .. }));
	let verdict = when(first, is_end) + QUIET;
	match shows {
		LessonShows::First => {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.study_topic(Some(SPACE.into()), cx)));
			// Before the first step: the sentence alone.
			play_for(cx, window, when(Turn::First, |event| matches!(event, Event::Step { .. })) - 100);
		}
		LessonShows::StartAgain => {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.study_topic(Some(SPACE.into()), cx)));
			play_for(cx, window, 300);
			cx.update(|cx| page.update(cx, LessonPage::stop));
			play_for(cx, window, QUIET);
		}
		LessonShows::Arrival => play_for(cx, window, 1000),
		LessonShows::Picked => {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.pick(CHOICE.right, cx);
					page.rate(3, cx);
				});
			});
			play_for(cx, window, 1000);
		}
		LessonShows::Wait | LessonShows::Writing | LessonShows::Wrong => {
			answer(cx, &page, wrong);
			let begin = when(first, |event| matches!(event, Event::Begin));
			let at = match shows {
				LessonShows::Wait => reads + QUIET,
				LessonShows::Writing => begin + (verdict - QUIET - begin) / 2,
				_ => verdict,
			};
			play_for(cx, window, at);
		}
		LessonShows::Right => {
			answer(cx, &page, CHOICE.right);
			play_for(cx, window, when(Turn::Answer { second: false, right: true }, is_end) + QUIET);
		}
		LessonShows::DidntKnow => {
			cx.update(|cx| page.update(cx, LessonPage::dont_know));
			play_for(cx, window, verdict);
		}
		LessonShows::TypedBand => {
			to_typed(cx, window, &page);
			type_in(cx, window, &page, "\\frac{1}{3}");
			play_for(cx, window, QUIET);
		}
		LessonShows::Allow | LessonShows::TypedWrong | LessonShows::Continue | LessonShows::End => {
			to_typed(cx, window, &page);
			type_in(cx, window, &page, "\\frac{1}{3}");
			cx.update(|cx| page.update(cx, |page, cx| page.press(BoxAction::Submit, cx)));
			let second = Turn::Answer { second: true, right: false };
			let allow = when(second, |event| matches!(event, Event::Allow));
			play_for(cx, window, allow + QUIET);
			if matches!(shows, LessonShows::Allow) {
				return;
			}
			// After the answer the rest of the turn plays from the press.
			cx.update(|cx| page.update(cx, |page, cx| page.answer_allow(true, cx)));
			let rest = |event: fn(&Event) -> bool| when(second, event) - allow + QUIET;
			if matches!(shows, LessonShows::TypedWrong) {
				play_for(cx, window, rest(is_end));
				return;
			}
			play_for(cx, window, rest(is_next));
			if matches!(shows, LessonShows::End) {
				cx.update(|cx| page.update(cx, LessonPage::press_next));
				play_for(cx, window, when(Turn::Next, is_end) + QUIET);
			}
		}
	}
}

/// The first answer, right, played until the typed question waits.
fn to_typed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) {
	answer(cx, page, CHOICE.right);
	play_for(cx, window, when(Turn::Answer { second: false, right: true }, is_next) + QUIET);
}
