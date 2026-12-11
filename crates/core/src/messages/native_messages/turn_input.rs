//! What a lesson's agent session is sent when a turn starts: only the record past the message it
//! last saw. The session keeps its own history, so its own replies and tool results are never
//! sent again.

use std::collections::HashSet;

use gs_json::js_text::js_string;
use gs_json::{Json, json, stringify};

use super::flat::render_message;
use super::scans::is_passed_over_pick;
use super::side_questions::{SIDE_PENDING_TEXT, side_answer_lead, side_held_questions};
use super::to_llm::INTERRUPTED_TEXT;
use crate::messages::compaction_marks::{active_compaction_of, is_spent_summary, kept_index_for};
use crate::messages::lesson_markers::is_ui_only;
use crate::messages::role::Role;
use crate::messages::tool_calls;

fn text_part(text: impl Into<Json>) -> Json {
	json!({ "type": "text", "text": text.into() })
}

/// A message's content as parts: a plain string is one text part; text and image blocks stay.
fn content_parts(content: &Json) -> Vec<Json> {
	match content {
		Json::Str(text) if !text.is_empty() => vec![text_part(text.as_str())],
		Json::Arr(blocks) => blocks.iter().filter(|b| matches!(b["type"].as_str(), Some("text" | "image"))).filter(|b| b["type"].as_str() != Some("text") || !b["text"].str_or_empty().is_empty()).cloned().collect(),
		_ => Vec::new(),
	}
}

/// The turn's input as content parts (`{type: "text", text}` and `{type: "image", data,
/// mimeType}`), from the record past `seen`, the id of the last message the session saw.
///
/// - With no `seen` (a new session) it starts at the active summary, then the kept tail; with no
///   summary, at the start of the record.
/// - The learner's messages go as they are, markers as their text with their files (a pick from
///   Ideas the learner went past before it ran goes not at all), an answer to a call the session
///   made as text after `side_answer_lead`.
/// - Any other reply or result (the history a new session needs, a call godspeed wrote itself)
///   goes as one line of its flattened JSON. A question in it with no answer yet gets the result
///   the old model view gave it: still open behind a side question, or interrupted.
pub fn turn_input(messages: &[Json], seen: Option<&str>) -> Vec<Json> {
	let seen_at = seen.and_then(|id| messages.iter().position(|m| m["id"].as_str() == Some(id)));
	let mut out = Vec::new();
	let active = active_compaction_of(messages);
	let mut summary_first = false;
	let from = match seen_at {
		Some(at) => at + 1,
		None => match active.and_then(|marker| kept_index_for(messages, marker).filter(|&kept| kept > 0).map(|kept| (marker, kept))) {
			Some((marker, kept)) => {
				out.push(text_part(js_string(marker.get("content"))));
				summary_first = true;
				kept
			}
			None => 0,
		},
	};
	// The calls the session made itself: their results past `seen` are the learner's answers.
	let made: HashSet<&str> = seen_at.map_or_else(HashSet::new, |at| messages[..=at].iter().filter(|m| Role::Assistant.is(m)).flat_map(tool_calls).filter_map(|c| c["id"].as_str()).collect());
	let answered: HashSet<&str> = messages.iter().filter(|m| Role::ToolResult.is(m)).filter_map(|m| m["toolCallId"].as_str()).collect();
	let held = side_held_questions(messages);
	let flat = |m: &Json| render_message(m).map(|flat| text_part(stringify(&flat)));
	for (at, m) in messages.iter().enumerate().skip(from) {
		match Role::of(m) {
			Some(Role::System) => {}
			Some(Role::User) => out.extend(content_parts(&m["content"])),
			Some(Role::Custom) => {
				let custom_type = m["customType"].as_str();
				// An active session already holds its own history, so a compaction marker past `seen`
				// never goes as raw text; a new session sends only the active summary.
				if is_ui_only(custom_type) || (seen_at.is_some() && custom_type == Some("compaction")) || is_spent_summary(m, active, summary_first) || is_passed_over_pick(messages, at) {
					continue;
				}
				out.push(text_part(m["content"].clone()));
				out.extend(m["attachments"].items().iter().cloned());
			}
			Some(Role::ToolResult) if m["toolCallId"].as_str().is_some_and(|id| made.contains(id)) => {
				let call_id = m["toolCallId"].str_or_empty();
				let asker = messages.iter().rev().find(|a| Role::Assistant.is(a) && tool_calls(a).any(|c| c["id"].as_str() == Some(call_id)));
				let lead = asker.map_or_else(|| side_answer_lead(&Json::Null, call_id), |asker| side_answer_lead(asker, call_id));
				let parts = m["content"].items();
				let answer = parts.first().filter(|a| a["type"].as_str() == Some("text")).map_or_else(String::new, |a| js_string(a.get("text")));
				out.push(text_part(format!("{lead}{answer}")));
				out.extend(
					parts
						.iter()
						.skip(1)
						.filter(|p| (p["type"].as_str() == Some("text") && !p["text"].str_or_empty().is_empty()) || p["type"].as_str() == Some("image"))
						.cloned(),
				);
			}
			_ => {
				out.extend(flat(m));
				for call in tool_calls(m).filter(|_| Role::Assistant.is(m)) {
					let id = call["id"].str_or_empty();
					let open = held.contains_key(id);
					if !open && answered.contains(id) {
						continue;
					}
					let text = if open { SIDE_PENDING_TEXT } else { INTERRUPTED_TEXT };
					out.extend(flat(&json!({ "role": Role::ToolResult.as_str(), "toolCallId": id, "toolName": call["name"], "content": [text_part(text)], "isError": false })));
				}
			}
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn quiz(id: &str) -> Json {
		json!({ "id": format!("a_{id}"), "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "question": "2 + 2?" } }] })
	}

	#[test]
	fn a_pick_from_ideas_the_learner_went_past_before_it_ran_is_not_sent() {
		let pick = json!({ "id": "i1", "role": "custom", "customType": "idea", "content": "[IDEA] Quiz me", "display": true });
		let typed = json!({ "id": "u2", "role": "user", "content": "Explain priors instead" });
		assert_eq!(turn_input(std::slice::from_ref(&pick), None), vec![text_part("[IDEA] Quiz me")], "Try again sends it again");
		assert_eq!(turn_input(&[pick, typed], None), vec![text_part("Explain priors instead")]);
	}

	#[test]
	fn only_the_record_past_seen_is_sent() {
		let messages = vec![json!({ "id": "u1", "role": "user", "content": "Teach me sums" }), quiz("q1"), json!({ "id": "r1", "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "content": [{ "type": "text", "text": "{\"pick\":\"4\"}" }] })];
		assert_eq!(turn_input(&messages, Some("a_q1")), vec![text_part("The learner answered your open question: {\"pick\":\"4\"}")]);
		assert_eq!(turn_input(&messages, Some("r1")), Vec::<Json>::new());
	}

	#[test]
	fn a_seen_id_not_in_the_record_starts_over() {
		let messages = vec![json!({ "id": "u1", "role": "user", "content": "hi" })];
		assert_eq!(turn_input(&messages, Some("gone")), vec![text_part("hi")]);
	}

	#[test]
	fn a_new_session_reads_the_active_summary_and_no_earlier_one() {
		let marker = |id: &str, kept: &str| json!({ "id": id, "role": "custom", "customType": "compaction", "content": format!("summary {id}"), "details": { "firstKeptMessageId": kept } });
		let messages = vec![
			json!({ "id": "u1", "role": "user", "content": "old" }),
			json!({ "id": "u2", "role": "user", "content": "kept" }),
			marker("c1", "u2"),
			json!({ "id": "u3", "role": "user", "content": "newer" }),
			marker("c2", "u2"),
		];
		assert_eq!(turn_input(&messages, None), vec![text_part("summary c2"), text_part("kept"), text_part("newer")]);
		// With no cut to start from, the active summary is sent where it stands and older ones stay out.
		let uncut = vec![messages[0].clone(), marker("c1", "u1"), marker("c2", "u1")];
		assert_eq!(turn_input(&uncut, None), vec![text_part("old"), text_part("summary c2")]);
		// A cut pointing to a missing message still omits older summaries.
		let missing = vec![messages[0].clone(), marker("c1", "u1"), marker("c2", "gone")];
		assert_eq!(turn_input(&missing, None), vec![text_part("old"), text_part("summary c2")]);
		// An empty summary does not crash or emit earlier summaries.
		let empty = vec![
			json!({ "id": "u1", "role": "user", "content": "old" }),
			json!({ "id": "u2", "role": "user", "content": "kept" }),
			marker("c1", "u2"),
			json!({ "id": "c2", "role": "custom", "customType": "compaction", "content": "", "details": { "firstKeptMessageId": "u2" } }),
		];
		assert_eq!(turn_input(&empty, None), vec![text_part(""), text_part("kept")]);
	}

	#[test]
	fn an_active_session_never_receives_compaction_markers_past_seen() {
		let marker = |id: &str, kept: &str| json!({ "id": id, "role": "custom", "customType": "compaction", "content": format!("summary {id}"), "details": { "firstKeptMessageId": kept } });
		let messages = vec![
			json!({ "id": "u1", "role": "user", "content": "first" }),
			marker("c1", "u1"),
			json!({ "id": "u2", "role": "user", "content": "seen here" }),
			marker("c2", "u2"),
			json!({ "id": "c3", "role": "custom", "customType": "compaction", "content": "unlinked marker", "details": {} }),
			json!({ "id": "u3", "role": "user", "content": "next question" }),
		];
		assert_eq!(turn_input(&messages, Some("u2")), vec![text_part("next question")]);
		assert_eq!(turn_input(&messages, Some("u1")), vec![text_part("seen here"), text_part("next question")]);
	}

	#[test]
	fn wrong_quiz_answer_guidance_is_forwarded_in_turn_input() {
		let q = json!({
			"id": "a_q1",
			"role": "assistant",
			"content": [{
				"type": "toolCall",
				"id": "q1",
				"name": "quiz",
				"arguments": {
					"type": "check",
					"question": "2 + 2?",
					"options": [{ "label": "4", "value": "a" }, { "label": "5", "value": "b" }],
					"correctAnswer": "a",
				},
			}],
		});
		let result = crate::messages::native_messages::new_answer_result(
			"q1",
			"quiz",
			&json!({ "kind": "quiz", "correct": false, "answers": [{ "index": 1, "label": "5", "value": "b" }] }),
			Some(&q["content"][0]["arguments"]),
			&[],
		);
		let messages = vec![json!({ "id": "u1", "role": "user", "content": "Teach me sums" }), q, result];
		let sent = turn_input(&messages, Some("a_q1"));
		assert_eq!(sent.len(), 2, "turn_input must forward the wrong-answer note instead of dropping non-image parts");
		let guidance = sent[1]["text"].str_or_empty();
		assert!(guidance.contains(r#"Learner picked: "5"."#) && guidance.contains(r#"Expected: "4"."#), "{guidance}");
		assert!(guidance.contains("Required first sentence"), "{guidance}");
	}
}
