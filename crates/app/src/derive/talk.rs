//! Pure Ask page rules ported from `talk-model.ts`: earlier terminal words, visible thread lines,
//! the teacher's date question (`ask_deadline_date` / `Skip, start the lesson`), error wording,
//! relative timestamps, model labels, and agent names.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_core::messages::native_messages::{failed_output_call_ids, user_facing_text_of};
use gs_core::messages::role::Role;
use gs_json::Json;
use gs_services::app::agent_models::Model;

use crate::derive::learner_files::{LearnerFile, learner_said};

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
	pub(crate) files: Vec<LearnerFile>,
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
		.map(|(at, word)| TalkLine { key: SharedString::from(format!("earlier:{at}")), who: word.who, text: word.text.clone(), files: Vec::new() })
		.collect();

	for (at, msg) in messages.iter().enumerate() {
		let key = msg["id"].as_str().filter(|id| !id.is_empty()).map_or_else(|| SharedString::from(format!("m:{at}")), |id| SharedString::from(id.to_owned()));
		match Role::of(msg) {
			Some(Role::User) => {
				let (words, files) = learner_said(&msg["content"]);
				let text = words.join("\n");
				if !text.is_empty() || !files.is_empty() {
					lines.push(TalkLine { key, who: Speaker::You, text: SharedString::from(text), files });
				}
			}
			Some(Role::Assistant) => {
				let texts = user_facing_text_of(&msg["content"], Some(&failed));
				let text = texts.join("\n\n");
				if !text.is_empty() {
					lines.push(TalkLine { key, who: Speaker::Teacher, text: SharedString::from(text), files: Vec::new() });
				}
			}
			_ => {}
		}
	}
	lines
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

/// What the learner reads when the server turned their input away.
pub(crate) const NOT_SENT: &str = "Your message didn't go through.";

/// Classifies a turn failure into the plain sentence and retry action shown above the writing row.
pub(crate) fn talk_error(message: &str) -> FailLine {
	let lower = message.to_ascii_lowercase();
	if lower.contains("connection") || lower.contains("stream") || lower.contains("lost") || lower.contains("disconnect") {
		return FailLine { sentence: "The app lost its connection to the reply.".into(), retry: Some(TalkRetry::Read) };
	}
	if lower.contains("not saved") || lower.contains("could not be saved") || lower.contains("didn't go through") || lower.contains("busy") || lower.contains("running") {
		return FailLine::said(NOT_SENT);
	}
	FailLine { sentence: "The reply stopped with an error.".into(), retry: Some(TalkRetry::Again) }
}

/// The failure line over a writing row: its sentence, and the key that fixes it, if one does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FailLine {
	pub(crate) sentence: SharedString,
	pub(crate) retry: Option<TalkRetry>,
}

impl FailLine {
	/// A sentence already worded for the learner, with no key.
	pub(crate) fn said(sentence: impl Into<SharedString>) -> Self {
		FailLine { sentence: sentence.into(), retry: None }
	}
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

/// The model label shown on `ModelKey`: the name of the model `current` names, or of the agent's
/// default for None, else the raw id when the list hasn't loaded yet.
pub(crate) fn shown_model(models: &[Model], current: Option<&str>) -> Option<SharedString> {
	let current = current.filter(|id| !id.is_empty());
	match Model::find(models, current) {
		Some(model) => Some(model.name.clone().into()),
		None => current.map(|id| SharedString::from(id.to_owned())),
	}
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
	fn talk_error_and_model_labels_match_expected_wording() {
		assert_eq!(talk_error("Stream connection lost").retry, Some(TalkRetry::Read));
		assert_eq!(talk_error("Your input could not be saved.").retry, None);
		assert_eq!(talk_error("model error").retry, Some(TalkRetry::Again));

		let row = |id: &str, name: &str, default: bool| Model { id: id.into(), name: name.into(), default, efforts: Vec::new(), default_effort: None };
		let models = vec![row("sonnet", "Sonnet 4.5", true), row("opus", "Opus 4.5", false)];
		assert_eq!(shown_model(&models, None).as_deref(), Some("Sonnet 4.5"));
		assert_eq!(shown_model(&models[1..], None), None, "no default row names no model");
		assert_eq!(shown_model(&models, Some("opus")).as_deref(), Some("Opus 4.5"));
		assert_eq!(shown_model(&models, Some("custom")).as_deref(), Some("custom"));
		// Claude Code's own default row, as the runtime names it, for no pick and a saved `default`.
		let claude = vec![row("default", "Default (Opus 5.5)", true), row("sonnet", "Sonnet 5.5", false)];
		assert_eq!((shown_model(&claude, None).as_deref(), shown_model(&claude, Some("default")).as_deref()), (Some("Default (Opus 5.5)"), Some("Default (Opus 5.5)")));
		assert_eq!(agent_label("claude"), "Claude Code");
		assert_eq!(other_agent("claude"), ("codex", "Codex"));
	}
}
