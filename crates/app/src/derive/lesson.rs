//! The lesson's words: the wait's sentence, the verdict's word, the line naming the right choice
//! and the line of what comes next. Pure.

use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;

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

/// What an Idea sends: its line, naming the open problem (`open_problem_name`) when one is, so
/// "Draw it" draws the problem he works on and not something from earlier ("Draw it for problem 3").
pub(crate) fn idea_words(line: &str, open_problem: Option<&str>) -> String {
	// "Quiz me" reads as quizzing on a problem; the others are done for it.
	let joiner = if line == "Quiz me" { "on" } else { "for" };
	open_problem.map_or_else(|| line.to_owned(), |name| format!("{line} {joiner} {name}"))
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

/// The go-ahead key's words in Your turn, or None. Once the
/// teacher has spoken, a lesson with a problem list starts its first problem not done, a running
/// plan continues, and practice asks for the next problem once one was posed. A plain chat has no
/// Continue key. An open problem has none: the server refuses to move on until it is answered or
/// discarded.
pub(crate) fn go_ahead(
	kind: ChatKind,
	plan_running: bool,
	(problem_list, next_problem): (bool, Option<&str>),
	teacher_spoke: bool,
	(posed_problem, problem_open): (bool, bool),
) -> Option<String> {
	if problem_open {
		return None;
	}
	if problem_list {
		return next_problem.filter(|_| teacher_spoke).map(start_problem);
	}
	if kind == ChatKind::Chat {
		return (plan_running && teacher_spoke).then(|| "Continue".to_owned());
	}
	posed_problem.then(|| "Next problem".to_owned())
}

/// "Start problem 3", or "Start Ex. 4" when the assignment names it so.
pub(crate) fn start_problem(number: &str) -> String {
	format!("Start {}", problem_name(number))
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
		assert_eq!(answer_was(&[]), None);
		assert_eq!([letter(0), letter(25)], ['A', 'Z']);
	}

	#[test]
	fn an_idea_names_the_open_problem() {
		let name = |number, warm_up| open_problem_name(number, warm_up);
		assert_eq!(idea_words("Draw it", Some(&name(Some("3"), false))), "Draw it for problem 3");
		assert_eq!(idea_words("Draw it", Some(&name(Some("Ex. 4"), false))), "Draw it for Ex. 4");
		assert_eq!(idea_words("Draw it", Some(&name(None, true))), "Draw it for the warm-up");
		assert_eq!(idea_words("Draw it", Some(&name(None, false))), "Draw it for the open problem");
		assert_eq!(idea_words("Quiz me", Some(&name(Some("3"), false))), "Quiz me on problem 3");
		assert_eq!(idea_words("Quiz me", None), "Quiz me");
	}

	#[test]
	fn a_discard_names_its_problem_as_start_does() {
		assert_eq!([discarded_line(Some("3")), discarded_line(Some("Ex. 4")), discarded_line(None)], ["Problem 3 discarded", "Ex. 4 discarded", "Problem discarded"]);
	}

	#[test]
	fn verdicts_and_stops_use_todays_words() {
		assert_eq!([Verdict::Right.word(), Verdict::Wrong.word(), Verdict::DidntKnow.word(), Verdict::Skipped.word()], ["Right", "Wrong", "Didn't know", "Skipped"]);
		assert_eq!(stop_line("Base rates"), "Base rates is next.");
	}

	#[test]
	fn the_go_ahead_starts_the_next_problem_continues_a_running_plan_or_asks_for_the_next_problem() {
		assert_eq!(go_ahead(ChatKind::Homework, false, (true, Some("3")), true, (false, false)).as_deref(), Some("Start problem 3"));
		assert_eq!(go_ahead(ChatKind::Homework, false, (true, Some("Ex. 4")), true, (false, false)).as_deref(), Some("Start Ex. 4"));
		assert_eq!(go_ahead(ChatKind::Homework, false, (true, None), true, (true, false)), None, "every problem done");
		assert_eq!(go_ahead(ChatKind::Homework, false, (true, Some("1")), false, (false, false)), None, "before the teacher spoke");
		assert_eq!(go_ahead(ChatKind::Chat, true, (false, None), true, (false, false)).as_deref(), Some("Continue"));
		assert_eq!(go_ahead(ChatKind::Chat, false, (false, None), true, (false, false)), None, "plain chat never shows Continue");
		assert_eq!(go_ahead(ChatKind::Chat, false, (false, None), true, (true, false)), None, "plain chat never shows Next problem");
		assert_eq!(go_ahead(ChatKind::Practice, false, (false, None), true, (true, false)).as_deref(), Some("Next problem"));
		assert_eq!(go_ahead(ChatKind::Practice, false, (false, None), true, (false, false)), None);
		assert_eq!(go_ahead(ChatKind::Homework, false, (true, Some("1")), true, (true, true)), None, "problem 1 is open");
		assert_eq!(go_ahead(ChatKind::Chat, true, (false, None), true, (true, true)), None, "a lesson's problem is open");
		assert_eq!(go_ahead(ChatKind::Practice, false, (false, None), true, (true, true)), None, "a practice problem is open");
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
