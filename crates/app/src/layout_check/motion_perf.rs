//! Headless motion cost on a long chat (`lesson_fixture::long_chat_record`, 246 blocks, or a copy
//! of a saved chat file named by `GS_MOTION_PERF_CHAT`): a reply streamed in while the chat follows
//! its end, a check arriving under it, the sidebar closed and opened, and the window going to the
//! space's page and on to another space. The window is stepped as a 120 Hz screen steps it, and
//! each frame records its time and how far the chat's view moved in it. Every move must come to
//! rest and leave the window asking for no frames. Frame times always print; they are checked only
//! with `GS_MOTION_PERF_MS` set, since they depend on the build (run it optimized to judge them)
//! and on what else the Mac runs.

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, SPACE, choice_question, long_chat_record, long_reply};
use super::scroll_perf::frame_flags;
use super::{HEIGHT, frames_asked_at_rest, open_in, settle, views};
use crate::pages::lesson::{Asking, LessonPage, Waits};
use crate::pages::{Place, SpacePage};
use crate::records::lesson::{LessonRecord, project_chat};

const WIDE: f32 = 1500.;
/// One frame of a 120 Hz screen.
const FRAME: Duration = Duration::from_micros(8_333);
/// What a 120 Hz screen allows one frame, in ms.
const FRAME_BUDGET_MS: f64 = 8.333;
/// The teacher's words arrive this many letters at a time, every `ARRIVAL_STEPS` frames: about 290
/// letters a second, a quick reply.
const LETTERS_PER_ARRIVAL: usize = 12;
const ARRIVAL_STEPS: usize = 5;
/// Steps with no frame wanted before a move counts as ended: 2.5 s, past the longest hold a part
/// waits on a timer before it moves again (a done plan step's 2 s), as the layout gate waits.
const QUIET_STEPS: usize = 300;
/// Steps a move may take before it counts as never ending: 10 s.
const MOST_STEPS: usize = 1200;
const GS_MOTION_PERF_MS: &str = "GS_MOTION_PERF_MS";
const GS_MOTION_PERF_CHAT: &str = "GS_MOTION_PERF_CHAT";

/// One measured move.
struct Run {
	name: &'static str,
	/// Each frame's time, in ms.
	frames: Vec<f64>,
	/// The largest move of the chat's view in one frame, in points, for a move that keeps the chat
	/// shown at one width. A wider or narrower chat rewraps its words, which changes how far its
	/// view sits from the top without anything moving on screen.
	most_scroll: Option<f32>,
}

impl Run {
	fn new(name: &'static str) -> Self {
		Self { name, frames: Vec::new(), most_scroll: None }
	}

	/// A move that keeps the chat shown at one width, whose scrolling is measured.
	fn in_the_chat(name: &'static str) -> Self {
		Self { most_scroll: Some(0.), ..Self::new(name) }
	}

	/// One step of a 120 Hz screen: `input` comes (words, a key, a change of page), the clock moves
	/// a frame on, timers due run, and the frame's callbacks run. gpui's test mode draws a changed
	/// window as each of these ends, so the step's whole time is its frame's time. The step is a
	/// frame when it brought input or the window asked for it; a part that redraws on a timer alone
	/// (the caret's blink) asks for no frame and is not counted. Gives whether it was a frame.
	fn frame(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, input: Option<&dyn Fn(&mut HeadlessAppContext)>) -> bool {
		let before = view_top(cx, page);
		let started = Instant::now();
		if let Some(input) = input {
			input(cx);
		}
		cx.background_executor.advance_clock(FRAME);
		cx.run_until_parked();
		let (_, asked) = cx.update(|cx| frame_flags(window, cx));
		cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
		let took = started.elapsed().as_secs_f64() * 1000.;
		let drawn = input.is_some() || asked > 0;
		if drawn {
			self.frames.push(took);
		}
		if let Some(most) = &mut self.most_scroll {
			*most = most.max((view_top(cx, page) - before).abs());
		}
		drawn
	}

	fn steps(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, count: usize) {
		for _ in 0..count {
			self.frame(cx, window, page, None);
		}
	}

	/// `input` comes, then steps until `QUIET_STEPS` steps in a row ask for no frame.
	fn until_rest(&mut self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, input: &dyn Fn(&mut HeadlessAppContext)) {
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

	/// The `share` (0 to 1) quantile of the frame times.
	fn quantile(&self, share: f64) -> f64 {
		let mut sorted = self.frames.clone();
		sorted.sort_by(f64::total_cmp);
		let at = ((sorted.len() as f64 * share).ceil() as usize).saturating_sub(1).min(sorted.len().saturating_sub(1));
		sorted.get(at).copied().unwrap_or(0.)
	}

	fn over_budget(&self) -> usize {
		self.frames.iter().filter(|ms| **ms > FRAME_BUDGET_MS).count()
	}
}

/// How far the chat's view is scrolled from its top, in points.
fn view_top(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>) -> f32 {
	cx.update(|cx| -f32::from(page.read(cx).column.offset().y))
}

/// The long chat: the fixture, or the saved chat file `GS_MOTION_PERF_CHAT` names (a copy, never
/// the learner's own file), shown as the fixture's chat.
fn long_chat() -> LessonRecord {
	let Some(path) = std::env::var_os(GS_MOTION_PERF_CHAT) else {
		return long_chat_record();
	};
	let text = std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{GS_MOTION_PERF_CHAT}: {why}"));
	let raw = gs_json::parse(&text).unwrap_or_else(|why| panic!("{GS_MOTION_PERF_CHAT} is not JSON: {why:?}"));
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
		run.frame(&mut cx, window, &page, Some(&|cx: &mut HeadlessAppContext| cx.update(|cx| page.update(cx, |page, cx| page.push_fixture_text(shown, cx)))));
		run.steps(&mut cx, window, &page, ARRIVAL_STEPS - 1);
	}
	run.until_rest(&mut cx, window, &page, &|cx| cx.update(|cx| page.update(cx, |page, cx| page.finish_fixture_text(cx))));
	runs.push(run);

	// 2. A check arrives under the reply.
	let mut run = Run::in_the_chat("Check arrives");
	run.until_rest(&mut cx, window, &page, &|cx| cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(choice_question()))), cx))));
	runs.push(run);

	// 3. The sidebar closes, then opens.
	let mut run = Run::new("Sidebar closes, opens");
	for _ in 0..2 {
		run.until_rest(&mut cx, window, &page, &|cx| cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap());
	}
	runs.push(run);

	// 4. The window goes to the space's page, then on to another space.
	let mut run = Run::new("Page, then space");
	for space in [SPACE, "spc_span"] {
		run.until_rest(&mut cx, window, &page, &|cx| cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.into(), page: SpacePage::Progress }, cx))));
	}
	runs.push(run);

	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the window asked for frames at rest after every move ended");

	eprintln!("\n=== Headless motion perf ({WIDE:.0}x{HEIGHT:.0}, a chat of {blocks} blocks, 120 Hz steps) ===");
	eprintln!("{:<22} | {:>6} | {:>7} | {:>7} | {:>7} | {:>9} | {:>11}", "Move", "frames", "p50 ms", "p95 ms", "max ms", "over 8.3", "most scroll");
	eprintln!("{}", "-".repeat(86));
	for run in &runs {
		eprintln!(
			"{:<22} | {:>6} | {:>7.2} | {:>7.2} | {:>7.2} | {:>9} | {:>11}",
			run.name,
			run.frames.len(),
			run.quantile(0.5),
			run.quantile(0.95),
			run.quantile(1.),
			run.over_budget(),
			run.most_scroll.map_or_else(|| "-".to_owned(), |most| format!("{most:.1} pt"))
		);
	}
	eprintln!();

	if std::env::var_os(GS_MOTION_PERF_MS).is_some() {
		for run in &runs {
			let p95 = run.quantile(0.95);
			assert!(p95 <= FRAME_BUDGET_MS, "{}: a 95th percentile frame took {p95:.2} ms, over the {FRAME_BUDGET_MS} ms a 120 Hz frame has", run.name);
		}
	}
}

