//! `godspeed-app --self-test`: the app as it starts, with its window opened hidden (no Dock icon
//! and no menu bar on the Mac). The spaces screen reads the spaces through the services, the
//! lesson page lays out its text, and the lesson's first plugin and its demo each open in a hidden
//! browser window. One line on stderr says how each check went, and the exit code is 0 when all
//! passed, else 1.

mod browser;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Entity};

use crate::frame::Frame;
use crate::reading::TeacherText;
use crate::spaces_screen::Listing;

/// How long the checks may take, from the window's opening.
const RUN_LIMIT: Duration = Duration::from_secs(30);

const SPACES: &str = "the hidden window lists the spaces";
const LESSON: &str = "the hidden window lays out the lesson text";

/// The checks without a result yet, and whether one has failed.
struct Run {
	waiting: Vec<&'static str>,
	failed: bool,
}

/// Ends the run once every check answered, or with a failure for each still waiting after RUN_LIMIT.
pub(crate) fn watch(frame: &Entity<Frame>, cx: &mut App) {
	let started = Instant::now();
	let run = Rc::new(RefCell::new(Run { waiting: vec![SPACES, LESSON, browser::PLUGIN, browser::DEMO], failed: false }));
	let (spaces, teacher) = {
		let frame = frame.read(cx);
		(frame.spaces().clone(), frame.lesson().read(cx).teacher().clone())
	};
	cx.observe(&spaces, {
		let run = run.clone();
		move |spaces, cx| match spaces.read(cx).listing() {
			Listing::Reading => {}
			Listing::Listed(spaces) => report(&run, SPACES, Ok(format!("{} listed", spaces.len()))),
			Listing::Failed(why) => report(&run, SPACES, Err(why.clone())),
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
	browser::check(frame.read(cx).bar().clone(), run.clone(), started, cx);
	cx.spawn(async move |cx| {
		cx.background_executor().timer(RUN_LIMIT).await;
		let waiting = run.borrow().waiting.clone();
		for check in waiting {
			report(&run, check, Err(format!("no answer within {} s", RUN_LIMIT.as_secs())));
		}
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
