//! The lesson's words, ports of today's lesson models: the wait's sentence (`deskHead` in
//! wait-model.ts), the verdict's word (answered-card.tsx), the line naming the right choice
//! (`answerWasLine` in answered-card-model.ts) and the line of what comes next (`stopLine` and
//! the last topic's line in turn-next-model.ts). Pure.

use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;

/// "Quigley is reading your answer.": the wait's one sentence, for why the teacher works. A talk
/// chat's turn has no lesson wait, and reads as a lesson's default.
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
		TurnCause::Next | TurnCause::Job | TurnCause::Talk => "is writing the next step.",
	};
	format!("{teacher} {doing}")
}

/// How an answer went, in today's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
	Right,
	Wrong,
	/// "I don't know" answered it.
	DidntKnow,
}

impl Verdict {
	pub(crate) fn word(self) -> &'static str {
		match self {
			Verdict::Right => "Right",
			Verdict::Wrong => "Wrong",
			Verdict::DidntKnow => "Didn't know",
		}
	}
}

/// How a problem ended, as the teacher's `conclude` said. A discarded problem is not one: the
/// learner set it aside, and the column says so on its own line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
	Solved,
	SolvedWithHints,
	MovedOn,
	Surrendered,
}

impl Outcome {
	pub(crate) fn parse(saved: &str) -> Option<Self> {
		match saved {
			"solved" => Some(Outcome::Solved),
			"solvedWithHints" => Some(Outcome::SolvedWithHints),
			"movedOn" => Some(Outcome::MovedOn),
			"surrendered" => Some(Outcome::Surrendered),
			_ => None,
		}
	}

	/// The export's words for it (`outcome_label` in session_markdown.rs).
	pub(crate) fn word(self) -> &'static str {
		match self {
			Outcome::Solved => "Solved",
			Outcome::SolvedWithHints => "Solved with hints",
			Outcome::MovedOn => "Moved on",
			Outcome::Surrendered => "Surrendered",
		}
	}

	pub(crate) fn solved(self) -> bool {
		matches!(self, Outcome::Solved | Outcome::SolvedWithHints)
	}
}

/// The quiet line where the learner discarded a problem: "Problem 3 discarded".
pub(crate) fn discarded_line(number: Option<&str>) -> String {
	number.map_or_else(|| "Problem discarded".to_owned(), |n| format!("Problem {n} discarded"))
}

/// A choice's letter, from its place in the order the learner saw.
pub(crate) fn letter(at: usize) -> char {
	u8::try_from(at).ok().and_then(|at| b'A'.checked_add(at)).map_or('?', char::from)
}

/// "The answer was C, About 9%.": the right choices by their place and words. None when no choice
/// is right.
pub(crate) fn answer_was(right: &[(usize, &str)]) -> Option<String> {
	if right.is_empty() {
		return None;
	}
	let letters: Vec<String> = right.iter().map(|(at, _)| letter(*at).to_string()).collect();
	let labels: Vec<&str> = right.iter().map(|(_, label)| *label).collect();
	Some(format!("The answer was {}, {}.", letters.join(" and "), labels.join(" and ")))
}

/// What a topic stop says is next: "Base rates is next."
pub(crate) fn stop_line(next: &str) -> String {
	format!("{next} is next.")
}

/// The line at the last topic's stop, with "Done for today" as its key.
pub(crate) const LAST_TOPIC: &str = "That was the last topic.";
pub(crate) const DONE_FOR_TODAY: &str = "Done for today";

/// The go-ahead key's words in Your turn (`goAheadLabel` in chat-helpers.ts), or None. Once the
/// teacher has spoken, a lesson with a problem list starts its first problem not done and Study
/// continues; the other kinds ask for the next problem once one was posed. An open problem has
/// none: the server refuses to move on until it is answered or discarded.
pub(crate) fn go_ahead(kind: ChatKind, (problem_list, next_problem): (bool, Option<&str>), teacher_spoke: bool, (posed_problem, problem_open): (bool, bool)) -> Option<String> {
	if problem_open {
		return None;
	}
	if problem_list {
		return next_problem.filter(|_| teacher_spoke).map(start_problem);
	}
	if kind == ChatKind::Study {
		return teacher_spoke.then(|| "Continue".to_owned());
	}
	posed_problem.then(|| "Next problem".to_owned())
}

/// "Start problem 3", or "Start Ex. 4" when the assignment names it so.
pub(crate) fn start_problem(number: &str) -> String {
	if number.starts_with(|c: char| c.is_ascii_digit()) { format!("Start problem {number}") } else { format!("Start {number}") }
}

/// What one Esc does in a lesson when nothing is open (`escAbortTarget` in chat-helpers.ts).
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
	fn the_wait_says_what_the_teacher_does_in_its_name() {
		assert_eq!(wait_sentence("Quigley", TurnCause::Answer, false), "Quigley is reading your answer.");
		assert_eq!(wait_sentence("Ada", TurnCause::First, false), "Ada is getting your first step ready.");
		assert_eq!(wait_sentence("Ada", TurnCause::Message, false), "Ada is reading your message.");
		assert_eq!(wait_sentence("Ada", TurnCause::Message, true), "Ada is working on it.");
		assert_eq!(wait_sentence("Ada", TurnCause::Hint, false), "Ada is writing a hint.");
		assert_eq!(wait_sentence("Ada", TurnCause::Simpler, false), "Ada is explaining it more simply.");
		assert_eq!(wait_sentence("Ada", TurnCause::Next, false), "Ada is writing the next step.");
		assert_eq!(wait_sentence("Ada", TurnCause::Job, false), "Ada is writing the next step.");
		assert_eq!(wait_sentence("Ada", TurnCause::Retry, false), "Ada is trying again.");
	}

	#[test]
	fn the_answer_line_names_each_right_choice_by_letter_and_words() {
		assert_eq!(answer_was(&[(2, "About 9%")]).as_deref(), Some("The answer was C, About 9%."));
		assert_eq!(answer_was(&[(0, "x"), (3, "y")]).as_deref(), Some("The answer was A and D, x and y."));
		assert_eq!(answer_was(&[]), None);
		assert_eq!([letter(0), letter(25)], ['A', 'Z']);
	}

	#[test]
	fn a_conclude_reads_its_outcome_and_a_discard_names_its_problem() {
		assert_eq!(Outcome::parse("solvedWithHints").map(Outcome::word), Some("Solved with hints"));
		assert_eq!(Outcome::parse("dismissed"), None, "a discard has its own line");
		assert!(Outcome::SolvedWithHints.solved() && !Outcome::MovedOn.solved());
		assert_eq!((discarded_line(Some("3")), discarded_line(None)), ("Problem 3 discarded".to_owned(), "Problem discarded".to_owned()));
	}

	#[test]
	fn verdicts_and_stops_use_todays_words() {
		assert_eq!([Verdict::Right.word(), Verdict::Wrong.word(), Verdict::DidntKnow.word()], ["Right", "Wrong", "Didn't know"]);
		assert_eq!(stop_line("Base rates"), "Base rates is next.");
	}

	#[test]
	fn the_go_ahead_starts_the_next_problem_continues_a_study_or_asks_for_the_next_problem() {
		assert_eq!(go_ahead(ChatKind::Homework, (true, Some("3")), true, (false, false)).as_deref(), Some("Start problem 3"));
		assert_eq!(go_ahead(ChatKind::Homework, (true, Some("Ex. 4")), true, (false, false)).as_deref(), Some("Start Ex. 4"));
		assert_eq!(go_ahead(ChatKind::Homework, (true, None), true, (true, false)), None, "every problem done");
		assert_eq!(go_ahead(ChatKind::Homework, (true, Some("1")), false, (false, false)), None, "before the teacher spoke");
		assert_eq!(go_ahead(ChatKind::Study, (false, None), true, (false, false)).as_deref(), Some("Continue"));
		assert_eq!(go_ahead(ChatKind::Practice, (false, None), true, (true, false)).as_deref(), Some("Next problem"));
		assert_eq!(go_ahead(ChatKind::Practice, (false, None), true, (false, false)), None);
		assert_eq!(go_ahead(ChatKind::Homework, (true, Some("1")), true, (true, true)), None, "problem 1 is open");
		assert_eq!(go_ahead(ChatKind::Study, (false, None), true, (true, true)), None, "a study's problem is open");
		assert_eq!(go_ahead(ChatKind::Practice, (false, None), true, (true, true)), None, "a practice problem is open");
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
