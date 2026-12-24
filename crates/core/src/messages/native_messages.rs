//! The lesson record's message shapes and what
//! builds them. A message is the pi message plus our `id`; markers are `role: "custom"`. The
//! scans, the side-question rules, the context cards and the model-facing projection live in the
//! folder beside this file and are re-exported here under their TypeScript module's name, with
//! the flat form an outside reader gets and what a lesson's agent session is sent each turn.

use std::collections::HashSet;

use gs_base::{clock, text};
use gs_json::{Json, Obj, json, stringify};

use crate::messages::role::Role;
use super::citations::cites_in_words;
use super::message_id::new_message_id;
use crate::contracts::chat::{HANDOFF_TEXT, conclude_ack_text, NEXT_PROBLEM_TEXT, WRONG_ANSWER_NOTE, open_problem_text};
use crate::contracts::ideas::{IdeaOn, IdeaPick, idea_text};
use crate::session::question_core::{coerce_correct_answer, compact_answer_for_model, is_prediction};
use crate::study::progress::answer_outcome;
use super::tool_calls;

mod context_cards;
mod flat;
mod scans;
mod side_questions;
mod to_llm;
mod turn_input;

pub use context_cards::{format_space_files, space_card_text, space_files_text, new_space_context_message, new_graph_context_message, new_study_context_message};
pub use scans::{active_problem_of, awaits_reply, dangling_question_of, has_probe_done, must_answer_first_with, pending_problem_dismissal_of, problem_input_for_conclude, retry_context};
pub(crate) use scans::{ActiveProblem, DanglingQuestion, active_problem_checked, is_bookkeeping, is_cut_reply, must_answer_first, must_answer_first_checked};
pub use side_questions::{SIDE_ANSWER_LEAD, is_side_turn, open_question_held, side_held_questions};
pub use to_llm::to_llm_messages;
pub use turn_input::turn_input;

pub(crate) const SEND_TO_USER_TOOL: &str = "send_to_user";

/// The practice agent's two tools (the conclude-before-next-problem gate's vocabulary).
pub const PRACTICE_PROBLEM_TOOL: &str = "problem";
pub const PRACTICE_CONCLUDE_TOOL: &str = "conclude";
/// Homework's call that opens the part the learner works on now, in the problem's pane.
pub const HOMEWORK_PART_TOOL: &str = "part";

/// The text of a `send_to_user` call block, when it has a non-blank message.
pub fn send_to_user_text(block: &Json) -> Option<String> {
	if block["type"].as_str() != Some("toolCall") || block["name"].as_str() != Some(SEND_TO_USER_TOOL) {
		return None;
	}
	block["arguments"]["message"].as_str().filter(|m| !text::trim(m).is_empty()).map(str::to_owned)
}

/// The text a message shows the learner, for a reader of plain text: `shown_text_of` with its source
/// marks written out in words.
pub fn user_facing_text_of(content: &Json, failed: Option<&HashSet<String>>) -> Vec<String> {
	shown_text_of(content, failed).iter().map(|text| cites_in_words(text)).collect()
}

/// The text a message shows the learner as it is stored, source marks and all, for a reader that
/// draws them: plain text blocks and `send_to_user` messages, minus the calls in `failed`.
pub fn shown_text_of(content: &Json, failed: Option<&HashSet<String>>) -> Vec<String> {
	match content {
		Json::Str(s) => {
			if text::trim(s).is_empty() {
				vec![]
			} else {
				vec![s.clone()]
			}
		}
		Json::Arr(blocks) => blocks
			.iter()
			.filter(|b| b.as_obj().is_some())
			.filter(|b| !(b["type"].as_str() == Some("toolCall") && failed.is_some_and(|f| b["id"].as_str().is_some_and(|id| f.contains(id)))))
			.filter_map(|b| if b["type"].as_str() == Some("text") { b["text"].as_str().map(str::to_owned) } else { send_to_user_text(b) })
			.filter(|t| !text::trim(t).is_empty())
			.collect(),
		_ => vec![],
	}
}

/// The `send_to_user` calls whose message never reached the learner (an error result, or a
/// reply that stopped with an error or an abort).
pub fn failed_output_call_ids(messages: &[Json]) -> HashSet<String> {
	let mut failed = HashSet::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::ToolResult) if m["toolName"].as_str() == Some(SEND_TO_USER_TOOL) && m["isError"].truthy() => {
				if let Some(id) = m["toolCallId"].as_str() {
					failed.insert(id.to_owned());
				}
			}
			Some(Role::Assistant) if is_cut_reply(m) => {
				for b in tool_calls(m) {
					if b["name"].as_str() == Some(SEND_TO_USER_TOOL)
						&& let Some(id) = b["id"].as_str()
					{
						failed.insert(id.to_owned());
					}
				}
			}
			_ => {}
		}
	}
	failed
}

fn now() -> Json {
	Json::from(clock::now_ms())
}

/// A marker message: `content` is what the model reads, `details` what the view shows.
pub(crate) fn marker(id: String, custom_type: &str, content: impl Into<Json>, display: bool, details: Json) -> Obj {
	[
		("id", Json::from(id)),
		("role", Role::Custom.as_str().into()),
		("customType", custom_type.into()),
		("content", content.into()),
		("display", display.into()),
		("details", details),
		("timestamp", now()),
	]
	.into_iter()
	.collect()
}

/// A learner-authored user message. Files ride as content parts after the text; a message with
/// files may have no text.
pub fn new_user_message(text: &str, attachments: &[Json]) -> Json {
	let content = if attachments.is_empty() {
		Json::from(text)
	} else {
		let lead = (!gs_base::text::trim(text).is_empty()).then(|| json!({ "type": "text", "text": text }));
		lead.into_iter().chain(attachments.iter().cloned()).collect()
	};
	json!({ "id": new_message_id(), "role": Role::User.as_str(), "content": content, "timestamp": clock::now_ms() })
}

/// A side question: the learner asks the teacher something while a question or problem waits.
/// The question stays open around it.
pub fn new_side_question(text: &str, attachments: &[Json]) -> Json {
	let mut message = new_user_message(text, attachments);
	if let Some(o) = message.as_obj_mut() {
		o.insert("side", true);
	}
	message
}

/// A steered user message (mid-turn composer steering) with the client-minted steer id.
pub fn new_user_steer(text: &str, id: &str) -> Json {
	json!({ "id": id, "role": Role::User.as_str(), "content": text, "timestamp": clock::now_ms() })
}

/// The learner's `line`, sent while a reply was being written, as it joins `messages`: beside the
/// question that waits there, which a plain message would close.
pub fn beside_open_question(messages: &[Json], mut line: Json) -> Json {
	if dangling_question_of(messages).is_some()
		&& let Some(o) = line.as_obj_mut()
	{
		o.insert("side", true);
	}
	line
}

/// Labels of the option(s) the learner picked, in order.
fn picked_option_labels(answer: &Json) -> Vec<String> {
	answer["answers"]
		.items()
		.iter()
		.filter_map(|a| a["label"].as_str().or_else(|| a["value"].as_str()).map(text::trim).filter(|s| !s.is_empty()).map(str::to_owned))
		.collect()
}

/// Labels of the expected correct option(s) from the original quiz call's `options` and
/// `correctAnswer`.
fn expected_option_labels(question_input: &Json) -> Vec<String> {
	let options = question_input["options"].items();
	let mut pairs: Vec<(String, String)> = Vec::new();
	for option in options {
		let label = text::trim(option["label"].str_or_empty());
		if label.is_empty() {
			continue;
		}
		let value = text::trim(option["value"].str_or_empty());
		let key = if value.is_empty() { label } else { value };
		pairs.push((key.to_owned(), label.to_owned()));
	}
	let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
	let mut expected = Vec::new();
	for want in coerce_correct_answer(&question_input["correctAnswer"], &keys) {
		if let Some((_, label)) = pairs.iter().find(|(k, _)| k == &want)
			&& !expected.contains(label)
		{
			expected.push(label.clone());
		}
	}
	expected
}

fn format_quoted_list(items: &[String]) -> String {
	items.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", ")
}

/// Model-facing note attached to a wrong graded quiz answer so the teacher always sees the
/// learner's chosen option(s) alongside the expected answer(s) before replying.
fn wrong_answer_feedback(answer: &Json, question_input: Option<&Json>) -> Option<String> {
	if answer_outcome(answer) != Some("wrong") {
		return None;
	}
	if is_prediction(question_input.unwrap_or(&Json::Null), answer) {
		return None;
	}
	let picked = picked_option_labels(answer);
	let expected = question_input.map(expected_option_labels).unwrap_or_default();
	let mut parts = Vec::new();
	if !picked.is_empty() {
		parts.push(format!("Learner picked: {}.", format_quoted_list(&picked)));
	}
	if !expected.is_empty() {
		parts.push(format!("Expected: {}.", format_quoted_list(&expected)));
	}
	if parts.is_empty() {
		Some(WRONG_ANSWER_NOTE.to_owned())
	} else {
		let rest = WRONG_ANSWER_NOTE.strip_prefix("Wrong. ").unwrap_or(WRONG_ANSWER_NOTE);
		Some(format!("Wrong. {} {rest}", parts.join(" ")))
	}
}

/// The learner's answer: the question call's tool result. The model sees the compact record (with
/// wrong-answer guidance naming the learner's pick vs. the expected answer from `question_input`
/// after a wrong graded quiz), `details` keeps the full graded answer for the record and the view,
/// and the answer's files follow as content parts.
pub fn new_answer_result(tool_call_id: &str, tool_name: &str, answer: &Json, question_input: Option<&Json>, attachments: &[Json]) -> Json {
	let record = json!({ "type": "text", "text": stringify(&compact_answer_for_model(answer)) });
	let wrong = wrong_answer_feedback(answer, question_input).map(|note| json!({ "type": "text", "text": note }));
	json!({
		"id": new_message_id(),
		"role": Role::ToolResult.as_str(),
		"toolCallId": tool_call_id,
		"toolName": tool_name,
		"content": std::iter::once(record).chain(wrong).chain(attachments.iter().cloned()).collect::<Json>(),
		"details": answer.clone(),
		"isError": false,
		"timestamp": clock::now_ms(),
	})
}

/// The probe-to-teach handoff wake. The id is fixed per chat so redelivery does nothing.
pub fn new_handoff_message(chat_id: &str) -> Json {
	Json::Obj(marker(format!("steer_probe_{chat_id}"), "probe-handoff", HANDOFF_TEXT, true, json!({ "chatId": chat_id })))
}

/// The hidden marker carrying today's note for the model.
pub fn new_today_context_message(note: &str, day: &str) -> Json {
	Json::Obj(marker(new_message_id(), "today-context", note, false, json!({ "day": day })))
}

/// The learner's explicit move-on signal between problems.
pub fn new_next_message() -> Json {
	Json::Obj(marker(new_message_id(), "practice-next", NEXT_PROBLEM_TEXT, true, json!({})))
}

/// A pick from Ideas: the teacher reads it, and the learner's side of the chat shows nothing.
/// `side`: asked while a question waits that the learner must answer, which stays open around it.
pub(crate) fn new_idea_message(pick: IdeaPick, on: &IdeaOn, side: bool) -> Json {
	let mut idea = marker(new_message_id(), IDEA, idea_text(pick, on), true, json!({}));
	if side {
		idea.insert("side", true);
	}
	Json::Obj(idea)
}

/// The marker a pick from Ideas makes.
pub(crate) const IDEA: &str = "idea";

/// A marker that is the learner's own move, which the teacher reads as the learner's input: the
/// go-ahead or a problem picked from the list, Teach me, a pick from Ideas, and an opener's answer.
pub fn is_learner_pick(m: &Json) -> bool {
	Role::Custom.is(m) && matches!(m["customType"].as_str(), Some("practice-next" | "teach-me" | IDEA | "opener-answer"))
}

/// A message that carries the learner's input: their words, a learner pick, or an answer to a
/// question tool.
pub(crate) fn is_learner_input(m: &Json) -> bool {
	match Role::of(m) {
		Some(Role::User) => true,
		Some(Role::ToolResult) => super::pending::is_question_tool(m["toolName"].str_or_empty()),
		Some(Role::Custom) => is_learner_pick(m),
		_ => false,
	}
}

/// The learner's pick of a homework problem: a go-ahead naming the one to open.
pub(crate) fn new_open_problem_message(number: &str) -> Json {
	Json::Obj(marker(new_message_id(), "practice-next", open_problem_text(number), true, json!({ "number": number })))
}

/// The problem-dismissal marker: view-only, the model's face arrives with the learner's next
/// input as `concluded_by_dismissal_pair`.
pub fn new_problem_dismissed_marker(problem_call_id: &str) -> Json {
	Json::Obj(marker(new_message_id(), "problem-dismissed", "", true, json!({ "problemCallId": problem_call_id })))
}

/// The dismissal's deferred conclude: a synthetic assistant message carrying a conclude call
/// (outcome "dismissed") plus its ack result, so the record and the model both read the problem
/// as concluded and the slot free. The call id is derived from the problem call id.
pub fn concluded_by_dismissal_pair(problem_call_id: &str) -> [Json; 2] {
	let call_id = format!("call_conc_{problem_call_id}");
	let at = clock::now_ms();
	let call = json!({ "type": "toolCall", "id": call_id, "name": PRACTICE_CONCLUDE_TOOL, "arguments": { "outcome": "dismissed" } });
	// The stamps are placeholders: history serialization reads only the content blocks.
	let assistant = json!({
		"id": new_message_id(),
		"role": Role::Assistant.as_str(),
		"content": [call],
		"timestamp": at,
		"api": "faux",
		"provider": "synthetic",
		"model": "synthetic-conclude",
		"usage": {
			"input": 0,
			"output": 0,
			"cacheRead": 0,
			"cacheWrite": 0,
			"totalTokens": 0,
			"cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0 },
		},
		"stopReason": "toolUse",
	});
	let result = json!({
		"id": new_message_id(),
		"role": Role::ToolResult.as_str(),
		"toolCallId": call_id,
		"toolName": PRACTICE_CONCLUDE_TOOL,
		"content": [{ "type": "text", "text": conclude_ack_text(&Json::from("dismissed"), false) }],
		"details": { "outcome": "dismissed", "problemCallId": problem_call_id },
		"isError": false,
		"timestamp": at,
	});
	[assistant, result]
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_source_mark_is_kept_for_a_reader_that_draws_it_and_written_out_for_plain_text() {
		let content = json!([{ "type": "text", "text": "Sets hold no order[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]." }]);
		assert_eq!(shown_text_of(&content, None), ["Sets hold no order[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]."]);
		assert_eq!(user_facing_text_of(&content, None), ["Sets hold no order (Week 6 slides.pdf, p. 12)."]);
	}

	#[test]
	fn user_facing_text_skips_failed_calls() {
		let messages = vec![
			json!({ "role": "assistant", "stopReason": "aborted", "content": [{ "type": "toolCall", "id": "c1", "name": "send_to_user", "arguments": { "message": "lost" } }] }),
			json!({ "role": "toolResult", "toolName": "send_to_user", "toolCallId": "c2", "isError": true }),
		];
		let failed = failed_output_call_ids(&messages);
		assert_eq!(failed, HashSet::from(["c1".to_owned(), "c2".to_owned()]));
		let content = json!([{ "type": "text", "text": "hi" }, { "type": "toolCall", "id": "c1", "name": "send_to_user", "arguments": { "message": "lost" } }, { "type": "toolCall", "id": "c3", "name": "send_to_user", "arguments": { "message": "kept" } }, { "type": "text", "text": "  " }]);
		assert_eq!(user_facing_text_of(&content, Some(&failed)), ["hi", "kept"]);
	}

	fn keys(v: &Json) -> Vec<&str> {
		v.as_obj().unwrap().keys().map(String::as_str).collect()
	}

	#[test]
	fn user_messages_carry_files_after_the_text() {
		let plain = new_user_message("hi", &[]);
		assert_eq!(keys(&plain), ["id", "role", "content", "timestamp"]);
		assert_eq!(plain["content"], json!("hi"));
		let file = json!({ "type": "image", "data": "x", "mimeType": "image/png" });
		assert_eq!(new_user_message("hi", std::slice::from_ref(&file))["content"], json!([{ "type": "text", "text": "hi" }, file.clone()]));
		assert_eq!(new_user_message(" \n", std::slice::from_ref(&file))["content"], json!([file.clone()]));
		let side = new_side_question("q", &[]);
		assert_eq!(keys(&side), ["id", "role", "content", "timestamp", "side"]);
		let steer = new_user_steer("t", "steer_1");
		assert_eq!((keys(&steer), steer["id"].clone()), (vec!["id", "role", "content", "timestamp"], json!("steer_1")));
	}

	#[test]
	fn markers_keep_the_typescript_key_order() {
		assert_eq!(keys(&new_next_message()), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
		assert_eq!(new_handoff_message("chat_x")["id"], json!("steer_probe_chat_x"));
		assert_eq!(new_next_message()["details"], json!({}));
		let open = new_open_problem_message("2b");
		assert_eq!((open["customType"].as_str(), open["content"].as_str(), open["details"].clone()), (Some("practice-next"), Some(open_problem_text("2b").as_str()), json!({ "number": "2b" })));
		let answer = new_answer_result("c1", "quiz", &json!({ "kind": "quiz", "correct": true }), None, &[]);
		assert_eq!(keys(&answer), ["id", "role", "toolCallId", "toolName", "content", "details", "isError", "timestamp"]);
		assert_eq!(answer["content"][0]["text"], json!(r#"{"kind":"quiz","correct":true}"#));
	}

	#[test]
	fn only_a_wrong_answer_tells_the_teacher_to_say_what_went_wrong() {
		let texts = |answer: Json| new_answer_result("c1", "quiz", &answer, None, &[])["content"].items().iter().map(|part| part["text"].str_or_empty().to_owned()).collect::<Vec<_>>();
		assert_eq!(texts(json!({ "kind": "quiz", "correct": false })), [r#"{"kind":"quiz","correct":false}"#, WRONG_ANSWER_NOTE]);
		assert_eq!(texts(json!({ "kind": "quiz", "correct": true })).len(), 1);
		assert_eq!(texts(json!({ "kind": "quiz", "dontKnow": true, "correct": false })).len(), 1, "not knowing is not a slip to name");
		assert_eq!(texts(json!({ "kind": "quiz" })).len(), 1, "a prediction is never marked");
		assert_eq!(texts(json!({ "kind": "quiz", "dismissed": true, "correct": false })).len(), 1, "a dismissed question was never answered");
	}

	#[test]
	fn wrong_quiz_result_surfaces_picked_option_vs_expected_answer() {
		let question = json!({
			"type": "check",
			"question": "What is $\\frac{dy}{dt}$?",
			"options": [
				{ "label": "$6\\cos(2x)$", "value": "a" },
				{ "label": "$2\\cos(2x)$", "value": "b" },
			],
			"correctAnswer": "a",
		});
		let answer = json!({
			"kind": "quiz",
			"correct": false,
			"answers": [{ "index": 1, "label": "$2\\cos(2x)$", "value": "b" }],
		});
		let result = new_answer_result("c1", "quiz", &answer, Some(&question), &[]);
		let note = result["content"][1]["text"].str_or_empty();
		assert!(note.contains(r#"Learner picked: "$2\cos(2x)$"."#), "{note}");
		assert!(note.contains(r#"Expected: "$6\cos(2x)$"."#), "{note}");
		assert!(note.contains("Required first sentence: name specifically what their chosen answer got wrong"), "{note}");

		// Multi-select lists all picked and expected labels.
		let multi_q = json!({
			"type": "check",
			"multiSelect": true,
			"options": [
				{ "label": "Linear", "value": "a" },
				{ "label": "Continuous", "value": "b" },
				{ "label": "Constant", "value": "c" },
			],
			"correctAnswer": ["a", "b"],
		});
		let multi_a = json!({ "kind": "quiz", "correct": false, "answers": [{ "index": 2, "label": "Constant" }] });
		let multi_note = new_answer_result("c2", "quiz", &multi_a, Some(&multi_q), &[])["content"][1]["text"].str_or_empty().to_owned();
		assert!(multi_note.contains(r#"Learner picked: "Constant"."#) && multi_note.contains(r#"Expected: "Linear", "Continuous"."#), "{multi_note}");

		// A prediction never gets a wrong-check note even if a caller passes correct: false.
		let predict_q = json!({ "type": "predict", "options": [{ "label": "Yes", "value": "y" }], "correctAnswer": "y" });
		let predict_res = new_answer_result("c3", "quiz", &answer, Some(&predict_q), &[]);
		assert_eq!(predict_res["content"].items().len(), 1);
	}

	#[test]
	fn the_dismissal_pair_ties_call_and_result() {
		let [call, result] = concluded_by_dismissal_pair("p1");
		assert_eq!(call["content"][0]["id"], json!("call_conc_p1"));
		assert_eq!(result["toolCallId"], json!("call_conc_p1"));
		assert_eq!(keys(&call), ["id", "role", "content", "timestamp", "api", "provider", "model", "usage", "stopReason"]);
		assert_eq!(call["timestamp"], result["timestamp"]);
	}
}
