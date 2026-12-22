//! The lesson's words: the wait's sentence, the verdict's word, the line naming the right choice,
//! the line of what comes next and the line naming a folder chat's folder. Pure.

use std::path::Path;

use gs_core::contracts::chat::ChatKind;
use gs_core::messages::chat_record::chat_title_matches_space;
use gs_core::session::question_core::choice_letter;
use gs_core::session::turn_cause::TurnCause;

/// Whether a spaced chat's header or top-bar crumb should omit its title (either because the new
/// space is still unnamed or because the chat title duplicates the space name).
pub(crate) fn hide_duplicate_chat_title(chat_title: &str, space_name: &str, space_unnamed: bool) -> bool {
	space_unnamed || chat_title_matches_space(chat_title, space_name)
}

/// "In the cse29 folder": the line under a chat begun in a terminal, naming its folder by its
/// last name.
pub(crate) fn folder_line(folder: &str) -> String {
	let name = Path::new(folder).file_name().map_or_else(|| folder.into(), |name| name.to_string_lossy());
	format!("In the {name} folder")
}

/// "Quigley is reading your answer.": the wait's one sentence, for why the teacher works.
pub(crate) fn wait_sentence(teacher: &str, cause: TurnCause, has_steps: bool) -> String {
	let doing = match cause {
		TurnCause::First => "is getting your first step ready.",
		TurnCause::Answer => "is reading your answer.",
		TurnCause::Message if has_steps => "is working on it.",
		TurnCause::Message => "is reading your message.",
		TurnCause::Hint => "is writing a hint.",
		TurnCause::Simpler => "is explaining it more simply.",
		TurnCause::Retry => "is trying again.",
		TurnCause::OpenProblem => "is getting the problem ready.",
		TurnCause::Next | TurnCause::Job => "is writing the next step.",
		TurnCause::Test => "is reading your test result.",
	};
	format!("{teacher} {doing}")
}

/// How an answer went, in today's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
	Right,
	Partial,
	Wrong,
	/// "I don't know" answered it.
	DidntKnow,
	/// The learner moved past an ignorable check without answering.
	Skipped,
}

impl Verdict {
	pub(crate) fn word(self) -> &'static str {
		match self {
			Verdict::Right => "Right",
			Verdict::Partial => "Partly right",
			Verdict::Wrong => "Wrong",
			Verdict::DidntKnow => "Didn't know",
			Verdict::Skipped => "Skipped",
		}
	}
}

/// The quiet line where the learner discarded a problem: "Problem 3 discarded", "Ex. 4 discarded".
pub(crate) fn discarded_line(number: Option<&str>) -> String {
	format!("{} discarded", number.map_or_else(|| "Problem".to_owned(), capital_problem_name))
}

/// The tag on a warm-up's card: a problem the teacher poses in a lesson with a problem list that
/// is not one of the listed problems.
pub(crate) const WARM_UP: &str = "Warm-up";

/// Whether the open problem is a warm-up: one with no number in a lesson that works through a
/// problem list.
pub(crate) fn is_warm_up(number: Option<&str>, listed: bool) -> bool {
	number.is_none() && listed
}

/// The open problem in a sentence: by its number, as "the warm-up" when it is one, else as "the
/// open problem".
pub(crate) fn open_problem_name(number: Option<&str>, warm_up: bool) -> String {
	match number {
		Some(number) => problem_name(number),
		None if warm_up => "the warm-up".to_owned(),
		None => "the open problem".to_owned(),
	}
}

/// A problem by its number as the assignment writes it: "problem 3", or "Ex. 4" when the
/// assignment names it so.
fn problem_name(number: &str) -> String {
	if number.starts_with(|c: char| c.is_ascii_digit()) { format!("problem {number}") } else { number.to_owned() }
}

/// `problem_name` at the start of a line: "Problem 3".
fn capital_problem_name(number: &str) -> String {
	let name = problem_name(number);
	let mut chars = name.chars();
	chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// What stands before the right answer on a judged check.
pub(crate) const ANSWER_WAS: &str = "The answer was";

/// "The answer was C, About 9%.": the right choices by their place and words, with one mark at the
/// end whether or not a choice ends in its own. None when no choice is right.
pub(crate) fn answer_was(right: &[(usize, &str)]) -> Option<String> {
	if right.is_empty() {
		return None;
	}
	let letters: Vec<String> = right.iter().map(|(at, _)| choice_letter(*at).to_string()).collect();
	let labels: Vec<&str> = right
		.iter()
		.map(|(_, label)| label.trim())
		.map(|label| label.strip_suffix('.').filter(|rest| !rest.ends_with('.')).unwrap_or(label))
		.collect();
	let words = labels.join(" and ");
	let stop = if words.ends_with(['.', '?', '!', '…']) { "" } else { "." };
	Some(format!("{ANSWER_WAS} {}, {words}{stop}", letters.join(" and ")))
}

/// The line at the last topic's stop, the lesson's end mark.
pub(crate) const LAST_TOPIC: &str = "That was the last topic.";

/// The go-ahead key's words in Your turn, or None. The lesson waits only after a problem the
/// learner gave up, while they read its solution, or discarded: a running plan continues, and
/// practice asks for the next problem. A lesson with a problem list has none, since its rows
/// open the next problem, and neither has a plain chat or an open problem.
pub(crate) fn go_ahead(kind: ChatKind, plan_running: bool, problem_list: bool, (after_give_up, problem_open): (bool, bool)) -> Option<&'static str> {
	if problem_open || problem_list || !after_give_up {
		return None;
	}
	match kind {
		ChatKind::Chat => plan_running.then_some("Continue"),
		_ => Some("Next problem"),
	}
}

/// What one Esc does in a lesson when nothing is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EscTarget {
	/// Stops the running reply at once; what it wrote stays.
	StopReply,
	/// Asks first: "Skip this question?"
	SkipQuestion,
	/// Asks first: "Discard this problem?"
	DiscardProblem,
}

/// A waiting question comes first, while the reply runs its stop does; then an open problem,
/// then the running reply.
pub(crate) fn esc_target(waiting_question: bool, open_problem: bool, busy: bool) -> Option<EscTarget> {
	if waiting_question {
		return Some(if busy { EscTarget::StopReply } else { EscTarget::SkipQuestion });
	}
	if open_problem {
		return Some(EscTarget::DiscardProblem);
	}
	busy.then_some(EscTarget::StopReply)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_folder_chat_names_its_folder_by_its_last_name() {
		assert_eq!(folder_line("/Users/ada/code/cse29"), "In the cse29 folder");
		assert_eq!(folder_line("/Users/ada/code/cse29/"), "In the cse29 folder");
	}

	#[test]
	fn the_wait_says_what_the_teacher_does_in_its_name() {
		assert_eq!(wait_sentence("Quigley", TurnCause::Answer, false), "Quigley is reading your answer.");
		assert_eq!(wait_sentence("Ada", TurnCause::First, false), "Ada is getting your first step ready.");
		assert_eq!(wait_sentence("Ada", TurnCause::Message, false), "Ada is reading your message.");
		assert_eq!(wait_sentence("Ada", TurnCause::Message, true), "Ada is working on it.");
		assert_eq!(wait_sentence("Ada", TurnCause::Hint, false), "Ada is writing a hint.");
		assert_eq!(wait_sentence("Ada", TurnCause::Simpler, false), "Ada is explaining it more simply.");
		assert_eq!(wait_sentence("Ada", TurnCause::Next, false), "Ada is writing the next step.");
		assert_eq!(wait_sentence("Ada", TurnCause::Job, false), "Ada is writing the next step.");
		assert_eq!(wait_sentence("Ada", TurnCause::Test, false), "Ada is reading your test result.");
		assert_eq!(wait_sentence("Ada", TurnCause::Retry, false), "Ada is trying again.");
	}

	#[test]
	fn the_answer_line_names_each_right_choice_by_letter_and_words() {
		assert_eq!(answer_was(&[(2, "About 9%")]).as_deref(), Some("The answer was C, About 9%."));
		assert_eq!(answer_was(&[(0, "x"), (3, "y")]).as_deref(), Some("The answer was A and D, x and y."));
		assert_eq!(answer_was(&[(2, "It halves.")]).as_deref(), Some("The answer was C, It halves."));
		assert_eq!(answer_was(&[(0, "It halves."), (1, "It doubles.")]).as_deref(), Some("The answer was A and B, It halves and It doubles."));
		assert_eq!(answer_was(&[(1, "Is it even?")]).as_deref(), Some("The answer was B, Is it even?"));
		assert_eq!(answer_was(&[(1, "1, 2, 3...")]).as_deref(), Some("The answer was B, 1, 2, 3..."));
		assert_eq!(answer_was(&[]), None);
	}

	#[test]
	fn the_open_problem_is_named_by_its_number_or_as_the_warm_up() {
		assert_eq!(open_problem_name(Some("3"), false), "problem 3");
		assert_eq!(open_problem_name(Some("Ex. 4"), false), "Ex. 4");
		assert_eq!(open_problem_name(None, true), "the warm-up");
		assert_eq!(open_problem_name(None, false), "the open problem");
	}

	#[test]
	fn a_discard_names_its_problem_as_start_does() {
		assert_eq!([discarded_line(Some("3")), discarded_line(Some("Ex. 4")), discarded_line(None)], ["Problem 3 discarded", "Ex. 4 discarded", "Problem discarded"]);
	}

	#[test]
	fn verdicts_use_todays_words() {
		assert_eq!([Verdict::Right.word(), Verdict::Wrong.word(), Verdict::DidntKnow.word(), Verdict::Skipped.word()], ["Right", "Wrong", "Didn't know", "Skipped"]);
	}

	#[test]
	fn the_go_ahead_waits_only_after_a_problem_given_up() {
		assert_eq!(go_ahead(ChatKind::Practice, false, false, (true, false)), Some("Next problem"));
		assert_eq!(go_ahead(ChatKind::Chat, true, false, (true, false)), Some("Continue"));
		assert_eq!(go_ahead(ChatKind::Practice, false, false, (false, false)), None, "a solved problem goes on in the same reply");
		assert_eq!(go_ahead(ChatKind::Chat, true, false, (false, false)), None, "a running plan goes on by itself");
		assert_eq!(go_ahead(ChatKind::Chat, false, false, (true, false)), None, "plain chat never shows Next problem");
		assert_eq!(go_ahead(ChatKind::Homework, false, true, (true, false)), None, "the problem list's rows open the next one");
		assert_eq!(go_ahead(ChatKind::Practice, false, false, (true, true)), None, "a problem is open");
	}

	#[test]
	fn esc_stops_the_reply_or_asks_before_skipping_a_question_or_discarding_a_problem() {
		assert_eq!(esc_target(true, false, true), Some(EscTarget::StopReply));
		assert_eq!(esc_target(true, true, false), Some(EscTarget::SkipQuestion));
		assert_eq!(esc_target(false, true, true), Some(EscTarget::DiscardProblem));
		assert_eq!(esc_target(false, false, true), Some(EscTarget::StopReply));
		assert_eq!(esc_target(false, false, false), None);
	}
}
