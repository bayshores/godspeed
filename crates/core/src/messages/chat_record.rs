//! Pure chat-record creation, summary projection, agent picks, and schema upgrades
//! ("stores persist, core decides").

use gs_base::text;
use gs_json::{Json, Obj};

use super::native_messages::{active_problem_checked, is_bookkeeping, is_cut_reply, must_answer_first_checked};
use super::phases::{first_phase, phase_at3_lh};
use super::role::{Role, is_custom};
use crate::contracts::chat::ChatKind;
use crate::graph::duplicates::normalized_name;
use crate::session::argument_heal::heal_saved_call;
use crate::session::plan::has_plan;
use crate::session::plan_tree::ordered_plan_ids;
use crate::spaces::agent_folder::FolderAgent;

const UNTITLED_CHAT: &str = "Untitled lesson";
const PICKED_ON: &str = "pickedOn";
const GENERIC_CHAT_TITLES: [&str; 5] = ["new space", "a chat", "new chat", "untitled lesson", "lesson"];

/// Trims a chat title and falls back to `"Untitled lesson"` when blank.
pub fn clean_chat_title(title: &str) -> &str {
	let title = text::trim(title);
	if title.is_empty() { UNTITLED_CHAT } else { title }
}

/// Whether `chat_title` duplicates `space_name` (ignoring leading/trailing/repeated whitespace and
/// Unicode case). Returns `false` when either side is blank.
pub fn chat_title_matches_space(chat_title: &str, space_name: &str) -> bool {
	let chat = normalized_name(chat_title);
	let space = normalized_name(space_name);
	!chat.is_empty() && !space.is_empty() && chat == space
}

/// Whether `current_title` is a blank, generic fallback, or duplicate of `space_name` that may be
/// replaced when a study plan sets its first topic. Custom learner-typed titles are never replaced.
fn is_replaceable_title(current_title: &str, space_name: Option<&str>) -> bool {
	let norm = normalized_name(current_title);
	if norm.is_empty() || GENERIC_CHAT_TITLES.contains(&norm.as_str()) {
		return true;
	}
	space_name.is_some_and(|space| chat_title_matches_space(current_title, space))
}

/// Picks a topic title for a chat from its plan `tree`: returns the first node's trimmed non-empty
/// `title` in `ordered_plan_ids(tree)` that does not match `space_name`, only when `current_title`
/// is replaceable (blank, generic fallback, or matching `space_name`).
pub fn topic_title_from_plan(current_title: &str, space_name: Option<&str>, tree: &Json) -> Option<String> {
	if !is_replaceable_title(current_title, space_name) {
		return None;
	}
	let nodes = tree["nodes"].items();
	let current_trimmed = text::trim(current_title);
	for id in ordered_plan_ids(tree) {
		let Some(node) = nodes.iter().rfind(|n| n["id"].as_str() == Some(id)) else { continue };
		let Some(title) = node["title"].as_str().map(text::trim).filter(|t| !t.is_empty()) else { continue };
		if space_name.is_some_and(|space| chat_title_matches_space(title, space)) {
			continue;
		}
		if title == current_trimmed {
			return None;
		}
		return Some(title.to_owned());
	}
	None
}

/// A chat with no messages yet, made at `at`.
pub fn new_chat_record(id: String, title: &str, at: &str) -> Obj {
	let mut record = Obj::new();
	record.insert("id", id);
	record.insert("title", title);
	record.insert("createdAt", at);
	record.insert("updatedAt", at);
	record.insert("messages", Json::Arr(vec![]));
	record
}

/// The agent a chat's own model and effort picks were made on: `pickedOn`, or for a chat saved
/// before that field, the agent its session is on. None: they hold on either agent.
pub fn picked_on(record: &Json) -> Option<&str> {
	record[PICKED_ON].as_str().or_else(|| record["agentSession"]["agent"].as_str()).or_else(|| record["agent"].as_str())
}

/// Saves one of a chat's own picks (`model` or `effort`) and the agent it was made on. Clears the
/// `other` pick when it was made on a different agent, whose models and levels differ.
pub fn apply_chat_pick(record: &mut Json, field: &str, value: &str, other: &str, agent: FolderAgent) {
	let elsewhere = picked_on(record).is_some_and(|on| on != agent.name());
	if let Some(fields) = record.as_obj_mut() {
		if elsewhere {
			fields.remove(other);
		}
		fields.insert(field, value);
		fields.insert(PICKED_ON, agent.name());
	}
}

/// The record's list summary: everything but the bulky parts, with the kind normalized and what
/// the session picker shows folded from the messages. None for a record whose visited messages are
/// broken (null message, or a visited assistant reply missing its content or carrying a null block).
/// A broken reply sitting behind a learner message or clean problem pose is never visited by the
/// folds and stays visible.
pub fn summarize_chat(record: &Json) -> Option<Json> {
	let messages = record["messages"].items();
	if messages.iter().any(Json::is_null) {
		return None;
	}
	let start = first_phase(record["kind"].as_str());
	let phase = phase_at3_lh(messages, start)?;
	let pending_question = must_answer_first_checked(record).ok()?;
	let pending_problem = active_problem_checked(messages).ok()?.is_some();
	let mut summary: Obj = record
		.as_obj()?
		.iter()
		.filter(|(key, _)| !matches!(key.as_str(), "messages" | "tree" | "turns" | "extractions"))
		.map(|(key, value)| (key.clone(), value.clone()))
		.collect();
	if summary.get("kind").is_none_or(Json::is_null) {
		summary.insert("kind", ChatKind::Teach.name());
	}
	let newest_reply = messages.iter().rev().find(|m| !is_bookkeeping(m)).filter(|m| Role::Assistant.is(m));
	let cut_off = newest_reply.is_some_and(is_cut_reply);
	let has_plan = has_plan(record) || has_study_context(record) || record["deadlineId"].as_str().is_some_and(|s| !s.is_empty());
	summary.insert("messageCount", messages.len());
	summary.insert("phase", phase.as_str());
	summary.insert("pendingQuestion", pending_question);
	summary.insert("pendingProblem", pending_problem);
	summary.insert("answered", newest_reply.is_some() && !cut_off);
	if cut_off {
		// The newest reply failed or was stopped; one that ended at a tool's result is not `answered` either.
		summary.insert("cutOff", true);
	}
	summary.insert("hasPlan", has_plan);
	Some(Json::Obj(summary))
}

/// Whether `record` carries a `study-context` card (written by structured Study, Files, and
/// deadline lesson flows, and absent from plain chats).
fn has_study_context(record: &Json) -> bool {
	record["messages"].items().iter().any(|m| is_custom(m, "study-context"))
}

/// `o[to] = o[from]; delete o[from]` when `from` is there.
fn rename(o: &mut Obj, from: &str, to: &str) {
	if let Some(value) = o.get(from).cloned() {
		o.insert(to, value);
		o.remove(from);
	}
}

/// A record as this build reads it: the names of v2, and every saved call's arguments as its tool
/// read them. In memory only; the next write saves it.
pub fn upgrade_chat(record: &mut Json) {
	upgrade_to_v2(record);
	let Some(messages) = record.get_mut("messages").and_then(Json::as_arr_mut) else { return };
	for block in messages.iter_mut().filter_map(|m| m.get_mut("content").and_then(Json::as_arr_mut)).flatten() {
		if block["type"].as_str() != Some("toolCall") {
			continue;
		}
		let name = block["name"].str_or_empty().to_owned();
		if let Some(args) = block.get_mut("arguments") {
			heal_saved_call(&name, args);
		}
	}
}

/// v1 to v2: a record from before spaces were called spaces takes the new names.
fn upgrade_to_v2(record: &mut Json) {
	if record["version"].as_f64().is_some_and(|v| v >= 2.0) {
		return;
	}
	let Some(obj) = record.as_obj_mut() else { return };
	rename(obj, "classId", "spaceId");
	let Some(messages) = obj.get_mut("messages").and_then(Json::as_arr_mut) else { return };
	for m in messages.iter_mut().filter_map(Json::as_obj_mut) {
		match m.get("customType").and_then(Json::as_str) {
			Some("class-context") => {
				m.insert("customType", "space-context");
				if let Some(details) = m.get_mut("details").and_then(Json::as_obj_mut) {
					rename(details, "classId", "spaceId");
				}
			}
			Some("app-request") => {
				let deadlines = m.get_mut("details").and_then(Json::as_obj_mut).and_then(|d| d.get_mut("deadlines")).and_then(Json::as_arr_mut);
				for d in deadlines.into_iter().flatten().filter_map(Json::as_obj_mut) {
					rename(d, "className", "spaceName");
				}
			}
			_ => {}
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn chat_with(messages: Json) -> Json {
		json!({ "id": "chat_1", "title": "T", "createdAt": "c", "updatedAt": "u", "messages": messages })
	}

	#[test]
	fn broken_messages_drop_summary_only_where_the_folds_read_them() {
		assert!(summarize_chat(&chat_with(json!([null]))).is_none());
		assert!(summarize_chat(&chat_with(json!([{ "role": "assistant" }]))).is_none());
		assert!(summarize_chat(&chat_with(json!([{ "role": "assistant", "content": null }]))).is_none());
		assert!(summarize_chat(&chat_with(json!([{ "role": "assistant", "content": [null] }]))).is_none());
		assert!(summarize_chat(&chat_with(json!([{ "role": "assistant", "content": {} }]))).is_none());
		assert!(summarize_chat(&chat_with(json!(["text", 5, { "role": "assistant", "content": "plain" }]))).is_some());
		assert!(summarize_chat(&chat_with(json!([{ "role": "assistant", "content": [] }]))).is_some());
	}

	#[test]
	fn a_learner_message_and_clean_pose_keep_an_earlier_broken_reply_visible() {
		let messages = json!([
			{ "role": "assistant", "content": 7 },
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem" }] },
			{ "role": "toolResult", "toolCallId": "p1" },
			{ "role": "user", "content": "hi" },
		]);
		let summary = summarize_chat(&chat_with(messages)).expect("broken reply behind learner message stays visible");
		assert_eq!(summary["pendingProblem"], json!(true));
		assert_eq!(summary["pendingQuestion"], json!(false));

		// An open question before a null block still drops because active_problem_checked reads backwards.
		let open = json!([{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz" }, null] }]);
		assert!(summarize_chat(&chat_with(open)).is_none());
	}

	#[test]
	fn chat_picks_clear_the_other_pick_when_switching_agents() {
		let mut record = json!({ "id": "chat_1", "model": "sonnet", "effort": "high", "pickedOn": "claude" });
		assert_eq!(picked_on(&record), Some("claude"));
		apply_chat_pick(&mut record, "model", "opus", "effort", FolderAgent::Claude);
		assert_eq!((record["model"].as_str(), record["effort"].as_str(), picked_on(&record)), (Some("opus"), Some("high"), Some("claude")));
		apply_chat_pick(&mut record, "model", "gpt-5", "effort", FolderAgent::Codex);
		assert_eq!((record["model"].as_str(), record.get("effort"), picked_on(&record)), (Some("gpt-5"), None, Some("codex")));
	}

	#[test]
	fn chat_title_matches_space_normalizes_whitespace_case_and_unicode() {
		assert!(chat_title_matches_space("Machine Learning", "machine   learning"));
		assert!(chat_title_matches_space("  Español ", "español"));
		assert!(!chat_title_matches_space("Vectors and matrices", "Machine Learning"));
		assert!(!chat_title_matches_space("", "Machine Learning"));
		assert!(!chat_title_matches_space("   ", "   "));
		assert!(!chat_title_matches_space("Machine Learning", ""));
	}

	#[test]
	fn topic_title_from_plan_replaces_duplicates_and_fallbacks_but_keeps_custom_titles() {
		let tree = json!({
			"nodes": [
				{ "id": "b", "title": "  Linear transformations " },
				{ "id": "a", "title": "Machine Learning" },
				{ "id": "c", "title": "Vectors and matrices" },
			],
			"edges": [{ "from": "a", "to": "c" }, { "from": "c", "to": "b" }],
		});
		// Prerequisite order is a ("Machine Learning") -> c ("Vectors and matrices") -> b ("Linear transformations").
		// Node `a` matches the space name so it is skipped and `c` is picked.
		assert_eq!(topic_title_from_plan("Machine Learning", Some("machine  learning"), &tree).as_deref(), Some("Vectors and matrices"));
		for fallback in ["", "  ", "New space", "A chat", "New chat", "Untitled lesson", "Lesson"] {
			assert_eq!(topic_title_from_plan(fallback, Some("Machine Learning"), &tree).as_deref(), Some("Vectors and matrices"), "fallback {fallback:?}");
		}
		// Custom user-typed or manually renamed titles are never overwritten.
		assert_eq!(topic_title_from_plan("My midterm review", Some("Machine Learning"), &tree), None);
		// When every plan node matches the space name, nothing changes.
		let same_only = json!({ "nodes": [{ "id": "a", "title": "Machine Learning" }], "edges": [] });
		assert_eq!(topic_title_from_plan("Machine Learning", Some("Machine Learning"), &same_only), None);
		// Without a space name, generic fallbacks still upgrade to the first node in order.
		assert_eq!(topic_title_from_plan("Untitled lesson", None, &tree).as_deref(), Some("Machine Learning"));
	}
}
