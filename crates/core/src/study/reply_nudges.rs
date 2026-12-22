//! The checks on a Study reply's own words. A list of questions (a reply asks one) is raised once
//! a topic; code is never read. A reply's text has already been shown, so its checks become a note
//! the teacher reads before its next reply (`services::turns::reply_nudges`). A wall of prose right
//! after his own message or a miss is raised once a learner input.

use gs_json::Json;
use markdown::mdast::Node;
use markdown::{Constructs, ParseOptions};

use super::progress::{answer_outcome, is_answer_data};
use crate::messages::role::{Role, is_custom};
use crate::messages::native_messages::is_learner_pick;
use crate::messages::tool_calls;
use crate::session::question_core::is_prediction;

/// What a reply's words are sent back for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nudge {
	QuestionList,
}

impl Nudge {
	/// What the teacher reads before its next reply.
	pub fn note(self) -> &'static str {
		match self {
			Nudge::QuestionList => "a reply holds one question. Keep one, cut the rest; never answer one to make the list shorter.",
		}
	}
}

/// What the teacher reads before its next reply when its notes are about its last one.
pub const LAST_REPLY_LEAD: &str = "About your last reply:";

/// Added to the question list's note while a problem is open.
pub const OPEN_PROBLEM_NOTE: &str = "A problem is open: its parts are already asked; don't list them again.";

/// More plain prose than this after the learner's own message or a miss is sent back once
/// (docs/teaching-methodology.md says why 150).
pub const WALL_WORDS: usize = 150;

/// What the teacher reads before its next reply after one of `words` words of prose.
pub fn wall_note(words: usize) -> String {
	format!("{words} words right after his own message or a miss. One idea in at most four short lines, then his move; give away no more than before.")
}

/// The words of plain prose in a reply: fenced code, display math (`$$`, `\[`) and table rows
/// aside. A word holds a letter or digit.
pub fn prose_words(text: &str) -> usize {
	let mut closing: Option<&str> = None;
	let mut words = 0;
	for line in text.lines().map(str::trim) {
		if let Some(end) = closing {
			if line.contains(end) {
				closing = None;
			}
			continue;
		}
		// Backticks later in the line close the code there, so it is part of a sentence.
		if let Some(fence) = ["```", "~~~"].into_iter().find(|f| line.starts_with(f)).filter(|f| *f == "~~~" || !line.trim_start_matches('`').contains('`')) {
			closing = Some(fence);
			continue;
		}
		if let Some((open, end)) = [("$$", "$$"), ("\\[", "\\]")].into_iter().find(|(open, _)| line.starts_with(open)) {
			if !line[open.len()..].contains(end) {
				closing = Some(end);
			}
			continue;
		}
		if !line.starts_with('|') {
			words += line.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
		}
	}
	words
}

/// The learner input a reply must stay short after, by its message id: his newest input when it
/// is a message he typed, or an answer graded wrong or "I don't know" (a prediction is never
/// graded). A go-ahead, a right answer or no input since the last reply: none.
/// So is the goal that opens the lesson: the first reply to it may hold the worked example.
/// `graded_wrong` holds the calls whose written answer the running turn graded wrong: its grades
/// are not in the record yet.
pub fn short_reply_input(messages: &[Json], graded_wrong: &[String]) -> Option<String> {
	// "I don't know" on a written answer is a miss too, though it is never graded.
	let missed = |answer: &Json| matches!(answer_outcome(answer), Some("wrong" | "dontKnow")) || (answer["dontKnow"].truthy() && !answer["dismissed"].truthy());
	let wrong_in_turn = |m: &Json| graded_wrong.iter().any(|id| m["toolCallId"].as_str() == Some(id));
	for (at, m) in messages.iter().enumerate().rev() {
		let id = || Some(m["id"].as_str().map_or_else(|| at.to_string(), str::to_owned));
		match Role::of(m) {
			Some(Role::User) => return messages[..at].iter().any(|earlier| Role::Assistant.is(earlier)).then(id).flatten(),
			Some(Role::Assistant) => return None,
			Some(Role::ToolResult) if is_answer_data(&m["details"]) => return ((missed(&m["details"]) || wrong_in_turn(m)) && !to_prediction(messages, m)).then(id).flatten(),
			Some(Role::Custom) if is_custom(m, "review") => return missed(&m["details"]["answer"]).then(id).flatten(),
			Some(Role::Custom) if is_learner_pick(m) || is_custom(m, "keep-going") => return None,
			_ => {}
		}
	}
	None
}

/// Whether an answer is to a prediction, by its own question type, else its call's.
fn to_prediction(messages: &[Json], answer: &Json) -> bool {
	let call_id = answer["toolCallId"].as_str();
	let call = messages.iter().filter(|m| Role::Assistant.is(m)).flat_map(tool_calls).find(|b| b["id"].as_str() == call_id);
	is_prediction(call.map_or(&Json::Null, |b| &b["arguments"]), &answer["details"])
}

/// The nudges a reply's words call for.
pub fn reply_nudges(text: &str) -> Vec<Nudge> {
	let options = ParseOptions { constructs: Constructs { math_flow: true, math_text: true, ..Constructs::default() }, math_text_single_dollar: true, ..ParseOptions::default() };
	// Only MDX can fail to parse, and it is off.
	let Ok(tree) = markdown::to_mdast(text, &options) else { return Vec::new() };
	let mut questions = 0;
	let mut pending = vec![&tree];
	while let Some(node) = pending.pop() {
		if let Node::ListItem(item) = node {
			// The item's own words, its nested lists aside: they are items of their own.
			let own: Vec<&Node> = item.children.iter().filter(|c| !matches!(c, Node::List(_))).collect();
			if let (Some(first), Some(last)) = (own.first().and_then(|n| n.position()), own.last().and_then(|n| n.position())) {
				let words = &text[first.start.offset..last.end.offset];
				questions += usize::from(words.trim_end_matches(|c: char| c.is_whitespace() || c == '*' || c == '_').ends_with('?'));
			}
		}
		pending.extend(node.children().into_iter().flatten());
	}
	(questions >= 2).then_some(Nudge::QuestionList).into_iter().collect()
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn prose_words_leave_out_code_display_math_and_table_rows() {
		assert_eq!(prose_words("One idea, then **his** move. - 42"), 6);
		let reply = "Two words.\n\n```rust\nlet x = 1;\n```\n$$\na + b\n$$\n$$x = 2$$\n\\[\ny\n\\]\n\\[ z \\]\n| a | b |\n|---|---|\n| 1 | 2 |\nInline $x$ and `code` count.";
		assert_eq!(prose_words(reply), 7);
		assert_eq!(prose_words("~~~\nnever closed\nstill code"), 0);
		assert_eq!(prose_words("```O(1)``` is the time.\nThree more words."), 7, "code that ends on its own line opens no block");
	}

	fn typed(id: &str) -> Json {
		json!({ "id": id, "role": "user", "content": "Why does it hold?" })
	}

	fn answered(id: &str, kind: &str, details: Json) -> [Json; 2] {
		[
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": kind } }] }),
			json!({ "id": id, "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "details": details }),
		]
	}

	#[test]
	fn a_typed_message_or_a_missed_answer_wants_a_short_reply() {
		let note = json!({ "role": "custom", "customType": "app-note", "content": "x" });
		let replied = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Because." }] });
		assert_eq!(short_reply_input(&[typed("m0"), replied, typed("m1"), note], &[]).as_deref(), Some("m1"), "an app note is no input");
		let wrong = answered("m2", "check", json!({ "kind": "quiz", "correct": false }));
		assert_eq!(short_reply_input(&wrong, &[]).as_deref(), Some("m2"));
		let unsure = answered("m3", "check", json!({ "kind": "quiz", "dontKnow": true }));
		assert_eq!(short_reply_input(&unsure, &[]).as_deref(), Some("m3"));
		let review = json!({ "id": "m4", "role": "custom", "customType": "review", "details": { "answer": { "kind": "quiz", "correct": false } } });
		assert_eq!(short_reply_input(&[review], &[]).as_deref(), Some("m4"));
	}

	#[test]
	fn a_missed_written_answer_wants_a_short_reply() {
		let unsure = |details: Json| short_reply_input(&answered("m1", "check", details), &[]);
		assert_eq!(unsure(json!({ "kind": "code", "dontKnow": true })).as_deref(), Some("m1"));
		assert_eq!(unsure(json!({ "kind": "explain", "dontKnow": true })).as_deref(), Some("m1"));
		assert_eq!(unsure(json!({ "kind": "code", "dontKnow": true, "dismissed": true })), None);
		assert_eq!(unsure(json!({ "kind": "explain", "dontKnow": true, "questionType": "predict" })), None);

		let written = answered("m2", "check", json!({ "kind": "explain", "text": "It shrinks." }));
		assert_eq!(short_reply_input(&written, &[]), None, "not graded wrong");
		assert_eq!(short_reply_input(&written, &["q1".to_owned()]).as_deref(), Some("m2"));
		assert_eq!(short_reply_input(&written, &["q0".to_owned()]), None, "the grade is of another answer");
		let guess = answered("m3", "predict", json!({ "kind": "explain", "text": "It shrinks." }));
		assert_eq!(short_reply_input(&guess, &["q1".to_owned()]), None);
	}

	#[test]
	fn a_right_answer_a_prediction_or_a_click_wants_none() {
		assert_eq!(short_reply_input(&answered("m1", "check", json!({ "kind": "quiz", "correct": true })), &[]), None);
		assert_eq!(short_reply_input(&answered("m1", "predict", json!({ "kind": "quiz", "correct": false })), &[]), None);
		assert_eq!(short_reply_input(&answered("m1", "check", json!({ "kind": "quiz", "correct": false, "questionType": "predict" })), &[]), None);
		for click in ["practice-next", "keep-going", "opener-answer"] {
			assert_eq!(short_reply_input(&[typed("m1"), json!({ "role": "custom", "customType": click, "content": "" })], &[]), None, "{click}");
		}
		let replied = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Because." }] });
		assert_eq!(short_reply_input(&[typed("m1"), replied], &[]), None, "already answered");
		assert_eq!(short_reply_input(&[typed("m1")], &[]), None, "the goal that opens the lesson");
		assert_eq!(short_reply_input(&[], &[]), None);
	}

	#[test]
	fn two_listed_questions_are_a_question_list() {
		let reply = "**Your turn. Answer both in chat:**\n\n1. What is the cross-validation score?\n2. Point 7 sits in fold 4. How many of the 5 fits was point 7 used for validation, and how many for training?";
		assert_eq!(reply_nudges(reply), [Nudge::QuestionList]);
		let bulleted = "- **Which error decides?**\n- And why\n  does it decide?\n";
		assert_eq!(reply_nudges(bulleted), [Nudge::QuestionList], "bold and an item on two lines");
	}

	#[test]
	fn steps_one_question_and_code_are_no_question_list() {
		let steps = "1. Split the 10 points into 5 folds of 2.\n2. Hold out fold 1. Why one fold? Each point is held out once.\n3. Average the 5 errors.";
		assert!(reply_nudges(steps).is_empty());
		let one = "1. Split the points.\n2. What is the cross-validation score?";
		assert!(reply_nudges(one).is_empty());
		let prose = "What is the score? And how many fits?";
		assert!(reply_nudges(prose).is_empty(), "not a list");
		let code = "```\n1. What is x?\n2. What is y?\n```";
		assert!(reply_nudges(code).is_empty());
	}
}
