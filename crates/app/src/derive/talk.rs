//! Pure Ask page rules ported from `talk-model.ts`: earlier terminal words, visible thread lines,
//! the teacher's date question (`ask_deadline_date` / `Skip, start the lesson`), error wording,
//! relative timestamps, model labels, and agent names.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_core::messages::native_messages::{failed_output_call_ids, user_facing_text_of};
use gs_core::messages::role::Role;
use gs_core::spaces::today_note::local_day;
use gs_json::Json;

use crate::derive::home::month_day;

/// The teacher's tool for asking a deadline date, and the one that starts a lesson.
pub(crate) const DATE_TOOL: &str = "ask_deadline_date";
pub(crate) const LESSON_TOOL: &str = "start_lesson";
/// What the Skip key under the teacher's date question sends, as the teacher's instructions name it.
pub(crate) const SKIP_LINE: &str = "Skip, start the lesson";

/// Who spoke an earlier terminal line or a thread message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Speaker {
	You,
	Teacher,
}

/// One exchange carried over from the terminal before the chat came to godspeed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EarlierWord {
	pub(crate) who: Speaker,
	pub(crate) text: SharedString,
}

/// One visible message line in an Ask chat thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkLine {
	pub(crate) key: SharedString,
	pub(crate) who: Speaker,
	pub(crate) text: SharedString,
	pub(crate) attachments: Vec<SharedString>,
}

/// What the error row's action button does when a talk turn fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TalkRetry {
	/// Re-send the last reply turn ("Try again").
	Again,
	/// Reload the chat record ("Reload").
	Read,
}

/// Right-hand status shown beside a chat row in the Chats list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatRowState {
	NeedsYou,
	Working,
	Idle,
}

/// Reads the carried-over terminal transcript (`earlier`) safely, skipping empty or malformed items.
pub(crate) fn read_earlier(raw: &Json) -> Vec<EarlierWord> {
	raw.items()
		.iter()
		.filter_map(|item| {
			let who = match item["role"].as_str()? {
				"user" => Speaker::You,
				"assistant" => Speaker::Teacher,
				_ => return None,
			};
			let text = item["text"].as_str().filter(|text| !text.is_empty())?;
			Some(EarlierWord { who, text: SharedString::from(text.to_owned()) })
		})
		.collect()
}

/// Projects earlier terminal words and persisted chat messages into the visible Ask thread lines.
/// Tool calls and tool results are omitted because the desk shows live steps while running.
pub(crate) fn talk_lines(messages: &[Json], earlier: &[EarlierWord]) -> Vec<TalkLine> {
	let failed = failed_output_call_ids(messages);
	let mut lines: Vec<TalkLine> = earlier
		.iter()
		.enumerate()
		.map(|(at, word)| TalkLine { key: SharedString::from(format!("earlier:{at}")), who: word.who, text: word.text.clone(), attachments: Vec::new() })
		.collect();

	for (at, msg) in messages.iter().enumerate() {
		let key = msg["id"].as_str().filter(|id| !id.is_empty()).map_or_else(|| SharedString::from(format!("m:{at}")), |id| SharedString::from(id.to_owned()));
		match Role::of(msg) {
			Some(Role::User) => {
				let texts = user_facing_text_of(&msg["content"], None);
				let attachments = attachment_names(&msg["content"]);
				let text = texts.join("\n");
				if !text.is_empty() || !attachments.is_empty() {
					lines.push(TalkLine { key, who: Speaker::You, text: SharedString::from(text), attachments });
				}
			}
			Some(Role::Assistant) => {
				let texts = user_facing_text_of(&msg["content"], Some(&failed));
				let text = texts.join("\n\n");
				if !text.is_empty() {
					lines.push(TalkLine { key, who: Speaker::Teacher, text: SharedString::from(text), attachments: Vec::new() });
				}
			}
			_ => {}
		}
	}
	lines
}

/// Names of attached images or PDFs carried on a learner message.
fn attachment_names(content: &Json) -> Vec<SharedString> {
	content
		.items()
		.iter()
		.filter_map(|block| {
			let kind = block["type"].as_str()?;
			if kind == "image" {
				let name = block["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("Image");
				return Some(SharedString::from(name.to_owned()));
			}
			if kind == "file" {
				let name = block["filename"].as_str().or_else(|| block["name"].as_str()).filter(|n| !n.trim().is_empty()).unwrap_or("File");
				return Some(SharedString::from(name.to_owned()));
			}
			None
		})
		.collect()
}

/// True when the chat ends on the teacher's question for a deadline date: the trailing assistant
/// turn has visible words, called `ask_deadline_date` without an output error, and did not call
/// `start_lesson` afterwards.
pub(crate) fn asks_date(messages: &[Json]) -> bool {
	let last_user = messages.iter().rposition(|msg| Role::User.is(msg));
	let tail = match last_user {
		Some(index) => &messages[index + 1..],
		None => messages,
	};
	let failed_text: HashSet<String> = failed_output_call_ids(messages);
	let errored_tools: HashSet<&str> = tail
		.iter()
		.filter(|msg| Role::ToolResult.is(msg) && msg["isError"].truthy())
		.filter_map(|msg| msg["toolCallId"].as_str())
		.collect();
	let mut has_words = false;
	let mut asked = false;
	for msg in tail {
		if !Role::Assistant.is(msg) {
			continue;
		}
		if !user_facing_text_of(&msg["content"], Some(&failed_text)).is_empty() {
			has_words = true;
		}
		for block in msg["content"].items() {
			if block["type"].as_str() != Some("toolCall") {
				continue;
			}
			let name = block["name"].str_or_empty();
			let id = block["id"].str_or_empty();
			if name == DATE_TOOL && !errored_tools.contains(id) {
				asked = true;
			} else if name == LESSON_TOOL {
				asked = false;
			}
		}
	}
	has_words && asked
}

/// Classifies a turn failure into the plain sentence and retry action shown above the writing row.
pub(crate) fn talk_error(message: &str) -> (SharedString, Option<TalkRetry>) {
	let lower = message.to_ascii_lowercase();
	if lower.contains("connection") || lower.contains("stream") || lower.contains("lost") || lower.contains("disconnect") {
		return (SharedString::from("The app lost its connection to the reply."), Some(TalkRetry::Read));
	}
	if lower.contains("not saved") || lower.contains("could not be saved") || lower.contains("didn't go through") || lower.contains("busy") || lower.contains("running") {
		return (SharedString::from("Your message didn't go through."), None);
	}
	(SharedString::from("The reply stopped with an error."), Some(TalkRetry::Again))
}

/// Compact age label for a chat row in the Chats list: `just now`, `5m`, `2h`, `3d`, or `Apr 4`.
pub(crate) fn ago_label(ms: i64, now_ms: i64) -> SharedString {
	let diff = (now_ms - ms).max(0);
	let mins = diff / 60_000;
	if mins < 1 {
		return SharedString::from("just now");
	}
	if mins < 60 {
		return SharedString::from(format!("{mins}m"));
	}
	let hours = mins / 60;
	if hours < 24 {
		return SharedString::from(format!("{hours}h"));
	}
	let days = hours / 24;
	if days < 7 {
		return SharedString::from(format!("{days}d"));
	}
	SharedString::from(month_day(&local_day(ms)))
}

/// Priority status for a chat row: `NeedsYou` wins over `Working`, which wins over `Idle`.
pub(crate) fn chat_state(running: bool, asking: bool) -> ChatRowState {
	if asking {
		ChatRowState::NeedsYou
	} else if running {
		ChatRowState::Working
	} else {
		ChatRowState::Idle
	}
}

/// Human-readable name for a stored agent identifier (`"claude"` or `"codex"`).
pub(crate) fn agent_label(agent: &str) -> &'static str {
	match agent {
		"codex" => "Codex",
		_ => "Claude Code",
	}
}

/// The other agent identifier and display name offered by `SetupFoot`'s switch key.
pub(crate) fn other_agent(agent: &str) -> (&'static str, &'static str) {
	match agent {
		"codex" => ("claude", "Claude Code"),
		_ => ("codex", "Codex"),
	}
}

/// Picks the short model label shown on `ModelKey`: matches `current` id, falls back to the
/// agent's default model, or returns the raw id when the list hasn't loaded yet.
pub(crate) fn shown_model(models: &[(SharedString, SharedString, bool)], current: Option<&str>) -> Option<SharedString> {
	if let Some(id) = current.filter(|id| !id.is_empty()) {
		if let Some((_, label, _)) = models.iter().find(|(opt_id, _, _)| opt_id.as_ref() == id) {
			return Some(label.clone());
		}
		return Some(SharedString::from(id.to_owned()));
	}
	models.iter().find(|(_, _, default)| *default).or_else(|| models.first()).map(|(_, label, _)| label.clone())
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn read_earlier_filters_invalid_and_empty_entries() {
		let raw = json!([
			{ "role": "user", "text": "Hi" },
			{ "role": "assistant", "text": "Hello!" },
			{ "role": "system", "text": "ignored" },
			{ "role": "user", "text": "" },
			"not an object"
		]);
		let got = read_earlier(&raw);
		assert_eq!(got.len(), 2);
		assert_eq!(got[0], EarlierWord { who: Speaker::You, text: "Hi".into() });
		assert_eq!(got[1], EarlierWord { who: Speaker::Teacher, text: "Hello!".into() });
	}

	#[test]
	fn talk_lines_prepends_earlier_words_and_skips_tool_only_messages() {
		let earlier = vec![EarlierWord { who: Speaker::You, text: "Earlier note".into() }];
		let messages = vec![
			json!({ "id": "u1", "role": "user", "content": [{ "type": "text", "text": "Help me study" }] }),
			json!({ "id": "a1", "role": "assistant", "content": [{ "type": "toolCall", "id": "tc1", "name": "read_space", "arguments": {} }] }),
			json!({ "role": "toolResult", "toolCallId": "tc1", "content": [{ "type": "text", "text": "ok" }] }),
			json!({ "id": "a2", "role": "assistant", "content": [{ "type": "text", "text": "Let's review Bayes' rule." }] }),
		];
		let lines = talk_lines(&messages, &earlier);
		assert_eq!(lines.len(), 3);
		assert_eq!(lines[0].key.as_ref(), "earlier:0");
		assert_eq!(lines[1].who, Speaker::You);
		assert_eq!(lines[1].text.as_ref(), "Help me study");
		assert_eq!(lines[2].who, Speaker::Teacher);
		assert_eq!(lines[2].text.as_ref(), "Let's review Bayes' rule.");
	}

	#[test]
	fn asks_date_is_true_only_when_date_tool_succeeded_and_no_lesson_started_after() {
		let asking = vec![
			json!({ "role": "user", "content": [{ "type": "text", "text": "Prep me for midterm" }] }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": DATE_TOOL, "arguments": {} }] }),
			json!({ "role": "toolResult", "toolCallId": "c1", "content": [{ "type": "text", "text": "asked" }] }),
			json!({ "role": "assistant", "content": [{ "type": "text", "text": "When is your midterm?" }] }),
		];
		assert!(asks_date(&asking));

		let mut after_lesson = asking.clone();
		after_lesson.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c2", "name": LESSON_TOOL, "arguments": {} }] }));
		assert!(!asks_date(&after_lesson));

		let failed_call = vec![
			json!({ "role": "user", "content": [{ "type": "text", "text": "Prep me" }] }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": DATE_TOOL, "arguments": {} }, { "type": "text", "text": "When is it?" }] }),
			json!({ "role": "toolResult", "toolCallId": "c1", "isError": true, "content": [{ "type": "text", "text": "err" }] }),
		];
		assert!(!asks_date(&failed_call));

		let mut user_replied = asking;
		user_replied.push(json!({ "role": "user", "content": [{ "type": "text", "text": "Next Friday" }] }));
		assert!(!asks_date(&user_replied));
	}

	#[test]
	fn ago_label_formats_minutes_hours_days_and_older_dates() {
		let now = 1_776_000_000_000_i64;
		assert_eq!(ago_label(now - 10_000, now).as_ref(), "just now");
		assert_eq!(ago_label(now - 5 * 60_000, now).as_ref(), "5m");
		assert_eq!(ago_label(now - 3 * 3_600_000, now).as_ref(), "3h");
		assert_eq!(ago_label(now - 4 * 86_400_000, now).as_ref(), "4d");
		assert!(!ago_label(now - 10 * 86_400_000, now).ends_with('d'));
	}

	#[test]
	fn talk_error_and_model_labels_match_expected_wording() {
		assert_eq!(talk_error("Stream connection lost").1, Some(TalkRetry::Read));
		assert_eq!(talk_error("Your input could not be saved.").1, None);
		assert_eq!(talk_error("model error").1, Some(TalkRetry::Again));

		let models = vec![("sonnet".into(), "Sonnet 4.5".into(), true), ("opus".into(), "Opus 4.5".into(), false)];
		assert_eq!(shown_model(&models, None).as_deref(), Some("Sonnet 4.5"));
		assert_eq!(shown_model(&models, Some("opus")).as_deref(), Some("Opus 4.5"));
		assert_eq!(shown_model(&models, Some("custom")).as_deref(), Some("custom"));
		assert_eq!(agent_label("claude"), "Claude Code");
		assert_eq!(other_agent("claude"), ("codex", "Codex"));
	}
}
