//! ACP JSON-RPC 2.0 wire shapes for `agy acp`: request params, `session/update` notifications,
//! `session/request_permission` callbacks, model and thought-level discovery, and bounded own-tool
//! output extraction. Pure.

use gs_json::{Json, Obj, json, stringify};

use crate::claude::protocol::TOOL_SERVER;
use crate::event::{OWN_TOOL_OUTPUT_MAX, Part, cap_utf8, token_count};
pub(crate) use crate::jsonrpc::INITIALIZE;
use crate::session::SessionSpec;

pub(crate) const SESSION_NEW: &str = "session/new";
pub(crate) const SESSION_RESUME: &str = "session/resume";
pub(crate) const SESSION_CLOSE: &str = "session/close";
pub(crate) const SESSION_PROMPT: &str = "session/prompt";
pub(crate) const SESSION_CANCEL: &str = "session/cancel";
pub(crate) const SET_CONFIG_OPTION: &str = "session/set_config_option";
pub(crate) const SET_MODE: &str = "session/set_mode";

pub(crate) const SESSION_UPDATE: &str = "session/update";
pub(crate) const REQUEST_PERMISSION: &str = "session/request_permission";

/// Prefix `agy acp` adds to MCP tool names on `tool_call`, `tool_call_update`, and permissions.
pub(crate) const TOOL_PREFIX: &str = "mcp_godspeed_";

pub(crate) fn initialize(version: &str) -> Json {
	json!({
		"protocolVersion": 1,
		"clientCapabilities": {},
		"clientInfo": { "name": "godspeed", "version": version },
	})
}

fn session_meta(instructions: &str, has_mcp: bool) -> Option<Json> {
	let mut antigravity = Obj::new();
	if !instructions.is_empty() {
		antigravity.insert("systemPrompt", json!({ "append": instructions }));
	}
	if has_mcp {
		antigravity.insert("eagerMcpServers", json!([TOOL_SERVER]));
	}
	if antigravity.is_empty() {
		return None;
	}
	Some(json!({ "antigravity": Json::Obj(antigravity) }))
}

fn session_params(spec: &SessionSpec, mcp_server: Option<Json>, resume_id: Option<&str>) -> Json {
	let mut params = Obj::new();
	if let Some(id) = resume_id {
		params.insert("sessionId", id);
	}
	params.insert("cwd", spec.cwd.to_string_lossy().into_owned());
	if !spec.read_dirs.is_empty() {
		let dirs: Vec<Json> = spec.read_dirs.iter().map(|dir| Json::from(dir.to_string_lossy().into_owned())).collect();
		params.insert("additionalDirectories", Json::Arr(dirs));
	}
	let has_mcp = mcp_server.is_some();
	let servers = mcp_server.into_iter().collect::<Vec<_>>();
	params.insert("mcpServers", Json::Arr(servers));
	if let Some(meta) = session_meta(&spec.instructions, has_mcp) {
		params.insert("_meta", meta);
	}
	Json::Obj(params)
}

pub(crate) fn session_new(spec: &SessionSpec, mcp_server: Option<Json>) -> Json {
	session_params(spec, mcp_server, None)
}

pub(crate) fn session_resume(id: &str, spec: &SessionSpec, mcp_server: Option<Json>) -> Json {
	session_params(spec, mcp_server, Some(id))
}

pub(crate) fn model_probe_new(cwd: &str) -> Json {
	json!({ "cwd": cwd, "mcpServers": [] })
}

pub(crate) fn session_close(id: &str) -> Json {
	json!({ "sessionId": id })
}

pub(crate) fn session_cancel(id: &str) -> Json {
	json!({ "sessionId": id })
}

pub(crate) fn set_config_option(id: &str, config_id: &str, value: &str) -> Json {
	json!({ "sessionId": id, "configId": config_id, "value": value })
}

pub(crate) fn set_mode(id: &str, mode_id: &str) -> Json {
	json!({ "sessionId": id, "modeId": mode_id })
}

pub(crate) fn session_prompt(id: &str, parts: &[Part]) -> Json {
	let prompt: Vec<Json> = parts
		.iter()
		.map(|part| match part {
			Part::Text(text) => json!({ "type": "text", "text": text }),
			Part::Image { mime, base64 } => json!({ "type": "image", "data": base64, "mimeType": mime }),
		})
		.collect();
	json!({ "sessionId": id, "prompt": prompt })
}

pub(crate) fn session_id(result: &Json) -> Option<String> {
	result["sessionId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned)
}

/// Unprefixes an ACP MCP tool name (`mcp_godspeed_<tool>`) if it belongs to godspeed's server.
pub(crate) fn unprefix_godspeed_tool(name: &str) -> Option<&str> {
	name.strip_prefix(TOOL_PREFIX).filter(|rest| !rest.is_empty())
}

/// Removes synthetic `"toolSummary"` that `agy acp` injects into tool call arguments.
pub(crate) fn strip_tool_summary(value: &Json) -> Json {
	let Some(obj) = value.as_obj() else { return value.clone() };
	if !obj.contains_key("toolSummary") {
		return value.clone();
	}
	let mut cleaned = obj.clone();
	cleaned.remove("toolSummary");
	Json::Obj(cleaned)
}

fn tool_input(update: &Json) -> Json {
	let raw = if update["rawInput"].as_obj().is_some() { &update["rawInput"] } else { &update["args"] };
	strip_tool_summary(raw)
}

/// Cumulative token usage reported in `usage_update._meta.antigravity.turnUsage` or `session/prompt`
/// result `usage`. `input` is non-cached input tokens; total input = `input + cached + written`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CumulativeUsage {
	pub input: u64,
	pub cached: u64,
	pub written: u64,
	pub output: u64,
}

impl CumulativeUsage {
	fn parse(value: &Json) -> Option<CumulativeUsage> {
		value.as_obj()?;
		Some(CumulativeUsage {
			input: token_count(&value["inputTokens"]),
			cached: token_count(&value["cachedReadTokens"]),
			written: token_count(&value["cachedWriteTokens"]),
			output: token_count(&value["outputTokens"]),
		})
	}
}

/// Parsed fields of an ACP `tool_call_update` notification.
#[derive(Debug, PartialEq)]
pub(crate) struct ToolProgress {
	pub id: String,
	pub name: String,
	pub args: Json,
	pub status: String,
	pub raw_output: Json,
	pub content: Json,
}

/// One parsed `session/update` payload.
#[derive(Debug, PartialEq)]
pub(crate) enum Update {
	TextChunk { message_id: Option<String>, text: String },
	ThoughtChunk,
	ToolCall { id: String, name: String, args: Json },
	ToolProgress(ToolProgress),
	Usage(CumulativeUsage),
	Other,
}

pub(crate) fn parse_update(params: &Json) -> Option<(String, Update)> {
	let session = params["sessionId"].as_str()?.to_owned();
	let update = &params["update"];
	let kind = update["sessionUpdate"].as_str().unwrap_or_default();
	let parsed = match kind {
		"agent_message_chunk" => {
			let content = &update["content"];
			let text = if content["type"].as_str() == Some("text") { content["text"].as_str().unwrap_or_default() } else { "" };
			if text.is_empty() {
				Update::Other
			} else {
				let message_id = update["messageId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned);
				Update::TextChunk { message_id, text: text.to_owned() }
			}
		}
		"agent_thought_chunk" => Update::ThoughtChunk,
		"tool_call" => {
			let id = update["toolCallId"].str_or_empty().to_owned();
			let name = update["name"].str_or_empty().to_owned();
			Update::ToolCall { id, name, args: tool_input(update) }
		}
		"tool_call_update" => {
			let id = update["toolCallId"].str_or_empty().to_owned();
			let name = update["name"].str_or_empty().to_owned();
			let status = update["status"].str_or_empty().to_owned();
			Update::ToolProgress(ToolProgress {
				id,
				name,
				args: tool_input(update),
				status,
				raw_output: update["rawOutput"].clone(),
				content: update["content"].clone(),
			})
		}
		"usage_update" => {
			let turn_usage = &update["_meta"]["antigravity"]["turnUsage"];
			match CumulativeUsage::parse(turn_usage) {
				Some(usage) => Update::Usage(usage),
				None => Update::Other,
			}
		}
		_ => Update::Other,
	};
	Some((session, parsed))
}

pub(crate) fn prompt_usage(result: &Json) -> Option<CumulativeUsage> {
	CumulativeUsage::parse(&result["usage"])
}

pub(crate) fn stop_reason(result: &Json) -> &str {
	result["stopReason"].as_str().unwrap_or("end_turn")
}

/// Parsed `session/request_permission` request from `agy acp`.
#[derive(Debug, PartialEq)]
pub(crate) struct PermissionRequest {
	pub session_id: String,
	pub tool_name: String,
	pub input: Json,
	pub allow_option_id: String,
	pub reject_option_id: String,
}

pub(crate) fn parse_permission(params: &Json) -> Option<PermissionRequest> {
	let session_id = params["sessionId"].as_str()?.to_owned();
	let tool_call = &params["toolCall"];
	let tool_name = tool_call["name"]
		.as_str()
		.or_else(|| tool_call["title"].as_str())
		.unwrap_or_default()
		.to_owned();
	let input = tool_input(tool_call);
	let options = params["options"].items();
	let find_kind = |wanted: &[&str], fallback: &str| {
		for kind in wanted {
			if let Some(id) = options.iter().find(|opt| opt["kind"].as_str() == Some(*kind)).and_then(|opt| opt["optionId"].as_str()) {
				return id.to_owned();
			}
		}
		fallback.to_owned()
	};
	let allow_option_id = find_kind(&["allow_once", "allow_always"], "allow");
	let reject_option_id = find_kind(&["reject_once", "reject_always"], "deny");
	Some(PermissionRequest { session_id, tool_name, input, allow_option_id, reject_option_id })
}

pub(crate) fn permission_answer(option_id: &str) -> Json {
	json!({ "outcome": { "outcome": "selected", "optionId": option_id } })
}

/// Extracts bounded output and error flag from an Antigravity `tool_call_update` payload.
pub(crate) fn own_tool_result(status: &str, raw_output: &Json, content: &Json) -> (Option<Json>, bool) {
	let failed_status = status.eq_ignore_ascii_case("failed");
	let exit_code = raw_output["exit_code"].as_i64().or_else(|| raw_output["exitCode"].as_i64());
	let is_error = failed_status || exit_code.is_some_and(|code| code != 0) || !raw_output["error"].is_null();

	let text = if let Some(out) = raw_output["output"].as_str().filter(|s| !s.is_empty()) {
		Some(out.to_owned())
	} else if let Some(out) = raw_output.as_str().filter(|s| !s.is_empty()) {
		Some(out.to_owned())
	} else {
		extract_content_text(content)
	};
	let output = match text {
		Some(text) => Some(Json::Str(cap_utf8(&text, OWN_TOOL_OUTPUT_MAX))),
		None if !raw_output.is_null() => {
			let dumped = stringify(raw_output);
			(!dumped.is_empty() && dumped != "{}").then(|| Json::Str(cap_utf8(&dumped, OWN_TOOL_OUTPUT_MAX)))
		}
		None => None,
	};
	(output, is_error)
}

fn extract_content_text(content: &Json) -> Option<String> {
	let mut parts = Vec::new();
	for item in content.items() {
		if let Some(text) = item["content"]["text"].as_str().or_else(|| item["text"].as_str())
			&& !text.is_empty()
		{
			parts.push(text.to_owned());
		} else if item["type"].as_str() == Some("diff")
			&& let Some(path) = item["path"].as_str()
		{
			parts.push(format!("Edited {path}"));
		}
	}
	(!parts.is_empty()).then(|| parts.join("\n"))
}

/// Parses `(id, name, is_default)` base models from `configOptions` in `session/new`.
pub(crate) fn parse_base_models(result: &Json) -> Vec<(String, String, bool)> {
	let Some(model_opt) = result["configOptions"].items().iter().find(|opt| opt["id"].as_str() == Some("model")) else {
		return Vec::new();
	};
	let current = model_opt["currentValue"].as_str();
	let mut out = Vec::new();
	for opt in model_opt["options"].items() {
		let Some(id) = opt["value"].as_str().filter(|v| !v.is_empty()) else { continue };
		let name = opt["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
		out.push((id.to_owned(), name.to_owned(), current == Some(id)));
	}
	out
}

/// Parses `(efforts, default_effort)` from `configOptions` in `session/new` or
/// `session/set_config_option`.
pub(crate) fn parse_thought_levels(result: &Json) -> (Vec<String>, Option<String>) {
	let Some(opt) = result["configOptions"].items().iter().find(|opt| opt["id"].as_str() == Some("thought_level")) else {
		return (Vec::new(), None);
	};
	let efforts: Vec<String> = opt["options"]
		.items()
		.iter()
		.filter_map(|item| item["value"].as_str().filter(|v| !v.is_empty()).map(str::to_owned))
		.collect();
	let default_effort = opt["currentValue"]
		.as_str()
		.filter(|cur| efforts.iter().any(|e| e == cur))
		.map(str::to_owned);
	(efforts, default_effort)
}

/// True when an ACP error message indicates missing or expired Google sign-in.
pub(crate) fn is_auth_error(error: &str) -> bool {
	let lower = error.to_ascii_lowercase();
	lower.contains("-32000") || lower.contains("authentication required") || lower.contains("unauthenticated") || lower.contains("not logged in")
}
