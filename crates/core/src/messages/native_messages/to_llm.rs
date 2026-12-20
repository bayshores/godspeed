//! The one model-facing seam: the record becomes what the provider is sent.

use std::collections::{HashMap, HashSet};

use gs_json::{Json, Obj, json};

use crate::messages::role::Role;
use crate::messages::tool_calls;
use super::scans::is_passed_over_pick;
use super::side_questions::{SIDE_PENDING_TEXT, side_answer_lead, side_held_questions};
use crate::messages::compaction_marks::{active_compaction_of, is_spent_summary, kept_index_for};
use crate::messages::lesson_markers::{PLAN_ENDED, PLAN_RESUMED, is_ui_only};
use gs_json::js_text::js_string;

/// The wording for an aborted turn's unanswered calls. Kept verbatim so the model's view never
/// drifts.
pub(super) const INTERRUPTED_TEXT: &str = "The question was interrupted — the learner never answered; continue without holding a result for it.";

/// A one-text-part content array.
fn text_content(text: impl Into<Json>) -> Json {
	Json::Arr(vec![json!({ "type": "text", "text": text.into() })])
}

/// A user message for the wire; the timestamp is copied only when the source has one.
fn user_message(content: Json, source: &Json) -> Json {
	let mut out: Obj = [("role", Json::from(Role::User.as_str())), ("content", content)].into_iter().collect();
	out.insert_present("timestamp", source.get("timestamp"));
	Json::Obj(out)
}

/// The record's messages as the provider protocol needs them.
///
/// - User, assistant and tool result messages pass through as they are, minus our `id` and `side`.
/// - Markers become user messages carrying their text; plan blocks and problem dismissals are
///   view-only and dropped, as is a pick from Ideas the learner went past before it ran.
/// - A compaction marker that names its first kept message replaces everything before it.
/// - A question a side question was asked around gets a pending result at its call, and the
///   learner's later answer arrives where it happened, as their message.
/// - A tool call with no result after it (an aborted turn) gets the interrupted result the
///   protocol demands.
pub fn to_llm_messages(messages: &[Json]) -> Vec<Json> {
	let active = active_compaction_of(messages);
	let mut start = 0;
	let mut head: Option<Json> = None;
	if let Some(marker) = active
		&& let Some(kept) = kept_index_for(messages, marker).filter(|&k| k > 0)
	{
		start = kept;
		head = Some(user_message(text_content(marker["content"].clone()), marker));
	}
	// The system message the agent seeds first carries the prompt and tools; the cut never drops
	// it, and it goes ahead of the compaction head.
	let leading = messages.first().filter(|m| Role::System.is(m));
	let mut out: Vec<Json> = leading.into_iter().cloned().collect();
	let has_head = head.is_some();
	out.extend(head);
	// A call is answered when its id has a result after it; some providers reuse ids.
	let mut last_result_at: HashMap<&str, usize> = HashMap::new();
	for (j, m) in messages.iter().enumerate() {
		if let Some(id) = m["toolCallId"].as_str().filter(|_| Role::ToolResult.is(m)) {
			last_result_at.insert(id, j);
		}
	}
	let side_held = side_held_questions(messages);
	// Track non-held assistant tool calls awaiting their matching toolResult so model-visible
	// bookkeeping markers (like `plan-resumed`) never land between `toolCall` and `toolResult`.
	let mut pending_tool_results: HashSet<&str> = HashSet::new();
	let mut deferred_markers: Vec<Json> = Vec::new();
	for (i, m) in messages.iter().enumerate().skip(if leading.is_some() { start.max(1) } else { start }) {
		match Role::of(m) {
			Some(Role::Custom) => {
				let custom_type = m["customType"].as_str();
				if is_ui_only(custom_type) {
					continue;
				}
				if is_spent_summary(m, active, has_head) || is_passed_over_pick(messages, i) {
					continue;
				}
				let files = m["attachments"].items().iter().cloned();
				let content = std::iter::once(json!({ "type": "text", "text": m["content"].clone() })).chain(files).collect();
				let msg = user_message(content, m);
				if !pending_tool_results.is_empty() && matches!(custom_type, Some(PLAN_ENDED | PLAN_RESUMED)) {
					deferred_markers.push(msg);
				} else {
					out.push(msg);
				}
				continue;
			}
			Some(Role::ToolResult) => {
				let held = m["toolCallId"].as_str().and_then(|id| side_held.get(id)).filter(|h| i > h.side_at);
				if let Some(held) = held {
					// The answer record first, then its files.
					let parts = m["content"].items();
					let lead = side_answer_lead(&messages[held.call_at], m["toolCallId"].str_or_empty());
					let answer = parts.first().filter(|a| a["type"].as_str() == Some("text")).map_or_else(String::new, |a| js_string(a.get("text")));
					let content = std::iter::once(json!({ "type": "text", "text": format!("{lead}{answer}") })).chain(parts.iter().skip(1).cloned()).collect();
					out.push(user_message(content, m));
					continue;
				}
			}
			_ => {}
		}
		let mut native = m.clone();
		if let Some(o) = native.as_obj_mut() {
			o.remove("id");
			o.remove("side");
		}
		out.push(native);
		if Role::ToolResult.is(m) {
			if let Some(id) = m["toolCallId"].as_str() {
				pending_tool_results.remove(id);
			}
			if pending_tool_results.is_empty() && !deferred_markers.is_empty() {
				out.append(&mut deferred_markers);
			}
		} else if Role::Assistant.is(m) {
			for call in tool_calls(m) {
				let id = call["id"].as_str();
				let held = id.is_some_and(|id| side_held.contains_key(id));
				if !held && id.and_then(|id| last_result_at.get(id)).is_some_and(|&j| j > i) {
					if let Some(id) = id {
						pending_tool_results.insert(id);
					}
					continue;
				}
				let mut result: Obj = [("role", Json::from(Role::ToolResult.as_str()))].into_iter().collect();
				result.insert_present("toolCallId", call.get("id"));
				result.insert_present("toolName", call.get("name"));
				result.insert("content", text_content(if held { SIDE_PENDING_TEXT } else { INTERRUPTED_TEXT }));
				result.insert("isError", false);
				result.insert_present("timestamp", m.get("timestamp"));
				out.push(Json::Obj(result));
			}
		}
	}
	if !deferred_markers.is_empty() {
		out.append(&mut deferred_markers);
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::messages::app_notes::app_note_for;
	use crate::messages::input_events::ChatInput;

	fn quiz_call(id: &str) -> Json {
		json!({ "id": "m1", "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "question": "?" } }], "timestamp": 5 })
	}

	#[test]
	fn records_lose_their_ids_and_markers_become_user_messages() {
		let messages = vec![
			json!({ "id": "u1", "role": "user", "content": "hi", "timestamp": 1, "side": true }),
			json!({ "id": "k1", "role": "custom", "customType": "plan-block", "content": "", "timestamp": 2 }),
			json!({ "id": "k2", "role": "custom", "customType": "practice-thinking", "content": "t", "attachments": [{ "type": "image" }], "timestamp": 3 }),
		];
		assert_eq!(
			to_llm_messages(&messages),
			vec![
				json!({ "role": "user", "content": "hi", "timestamp": 1 }),
				json!({ "role": "user", "content": [{ "type": "text", "text": "t" }, { "type": "image" }], "timestamp": 3 }),
			]
		);
	}

	#[test]
	fn a_pick_from_ideas_the_learner_went_past_before_it_ran_is_not_in_the_models_view() {
		let pick = json!({ "id": "i1", "role": "custom", "customType": "idea", "content": "[IDEA] Quiz me", "display": true, "timestamp": 1 });
		let typed = json!({ "id": "u1", "role": "user", "content": "Explain priors instead", "timestamp": 2 });
		let reply = json!({ "id": "a1", "role": "assistant", "content": [{ "type": "text", "text": "Priors first." }], "timestamp": 3 });
		assert_eq!(to_llm_messages(std::slice::from_ref(&pick)), vec![json!({ "role": "user", "content": [{ "type": "text", "text": "[IDEA] Quiz me" }], "timestamp": 1 })]);
		let went_past = to_llm_messages(&[pick.clone(), typed.clone()]);
		assert_eq!(went_past, vec![json!({ "role": "user", "content": "Explain priors instead", "timestamp": 2 })], "a pick the learner went past reached the model");
		let carried_out = to_llm_messages(&[pick, reply, typed]);
		assert_eq!(carried_out.len(), 3, "a pick the teacher answered stays in the model's view: {carried_out:?}");
	}

	#[test]
	fn ui_only_markers_never_reach_the_agent_and_app_notes_do() {
		let marker = |custom_type: &str, content: &str, at: i64| json!({ "id": custom_type, "role": "custom", "customType": custom_type, "content": content, "timestamp": at });
		let messages = vec![
			marker("keep-going", "", 1),
			marker("problem-dismissed", "", 2),
			marker("plan-block", "", 3),
			marker("app-note", "[Resumed] He came back to this session after a stop.", 4),
			marker("opener-answer", "[Opener] Cross-validation: he skipped it.", 5),
		];
		assert_eq!(
			to_llm_messages(&messages),
			vec![
				json!({ "role": "user", "content": [{ "type": "text", "text": "[Resumed] He came back to this session after a stop." }], "timestamp": 4 }),
				json!({ "role": "user", "content": [{ "type": "text", "text": "[Opener] Cross-validation: he skipped it." }], "timestamp": 5 }),
			]
		);
	}

	#[test]
	fn questions_from_earlier_reach_the_agent_as_one_line_only() {
		let review = |topic: &str, at: i64| {
			let details = json!({ "of": { "chatId": "c0", "toolCallId": "t0" }, "nodeId": "n", "topic": topic, "quiz": { "question": "?" }, "answer": { "kind": "quiz", "correct": true, "answers": [{ "label": "A" }], "confidence": 80 } });
			json!({ "id": topic, "role": "custom", "customType": "review", "content": "", "display": true, "details": details, "timestamp": at })
		};
		let mut messages = vec![review("Eigenvalues", 1), review("Gradient descent", 2)];
		let note = app_note_for(&json!({ "messages": messages }), &ChatInput::Next, None, None).unwrap();
		messages.push(note);
		messages.push(json!({ "id": "n", "role": "custom", "customType": "practice-next", "content": "[NEXT PROBLEM]", "timestamp": 3 }));
		let seen = to_llm_messages(&messages);
		let texts: Vec<&str> = seen.iter().filter_map(|m| m["content"][0]["text"].as_str()).collect();
		assert_eq!(texts, ["[From earlier] Eigenvalues right, sure 4 of 5. Gradient descent right, sure 4 of 5.", "[NEXT PROBLEM]"]);
	}

	#[test]
	fn a_keep_verdict_and_a_dropped_analogy_reach_the_agent_as_lines_only() {
		let keep = json!({ "text": "Lambda prices large weights.", "fits": "The leash fits one part.", "stops": "It stops at new data." });
		let mut messages = vec![
			json!({ "id": "m5", "role": "assistant", "content": [{ "type": "toolCall", "id": "q5", "name": "quiz", "arguments": { "nodeId": "reg", "keep": keep } }], "timestamp": 1 }),
			json!({ "id": "k", "role": "custom", "customType": "keep-check", "content": "", "details": { "quizCallId": "q5", "keep": "shown", "fits": true, "phrase": true }, "timestamp": 2 }),
			json!({ "id": "a", "role": "toolResult", "toolCallId": "q5", "toolName": "quiz", "content": [{ "type": "text", "text": "{}" }], "details": { "kind": "quiz", "correct": true }, "timestamp": 3 }),
			json!({ "id": "d", "role": "custom", "customType": "analogy-drop", "content": "", "details": { "of": "q5" }, "timestamp": 4 }),
			json!({ "id": "p", "role": "custom", "customType": "phrase-drop", "content": "", "details": { "of": "q5" }, "timestamp": 5 }),
		];
		let note = app_note_for(&json!({ "messages": messages }), &ChatInput::Next, None, None).unwrap();
		messages.push(note);
		let seen = to_llm_messages(&messages);
		assert_eq!(seen.len(), 3, "the call, its answer and the note");
		assert_eq!(seen[2]["content"][0]["text"], json!("[Analogy dropped] reg: \"The leash fits one part\""));
	}

	#[test]
	fn an_unanswered_call_gets_the_interrupted_result() {
		let out = to_llm_messages(&[quiz_call("q1")]);
		assert_eq!(out.len(), 2);
		assert_eq!(out[1], json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "content": [{ "type": "text", "text": INTERRUPTED_TEXT }], "isError": false, "timestamp": 5 }));
		let answered = to_llm_messages(&[quiz_call("q1"), json!({ "role": "toolResult", "toolCallId": "q1", "content": [] })]);
		assert_eq!(answered.len(), 2);
	}

	#[test]
	fn a_side_question_holds_the_answer_back_to_its_own_place() {
		let messages = vec![
			quiz_call("q1"),
			json!({ "id": "s", "role": "user", "content": "why?", "side": true, "timestamp": 6 }),
			json!({ "role": "toolResult", "toolCallId": "q1", "content": [{ "type": "text", "text": "{\"a\":1}" }, { "type": "image" }], "timestamp": 7 }),
		];
		let out = to_llm_messages(&messages);
		assert_eq!(out[1]["content"][0]["text"], json!(SIDE_PENDING_TEXT));
		assert_eq!(out[2], json!({ "role": "user", "content": "why?", "timestamp": 6 }));
		assert_eq!(out[3], json!({ "role": "user", "content": [{ "type": "text", "text": "The learner answered your open question: {\"a\":1}" }, { "type": "image" }], "timestamp": 7 }));
	}

	#[test]
	fn a_figure_shown_during_a_side_question_reaches_the_agent_before_the_answer() {
		let messages = vec![
			quiz_call("q1"),
			json!({ "id": "s", "role": "user", "content": "draw it?", "side": true, "timestamp": 6 }),
			json!({ "id": "r", "role": "assistant", "content": [{ "type": "toolCall", "id": "v1", "name": "visual", "arguments": {} }], "timestamp": 7 }),
			json!({ "id": "a", "role": "toolResult", "toolCallId": "v1", "toolName": "visual", "content": [], "timestamp": 8 }),
			json!({ "id": "f", "role": "custom", "customType": "subagent-steer", "content": "The figure is drawn.", "timestamp": 9 }),
			json!({ "role": "toolResult", "toolCallId": "q1", "content": [{ "type": "text", "text": "B" }], "timestamp": 10 }),
		];
		let out = to_llm_messages(&messages);
		let roles: Vec<&str> = out.iter().map(|m| m["role"].as_str().unwrap()).collect();
		// Every result follows its own call; the figure and the answer are messages.
		assert_eq!(roles, ["assistant", "toolResult", "user", "assistant", "toolResult", "user", "user"]);
		assert_eq!(out[6]["content"][0]["text"], json!("The learner answered your open question: B"));
	}

	#[test]
	fn plan_resumed_between_tool_call_and_tool_result_is_deferred_after_tool_result() {
		let messages = vec![
			quiz_call("q_free"),
			json!({ "id": "pr1", "role": "custom", "customType": PLAN_RESUMED, "content": "[Plan resumed] Resumed.", "timestamp": 6 }),
			json!({ "id": "r1", "role": "toolResult", "toolCallId": "q_free", "toolName": "quiz", "content": [{ "type": "text", "text": "{\"a\":1}" }], "isError": false, "timestamp": 7 }),
		];
		let out = to_llm_messages(&messages);
		let roles: Vec<&str> = out.iter().map(|m| m["role"].as_str().unwrap()).collect();
		assert_eq!(roles, ["assistant", "toolResult", "user"], "plan-resumed must land after matching toolResult");
		assert_eq!(out[1]["toolCallId"], json!("q_free"));
		assert_eq!(out[2]["content"][0]["text"], json!("[Plan resumed] Resumed."));

		// When the quiz has not been answered yet, synthetic interrupted toolResult lands first,
		// then the plan-resumed user message.
		let unanswered = to_llm_messages(&messages[..2]);
		let unanswered_roles: Vec<&str> = unanswered.iter().map(|m| m["role"].as_str().unwrap()).collect();
		assert_eq!(unanswered_roles, ["assistant", "toolResult", "user"]);
		assert_eq!(unanswered[1]["content"][0]["text"], json!(INTERRUPTED_TEXT));
		assert_eq!(unanswered[2]["content"][0]["text"], json!("[Plan resumed] Resumed."));
	}

	#[test]
	fn the_compaction_head_replaces_everything_before_the_cut() {
		let messages = vec![
			json!({ "id": "sys", "role": "system", "content": "prompt" }),
			json!({ "id": "a", "role": "user", "content": "old" }),
			json!({ "id": "b", "role": "user", "content": "kept", "timestamp": 2 }),
			json!({ "id": "c", "role": "custom", "customType": "compaction", "content": "summary", "details": { "firstKeptMessageId": "b" }, "timestamp": 9 }),
		];
		assert_eq!(
			to_llm_messages(&messages),
			vec![
				messages[0].clone(),
				json!({ "role": "user", "content": [{ "type": "text", "text": "summary" }], "timestamp": 9 }),
				json!({ "role": "user", "content": "kept", "timestamp": 2 }),
			]
		);
		// A cut naming a missing message renders everything, the marker as text.
		let lost = vec![messages[1].clone(), json!({ "id": "c", "role": "custom", "customType": "compaction", "content": "s", "details": { "firstKeptMessageId": "gone" }, "timestamp": 9 })];
		assert_eq!(to_llm_messages(&lost).len(), 2);

		// An earlier summary inside the kept part is not sent again: the active one carries it.
		let mut twice = messages.clone();
		twice.push(json!({ "id": "d", "role": "custom", "customType": "compaction", "content": "newer summary", "details": { "firstKeptMessageId": "b" }, "timestamp": 10 }));
		assert_eq!(
			to_llm_messages(&twice),
			vec![
				messages[0].clone(),
				json!({ "role": "user", "content": [{ "type": "text", "text": "newer summary" }], "timestamp": 10 }),
				json!({ "role": "user", "content": "kept", "timestamp": 2 }),
			]
		);

		// Even when the active cut points to a missing message, earlier summaries are still skipped.
		let mut lost_twice = messages.clone();
		lost_twice.push(json!({ "id": "d", "role": "custom", "customType": "compaction", "content": "newer summary", "details": { "firstKeptMessageId": "gone" }, "timestamp": 10 }));
		let rendered = to_llm_messages(&lost_twice);
		assert_eq!(
			rendered,
			vec![
				messages[0].clone(),
				json!({ "role": "user", "content": "old" }),
				json!({ "role": "user", "content": "kept", "timestamp": 2 }),
				json!({ "role": "user", "content": [{ "type": "text", "text": "newer summary" }], "timestamp": 10 }),
			]
		);
	}
}
