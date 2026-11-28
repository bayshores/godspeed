//! `godspeed-app --trial <root> --self-test`: the app as it starts, with its window opened hidden
//! (no Dock icon and no menu bar on the Mac). Home reads the open sample's spaces through the
//! services, the lesson page lays out its text, each look draws a frame after a switch, and the
//! lesson's first plugin and its demo each open in a hidden browser window. One line on stderr
//! says how each check went, and the exit code is 0 when all passed, else 1.

mod browser;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyWindowHandle, App, Entity, Window};

use crate::frame::Frame;
use crate::look::{ActiveLook as _, LookKind};
use crate::pages::Place;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::trial::samples::SampleKind;

/// How long the checks may take, from the window's opening.
const RUN_LIMIT: Duration = Duration::from_secs(30);

const SPACES: &str = "Home reads the open sample's spaces";
const LESSON: &str = "the hidden window lays out the lesson text";
const LOOKS: &str = "each look draws a frame after a switch";
const SAMPLES: &str = "the Sample switch reads each sample's own folder";

/// The checks without a result yet, and whether one has failed.
struct Run {
	waiting: Vec<&'static str>,
	failed: bool,
}

/// Ends the run once every check answered, or with a failure for each still waiting after RUN_LIMIT.
pub(crate) fn watch(window: AnyWindowHandle, frame: &Entity<Frame>, cx: &mut App) {
	let started = Instant::now();
	let run = Rc::new(RefCell::new(Run { waiting: vec![SPACES, LESSON, LOOKS, SAMPLES, browser::PLUGIN, browser::DEMO], failed: false }));
	// The lesson's text is laid out when the page is drawn, which a hidden window does only when
	// this run draws it, so the lesson opens with no change of page in motion.
	frame.update(cx, |frame, _| frame.open_at(Place::Lesson));
	let (feed, teacher, bar) = {
		let frame = frame.read(cx);
		(frame.feed().clone(), frame.lesson().read(cx).teacher().clone(), frame.bar().cloned())
	};
	cx.observe(&feed, {
		let run = run.clone();
		move |feed, cx| match &feed.read(cx).data().spaces {
			Read::Waiting { .. } => {}
			Read::Ready(spaces) => report(&run, SPACES, Ok(format!("{} read", spaces.len()))),
			Read::Failed(why) => report(&run, SPACES, Err(why.clone())),
		}
	})
	.detach();
	// A short text is parsed while the window first draws, before this watch starts, so the
	// lesson is checked now as well as on each change.
	let lesson = {
		let run = run.clone();
		move |teacher: Entity<TeacherText>, cx: &mut App| match teacher.read(cx).readout(cx) {
			None => {}
			Some(Ok(formulas)) => report(&run, LESSON, Ok(format!("{formulas} formulas, 0 errors"))),
			Some(Err(why)) => report(&run, LESSON, Err(why)),
		}
	};
	lesson(teacher.clone(), cx);
	cx.observe(&teacher, lesson).detach();
	let drawn = window.update(cx, |_, window, cx| looks(frame, window, cx));
	report(&run, LOOKS, drawn.map_err(|why| format!("the window is gone: {why}")).and_then(|drawn| drawn));
	samples(frame.clone(), run.clone(), cx);
	match bar {
		Some(bar) => browser::check(bar, run.clone(), started, cx),
		None => {
			for check in [browser::PLUGIN, browser::DEMO] {
				report(&run, check, Err("the frame has no lesson bar".to_owned()));
			}
		}
	}
	cx.spawn(async move |cx| {
		cx.background_executor().timer(RUN_LIMIT).await;
		let waiting = run.borrow().waiting.clone();
		for check in waiting {
			report(&run, check, Err(format!("no answer within {} s", RUN_LIMIT.as_secs())));
		}
	})
	.detach();
}

/// Switches to Tool, then Command, then back to Quiet, drawing the window's frame after each. A hidden window gets
/// no frames from the screen, so the frame is drawn here. Passes when each frame was drawn with
/// its look on and the Kit's theme in that look's page colour.
fn looks(frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> Result<String, String> {
	let mut drawn = Vec::new();
	for kind in [LookKind::Tool, LookKind::Command, LookKind::Quiet] {
		frame.update(cx, |frame, cx| frame.switch_look(kind, window, cx));
		let began = Instant::now();
		window.draw(cx).clear(cx);
		let took = began.elapsed();
		let look = cx.look();
		if look.kind != kind || cx.theme().background != look.tokens.surface.page {
			return Err(format!("after the switch to {} the frame was drawn in {}", kind.name(), look.kind.name()));
		}
		drawn.push(format!("{} in {:.1} ms", kind.name(), took.as_secs_f64() * 1000.));
	}
	Ok(drawn.join(", "))
}

/// Once the first sample is read, opens New learner, No deadlines and Your data in turn and
/// passes when each one's read lands with what its folder holds: no space in New learner and no
/// deadline in No deadlines. The browser checks keep the first lesson bar, which opens nothing
/// before these reads have landed.
fn samples(frame: Entity<Frame>, run: Rc<RefCell<Run>>, cx: &mut App) {
	cx.spawn(async move |cx| {
		let read = |frame: &Entity<Frame>, cx: &mut App| {
			let data = frame.read(cx).feed().read(cx).data();
			match (&data.spaces, &data.deadlines) {
				(Read::Failed(why), _) | (_, Read::Failed(why)) => Some(Err(why.clone())),
				(Read::Ready(spaces), Read::Ready(deadlines)) => Some(Ok((spaces.len(), deadlines.open.len()))),
				_ => None,
			}
		};
		let mut found = Vec::new();
		let mut outcome = browser::until(cx, "first read", |cx| read(&frame, cx)).await.and_then(|first| first);
		for kind in [SampleKind::NewLearner, SampleKind::NoDeadlines, SampleKind::YourData] {
			if outcome.is_err() {
				break;
			}
			cx.update(|cx| frame.update(cx, |frame, cx| frame.open_sample(kind, cx)));
			outcome = browser::until(cx, kind.name(), |cx| read(&frame, cx)).await.and_then(|read| read);
			if let Ok((spaces, deadlines)) = outcome {
				let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
				found.push(format!("{}: {}, {}", kind.name(), count(spaces, "space"), count(deadlines, "deadline")));
				let held = match kind {
					SampleKind::NewLearner => spaces == 0,
					SampleKind::NoDeadlines => deadlines == 0,
					SampleKind::YourData => true,
				};
				if !held {
					outcome = Err(format!("{} holds what its folder should not", kind.name()));
				}
			}
		}
		report(&run, SAMPLES, outcome.map(|_| found.join("; ")).map_err(|why| format!("{why} (read {})", found.join("; "))));
	})
	.detach();
}

/// Writes a check's line once, and exits when no check is waiting. AppKit's quit always exits
/// with 0, so the code is set here.
fn report(run: &Rc<RefCell<Run>>, check: &'static str, outcome: Result<String, String>) {
	let mut run = run.borrow_mut();
	let Some(at) = run.waiting.iter().position(|waiting| *waiting == check) else { return };
	run.waiting.remove(at);
	match outcome {
		Ok(found) => eprintln!("self-test: pass: {check} ({found})"),
		Err(why) => {
			run.failed = true;
			eprintln!("self-test: FAIL: {check}: {why}");
		}
	}
	if run.waiting.is_empty() {
		std::process::exit(i32::from(run.failed))
	}
}

/// Ends a run whose window could not be made.
pub(crate) fn fail(why: &str) -> ! {
	eprintln!("self-test: FAIL: the hidden window opens: {why}");
	std::process::exit(1)
}
