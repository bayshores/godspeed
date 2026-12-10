//! The test of a coding problem in a folder chat: the file the learner writes in and the one
//! command that checks it. Both ride the `problem` call's arguments. Also what one run of the
//! command gave, and what the teacher is told of it. Pure.

use gs_json::{Json, json};

use super::schema::string;
use crate::messages::native_messages::{active_problem_of, marker};

/// The marker that tells the teacher a problem's test passed for the first time.
pub(crate) const TEST_PASSED: &str = "test-passed";

/// How many of a run's last lines the learner and the teacher are shown.
const SHOWN_LINES: usize = 30;

/// The most text of a run the teacher is given: its end.
const TOLD_BYTES: usize = 4000;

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
				"With file: ONE command on one line that checks their work, run from the folder (`python3 test_two_sum.py`). It must exit 0 only when the work is right. Write the test file before you pose. godspeed runs the command when the learner types /test, then on each save of the file.",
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
		(Some(_), None) => Err("file needs test \u{2014} give the one command that checks the file, or leave file out.".to_owned()),
		(None, Some(_)) => Err("test needs file \u{2014} name the file the learner writes in, or leave test out.".to_owned()),
		(Some(_), Some(command)) if command.lines().nth(1).is_some() => Err("test is one command on one line \u{2014} put longer checks in a test file and run that file.".to_owned()),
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
	pub fn to_json(&self) -> Json {
		json!({ "end": self.end.name(), "ms": self.ms, "output": self.output.as_str() })
	}

	pub fn from_json(run: &Json) -> Option<TestRun> {
		let end = TestEnd::ALL.into_iter().find(|end| run["end"].as_str() == Some(end.name()))?;
		Some(TestRun { end, ms: u64::try_from(run["ms"].as_i64()?).ok()?, output: run["output"].as_str()?.to_owned() })
	}

	/// The last lines the run printed, and whether lines before them are left out.
	pub fn last_lines(&self) -> (bool, Vec<&str>) {
		let printed: Vec<&str> = self.output.trim_end().lines().collect();
		let left_out = printed.len().saturating_sub(SHOWN_LINES);
		(left_out > 0, printed[left_out..].to_vec())
	}
}

/// "[Test] The latest run of `python3 test_two_sum.py` on two_sum.py failed.": how `run`, the
/// latest run of `test`, ended, for the teacher.
fn ended_line(test: &ProblemTest, run: &TestRun) -> String {
	let ended = match run.end {
		TestEnd::Passed => "passed".to_owned(),
		TestEnd::Failed => "failed".to_owned(),
		TestEnd::TimedOut => format!("was stopped after {} s", run.ms / 1000),
	};
	format!("[Test] The latest run of `{}` on {} {ended}.", test.command, test.file)
}

/// The last lines `run` printed, led in for the teacher. Empty when it printed nothing.
fn printed_last(run: &TestRun) -> String {
	let printed = run.last_lines().1.join("\n");
	if printed.is_empty() {
		return String::new();
	}
	// The end of an over-long line, from a whole character on.
	let from = (printed.len().saturating_sub(TOLD_BYTES)..=printed.len()).find(|&at| printed.is_char_boundary(at)).unwrap_or(0);
	format!(" It printed last:\n{}", &printed[from..])
}

/// What the teacher is told of `run`, the latest run of `test`, with the learner's next message.
pub fn test_note(test: &ProblemTest, run: &TestRun) -> String {
	format!("{}{}", ended_line(test, run), printed_last(run))
}

/// The id of the marker that tells of the first pass of the problem posed by `call_id`: one per
/// problem, so the teacher is woken for it once.
pub fn test_passed_id(call_id: &str) -> String {
	format!("steer_test_{call_id}")
}

/// The hidden marker that wakes the teacher in `chat_id` when `run`, of the test of the problem
/// posed by `call_id`, is the problem's first pass.
pub fn new_test_passed_marker(chat_id: &str, call_id: &str, test: &ProblemTest, run: &TestRun) -> Json {
	let content = format!("{} The learner typed nothing: godspeed tells you this once, when their test first passes.{}", ended_line(test, run), printed_last(run));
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
	fn the_teacher_is_told_how_the_latest_run_ended_and_what_it_printed_last() {
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		let run = |end, output: &str| TestRun { end, ms: 60_012, output: output.to_owned() };
		assert_eq!(test_note(&test, &run(TestEnd::Passed, "")), "[Test] The latest run of `python3 test_two_sum.py` on two_sum.py passed.");
		assert_eq!(test_note(&test, &run(TestEnd::Failed, "AssertionError: 3 != 4\n")), "[Test] The latest run of `python3 test_two_sum.py` on two_sum.py failed. It printed last:\nAssertionError: 3 != 4");
		assert!(test_note(&test, &run(TestEnd::TimedOut, "")).ends_with("on two_sum.py was stopped after 60 s."));

		let long: String = (1..=50).map(|line| format!("line {line}\n")).collect();
		let failed = run(TestEnd::Failed, &long);
		assert_eq!(failed.last_lines(), (true, (21..=50).map(|line| format!("line {line}")).collect::<Vec<_>>().iter().map(String::as_str).collect()));
		assert!(test_note(&test, &failed).contains("It printed last:\nline 21\n") && test_note(&test, &failed).ends_with("\nline 50"));
		assert_eq!(run(TestEnd::Failed, "one\n").last_lines(), (false, vec!["one"]));
		// One over-long line: its end, cut on a whole character.
		let wide = test_note(&test, &run(TestEnd::Failed, &"\u{e9}".repeat(3000)));
		assert_eq!(wide.split_once('\n').map(|(_, printed)| printed.len()), Some(TOLD_BYTES));
	}

	#[test]
	fn a_first_pass_is_told_by_one_hidden_marker_a_problem() {
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		let marker = new_test_passed_marker("chat_1", "p1", &test, &TestRun { end: TestEnd::Passed, ms: 300, output: "OK\n".to_owned() });
		assert_eq!((marker["id"].as_str(), marker["customType"].as_str(), marker["display"].as_bool()), (Some("steer_test_p1"), Some(TEST_PASSED), Some(false)));
		assert_eq!(marker["details"], json!({ "chatId": "chat_1", "problemCallId": "p1" }));
		assert_eq!(
			marker["content"].as_str(),
			Some("[Test] The latest run of `python3 test_two_sum.py` on two_sum.py passed. The learner typed nothing: godspeed tells you this once, when their test first passes. It printed last:\nOK")
		);
	}
}
