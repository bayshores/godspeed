//! Headless motion cost on a long chat (`lesson_fixture::long_chat_record`, or a copy of a saved
//! chat file named by `GS_MOTION_PERF_CHAT`): a reply streamed in while the chat follows its end, a
//! check arriving under it, the sidebar closed and opened, and the window going to the space's page
//! and on to another space. The window is stepped as a 120 Hz screen steps it, and each frame
//! records its time and how far the chat's view moved in it. Every move must come to rest and leave
//! the window asking for no frames, and the view following the chat's end must glide, never jump
//! or turn back up, and wait for the letters shown rather than run ahead to the words laid out.
//! Frame times always print; they are held to a 120 Hz frame only with `GS_PERF_MS` set.

use std::time::Instant;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, Entity, HeadlessAppContext, Window, px, size};
use gs_base::clock;
use gs_core::messages::chat_record::upgrade_chat_to_v2;

use super::lesson_fixture::{CHAT_ID, SPACE, choice_question, long_chat_record, long_reply};
use super::perf::{GS_PERF_MS, quantile};
use crate::headless::frame_flags;
use super::{FRAME, HEIGHT, WIDE, frames_asked_at_rest, open_in, settle, views};
use crate::pages::lesson::{Asking, LessonPage, Waits};
use crate::pages::{Place, SpacePage};
use crate::records::lesson::{LessonRecord, project_chat};

/// The teacher's words arrive this many letters at a time, every `ARRIVAL_STEPS` frames: about 290
/// letters a second, a quick reply.
const LETTERS_PER_ARRIVAL: usize = 12;
const ARRIVAL_STEPS: usize = 5;
/// Steps with no frame asked before a move counts as ended: 2.5 s. A part may wait on a timer
/// between its frames (a done plan step holds its light 2 s before it fades), and a shorter quiet
/// would end a move inside such a wait.
const QUIET_STEPS: usize = 300;
/// Steps a move may take before it counts as never ending: 10 s.
const MOST_STEPS: usize = 1200;
const GS_MOTION_PERF_CHAT: &str = "GS_MOTION_PERF_CHAT";
/// How much the chat's view may move in one frame more or less than in the frame before, in
/// points. A glide speeds up and slows down a little each frame (under 2 points for a check card
/// 232 points tall); a jump goes from standing still to the whole move at once.
const MOST_STEP_CHANGE: f32 = 3.;
/// How far above the chat's end the view must be as the quick reply ends, in points: the letters
/// trail its words by several lines then (about 90 points here), where a view that followed the
/// words laid out stood within a few points of the end.
const LETTERS_TRAIL: f32 = 40.;

/// What comes in a step: words, a key, a change of page.
type Input<'a> = &'a dyn Fn(&mut Window, &mut App);

/// One measured move.
struct Run {
	name: &'static str,
	/// Each frame's time, in ms.
	frames: Vec<f64>,
	/// How the chat's view moved, for a move that keeps the chat shown at one width. A wider or
	/// narrower chat rewraps its words, which changes how far its view sits from the top without
	/// anything moving on screen.
	scroll: Option<Scroll>,
}

/// How the chat's view moved, in points: in the last frame, the most in one frame, the most back up
/// in one frame, and the most a frame's move differed from the move of the frame before.
#[derive(Default)]
struct Scroll {
	last: f32,
	most: f32,
	most_up: f32,
	most_change: f32,
}

impl Run {
	fn new(name: &'static str) -> Self {
		Self { name, frames: Vec::new(), scroll: None }
	}

	/// A move that keeps the chat shown at one width, whose scrolling is measured.
	fn in_the_chat(name: &'static str) -> Self {
		Self { scroll: Some(Scroll::default()), ..Self::new(name) }
	}

	/// One step of a 120 Hz screen. The clock moves a frame on and the timers due run. Then, in one
	/// update as the screen's frame is, `input` comes and the frame's callbacks run, and gpui's test
	/// mode draws the window once as the update ends: that update's time is the frame's. The step
	/// is a frame when it brought input or the window asked for it; a draw a timer alone makes (the
	/// caret's blink) is not counted. Gives whether it was a frame.
	fn frame(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, input: Option<Input>) -> bool {
		let before = view_top(cx, page);
		cx.background_executor.advance_clock(FRAME);
		cx.run_until_parked();
		let (_, asked) = cx.update(|cx| frame_flags(window, cx));
		let started = Instant::now();
		cx.update_window(window, |_, window, cx| {
			if let Some(input) = input {
				input(window, cx);
			}
			window.simulate_next_frame(cx);
		})
		.unwrap();
		let took = started.elapsed().as_secs_f64() * 1000.;
		let drawn = input.is_some() || asked > 0;
		if drawn {
			self.frames.push(took);
		}
		if let Some(scroll) = &mut self.scroll {
			let moved = view_top(cx, page) - before;
			scroll.most = scroll.most.max(moved.abs());
			scroll.most_up = scroll.most_up.max(-moved);
			scroll.most_change = scroll.most_change.max((moved - scroll.last).abs());
			scroll.last = moved;
		}
		drawn
	}

	fn steps(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, count: usize) {
		for _ in 0..count {
			self.frame(cx, window, page, None);
		}
	}

	/// `input` comes, then steps until `QUIET_STEPS` steps in a row ask for no frame.
	fn until_rest(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, input: Input) {
		self.frame(cx, window, page, Some(input));
		let mut quiet = 0;
		for _ in 0..MOST_STEPS {
			quiet = if self.frame(cx, window, page, None) { 0 } else { quiet + 1 };
			if quiet == QUIET_STEPS {
				return;
			}
		}
		panic!("{} was still moving after {MOST_STEPS} frames", self.name);
	}

	fn over(&self, budget: f64) -> usize {
		self.frames.iter().filter(|ms| **ms > budget).count()
	}
}

/// How far the chat's view is scrolled from its top, in points.
fn view_top(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>) -> f32 {
	cx.update(|cx| -f32::from(page.read(cx).column.offset().y))
}

/// The long chat: the fixture, or the saved chat file `GS_MOTION_PERF_CHAT` names (a copy, never
/// the learner's own file), upgraded as the store reads it and shown as the fixture's chat.
fn long_chat() -> LessonRecord {
	let Some(path) = std::env::var_os(GS_MOTION_PERF_CHAT) else {
		return long_chat_record();
	};
	let text = std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{GS_MOTION_PERF_CHAT}: {why}"));
	let mut raw = gs_json::parse(&text).unwrap_or_else(|why| panic!("{GS_MOTION_PERF_CHAT} is not JSON: {why:?}"));
	upgrade_chat_to_v2(&mut raw);
	LessonRecord { id: CHAT_ID.into(), space_id: Some(SPACE.into()), pending: None, ..project_chat(&raw) }
}

#[test]
fn motion_perf_baseline() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let record = long_chat();
	let blocks = record.items.len();
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(&mut cx, window);
	cx.update(|cx| page.update(cx, |page, _| page.following = true));
	settle(&mut cx, window);
	let mut runs = Vec::new();

	// 1. A reply streams in while the chat follows its end, then the turn ends.
	let mut run = Run::in_the_chat("Reply streams in");
	let reply = long_reply();
	let mut end = 0;
	while end < reply.len() {
		end = (end + LETTERS_PER_ARRIVAL).min(reply.len());
		while !reply.is_char_boundary(end) {
			end += 1;
		}
		let shown = &reply[..end];
		run.frame(&mut cx, window, &page, Some(&|_, cx| page.update(cx, |page, cx| page.push_fixture_text(shown, cx))));
		run.steps(&mut cx, window, &page, ARRIVAL_STEPS - 1);
	}
	// The letters shown trail the words laid out by several lines as a quick reply ends, and the
	// view follows the letters: a view at the end would show room no letter has reached.
	let behind = cx.update(|cx| f32::from(page.read(cx).column.max_offset().y)) - view_top(&mut cx, &page);
	assert!(behind >= LETTERS_TRAIL, "as the reply ended the view was {behind:.1} points from the end, ahead of the letters shown");
	run.until_rest(&mut cx, window, &page, &|_, cx| page.update(cx, |page, cx| page.finish_fixture_text(cx)));
	runs.push(run);

	// 2. A check arrives under the reply.
	let mut run = Run::in_the_chat("Check arrives");
	run.until_rest(&mut cx, window, &page, &|_, cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(choice_question()))), cx)));
	runs.push(run);

	// 3. The sidebar closes, then opens.
	let mut run = Run::new("Sidebar closes, opens");
	for _ in 0..2 {
		run.until_rest(&mut cx, window, &page, &|window, cx| window.press("secondary-b", cx));
	}
	runs.push(run);

	// 4. The window goes to the space's page, then on to another space.
	let mut run = Run::new("Page, then space");
	for space in [SPACE, "spc_span"] {
		run.until_rest(&mut cx, window, &page, &|_, cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.into(), page: SpacePage::Progress }, cx)));
	}
	runs.push(run);

	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the window asked for frames at rest after every move ended");

	let check_ms = std::env::var_os(GS_PERF_MS).is_some();
	let timing_note = if check_ms { "full GPU draw" } else { "CPU only; set GS_PERF_MS to include GPU render_scene" };
	let budget = FRAME.as_secs_f64() * 1000.;
	eprintln!("\n=== Headless motion perf ({WIDE:.0}x{HEIGHT:.0}, a chat of {blocks} blocks, 120 Hz steps, {timing_note}) ===");
	eprintln!("{:<22} | {:>6} | {:>7} | {:>7} | {:>7} | {:>8} | {:>11} | {:>11}", "Move", "frames", "p50 ms", "p95 ms", "max ms", "over 8.3", "most scroll", "most change");
	eprintln!("{}", "-".repeat(99));
	for run in &runs {
		eprintln!(
			"{:<22} | {:>6} | {:>7.2} | {:>7.2} | {:>7.2} | {:>8} | {:>11} | {:>11}",
			run.name,
			run.frames.len(),
			quantile(&run.frames, 0.5),
			quantile(&run.frames, 0.95),
			quantile(&run.frames, 1.),
			run.over(budget),
			run.scroll.as_ref().map_or_else(|| "-".to_owned(), |scroll| format!("{:.1} pt", scroll.most)),
			run.scroll.as_ref().map_or_else(|| "-".to_owned(), |scroll| format!("{:.1} pt", scroll.most_change))
		);
	}
	eprintln!();

	for run in &runs {
		if let Some(scroll) = &run.scroll {
			assert!(scroll.most_up <= 0.5, "{}: the chat's view went {:.1} points back up in a frame while it followed", run.name, scroll.most_up);
			assert!(scroll.most_change <= MOST_STEP_CHANGE, "{}: the chat's view jumped, its move in one frame {:.1} points off the frame before's, over the {MOST_STEP_CHANGE} a glide changes by", run.name, scroll.most_change);
		}
	}
	if check_ms {
		for run in &runs {
			let p95 = quantile(&run.frames, 0.95);
			assert!(p95 <= budget, "{}: a 95th percentile frame took {p95:.2} ms, over the {budget:.2} ms a 120 Hz frame has", run.name);
		}
	}
}
