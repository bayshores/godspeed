//! Each practice problem that was concluded,
//! paired with how it ended. A problem counts once its `problem` call went through, and ends at
//! the next `conclude` that went through.

use std::collections::HashMap;

use gs_base::time;
use gs_json::{Json, Obj};

use gs_json::js_text::js_string;
use crate::contracts::chat::TOPIC_DONE_TOOL;
use crate::messages::lesson_markers::{PLAN_ENDED, PLAN_RESUMED};
use crate::messages::native_messages::{PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL, problem_input_for_conclude};
use crate::messages::pending::is_question_tool;
use crate::messages::role::{Role, is_custom, is_ok_tool_result};
use crate::messages::tool_calls;
use super::question_core::posed_statement;

/// How a practice problem ended, as its `conclude` call says. Dismissed is the learner setting it
/// aside, not an ending the teacher judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
	Solved,
	SolvedWithHints,
	MovedOn,
	Surrendered,
	Dismissed,
}

impl Outcome {
	pub fn parse(saved: &str) -> Option<Self> {
		match saved {
			"solved" => Some(Outcome::Solved),
			"solvedWithHints" => Some(Outcome::SolvedWithHints),
			"movedOn" => Some(Outcome::MovedOn),
			"surrendered" => Some(Outcome::Surrendered),
			"dismissed" => Some(Outcome::Dismissed),
			_ => None,
		}
	}

	/// The outcome read as prose, as the export and the lesson show it.
	pub fn label(self) -> &'static str {
		match self {
			Outcome::Solved => "Solved",
			Outcome::SolvedWithHints => "Solved with hints",
			Outcome::MovedOn => "Moved on",
			Outcome::Surrendered => "Surrendered",
			Outcome::Dismissed => "Dismissed",
		}
	}

	/// Whether the learner got there, hints or not.
	pub fn solved(self) -> bool {
		matches!(self, Outcome::Solved | Outcome::SolvedWithHints)
	}

	/// Whether this outcome clears a study topic or reinforces memory: solved, or solved with
	/// light hints at rung R0, R1 or R2.
	pub(crate) fn clears_topic(self, rung: Option<&str>) -> bool {
		match self {
			Outcome::Solved => true,
			Outcome::SolvedWithHints => matches!(rung, Some("R0" | "R1" | "R2")),
			Outcome::MovedOn | Outcome::Surrendered | Outcome::Dismissed => false,
		}
	}

	/// Whether the learner gave it up (surrendered, or discarded it): the lesson then waits for
	/// their go-ahead. Only a surrendered problem shows its solution.
	pub fn gave_up(self) -> bool {
		matches!(self, Outcome::Surrendered | Outcome::Dismissed)
	}

	/// Whether this outcome records a missed attempt (moved on or gave up).
	pub(crate) fn counts_as_struggle(self) -> bool {
		matches!(self, Outcome::MovedOn | Outcome::Surrendered)
	}

	/// Maps a practice outcome to a graded answer tally bucket (`"right"`, `"hinted"`, `"wrong"`),
	/// leaving dismissed problems uncounted.
	pub(crate) fn as_answer_outcome(self) -> Option<&'static str> {
		match self {
			Outcome::Solved => Some("right"),
			Outcome::SolvedWithHints => Some("hinted"),
			Outcome::MovedOn | Outcome::Surrendered => Some("wrong"),
			Outcome::Dismissed => None,
		}
	}
}

/// Whether the lesson waits for the learner's go-ahead: the newest problem was given up or
/// discarded, and the lesson has not moved on since.
pub fn waits_after_give_up(messages: &[Json]) -> bool {
	let mut args: HashMap<&str, &Json> = HashMap::new();
	for m in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for call in tool_calls(m) {
			args.insert(call["id"].str_or_empty(), &call["arguments"]);
		}
	}
	for m in messages.iter().rev() {
		if is_custom(m, "problem-dismissed") {
			return true;
		}
		if is_custom(m, "practice-next") || is_custom(m, PLAN_ENDED) || is_custom(m, PLAN_RESUMED) || is_custom(m, "opener-answer") {
			return false;
		}
		if !is_ok_tool_result(m) {
			continue;
		}
		match m["toolName"].as_str() {
			Some(PRACTICE_PROBLEM_TOOL | TOPIC_DONE_TOOL | "plan_init") => return false,
			Some(name) if is_question_tool(name) => return false,
			Some(PRACTICE_CONCLUDE_TOOL) => {
				let outcome = args.get(m["toolCallId"].str_or_empty()).map_or(&m["details"]["outcome"], |a| &a["outcome"]);
				return outcome.as_str().and_then(Outcome::parse).is_some_and(Outcome::gave_up);
			}
			_ => {}
		}
	}
	false
}

/// What one `conclude` call says: its outcome, the teacher's verdict, and the model solution
/// committed when the problem was posed.
pub struct Conclusion {
	pub outcome: Option<Outcome>,
	pub verdict: Option<String>,
	pub solution: Option<String>,
}

/// The conclusion of the `conclude` call `call_id` with `args`, read from the lesson's messages.
pub fn conclusion_of(messages: &[Json], call_id: &str, args: &Json) -> Conclusion {
	let text = |v: &Json| v.as_str().map(gs_base::text::trim).filter(|t| !t.is_empty()).map(str::to_owned);
	Conclusion {
		outcome: args["outcome"].as_str().map(gs_base::text::trim).and_then(Outcome::parse),
		verdict: text(&args["verdict"]),
		solution: problem_input_for_conclude(messages, call_id).and_then(|input| text(&input["modelSolution"])),
	}
}

struct Call<'a> {
	message_id: Option<&'a Json>,
	name: &'a str,
	args: &'a Json,
}

struct OpenProblem<'a> {
	message_id: Option<&'a Json>,
	call_id: &'a str,
	args: &'a Json,
	statement: &'a str,
}

/// `new Date(timestamp).toISOString()`: null and booleans read as numbers, text and objects
/// through `Date.parse`. None for a missing or unreadable timestamp, an invalid date.
fn iso_of(timestamp: Option<&Json>) -> Option<String> {
	let ms = match timestamp {
		None => None,
		Some(Json::Null | Json::Bool(false)) => Some(0),
		Some(Json::Bool(true)) => Some(1),
		Some(Json::Num(n)) => Some(*n).filter(|n| n.is_finite() && n.abs() <= 8.64e15).map(|n| n.trunc() as i64),
		Some(other) => time::parse_date(&js_string(Some(other))),
	};
	ms.map(time::iso)
}

/// Strings of the `target` list, each once, in first-seen order.
fn targets_of(args: &Json) -> Json {
	let mut seen: Vec<&str> = Vec::new();
	for target in args["target"].items().iter().filter_map(Json::as_str) {
		if !seen.contains(&target) {
			seen.push(target);
		}
	}
	seen.into_iter().map(|t| Json::Str(t.to_owned())).collect()
}

/// Each concluded practice problem, oldest first: `{ messageId, problemCallId, statement,
/// targets[, nodeId], outcome[, rung], at }` (a study problem names its plan node; `rung` is the
/// hint rung its conclude named, R0 to R5).
pub fn practice_outcomes(messages: &[Json]) -> Vec<Json> {
	practice_outcomes_with_skipped(messages).0
}

/// `practice_outcomes`, and how many concluded problems it left out because their result has no
/// readable time, for the caller to log.
pub fn practice_outcomes_with_skipped(messages: &[Json]) -> (Vec<Json>, usize) {
	let mut calls: HashMap<&str, Call> = HashMap::new();
	let mut out = Vec::new();
	let mut skipped = 0;
	let mut open: Option<OpenProblem> = None;
	for m in messages {
		if Role::Assistant.is(m) {
			for block in tool_calls(m) {
				let (Some(name @ ("problem" | "conclude")), Some(id)) = (block["name"].as_str(), block["id"].as_str()) else { continue };
				calls.insert(id, Call { message_id: m.get("id"), name, args: &block["arguments"] });
			}
			continue;
		}
		if !is_ok_tool_result(m) {
			continue;
		}
		let Some(call_id) = m["toolCallId"].as_str() else { continue };
		let Some(call) = calls.get(call_id) else { continue };
		if call.name == "problem" {
			open = Some(OpenProblem { message_id: call.message_id, call_id, args: call.args, statement: posed_statement(call.args, &m["details"]) });
			continue;
		}
		let Some(outcome) = call.args["outcome"].as_str().filter(|o| Outcome::parse(o).is_some()) else { continue };
		let Some(problem) = open.take() else { continue };
		// Stored results always carry a millisecond number; a damaged one without a time cannot be
		// placed on the record, and the rest of the lesson still counts.
		let Some(at) = iso_of(m.get("timestamp")) else {
			skipped += 1;
			continue;
		};
		let mut entry = Obj::new();
		if let Some(id) = problem.message_id {
			entry.insert("messageId", id.clone());
		}
		entry.insert("problemCallId", problem.call_id);
		entry.insert("statement", problem.statement);
		entry.insert("targets", targets_of(problem.args));
		if let Some(node_id) = problem.args["nodeId"].as_str().filter(|n| !n.is_empty()) {
			entry.insert("nodeId", node_id);
		}
		entry.insert("outcome", outcome);
		if let Some(rung) = call.args["rung"].as_str() {
			entry.insert("rung", rung);
		}
		entry.insert("at", at);
		out.push(Json::Obj(entry));
	}
	(out, skipped)
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	fn assistant(id: &str, blocks: Json) -> Json {
		json!({ "role": "assistant", "id": id, "content": blocks })
	}

	fn result(call: &str, at: i64, is_error: bool) -> Json {
		json!({ "role": "toolResult", "toolCallId": call, "timestamp": at, "isError": is_error })
	}

	#[test]
	fn an_outcome_reads_as_prose_and_a_conclude_brings_its_solution() {
		assert_eq!(Outcome::parse("solvedWithHints").map(Outcome::label), Some("Solved with hints"));
		assert_eq!(Outcome::parse("partial"), None);
		assert!(Outcome::SolvedWithHints.solved() && !Outcome::MovedOn.solved() && !Outcome::Dismissed.solved());
		assert!(Outcome::Solved.clears_topic(None) && Outcome::SolvedWithHints.clears_topic(Some("R2")) && !Outcome::SolvedWithHints.clears_topic(Some("R3")));
		assert!(Outcome::MovedOn.counts_as_struggle() && Outcome::Surrendered.counts_as_struggle() && !Outcome::Dismissed.counts_as_struggle());
		assert_eq!(Outcome::SolvedWithHints.as_answer_outcome(), Some("hinted"));
		assert_eq!(Outcome::Dismissed.as_answer_outcome(), None);
		let messages = [
			assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S", "modelSolution": " x = 2 " } }])),
			result("p1", 1, false),
			assistant("m2", json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "movedOn", "verdict": "  " } }])),
		];
		let ended = conclusion_of(&messages, "c1", &messages[2]["content"][0]["arguments"]);
		assert_eq!((ended.outcome, ended.verdict, ended.solution.as_deref()), (Some(Outcome::MovedOn), None, Some("x = 2")));
	}

	#[test]
	fn the_lesson_waits_only_after_a_problem_given_up_or_discarded() {
		let named = |call: &str, name: &str| json!({ "role": "toolResult", "toolCallId": call, "toolName": name, "isError": false });
		let ended = |outcome: &str| {
			vec![
				assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S" } }])),
				named("p1", "problem"),
				assistant("m2", json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": outcome } }])),
				named("c1", "conclude"),
			]
		};
		for (outcome, waits) in [("surrendered", true), ("dismissed", true), ("solved", false), ("solvedWithHints", false), ("movedOn", false)] {
			assert_eq!(waits_after_give_up(&ended(outcome)), waits, "{outcome}");
		}
		let discarded = [ended("solved")[..2].to_vec(), vec![json!({ "role": "custom", "customType": "problem-dismissed", "details": { "problemCallId": "p1" } })]].concat();
		assert!(waits_after_give_up(&discarded), "a discard waits before its conclude arrives");
		let posed_again = [ended("surrendered"), vec![assistant("m3", json!([{ "type": "toolCall", "id": "p2", "name": "problem", "arguments": {} }])), named("p2", "problem")]].concat();
		assert!(!waits_after_give_up(&posed_again), "the next problem was posed");
		let clarified = [
			ended("surrendered"),
			vec![
				json!({ "role": "user", "content": "Why did step 2 work?" }),
				assistant("m3", json!([{ "type": "text", "text": "Because the denominator stays positive." }])),
			],
		]
		.concat();
		assert!(waits_after_give_up(&clarified), "clarification Q&A keeps the pause waiting");
		let wrapped = [
			ended("surrendered"),
			vec![
				json!({ "role": "custom", "customType": "practice-next", "content": "[NEXT PROBLEM]" }),
				assistant("m3", json!([{ "type": "text", "text": "That wraps up this practice arc." }])),
			],
		]
		.concat();
		assert!(!waits_after_give_up(&wrapped), "practice wrap-up after Next problem clears the pause");
		for (label, next) in [
			("quiz", vec![named("q1", "quiz")]),
			("ask_user_question", vec![named("a1", "ask_user_question")]),
			("topic_done", vec![named("t1", TOPIC_DONE_TOOL)]),
			("plan_init", vec![named("pi1", "plan_init")]),
			("plan-ended", vec![json!({ "role": "custom", "customType": PLAN_ENDED, "content": "[Plan ended]" })]),
			("plan-resumed", vec![json!({ "role": "custom", "customType": PLAN_RESUMED, "content": "[Plan resumed]" })]),
			("opener-answer", vec![json!({ "role": "custom", "customType": "opener-answer", "content": "[Opener]" })]),
		] {
			let moved = [ended("surrendered"), next].concat();
			assert!(!waits_after_give_up(&moved), "{label} clears the pause");
		}
		assert!(!waits_after_give_up(&[]));
	}

	#[test]
	fn a_problem_ends_at_the_next_concluding_call_that_went_through() {
		let messages = [
			assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S", "target": ["f1", "f1", 3, "f2"] } }])),
			result("p1", 1, false),
			assistant("m2", json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "bogus" } }, { "type": "toolCall", "id": "c2", "name": "conclude", "arguments": { "outcome": "solved" } }])),
			result("c1", 2, false),
			result("c2", 1_700_000_000_123, true),
			result("c2", 1_700_000_000_123, false),
			result("c2", 1_700_000_000_999, false),
		];
		let out = practice_outcomes(&messages);
		assert_eq!(out.len(), 1);
		assert_eq!(stringify(&out[0]), r#"{"messageId":"m1","problemCallId":"p1","statement":"S","targets":["f1","f2"],"outcome":"solved","at":"2023-11-14T22:13:20.123Z"}"#);
	}

	#[test]
	fn a_problem_from_a_page_has_the_words_of_its_piece() {
		let messages = [
			assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "source": { "fileId": "f", "page": 1, "starts": "1." } } }, { "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }])),
			json!({ "role": "toolResult", "toolCallId": "p1", "timestamp": 1, "isError": false, "details": { "piece": {}, "text": "1. First problem" } }),
			result("c1", 2, false),
		];
		assert_eq!(practice_outcomes(&messages)[0]["statement"], Json::from("1. First problem"));
	}

	#[test]
	fn a_study_problem_carries_its_plan_node() {
		let messages = [
			assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S", "nodeId": "tpc_1" } }, { "type": "toolCall", "id": "p2", "name": "problem", "arguments": { "statement": "T", "nodeId": "" } }])),
			result("p1", 1, false),
			assistant("m2", json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "movedOn" } }, { "type": "toolCall", "id": "c2", "name": "conclude", "arguments": { "outcome": "solved" } }])),
			result("c1", 2, false),
			result("p2", 3, false),
			result("c2", 4, false),
		];
		let out = practice_outcomes(&messages);
		assert_eq!(stringify(&out[0]), r#"{"messageId":"m1","problemCallId":"p1","statement":"S","targets":[],"nodeId":"tpc_1","outcome":"movedOn","at":"1970-01-01T00:00:00.002Z"}"#);
		assert!(out[1].get("nodeId").is_none());
	}

	#[test]
	fn an_outcome_keeps_the_rung_its_conclude_named() {
		let concluded = |rung: Json| {
			let messages = [
				assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S" } }, { "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solvedWithHints", "rung": rung } }])),
				result("p1", 1, false),
				result("c1", 2, false),
			];
			practice_outcomes(&messages).remove(0)
		};
		assert_eq!(stringify(&concluded(json!("R1"))), r#"{"messageId":"m1","problemCallId":"p1","statement":"S","targets":[],"outcome":"solvedWithHints","rung":"R1","at":"1970-01-01T00:00:00.002Z"}"#);
		assert!(concluded(Json::Null).get("rung").is_none(), "no hint given");
	}

	#[test]
	fn timestamps_read_like_new_date() {
		assert_eq!(iso_of(Some(&Json::Null)).as_deref(), Some("1970-01-01T00:00:00.000Z"));
		assert_eq!(iso_of(Some(&Json::Bool(true))).as_deref(), Some("1970-01-01T00:00:00.001Z"));
		assert_eq!(iso_of(Some(&json!(-1.9))).as_deref(), Some("1969-12-31T23:59:59.999Z"));
		assert_eq!(iso_of(Some(&json!(["2024-01-01"]))).as_deref(), Some("2024-01-01T00:00:00.000Z"));
	}

	#[test]
	fn a_result_with_no_readable_time_is_left_out_and_counted() {
		let messages = [
			assistant("m1", json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": {} }, { "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "movedOn" } }])),
			result("p1", 1, false),
			json!({ "role": "toolResult", "toolCallId": "c1" }),
		];
		assert_eq!(practice_outcomes_with_skipped(&messages), (Vec::<Json>::new(), 1));
		assert_eq!(iso_of(None), None);
		assert_eq!(iso_of(Some(&json!("not a date"))), None);
	}
}
