//! A chat as the plain text a terminal shows: the record's items, the waiting question, the open
//! problem and the permission cards. Also what a line typed under a question is: its answer, or a
//! message to the teacher.

use gs_core::session::problem_testing::{ProblemTest, TestEnd, TestRun};
use gs_json::Json;

use crate::derive::lesson::Verdict;
use crate::records::lesson::{PendingQuestion, QuestionKind};
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind};
use crate::records::lesson_items::{ConcludedRecord, RecordItem};
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_dont_know_answer, build_written_answer, right_answer_text};
use crate::records::lesson_sheets::{OpenProblem, problem_title};

/// Printed in place of a drawing, a demo or a printed page.
const FIGURE: &str = "A figure. It shows in this chat in godspeed.";
/// The line that answers a question with "I don't know".
const DONT_KNOW_KEY: &str = "?";
/// What a line begins with to be the question's answer and not a message.
const ANSWER_KEY: &str = "/answer";
const ALLOW: &str = "Allow it? Type y or n.";
/// The line that runs the open problem's test.
const TEST_KEY: &str = "/test";

/// What the terminal prints for `item`. None for what it leaves out: the learner's own words,
/// answered questions (their verdict prints when the answer is sent) and thinking.
pub(super) fn item_text(item: &RecordItem) -> Option<String> {
	let text = match item {
		RecordItem::Teacher(text) | RecordItem::Lead(text) | RecordItem::Aside(text) => text.to_string(),
		RecordItem::Concluded(done) => concluded_text(done),
		RecordItem::Figure(_) | RecordItem::Visual(_) | RecordItem::Demo(_) => FIGURE.to_owned(),
		RecordItem::Answered(_) | RecordItem::Learner(..) | RecordItem::Thinking { .. } => return None,
	};
	// The terminal ends the paragraph: the item's own last line breaks would add a second blank line.
	Some(text.trim_end().to_owned())
}

/// True for the words a running turn already streamed to the terminal.
pub(super) fn is_streamed(item: &RecordItem) -> bool {
	matches!(item, RecordItem::Teacher(_))
}

fn concluded_text(done: &ConcludedRecord) -> String {
	let mut lines = vec![done.outcome.map_or("Problem closed", |outcome| outcome.label()).to_owned()];
	lines.extend(done.verdict.as_ref().map(ToString::to_string));
	if let Some(solution) = &done.solution {
		lines.push(format!("Model solution\n{solution}"));
	}
	lines.join("\n")
}

/// The open problem: its name, its statement, any choices it offers and its test.
pub(super) fn problem_text(problem: &OpenProblem, test: Option<&ProblemTest>) -> String {
	let mut lines = vec![problem.number.as_ref().map_or_else(|| "Problem".to_owned(), |number| problem_title(number))];
	lines.push(problem.statement.to_string());
	if let Some(choices) = &problem.choices {
		lines.extend(numbered(choices.labels.iter().map(ToString::to_string)));
	}
	if problem.piece.is_some() || problem.figure.is_some() {
		lines.push(FIGURE.to_owned());
	}
	if let Some(test) = test {
		lines.push(format!("\nTest: {}\nType {TEST_KEY} to run it. After that, each save of {} runs it.", test.command, test.file));
	}
	lines.join("\n")
}

/// True when `words`, a typed line, asks to run the open problem's test.
pub(super) fn asks_for_test(words: &str) -> bool {
	words == TEST_KEY
}

/// A run of the test as it begins (None), or how it ended with the last lines it printed.
pub(super) fn test_run_text(run: Option<&TestRun>) -> String {
	let Some(run) = run else { return "  Running the test.".to_owned() };
	let seconds = format!("{}.{} s", run.ms / 1000, run.ms % 1000 / 100);
	let mut lines = vec![match run.end {
		TestEnd::Passed => format!("  Test passed ({seconds})."),
		TestEnd::Failed => format!("  Test failed ({seconds})."),
		TestEnd::TimedOut => format!("  Test stopped after {} s.", run.ms / 1000),
	}];
	let (left_out, printed) = run.shown();
	if left_out {
		lines.push("    ...".to_owned());
	}
	lines.extend(printed.lines().map(|line| format!("    {line}")));
	lines.join("\n")
}

/// The teacher started a tool that may change files, so saves no longer run the open problem's test.
pub(super) fn unwatched_text(teacher: &str) -> String {
	format!("  {teacher} may have changed files here. Type {TEST_KEY} to run the test again.")
}

/// The folder of the problem's file cannot be watched.
pub(super) fn unseen_saves_text() -> String {
	format!("  Saves are not seen in this folder, so type {TEST_KEY} for each run.")
}

fn numbered(labels: impl Iterator<Item = String>) -> impl Iterator<Item = String> {
	labels.enumerate().map(|(at, label)| format!("  {}. {label}", at + 1))
}

/// The waiting question, with how to answer it from a keyboard.
pub(super) fn question_text(question: &PendingQuestion) -> String {
	let mut lines = vec![question.tag().unwrap_or("Question").to_owned(), question.question.to_string()];
	lines.extend(question.details().map(ToString::to_string));
	match &question.kind {
		QuestionKind::MultiChoice(spec) => {
			let options = spec.choices.iter().enumerate().map(|(at, option)| match question.option_description(at) {
				Some(description) => format!("{}: {description}", option.label),
				None => option.label.to_string(),
			});
			lines.extend(numbered(options));
		}
		QuestionKind::Code(spec) if !spec.starter.trim().is_empty() => lines.push(format!("Starter ({})\n{}", spec.language, spec.starter)),
		QuestionKind::Written(_) | QuestionKind::Code(_) => {}
	}
	lines.push(how_to_answer(question));
	lines.join("\n")
}

/// How a typed line answers `question`. Any other line is a message to the teacher.
fn how_to_answer(question: &PendingQuestion) -> String {
	let how = match &question.kind {
		QuestionKind::MultiChoice(spec) => match (spec.multi, spec.allow_other) {
			(true, _) => "Type the numbers of your answers, like 1,3.".to_owned(),
			(false, true) => format!("Type a number, or {ANSWER_KEY} and your own words."),
			(false, false) => "Type the number of your answer.".to_owned(),
		},
		QuestionKind::Written(_) => format!("Type {ANSWER_KEY} and your words."),
		QuestionKind::Code(_) => format!("Write your answer in a file in this folder, then type {ANSWER_KEY} and the file's name."),
	};
	format!("{how} Type {DONT_KNOW_KEY} if you don't know.")
}

/// What a line typed while a question waits is.
#[derive(Debug, PartialEq)]
pub(super) enum Typed {
	/// The question's answer, and the line to print about it.
	Answer(Json, Option<String>),
	/// Meant as an answer, but not one: what to type instead.
	Refused(String),
	/// A message to the teacher. It never answers the question.
	Message,
}

/// What `line`, typed while `question` waits, is. A line is the answer only when it says so: the
/// numbers of a list, the "I don't know" key, or the answer key before words or a file's name.
/// `read_file` reads a file of the chat's folder by the name typed.
pub(super) fn typed_under(question: &PendingQuestion, line: &str, read_file: impl Fn(&str) -> Option<String>) -> Typed {
	let line = line.trim();
	let (marked, words) = match line.strip_prefix(ANSWER_KEY) {
		Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => (true, rest.trim()),
		_ => (false, line),
	};
	// The window's "I don't know" key, on every question it is on there.
	if words == DONT_KNOW_KEY {
		let (answer, verdict) = build_dont_know_answer(question);
		return Typed::Answer(answer, verdict.map(|verdict| verdict_text(verdict, question)));
	}
	let refused = || Typed::Refused(how_to_answer(question));
	match &question.kind {
		QuestionKind::MultiChoice(spec) => {
			let (picked, other) = match picked_options(words, spec.choices.len()) {
				Some(picked) if picked.len() > 1 && !spec.multi => return Typed::Refused("Pick one number.".to_owned()),
				Some(picked) => (picked, None),
				None if marked && spec.allow_other && !words.is_empty() => (Vec::new(), Some(words)),
				None if marked || only_numbers(words) => return refused(),
				None => return Typed::Message,
			};
			let (answer, verdict) = build_choice_answer(question, &picked, false, None, "", other);
			Typed::Answer(answer, verdict.map(|verdict| verdict_text(verdict, question)))
		}
		QuestionKind::Written(_) if marked && !words.is_empty() => Typed::Answer(build_written_answer(question, words, false), None),
		QuestionKind::Code(_) if marked && !words.is_empty() => match read_file(words).filter(|code| !code.trim().is_empty()) {
			Some(code) => Typed::Answer(build_code_answer(question, &code, false, ""), None),
			None => Typed::Refused(format!("There is no file named {words} with code in it in this folder.")),
		},
		QuestionKind::Written(_) | QuestionKind::Code(_) if marked => refused(),
		QuestionKind::Written(_) | QuestionKind::Code(_) => Typed::Message,
	}
}

/// True for a line of numbers and nothing else, which is meant as a pick from a list.
fn only_numbers(line: &str) -> bool {
	line.contains(|c: char| c.is_ascii_digit()) && line.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c.is_whitespace())
}

/// The options a line of numbers picks, counted from 0, in the order shown. None when the line is
/// not numbers of the list.
fn picked_options(line: &str, options: usize) -> Option<Vec<usize>> {
	let mut picked = Vec::new();
	for word in line.split(|c: char| c == ',' || c.is_whitespace()).filter(|word| !word.is_empty()) {
		let at = word.trim_end_matches('.').parse::<usize>().ok().filter(|n| (1..=options).contains(n))? - 1;
		if !picked.contains(&at) {
			picked.push(at);
		}
	}
	picked.sort_unstable();
	(!picked.is_empty()).then_some(picked)
}

/// A graded choice's verdict in the app's own words, with the right answer after any other
/// verdict than "Right".
fn verdict_text(verdict: Verdict, question: &PendingQuestion) -> String {
	match right_answer_text(question.choices(), question.right_indices()).filter(|_| verdict != Verdict::Right) {
		Some(right) => format!("{}. The answer: {right}", verdict.word()),
		None => format!("{}.", verdict.word()),
	}
}

/// A permission card: what the teacher wants to do, on what, and how to answer.
pub(super) fn approval_text(approval: &ApprovalItem) -> String {
	let mut lines = Vec::new();
	match &approval.kind {
		ApprovalKind::Permission { subject } => {
			lines.push(approval.text.to_string());
			lines.extend(subject.as_ref().map(|subject| indented(&subject.text)));
		}
		ApprovalKind::Plan { title, summary, weight_label, items, .. } => {
			lines.push(title.to_string());
			lines.extend(summary.as_ref().map(ToString::to_string));
			lines.extend(items.iter().map(|item| match &item.detail {
				Some(detail) => format!("  {}: {detail}", item.label),
				None => format!("  {}", item.label),
			}));
			lines.extend(weight_label.as_ref().map(ToString::to_string));
		}
	}
	lines.push(ALLOW.to_owned());
	lines.join("\n")
}

fn indented(text: &str) -> String {
	text.lines().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

/// A typed yes or no. None for anything else.
pub(super) fn yes_or_no(line: &str) -> Option<bool> {
	match line.trim().to_ascii_lowercase().as_str() {
		"y" | "yes" => Some(true),
		"n" | "no" => Some(false),
		_ => None,
	}
}

/// What to print so the terminal, showing `shown` of a streaming message, shows `full`: the new
/// end, or the whole text on a fresh line when the message's beginning changed.
pub(super) fn stream_step(shown: &str, full: &str) -> String {
	match full.strip_prefix(shown) {
		Some(rest) => rest.to_owned(),
		None => format!("\n{full}"),
	}
}

#[cfg(test)]
mod tests {
	use gs_core::session::approval_card::approval_card;
	use gs_core::session::practice_outcomes::Outcome;
	use gs_json::json;

	use super::*;
	use crate::records::lesson_approvals::parse_approval;
	use crate::records::lesson_questions::build_pending_question;

	fn quiz() -> PendingQuestion {
		build_pending_question("call_1", None, "ask_user_question", &json!({ "question": "Which first?", "options": [{ "label": "Pointers", "description": "addresses" }, { "label": "Structs" }] }))
	}

	fn no_file(_: &str) -> Option<String> {
		None
	}

	fn answered(typed: Typed) -> (Json, Option<String>) {
		match typed {
			Typed::Answer(answer, said) => (answer, said),
			other => panic!("not an answer: {other:?}"),
		}
	}

	#[test]
	fn a_problem_prints_its_test_under_its_statement() {
		let problem = OpenProblem { tool_call_id: "p1".into(), number: None, statement: "Write two_sum in two_sum.py.".into(), part: None, piece: None, choices: None, figure: None, sent_after_open: false };
		assert_eq!(problem_text(&problem, None), "Problem\nWrite two_sum in two_sum.py.");
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		assert_eq!(problem_text(&problem, Some(&test)), "Problem\nWrite two_sum in two_sum.py.\n\nTest: python3 test_two_sum.py\nType /test to run it. After that, each save of two_sum.py runs it.");
		assert!(asks_for_test("/test") && !asks_for_test("/test now") && !asks_for_test("test"));
	}

	#[test]
	fn a_test_run_prints_how_it_ended_and_the_last_lines_it_printed() {
		let run = |end: TestEnd, ms: u64, output: &str| test_run_text(Some(&TestRun { end, ms, output: output.to_owned() }));
		assert_eq!(test_run_text(None), "  Running the test.");
		assert_eq!(run(TestEnd::Passed, 312, ""), "  Test passed (0.3 s).");
		assert_eq!(run(TestEnd::Failed, 1480, "Traceback\n  AssertionError: got None\n\n"), "  Test failed (1.4 s).\n    Traceback\n      AssertionError: got None");
		assert_eq!(run(TestEnd::TimedOut, 60_004, "still going\n"), "  Test stopped after 60 s.\n    still going");
		let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
		let shown = run(TestEnd::Failed, 100, &long);
		assert!(shown.starts_with("  Test failed (0.1 s).\n    ...\n    line 11\n") && shown.ends_with("\n    line 40"), "{shown}");
		let wide = run(TestEnd::Failed, 100, &"x".repeat(50_000));
		assert!(wide.starts_with("  Test failed (0.1 s).\n    ...\n    xxx") && wide.len() < 5000, "one over-long line prints its end: {} bytes", wide.len());
		assert_eq!(unwatched_text("Quigley"), "  Quigley may have changed files here. Type /test to run the test again.");
		assert_eq!(unseen_saves_text(), "  Saves are not seen in this folder, so type /test for each run.");
	}

	#[test]
	fn the_record_prints_the_teachers_side_and_leaves_out_the_learners() {
		assert_eq!(item_text(&RecordItem::Teacher("A pointer holds an address.".into())), Some("A pointer holds an address.".to_owned()));
		assert_eq!(item_text(&RecordItem::Aside("Stopped".into())), Some("Stopped".to_owned()));
		assert_eq!(item_text(&RecordItem::Teacher("int x;\n```\n\n".into())), Some("int x;\n```".to_owned()), "its last line breaks are the terminal's to print");
		assert_eq!(item_text(&RecordItem::Learner("ok".into(), Vec::new())), None);
		assert_eq!(item_text(&RecordItem::Thinking { id: "t".into(), text: "hm".into() }), None);
		assert!(is_streamed(&RecordItem::Teacher("x".into())));
		assert!(!is_streamed(&RecordItem::Aside("Stopped".into())), "only the stream's words are skipped");

		let done = ConcludedRecord { tool_call_id: "c".into(), outcome: Some(Outcome::SolvedWithHints), verdict: Some("The swap is right.".into()), solution: Some("tmp = *a;".into()) };
		assert_eq!(item_text(&RecordItem::Concluded(done)), Some("Solved with hints\nThe swap is right.\nModel solution\ntmp = *a;".to_owned()));
	}

	#[test]
	fn a_choice_question_lists_numbered_options_and_takes_numbers_or_marked_words() {
		let ask = quiz();
		let how = "Type a number, or /answer and your own words. Type ? if you don't know.";
		assert_eq!(question_text(&ask), format!("Question\nWhich first?\n  1. Pointers: addresses\n  2. Structs\n{how}"));

		let (answer, verdict) = answered(typed_under(&ask, " 2 ", no_file));
		assert_eq!(answer["answers"], json!([{ "index": 2, "label": "Structs", "value": "Structs" }]));
		assert_eq!(verdict, None, "a question about the learner has no right answer");
		let (other, _) = answered(typed_under(&ask, "/answer Both at once", no_file));
		assert_eq!(other["other"], json!("Both at once"), "{other:?}");
		assert_eq!(typed_under(&ask, "1, 2", no_file), Typed::Refused("Pick one number.".to_owned()));
		assert_eq!(typed_under(&ask, "7", no_file), Typed::Refused(how.to_owned()), "a number off the list is a slip, not a message");
		assert_eq!(typed_under(&ask, "/answer", no_file), Typed::Refused(how.to_owned()));
	}

	#[test]
	fn a_line_that_does_not_say_it_answers_is_a_message() {
		let explain = build_pending_question("call_3", None, "explain", &json!({ "question": "Why does swap need pointers?" }));
		let code = build_pending_question("call_4", None, "write_code", &json!({ "question": "Write swap.", "language": "c" }));
		let any_file = |_: &str| Some("int x;".to_owned());
		for line in ["Both at once", "what is a pointer?", "2 of these confuse me", "/answers 2", "swap.c"] {
			assert_eq!(typed_under(&quiz(), line, any_file), Typed::Message, "{line}");
			assert_eq!(typed_under(&explain, line, any_file), Typed::Message, "{line}");
			assert_eq!(typed_under(&code, line, any_file), Typed::Message, "{line}");
		}
		assert_eq!(answered(typed_under(&quiz(), "?", no_file)).0["other"], json!("I don't know"), "the window's \"I don't know\" key, on a question about the learner too");
	}

	#[test]
	fn a_graded_quiz_says_right_or_names_the_answer() {
		let args = json!({ "question": "2 + 2?", "options": [{ "label": "3", "value": "A" }, { "label": "4", "value": "B" }], "correctAnswer": "B" });
		let quiz = build_pending_question("call_2", None, "quiz", &args);
		let right_at = quiz.right_indices()[0];
		let text = question_text(&quiz);
		assert!(text.starts_with("Quiz\n2 + 2?\n"), "{text}");
		assert!(text.ends_with("Type the number of your answer. Type ? if you don't know."), "{text}");

		let (answer, verdict) = answered(typed_under(&quiz, &format!("{}.", right_at + 1), no_file));
		assert_eq!(answer["correct"], json!(true));
		assert_eq!(verdict, Some("Right.".to_owned()));
		let (_, verdict) = answered(typed_under(&quiz, &(2 - right_at).to_string(), no_file));
		assert_eq!(verdict, Some("Wrong. The answer: 4".to_owned()));
		let (answer, verdict) = answered(typed_under(&quiz, "?", no_file));
		assert_eq!(answer["dontKnow"], json!(true));
		assert_eq!(verdict, Some("Didn't know. The answer: 4".to_owned()));
		let how = Typed::Refused("Type the number of your answer. Type ? if you don't know.".to_owned());
		assert_eq!(typed_under(&quiz, "/answer four", no_file), how, "a quiz takes no words of the learner's own");
		assert_eq!(typed_under(&quiz, "3", no_file), how, "no third option");
		assert_eq!(typed_under(&quiz, "four", no_file), Typed::Message);
	}

	#[test]
	fn written_and_code_questions_take_marked_words_or_a_file_of_the_folder() {
		let explain = build_pending_question("call_3", None, "explain", &json!({ "question": "Why does swap need pointers?" }));
		let how = "Type /answer and your words. Type ? if you don't know.";
		assert_eq!(question_text(&explain), format!("Explain\nWhy does swap need pointers?\n{how}"));
		let (answer, _) = answered(typed_under(&explain, "/answer C passes copies.", no_file));
		assert_eq!(answer["text"], json!("C passes copies."));
		assert_eq!(typed_under(&explain, "/answer  ", no_file), Typed::Refused(how.to_owned()));
		assert_eq!(answered(typed_under(&explain, "?", no_file)).0["dontKnow"], json!(true));

		let code = build_pending_question("call_4", None, "write_code", &json!({ "question": "Write swap.", "language": "c", "starter": "void swap(int *a, int *b) {\n}" }));
		let text = question_text(&code);
		assert!(text.contains("\nStarter (c)\nvoid swap(int *a, int *b) {\n}\n"), "{text}");
		assert!(text.ends_with("then type /answer and the file's name. Type ? if you don't know."), "{text}");
		let files = |name: &str| (name == "swap.c").then(|| "void swap(int *a, int *b) { int t = *a; *a = *b; *b = t; }\n".to_owned());
		let (answer, _) = answered(typed_under(&code, "/answer swap.c", files));
		assert_eq!(answer["code"], json!("void swap(int *a, int *b) { int t = *a; *a = *b; *b = t; }"));
		assert_eq!(typed_under(&code, "/answer swop.c", files), Typed::Refused("There is no file named swop.c with code in it in this folder.".to_owned()));
	}

	#[test]
	fn a_permission_card_names_its_subject_and_takes_y_or_n() {
		let mut card = approval_card(&json!({ "kind": "tool", "name": "Bash", "input": { "command": "gcc swap.c\n./a.out" } }), "Quigley");
		card.as_obj_mut().unwrap().insert("id", "ap_1");
		let approval = parse_approval(&card).unwrap();
		assert_eq!(approval_text(&approval), "Quigley wants to run this command.\n  gcc swap.c\n  ./a.out\nAllow it? Type y or n.");
		assert_eq!([yes_or_no(" Y "), yes_or_no("no"), yes_or_no("maybe")], [Some(true), Some(false), None]);
	}

	#[test]
	fn a_streaming_message_prints_only_its_new_end() {
		assert_eq!(stream_step("", "A poin"), "A poin");
		assert_eq!(stream_step("A poin", "A pointer holds"), "ter holds");
		assert_eq!(stream_step("A pointer", "A pointer"), "");
		assert_eq!(stream_step("A pointer", "The pointer"), "\nThe pointer", "a changed beginning starts over on a new line");
	}
}
