//! `godspeed-app --measure`: the app opened hidden as for the self-test, on its data folder,
//! walking by itself through what a learner does, for whoever reads its memory
//! from outside at each line it prints. It says when its first frame was drawn, waits 20 s, plays
//! the recorded lesson ten times with one answer sent from "Your turn", opens the first space's
//! Progress for 5 s, goes Home, says it is idle, says 10 s later how quiet it stayed, and stays
//! open until it is killed. Each line goes to stdout at once with the milliseconds since the
//! program started. The walk saves nothing in the data folder: only the services' start writes
//! there, as on every start.
//!
//! A hidden window gets no frames from the screen, since AppKit runs a window's display link only
//! while the window is visible. So while it walks, the run draws the window itself, about 60 times a
//! second, as the self-test draws its timed frame. Once idle it draws only a frame the window asks
//! for, as the screen's clock would: when a change marked it to be drawn, or when a move asked for
//! another frame since the last look. gpui runs what a move asks for on the next frame only inside
//! the screen's clock, so in a hidden window those requests are kept and never run; each line says
//! how many wait.

use std::cell::Cell;
use std::io::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, AsyncApp, Entity, SharedString};

use super::browser::until;
use crate::frame::Frame;
use crate::pages::lesson::{LessonPage, Question, Waits};
use crate::pages::lesson_state::BoxAction;
use crate::pages::{Place, SpacePage};
use crate::trial::recorded::CHOICE;

/// The run draws, or once idle looks at the window, this long after the last time: the display's
/// usual rate.
const FRAME: Duration = Duration::from_micros(16_667);
const FRESH: Duration = Duration::from_secs(20);
const LESSONS: usize = 10;
/// How long Home shows after a lesson, and at the end, before the line is written.
const ON_HOME: Duration = Duration::from_secs(1);
const ON_PROGRESS: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_secs(10);
/// A scripted turn plays in a few seconds; one that has not ended by this stops the walk.
const TURN: Duration = Duration::from_secs(60);
/// Typed in Home's box before "Study". The scripted teacher plays its one recorded lesson whatever is
/// typed.
const TOPIC: &str = "Bayes' rule";

/// What the drawing has done, which the lines report.
#[derive(Default)]
struct Drawing {
	frames: Cell<u64>,
	/// Set once the walk is over: from then on only a frame the window asks for is drawn.
	idle: Cell<bool>,
	/// The looks at the window while idle, and the time they took between them.
	looks: Cell<u32>,
	looking: Cell<Duration>,
}

struct Walk {
	window: AnyWindowHandle,
	frame: Entity<Frame>,
	started: Instant,
	drawing: Rc<Drawing>,
}

/// Starts the run in the window `window` holding `frame`, which drew its first frame as it opened,
/// just before this; `started` is when the program began.
pub(crate) fn run(window: AnyWindowHandle, frame: &Entity<Frame>, started: Instant, cx: &mut App) {
	say(&format!("first frame {} ms", started.elapsed().as_millis()));
	let walk = Walk { window, frame: frame.clone(), started, drawing: Rc::default() };
	draw_on(window, walk.drawing.clone(), cx);
	cx.spawn(async move |cx| {
		if let Err(why) = steps(&walk, cx).await {
			cx.update(|cx| walk.mark(&format!("stopped: {why},"), cx));
			walk.drawing.idle.set(true);
		}
	})
	.detach();
}

/// The walk, each step's line written as it ends.
async fn steps(walk: &Walk, cx: &mut AsyncApp) -> Result<(), String> {
	cx.background_executor().timer(FRESH).await;
	cx.update(|cx| walk.mark("fresh", cx));
	let (home, lesson) = cx.update(|cx| {
		let frame = walk.frame.read(cx);
		(frame.home().clone(), frame.lesson().clone())
	});
	for number in 1..=LESSONS {
		cx.update(|cx| walk.window.update(cx, |_, window, cx| home.update(cx, |home, cx| home.type_and_study(TOPIC, window, cx)))).map_err(|why| format!("the window is gone: {why}"))?;
		until(cx, "end of the lesson's first turn", TURN, |cx| asks(&lesson, Question::Choice, cx).then_some(())).await?;
		// The keys of "Your turn": a choice, then "Submit answer".
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				page.pick(CHOICE.right, cx);
				page.press(BoxAction::Submit, cx);
			});
		});
		until(cx, "end of the reply to the answer", TURN, |cx| asks(&lesson, Question::Typed, cx).then_some(())).await?;
		go(walk, Place::Home, ON_HOME, cx).await;
		cx.update(|cx| walk.mark(&format!("lesson {number} done"), cx));
	}
	cx.update(|cx| walk.mark("lessons done", cx));
	let space = cx.update(|cx| first_space(&walk.frame, cx)).ok_or("there is no open space")?;
	go(walk, Place::Space { id: space, page: SpacePage::Progress }, ON_PROGRESS, cx).await;
	go(walk, Place::Home, ON_HOME, cx).await;
	cx.update(|cx| walk.mark("idle", cx));
	let drawn = walk.drawing.frames.get();
	walk.drawing.idle.set(true);
	cx.background_executor().timer(QUIET).await;
	cx.update(|cx| walk.quiet(drawn, cx));
	Ok(())
}

/// Goes to `place` as its key does, and stays there for `stay`.
async fn go(walk: &Walk, place: Place, stay: Duration, cx: &mut AsyncApp) {
	cx.update(|cx| walk.frame.update(cx, |frame, cx| frame.go(place, cx)));
	cx.background_executor().timer(stay).await;
}

/// The teacher's turn is over and "Your turn" asks the `question`, not yet answered.
fn asks(lesson: &Entity<LessonPage>, question: Question, cx: &App) -> bool {
	let page = lesson.read(cx);
	!page.busy() && matches!(&page.waits, Waits::Asking(asking) if asking.question == question && asking.sent.is_none())
}

fn first_space(frame: &Entity<Frame>, cx: &App) -> Option<SharedString> {
	let spaces = frame.read(cx).feed().read(cx).data().spaces.ready()?;
	spaces.iter().find(|space| !space.closed).map(|space| space.id.clone())
}

/// Draws `window` a `FRAME` after each time for as long as it is open, every time while the walk
/// runs and once it is idle only when the window asks for a frame.
fn draw_on(window: AnyWindowHandle, drawing: Rc<Drawing>, cx: &mut App) {
	cx.spawn(async move |cx| {
		// The requests waiting at the last look; a request made since is one more frame asked for.
		let mut seen = None;
		loop {
			cx.background_executor().timer(FRAME).await;
			let wanted = !drawing.idle.get() || cx.update(|cx| asked(window, &drawing, &mut seen, cx));
			if !wanted {
				continue;
			}
			let drew = cx.update(|cx| {
				window.update(cx, |_, window, cx| {
					window.refresh();
					window.draw(cx).clear(cx);
				})
			});
			// An error means the window has closed, and nothing is left to draw.
			if drew.is_err() {
				break;
			}
			drawing.frames.set(drawing.frames.get() + 1);
		}
	})
	.detach();
}

/// Whether the window asks for a frame: a change marked it to be drawn, or a move asked for one
/// since the last look. A window that cannot be read asks for nothing.
fn asked(window: AnyWindowHandle, drawing: &Drawing, seen: &mut Option<u64>, cx: &App) -> bool {
	let began = Instant::now();
	let state = frame_state(window, cx);
	drawing.looks.set(drawing.looks.get() + 1);
	drawing.looking.set(drawing.looking.get() + began.elapsed());
	let Some((dirty, waiting)) = state else { return false };
	let more = seen.is_some_and(|seen| waiting > seen);
	*seen = Some(waiting);
	dirty || more
}

/// Whether `window` is marked to be drawn and how many next-frame requests wait in it, from gpui's
/// own report of its state.
fn frame_state(window: AnyWindowHandle, cx: &App) -> Option<(bool, u64)> {
	let id = window.window_id().as_u64();
	let state = cx.debug_state();
	let shown = state["windows"].as_array()?.iter().find(|each| each["id"].as_u64() == Some(id))?;
	Some((shown["frame"]["dirty"].as_bool()?, shown["frame"]["next_frame_callbacks"].as_u64()?))
}

impl Walk {
	fn ms(&self) -> u128 {
		self.started.elapsed().as_millis()
	}

	fn waiting(&self, cx: &App) -> String {
		frame_state(self.window, cx).map_or_else(|| "an unknown number of".to_owned(), |(_, waiting)| waiting.to_string())
	}

	/// The line for `what`, with the time since the start, the frames drawn and the requests waiting.
	fn mark(&self, what: &str, cx: &App) {
		say(&format!("{what} at {} ms, {} frames drawn, {} next-frame requests waiting", self.ms(), self.drawing.frames.get(), self.waiting(cx)));
	}

	/// The line `QUIET` after idle, when `drawn` frames had been drawn: the frames drawn since, and
	/// what looking at the window cost.
	fn quiet(&self, drawn: u64, cx: &App) {
		let (looks, looking) = (self.drawing.looks.get(), self.drawing.looking.get());
		let each = looking.checked_div(looks).unwrap_or_default().as_micros();
		let since = self.drawing.frames.get() - drawn;
		say(&format!("quiet at {} ms, {since} frames drawn in the {} s since idle, {looks} looks at the window at {each} µs each, {} next-frame requests waiting", self.ms(), QUIET.as_secs(), self.waiting(cx)));
	}
}

/// Writes `line` on stdout at once.
#[expect(clippy::disallowed_methods, reason = "the measure run's lines are its output, read on stdout; this program is not the desktop shell, whose protocol stdout is")]
fn say(line: &str) {
	let mut out = std::io::stdout().lock();
	if let Err(err) = writeln!(out, "measure: {line}").and_then(|()| out.flush()) {
		eprintln!("[measure] a line could not be written: {err}");
	}
}
