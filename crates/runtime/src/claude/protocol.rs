//! The JSON lines between godspeed and its Claude helper (`claude-helper.mjs`), and how the Agent
//! SDK messages the helper passes on become session events.

use std::collections::HashMap;
use std::path::Path;

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};

use super::writing::Writing;
use crate::event::{Ask, Change, End, OWN_TOOL_OUTPUT_MAX, Part, SessionEvent, ToolCall, ToolReply, Usage, Verdict, cap_utf8, token_count};
use crate::models::{Model, OWN_DEFAULT, default_name};
use crate::session::SessionSpec;

/// The helper's MCP server for godspeed's tools; Claude Code names them `mcp__<server>__<tool>`
/// and Antigravity names them `mcp_<server>_<tool>`.
pub(crate) const TOOL_SERVER: &str = "godspeed";

/// How Claude Code starts: the learner's own `claude`, or the learner's own command, which the
/// helper runs through a shell with Claude Code's arguments after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ClaudeProgram {
	Path(String),
	Command(String),
}

impl ClaudeProgram {
	/// Whether the learner's `claude` is no longer where it was found, as after it was installed
	/// another way. A name with no folder, as a stand-in's, is never looked for.
	pub(crate) fn gone(&self) -> bool {
		matches!(self, ClaudeProgram::Path(path) if Path::new(path).is_absolute() && !Path::new(path).is_file())
	}
}

/// How the helper starts Claude Code: its path, or the learner's command (`launcher`).
fn set_program(message: &mut Json, program: &ClaudeProgram) {
	if let Some(obj) = message.as_obj_mut() {
		match program {
			ClaudeProgram::Path(path) => obj.insert("claudePath", path.as_str()),
			ClaudeProgram::Command(command) => obj.insert("launcher", command.as_str()),
		};
	}
}

pub(crate) fn open(session: &str, spec: &SessionSpec, program: &ClaudeProgram) -> Json {
	let tools: Json = spec.tools.iter().map(|tool| json!({ "name": tool.name, "description": tool.description, "inputSchema": tool.input_schema })).collect();
	let use_own_tools = spec.use_own_tools && !crate::session::isolated_agent_env();
	let mut message = json!({
		"type": "open",
		"session": session,
		"cwd": spec.cwd.to_string_lossy(),
		"readDirs": spec.read_dirs.iter().map(|dir| dir.to_string_lossy().into_owned()).collect::<Json>(),
		"model": spec.model,
		"effort": spec.effort,
		"resume": spec.resume,
		"persist": spec.persist,
		"useOwnTools": use_own_tools,
		"webSearch": spec.web_search,
		"systemPrompt": spec.instructions,
		"tools": tools,
	});
	if let Some(builtin) = &spec.builtin_tools
		&& let Some(obj) = message.as_obj_mut()
	{
		obj.insert("builtinTools", builtin.clone());
	}
	set_program(&mut message, program);
	message
}

/// Asks Claude Code for the models it offers, with no session and no model call.
pub(crate) fn models(id: &str, program: &ClaudeProgram) -> Json {
	let mut message = json!({ "type": "models", "id": id });
	set_program(&mut message, program);
	message
}

/// Whether a `supportedModels()` entry is an active family alias (`value` differs from its
/// non-empty `resolvedModel`) rather than an older pinned version id (`value == resolvedModel`).
fn is_active_alias(model: &Json) -> bool {
	let value = model["value"].str_or_empty();
	let resolved = model["resolvedModel"].str_or_empty();
	!value.is_empty() && !resolved.is_empty() && value != resolved
}

/// The SDK's model list (`supportedModels()`): each model's alias or id, its name, whether it is
/// Claude Code's own default (its `default` row), and its effort levels. When active family aliases
/// are present, older pinned version ids (`value == resolvedModel`) are dropped; when no row names
/// an alias (or `resolvedModel` is omitted), every row is kept. The SDK names no model's default
/// level.
fn model_list(models: &Json) -> Vec<Model> {
	let items = models.items();
	let only_aliases = items.iter().any(is_active_alias);
	items
		.iter()
		.filter(|model| !only_aliases || is_active_alias(model))
		.map(|model| {
			let default = model["value"].as_str() == Some(OWN_DEFAULT);
			Model {
				id: model["value"].str_or_empty().to_owned(),
				name: if default { default_row_name(model, items) } else { model["displayName"].str_or_empty().to_owned() },
				default,
				efforts: model["supportedEffortLevels"].strs().into_iter().map(str::to_owned).collect(),
				default_effort: None,
			}
		})
		.collect()
}

/// The `default` row's name, which names the model it runs ("Default (Opus 5.5)"), since its own
/// ("Default (recommended)") does not: the model its description starts with ("Opus 5.5 · Best for
/// everyday, complex tasks"), else the name of the listed row it resolves to, else "Default".
fn default_row_name(row: &Json, items: &[Json]) -> String {
	let described = row["description"].as_str().and_then(|text| text.split_once(" · ")).map(|(name, _)| name.trim());
	let listed = || {
		let resolved = row["resolvedModel"].as_str().filter(|id| !id.is_empty())?;
		items.iter().find(|model| model["value"].as_str() != Some(OWN_DEFAULT) && model["resolvedModel"].as_str() == Some(resolved))?["displayName"].as_str()
	};
	described.filter(|name| !name.is_empty()).or_else(listed).filter(|name| !name.is_empty()).map_or_else(|| "Default".to_owned(), default_name)
}

/// Whether an SDK message says Claude Code's sign-in was refused.
pub(crate) fn signed_out(message: &Json) -> bool {
	message["type"].as_str() == Some("assistant") && message["error"].as_str() == Some("authentication_failed")
}

/// Message content as the Anthropic API takes it. Claude Code runs words that start with a slash as
/// a command of its own, so those get a line before them and reach the teacher as they are.
fn content(parts: &[Part]) -> Json {
	parts
		.iter()
		.map(|part| match part {
			Part::Text(text) if text.trim_start().starts_with('/') => json!({ "type": "text", "text": format!("Message:\n{text}") }),
			Part::Text(text) => json!({ "type": "text", "text": text }),
			Part::Image { mime, base64 } => json!({ "type": "image", "source": { "type": "base64", "media_type": mime, "data": base64 } }),
		})
		.collect()
}

pub(crate) fn send(session: &str, parts: &[Part]) -> Json {
	json!({ "type": "send", "session": session, "content": content(parts) })
}

pub(crate) fn interrupt(session: &str) -> Json {
	json!({ "type": "interrupt", "session": session })
}

pub(crate) fn model(session: &str, model: &str) -> Json {
	json!({ "type": "model", "session": session, "model": model })
}

/// None goes back to the model's own default.
pub(crate) fn effort(session: &str, effort: Option<&str>) -> Json {
	json!({ "type": "effort", "session": session, "effort": effort })
}

pub(crate) fn close(session: &str) -> Json {
	json!({ "type": "close", "session": session })
}

/// A tool's result as MCP content.
pub(crate) fn tool_result(id: &str, reply: &ToolReply) -> Json {
	let content: Json = reply
		.content
		.iter()
		.map(|part| match part {
			Part::Text(text) => json!({ "type": "text", "text": text }),
			Part::Image { mime, base64 } => json!({ "type": "image", "data": base64, "mimeType": mime }),
		})
		.collect();
	json!({ "type": "tool_result", "id": id, "content": content, "isError": reply.is_error, "endTurn": reply.ends_turn })
}

pub(crate) fn approval(id: &str, verdict: &Verdict) -> Json {
	// The SDK passes a refusal's message to Claude, and needs one.
	let message = match &verdict.message {
		None if !verdict.allow => Verdict::refused().message,
		message => message.clone(),
	};
	json!({ "type": "approval", "id": id, "allow": verdict.allow, "message": message })
}

/// A line from the helper.
#[derive(Debug, PartialEq)]
pub(crate) enum FromHelper {
	Opened { session: String, native_id: String },
	Sdk { session: String, message: Json },
	ToolCall { id: String, session: String, call: ToolCall },
	Approval { id: String, session: String, ask: Ask },
	/// A session's query ended: closed by godspeed, or its Claude Code stopped.
	Closed { session: String },
	/// The answer to a `models` question, or why there is none.
	Models { id: String, models: Result<Vec<Model>, String> },
	/// Claude Code refused a new model or effort; the session goes on as it was, its turn too.
	Refused { session: String, change: Change, message: String },
	Error { session: Option<String>, message: String },
}

pub(crate) fn from_helper(line: &str) -> Result<FromHelper, String> {
	let mut message = gs_json::parse(line).map_err(|err| format!("not JSON ({err})"))?;
	let text = |key: &str| message[key].str_or_empty().to_owned();
	Ok(match message["type"].as_str() {
		Some("opened") => FromHelper::Opened { session: text("session"), native_id: text("nativeId") },
		// Moved out, not copied: a tool result in it can hold a whole file.
		Some("sdk") => FromHelper::Sdk { session: text("session"), message: message.get_mut("message").map(std::mem::take).unwrap_or_default() },
		Some("tool_call") => FromHelper::ToolCall { id: text("id"), session: text("session"), call: ToolCall { id: text("toolUseId"), name: text("name"), args: message["args"].clone() } },
		Some("approval") => FromHelper::Approval { id: text("id"), session: text("session"), ask: Ask::Tool { name: text("tool"), input: message["input"].clone() } },
		Some("closed") => FromHelper::Closed { session: text("session") },
		Some("models") => FromHelper::Models { id: text("id"), models: message["error"].as_str().map_or_else(|| Ok(model_list(&message["models"])), |err| Err(err.to_owned())) },
		Some("refused") => {
			let change = match message["change"].as_str() {
				Some("model") => Change::Model,
				Some("effort") => Change::Effort,
				other => return Err(format!("unknown change {other:?}")),
			};
			FromHelper::Refused { session: text("session"), change, message: text("message") }
		}
		Some("error") => FromHelper::Error { session: message["session"].as_str().map(str::to_owned), message: text("message") },
		other => return Err(format!("unknown type {other:?}")),
	})
}

/// What one turn's reading keeps between SDK messages.
#[derive(Default)]
pub(crate) struct Reading {
	/// Claude Code's own tool calls still running, by tool-use id.
	own: HashMap<String, (String, Json)>,
	/// The model call under way: what it read, until its output count arrives.
	call: Option<Usage>,
	/// An open streaming text block: `Some(Some(index))` when its SSE block index is known,
	/// `Some(None)` when opened by a delta with no index.
	open_text_block: Option<Option<i64>>,
	/// The reply's text, also past a message that was cut off in it.
	writing: Writing,
	/// godspeed asked the turn to stop.
	pub interrupting: bool,
	/// Claude Code's sign-in was refused, so the app's own sentence goes before the result's words.
	signed_out: bool,
	/// What Claude Code itself said went wrong (a plan limit, a lost connection), for a result
	/// that does not say it.
	notice: Option<String>,
	/// The texts and godspeed calls each message of the reply gave, by the message's id, without
	/// what Claude Code took back. Empty: the turn has no reply.
	gave: HashMap<String, (Vec<String>, Vec<String>)>,
}

/// Extracts bounded text output from a Claude `tool_result` block's `content` field, handling both
/// plain strings and arrays of `{type: "text" | "image"}` blocks while stripping base64 payloads.
fn extract_tool_result_output(content: &Json) -> Option<Json> {
	let text = match content {
		Json::Str(s) => s.clone(),
		Json::Arr(items) => {
			let mut parts = Vec::new();
			for item in items {
				match item["type"].as_str() {
					Some("text") => {
						let chunk = item["text"].str_or_empty();
						if !chunk.is_empty() {
							parts.push(chunk.to_owned());
						}
					}
					Some("image") => parts.push("[image]".to_owned()),
					_ => {}
				}
			}
			parts.join("\n")
		}
		_ => return None,
	};
	if text.is_empty() {
		return None;
	}
	Some(Json::Str(cap_utf8(&text, OWN_TOOL_OUTPUT_MAX)))
}

/// What the messages gave that `message` says are dropped, if they gave anything: Claude Code
/// throws a whole reply away when a tool call in it cannot be read, and asks the model again. It
/// names them on the new reply, and before it on the message or notice that asks for one.
fn taken_back(message: &Json, reading: &mut Reading) -> Option<SessionEvent> {
	let (mut texts, mut calls) = (Vec::new(), Vec::new());
	for id in message["supersedes"].strs().into_iter().chain(message["retracted_message_uuids"].strs()) {
		if let Some((said, called)) = reading.gave.remove(id) {
			texts.extend(said);
			calls.extend(called);
		}
	}
	if texts.is_empty() && calls.is_empty() {
		return None;
	}
	reading.writing.next_stands_alone();
	Some(SessionEvent::TakenBack { texts, calls })
}

fn close_open_text(reading: &mut Reading, events: &mut Vec<SessionEvent>) {
	if reading.open_text_block.take().is_some() {
		events.push(SessionEvent::TextBlockEnd);
	}
}

/// The godspeed tool a Claude Code tool name names (`mcp__godspeed__quiz` is quiz).
fn godspeed_tool(name: &str) -> Option<&str> {
	name.strip_prefix("mcp__")?.strip_prefix(TOOL_SERVER)?.strip_prefix("__")
}

fn read_stream_event(event: &Json, reading: &mut Reading, events: &mut Vec<SessionEvent>) {
	match event["type"].as_str() {
		Some("content_block_start") => {
			if event["content_block"]["type"].as_str() == Some("text") {
				reading.open_text_block = Some(event["index"].as_i64());
			} else {
				reading.writing.left_text();
				close_open_text(reading, events);
			}
		}
		Some("content_block_delta") if event["delta"]["type"].as_str() == Some("text_delta") => {
			if reading.open_text_block.is_none() {
				reading.open_text_block = Some(event["index"].as_i64());
			}
			let words = event["delta"]["text"].str_or_empty();
			reading.writing.words_came(event["index"].as_i64(), words, events);
			events.push(SessionEvent::TextDelta(words.to_owned()));
		}
		Some("content_block_stop") => {
			let stop_index = event["index"].as_i64();
			let matches_open = match reading.open_text_block {
				Some(None) => true,
				Some(Some(expected)) => stop_index.is_none() || stop_index == Some(expected),
				None => false,
			};
			if matches_open {
				close_open_text(reading, events);
			}
		}
		Some("message_start") => {
			reading.writing.message_started();
			let usage = &event["message"]["usage"];
			let cached = token_count(&usage["cache_read_input_tokens"]);
			let written = token_count(&usage["cache_creation_input_tokens"]);
			reading.call = Some(Usage { input: token_count(&usage["input_tokens"]) + written + cached, cached, written, output: 0 });
		}
		Some("message_delta") => {
			reading.writing.message_ended(event["delta"]["stop_reason"].as_str());
			close_open_text(reading, events);
			if let Some(mut usage) = reading.call.take() {
				usage.output = token_count(&event["usage"]["output_tokens"]);
				events.push(SessionEvent::Usage(usage));
			}
		}
		Some("message_stop") => close_open_text(reading, events),
		_ => {}
	}
}

/// The events one SDK message makes, and the turn's end when it is the result. Messages from a
/// subagent (`parent_tool_use_id`) are not the reply.
pub(crate) fn read_sdk(message: &Json, reading: &mut Reading) -> (Vec<SessionEvent>, Option<End>) {
	let mut events = Vec::new();
	if !message["parent_tool_use_id"].is_null() {
		return (events, None);
	}
	events.extend(taken_back(message, reading));
	match message["type"].as_str() {
		Some("stream_event") => read_stream_event(&message["event"], reading, &mut events),
		// Its words name a command of Claude Code's own window, which godspeed has not.
		Some("assistant") if signed_out(message) => {
			reading.signed_out = true;
			reading.notice = Some(FolderAgent::Claude.not_signed_in());
		}
		// Claude Code wrote this message, not the model: its words are the turn's error.
		Some("assistant") if !message["error"].str_or_empty().is_empty() => {
			let words = message["message"]["content"].items().iter().map(|block| block["text"].str_or_empty()).filter(|text| !text.trim().is_empty()).collect::<Vec<_>>().join("\n");
			if !words.is_empty() {
				reading.notice = Some(words);
			}
		}
		Some("assistant") => {
			let (mut texts, mut calls) = (Vec::new(), Vec::new());
			for block in message["message"]["content"].items() {
				let (id, name, input) = (block["id"].str_or_empty().to_owned(), block["name"].str_or_empty(), block["input"].clone());
				match block["type"].as_str() {
					Some("text") if !block["text"].str_or_empty().is_empty() => {
						reading.open_text_block = None;
						texts.push(reading.writing.text_came(block["text"].str_or_empty(), &mut events));
					}
					Some("tool_use") => {
						reading.writing.next_stands_alone();
						if let Some(name) = godspeed_tool(name) {
							calls.push(ToolCall { id, name: name.to_owned(), args: input });
						} else {
							reading.own.insert(id.clone(), (name.to_owned(), input.clone()));
							events.push(SessionEvent::OwnTool { id, name: name.to_owned(), input, done: false, output: None, is_error: false });
						}
					}
					_ => {}
				}
			}
			if !texts.is_empty() || !calls.is_empty() {
				reading.gave.insert(message["uuid"].str_or_empty().to_owned(), (texts, calls.iter().map(|call: &ToolCall| call.id.clone()).collect()));
			}
			if !calls.is_empty() {
				events.push(SessionEvent::Calls(calls));
			}
		}
		Some("user") => {
			for block in message["message"]["content"].items() {
				if block["type"].as_str() == Some("tool_result")
					&& let Some((id, (name, input))) = reading.own.remove_entry(block["tool_use_id"].str_or_empty())
				{
					let output = extract_tool_result_output(&block["content"]);
					let is_error = block["is_error"].truthy();
					events.push(SessionEvent::OwnTool { id, name, input, done: true, output, is_error });
				}
			}
		}
		Some("system") if message["subtype"].as_str() == Some("compact_boundary") => events.push(SessionEvent::Compacted),
		Some("result") => {
			reading.open_text_block = None;
			let subtype = message["subtype"].as_str().unwrap_or("no result");
			let errors = message["errors"].strs().join("; ");
			let notice = reading.notice.take();
			let end = match subtype {
				// Claude Code can call a turn a success that has only its own notice and no reply.
				"success" if !message["is_error"].truthy() && (!reading.gave.is_empty() || notice.is_none()) => End::Completed,
				"success" if reading.signed_out => End::Failed(FolderAgent::Claude.not_signed_in()),
				"success" => {
					let said = message["result"].as_str().filter(|words| !words.trim().is_empty()).map(str::to_owned);
					End::Failed(said.or(notice).unwrap_or_else(|| "Claude Code reported an error".to_owned()))
				}
				// An interrupted turn reports an error; it was godspeed's own Stop.
				"error_during_execution" if reading.interrupting => End::Interrupted,
				_ if errors.is_empty() => End::Failed(notice.unwrap_or_else(|| format!("the turn ended with {subtype}"))),
				_ => End::Failed(errors),
			};
			return (events, Some(end));
		}
		_ => {}
	}
	(events, None)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn words_that_start_with_a_slash_are_not_sent_as_a_command() {
		let sent = |words: &str| {
			let message = send("s1", &[Part::Text("[Today] Monday".to_owned()), Part::Text(words.to_owned())]);
			assert_eq!(message["content"][0]["text"].as_str(), Some("[Today] Monday"));
			message["content"][1]["text"].as_str().unwrap().to_owned()
		};
		assert_eq!(sent("/help"), "Message:\n/help");
		assert_eq!(sent(" /quiz me"), "Message:\n /quiz me");
		assert_eq!(sent("Why is 1/2 a half?"), "Why is 1/2 a half?");
	}

	#[test]
	fn message_usage_records_cache_writes_beside_total_input_and_cached_reads() {
		let mut reading = Reading::default();
		let start = json!({
			"type": "stream_event",
			"parent_tool_use_id": null,
			"event": {
				"type": "message_start",
				"message": {
					"usage": {
						"input_tokens": 5,
						"cache_creation_input_tokens": 12_340,
						"cache_read_input_tokens": 20_000,
					}
				}
			}
		});
		let delta = json!({
			"type": "stream_event",
			"parent_tool_use_id": null,
			"event": {
				"type": "message_delta",
				"usage": { "output_tokens": 77 }
			}
		});
		assert_eq!(read_sdk(&start, &mut reading).0.len(), 0);
		let (events, end) = read_sdk(&delta, &mut reading);
		assert_eq!(end, None);
		assert_eq!(events.len(), 1);
		match &events[0] {
			SessionEvent::Usage(usage) => assert_eq!(*usage, Usage { input: 32_345, cached: 20_000, written: 12_340, output: 77 }),
			other => panic!("expected Usage event, got {other:?}"),
		}
	}

	#[test]
	fn text_block_end_fires_on_stop_non_text_start_and_message_delta_without_duplicating_text_done() {
		let mut reading = Reading::default();
		let start_text = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } } });
		let delta = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Hello." } } });
		let stop_text = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "content_block_stop", "index": 0 } });
		let start_tool = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "t1", "name": "mcp__godspeed__update_space" } } });
		let stop_tool = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "content_block_stop", "index": 1 } });

		assert!(read_sdk(&start_text, &mut reading).0.is_empty());
		assert!(matches!(read_sdk(&delta, &mut reading).0.as_slice(), [SessionEvent::TextDelta(t)] if t == "Hello."));
		assert!(matches!(read_sdk(&stop_text, &mut reading).0.as_slice(), [SessionEvent::TextBlockEnd]));
		// Non-text block start/stop does not emit another TextBlockEnd.
		assert!(read_sdk(&start_tool, &mut reading).0.is_empty());
		assert!(read_sdk(&stop_tool, &mut reading).0.is_empty());

		// Omitted content_block_start: text_delta alone opens the block, non-text start closes it.
		assert!(matches!(read_sdk(&delta, &mut reading).0.as_slice(), [SessionEvent::TextDelta(_)]));
		assert!(matches!(read_sdk(&start_tool, &mut reading).0.as_slice(), [SessionEvent::TextBlockEnd]));

		// message_delta closes an open text block if content_block_stop never arrived.
		assert!(matches!(read_sdk(&delta, &mut reading).0.as_slice(), [SessionEvent::TextDelta(_)]));
		let msg_delta = json!({ "type": "stream_event", "parent_tool_use_id": null, "event": { "type": "message_delta", "usage": { "output_tokens": 5 } } });
		assert!(matches!(read_sdk(&msg_delta, &mut reading).0.as_slice(), [SessionEvent::TextBlockEnd]));
	}

	#[test]
	fn a_reply_claude_code_drops_is_taken_back_once_with_its_words_and_calls() {
		let mut reading = Reading::default();
		let assistant = |uuid: &str, supersedes: &[&str], block: Json| json!({ "type": "assistant", "parent_tool_use_id": null, "uuid": uuid, "supersedes": supersedes.iter().copied().collect::<Json>(), "message": { "content": [block] } });
		let text = |words: &str| json!({ "type": "text", "text": words });
		let call = |id: &str| json!({ "type": "tool_use", "id": id, "name": "mcp__godspeed__quiz", "input": {} });
		read_sdk(&assistant("a", &[], text("Sets are lists.")), &mut reading);
		read_sdk(&assistant("b", &[], call("c1")), &mut reading);
		read_sdk(&assistant("kept", &[], text("Before.")), &mut reading);

		let (events, _) = read_sdk(&assistant("c", &["a", "b", "unknown"], text("Sets are groups.")), &mut reading);
		let [SessionEvent::TakenBack { texts, calls }, SessionEvent::TextDone(new)] = events.as_slice() else { panic!("{events:?}") };
		assert_eq!((texts.as_slice(), calls.as_slice(), new.as_str()), (&["Sets are lists.".to_owned()][..], &["c1".to_owned()][..], "Sets are groups."));

		// The message that asks again names them first, and the new reply once more.
		let again = json!({ "type": "user", "parent_tool_use_id": null, "retracted_message_uuids": ["a", "c"], "message": { "content": "Please retry the tool call now." } });
		let (events, _) = read_sdk(&again, &mut reading);
		assert!(matches!(events.as_slice(), [SessionEvent::TakenBack { texts, calls }] if texts == &["Sets are groups."] && calls.is_empty()), "{events:?}");
		let (events, _) = read_sdk(&assistant("d", &["c"], text("Sets are groups.")), &mut reading);
		assert!(matches!(events.as_slice(), [SessionEvent::TextDone(_)]), "{events:?}");
	}

	#[test]
	fn a_notice_of_claude_code_is_the_error_of_a_turn_with_no_reply() {
		let notice = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Prompt is too long" }] }, "parent_tool_use_id": null, "error": "invalid_request" });
		let answer = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Here is the proof." }] }, "parent_tool_use_id": null });
		let result = |subtype: &str, is_error: bool| json!({ "type": "result", "subtype": subtype, "is_error": is_error, "result": "", "parent_tool_use_id": null });
		let end = |messages: &[&Json]| {
			let mut reading = Reading::default();
			messages.iter().find_map(|message| read_sdk(message, &mut reading).1)
		};
		let told = Some(End::Failed("Prompt is too long".to_owned()));
		assert_eq!(end(&[&notice, &result("success", true)]), told, "the result has no words of its own");
		assert_eq!(end(&[&notice, &result("success", false)]), told, "a success with no reply");
		assert_eq!(end(&[&notice, &result("error_max_turns", true)]), told);
		assert_eq!(end(&[&answer, &notice, &result("success", false)]), Some(End::Completed), "the answer came before the notice");
		let (mut dropped, mut dropping) = (answer.clone(), notice.clone());
		dropped.try_set("uuid", "m1").unwrap();
		dropping.try_set("supersedes", json!(["m1"])).unwrap();
		assert_eq!(end(&[&dropped, &dropping, &result("success", false)]), told, "the answer was taken back");
		let refused = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Please run /login" }] }, "parent_tool_use_id": null, "error": "authentication_failed" });
		let signed_out = Some(End::Failed(FolderAgent::Claude.not_signed_in()));
		assert_eq!(end(&[&refused, &result("success", false)]), signed_out, "a refused sign-in with no reply");
		assert_eq!(end(&[&refused, &result("error_max_turns", true)]), signed_out);
	}

	#[test]
	fn own_tool_result_extracts_string_and_array_content_strips_images_and_caps_at_16kib() {
		let mut reading = Reading::default();
		let start = json!({
			"type": "assistant",
			"parent_tool_use_id": null,
			"message": { "content": [
				{ "type": "tool_use", "id": "b1", "name": "Bash", "input": { "command": "ls" } },
				{ "type": "tool_use", "id": "b2", "name": "Read", "input": { "file_path": "a.png" } }
			] }
		});
		let (started, _) = read_sdk(&start, &mut reading);
		assert_eq!(started.len(), 2);

		let big = "x".repeat(OWN_TOOL_OUTPUT_MAX + 500);
		let user = json!({
			"type": "user",
			"parent_tool_use_id": null,
			"message": { "content": [
				{ "type": "tool_result", "tool_use_id": "b1", "content": big, "is_error": true },
				{ "type": "tool_result", "tool_use_id": "b2", "content": [
					{ "type": "text", "text": "caption" },
					{ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }
				], "is_error": false }
			] }
		});
		let (done, _) = read_sdk(&user, &mut reading);
		assert_eq!(done.len(), 2);
		match &done[0] {
			SessionEvent::OwnTool { id, done: true, output: Some(Json::Str(s)), is_error: true, .. } => {
				assert_eq!(id, "b1");
				assert_eq!(s.len(), OWN_TOOL_OUTPUT_MAX);
			}
			other => panic!("unexpected first own tool result: {other:?}"),
		}
		match &done[1] {
			SessionEvent::OwnTool { id, done: true, output: Some(Json::Str(s)), is_error: false, .. } => {
				assert_eq!(id, "b2");
				assert_eq!(s, "caption\n[image]");
				assert!(!s.contains("AAAA"));
			}
			other => panic!("unexpected second own tool result: {other:?}"),
		}
	}
}
