//! Single classifier and copy formatter for inline collapsible tool rows in chat.
//! Used identically by the live turn stream (`ui_stream`) and persisted record projection
//! (`records::lesson_items`) so live rows settle into saved rows with zero label jump.

use gs_base::text::{self, one_line};
use gs_json::Json;

use super::approval_card::{CHANGE_TOOLS, own_tool_subject};
use super::lesson_steps::{SPACE_DEFAULT_TOOLS, StepFile, step_file};
use super::question_core::QUIZ_TOOL;
use super::teacher_steps::{StepNames, external_mcp_parts, note_name, quoted};
use super::tool_preview::{cap_preview, codex_changes_preview, compact_json_preview, godspeed_input_preview};
pub use super::tool_preview::format_tool_output;
use super::tool_switches::VISUAL_TOOL;
use crate::contracts::chat::{GRADE_ANSWER_TOOL, TOPIC_DONE_TOOL};
use crate::contracts::space::base_name;
use crate::messages::native_messages::{PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use crate::messages::pending::is_question_tool;
use crate::records::agent_actions::LABEL_MAX;

/// Whether a tool call renders as an inline collapsible row in chat or stays hidden because it
/// already has its own UI or is internal plumbing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolVisibility {
	Hidden,
	Inline,
}

/// Visual icon bucket for an inline tool row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolCategory {
	Search,
	File,
	Command,
	Edit,
	Web,
	Space,
	Note,
	Agent,
	Other,
}

/// Pre-formatted labels and unfolded input summary for one tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRowCopy {
	pub running: String,
	pub settled: String,
	pub category: ToolCategory,
	pub input_preview: Option<String>,
	pub input_is_code: bool,
	pub copy_text: Option<String>,
}

/// No-op `StepNames` fallback for tests and fixtures without a live `App`.
pub struct NoStepNames;

impl StepNames for NoStepNames {
	fn space(&self, _: &str) -> Option<String> {
		None
	}
	fn file(&self, _: &str, _: &str) -> Option<String> {
		None
	}
	fn lesson(&self, _: &str) -> Option<String> {
		None
	}
	fn obsidian(&self) -> bool {
		false
	}
}

/// Godspeed tools that already render their own rich UI or are internal plumbing ("Say it once").
const HIDDEN_GODSPEED_TOOLS: [&str; 20] = [
	QUIZ_TOOL,
	"probe",
	"ask_user_question",
	"explain",
	"recall",
	"write_code",
	PRACTICE_PROBLEM_TOOL,
	"part",
	PRACTICE_CONCLUDE_TOOL,
	"post_problems",
	VISUAL_TOOL,
	"demo",
	"plan_init",
	"plan_update",
	"propose_plan",
	TOPIC_DONE_TOOL,
	"probe_done",
	"work_plan",
	"write_vault_note",
	"send_to_user",
];

/// Godspeed tools that render as inline collapsible glass rows right where they ran.
const INLINE_GODSPEED_TOOLS: [&str; 30] = [
	"read_space",
	"update_space",
	"create_space",
	"list_spaces",
	"search_space_files",
	"read_passage",
	"list_lessons",
	"read_lesson",
	"search_graph",
	"search_vault",
	"read",
	"grep",
	"find",
	"ls",
	"pdf",
	"research",
	"add_space_file",
	"set_space_file_kind",
	"set_space_note",
	"add_space_deadline",
	"update_space_deadline",
	"remove_space_deadline",
	"link_space_folder",
	"unlink_space_folder",
	"import_notes",
	"remember",
	"forget",
	"save_rule",
	"open_page",
	"show_page",
];

/// Internal agent bookkeeping own-tools that stay hidden.
const HIDDEN_OWN_TOOLS: [&str; 9] = [
	"TodoWrite",
	"TaskCreate",
	"TaskGet",
	"TaskUpdate",
	"TaskList",
	"ToolSearch",
	"ListMcpResourcesTool",
	"ReadMcpResourceTool",
	"ReadMcpResourceDirTool",
];

/// Canonical visibility decision for every godspeed lesson tool. None means an undecided tool.
pub fn classify_godspeed_tool(name: &str) -> Option<ToolVisibility> {
	if name == GRADE_ANSWER_TOOL || HIDDEN_GODSPEED_TOOLS.contains(&name) {
		Some(ToolVisibility::Hidden)
	} else if INLINE_GODSPEED_TOOLS.contains(&name) {
		Some(ToolVisibility::Inline)
	} else {
		None
	}
}

/// Whether a tool call (godspeed or agent-owned) should appear as an inline collapsible row.
/// Failed godspeed tools surface inline too (except failed `send_to_user` and failed questions).
pub fn show_tool_inline(name: &str, is_own: bool, is_error: bool) -> bool {
	if is_own {
		return !HIDDEN_OWN_TOOLS.contains(&name);
	}
	if classify_godspeed_tool(name) == Some(ToolVisibility::Inline) {
		return true;
	}
	is_error && name != "send_to_user" && !is_question_tool(name)
}

/// Formats present/past labels, icon category, and bounded unfolded input for one tool call.
pub fn format_tool_call(name: &str, args: &Json, is_own: bool, space_id: Option<&str>, names: &dyn StepNames) -> ToolRowCopy {
	if is_own {
		return format_own_tool(name, args);
	}
	let mut resolved = args.clone();
	if SPACE_DEFAULT_TOOLS.contains(&name)
		&& let (Some(sid), Some(obj)) = (space_id.filter(|id| !id.is_empty()), resolved.as_obj_mut())
		&& obj.get("space_id").is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| text::trim(s).is_empty()))
	{
		obj.insert("space_id", sid);
	}
	let (running, settled, category) = godspeed_labels(name, &resolved, names);
	let input_preview = godspeed_input_preview(name, &resolved, names);
	ToolRowCopy {
		running: one_line(&running, LABEL_MAX),
		settled: one_line(&settled, LABEL_MAX),
		category,
		input_preview,
		input_is_code: false,
		copy_text: None,
	}
}

fn godspeed_labels(tool: &str, args: &Json, names: &dyn StepNames) -> (String, String, ToolCategory) {
	let field = |k: &str| args[k].as_str().map(text::trim).filter(|s| !s.is_empty());
	let space = || field("space_id").and_then(|id| names.space(id));
	let some_space = || space().unwrap_or_else(|| "a space".to_owned());
	let notes = || if names.obsidian() { "Obsidian" } else { "your notes folder" };
	let path_name = field("path").map(base_name);
	match tool {
		"read_space" => (format!("Looking at {}", some_space()), format!("Checked {}", some_space()), ToolCategory::Space),
		"update_space" => update_space_labels(args, &some_space()),
		"create_space" => match field("name") {
			Some(n) => (format!("Creating {n}"), format!("Created {n}"), ToolCategory::Space),
			None => ("Creating a space".to_owned(), "Created a space".to_owned(), ToolCategory::Space),
		},
		"list_spaces" => ("Looking at your spaces".to_owned(), "Checked your spaces".to_owned(), ToolCategory::Space),
		"search_space_files" => match field("query") {
			Some(q) => (format!("Searching {} for {}", some_space(), quoted(q)), format!("Searched {} for {}", some_space(), quoted(q)), ToolCategory::Search),
			None => (format!("Searching {}", some_space()), format!("Searched {}", some_space()), ToolCategory::Search),
		},
		"read_passage" => read_passage_labels(args, names),
		"list_lessons" => match space() {
			Some(s) => (format!("Looking at lessons in {s}"), format!("Checked lessons in {s}"), ToolCategory::Space),
			None => ("Looking at your lessons".to_owned(), "Checked your lessons".to_owned(), ToolCategory::Space),
		},
		"read_lesson" => match field("lesson_id").and_then(|id| names.lesson(id)) {
			Some(t) => (format!("Reading {}", quoted(text::trim(&t))), format!("Read {}", quoted(text::trim(&t))), ToolCategory::File),
			None => ("Reading a lesson".to_owned(), "Read a lesson".to_owned(), ToolCategory::File),
		},
		"search_graph" => match field("query") {
			Some(q) => (format!("Searching your graph for {}", quoted(q)), format!("Searched your graph for {}", quoted(q)), ToolCategory::Search),
			None => ("Looking at your graph".to_owned(), "Checked your graph".to_owned(), ToolCategory::Search),
		},
		"search_vault" => match (field("query"), field("path").map(note_name).filter(|n| !n.is_empty())) {
			(Some(q), _) => (format!("Searching {} for {}", notes(), quoted(q)), format!("Searched {} for {}", notes(), quoted(q)), ToolCategory::Search),
			(None, Some(n)) => (format!("Reading {} in {}", quoted(&n), notes()), format!("Read {} in {}", quoted(&n), notes()), ToolCategory::Note),
			(None, None) => (format!("Searching {}", notes()), format!("Searched {}", notes()), ToolCategory::Search),
		},
		"read" => read_file_labels(path_name, step_file("read", args)),
		"grep" => match (path_name, field("pattern")) {
			(Some(f), Some(p)) => (format!("Searching {f} for {}", quoted(p)), format!("Searched {f} for {}", quoted(p)), ToolCategory::Search),
			(None, Some(p)) => (format!("Searching files for {}", quoted(p)), format!("Searched files for {}", quoted(p)), ToolCategory::Search),
			_ => ("Searching files".to_owned(), "Searched files".to_owned(), ToolCategory::Search),
		},
		"find" => ("Looking for files".to_owned(), "Looked for files".to_owned(), ToolCategory::Search),
		"ls" => match path_name {
			Some(dir) => (format!("Looking in {dir}"), format!("Checked {dir}"), ToolCategory::File),
			None => ("Looking in your home folder".to_owned(), "Checked your home folder".to_owned(), ToolCategory::File),
		},
		"pdf" => match path_name {
			Some(f) => (format!("Reading {f}"), format!("Read {f}"), ToolCategory::File),
			None => ("Reading a PDF".to_owned(), "Read a PDF".to_owned(), ToolCategory::File),
		},
		"research" => ("Checking the web".to_owned(), "Checked the web".to_owned(), ToolCategory::Web),
		"add_space_file" => match path_name {
			Some(f) => (format!("Adding {f} to {}", some_space()), format!("Added {f} to {}", some_space()), ToolCategory::File),
			None => (format!("Adding a file to {}", some_space()), format!("Added a file to {}", some_space()), ToolCategory::File),
		},
		"set_space_file_kind" => ("Updating file kind".to_owned(), "Updated file kind".to_owned(), ToolCategory::File),
		"set_space_note" => (format!("Updating note for {}", some_space()), format!("Updated note for {}", some_space()), ToolCategory::Note),
		"add_space_deadline" => match field("name") {
			Some(n) => (format!("Adding deadline {}", quoted(n)), format!("Added deadline {}", quoted(n)), ToolCategory::Space),
			None => ("Adding a deadline".to_owned(), "Added a deadline".to_owned(), ToolCategory::Space),
		},
		"update_space_deadline" => ("Updating deadline".to_owned(), "Updated deadline".to_owned(), ToolCategory::Space),
		"remove_space_deadline" => ("Removing deadline".to_owned(), "Removed deadline".to_owned(), ToolCategory::Space),
		"link_space_folder" => (format!("Linking folder to {}", some_space()), format!("Linked folder to {}", some_space()), ToolCategory::Space),
		"unlink_space_folder" => (format!("Unlinking folder from {}", some_space()), format!("Unlinked folder from {}", some_space()), ToolCategory::Space),
		"import_notes" => ("Importing notes".to_owned(), "Imported notes".to_owned(), ToolCategory::Note),
		"remember" => ("Remembering a note".to_owned(), "Remembered a note".to_owned(), ToolCategory::Note),
		"forget" => ("Forgetting a note".to_owned(), "Forgot a note".to_owned(), ToolCategory::Note),
		"save_rule" => ("Saving a teaching rule".to_owned(), "Saved a teaching rule".to_owned(), ToolCategory::Note),
		"open_page" => ("Opening page".to_owned(), "Opened page".to_owned(), ToolCategory::Space),
		"show_page" => ("Opening page".to_owned(), "Opened page".to_owned(), ToolCategory::File),
		other => (format!("Running {other}"), format!("Ran {other}"), ToolCategory::Other),
	}
}

fn update_space_labels(args: &Json, space: &str) -> (String, String, ToolCategory) {
	let has_map = args.get("path").is_some_and(|v| !v.is_null()) || args.get("topics").is_some_and(|v| !v.is_null());
	if has_map {
		return ("Updating space map".to_owned(), "Updated space map".to_owned(), ToolCategory::Space);
	}
	if let Some(new_name) = args["name"].as_str().map(text::trim).filter(|s| !s.is_empty()) {
		return (format!("Renaming space to {new_name}"), format!("Renamed space to {new_name}"), ToolCategory::Space);
	}
	(format!("Updating {space}"), format!("Updated {space}"), ToolCategory::Space)
}

fn read_file_labels(path: Option<&str>, file: Option<StepFile>) -> (String, String, ToolCategory) {
	let (r, s) = match (path, file) {
		(Some(f), Some(StepFile::Path { from: Some(from), to: Some(to), .. })) => (format!("Reading {f}, lines {from} to {to}"), format!("Read {f}, lines {from} to {to}")),
		(Some(f), Some(StepFile::Path { from: Some(from), .. })) => (format!("Reading {f}, from line {from}"), format!("Read {f}, from line {from}")),
		(Some(f), _) => (format!("Reading {f}"), format!("Read {f}")),
		(None, _) => ("Reading a file".to_owned(), "Read a file".to_owned()),
	};
	(r, s, ToolCategory::File)
}

fn read_passage_labels(args: &Json, names: &dyn StepNames) -> (String, String, ToolCategory) {
	let space_id = args["space_id"].str_or_empty();
	let passage = args["passage_id"].as_str().filter(|p| !p.is_empty());
	let range = args["range"].as_str().filter(|r| !r.is_empty());
	let file_id = match passage {
		Some(id) => id.split_once(':').map_or(id, |(file, _)| file),
		None => args["file_id"].str_or_empty(),
	};
	let name = (!file_id.is_empty()).then(|| names.file(space_id, file_id)).flatten();
	let page = if passage.is_none() {
		range.and_then(|r| text::trim(r).strip_prefix("p.").map(text::trim)).filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
	} else {
		None
	};
	let (r, s) = match (name, page) {
		(Some(f), Some(p)) => (format!("Reading {f}, page {p}"), format!("Read {f}, page {p}")),
		(Some(f), None) => (format!("Reading {f}"), format!("Read {f}")),
		(None, _) => ("Reading a file".to_owned(), "Read a file".to_owned()),
	};
	(r, s, ToolCategory::File)
}

fn format_own_tool(name: &str, input: &Json) -> ToolRowCopy {
	let tool = match name {
		"commandExecution" => "Bash",
		"fileChange" => "apply_patch",
		"webSearch" => "WebSearch",
		"collabAgentToolCall" => "Agent",
		other => other,
	};
	let field = |k: &str| input[k].as_str().map(text::trim).filter(|s| !s.is_empty());
	if tool == "mcpToolCall" {
		let (r, s) = match (field("server"), field("tool")) {
			(Some(srv), Some(t)) => (format!("Using {srv} ({t})"), format!("Used {srv} ({t})")),
			(Some(srv), None) => (format!("Using {srv}"), format!("Used {srv}")),
			(None, Some(t)) => (format!("Using {t}"), format!("Used {t}")),
			(None, None) => ("Using a tool".to_owned(), "Used a tool".to_owned()),
		};
		return ToolRowCopy { running: one_line(&r, LABEL_MAX), settled: one_line(&s, LABEL_MAX), category: ToolCategory::Other, input_preview: compact_json_preview(&input["arguments"]), input_is_code: false, copy_text: None };
	}
	if let Some((server, mcp_tool)) = external_mcp_parts(tool) {
		let (r, s) = if mcp_tool.is_empty() { (format!("Using {server}"), format!("Used {server}")) } else { (format!("Using {server} ({mcp_tool})"), format!("Used {server} ({mcp_tool})")) };
		return ToolRowCopy { running: one_line(&r, LABEL_MAX), settled: one_line(&s, LABEL_MAX), category: ToolCategory::Other, input_preview: compact_json_preview(input), input_is_code: false, copy_text: None };
	}
	let subject = own_tool_subject(tool, input).map(|(_, words)| words);
	let mut input_is_code = false;
	let mut copy_text = None;
	let (running, settled, category, input_preview) = match tool {
		"Bash" => {
			let cmd = field("command").map(str::to_owned);
			input_is_code = cmd.is_some();
			copy_text = cmd.clone();
			let preview = cmd.map(|c| cap_preview(&c).0);
			("Running command".to_owned(), "Ran command".to_owned(), ToolCategory::Command, preview)
		}
		"WebSearch" => {
			let q = subject.or_else(|| field("query").map(str::to_owned));
			let (r, s) = match &q {
				Some(q) => (format!("Searching the web for {}", quoted(q)), format!("Searched the web for {}", quoted(q))),
				None => ("Searching the web".to_owned(), "Searched the web".to_owned()),
			};
			(r, s, ToolCategory::Web, q)
		}
		"WebFetch" => {
			let (r, s) = match &subject {
				Some(host) => (format!("Reading {host}"), format!("Read {host}")),
				None => ("Reading a web page".to_owned(), "Read a web page".to_owned()),
			};
			(r, s, ToolCategory::Web, field("url").map(str::to_owned))
		}
		"Read" => {
			let path = field("file_path").or_else(|| field("path"));
			let (r, s) = match path.map(base_name) {
				Some(f) => (format!("Reading {f}"), format!("Read {f}")),
				None => ("Reading a file".to_owned(), "Read a file".to_owned()),
			};
			(r, s, ToolCategory::File, path.map(str::to_owned))
		}
		"Grep" => {
			let (r, s) = match &subject {
				Some(pat) => (format!("Searching files for {}", quoted(pat)), format!("Searched files for {}", quoted(pat))),
				None => ("Searching files".to_owned(), "Searched files".to_owned()),
			};
			(r, s, ToolCategory::Search, field("pattern").map(str::to_owned))
		}
		"Glob" => ("Looking for files".to_owned(), "Looked for files".to_owned(), ToolCategory::Search, field("pattern").map(str::to_owned)),
		"Skill" => {
			let (r, s) = match field("skill") {
				Some(sk) => (format!("Using skill {}", quoted(sk)), format!("Used skill {}", quoted(sk))),
				None => ("Using a skill".to_owned(), "Used a skill".to_owned()),
			};
			(r, s, ToolCategory::Agent, field("args").map(str::to_owned))
		}
		"Agent" | "Task" => {
			let (r, s) = match field("description") {
				Some(d) => (format!("Running helper {}", quoted(d)), format!("Ran helper {}", quoted(d))),
				None => ("Running a helper".to_owned(), "Ran a helper".to_owned()),
			};
			(r, s, ToolCategory::Agent, field("prompt").map(|p| cap_preview(p).0))
		}
		"imageView" => {
			let path = field("path");
			let (r, s) = match path.map(base_name) {
				Some(f) => (format!("Looking at {f}"), format!("Looked at {f}")),
				None => ("Looking at an image".to_owned(), "Looked at an image".to_owned()),
			};
			(r, s, ToolCategory::File, path.map(str::to_owned))
		}
		t if CHANGE_TOOLS.contains(&t) || t == "apply_patch" => {
			let file = field("file_path").or_else(|| field("path")).map(base_name);
			let (r, s) = match file {
				Some(f) => (format!("Editing {f}"), format!("Edited {f}")),
				None => ("Changing files".to_owned(), "Changed files".to_owned()),
			};
			let preview = field("file_path").or_else(|| field("path")).map(str::to_owned).or_else(|| codex_changes_preview(&input["changes"]));
			(r, s, ToolCategory::Edit, preview)
		}
		other => (format!("Using {other}"), format!("Used {other}"), ToolCategory::Other, compact_json_preview(input)),
	};
	ToolRowCopy { running: one_line(&running, LABEL_MAX), settled: one_line(&settled, LABEL_MAX), category, input_preview, input_is_code, copy_text }
}

/// One-line summary for a collapsed `Block::ToolGroup` header.
/// Each entry is `(running_label, settled_label, is_running, category)`.
pub fn format_group_summary(items: &[(&str, &str, bool, ToolCategory)], paused_for_approval: bool) -> String {
	if let Some((running, _, _, category)) = items.iter().rev().find(|(_, _, is_running, _)| *is_running) {
		if paused_for_approval {
			return match category {
				ToolCategory::Command => "Waiting to run command".to_owned(),
				_ => "Waiting for approval".to_owned(),
			};
		}
		return (*running).to_owned();
	}
	match items {
		[] => "Checked tools".to_owned(),
		[(_, settled, _, _)] => (*settled).to_owned(),
		[(_, first, _, _), (_, second, _, _)] => {
			let joined = format!("{first}, {}", lower_first(second));
			if text::len16(&joined) <= LABEL_MAX {
				joined
			} else {
				format!("{first} and 1 more step")
			}
		}
		[(_, first, _, _), rest @ ..] => format!("{first} and {} more steps", rest.len()),
	}
}

fn lower_first(s: &str) -> String {
	let mut chars = s.chars();
	match chars.next() {
		Some(c) if c.is_ascii_uppercase() => format!("{}{}", c.to_ascii_lowercase(), chars.as_str()),
		_ => s.to_owned(),
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::super::tool_preview::PREVIEW_MAX_LINES;
	use super::*;

	struct SampleNames;

	impl StepNames for SampleNames {
		fn space(&self, id: &str) -> Option<String> {
			(id == "spc_1").then(|| "New space".to_owned())
		}
		fn file(&self, space_id: &str, file_id: &str) -> Option<String> {
			(space_id == "spc_1" && file_id == "f_1").then(|| "Notes.pdf".to_owned())
		}
		fn lesson(&self, id: &str) -> Option<String> {
			(id == "c_1").then(|| "Limits".to_owned())
		}
		fn obsidian(&self) -> bool {
			true
		}
	}

	#[test]
	fn classifies_hidden_inline_and_failed_tools() {
		for hidden in ["quiz", "problem", "visual", "plan_init", "plan_update", "propose_plan", "demo", "conclude", "topic_done", "write_vault_note", "send_to_user"] {
			assert_eq!(classify_godspeed_tool(hidden), Some(ToolVisibility::Hidden), "{hidden}");
			assert!(!show_tool_inline(hidden, false, false), "{hidden} hidden when ok");
		}
		assert!(show_tool_inline("plan_init", false, true), "failed godspeed tool surfaces inline");
		assert!(!show_tool_inline("send_to_user", false, true), "failed send_to_user stays hidden");
		assert!(!show_tool_inline("quiz", false, true), "failed question stays hidden");
		for inline in ["read_space", "update_space", "create_space", "add_space_file", "add_space_deadline", "read", "grep", "pdf", "research"] {
			assert_eq!(classify_godspeed_tool(inline), Some(ToolVisibility::Inline), "{inline}");
			assert!(show_tool_inline(inline, false, false));
		}
		assert!(show_tool_inline("Bash", true, false));
		assert!(!show_tool_inline("TodoWrite", true, false));
	}

	#[test]
	fn formats_live_and_settled_labels_with_space_names() {
		let read = format_tool_call("read_space", &json!({}), false, Some("spc_1"), &SampleNames);
		assert_eq!((read.running.as_str(), read.settled.as_str()), ("Looking at New space", "Checked New space"));
		let map = format_tool_call("update_space", &json!({ "path": { "topics": [{ "title": "Linear" }, { "title": "Trees" }] } }), false, Some("spc_1"), &SampleNames);
		assert_eq!((map.running.as_str(), map.settled.as_str()), ("Updating space map", "Updated space map"));
		assert!(map.input_preview.as_deref().is_some_and(|p| p.contains("Topics (2)")));
		let bash = format_tool_call("Bash", &json!({ "command": "cargo test" }), true, None, &SampleNames);
		assert_eq!((bash.running.as_str(), bash.settled.as_str(), bash.input_is_code), ("Running command", "Ran command", true));
		assert_eq!(bash.copy_text.as_deref(), Some("cargo test"));
	}

	#[test]
	fn formats_group_summaries_and_approval_pause() {
		let two = [
			("Looking at New space", "Checked New space", false, ToolCategory::Space),
			("Updating space map", "Updated space map", false, ToolCategory::Space),
		];
		assert_eq!(format_group_summary(&two, false), "Checked New space, updated space map");
		let three = [
			("Looking at New space", "Checked New space", false, ToolCategory::Space),
			("Updating space map", "Updated space map", false, ToolCategory::Space),
			("Running command", "Ran command", false, ToolCategory::Command),
		];
		assert_eq!(format_group_summary(&three, false), "Checked New space and 2 more steps");
		let running = [("Running command", "Ran command", true, ToolCategory::Command)];
		assert_eq!(format_group_summary(&running, false), "Running command");
		assert_eq!(format_group_summary(&running, true), "Waiting to run command");
	}

	#[test]
	fn caps_large_outputs_without_splitting_utf8() {
		let big = (0..50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
		let (preview, trimmed) = format_tool_output("Bash", &Json::Str(big), false);
		assert!(trimmed);
		assert_eq!(preview.unwrap().lines().count(), PREVIEW_MAX_LINES);
	}
}
