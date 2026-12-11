//! Why a session's turn runs, which the desk's head sentence words: decided from the turn's input
//! and the record it lands on.

use gs_json::Json;

use crate::contracts::ideas::IdeaPick;
use crate::messages::input_events::{ChatInput, TurnInput};
use crate::messages::native_messages::active_problem_of;
use crate::messages::role::{Role, is_custom};
use crate::session::problem_testing::TEST_PASSED;

/// The causes by name, in `TurnCause` order.
const TURN_CAUSES: [&str; 10] = ["first", "answer", "message", "hint", "simpler", "next", "retry", "open_problem", "job", "test"];

/// The line the hint key sends.
pub const HINT_LINE: &str = "Give me a hint";

/// The line the simpler key sends.
pub const SIMPLER_LINE: &str = "Explain it simpler";

/// The line the "I don't know" key sends under an open problem (the window's `DONT_KNOW`): the
/// teacher writes the next step.
pub const DONT_KNOW: &str = "I don't know";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnCause {
	/// The teacher has written nothing in the lesson yet.
	First,
	/// An answer to a question.
	Answer,
	/// A message, a side question or a steer he typed. Under an open problem it can be his work or
	/// a question, which godspeed does not guess.
	Message,
	/// The hint key, under an open problem or a waiting question.
	Hint,
	/// The simpler key, under an open problem or a waiting question.
	Simpler,
	/// The go-ahead between problems, or "I don't know" under one.
	Next,
	/// Try again.
	Retry,
	/// A homework problem he picked.
	OpenProblem,
	/// A finished job woke the lesson.
	Job,
	/// The learner's work passed its problem's test, which woke the chat.
	Test,
}

impl TurnCause {
	pub fn name(self) -> &'static str {
		TURN_CAUSES[self as usize]
	}

	/// Parses a serialized cause name from `TURN_CAUSES` back into its `TurnCause`.
	pub fn parse(raw: &str) -> Option<TurnCause> {
		let all = [
			TurnCause::First,
			TurnCause::Answer,
			TurnCause::Message,
			TurnCause::Hint,
			TurnCause::Simpler,
			TurnCause::Next,
			TurnCause::Retry,
			TurnCause::OpenProblem,
			TurnCause::Job,
			TurnCause::Test,
		];
		TURN_CAUSES.iter().position(|&name| name == raw).map(|index| all[index])
	}
}

/// The cause of a turn with `input` on a record whose messages before it are `messages`.
pub fn turn_cause(input: &TurnInput, messages: &[Json]) -> TurnCause {
	let taught = messages.iter().any(|m| Role::Assistant.is(m));
	match input {
		TurnInput::Chat(ChatInput::Continue) => TurnCause::Retry,
		_ if !taught => TurnCause::First,
		TurnInput::Steers(steers) if steers.iter().any(|s| Role::User.is(s)) => TurnCause::Message,
		// His own save made it pass, so the turn is his: unlike a job's, its permission questions wait for him.
		TurnInput::Steers(steers) if steers.iter().any(|s| is_custom(s, TEST_PASSED)) => TurnCause::Test,
		TurnInput::Steers(_) => TurnCause::Job,
		TurnInput::Chat(ChatInput::Text { text, about: None, .. }) if active_problem_of(messages).is_some() => match text.as_str() {
			DONT_KNOW => TurnCause::Next,
			line => help_or_message(line),
		},
		// The ways a line goes under a waiting question: a side question, or about the opener or a question from earlier.
		TurnInput::Chat(ChatInput::Side { text, .. } | ChatInput::Text { text, about: Some(_), .. }) => help_or_message(text),
		TurnInput::Chat(ChatInput::Text { .. } | ChatInput::Idea { .. }) => TurnCause::Message,
		TurnInput::Chat(ChatInput::Answer { .. } | ChatInput::OpenerAnswer { .. }) => TurnCause::Answer,
		TurnInput::Chat(ChatInput::Next) => TurnCause::Next,
		TurnInput::Chat(ChatInput::Open { .. }) => TurnCause::OpenProblem,
	}
}

/// Whether the learner started the turn with `input` by asking: a line they typed, or Note this.
/// Only then does a note the teacher marks `asked` count. A key's fixed line, another pick, an
/// answer, a go-ahead, Try again and a job's result are not asks.
pub fn learner_asks(input: &TurnInput) -> bool {
	match input {
		TurnInput::Chat(ChatInput::Text { text, .. } | ChatInput::Side { text, .. }) => ![HINT_LINE, SIMPLER_LINE, DONT_KNOW].contains(&text.as_str()),
		TurnInput::Chat(ChatInput::Idea { pick, .. }) => *pick == IdeaPick::NoteThis,
		TurnInput::Chat(_) => false,
		TurnInput::Steers(steers) => steers.iter().any(|s| Role::User.is(s)),
	}
}

/// A help key's cause by the line it sent; any other line is a message.
fn help_or_message(line: &str) -> TurnCause {
	match line {
		HINT_LINE => TurnCause::Hint,
		SIMPLER_LINE => TurnCause::Simpler,
		_ => TurnCause::Message,
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::contracts::ideas::IdeaOn;
	use crate::messages::input_events::About;

	fn taught() -> Vec<Json> {
		vec![json!({ "role": "user", "content": "Pointers", "timestamp": 1 }), json!({ "role": "assistant", "content": [{ "type": "text", "text": "Hi." }], "timestamp": 2 })]
	}

	fn text(text: &str) -> TurnInput {
		TurnInput::Chat(ChatInput::Text { text: text.to_owned(), attachments: None, about: None })
	}

	#[test]
	fn each_name_is_its_cause_s() {
		let all = [TurnCause::First, TurnCause::Answer, TurnCause::Message, TurnCause::Hint, TurnCause::Simpler, TurnCause::Next, TurnCause::Retry, TurnCause::OpenProblem, TurnCause::Job, TurnCause::Test];
		assert_eq!(all.map(TurnCause::name), TURN_CAUSES);
		for cause in all {
			assert_eq!(TurnCause::parse(cause.name()), Some(cause));
		}
		assert_eq!(TurnCause::parse("talk"), None);
		assert_eq!(TurnCause::parse("open-problem"), None);
		assert_eq!(TurnCause::parse("unknown"), None);
	}

	#[test]
	fn each_input_has_its_cause() {
		let taught = taught();
		assert_eq!(turn_cause(&text("Pointers"), &[]), TurnCause::First);
		assert_eq!(turn_cause(&TurnInput::Steers(vec![json!({ "role": "custom", "customType": "probe-handoff" })]), &[]), TurnCause::First);
		assert_eq!(turn_cause(&text("Why?"), &taught), TurnCause::Message);
		assert_eq!(turn_cause(&TurnInput::Chat(ChatInput::Side { text: "Why?".to_owned(), attachments: None }), &taught), TurnCause::Message);
		let answer = TurnInput::Chat(ChatInput::Answer { tool_call_id: "q1".to_owned(), answer: json!({}), attachments: None });
		assert_eq!(turn_cause(&answer, &taught), TurnCause::Answer);
		assert_eq!(turn_cause(&TurnInput::Chat(ChatInput::OpenerAnswer { topic_done_call_id: "t1".to_owned(), answer: None }), &taught), TurnCause::Answer);
		assert_eq!(turn_cause(&TurnInput::Chat(ChatInput::Next), &taught), TurnCause::Next);
		assert_eq!(turn_cause(&TurnInput::Chat(ChatInput::Open { number: "2b".to_owned() }), &taught), TurnCause::OpenProblem);
		assert_eq!(turn_cause(&TurnInput::Chat(ChatInput::Continue), &[]), TurnCause::Retry, "Try again after a first reply that failed");
		assert_eq!(turn_cause(&TurnInput::Steers(vec![json!({ "id": "s1", "role": "user", "content": "Focus on malloc" })]), &taught), TurnCause::Message);
		assert_eq!(turn_cause(&TurnInput::Steers(vec![json!({ "id": "steer_job_1", "role": "custom", "customType": "subagent-steer" })]), &taught), TurnCause::Job);
		let passed = json!({ "id": "steer_test_p1", "role": "custom", "customType": "test-passed" });
		assert_eq!(turn_cause(&TurnInput::Steers(vec![json!({ "id": "steer_job_1", "role": "custom", "customType": "subagent-steer" }), passed]), &taught), TurnCause::Test);
	}

	#[test]
	fn a_help_key_has_its_own_cause_and_anything_typed_is_a_message() {
		let mut posed = taught();
		posed.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "Sum 1 to n." } }], "timestamp": 3 }));
		posed.push(json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "content": [], "isError": false, "timestamp": 3 }));
		assert_eq!(turn_cause(&text("n(n+1)/2"), &posed), TurnCause::Message, "work");
		assert_eq!(turn_cause(&text("Can we do another topic?"), &posed), TurnCause::Message, "not work");
		assert_eq!(turn_cause(&text("Give me a hint"), &posed), TurnCause::Hint);
		assert_eq!(turn_cause(&text("Explain it simpler"), &posed), TurnCause::Simpler);
		assert_eq!(turn_cause(&text(DONT_KNOW), &posed), TurnCause::Next, "the teacher writes the next step");
		assert_eq!(turn_cause(&text(DONT_KNOW), &taught()), TurnCause::Message, "with no problem open it is a message");
		assert_eq!(turn_cause(&text("Give me a hint"), &taught()), TurnCause::Message, "so is a help line typed with nothing waiting");
		let side = |text: &str| TurnInput::Chat(ChatInput::Side { text: text.to_owned(), attachments: None });
		assert_eq!(turn_cause(&side("Give me a hint"), &taught()), TurnCause::Hint, "under a waiting question");
		assert_eq!(turn_cause(&side("Why is it 3?"), &taught()), TurnCause::Message);
		let about = TurnInput::Chat(ChatInput::Text { text: "Explain it simpler".to_owned(), attachments: None, about: Some(About::Opener("t1".to_owned())) });
		assert_eq!(turn_cause(&about, &taught()), TurnCause::Simpler, "about the opener");
		posed.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": 4 }));
		posed.push(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "content": [], "isError": false, "timestamp": 4 }));
		assert_eq!(turn_cause(&text("Next?"), &posed), TurnCause::Message, "concluded");
	}

	#[test]
	fn only_a_typed_line_or_note_this_is_the_learner_asking() {
		let idea = |pick| TurnInput::Chat(ChatInput::Idea { pick, on: IdeaOn::Chat("Sets".to_owned()) });
		assert!(learner_asks(&text("Note how sets work")), "a typed line");
		assert!(learner_asks(&TurnInput::Chat(ChatInput::Side { text: "Note this one".to_owned(), attachments: None })), "a line typed under a question");
		assert!(learner_asks(&TurnInput::Steers(vec![json!({ "id": "s1", "role": "user", "content": "Note it" })])), "a line typed while the teacher wrote");
		assert!(learner_asks(&idea(IdeaPick::NoteThis)), "Note this");
		assert!(!learner_asks(&idea(IdeaPick::QuizMe)), "another pick");
		assert!(!learner_asks(&text(HINT_LINE)) && !learner_asks(&text(DONT_KNOW)), "a key's line");
		assert!(!learner_asks(&TurnInput::Chat(ChatInput::Next)), "Keep going");
		assert!(!learner_asks(&TurnInput::Chat(ChatInput::Continue)), "Try again");
		assert!(!learner_asks(&TurnInput::Chat(ChatInput::Answer { tool_call_id: "q1".to_owned(), answer: json!({}), attachments: None })), "an answer");
		assert!(!learner_asks(&TurnInput::Steers(vec![json!({ "id": "steer_job_1", "role": "custom", "customType": "subagent-steer" })])), "a job's result");
	}
}
