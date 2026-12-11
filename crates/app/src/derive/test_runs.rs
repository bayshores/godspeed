//! A coding problem's test runs as the learner reads them, in the terminal and in the window: the
//! words come from `TestRun`, the end of what a run printed from here. Pure.

use gpui_kit::SharedString;
use gs_core::session::problem_testing::{RUN_BEGAN, TestEnd, TestRun};
use gs_services::turns::test_watch::TestShown;

/// A coding problem's test in the words the window shows, worked out once as the record is read:
/// the test's command and file, a run going or how the latest ended (`said`), and the last lines of
/// one that did not pass (`printed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TestWords {
	pub(crate) command: SharedString,
	pub(crate) file: SharedString,
	pub(crate) said: Option<SharedString>,
	pub(crate) printed: Option<SharedString>,
}

impl TestWords {
	pub(crate) fn of(shown: &TestShown) -> TestWords {
		let (said, printed) = run_shown(shown);
		TestWords { command: shown.test.command.clone().into(), file: shown.test.file.clone().into(), said: said.map(Into::into), printed: printed.map(Into::into) }
	}
}

/// The last lines `run` printed, "..." first when lines before them are left out. None when it
/// printed nothing.
pub(crate) fn printed_end(run: &TestRun) -> Option<String> {
	match run.shown() {
		(_, "") => None,
		(true, printed) => Some(format!("...\n{printed}")),
		(false, printed) => Some(printed.to_owned()),
	}
}

/// What the window says of the test's runs: a run going, else how the latest ended, with the last
/// lines of one that did not pass.
fn run_shown(shown: &TestShown) -> (Option<String>, Option<String>) {
	if shown.running {
		return (Some(RUN_BEGAN.to_owned()), None);
	}
	let Some(run) = &shown.latest else { return (None, None) };
	(Some(run.ended_words()), Some(run).filter(|run| run.end != TestEnd::Passed).and_then(printed_end))
}

#[cfg(test)]
mod tests {
	use gs_core::session::problem_testing::ProblemTest;

	use super::*;

	fn shown(running: bool, latest: Option<TestRun>) -> TestShown {
		TestShown { test: ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() }, running, latest }
	}

	fn run(end: TestEnd, output: &str) -> TestRun {
		TestRun { end, ms: 1480, output: output.to_owned() }
	}

	#[test]
	fn the_window_says_a_run_goes_or_how_the_latest_ended_with_a_failures_last_lines() {
		assert_eq!(run_shown(&shown(false, None)), (None, None), "never run");
		assert_eq!(run_shown(&shown(true, Some(run(TestEnd::Failed, "boom\n")))), (Some("Running the test.".to_owned()), None), "a run going takes the latest's place");
		assert_eq!(run_shown(&shown(false, Some(run(TestEnd::Passed, "OK\n")))), (Some("Test passed (1.4 s).".to_owned()), None), "a pass is said in words alone");
		let failed = run_shown(&shown(false, Some(run(TestEnd::Failed, "Traceback\n  AssertionError: got None\n\n"))));
		assert_eq!(failed, (Some("Test failed (1.4 s).".to_owned()), Some("Traceback\n  AssertionError: got None".to_owned())));
		let stopped = run_shown(&shown(false, Some(TestRun { end: TestEnd::TimedOut, ms: 60_004, output: "still going\n".to_owned() })));
		assert_eq!(stopped, (Some("Test stopped after 60 s.".to_owned()), Some("still going".to_owned())));
		assert_eq!(run_shown(&shown(false, Some(run(TestEnd::Failed, "")))), (Some("Test failed (1.4 s).".to_owned()), None), "nothing printed, nothing shown");
	}

	#[test]
	fn a_long_print_shows_its_end_after_dots() {
		let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
		let end = printed_end(&run(TestEnd::Failed, &long)).unwrap();
		assert!(end.starts_with("...\nline 11\n") && end.ends_with("\nline 40"), "{end}");
		assert_eq!(printed_end(&run(TestEnd::Passed, "OK\n")).as_deref(), Some("OK"));
	}
}
