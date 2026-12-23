//! Bounded input and output preview formatting for inline collapsible tool rows.
//! Runs once on the background read thread or in `ui_stream`, never inside UI `render()`.

use gs_base::terminal_text::plain;
use gs_base::text;
use gs_json::{Json, stringify_pretty};

use super::teacher_steps::StepNames;
use crate::messages::citations::cites_in_words;

/// Max lines and UTF-8 bytes kept in a pre-formatted unfolded preview.
pub(super) const PREVIEW_MAX_LINES: usize = 22;
const PREVIEW_MAX_BYTES: usize = 2048;
/// The same for a background job's brief: its row is the only place the learner can read it.
const BRIEF_MAX_LINES: usize = 200;
const BRIEF_MAX_BYTES: usize = 16 * 1024;

pub(super) fn godspeed_input_preview(tool: &str, args: &Json, names: &dyn StepNames) -> Option<String> {
	match tool {
		"update_space" => format_update_space_input(args),
		"read_space" => args["space_id"].as_str().and_then(|id| names.space(id)),
		"read" | "pdf" | "ls" => args["path"].as_str().map(text::trim).filter(|s| !s.is_empty()).map(str::to_owned),
		"grep" | "find" => args["pattern"].as_str().map(text::trim).filter(|s| !s.is_empty()).map(str::to_owned),
		"search_space_files" | "search_graph" | "search_vault" => args["query"].as_str().map(text::trim).filter(|s| !s.is_empty()).map(str::to_owned),
		"research" => args["question"].as_str().or_else(|| args["query"].as_str()).map(text::trim).filter(|s| !s.is_empty()).map(str::to_owned),
		"add_space_deadline" => {
			let mut lines = Vec::new();
			if let Some(n) = args["name"].as_str().map(text::trim).filter(|s| !s.is_empty()) {
				lines.push(n.to_owned());
			}
			if let Some(d) = args["date"].as_str().map(text::trim).filter(|s| !s.is_empty()) {
				lines.push(format!("Due {d}"));
			}
			(!lines.is_empty()).then(|| lines.join("\n"))
		}
		"remember" => args["text"].as_str().map(text::trim).filter(|s| !s.is_empty()).map(|s| cap_preview(s).0),
		"save_rule" => args["rule"].as_str().map(text::trim).filter(|s| !s.is_empty()).map(|s| cap_preview(s).0),
		_ => compact_json_preview(args),
	}
}

/// Human-readable summary for `update_space` instead of dumping a raw 200-line JSON blob.
fn format_update_space_input(args: &Json) -> Option<String> {
	let mut lines = Vec::new();
	if let Some(name) = args["name"].as_str().map(text::trim).filter(|s| !s.is_empty()) {
		lines.push(format!("Name: {name}"));
	}
	if let Some(desc) = args["description"].as_str().map(text::trim).filter(|s| !s.is_empty()) {
		lines.push(format!("Description: {desc}"));
	}
	let topics = args["path"]["topics"].as_arr().or_else(|| args["topics"].as_arr());
	if let Some(list) = topics.filter(|l| !l.is_empty()) {
		let titles: Vec<&str> = list.iter().filter_map(|t| t["title"].as_str().or_else(|| t["name"].as_str()).or_else(|| t.as_str())).take(12).collect();
		lines.push(format!("Topics ({}): {}", list.len(), titles.join(", ")));
	}
	if let Some(rules) = args["rules"].as_arr().filter(|r| !r.is_empty()) {
		lines.push(format!("Rules: {}", rules.len()));
	}
	if lines.is_empty() { compact_json_preview(args) } else { Some(cap_preview(&lines.join("\n")).0) }
}

pub(super) fn codex_changes_preview(changes: &Json) -> Option<String> {
	let paths: Vec<&str> = changes.items().iter().filter_map(|c| c["path"].as_str().filter(|p| !p.is_empty())).collect();
	(!paths.is_empty()).then(|| cap_preview(&paths.join("\n")).0)
}

pub(super) fn compact_json_preview(value: &Json) -> Option<String> {
	if value.is_null() {
		return None;
	}
	if let Some(obj) = value.as_obj()
		&& obj.is_empty()
	{
		return None;
	}
	if let Some(arr) = value.as_arr()
		&& arr.is_empty()
	{
		return None;
	}
	let pretty = stringify_pretty(value, "  ");
	Some(cap_preview(&pretty).0)
}

/// Formats a tool result's output once on a background thread, returning `(preview, trimmed)`.
/// What a program printed (`from_terminal`) loses its color codes and redrawn lines, which the row
/// would show as letters. The text of a file or a page stays as it is.
pub(super) fn format_tool_output(value: &Json, from_terminal: bool) -> (Option<String>, bool) {
	if value.is_null() {
		return (None, false);
	}
	// Persisted `toolResult` message shape: `{ content: [{ type: "text", text }], ... }`.
	let raw = if let Some(content) = value.get("content").and_then(Json::as_arr) {
		let parts: Vec<&str> = content
			.iter()
			.filter(|b| b["type"].as_str() == Some("text"))
			.map(|b| b["text"].str_or_empty())
			.filter(|s| !s.trim().is_empty())
			.collect();
		parts.join("\n")
	} else if let Some(s) = value.as_str() {
		s.to_owned()
	} else if value.get("output").is_some() || value.get("exitCode").is_some() {
		let mut parts = Vec::new();
		if let Some(out) = value["output"].as_str().filter(|s| !s.trim().is_empty()) {
			parts.push(out.to_owned());
		}
		if let Some(code) = value["exitCode"].as_i64().filter(|c| *c != 0) {
			parts.push(format!("Exit code {code}"));
		}
		parts.join("\n")
	} else if let Some(changes) = value.get("changes").and_then(Json::as_arr) {
		changes.iter().filter_map(|c| c["path"].as_str()).collect::<Vec<_>>().join("\n")
	} else {
		stringify_pretty(value, "  ")
	};
	let shown = if from_terminal { plain(&raw) } else { raw };
	let cleaned = shown.trim();
	if cleaned.is_empty() || cleaned == "{}" || cleaned == "[]" {
		return (None, false);
	}
	let (capped, trimmed) = cap_preview(cleaned);
	(Some(capped), trimmed)
}

/// The brief a background job ended with and whether it was cut. The sources that the text left
/// does not name follow it, so a cut never takes them.
pub(super) fn brief_preview(result: &Json) -> (Option<String>, bool) {
	let brief = cites_in_words(result["brief"].str_or_empty());
	let brief = brief.trim();
	if brief.is_empty() {
		return (None, false);
	}
	let (mut preview, trimmed) = cap_text(brief, BRIEF_MAX_LINES, BRIEF_MAX_BYTES);
	let unnamed: Vec<&str> = result["sources"].items().iter().filter_map(|source| source["url"].as_str()).filter(|url| !preview.contains(url)).collect();
	if !unnamed.is_empty() {
		preview.push_str("\n\nSources:\n");
		preview.push_str(&unnamed.join("\n"));
	}
	(Some(preview), trimmed)
}

/// Caps text to the size of an unfolded preview.
pub(super) fn cap_preview(text: &str) -> (String, bool) {
	cap_text(text, PREVIEW_MAX_LINES, PREVIEW_MAX_BYTES)
}

/// Caps text to `max_lines` lines and `max_bytes` UTF-8 bytes without splitting chars.
fn cap_text(text: &str, max_lines: usize, max_bytes: usize) -> (String, bool) {
	let mut out = String::new();
	let mut trimmed = false;
	for (idx, line) in text.lines().enumerate() {
		if idx >= max_lines {
			trimmed = true;
			break;
		}
		let needed = line.len() + usize::from(!out.is_empty());
		if out.len() + needed > max_bytes {
			let remain = max_bytes.saturating_sub(out.len() + usize::from(!out.is_empty()));
			if remain > 0 {
				if !out.is_empty() {
					out.push('\n');
				}
				let mut cut = remain.min(line.len());
				while cut > 0 && !line.is_char_boundary(cut) {
					cut -= 1;
				}
				out.push_str(&line[..cut]);
			}
			trimmed = true;
			break;
		}
		if !out.is_empty() {
			out.push('\n');
		}
		out.push_str(line);
	}
	(out, trimmed)
}
