//! Lesson record constants and model-facing marker texts.

use std::collections::HashSet;

use gs_json::Json;

use crate::messages::role::Role;
use crate::messages::tool_calls;
use crate::session::plan::has_plan;
use crate::session::practice_outcomes::Outcome;

/// The fixed id of the Talk chat older builds kept (only read now).
pub const TALK_CHAT_ID: &str = "chat_talk";
/// v2: `classId`, the "class-context" card and a deadline request's `className` are named for spaces.
/// v3: no field changes, but new markers (keep-going, opener-answer, app-note) and stops in result
/// details, which an older build would send to the agent as empty messages.
pub const CURRENT_CHAT_VERSION: i64 = 3;

/// What a chat record is. A record with no kind, or one this build does not know, is a teach lesson.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKind {
	Teach,
	Chat,
	Practice,
	Homework,
}

impl ChatKind {
	/// The kind a record or a list summary carries.
	pub fn of(record: &Json) -> ChatKind {
		match record["kind"].as_str() {
			Some("study" | "talk") => ChatKind::Chat,
			Some("practice") => ChatKind::Practice,
			Some("homework") => ChatKind::Homework,
			_ => ChatKind::Teach,
		}
	}

	/// The word saved in the record's `kind`.
	pub const fn name(self) -> &'static str {
		match self {
			ChatKind::Teach => "teach",
			ChatKind::Chat => "study",
			ChatKind::Practice => "practice",
			ChatKind::Homework => "homework",
		}
	}
}

/// True for a list summary of a plain chat: a chat with no plan. One with a plan (a deadline's or
/// a file's study chat) is a lesson.
pub fn is_plain_chat(summary: &Json) -> bool {
	!summary["hasPlan"].truthy() && ChatKind::of(summary) == ChatKind::Chat
}

/// Whether a session's teaching is saved to the graph: every teach lesson, and any chat that holds
/// a plan or posed at least one non-errored check.
pub fn extracts_facts(record: &Json) -> bool {
	match ChatKind::of(record) {
		ChatKind::Teach => true,
		ChatKind::Practice | ChatKind::Homework => false,
		ChatKind::Chat => {
			if has_plan(record) {
				return true;
			}
			let messages = record["messages"].items();
			let errored: HashSet<&str> = messages
				.iter()
				.filter(|m| Role::ToolResult.is(m) && m["isError"] == Json::Bool(true))
				.filter_map(|m| m["toolCallId"].as_str())
				.collect();
			messages.iter().filter(|m| Role::Assistant.is(m)).flat_map(tool_calls).any(|call| {
				matches!(call["name"].as_str(), Some("quiz" | "explain")) && !call["id"].as_str().is_some_and(|id| errored.contains(id))
			})
		}
	}
}

pub(crate) const HANDOFF_TEXT: &str = concat!(
	"Next: plan the full teaching arc from my current understanding to the goal understanding. ",
	"Apply the teaching methodology in your system prompt, and find the optimal way to teach me this. ",
	"Find the unconditional truths, plan the motivated derivations/discoveries, so every reasoning step has to land as obviously true. ",
	"Take your time here and really think this through. ",
	"When it's genuinely reasoned out, call plan_init, present the plan, and start its first node; I'll ask for changes if I want them."
);

/// Where a window lesson's learner sees a concluded problem.
macro_rules! seen_in_window {
	() => {
		"Problem concluded. The learner sees your verdict on a card under their answer, the model solution folded under *Show solution*; never say it shows anywhere else. "
	};
}

/// A folder chat's: its learner may read it in their terminal, where the model solution prints in
/// full.
macro_rules! seen_in_folder {
	() => {
		"Problem concluded. The learner sees your verdict under their answer, with the model solution: folded under *Show solution* in the app, printed in full in their terminal. "
	};
}

/// After a problem they got there on, or moved on from: the lesson goes on in the same reply.
macro_rules! go_on {
	() => {
		"Say your closing words about the learner's work in a line or two if useful, then go on in this same reply with the next step: the problem they asked for, the next problem, or the plan's next move. Never wait for a go-ahead."
	};
}

/// How the teacher rests after a problem given up or discarded.
macro_rules! wait_for_go_ahead {
	() => {
		"END YOUR TURN \u{2014} no further tool calls. The next problem waits for their go-ahead (a *Next problem* message, or their own words asking for the next one). Until then, answer their questions about this one."
	};
}

/// After a problem they gave up: they read its solution first.
macro_rules! wait_after_give_up {
	() => {
		concat!("They gave this one up, so they read its solution first: say your closing words if useful, then ", wait_for_go_ahead!())
	};
}

const CONCLUDE_ACK_TEXT: &str = concat!(seen_in_window!(), go_on!());
const GIVEN_UP_ACK_TEXT: &str = concat!(seen_in_window!(), wait_after_give_up!());
const FOLDER_CONCLUDE_ACK_TEXT: &str = concat!(seen_in_folder!(), go_on!());
const FOLDER_GIVEN_UP_ACK_TEXT: &str = concat!(seen_in_folder!(), wait_after_give_up!());
/// A discarded problem's, in every kind of lesson: the learner sees no card for it, in the window
/// or in the terminal.
const DISCARDED_ACK_TEXT: &str = concat!(
	"Problem discarded. The learner dropped it: only a line saying so stands in the chat, with no verdict and no solution, so never point them to one. ",
	wait_for_go_ahead!(),
	" Where they have a problem list, a pick from it is their go-ahead too."
);

/// The homework conclude's result: its problems carry no solution, so its card shows the verdict
/// alone.
pub const HOMEWORK_CONCLUDE_ACK_TEXT: &str = concat!(
	"Problem concluded. The learner sees your verdict on a card under their answer. Homework has no model solution, so none shows anywhere; never mention one. ",
	go_on!()
);

/// The conclude's result text for its `outcome` (as the call names it), in a folder chat or not.
/// Homework's own conclude answers with `HOMEWORK_CONCLUDE_ACK_TEXT` instead.
pub fn conclude_ack_text(outcome: &Json, in_folder: bool) -> &'static str {
	let outcome = outcome.as_str().and_then(Outcome::parse);
	if outcome == Some(Outcome::Dismissed) {
		return DISCARDED_ACK_TEXT;
	}
	match (outcome.is_some_and(Outcome::gave_up), in_folder) {
		(false, false) => CONCLUDE_ACK_TEXT,
		(true, false) => GIVEN_UP_ACK_TEXT,
		(false, true) => FOLDER_CONCLUDE_ACK_TEXT,
		(true, true) => FOLDER_GIVEN_UP_ACK_TEXT,
	}
}

/// The study conclude's result when it finishes a topic, in place of CONCLUDE_ACK_TEXT, so the
/// agent never gets "END YOUR TURN" and "call topic_done" in one text.
pub const STUDY_TOPIC_END_ACK_TEXT: &str = "Problem concluded. This finishes the topic: write no prose. Read what the next topic needs, then call topic_done.";

/// The Study tool that stores a finished topic's review question and the next topic's opener.
/// Its result ends the agent's turn.
pub const TOPIC_DONE_TOOL: &str = "topic_done";

/// The tool that records a structured verdict for a free-recall (`explain`/`recall`) or code
/// (`write_code`) answer so it counts toward mastery, calibration and topic completion.
pub const GRADE_ANSWER_TOOL: &str = "grade_answer";

/// topic_done's result text when it carries the next topic's opener.
pub const TOPIC_DONE_STORED_TEXT: &str = "Stored. The learner sees the next topic's opener now.";

/// topic_done's result text after the plan's last topic, which carries no opener.
pub const TOPIC_DONE_NO_OPENER_TEXT: &str = "Stored. That was the plan's last topic; the learner sees so now.";

/// Said with a wrong graded answer, where the teacher decides its reply, so the reply names the
/// learner's specific mistake before repairing or guiding the next step.
pub(crate) const WRONG_ANSWER_NOTE: &str = "Wrong. Required first sentence: name specifically what their chosen answer got wrong (the slip or misconception in their pick) before repairing or guiding the next step.";

pub(crate) const NEXT_PROBLEM_TEXT: &str = "[NEXT PROBLEM] — the learner's explicit go-ahead: pose the next problem now per the selection rules, or wrap the session in text if the arc is complete.";

/// The learner's pick from the homework's problem list, as the teacher reads it.
pub(crate) fn open_problem_text(number: &str) -> String {
	format!("[OPEN PROBLEM {number}] The learner picked problem {number} in the problem list. Open exactly that one now per the session rules, even if it is done.")
}

pub const COMPACTED_HISTORY_HEADER: &str = "[SESSION HISTORY COMPACTED] The transcript before this point was summarized to fit the context window; the summary below replaces it. Everything after this message is the verbatim recent transcript.";

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn chat_kind_maps_saved_names_and_legacy_talk() {
		assert_eq!(ChatKind::of(&json!({})), ChatKind::Teach);
		assert_eq!(ChatKind::of(&json!({ "kind": "teach" })), ChatKind::Teach);
		assert_eq!(ChatKind::of(&json!({ "kind": "study" })), ChatKind::Chat);
		assert_eq!(ChatKind::of(&json!({ "kind": "talk" })), ChatKind::Chat);
		assert_eq!(ChatKind::of(&json!({ "kind": "practice" })), ChatKind::Practice);
		assert_eq!(ChatKind::of(&json!({ "kind": "homework" })), ChatKind::Homework);
		assert_eq!(ChatKind::Teach.name(), "teach");
		assert_eq!(ChatKind::Chat.name(), "study");
		assert_eq!(ChatKind::Practice.name(), "practice");
		assert_eq!(ChatKind::Homework.name(), "homework");
	}

	#[test]
	fn a_discarded_problem_promises_no_verdict_and_no_solution() {
		let discarded = conclude_ack_text(&json!("dismissed"), false);
		assert_eq!(conclude_ack_text(&json!("dismissed"), true), discarded, "the terminal prints no solution either");
		assert!(!discarded.contains("Show solution") && !discarded.contains("solution first") && !discarded.contains("sees your verdict"), "{discarded}");
		assert!(discarded.contains("no verdict and no solution") && discarded.contains("END YOUR TURN"), "{discarded}");
		let given_up = conclude_ack_text(&json!("surrendered"), false);
		assert!(given_up.contains("Show solution") && given_up.contains("they read its solution first"), "{given_up}");
	}

	#[test]
	fn extracts_facts_requires_a_plan_or_non_errored_check_for_chats() {
		assert!(extracts_facts(&json!({ "messages": [] })));
		assert!(extracts_facts(&json!({ "kind": "teach", "messages": [] })));
		assert!(!extracts_facts(&json!({ "kind": "practice", "messages": [] })));
		assert!(!extracts_facts(&json!({ "kind": "homework", "messages": [] })));

		// Plain chat with no plan and no checks does not extract facts.
		assert!(!extracts_facts(&json!({ "kind": "study", "messages": [{ "role": "user", "content": "Hi" }] })));
		assert!(!extracts_facts(&json!({ "kind": "talk", "messages": [{ "role": "user", "content": "Hi" }] })));

		// Chat with a plan tree or a succeeded plan_init extracts facts.
		assert!(extracts_facts(&json!({ "kind": "study", "tree": { "nodes": [{ "id": "n1" }] }, "messages": [] })));
		assert!(extracts_facts(&json!({
			"kind": "study",
			"messages": [{ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": true } }],
		})));
		assert!(!extracts_facts(&json!({
			"kind": "study",
			"messages": [{ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": false } }],
		})));

		// Chat with a posed quiz or explain extracts facts unless its toolResult errored.
		let quiz_call = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }] });
		let explain_call = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": {} }] });
		let ask_call = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "a1", "name": "ask_user_question", "arguments": {} }] });
		assert!(extracts_facts(&json!({ "kind": "study", "messages": [quiz_call.clone()] })));
		assert!(extracts_facts(&json!({ "kind": "talk", "messages": [explain_call] })));
		assert!(!extracts_facts(&json!({ "kind": "study", "messages": [ask_call] })));
		assert!(!extracts_facts(&json!({
			"kind": "study",
			"messages": [
				quiz_call.clone(),
				{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": true },
			],
		})));
		assert!(extracts_facts(&json!({
			"kind": "study",
			"messages": [
				quiz_call,
				{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false },
			],
		})));
	}
}
