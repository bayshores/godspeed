//! The test of a coding problem in a folder chat: the file the learner writes in and the one
//! command that tests it. Both ride the `problem` call's arguments. Also what one run of the
//! command gave, and what the teacher is told of it. Pure.

use gs_json::{Json, json};

use super::schema::string;
use crate::messages::native_messages::{active_problem_of, marker};

/// The marker that tells the teacher a problem's test passed for the first time.
pub(crate) const TEST_PASSED: &str = "test-passed";

/// How much of a run's end the learner and the teacher are shown: its last lines, and of an
/// over-long line its end.
const SHOWN_LINES: usize = 30;
const SHOWN_BYTES: usize = 4000;

/// The longest file of the learner's the teacher is handed with its test's first pass. A longer
/// one it is asked to read.
const HANDED_FILE_BYTES: usize = 8000;

/// The learner's file as the teacher is handed it with its test's first pass: its text. None for
/// a file that is not text or is longer than the teacher is handed, which it is asked to read.
pub fn handed_file(bytes: Vec<u8>) -> Option<String> {
	String::from_utf8(bytes).ok().filter(|text| text.len() <= HANDED_FILE_BYTES)
}

/// A posed problem's file and its test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemTest {
	/// The file the learner writes in, as the teacher named it: a path inside the chat's folder.
	pub file: String,
	/// One command line, run from the folder. It exits 0 only when the work is right.
	pub command: String,
}

/// The two fields a folder chat's `problem` adds.
pub fn problem_test_fields() -> Vec<(&'static str, Json)> {
	vec![
		("file", string("OPTIONAL \u{2014} for a coding problem: the file the learner writes their answer in, as a path inside the folder (`two_sum.py`). Write the starter file before you pose. Goes with test.")),
		(
			"test",
			string(
				"With file: ONE command on one line that tests their work, run from the folder (`python3 test_two_sum.py`). It must exit 0 only when the work is right. Write the test file before you pose. godspeed prints the command under your statement and says how to run it (/test, then each save of the file), so leave that out of the statement.",
			),
		),
	]
}

/// The test `args` (a `problem` call's arguments) carry, none when they name neither field, or
/// why the two are refused, in words for the teacher.
pub fn problem_test(args: &Json) -> Result<Option<ProblemTest>, String> {
	let typed = |key: &str| args[key].as_str().map(str::trim).filter(|words| !words.is_empty());
	match (typed("file"), typed("test")) {
		(None, None) => Ok(None),
		(Some(_), None) => Err("file needs test \u{2014} give the one command that tests the file, or leave file out.".to_owned()),
		(None, Some(_)) => Err("test needs file \u{2014} name the file the learner writes in, or leave test out.".to_owned()),
		(Some(_), Some(command)) if command.lines().nth(1).is_some() => Err("test is one command on one line \u{2014} put a longer test in a test file and run that file.".to_owned()),
		(Some(file), Some(command)) => Ok(Some(ProblemTest { file: file.to_owned(), command: command.to_owned() })),
	}
}

/// The problem open in `record`, a folder chat's record, when it carries a test: the pose's call
/// id and the test.
pub fn open_test(record: &Json) -> Option<(String, ProblemTest)> {
	record["folder"].as_str()?;
	let problem = active_problem_of(record["messages"].items())?;
	Some((problem.tool_call_id, problem_test(&problem.input).ok().flatten()?))
}

/// How one run of a test ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestEnd {
	/// The command exited 0.
	Passed,
	/// It exited with another code, was ended by a signal, or could not be started.
	Failed,
	/// It ran past the time limit and was stopped.
	TimedOut,
}

impl TestEnd {
	const ALL: [TestEnd; 3] = [TestEnd::Passed, TestEnd::Failed, TestEnd::TimedOut];

	fn name(self) -> &'static str {
		match self {
			TestEnd::Passed => "passed",
			TestEnd::Failed => "failed",
			TestEnd::TimedOut => "timedOut",
		}
	}
}

/// What the learner reads of a run that began and has not ended, in the terminal and the window.
pub const RUN_BEGAN: &str = "Running the test.";

/// One finished run of a problem's test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRun {
	pub end: TestEnd,
	/// How long it ran, in milliseconds.
	pub ms: u64,
	/// The end of what it printed, or why it could not be started.
	pub output: String,
}

impl TestRun {
	fn to_json(&self) -> Json {
		json!({ "end": self.end.name(), "ms": self.ms, "output": self.output.as_str() })
	}

	fn from_json(run: &Json) -> Option<TestRun> {
		let end = TestEnd::ALL.into_iter().find(|end| run["end"].as_str() == Some(end.name()))?;
		Some(TestRun { end, ms: u64::try_from(run["ms"].as_i64()?).ok()?, output: run["output"].as_str()?.to_owned() })
	}

	/// How the run ended, in the learner's words, which the terminal and the window both show.
	pub fn ended_words(&self) -> String {
		match self.end {
			TestEnd::Passed => format!("Test passed ({}).", self.seconds()),
			TestEnd::Failed => format!("Test failed ({}).", self.seconds()),
			TestEnd::TimedOut => format!("Test stopped after {} s.", self.ms / 1000),
		}
	}

	/// How long it ran, to a tenth of a second.
	fn seconds(&self) -> String {
		format!("{}.{} s", self.ms / 1000, self.ms % 1000 / 100)
	}

	/// The end of what the run printed, as the learner and the teacher are shown it, and whether
	/// something before it is left out.
	pub fn shown(&self) -> (bool, &str) {
		let printed = self.output.trim_end();
		let last_lines = printed.rmatch_indices('\n').nth(SHOWN_LINES - 1).map_or(0, |(at, _)| at + 1);
		// The end of an over-long line, from a whole character on.
		let last_bytes = (printed.len().saturating_sub(SHOWN_BYTES)..=printed.len()).find(|&at| printed.is_char_boundary(at)).unwrap_or(0);
		let from = last_lines.max(last_bytes);
		(from > 0, &printed[from..])
	}
}

/// One announcement on `EventKind::TestRun` about a chat's open problem test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestRunEvent {
	/// A run of the open problem's test began.
	Started,
	/// A run ended; `teacher_next` is true when its pass wakes the teacher next.
	Finished { run: TestRun, teacher_next: bool },
	/// Saves stopped running the test of `problem_call_id` because the teacher may change files.
	Unwatched { problem_call_id: String },
	/// The last terminal that watched the test left with a run in flight, which never ends: the
	/// views that showed it running stop showing it.
	Stopped,
}

impl TestRunEvent {
	/// Encodes this event as an `EventKind::TestRun` payload for `chat_id`.
	pub fn to_payload(&self, chat_id: &str) -> Json {
		match self {
			TestRunEvent::Started => json!({ "chatId": chat_id, "kind": "started" }),
			TestRunEvent::Finished { run, teacher_next } => json!({
				"chatId": chat_id,
				"kind": "finished",
				"run": run.to_json(),
				"teacherNext": *teacher_next,
			}),
			TestRunEvent::Unwatched { problem_call_id } => json!({
				"chatId": chat_id,
				"kind": "unwatched",
				"problemCallId": problem_call_id.as_str(),
			}),
			TestRunEvent::Stopped => json!({ "chatId": chat_id, "kind": "stopped" }),
		}
	}

	/// Decodes an `EventKind::TestRun` payload. None when it does not match any known variant.
	pub fn from_payload(payload: &Json) -> Option<TestRunEvent> {
		payload["chatId"].as_str().filter(|id| !id.is_empty())?;
		match payload["kind"].as_str()? {
			"started" => Some(TestRunEvent::Started),
			"finished" => Some(TestRunEvent::Finished {
				run: TestRun::from_json(&payload["run"])?,
				teacher_next: payload["teacherNext"].as_bool()?,
			}),
			"unwatched" => Some(TestRunEvent::Unwatched {
				problem_call_id: payload["problemCallId"].as_str().filter(|id| !id.is_empty())?.to_owned(),
			}),
			"stopped" => Some(TestRunEvent::Stopped),
			_ => None,
		}
	}
}

/// The end of what `run` printed, led in for the teacher. Empty when it printed nothing.
fn printed_last(run: &TestRun) -> String {
	match run.shown().1 {
		"" => String::new(),
		printed => format!(" It printed last:\n{printed}"),
	}
}

/// What the teacher is told of `run`, the latest run of `test` that ended, with the learner's
/// next message. `newer`: a run that began after it is still going.
pub fn test_note(test: &ProblemTest, run: &TestRun, newer: bool) -> String {
	let ended = match run.end {
		TestEnd::Passed => "passed".to_owned(),
		TestEnd::Failed => "failed".to_owned(),
		TestEnd::TimedOut => format!("was stopped after {} s", run.ms / 1000),
	};
	let going = if newer { " A newer run is still going." } else { "" };
	format!("[Test] The latest run of `{}` on {} {ended}.{going}{}", test.command, test.file, printed_last(run))
}

/// The id of the marker that tells of the first pass of the problem posed by `call_id`: one per
/// problem, so the teacher is woken for it once.
pub fn test_passed_id(call_id: &str) -> String {
	format!("steer_test_{call_id}")
}

/// The hidden marker that wakes the teacher in `chat_id` when `run`, of the test of the problem
/// posed by `call_id`, is the problem's first pass. `their_file`: the learner's file as that run
/// found it (`handed_file`). The teacher is handed it, since a pass alone does not show it their
/// code and it is not relied on to read the file. The marker may wait before it is delivered, so
/// it names this run and this file, not the latest.
pub fn new_test_passed_marker(chat_id: &str, call_id: &str, test: &ProblemTest, run: &TestRun, their_file: Option<&str>) -> Json {
	let told_once = "godspeed tells you this once, when their test first passes: it is not a message from the learner.";
	let (read_it, held) = match their_file {
		Some(text) => (String::new(), format!("\n\nWhen it passed, {} held:\n{}", test.file, text.trim_end())),
		None => (format!(" Read {} before you conclude.", test.file), String::new()),
	};
	let content = format!("[Test] `{}` on {} passed. {told_once}{read_it}{}{held}", test.command, test.file, printed_last(run));
	Json::Obj(marker(test_passed_id(call_id), TEST_PASSED, content, false, json!({ "chatId": chat_id, "problemCallId": call_id })))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_file_and_its_test_go_together_on_one_line() {
		assert_eq!(problem_test(&json!({ "statement": "Sum two numbers." })), Ok(None));
		assert_eq!(problem_test(&json!({ "file": " ", "test": "" })), Ok(None), "blank fields are left out fields");
		let both = json!({ "file": " two_sum.py ", "test": "python3 test_two_sum.py\n" });
		assert_eq!(problem_test(&both), Ok(Some(ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() })));
		let refused = |args: Json| problem_test(&args).err().unwrap_or_default();
		assert!(refused(json!({ "file": "two_sum.py" })).starts_with("file needs test"));
		assert!(refused(json!({ "test": "python3 test_two_sum.py" })).starts_with("test needs file"));
		assert!(refused(json!({ "file": "a.py", "test": "python3 a.py\npython3 b.py" })).starts_with("test is one command on one line"));
	}

	#[test]
	fn the_open_problem_s_test_is_read_in_a_folder_chat_until_the_problem_ends() {
		let call = |id: &str, name: &str, arguments: Json| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": name, "arguments": arguments }] });
		let went_through = |id: &str| json!({ "role": "toolResult", "toolCallId": id, "toolName": "x", "isError": false });
		let posed = vec![call("p1", "problem", json!({ "statement": "s", "file": "two_sum.py", "test": "python3 test_two_sum.py" })), went_through("p1")];
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		assert_eq!(open_test(&json!({ "folder": "/code", "messages": posed.clone() })), Some(("p1".to_owned(), test)));
		assert_eq!(open_test(&json!({ "messages": posed.clone() })), None, "a chat in the window runs no test");
		let concluded = [posed, vec![call("c1", "conclude", json!({})), went_through("c1")]].concat();
		assert_eq!(open_test(&json!({ "folder": "/code", "messages": concluded })), None);
	}

	#[test]
	fn a_run_keeps_its_end_time_and_output_as_json() {
		for end in TestEnd::ALL {
			let run = TestRun { end, ms: 412, output: "AssertionError\n".to_owned() };
			assert_eq!(TestRun::from_json(&run.to_json()), Some(run));
		}
		assert_eq!(TestRun::from_json(&json!({ "end": "skipped", "ms": 1, "output": "" })), None);
	}

	#[test]
	fn the_learner_reads_how_a_run_ended_and_how_long_it_took() {
		let run = |end, ms| TestRun { end, ms, output: String::new() }.ended_words();
		assert_eq!(run(TestEnd::Passed, 312), "Test passed (0.3 s).");
		assert_eq!(run(TestEnd::Failed, 1480), "Test failed (1.4 s).");
		assert_eq!(run(TestEnd::TimedOut, 60_004), "Test stopped after 60 s.");
		assert_eq!(RUN_BEGAN, "Running the test.");
	}

	#[test]
	fn test_run_events_round_trip_through_tagged_json_and_reject_malformed_payloads() {
		let started = TestRunEvent::Started;
		let started_json = started.to_payload("chat_1");
		assert_eq!((started_json["chatId"].as_str(), started_json["kind"].as_str()), (Some("chat_1"), Some("started")));
		assert_eq!(TestRunEvent::from_payload(&started_json), Some(started));

		for end in TestEnd::ALL {
			for teacher_next in [false, true] {
				let finished = TestRunEvent::Finished { run: TestRun { end, ms: 412, output: "AssertionError\n".to_owned() }, teacher_next };
				let payload = finished.to_payload("chat_1");
				assert_eq!((payload["chatId"].as_str(), payload["kind"].as_str()), (Some("chat_1"), Some("finished")));
				assert_eq!(TestRunEvent::from_payload(&payload), Some(finished));
			}
		}

		let unwatched = TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() };
		let unwatched_json = unwatched.to_payload("chat_1");
		assert_eq!((unwatched_json["chatId"].as_str(), unwatched_json["kind"].as_str(), unwatched_json["problemCallId"].as_str()), (Some("chat_1"), Some("unwatched"), Some("p1")));
		assert_eq!(TestRunEvent::from_payload(&unwatched_json), Some(unwatched));
		assert_eq!(TestRunEvent::from_payload(&TestRunEvent::Stopped.to_payload("chat_1")), Some(TestRunEvent::Stopped));

		for bad in [
			json!({ "chatId": "chat_1" }),
			json!({ "kind": "started" }),
			json!({ "chatId": "", "kind": "started" }),
			json!({ "chatId": "chat_1", "kind": "unknown" }),
			json!({ "chatId": "chat_1", "kind": "finished", "run": { "end": "skipped", "ms": 1, "output": "" }, "teacherNext": false }),
			json!({ "chatId": "chat_1", "kind": "finished", "run": { "end": "passed", "ms": 1, "output": "" } }),
			json!({ "chatId": "chat_1", "kind": "unwatched" }),
			json!({ "chatId": "chat_1", "kind": "unwatched", "problemCallId": "" }),
		] {
			assert_eq!(TestRunEvent::from_payload(&bad), None, "malformed payload should not decode: {bad:?}");
		}
	}

	#[test]
	fn the_teacher_is_told_how_the_latest_run_ended_and_what_it_printed_last() {
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		let run = |end, output: &str| TestRun { end, ms: 60_012, output: output.to_owned() };
		assert_eq!(test_note(&test, &run(TestEnd::Passed, ""), false), "[Test] The latest run of `python3 test_two_sum.py` on two_sum.py passed.");
		assert_eq!(test_note(&test, &run(TestEnd::Failed, "AssertionError: 3 != 4\n"), false), "[Test] The latest run of `python3 test_two_sum.py` on two_sum.py failed. It printed last:\nAssertionError: 3 != 4");
		assert!(test_note(&test, &run(TestEnd::TimedOut, ""), false).ends_with("on two_sum.py was stopped after 60 s."));
		assert!(test_note(&test, &run(TestEnd::Failed, "no\n"), true).ends_with("two_sum.py failed. A newer run is still going. It printed last:\nno"));

		let long: String = (1..=50).map(|line| format!("line {line}\n")).collect();
		let failed = run(TestEnd::Failed, &long);
		let last_thirty = (21..=50).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n");
		assert_eq!(failed.shown(), (true, last_thirty.as_str()));
		assert!(test_note(&test, &failed, false).ends_with(&format!("It printed last:\n{last_thirty}")));
		assert_eq!(run(TestEnd::Failed, "one\ntwo\n").shown(), (false, "one\ntwo"));
		assert_eq!(run(TestEnd::Failed, "").shown(), (false, ""));
		// One over-long line: its end, cut on a whole character.
		let wide = run(TestEnd::Failed, &"\u{e9}".repeat(3000));
		assert_eq!((wide.shown().0, wide.shown().1.len()), (true, SHOWN_BYTES));
	}

	#[test]
	fn a_first_pass_is_told_by_one_hidden_marker_a_problem() {
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		let passed = TestRun { end: TestEnd::Passed, ms: 300, output: "OK\n".to_owned() };
		let marker = new_test_passed_marker("chat_1", "p1", &test, &passed, Some("def two_sum(nums, target):\n    return [0, 1]\n"));
		assert_eq!((marker["id"].as_str(), marker["customType"].as_str(), marker["display"].as_bool()), (Some("steer_test_p1"), Some(TEST_PASSED), Some(false)));
		assert_eq!(marker["details"], json!({ "chatId": "chat_1", "problemCallId": "p1" }));
		assert_eq!(
			marker["content"].as_str(),
			Some(
				"[Test] `python3 test_two_sum.py` on two_sum.py passed. godspeed tells you this once, when their test first passes: it is not a message from the learner. It printed last:\nOK\n\nWhen it passed, two_sum.py held:\ndef two_sum(nums, target):\n    return [0, 1]"
			)
		);
		// A file too long to hand over, or one that is not text, is the teacher's to read.
		assert_eq!(handed_file(b"x = 1\n".to_vec()).as_deref(), Some("x = 1\n"));
		assert_eq!(handed_file(vec![b'x'; HANDED_FILE_BYTES]).map(|text| text.len()), Some(HANDED_FILE_BYTES));
		for unread in [vec![b'x'; HANDED_FILE_BYTES + 1], vec![0xff, 0xfe]] {
			assert_eq!(handed_file(unread), None);
		}
		let unread = new_test_passed_marker("chat_1", "p1", &test, &passed, None);
		assert_eq!(
			unread["content"].as_str(),
			Some("[Test] `python3 test_two_sum.py` on two_sum.py passed. godspeed tells you this once, when their test first passes: it is not a message from the learner. Read two_sum.py before you conclude. It printed last:\nOK")
		);
	}
}
