//! A chat as the plain text a terminal shows: the record's items, the waiting question, the open
//! problem and the permission cards. Also what a line typed under a question is: its answer, or a
//! message to the teacher.

use gpui_kit::SharedString;
use gs_base::text::trim_message;
use gs_core::messages::citations::cites_in_words;
use gs_core::messages::lead_in::end_lead_in;
use gs_core::session::problem_testing::{RUN_BEGAN, TestRun};
use gs_core::session::question_core::choice_letter;
use gs_core::session::turn_cause::DONT_KNOW;
use gs_json::Json;
use gs_services::turns::learner_sent::SentFrom;

use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::derive::progress::join_and;
use crate::derive::settings_agent::{AgentHealthSummary, SetupFix};
use crate::derive::test_runs::printed_end;
use crate::records::lesson::{PendingQuestion, QuestionKind};
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind};
use crate::records::lesson_items::{AnsweredRecord, ConcludedRecord, RecordItem};
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_dont_know_answer, build_written_answer, right_answer_text};
use crate::records::lesson_sheets::{OpenProblem, problem_title};

/// The line that brings the window forward on the chat, where a figure shows.
const OPEN_KEY: &str = "/open";
/// The line that answers a question with "I don't know".
const DONT_KNOW_KEY: &str = "?";
/// What a line begins with to be the question's answer and not a message.
const ANSWER_KEY: &str = "/answer";
const ALLOW: &str = "Allow it? Type y or n.";
/// A plan card's, in the word of the window's key.
const APPROVE: &str = "Approve it? Type y or n.";
/// The line that runs the open problem's test.
const TEST_KEY: &str = "/test";
/// The line that moves the chat into the space it was offered.
const MOVE_KEY: &str = "/move";
/// Under a line that did not go: an empty Enter sends it again.
pub(super) const SEND_AGAIN: &str = "Press Enter here to send it again.";
/// Under a line the chat saved whose reply did not start: an empty Enter asks for the reply again.
pub(super) const TRY_AGAIN: &str = "Press Enter here to try again.";

/// What the terminal prints for `item`. None for what it leaves out: the learner's own words,
/// answered questions (their verdict prints when the answer is sent), a closed problem (it printed
/// when it opened) and thinking.
pub(super) fn item_text(item: &RecordItem) -> Option<String> {
	let text = match item {
		RecordItem::Teacher(text) | RecordItem::Lead(text) => cites_in_words(text),
		RecordItem::Aside(text) => text.to_string(),
		RecordItem::UpNext(title) => format!("Up next: {title}"),
		RecordItem::PlanEnded { .. } => "Study plan ended".to_owned(),
		RecordItem::Concluded(done) => concluded_text(done),
		RecordItem::Figure(_) | RecordItem::Visual(_) | RecordItem::Demo(_) => figure_text(),
		RecordItem::Answered(_) | RecordItem::FromEarlier { .. } | RecordItem::Problem(_) | RecordItem::Learner(..) | RecordItem::Thinking { .. } | RecordItem::ToolGroup(_) => return None,
	};
	// The terminal ends the paragraph: the item's own last line breaks would add a second blank line.
	Some(text.trim_end().to_owned())
}

/// What the terminal says, in place of sending, when the teacher cannot take a message: the Ask
/// box's own sentence, where to fix it, and that the line waits for an empty Enter. None when the
/// teacher can take it, which is also while a check runs, as in the Ask box.
pub(super) fn not_ready_text(health: &AgentHealthSummary) -> Option<String> {
	// A summary that cannot be asked always has a title: it comes with the failed check.
	let (false, Some(title)) = (health.askable, &health.title) else { return None };
	let fix = match health.fix {
		Some(SetupFix::SignIn) => "Open godspeed to sign in.",
		_ => "Open godspeed to set it up.",
	};
	Some(format!("{title}\n{fix}\nThen press Enter here to send it."))
}

/// Where the learner sent an input this terminal did not send.
fn sent_where(from: SentFrom) -> &'static str {
	match from {
		SentFrom::Window => "godspeed",
		SentFrom::Terminal(_) => "another terminal",
	}
}

/// A message the learner sent in the window or in another terminal, which this terminal shows
/// before its reply: its words, then a line that names the files sent with it.
pub(super) fn sent_text(from: SentFrom, words: &str, files: &[LearnerFile]) -> String {
	let pictures = files.iter().filter(|file| matches!(file, LearnerFile::Picture(_))).count();
	let mut named: Vec<SharedString> = files
		.iter()
		.filter_map(|file| match file {
			LearnerFile::Pdf { name, .. } => Some(name.clone()),
			LearnerFile::Picture(_) => None,
		})
		.collect();
	named.extend(match pictures {
		0 => None,
		1 => Some("a picture".into()),
		many => Some(format!("{many} pictures").into()),
	});
	let place = sent_where(from);
	match (words.trim(), (!named.is_empty()).then(|| join_and(&named))) {
		(words, None) => format!("You, in {place}: {words}"),
		("", Some(files)) => format!("You, in {place}, sent {files}."),
		(words, Some(files)) => format!("You, in {place}: {words}\nSent with {files}."),
	}
}

/// A question answered in the window or in another terminal: the answer as the window shows it, a
/// pick with its number and any words typed beside it, then the verdict as this terminal words its
/// own. `answer` is what was sent, `answered` the record's item for it.
pub(super) fn answered_text(from: SentFrom, answer: &Json, answered: &AnsweredRecord) -> String {
	let chosen: Vec<String> = answer["answers"]
		.items()
		.iter()
		.map(|pick| match pick["index"].as_i64() {
			Some(number) => format!("{number}. {}", pick["label"].str_or_empty()),
			None => pick["label"].str_or_empty().to_owned(),
		})
		.chain(answer["other"].as_str().map(str::to_owned))
		.collect();
	let given = if answered.dont_know {
		DONT_KNOW.to_owned()
	} else if chosen.is_empty() {
		answered.given_text.as_deref().unwrap_or_default().to_owned()
	} else {
		chosen.join(", ")
	};
	let verdict = verdict_text(answered.verdict, answered.right_text.as_deref()).map(|text| format!("\n{text}"));
	format!("You answered in {}: {given}{}", sent_where(from), verdict.unwrap_or_default())
}

/// True for the words a running turn already streamed to the terminal.
pub(super) fn is_streamed(item: &RecordItem) -> bool {
	matches!(item, RecordItem::Teacher(_))
}

/// Printed in place of a drawing, a demo or a printed page.
fn figure_text() -> String {
	format!("A figure. Type {OPEN_KEY} to see it.")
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
pub(super) fn problem_text(problem: &OpenProblem) -> String {
	let mut lines = vec![problem.number.as_ref().map_or_else(|| "Problem".to_owned(), |number| problem_title(number))];
	lines.push(problem.statement.to_string());
	if let Some(choices) = &problem.choices {
		// By letter, as the window shows them and the teacher knows them.
		lines.extend(choices.labels.iter().enumerate().map(|(at, label)| format!("  {}. {label}", choice_letter(at))));
	}
	if problem.piece.is_some() || problem.figure.is_some() {
		lines.push(figure_text());
	}
	if let Some(test) = &problem.test {
		lines.push(format!("\nTest: {}\nType {TEST_KEY} to run it. After that, each save of {} runs it.", test.command, test.file));
	}
	lines.join("\n")
}

/// True when `words`, a typed line, asks to run the open problem's test.
pub(super) fn asks_for_test(words: &str) -> bool {
	words == TEST_KEY
}

/// True when `words` is the line that brings the window forward on the chat.
pub(super) fn asks_to_open(words: &str) -> bool {
	words == OPEN_KEY
}

pub(super) fn asks_to_move(words: &str) -> bool {
	words == MOVE_KEY
}

/// The offer to move the chat into the space `name`, as the window's card says it, and the line
/// that takes it.
pub(super) fn move_offer_text(name: &str) -> String {
	format!("This fits your {name} space. Type {MOVE_KEY} to move this chat there.")
}

/// What is said once the chat is in the space `name` it was offered.
pub(super) fn moved_text(name: &str) -> String {
	format!("This chat is in {name} now.")
}

/// The terminal's first line on a chat, with the chat's `title` and its space's name and how many
/// Quick check questions are due there: "Back in "Pointers" with Quigley, in CSE 29.", or for a
/// chat not begun yet "A new chat with Quigley, in CSE 29.".
pub(super) fn opening_text(teacher: &str, title: Option<&str>, space: Option<(&str, usize)>) -> String {
	let who = match title {
		Some(title) => format!("Back in \"{title}\" with {teacher}"),
		None => format!("A new chat with {teacher}"),
	};
	match space {
		Some((name, due)) => [Some(format!("{who}, in {name}.")), due_text(due, name)].into_iter().flatten().collect::<Vec<_>>().join("\n"),
		None if title.is_some() => format!("{who}."),
		None => format!("{who} in this folder."),
	}
}

/// "3 Quick check questions are due in CSE 29.", none while none is.
pub(super) fn due_text(due: usize, space: &str) -> Option<String> {
	match due {
		0 => None,
		1 => Some(format!("1 Quick check question is due in {space}.")),
		due => Some(format!("{due} Quick check questions are due in {space}.")),
	}
}

/// A run of the test as it begins (None), or how it ended with the last lines it printed, in the
/// words the window shows too.
pub(super) fn test_run_text(run: Option<&TestRun>) -> String {
	let Some(run) = run else { return format!("  {RUN_BEGAN}") };
	let mut lines = vec![format!("  {}", run.ended_words())];
	lines.extend(printed_end(run).iter().flat_map(|printed| printed.lines()).map(|line| format!("    {line}")));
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
		Some("") => (true, ""),
		Some(rest) => match rest.strip_prefix(char::is_whitespace) {
			Some(answer) => (true, trim_message(answer)),
			None => (false, line),
		},
		None => (false, line),
	};
	let plain = plain_signs(words);
	// The window's "I don't know" key, on every question it is on there.
	if plain == DONT_KNOW_KEY {
		let (answer, verdict) = build_dont_know_answer(question);
		let said = verdict_text(verdict, right_when_missed(question, &answer).as_deref());
		return Typed::Answer(answer, said);
	}
	let refused = || Typed::Refused(how_to_answer(question));
	match &question.kind {
		QuestionKind::MultiChoice(spec) => {
			let (picked, other) = match picked_options(&plain, spec.choices.len()) {
				Some(picked) if picked.len() > 1 && !spec.multi => return Typed::Refused("Pick one number.".to_owned()),
				Some(picked) => (picked, None),
				None if marked && spec.allow_other && !words.is_empty() => (Vec::new(), Some(words)),
				None if marked || only_numbers(&plain) => return refused(),
				None => return Typed::Message,
			};
			let (answer, verdict) = build_choice_answer(question, &picked, false, None, "", other);
			let said = verdict_text(verdict, right_when_missed(question, &answer).as_deref());
			Typed::Answer(answer, said)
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

/// `line` with the digits and signs of a Chinese, Japanese, Persian or Arabic keyboard as the plain
/// ones a pick is read in.
fn plain_signs(line: &str) -> String {
	let plain = |c: char| match c {
		// The wide forms stand in the order of the plain signs.
		'\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
		'\u{0660}'..='\u{0669}' => char::from_digit(c as u32 - 0x0660, 10),
		'\u{06F0}'..='\u{06F9}' => char::from_digit(c as u32 - 0x06F0, 10),
		'\u{3001}' | '\u{060C}' => Some(','),
		'\u{3002}' => Some('.'),
		'\u{061F}' => Some('?'),
		_ => None,
	};
	line.chars().map(|c| plain(c).unwrap_or(c)).collect()
}

/// True for a line of numbers and nothing else, which is meant as a pick from a list.
fn only_numbers(line: &str) -> bool {
	line.contains(|c: char| c.is_ascii_digit()) && line.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c.is_whitespace())
}

/// The number of a list a typed word names, with or without the period the list writes after it.
pub(super) fn list_number(word: &str) -> Option<usize> {
	plain_signs(word).trim_end_matches('.').parse().ok()
}

/// The options a line of numbers picks, counted from 0, in the order shown. None when the line is
/// not numbers of the list.
fn picked_options(line: &str, options: usize) -> Option<Vec<usize>> {
	let mut picked = Vec::new();
	for word in line.split(|c: char| c == ',' || c.is_whitespace()).filter(|word| !word.is_empty()) {
		let at = list_number(word).filter(|n| (1..=options).contains(n))? - 1;
		if !picked.contains(&at) {
			picked.push(at);
		}
	}
	picked.sort_unstable();
	(!picked.is_empty()).then_some(picked)
}

/// A graded choice's verdict in the app's own words, with the `right` answer after any other
/// verdict than "Right". A missed prediction has no verdict, so only its right answer is said.
fn verdict_text(verdict: Option<Verdict>, right: Option<&str>) -> Option<String> {
	let right = right.filter(|_| verdict != Some(Verdict::Right)).map(|right| format!("The answer: {right}"));
	match (verdict, right) {
		(Some(verdict), Some(right)) => Some(format!("{}. {right}", verdict.word())),
		(Some(verdict), None) => Some(format!("{}.", verdict.word())),
		(None, right) => right,
	}
}

/// The right options of a graded choice that `answer` missed.
fn right_when_missed(question: &PendingQuestion, answer: &Json) -> Option<SharedString> {
	right_answer_text(question.choices(), question.right_indices()).filter(|_| answer["correct"].as_bool() == Some(false))
}

/// A permission card: what the teacher wants to do, on what, and how to answer.
pub(super) fn approval_text(approval: &ApprovalItem) -> String {
	let mut lines = Vec::new();
	let ask = match &approval.kind {
		ApprovalKind::Permission { subject } => {
			lines.push(approval.text.to_string());
			lines.extend(subject.as_ref().map(|subject| indented(&subject.text)));
			ALLOW
		}
		ApprovalKind::Plan { title, summary, weight_label, items, .. } => {
			lines.push(title.to_string());
			lines.extend(summary.as_ref().map(ToString::to_string));
			lines.extend(items.iter().map(|item| match &item.detail {
				Some(detail) => format!("  {}: {detail}", item.label),
				None => format!("  {}", item.label),
			}));
			lines.extend(weight_label.as_ref().map(ToString::to_string));
			APPROVE
		}
	};
	lines.push(ask.to_owned());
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

/// The words of a message still being written that stay as they are whatever comes next: all but
/// the colon at its end, which becomes a period when a problem opens after it (`end_lead_in`).
pub(super) fn settled_words(words: &str) -> &str {
	let Some(ended) = end_lead_in(words) else { return words };
	let same: usize = words.chars().zip(ended.chars()).take_while(|(now, then)| now == then).map(|(now, _)| now.len_utf8()).sum();
	&words[..same]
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
	use gs_core::session::problem_testing::{ProblemTest, TestEnd};
	use gs_services::turns::test_watch::TestShown;
	use std::sync::Arc;
	use gs_json::json;

	use super::*;
	use crate::records::lesson_sheets::{PosedProblem, ProblemChoices};
	use crate::derive::test_runs::TestWords;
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
		let problem = OpenProblem { tool_call_id: "p1".into(), number: None, statement: "Write two_sum in two_sum.py.".into(), part: None, piece: None, choices: None, figure: None, test: None };
		assert_eq!(problem_text(&problem), "Problem\nWrite two_sum in two_sum.py.");
		let choices = Some(ProblemChoices { labels: vec!["O(n)".into(), "O(n^2)".into()], multi_select: false });
		assert_eq!(problem_text(&OpenProblem { choices, ..problem.clone() }), "Problem\nWrite two_sum in two_sum.py.\n  A. O(n)\n  B. O(n^2)");
		let test = ProblemTest { file: "two_sum.py".to_owned(), command: "python3 test_two_sum.py".to_owned() };
		let problem = OpenProblem { test: Some(TestWords::of(&TestShown { test, running: false, latest: None })), ..problem };
		assert_eq!(problem_text(&problem), "Problem\nWrite two_sum in two_sum.py.\n\nTest: python3 test_two_sum.py\nType /test to run it. After that, each save of two_sum.py runs it.");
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
	fn the_opening_names_the_chat_its_space_and_what_is_due_there() {
		assert_eq!(opening_text("Quigley", Some("Pointers"), Some(("CSE 29", 0))), "Back in \"Pointers\" with Quigley, in CSE 29.");
		assert_eq!(opening_text("Quigley", Some("Pointers"), None), "Back in \"Pointers\" with Quigley.");
		assert_eq!(opening_text("Quigley", None, Some(("CSE 29", 3))), "A new chat with Quigley, in CSE 29.\n3 Quick check questions are due in CSE 29.");
		assert_eq!(opening_text("Quigley", None, None), "A new chat with Quigley in this folder.");
		assert_eq!(due_text(1, "CSE 29").as_deref(), Some("1 Quick check question is due in CSE 29."));
		assert_eq!(due_text(0, "CSE 29"), None);
		assert!(asks_to_open("/open") && !asks_to_open("/open it") && !asks_to_open("open"));
		assert!(asks_to_move("/move") && !asks_to_move("/move it") && !asks_to_move("move"));
		assert_eq!(move_offer_text("CSE 21"), "This fits your CSE 21 space. Type /move to move this chat there.");
		assert_eq!(figure_text(), "A figure. Type /open to see it.");
	}

	#[test]
	fn the_record_prints_the_teachers_side_and_leaves_out_the_learners() {
		assert_eq!(item_text(&RecordItem::Teacher("A pointer holds an address.".into())), Some("A pointer holds an address.".to_owned()));
		assert_eq!(item_text(&RecordItem::Teacher("Sets[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]] hold no order.".into())), Some("Sets (Week 6 slides.pdf, p. 12) hold no order.".to_owned()));
		assert_eq!(item_text(&RecordItem::Lead("Next, queues[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]].".into())), Some("Next, queues (Week 6 slides.pdf, p. 12).".to_owned()));
		assert_eq!(item_text(&RecordItem::Aside("Stopped".into())), Some("Stopped".to_owned()));
		assert_eq!(item_text(&RecordItem::UpNext("Base rates".into())), Some("Up next: Base rates".to_owned()));
		assert_eq!(item_text(&RecordItem::PlanEnded { id: "pe1".into(), can_resume: true }), Some("Study plan ended".to_owned()));
		assert_eq!(item_text(&RecordItem::Teacher("int x;\n```\n\n".into())), Some("int x;\n```".to_owned()), "its last line breaks are the terminal's to print");
		assert_eq!(item_text(&RecordItem::Learner("ok".into(), Vec::new())), None);
		assert_eq!(item_text(&RecordItem::Thinking { id: "t".into(), text: "hm".into(), files: Vec::new() }), None);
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
	fn a_pick_in_the_signs_of_another_keyboard_is_one() {
		let both = build_pending_question("call_1", None, "ask_user_question", &json!({ "question": "Which ones?", "multiSelect": true, "options": [{ "label": "Pointers" }, { "label": "Structs" }, { "label": "Loops" }] }));
		let picks = |line: &str| answered(typed_under(&both, line, no_file)).0["answers"].clone();
		assert_eq!(picks("1, 3").items().len(), 2);
		for line in ["\u{FF11}\u{FF0C}3", "\u{FF11}\u{3001}\u{FF13}", "\u{FF11}\u{3002} \u{FF13}\u{FF0E}", "\u{0661}\u{060C} \u{0663}", "\u{06F1} \u{06F3}"] {
			assert_eq!(picks(line), picks("1, 3"), "{line}");
		}
		assert!(matches!(typed_under(&both, "\u{FF19}", no_file), Typed::Refused(_)), "a number off the list is a slip, not a message");
		for line in ["\u{FF1F}", "\u{061F}"] {
			assert_eq!(answered(typed_under(&both, line, no_file)).0["other"], json!("I don't know"), "{line}");
		}
		for line in ["\u{306A}\u{305C}\u{FF11}\u{3067}\u{3059}\u{304B}\u{FF1F}", "\u{FF12}\u{6B21}\u{95A2}\u{6570}"] {
			assert_eq!(typed_under(&both, line, no_file), Typed::Message, "{line}");
		}
		assert_eq!(list_number("\u{FF12}\u{3002}"), Some(2), "the lists of chats and spaces");
		let (own, _) = answered(typed_under(&quiz(), "/answer \u{FF11}\u{3064}", no_file));
		assert_eq!(own["other"], json!("\u{FF11}\u{3064}"), "words stay as typed");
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
	fn a_prediction_names_the_answer_when_missed_and_is_never_marked() {
		let quiz = build_pending_question("call_5", None, "quiz", &json!({ "type": "predict", "question": "2 + 2?", "options": [{ "label": "3", "value": "A" }, { "label": "4", "value": "B" }], "correctAnswer": "B" }));
		let right_at = quiz.right_indices()[0];
		let said = |line: &str| answered(typed_under(&quiz, line, no_file)).1;
		assert_eq!(said(&(right_at + 1).to_string()), None);
		assert_eq!(said(&(2 - right_at).to_string()).as_deref(), Some("The answer: 4"));
		assert_eq!(said("?").as_deref(), Some("The answer: 4"));
	}

	#[test]
	fn written_and_code_questions_take_marked_words_or_a_file_of_the_folder() {
		let explain = build_pending_question("call_3", None, "explain", &json!({ "question": "Why does swap need pointers?" }));
		let how = "Type /answer and your words. Type ? if you don't know.";
		assert_eq!(question_text(&explain), format!("Explain\nWhy does swap need pointers?\n{how}"));
		let (answer, _) = answered(typed_under(&explain, "/answer C passes copies.", no_file));
		assert_eq!(answer["text"], json!("C passes copies."));
		let (answer, _) = answered(typed_under(&explain, "/answer     int t = *a;\n    *a = *b;", no_file));
		assert_eq!(answer["text"], json!("    int t = *a;\n    *a = *b;"), "pasted lines keep their indentation");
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

		let plan = json!({ "kind": "plan", "title": "Update CSE 21", "items": [{ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" }] });
		let mut card = approval_card(&plan, "Quigley");
		card.as_obj_mut().unwrap().insert("id", "plan_1");
		let approval = parse_approval(&card).unwrap();
		assert_eq!(approval_text(&approval), "Update CSE 21\n  Add HW 7: Due Friday\nApprove it? Type y or n.", "a plan is approved, as the window's key says");
	}

	#[test]
	fn a_teacher_that_cannot_take_a_message_is_said_in_the_ask_boxs_words() {
		assert_eq!(not_ready_text(&AgentHealthSummary::default()), None);
		let signed_out = AgentHealthSummary { askable: false, title: Some("Sign in to Claude Code to start.".into()), fix: Some(SetupFix::SignIn), ..AgentHealthSummary::default() };
		assert_eq!(not_ready_text(&signed_out).as_deref(), Some("Sign in to Claude Code to start.\nOpen godspeed to sign in.\nThen press Enter here to send it."));
		let old = AgentHealthSummary { askable: false, title: Some("Claude Code needs an update.".into()), fix: Some(SetupFix::Update), ..AgentHealthSummary::default() };
		assert_eq!(not_ready_text(&old).as_deref(), Some("Claude Code needs an update.\nOpen godspeed to set it up.\nThen press Enter here to send it."));
		assert_eq!(not_ready_text(&AgentHealthSummary { askable: true, ..signed_out }), None, "while a check runs the line goes, as in the Ask box");
	}

	#[test]
	fn a_message_sent_elsewhere_names_where_keeps_every_word_and_names_its_files_on_a_line() {
		let long = "Why does swap need pointers when C passes every argument by value, even an array's address?";
		assert_eq!(sent_text(SentFrom::Window, long, &[]), format!("You, in godspeed: {long}"), "never cut: the terminal wraps it");
		assert_eq!(sent_text(SentFrom::Terminal(2), "And arrays?", &[]), "You, in another terminal: And arrays?");
		let pdf = LearnerFile::Pdf { name: "notes.pdf".into(), path: "/n.pdf".into() };
		let picture = LearnerFile::Picture(Arc::from(&b"png"[..]));
		assert_eq!(sent_text(SentFrom::Window, "Look at this", &[pdf.clone(), picture.clone()]), "You, in godspeed: Look at this\nSent with notes.pdf and a picture.");
		assert_eq!(sent_text(SentFrom::Window, "", &[pdf, picture.clone(), picture]), "You, in godspeed, sent notes.pdf and 2 pictures.");
	}

	#[test]
	fn a_closed_problem_is_not_printed_again() {
		let posed = PosedProblem { tool_call_id: "p1".into(), statement: "Prove it.".into(), piece: None, choices: None, figure: None, closed: true };
		assert_eq!(item_text(&RecordItem::Problem(Box::new(posed))), None);
	}

	#[test]
	fn an_answer_given_elsewhere_prints_as_the_window_shows_it_with_a_picks_number_and_its_verdict() {
		let card = |given: Option<&str>, dont_know, verdict| AnsweredRecord { tool_call_id: "q".into(), question: "Which holds an address?".into(), details: None, options: vec!["An int".into(), "A pointer".into()], is_choice: true, is_code: false, own_words: None, given_text: given.map(Into::into), dont_know, verdict, right_text: Some("A pointer".into()), thinking: None, files: Vec::new(), more: None };
		let picked = json!({ "answers": [{ "index": 2, "label": "A pointer" }] });
		assert_eq!(answered_text(SentFrom::Window, &picked, &card(Some("A pointer"), false, Some(Verdict::Right))), "You answered in godspeed: 2. A pointer\nRight.");
		let wrong = json!({ "answers": [{ "index": 1, "label": "An int" }] });
		assert_eq!(answered_text(SentFrom::Terminal(3), &wrong, &card(Some("An int"), false, Some(Verdict::Wrong))), "You answered in another terminal: 1. An int\nWrong. The answer: A pointer");
		assert_eq!(answered_text(SentFrom::Window, &json!({ "dontKnow": true }), &card(None, true, Some(Verdict::DidntKnow))), "You answered in godspeed: I don't know\nDidn't know. The answer: A pointer");
		assert_eq!(answered_text(SentFrom::Window, &wrong, &card(Some("An int"), false, None)), "You answered in godspeed: 1. An int\nThe answer: A pointer", "a missed prediction");
		let and_words = json!({ "answers": [{ "index": 1, "label": "An int" }], "other": "only sometimes" });
		assert_eq!(answered_text(SentFrom::Window, &and_words, &AnsweredRecord { own_words: Some("only sometimes".into()), right_text: None, ..card(Some("An int"), false, None) }), "You answered in godspeed: 1. An int, only sometimes");
		let written = AnsweredRecord { is_choice: false, options: Vec::new(), right_text: None, ..card(Some("It holds an address."), false, None) };
		assert_eq!(answered_text(SentFrom::Window, &json!({ "text": "It holds an address." }), &written), "You answered in godspeed: It holds an address.", "the teacher's grade comes in its words");
	}

	#[test]
	fn a_colon_at_the_end_of_a_message_still_coming_waits() {
		for (words, settled) in [("Try this one:", "Try this one"), ("**Try this one:**", "**Try this one"), ("Essaie :", "Essaie"), ("试试这个：", "试试这个"), ("Note: it stops", "Note: it stops"), ("It holds.", "It holds."), ("", "")] {
			assert_eq!(settled_words(words), settled);
		}
	}

	#[test]
	fn a_streaming_message_prints_only_its_new_end() {
		assert_eq!(stream_step("", "A poin"), "A poin");
		assert_eq!(stream_step("A poin", "A pointer holds"), "ter holds");
		assert_eq!(stream_step("A pointer", "A pointer"), "");
		assert_eq!(stream_step("A pointer", "The pointer"), "\nThe pointer", "a changed beginning starts over on a new line");
	}
}
