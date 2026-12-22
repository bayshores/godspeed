//! The lesson markers of a stop and its opener: Keep going (UI-only), the answer to an opener and
//! the hidden app note (both model-visible), a question from earlier answered, a kept sentence's
//! verdict and his drops of its analogy or phrase (all UI-only), plus the one set of UI-only
//! markers every path to the agent skips.

use gs_base::{clock, time};
use gs_json::{Json, json};

use super::message_id::new_message_id;
use super::native_messages::marker;

/// Markers the agent never sees: the model view, both compaction paths and every other view of
/// the lesson for the agent skip them. A plan block is a marker from lessons saved when the app still drew one; a problem
/// dismissal reaches the agent as the synthesized conclude pair; Keep going reaches it as the
/// learner's next input; a question from earlier reaches it as one [From earlier] line;
/// a keep's verdict as its note after his answer; a dropped analogy as one [Analogy dropped] line.
pub const UI_ONLY_MARKERS: [&str; 8] = ["plan-block", "problem-dismissed", "keep-going", "review", KEEP_CHECK, ANALOGY_DROP, PHRASE_DROP, OWN_TOOL_MARKER];

/// An agent's own tool call (command, file edit, web search, external MCP) persisted for inline UI rows only.
pub const OWN_TOOL_MARKER: &str = "own-tool";

/// The learner ended the running plan and switched back to a plain chat.
pub const PLAN_ENDED: &str = "plan-ended";

/// The learner resumed a previously ended study plan.
pub const PLAN_RESUMED: &str = "plan-resumed";

/// A Study quiz's kept sentence as checked when the turn was saved.
pub(crate) const KEEP_CHECK: &str = "keep-check";
/// He dropped a kept sentence's analogy lines, or brought them back.
pub(crate) const ANALOGY_DROP: &str = "analogy-drop";
/// He dropped a kept sentence's memory phrase, or brought it back.
pub(crate) const PHRASE_DROP: &str = "phrase-drop";

/// Whether a marker's `customType` is one of UI_ONLY_MARKERS.
pub fn is_ui_only(custom_type: Option<&str>) -> bool {
	custom_type.is_some_and(|t| UI_ONLY_MARKERS.contains(&t))
}

/// The learner's first input after the stop carried by the call `stop_of` passed it.
pub(crate) fn new_keep_going_marker(stop_of: &str) -> Json {
	let now = clock::now_ms();
	let mut m = marker(new_message_id(), "keep-going", "", true, json!({ "stopOf": stop_of, "at": time::iso(now) }));
	m.insert("timestamp", now);
	Json::Obj(m)
}

/// Set on a review marker's details when the learner answered outside the lesson, on a Quick check:
/// the lesson never asked, so its chat shows no card.
pub const QUICK_CHECK: &str = "quickCheck";

/// The learner answered a question from earlier. `details` is `{of: {chatId, messageId,
/// toolCallId}, nodeId, topic, quiz, answer, sitting, kept?, quickCheck?}`: the quiz is copied so
/// the card survives the source lesson being deleted.
pub fn new_review_marker(details: Json) -> Json {
	let mut m = marker(new_message_id(), "review", "", true, details);
	m.insert("timestamp", clock::now_ms());
	Json::Obj(m)
}

/// The verdict on a Study quiz's keep: `{quizCallId, keep: "shown" | "dropped", fits, phrase,
/// source?: "ok" | "dropped", sourceMark?, note?}`.
pub fn new_keep_check_marker(details: Json) -> Json {
	Json::Obj(marker(new_message_id(), KEEP_CHECK, "", false, details))
}

/// The learner's answer to an opener (or its skip). `content` is the model-facing lines
/// (app_notes::opener_answer_text); `details` is `{topicDoneCallId, answer}`.
pub(crate) fn new_opener_answer_marker(content: String, details: Json) -> Json {
	Json::Obj(marker(new_message_id(), "opener-answer", content, true, details))
}

/// Hidden lines for the agent about what happened in the app, joined by a newline. `details` is
/// `{}`, or `{reviewOf}` naming the question from earlier he asked the teacher about.
pub(crate) fn new_app_note_marker(lines: &[String], details: Json) -> Json {
	Json::Obj(marker(new_message_id(), "app-note", lines.join("\n"), false, details))
}

/// An agent's own tool call persisted for inline collapsible tool rows (UI-only, skipped on LLM replay).
pub fn new_own_tool_marker(details: Json) -> Json {
	let now = clock::now_ms();
	let mut m = marker(new_message_id(), OWN_TOOL_MARKER, "", false, details);
	m.insert("timestamp", now);
	Json::Obj(m)
}

/// The learner ended the running plan. Visible to the agent on the next turn so the chat
/// continues as a plain chat unless the learner asks to resume or start a new plan.
pub fn new_plan_ended_marker() -> Json {
	let now = clock::now_ms();
	let mut m = marker(
		new_message_id(),
		PLAN_ENDED,
		"[Plan ended] The learner ended the study plan and switched to free chat. Do not continue walking through the old plan steps on your own. If they send a short nudge like \"next\" or \"continue\", briefly note that the study plan ended and you are in free chat now, then ask what they want to explore or whether they want to resume the plan or start a new one.",
		false,
		json!({ "at": time::iso(now) }),
	);
	m.insert("timestamp", now);
	Json::Obj(m)
}

/// The learner resumed a paused study plan. Visible to the agent on the next turn so teaching
/// continues from where the plan paused.
pub fn new_plan_resumed_marker(step_hint: Option<&str>) -> Json {
	let now = clock::now_ms();
	let content = match step_hint.map(str::trim).filter(|s| !s.is_empty()) {
		Some(hint) => format!("[Plan resumed] The learner resumed the study plan ({hint}). Continue guiding them through the plan from where they left off."),
		None => "[Plan resumed] The learner resumed the study plan. Continue guiding them through the plan from where they left off.".to_owned(),
	};
	let mut m = marker(new_message_id(), PLAN_RESUMED, content, false, json!({ "at": time::iso(now) }));
	m.insert("timestamp", now);
	Json::Obj(m)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn keys(v: &Json) -> Vec<&str> {
		v.as_obj().unwrap().keys().map(String::as_str).collect()
	}

	#[test]
	fn keep_going_names_its_stop_and_is_ui_only() {
		let m = new_keep_going_marker("c1");
		assert_eq!(keys(&m), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
		assert_eq!((m["customType"].as_str(), m["content"].as_str(), m["display"].as_bool()), (Some("keep-going"), Some(""), Some(true)));
		assert_eq!(m["details"]["stopOf"], json!("c1"));
		assert_eq!(m["details"]["at"].as_str(), Some(time::iso(m["timestamp"].as_i64().unwrap()).as_str()));
		assert!(is_ui_only(m["customType"].as_str()));
		assert!(!is_ui_only(Some("opener-answer")) && !is_ui_only(Some("app-note")) && !is_ui_only(None));
	}

	#[test]
	fn a_question_from_earlier_is_ui_only() {
		let m = new_review_marker(json!({ "nodeId": "reg" }));
		assert_eq!(keys(&m), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
		assert_eq!((m["customType"].as_str(), m["content"].as_str(), m["display"].as_bool()), (Some("review"), Some(""), Some(true)));
		assert_eq!(m["details"], json!({ "nodeId": "reg" }));
		assert!(is_ui_only(m["customType"].as_str()));
	}

	#[test]
	fn a_keep_verdict_and_a_drop_are_ui_only() {
		let check = new_keep_check_marker(json!({ "quizCallId": "q5", "keep": "shown", "fits": true, "phrase": false }));
		assert_eq!((check["customType"].as_str(), check["display"].as_bool()), (Some("keep-check"), Some(false)));
		assert!(is_ui_only(check["customType"].as_str()));
		assert!(is_ui_only(Some(ANALOGY_DROP)) && is_ui_only(Some(PHRASE_DROP)));
	}

	#[test]
	fn the_opener_answer_and_the_app_note_reach_the_agent() {
		let answer = new_opener_answer_marker("[Opener] Cross-validation: he skipped it.".into(), json!({ "topicDoneCallId": "t1", "answer": null }));
		assert_eq!((answer["customType"].as_str(), answer["display"].as_bool()), (Some("opener-answer"), Some(true)));
		assert_eq!(answer["content"], json!("[Opener] Cross-validation: he skipped it."));
		assert_eq!(answer["details"], json!({ "topicDoneCallId": "t1", "answer": null }));
		let note = new_app_note_marker(&["[Resumed] a".into(), "[Opener] b".into()], json!({}));
		assert_eq!((note["customType"].as_str(), note["display"].as_bool()), (Some("app-note"), Some(false)));
		assert_eq!(note["content"], json!("[Resumed] a\n[Opener] b"));
	}

	#[test]
	fn own_tool_marker_is_ui_only() {
		let m = new_own_tool_marker(json!({ "callId": "b1", "tool": "Bash", "input": { "command": "ls" } }));
		assert_eq!((m["customType"].as_str(), m["display"].as_bool()), (Some(OWN_TOOL_MARKER), Some(false)));
		assert!(is_ui_only(m["customType"].as_str()));
	}

	#[test]
	fn plan_ended_and_resumed_markers_reach_the_agent() {
		let m = new_plan_ended_marker();
		assert_eq!(keys(&m), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
		assert_eq!(m["customType"].as_str(), Some(PLAN_ENDED));
		let ended_text = m["content"].as_str().unwrap();
		assert!(ended_text.starts_with("[Plan ended] The learner ended the study plan and switched to free chat."));
		assert!(!ended_text.contains('\u{2014}'));
		assert_eq!(m["display"].as_bool(), Some(false));
		assert_eq!(m["details"]["at"].as_str(), Some(time::iso(m["timestamp"].as_i64().unwrap()).as_str()));
		assert!(!is_ui_only(Some(PLAN_ENDED)));

		let r_hint = new_plan_resumed_marker(Some("Step 3: Dot products"));
		assert_eq!(keys(&r_hint), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
		assert_eq!(r_hint["customType"].as_str(), Some(PLAN_RESUMED));
		assert_eq!(
			r_hint["content"].as_str(),
			Some("[Plan resumed] The learner resumed the study plan (Step 3: Dot products). Continue guiding them through the plan from where they left off.")
		);
		assert_eq!(r_hint["display"].as_bool(), Some(false));
		assert_eq!(r_hint["details"]["at"].as_str(), Some(time::iso(r_hint["timestamp"].as_i64().unwrap()).as_str()));
		assert!(!is_ui_only(Some(PLAN_RESUMED)));

		let r_plain = new_plan_resumed_marker(None);
		assert_eq!(
			r_plain["content"].as_str(),
			Some("[Plan resumed] The learner resumed the study plan. Continue guiding them through the plan from where they left off.")
		);
	}
}
