//! `grade_answer`: records a structured verdict (`right` | `partial` | `wrong`) for an answered
//! free-recall (`explain` / `recall`) or `write_code` question so it counts toward topic mastery,
//! confidence calibration, graph moons and topic completion.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::{text, time};
use gs_core::contracts::chat::GRADE_ANSWER_TOOL;
use gs_core::messages::pending::is_open_graded_tool;
use gs_core::messages::role::{Role, is_ok_tool_result};
use gs_core::session::question_core::normalize_quiz_type;
use gs_core::session::schema::{object, one_of_literals, string};
use gs_engine::turn::messages::text_block;
use gs_engine::turn::tool_execute::invalid_input_result;
use gs_json::{Json, json};
use parking_lot::Mutex;

use super::fn_tool::FnTool;
use super::plan::PlanContext;
use super::practice::{TurnGate, record_messages};

const NOTE_MAX: usize = 300;

const DESCRIPTION: &str = "Grade the learner's latest free-recall (`explain`/`recall`) or `write_code` answer against your committed correctAnswer. Call once per answered open question before writing feedback so progress, calibration and topic completion stay accurate. Does not end your turn.";

fn parameters() -> Json {
	object(
		&["outcome", "note"],
		vec![
			("toolCallId", string("Optional: toolCallId of the explain/recall/write_code question to grade; omit to grade the latest ungraded one.")),
			("outcome", one_of_literals(&["right", "partial", "wrong"], "Verdict against your committed answer: right, partial (core idea right with a gap/slip), or wrong.")),
			("note", string("One short sentence naming what the learner got right and/or missed (max 300 chars).")),
		],
	)
}

struct Target {
	call_id: String,
	tool: String,
	node_id: Option<String>,
	is_predict: bool,
}

/// Finds the answered, non-dismissed, non-dontKnow `explain`/`recall`/`write_code` question that
/// has not yet been graded. When `wanted` is None, picks the newest such call.
fn find_target(messages: &[Json], already_graded: &HashSet<String>, wanted: Option<&str>) -> Result<Target, String> {
	let mut calls: HashMap<&str, (&str, &Json)> = HashMap::new();
	for m in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for b in m["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
			let name = b["name"].str_or_empty();
			if is_open_graded_tool(name) {
				calls.insert(b["id"].str_or_empty(), (name, &b["arguments"]));
			}
		}
	}
	let mut graded: HashSet<String> = already_graded.clone();
	for m in messages.iter().filter(|m| is_ok_tool_result(m) && m["toolName"].as_str() == Some(GRADE_ANSWER_TOOL)) {
		if let Some(id) = m["details"]["targetCallId"].as_str() {
			graded.insert(id.to_owned());
		}
	}
	let mut candidates: Vec<Target> = Vec::new();
	for m in messages.iter().filter(|m| is_ok_tool_result(m)) {
		let id = m["toolCallId"].str_or_empty();
		let Some(&(tool, args)) = calls.get(id) else { continue };
		let details = &m["details"];
		if details["dismissed"].truthy() || details["dontKnow"].truthy() || graded.contains(id) {
			continue;
		}
		candidates.push(Target {
			call_id: id.to_owned(),
			tool: tool.to_owned(),
			node_id: args["nodeId"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
			is_predict: normalize_quiz_type(if details["questionType"].is_null() { &args["type"] } else { &details["questionType"] }) == Some("predict"),
		});
	}
	match wanted.map(text::trim).filter(|s| !s.is_empty()) {
		Some(id) => candidates
			.into_iter()
			.find(|t| t.call_id == id)
			.ok_or_else(|| format!("No ungraded explain/recall/write_code answer with toolCallId \"{id}\".")),
		None => candidates
			.pop()
			.ok_or_else(|| "No ungraded explain, recall, or write_code answer is waiting to be graded.".to_owned()),
	}
}

pub(crate) fn grade_answer_tool(plan: &PlanContext, gate: Option<Arc<TurnGate>>) -> FnTool {
	let plan = plan.clone();
	let graded_this_turn = Arc::new(Mutex::new(HashSet::<String>::new()));
	FnTool::immediate(GRADE_ANSWER_TOOL, DESCRIPTION, parameters(), move |args| {
		let outcome = args["outcome"].str_or_empty();
		if !matches!(outcome, "right" | "partial" | "wrong") {
			return invalid_input_result(GRADE_ANSWER_TOOL, &["outcome must be \"right\", \"partial\", or \"wrong\".".to_owned()]);
		}
		let note = text::trim(args["note"].str_or_empty());
		if note.is_empty() {
			return invalid_input_result(GRADE_ANSWER_TOOL, &["note is empty: write one short sentence naming what was right or missed.".to_owned()]);
		}
		let note = text::slice16(note, 0, Some(NOTE_MAX as i64));
		let messages = record_messages(&plan.chat_store, &plan.chat_id);
		let mut seen = graded_this_turn.lock();
		let target = match find_target(&messages, &seen, args["toolCallId"].as_str()) {
			Ok(target) => target,
			Err(why) => return invalid_input_result(GRADE_ANSWER_TOOL, &[why]),
		};
		seen.insert(target.call_id.clone());
		if let Some(gate) = &gate
			&& outcome == "right"
			&& !target.is_predict
			&& let Some(node_id) = target.node_id.as_deref()
		{
			gate.set_topic_ended(node_id, false, true);
		}
		let mut details = gs_json::Obj::new();
		details.insert("part", GRADE_ANSWER_TOOL);
		details.insert("targetCallId", target.call_id);
		details.insert("targetTool", target.tool);
		if let Some(node_id) = target.node_id {
			details.insert("nodeId", node_id);
		}
		details.insert("outcome", outcome);
		details.insert("note", note);
		details.insert("at", time::iso_now());
		json!({
			"content": [text_block(&format!("Graded as {outcome}."))],
			"details": Json::Obj(details),
			"isError": false,
		})
	})
	.sequential()
}

#[cfg(test)]
mod tests {
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::ToolContext;

	use super::*;
	use crate::tools::test_record::record;

	#[tokio::test]
	async fn grades_latest_ungraded_explain_and_marks_study_gate() {
		let messages = vec![
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "type": "check", "nodeId": "tpc_1", "question": "Why?", "correctAnswer": "Because." } }] }),
			json!({ "role": "toolResult", "toolCallId": "e1", "toolName": "explain", "details": { "kind": "explain", "text": "Because.", "confidence": 80, "answeredAt": "2026-11-11T12:00:00Z" }, "isError": false }),
		];
		let plan = record(messages);
		let gate = TurnGate::new(false);
		let tool = grade_answer_tool(&plan, Some(gate.clone())).into_arc();
		let res = tool.execute(json!({ "outcome": "right", "note": "Clear and accurate." }), ToolContext { tool_call_id: "g1".into(), abort: Abort::new() }).await.unwrap();
		assert!(!res["isError"].truthy());
		assert_eq!(res["details"]["targetCallId"], json!("e1"));
		assert_eq!(res["details"]["nodeId"], json!("tpc_1"));
		let ended = gate.topic_ended().unwrap();
		assert_eq!((ended.node_id.as_str(), ended.stored, ended.needs_stop), ("tpc_1", false, true));
		// Grading the same answer twice in one turn is refused.
		let again = tool.execute(json!({ "outcome": "right", "note": "Again." }), ToolContext { tool_call_id: "g2".into(), abort: Abort::new() }).await.unwrap();
		assert!(again["isError"].truthy());
	}
}
