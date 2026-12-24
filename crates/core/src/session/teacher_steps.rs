//! What the teacher's tool calls show while it works, for Follow's slip. A godspeed read or note
//! is a step in plain words. A godspeed change is none: every change already writes the activity
//! log, which the window shows beside the steps. The agent's own
//! tools (web search, file reads, commands) are steps too. Pure: the names a step uses come from
//! the caller. A lesson's desk keeps steps the same way (`lesson_steps`).

use std::collections::VecDeque;

use gs_base::text::{self, one_line};
use gs_json::{Json, Obj};

use super::approval_card::{CHANGE_TOOLS, own_tool_subject};
use crate::contracts::space::base_name;
use crate::records::agent_actions::LABEL_MAX;

/// What one tool call is for the teacher's round of work.
#[derive(Debug, PartialEq)]
pub enum RoundCall {
	/// A change, which the activity log names: no step, but the teacher is at work.
	Logged,
	/// A read or a note.
	Step(TeacherStep),
}

/// One step: its words, and what a click on it opens (for a file read, that passage).
#[derive(Clone, Debug, PartialEq)]
pub struct TeacherStep {
	pub text: String,
	pub link: Option<Json>,
}

/// The names a step's words use, looked up only when a step needs one.
pub trait StepNames {
	fn space(&self, id: &str) -> Option<String>;
	fn file(&self, space_id: &str, file_id: &str) -> Option<String>;
	fn lesson(&self, id: &str) -> Option<String>;
	/// The notes folder is one Obsidian knows, so the window calls it "Obsidian".
	fn obsidian(&self) -> bool;
}

/// What a call of `tool` with these arguments is. None for a tool not decided here; every
/// listed tool is (a test in the server holds them together).
pub fn round_call(tool: &str, args: &Json, names: &dyn StepNames) -> Option<RoundCall> {
	let subject = |key: &str| args[key].as_str().map(text::trim).filter(|s| !s.is_empty()).map(quoted);
	let space = || args["space_id"].as_str().and_then(|id| names.space(id));
	let some_space = || space().unwrap_or_else(|| "a space".to_owned());
	let notes = || if names.obsidian() { "Obsidian" } else { "your notes folder" };
	let words = match tool {
		"import_notes" | "create_space" | "update_space" | "add_space_file" | "set_space_file_kind" | "set_space_note" | "add_space_deadline" | "update_space_deadline" | "remove_space_deadline" | "link_space_folder" | "unlink_space_folder" | "open_page" | "propose_plan" => {
			return Some(RoundCall::Logged);
		}
		"read_passage" => return Some(RoundCall::Step(read_passage(args, names))),
		"list_spaces" => "Looking at your spaces".to_owned(),
		"read_space" => format!("Looking at {}", some_space()),
		"search_space_files" => match subject("query") {
			Some(query) => format!("Searching {} for {query}", some_space()),
			None => format!("Searching {}", some_space()),
		},
		"list_lessons" => match space() {
			Some(name) => format!("Looking at lessons in {name}"),
			None => "Looking at your lessons".to_owned(),
		},
		"read_lesson" => match args["lesson_id"].as_str().and_then(|id| names.lesson(id)) {
			Some(title) => format!("Reading the lesson {}", quoted(text::trim(&title))),
			None => "Reading a lesson".to_owned(),
		},
		"search_graph" => match subject("query") {
			Some(query) => format!("Searching your graph for {query}"),
			None => "Looking at your graph".to_owned(),
		},
		"search_vault" => match (subject("query"), args["path"].as_str().map(note_name).filter(|n| !n.is_empty())) {
			(Some(query), _) => format!("Searching {} for {query}", notes()),
			(None, Some(note)) => format!("Reading {} in {}", quoted(&note), notes()),
			(None, None) => format!("Searching {}", notes()),
		},
		"write_vault_note" => match subject("title") {
			Some(title) => format!("Saving {title} to {}", notes()),
			None => format!("Saving a note to {}", notes()),
		},
		"remember" => "Remembering a note".to_owned(),
		"forget" => "Forgetting a note".to_owned(),
		"save_rule" => "Saving a teaching rule".to_owned(),
		_ => return None,
	};
	Some(RoundCall::Step(TeacherStep { text: one_line(&words, LABEL_MAX), link: None }))
}

/// Parses an external MCP tool name (`mcp__<server>__<tool>` in Claude Code, or
/// `mcp_<server>_<tool>` in Antigravity) into `(server, tool)`.
/// Returns None for godspeed's own server or non-MCP tools.
pub(crate) fn external_mcp_parts(name: &str) -> Option<(&str, &str)> {
	if let Some(rest) = name.strip_prefix("mcp__") {
		let (server, tool) = rest.split_once("__")?;
		if server.is_empty() || server == "godspeed" {
			return None;
		}
		return Some((server, tool));
	}
	if let Some(rest) = name.strip_prefix("mcp_") {
		let (server, tool) = rest.split_once('_')?;
		if server.is_empty() || server == "godspeed" {
			return None;
		}
		return Some((server, tool));
	}
	None
}

/// Normalizes Codex and Antigravity own-tool names to the shared Claude Code tool names.
pub fn normalize_own_tool(name: &str) -> &str {
	match name {
		"commandExecution" | "run_command" => "Bash",
		"fileChange" => "apply_patch",
		"webSearch" | "search_web" => "WebSearch",
		"read_url_content" => "WebFetch",
		"read_file" | "view_file" | "view_file_outline" | "view_code_item" => "Read",
		"write_file" | "write_to_file" => "Write",
		"edit_file" | "replace_file_content" | "multi_replace_file_content" => "Edit",
		"grep_search" | "search_files" => "Grep",
		"find_by_name" | "list_dir" => "Glob",
		"collabAgentToolCall" | "subAgentActivity" | "invoke_subagent" => "Agent",
		other => other,
	}
}

/// Target label for an external MCP tool call (`mcpToolCall` or `mcp__<server>__<tool>`).
pub(crate) fn mcp_tool_target(tool: &str, input: &Json) -> Option<String> {
	let field = |key: &str| input[key].as_str().map(text::trim).filter(|s| !s.is_empty());
	if tool == "mcpToolCall" {
		return Some(match (field("server"), field("tool")) {
			(Some(server), Some(t)) => format!("{server} ({t})"),
			(Some(server), None) => server.to_owned(),
			(None, Some(t)) => t.to_owned(),
			(None, None) => "a tool".to_owned(),
		});
	}
	let (server, mcp_tool) = external_mcp_parts(tool)?;
	Some(if mcp_tool.is_empty() { server.to_owned() } else { format!("{server} ({mcp_tool})") })
}

/// One of the agent's own tools as its session names it: Claude Code's tool and input, or Codex's
/// item type and item (its commands and patches come as Bash and apply_patch). Covers web search,
/// file reads, commands, file edits, installed skills, user MCP servers, image views, and helper
/// subagents across runtimes. Only the subject shows. None for a tool with no words here.
pub fn own_tool_input_step(name: &str, input: &Json) -> Option<TeacherStep> {
	let tool = normalize_own_tool(name);
	let field = |key: &str| input[key].as_str().map(text::trim).filter(|s| !s.is_empty());
	if let Some(target) = mcp_tool_target(tool, input) {
		return Some(TeacherStep { text: one_line(&format!("Using {target}"), LABEL_MAX), link: None });
	}
	let subject = own_tool_subject(tool, input).map(|(_, words)| words);
	let words = match (tool, subject) {
		("WebSearch", Some(query)) => format!("Searching the web for {}", quoted(&query)),
		("WebSearch", None) => "Searching the web".to_owned(),
		("WebFetch" | "Read", Some(name)) => format!("Reading {name}"),
		("WebFetch", None) => "Reading a web page".to_owned(),
		("Read", None) => "Reading a file".to_owned(),
		("Grep", Some(words)) => format!("Searching files for {}", quoted(&words)),
		("Grep", None) => "Searching files".to_owned(),
		("Glob", _) => "Looking for files".to_owned(),
		("Bash", _) => "Running a command".to_owned(),
		("Skill", _) => match field("skill") {
			Some(skill) => format!("Using skill {}", quoted(skill)),
			None => "Using a skill".to_owned(),
		},
		// Codex names a helper only by its path ("/root/read_slides").
		("Agent" | "Task", _) => match field("description").map(str::to_owned).or_else(|| field("agentPath").map(|path| base_name(path).replace('_', " "))) {
			Some(desc) => format!("Running helper {}", quoted(&desc)),
			None => "Running a helper".to_owned(),
		},
		("imageView", _) => match field("path").map(base_name).filter(|name| !name.is_empty()) {
			Some(name) => format!("Looking at {name}"),
			None => "Looking at an image".to_owned(),
		},
		(tool, _) if CHANGE_TOOLS.contains(&tool) || tool == "apply_patch" => "Changing files".to_owned(),
		_ => return None,
	};
	Some(TeacherStep { text: one_line(&words, LABEL_MAX), link: None })
}

/// Internal agent bookkeeping own-tools that neither change learner files nor render inline rows.
pub(crate) const INTERNAL_OWN_TOOLS: [&str; 15] = [
	"TodoWrite",
	"TaskCreate",
	"TaskGet",
	"TaskUpdate",
	"TaskList",
	"ToolSearch",
	"ListMcpResourcesTool",
	"ReadMcpResourceTool",
	"ReadMcpResourceDirTool",
	"command_status",
	"list_resources",
	"read_resource",
	"manage_task",
	"read_board",
	"schedule",
];

/// Read-only own-tools that never change files in the working folder.
const READ_ONLY_OWN_TOOLS: [&str; 7] = ["Read", "Grep", "Glob", "WebSearch", "WebFetch", "webSearch", "imageView"];

/// True unless `name`, one of the agent's own tools, is known to change no file: a command, a
/// file change, a helper, a skill and a tool of the learner's own may all change files.
pub fn own_tool_may_change_files(name: &str) -> bool {
	let normalized = normalize_own_tool(name);
	!READ_ONLY_OWN_TOOLS.contains(&normalized) && !INTERNAL_OWN_TOOLS.contains(&name) && !INTERNAL_OWN_TOOLS.contains(&normalized)
}

/// The verbs a step's words start with: as it runs, in a sentence, and once done.
const STEP_VERBS: [(&str, &str, &str); 26] = [
	("Adding", "add", "Added"),
	("Building", "build", "Built"),
	("Changing", "change", "Changed"),
	("Checking", "check", "Checked"),
	("Closing", "close", "Closed"),
	("Creating", "create", "Created"),
	("Drawing", "draw", "Drew"),
	("Finishing", "finish", "Finished"),
	("Forgetting", "forget", "Forgot"),
	("Grading", "grade", "Graded"),
	("Importing", "import", "Imported"),
	("Linking", "link", "Linked"),
	("Listing", "list", "Listed"),
	("Looking", "look", "Looked"),
	("Making", "make", "Made"),
	("Opening", "open", "Opened"),
	("Reading", "read", "Read"),
	("Remembering", "remember", "Remembered"),
	("Removing", "remove", "Removed"),
	("Renaming", "rename", "Renamed"),
	("Running", "run", "Ran"),
	("Saving", "save", "Saved"),
	("Searching", "search", "Searched"),
	("Unlinking", "unlink", "Unlinked"),
	("Updating", "update", "Updated"),
	("Using", "use", "Used"),
];

/// The verb a running step's words start with, in a sentence and once done, and the words after it.
pub(super) fn step_verb(running: &str) -> Option<(&'static str, &'static str, &str)> {
	let (verb, rest) = running.split_once(' ')?;
	STEP_VERBS.iter().find(|(doing, ..)| *doing == verb).map(|(_, base, done)| (*base, *done, rest))
}

/// Converts a present-tense step sentence from `lesson_call` / `own_tool_input_step` to past tense.
pub(crate) fn present_to_past(present: &str) -> String {
	// What the teacher looked at or in, it checked.
	if let Some(rest) = present.strip_prefix("Looking at ").or_else(|| present.strip_prefix("Looking in ")) {
		return format!("Checked {rest}");
	}
	step_verb(present).map_or_else(|| present.to_owned(), |(_, done, rest)| format!("{done} {rest}"))
}

/// A list of steps keeps this many; the oldest go first.
pub const STEPS_MAX: usize = 40;

/// Adds `step` after the others, dropping the oldest past `STEPS_MAX`.
pub fn keep_step<T>(steps: &mut VecDeque<T>, step: T) {
	steps.push_back(step);
	if steps.len() > STEPS_MAX {
		steps.pop_front();
	}
}

/// Words the learner or the agent wrote, in the quotes the window's lines use.
pub(crate) fn quoted(words: &str) -> String {
	format!("“{words}”")
}

/// A note's name from its path in the notes folder: the file's name without ".md".
fn note_name(path: &str) -> String {
	let file = base_name(path);
	text::trim(file.strip_suffix(".md").unwrap_or(file)).to_owned()
}

/// The page a place names ("p. 12"), when it names one.
fn page_of(range: &str) -> Option<&str> {
	let page = text::trim(text::trim(range).strip_prefix("p.")?);
	(!page.is_empty() && page.bytes().all(|b| b.is_ascii_digit())).then_some(page)
}

/// read_passage takes a passage id ("<file id>:<n>"), or a file id with a place. The page is named
/// only when the place says it; the file is never read to find it. A press on the step opens the file,
/// so the link carries the space, the file, its name and the passage or place.
fn read_passage(args: &Json, names: &dyn StepNames) -> TeacherStep {
	let space_id = args["space_id"].str_or_empty();
	let passage = args["passage_id"].as_str().filter(|p| !p.is_empty());
	let range = args["range"].as_str().filter(|r| !r.is_empty());
	let (file_id, at) = match passage {
		Some(id) => {
			let (file, n) = id.split_once(':').unwrap_or((id, ""));
			(file, n.parse::<u64>().ok().map(|n| ("passage", Json::from(n))))
		}
		None => (args["file_id"].str_or_empty(), range.map(|r| ("range", Json::from(r)))),
	};
	let name = (!file_id.is_empty()).then(|| names.file(space_id, file_id)).flatten();
	let page = if passage.is_none() { range.and_then(page_of) } else { None };
	let words = match (&name, page) {
		(Some(name), Some(page)) => format!("Reading {name}, page {page}"),
		(Some(name), None) => format!("Reading {name}"),
		(None, _) => "Reading a file".to_owned(),
	};
	let link = name.zip(at).map(|(name, (key, value))| {
		let mut link = Obj::new();
		link.insert("spaceId", space_id);
		link.insert("fileId", file_id);
		link.insert("name", name);
		link.insert(key, value);
		Json::Obj(link)
	});
	TeacherStep { text: one_line(&words, LABEL_MAX), link }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	struct Names {
		obsidian: bool,
	}

	impl StepNames for Names {
		fn space(&self, id: &str) -> Option<String> {
			(id == "spc_1").then(|| "CSE 21".to_owned())
		}
		fn file(&self, space_id: &str, file_id: &str) -> Option<String> {
			(space_id == "spc_1" && file_id == "f_0123456789ab").then(|| "HW7_F26.pdf".to_owned())
		}
		fn lesson(&self, id: &str) -> Option<String> {
			(id == "chat_1").then(|| "Limits".to_owned())
		}
		fn obsidian(&self) -> bool {
			self.obsidian
		}
	}

	const OBSIDIAN: Names = Names { obsidian: true };

	fn words(tool: &str, args: Json) -> String {
		match round_call(tool, &args, &OBSIDIAN) {
			Some(RoundCall::Step(step)) => step.text,
			other => panic!("{tool}: {other:?}"),
		}
	}

	#[test]
	fn the_changes_make_no_step() {
		for tool in ["import_notes", "create_space", "update_space", "add_space_file", "set_space_file_kind", "set_space_note", "add_space_deadline", "update_space_deadline", "remove_space_deadline", "link_space_folder", "unlink_space_folder", "open_page", "propose_plan"] {
			assert_eq!(round_call(tool, &json!({ "space_id": "spc_1" }), &OBSIDIAN), Some(RoundCall::Logged), "{tool}");
		}
		assert_eq!(round_call("a_new_tool", &json!({}), &OBSIDIAN), None, "a tool nobody decided");
	}

	#[test]
	fn reads_and_notes_say_what_they_look_at() {
		assert_eq!(words("list_spaces", json!({})), "Looking at your spaces");
		assert_eq!(words("read_space", json!({ "space_id": "spc_1" })), "Looking at CSE 21");
		assert_eq!(words("search_space_files", json!({ "space_id": "spc_1", "query": " due " })), "Searching CSE 21 for “due”");
		assert_eq!(words("list_lessons", json!({})), "Looking at your lessons");
		assert_eq!(words("list_lessons", json!({ "space_id": "none" })), "Looking at your lessons");
		assert_eq!(words("list_lessons", json!({ "space_id": "spc_1" })), "Looking at lessons in CSE 21");
		assert_eq!(words("read_lesson", json!({ "lesson_id": "chat_1", "page": 2 })), "Reading the lesson “Limits”");
		assert_eq!(words("search_graph", json!({ "query": "x" })), "Searching your graph for “x”");
		assert_eq!(words("search_graph", json!({ "space_id": "spc_1" })), "Looking at your graph");
		assert_eq!(words("search_vault", json!({ "query": "x" })), "Searching Obsidian for “x”");
		assert_eq!(words("search_vault", json!({ "path": "CSE 21/Limits.md" })), "Reading “Limits” in Obsidian");
		assert_eq!(words("write_vault_note", json!({ "space_id": "spc_1", "topic_id": "t", "title": "Title" })), "Saving “Title” to Obsidian");
		assert_eq!(words("write_vault_note", json!({ "space_id": "spc_1", "topic_id": "t", "covered_by": "Mine.md" })), "Saving a note to Obsidian");
		assert_eq!(words("remember", json!({ "text": "Likes Python" })), "Remembering a note");
		assert_eq!(words("forget", json!({ "note_id": "n" })), "Forgetting a note");
		assert_eq!(words("save_rule", json!({ "rule": "Use Python." })), "Saving a teaching rule");
	}

	#[test]
	fn a_notes_folder_obsidian_does_not_know_is_called_your_notes_folder() {
		let plain = Names { obsidian: false };
		let step = |tool: &str, args: Json| match round_call(tool, &args, &plain) {
			Some(RoundCall::Step(step)) => step.text,
			other => panic!("{other:?}"),
		};
		assert_eq!(step("search_vault", json!({ "query": "x" })), "Searching your notes folder for “x”");
		assert_eq!(step("write_vault_note", json!({ "title": "Title" })), "Saving “Title” to your notes folder");
	}

	#[test]
	fn a_name_that_is_not_found_reads_plainly() {
		assert_eq!(words("read_space", json!({ "space_id": "spc_gone" })), "Looking at a space");
		assert_eq!(words("search_space_files", json!({ "space_id": "spc_gone", "query": "due" })), "Searching a space for “due”");
		assert_eq!(words("list_lessons", json!({ "space_id": "spc_gone" })), "Looking at your lessons");
		assert_eq!(words("read_lesson", json!({ "lesson_id": "chat_gone" })), "Reading a lesson");
		assert_eq!(words("read_passage", json!({ "space_id": "spc_1", "passage_id": "f_gone:3" })), "Reading a file");
	}

	#[test]
	fn a_file_read_names_its_page_only_when_the_call_says_it_and_links_its_passage() {
		let read = |args: Json| match round_call("read_passage", &args, &OBSIDIAN) {
			Some(RoundCall::Step(step)) => step,
			other => panic!("{other:?}"),
		};
		let by_id = read(json!({ "space_id": "spc_1", "passage_id": "f_0123456789ab:3" }));
		assert_eq!(by_id.text, "Reading HW7_F26.pdf");
		assert_eq!(by_id.link, Some(json!({ "spaceId": "spc_1", "fileId": "f_0123456789ab", "name": "HW7_F26.pdf", "passage": 3 })));
		let by_page = read(json!({ "space_id": "spc_1", "file_id": "f_0123456789ab", "range": "p. 1" }));
		assert_eq!(by_page.text, "Reading HW7_F26.pdf, page 1");
		assert_eq!(by_page.link, Some(json!({ "spaceId": "spc_1", "fileId": "f_0123456789ab", "name": "HW7_F26.pdf", "range": "p. 1" })));
		let by_slide = read(json!({ "space_id": "spc_1", "file_id": "f_0123456789ab", "range": "slide 4" }));
		assert_eq!((by_slide.text.as_str(), by_slide.link.is_some()), ("Reading HW7_F26.pdf", true));
		let no_place = read(json!({ "space_id": "spc_1", "file_id": "f_0123456789ab" }));
		assert_eq!((no_place.text.as_str(), no_place.link), ("Reading HW7_F26.pdf", None), "the call itself is refused: nothing to open");
	}

	#[test]
	fn the_agent_s_own_tools_say_what_they_look_at_and_nothing_else() {
		let own = |tool: &str, input: Json| own_tool_input_step(tool, &input).map(|step| (step.text, step.link));
		let words = |tool: &str, input: Json| own(tool, input).map(|(text, _)| text);
		assert_eq!(words("WebSearch", json!({ "query": " cse 21 hw7 " })).as_deref(), Some("Searching the web for “cse 21 hw7”"));
		assert_eq!(words("WebFetch", json!({ "url": "https://cse29.site" })).as_deref(), Some("Reading cse29.site"));
		assert_eq!(words("Read", json!({ "file_path": "syllabus.pdf" })).as_deref(), Some("Reading syllabus.pdf"));
		assert_eq!(words("Grep", json!({ "pattern": "due" })).as_deref(), Some("Searching files for “due”"));
		assert_eq!(words("Grep", json!({})).as_deref(), Some("Searching files"));
		assert_eq!(words("Grep", json!({ "pattern": "  " })).as_deref(), Some("Searching files"));
		assert_eq!(words("WebSearch", json!({})).as_deref(), Some("Searching the web"));
		assert_eq!(words("WebFetch", json!({})).as_deref(), Some("Reading a web page"));
		assert_eq!(words("Read", json!({})).as_deref(), Some("Reading a file"));
		assert_eq!(words("Glob", json!({ "pattern": "x" })).as_deref(), Some("Looking for files"), "a glob's pattern is never shown");
		assert_eq!(words("Bash", json!({ "command": "rm -rf ~" })).as_deref(), Some("Running a command"), "a command is never shown");
		for tool in ["Edit", "MultiEdit", "Write", "NotebookEdit", "apply_patch"] {
			assert_eq!(words(tool, json!({ "file_path": "notes.md" })).as_deref(), Some("Changing files"), "{tool}");
		}
		for tool in ["WebSearch", "WebFetch", "Read", "Grep", "Glob", "Bash", "Edit", "MultiEdit", "Write", "NotebookEdit", "apply_patch"] {
			assert_eq!(own(tool, json!({ "query": "x" })).map(|(_, link)| link), Some(None), "{tool}: a step, with nothing to open");
		}
		for tool in ["TodoWrite", "mcp__godspeed__read_space", "read_space"] {
			assert_eq!(own_tool_input_step(tool, &json!({})), None, "{tool}");
		}
		for tool in ["Read", "Grep", "Glob", "WebSearch", "WebFetch", "webSearch", "imageView", "TodoWrite", "TaskUpdate", "ToolSearch", "ReadMcpResourceTool"] {
			assert!(!own_tool_may_change_files(tool), "{tool} changes no file");
		}
		for tool in ["Bash", "commandExecution", "Edit", "MultiEdit", "Write", "NotebookEdit", "fileChange", "apply_patch", "Agent", "Skill", "Monitor", "mcpToolCall", "mcp__notes__save", "a_tool_of_tomorrow"] {
			assert!(own_tool_may_change_files(tool), "{tool}");
		}
		assert_eq!(words("Skill", json!({ "skill": "pdf" })).as_deref(), Some("Using skill “pdf”"));
		assert_eq!(words("Skill", json!({})).as_deref(), Some("Using a skill"));
		assert_eq!(words("Agent", json!({ "description": "Read lecture slides" })).as_deref(), Some("Running helper “Read lecture slides”"));
		assert_eq!(words("Agent", json!({})).as_deref(), Some("Running a helper"));
		assert_eq!(words("collabAgentToolCall", json!({ "description": "Check homework" })).as_deref(), Some("Running helper “Check homework”"));
		assert_eq!(words("subAgentActivity", json!({ "kind": "started", "agentPath": "/root/read_slides" })).as_deref(), Some("Running helper “read slides”"));
		assert_eq!(words("mcp__github__search_code", json!({})).as_deref(), Some("Using github (search_code)"));
		assert_eq!(words("imageView", json!({ "path": "/a/diagram.png" })).as_deref(), Some("Looking at diagram.png"));
		let long = words("WebSearch", json!({ "query": "how to find the inverse of a matrix ".repeat(4) })).unwrap_or_default();
		assert_eq!(text::len16(&long), LABEL_MAX);
	}

	#[test]
	fn a_session_s_own_tool_shows_only_its_subject() {
		let words = |name: &str, input: Json| own_tool_input_step(name, &input).map(|step| step.text);
		assert_eq!(words("Read", json!({ "file_path": "/Users/a/godspeed/spaces/CSE 29/HW7.pdf" })).as_deref(), Some("Reading HW7.pdf"));
		assert_eq!(words("WebFetch", json!({ "url": "https://cse29.site/hw/7?x=1" })).as_deref(), Some("Reading cse29.site"));
		assert_eq!(words("WebSearch", json!({ "query": "  cse 21\nhw7 " })).as_deref(), Some("Searching the web for “cse 21 hw7”"));
		assert_eq!(words("Grep", json!({ "pattern": "due date" })).as_deref(), Some("Searching files for “due date”"));
		assert_eq!(words("Grep", json!({ "pattern": "due.*date" })).as_deref(), Some("Searching files"), "a pattern that is not plain words is not shown");
		assert_eq!(words("commandExecution", json!({ "command": "rm -rf ~" })).as_deref(), Some("Running a command"));
		assert_eq!(words("fileChange", json!({ "changes": [] })).as_deref(), Some("Changing files"));
		assert_eq!(words("webSearch", json!({ "query": "eigenvalues" })).as_deref(), Some("Searching the web for “eigenvalues”"));
		assert_eq!(words("mcpToolCall", json!({ "server": "github", "tool": "list_issues" })).as_deref(), Some("Using github (list_issues)"));
		assert_eq!(words("mcpToolCall", json!({})).as_deref(), Some("Using a tool"));
		// Antigravity built-in and external MCP tools (PascalCase args).
		assert_eq!(words("run_command", json!({ "CommandLine": "cargo test" })).as_deref(), Some("Running a command"));
		assert_eq!(words("read_file", json!({ "Path": "/Users/a/notes/HW7.pdf" })).as_deref(), Some("Reading HW7.pdf"));
		assert_eq!(words("view_file", json!({ "AbsolutePath": "/Users/a/notes/lec.md" })).as_deref(), Some("Reading lec.md"));
		assert_eq!(words("write_file", json!({ "Path": "out.txt" })).as_deref(), Some("Changing files"));
		assert_eq!(words("edit_file", json!({ "Path": "out.txt" })).as_deref(), Some("Changing files"));
		assert_eq!(words("replace_file_content", json!({ "TargetFile": "out.txt" })).as_deref(), Some("Changing files"));
		assert_eq!(words("search_web", json!({ "Query": "bayes rule" })).as_deref(), Some("Searching the web for “bayes rule”"));
		assert_eq!(words("read_url_content", json!({ "Url": "https://example.org/doc" })).as_deref(), Some("Reading example.org"));
		assert_eq!(words("grep_search", json!({ "Query": "eigenvalue" })).as_deref(), Some("Searching files for “eigenvalue”"));
		assert_eq!(words("find_by_name", json!({})).as_deref(), Some("Looking for files"));
		assert_eq!(words("invoke_subagent", json!({})).as_deref(), Some("Running a helper"));
		assert_eq!(words("mcp_github_search_code", json!({})).as_deref(), Some("Using github (search_code)"));
		assert_eq!(words("mcp_godspeed_read_space", json!({})), None);
		assert!(!own_tool_may_change_files("read_file") && !own_tool_may_change_files("search_web") && !own_tool_may_change_files("command_status"));
		assert!(own_tool_may_change_files("run_command") && own_tool_may_change_files("write_file") && own_tool_may_change_files("edit_file"));
	}

	#[test]
	fn long_words_are_cut_like_the_activity_log_s() {
		let query = "the eigenvalues of a matrix whose characteristic polynomial has a repeated root over the reals";
		let cut = words("search_space_files", json!({ "space_id": "spc_1", "query": format!("{query}\n\n") }));
		assert_eq!(text::len16(&cut), LABEL_MAX);
		assert!(cut.starts_with("Searching CSE 21 for “the eigenvalues") && cut.ends_with('…'), "{cut}");
	}
}
