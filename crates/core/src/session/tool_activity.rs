//! Single classifier and copy formatter for inline collapsible tool rows in chat.
//! Used identically by the live turn stream (`ui_stream`) and persisted record projection
//! (`records::lesson_items`) so live rows settle into saved rows with zero label jump.
//! Present-tense read and own-tool copy comes directly from `lesson_steps` / `teacher_steps`
//! so desk, Follow, and inline tool rows share one source of truth.

use gs_base::text::{self, one_line};
use gs_json::Json;

use super::approval_card::{CHANGE_TOOLS, own_tool_subject};
use super::jobs::{JobKind, is_subagent_failure};
use super::lesson_steps::{LessonCall, lesson_call, with_default_space};
use super::question_core::QUIZ_TOOL;
use super::teacher_steps::{
	INTERNAL_OWN_TOOLS, RoundCall, StepNames, mcp_tool_target, normalize_own_tool, own_tool_input_step, present_to_past, quoted, round_call, step_verb,
};
use super::tool_preview::{brief_preview, cap_preview, codex_changes_preview, compact_json_preview, format_tool_output, godspeed_input_preview};
use super::tool_switches::VISUAL_TOOL;
use crate::contracts::chat::{GRADE_ANSWER_TOOL, TOPIC_DONE_TOOL};
use crate::contracts::space::base_name;
use crate::messages::native_messages::{HOMEWORK_PART_TOOL, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use crate::messages::pending::is_question_tool;
use crate::messages::role::is_custom;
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

/// The output a tool still running gets when its turn is stopped.
pub const TOOL_STOPPED: &str = "Stopped";

/// What the agent hears when the learner refuses its call, or the question is dropped. The call's
/// output starts with it, and the learner's note follows.
pub const TOOL_REFUSED: &str = "The learner did not allow this.";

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
	HOMEWORK_PART_TOOL,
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
		return !INTERNAL_OWN_TOOLS.contains(&name);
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
	let resolved = with_default_space(name, args, space_id);
	let (running, settled, category) = match lesson_call(name, &resolved, space_id, names) {
		Some(LessonCall::Step(step)) => {
			let settled = present_to_past(&step.text);
			(step.text, settled, godspeed_category(name, &resolved))
		}
		_ => godspeed_mutation_labels(name, &resolved, names),
	};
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

fn godspeed_category(tool: &str, args: &Json) -> ToolCategory {
	match tool {
		"read_space" | "list_spaces" | "list_lessons" => ToolCategory::Space,
		"search_space_files" | "search_graph" | "grep" | "find" => ToolCategory::Search,
		"search_vault" => {
			let has_query = args["query"].as_str().is_some_and(|s| !text::trim(s).is_empty());
			let has_path = args["path"].as_str().is_some_and(|s| !text::trim(s).is_empty());
			if !has_query && has_path { ToolCategory::Note } else { ToolCategory::Search }
		}
		"read_passage" | "read_lesson" | "read" | "ls" | "pdf" => ToolCategory::File,
		"research" => ToolCategory::Web,
		"remember" | "forget" | "save_rule" | "write_vault_note" => ToolCategory::Note,
		_ => ToolCategory::Other,
	}
}

/// Present/past labels for godspeed mutation tools that `round_call` classifies as `Logged`
/// rather than returning a step sentence.
fn godspeed_mutation_labels(tool: &str, args: &Json, names: &dyn StepNames) -> (String, String, ToolCategory) {
	let field = |k: &str| args[k].as_str().map(text::trim).filter(|s| !s.is_empty());
	let some_space = || field("space_id").and_then(|id| names.space(id)).unwrap_or_else(|| "a space".to_owned());
	let path_name = field("path").map(base_name);
	match tool {
		"update_space" => update_space_labels(args, &some_space()),
		"create_space" => match field("name") {
			Some(n) => (format!("Creating {n}"), format!("Created {n}"), ToolCategory::Space),
			None => ("Creating a space".to_owned(), "Created a space".to_owned(), ToolCategory::Space),
		},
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
		"open_page" => ("Opening page".to_owned(), "Opened page".to_owned(), ToolCategory::Space),
		"show_page" => ("Opening page".to_owned(), "Opened page".to_owned(), ToolCategory::File),
		other => {
			let running = match round_call(other, args, names) {
				Some(RoundCall::Step(step)) => step.text,
				_ => hidden_tool_label(other).map_or_else(|| format!("Running {other}"), str::to_owned),
			};
			let settled = present_to_past(&running);
			(running, settled, godspeed_category(other, args))
		}
	}
}

/// What a hidden tool was doing. Its row shows only when it failed, so `failed_label` reads this.
fn hidden_tool_label(tool: &str) -> Option<&'static str> {
	Some(match tool {
		PRACTICE_PROBLEM_TOOL => "Opening a problem",
		HOMEWORK_PART_TOOL => "Opening a part of the problem",
		PRACTICE_CONCLUDE_TOOL => "Closing the problem",
		"post_problems" => "Adding the problems",
		VISUAL_TOOL => "Drawing a picture",
		"plan_init" | "propose_plan" => "Making a plan",
		"plan_update" => "Updating the plan",
		TOPIC_DONE_TOOL => "Finishing the topic",
		"probe_done" => "Finishing the first questions",
		"work_plan" => "Listing the steps",
		GRADE_ANSWER_TOOL => "Grading your answer",
		_ => return None,
	})
}

/// How a tool row reads once its call is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRowEnd {
	pub output_preview: Option<String>,
	pub output_trimmed: bool,
	pub is_error: bool,
}

/// How the row of the call `name` ended, from what the call returned. A background job's call
/// returns at once with a note for the teacher, which the row never shows: `job_end`, the message
/// that later brings the job's result or says it was stopped, holds the row's text.
pub fn tool_row_end(name: &str, is_own: bool, output: &Json, is_error: bool, job_end: Option<&Json>) -> ToolRowEnd {
	// A call that failed started no job, and the agent's own tool of the same name is no godspeed job.
	if is_own || is_error || JobKind::of(name).is_none() {
		let (output_preview, output_trimmed) = format_tool_output(output, is_own && normalize_own_tool(name) == "Bash");
		return ToolRowEnd { output_preview, output_trimmed, is_error };
	}
	let Some(message) = job_end else { return ToolRowEnd { output_preview: None, output_trimmed: false, is_error: false } };
	if is_custom(message, "subagent-abort") {
		return ToolRowEnd { output_preview: Some(TOOL_STOPPED.to_owned()), output_trimmed: false, is_error: true };
	}
	let result = &message["details"]["result"];
	let (output_preview, output_trimmed) = brief_preview(result);
	ToolRowEnd { output_preview, output_trimmed, is_error: is_subagent_failure(name, result) }
}

/// The settled label of a call that failed or was stopped, from the words it showed while it ran.
/// `output` is the call's preview.
pub fn failed_label(running: &str, category: ToolCategory, output: Option<&str>) -> String {
	if output == Some(TOOL_STOPPED) {
		return one_line(&format!("Stopped {}", lower_first(running)), LABEL_MAX);
	}
	if category == ToolCategory::Command {
		// A refused command never ran, so it did not fail.
		if output.is_some_and(|output| output.starts_with(TOOL_REFUSED)) {
			return "You didn't allow this command".to_owned();
		}
		return "The command failed".to_owned();
	}
	match step_verb(running) {
		Some((base, _, rest)) => one_line(&format!("Couldn't {base} {rest}"), LABEL_MAX),
		None => "This step failed".to_owned(),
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

fn format_own_tool(name: &str, input: &Json) -> ToolRowCopy {
	let tool = normalize_own_tool(name);
	let field = |k: &str| input[k].as_str().map(text::trim).filter(|s| !s.is_empty());
	let running = own_tool_input_step(name, input).map(|step| step.text).unwrap_or_else(|| format!("Using {tool}"));
	let settled = present_to_past(&running);

	if mcp_tool_target(tool, input).is_some() {
		let preview_src = if tool == "mcpToolCall" { &input["arguments"] } else { input };
		return ToolRowCopy {
			running: one_line(&running, LABEL_MAX),
			settled: one_line(&settled, LABEL_MAX),
			category: ToolCategory::Other,
			input_preview: compact_json_preview(preview_src),
			input_is_code: false,
			copy_text: None,
		};
	}

	let subject = own_tool_subject(tool, input).map(|(_, words)| words);
	let mut input_is_code = false;
	let mut copy_text = None;
	let (category, input_preview) = match tool {
		"Bash" => {
			let cmd = field("command").or_else(|| field("CommandLine")).map(str::to_owned);
			input_is_code = cmd.is_some();
			copy_text = cmd.clone();
			(ToolCategory::Command, cmd.map(|c| cap_preview(&c).0))
		}
		"WebSearch" => (ToolCategory::Web, subject.or_else(|| field("query").or_else(|| field("Query")).map(str::to_owned))),
		"WebFetch" => (ToolCategory::Web, field("url").or_else(|| field("Url")).map(str::to_owned)),
		"Read" => (
			ToolCategory::File,
			field("file_path")
				.or_else(|| field("path"))
				.or_else(|| field("Path"))
				.or_else(|| field("TargetFile"))
				.or_else(|| field("AbsolutePath"))
				.map(str::to_owned),
		),
		"Grep" | "Glob" => (ToolCategory::Search, field("pattern").or_else(|| field("Query")).or_else(|| field("Pattern")).map(str::to_owned)),
		"Skill" => (ToolCategory::Agent, field("args").map(str::to_owned)),
		"Agent" | "Task" => (ToolCategory::Agent, field("prompt").map(|p| cap_preview(p).0)),
		"imageView" => (ToolCategory::File, field("path").map(str::to_owned)),
		t if CHANGE_TOOLS.contains(&t) || t == "apply_patch" => {
			let preview = field("file_path")
				.or_else(|| field("path"))
				.or_else(|| field("Path"))
				.or_else(|| field("TargetFile"))
				.or_else(|| field("AbsolutePath"))
				.map(str::to_owned)
				.or_else(|| codex_changes_preview(&input["changes"]));
			(ToolCategory::Edit, preview)
		}
		_ => (ToolCategory::Other, compact_json_preview(input)),
	};
	ToolRowCopy {
		running: one_line(&running, LABEL_MAX),
		settled: one_line(&settled, LABEL_MAX),
		category,
		input_preview,
		input_is_code,
		copy_text,
	}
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

	use super::super::jobs::{build_abort_steer, build_subagent_steer};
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
		let lesson = format_tool_call("read_lesson", &json!({ "lesson_id": "c_1" }), false, Some("spc_1"), &SampleNames);
		assert_eq!((lesson.running.as_str(), lesson.settled.as_str()), ("Reading the lesson “Limits”", "Read the lesson “Limits”"));
		let map = format_tool_call("update_space", &json!({ "path": { "topics": [{ "title": "Linear" }, { "title": "Trees" }] } }), false, Some("spc_1"), &SampleNames);
		assert_eq!((map.running.as_str(), map.settled.as_str()), ("Updating space map", "Updated space map"));
		assert!(map.input_preview.as_deref().is_some_and(|p| p.contains("Topics (2)")));
		let bash = format_tool_call("Bash", &json!({ "command": "cargo test" }), true, None, &SampleNames);
		assert_eq!((bash.running.as_str(), bash.settled.as_str(), bash.input_is_code), ("Running a command", "Ran a command", true));
		assert_eq!(bash.copy_text.as_deref(), Some("cargo test"));
		let edit = format_tool_call("Edit", &json!({ "file_path": "src/main.rs" }), true, None, &SampleNames);
		assert_eq!((edit.running.as_str(), edit.settled.as_str(), edit.input_preview.as_deref()), ("Changing files", "Changed files", Some("src/main.rs")));
		let agy_cmd = format_tool_call("run_command", &json!({ "CommandLine": "cargo test" }), true, None, &SampleNames);
		assert_eq!((agy_cmd.running.as_str(), agy_cmd.settled.as_str(), agy_cmd.input_is_code), ("Running a command", "Ran a command", true));
		assert_eq!(agy_cmd.copy_text.as_deref(), Some("cargo test"));
		let agy_edit = format_tool_call("edit_file", &json!({ "Path": "src/lib.rs" }), true, None, &SampleNames);
		assert_eq!((agy_edit.running.as_str(), agy_edit.settled.as_str(), agy_edit.input_preview.as_deref()), ("Changing files", "Changed files", Some("src/lib.rs")));
		assert!(!show_tool_inline("command_status", true, false));
	}

	#[test]
	fn a_failed_call_says_so_in_plain_words() {
		let failed = |tool: &str, args: Json, is_own: bool, output: &str| {
			let copy = format_tool_call(tool, &args, is_own, Some("spc_1"), &SampleNames);
			failed_label(&copy.running, copy.category, Some(output))
		};
		for tool in HIDDEN_GODSPEED_TOOLS.into_iter().chain(INLINE_GODSPEED_TOOLS).chain([GRADE_ANSWER_TOOL]) {
			if !show_tool_inline(tool, false, true) {
				continue;
			}
			let label = failed(tool, json!({}), false, "bad input");
			assert!(label.starts_with("Couldn't ") && !label.starts_with("Couldn't run ") && !label.contains('_'), "{tool}: {label}");
		}
		assert_eq!(failed("add_space_deadline", json!({ "name": "Midterm" }), false, "bad date"), "Couldn't add deadline “Midterm”");
		assert_eq!(failed("write_vault_note", json!({ "title": "Limits" }), false, "no folder"), "Couldn't save “Limits” to Obsidian");
		assert_eq!(failed("Edit", json!({ "file_path": "a.rs" }), true, "no match"), "Couldn't change files");
		assert_eq!(failed("Bash", json!({ "command": "cargo test" }), true, "exit code 101"), "The command failed");
		assert_eq!(failed("Edit", json!({ "file_path": "a.rs" }), true, TOOL_STOPPED), "Stopped changing files");
		assert_eq!(failed("Bash", json!({ "command": "cargo test" }), true, TOOL_STOPPED), "Stopped running a command");
		assert_eq!(failed("Bash", json!({ "command": "cargo test" }), true, TOOL_REFUSED), "You didn't allow this command");
		let with_note = format!("{TOOL_REFUSED} They wrote: read the file instead");
		assert_eq!(failed("commandExecution", json!({ "command": "ls" }), true, &with_note), "You didn't allow this command");
		let long = failed("add_space_deadline", json!({ "name": "word ".repeat(40) }), false, "bad date");
		assert!(text::len16(&long) <= LABEL_MAX, "{long}");
	}

	#[test]
	fn a_finished_call_never_reads_as_still_running() {
		for tool in HIDDEN_GODSPEED_TOOLS.into_iter().chain(INLINE_GODSPEED_TOOLS).chain([GRADE_ANSWER_TOOL]) {
			let copy = format_tool_call(tool, &json!({}), false, Some("spc_1"), &SampleNames);
			assert_ne!(copy.settled, copy.running, "{tool}");
		}
		let plan = format_tool_call("plan_init", &json!({}), false, None, &SampleNames);
		assert_eq!((plan.running.as_str(), plan.settled.as_str()), ("Making a plan", "Made a plan"));
	}

	#[test]
	fn a_saved_rule_settles_in_plain_words() {
		let rule = format_tool_call("save_rule", &json!({}), false, None, &SampleNames);
		assert_eq!((rule.running.as_str(), rule.settled.as_str(), rule.category), ("Saving a teaching rule", "Saved a teaching rule", ToolCategory::Note));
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
			("Running a command", "Ran a command", false, ToolCategory::Command),
		];
		assert_eq!(format_group_summary(&three, false), "Checked New space and 2 more steps");
		let running = [("Running a command", "Ran a command", true, ToolCategory::Command)];
		assert_eq!(format_group_summary(&running, false), "Running a command");
		assert_eq!(format_group_summary(&running, true), "Waiting to run command");
	}

	#[test]
	fn caps_large_outputs_without_splitting_utf8() {
		let big = (0..50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
		let (preview, trimmed) = format_tool_output(&Json::Str(big), false);
		assert!(trimmed);
		assert_eq!(preview.unwrap().lines().count(), PREVIEW_MAX_LINES);
	}

	#[test]
	fn a_commands_output_loses_its_color_codes_and_other_tools_keep_their_text() {
		let shown = |name: &str, is_own: bool, output: &str| tool_row_end(name, is_own, &Json::from(output), false, None).output_preview.unwrap();
		let printed = "\u{1b}[31mFAILED\u{1b}[0m test_a\n10%\r20%\r30%";
		for command in ["Bash", "commandExecution", "run_command"] {
			assert_eq!(shown(command, true, printed), "FAILED test_a\n30%", "{command}");
		}
		assert_eq!(shown("Read", true, printed), printed, "a file keeps its text");
		assert_eq!(shown("read", false, printed), printed, "godspeed's own tools print to no terminal");
	}

	const DISPATCHED: &str = "Dispatched (job job_1). This call is fire-and-forget: continue your turn.";

	#[test]
	fn a_job_row_never_shows_the_note_for_the_teacher() {
		let note = Json::from(DISPATCHED);
		for tool in ["research", "pdf"] {
			let end = tool_row_end(tool, false, &note, false, None);
			assert_eq!((end.output_preview, end.is_error), (None, false), "{tool}");
		}
		let refused = tool_row_end("research", false, &Json::from("no question"), true, None);
		assert_eq!((refused.output_preview.as_deref(), refused.is_error), (Some("no question"), true), "a call that started no job says why");
		let own = tool_row_end("research", true, &Json::from("Found it"), false, None);
		assert_eq!(own.output_preview.as_deref(), Some("Found it"), "the agent's own tool of the same name keeps its output");
	}

	#[test]
	fn a_job_row_shows_how_the_job_ended() {
		let note = Json::from(DISPATCHED);
		let job = |kind: &str| json!({ "id": "job_1", "kind": kind, "toolCallId": "c1" });
		let ended = |kind: &str, message: Json| {
			let end = tool_row_end(kind, false, &note, false, Some(&message));
			(end.output_preview.unwrap_or_default(), end.output_trimmed, end.is_error)
		};
		let sources = json!([{ "title": "A", "url": "https://a.example/x" }, { "title": "b.example", "url": "https://b.example/y" }]);
		let found = json!({ "brief": "Limits are [defined here](https://a.example/x).", "sources": sources });
		let shown = "Limits are [defined here](https://a.example/x).\n\nSources:\nhttps://b.example/y";
		assert_eq!(ended("research", build_subagent_steer(&job("research"), &found)), (shown.to_owned(), false, false));
		let read = json!({ "brief": "It converges [[f_1a2b3c4d5e6f/p. 2/lines.pdf]].", "pagesRead": [2] });
		assert_eq!(ended("pdf", build_subagent_steer(&job("pdf"), &read)), ("It converges  (lines.pdf, p. 2).".to_owned(), false, false));
		let failed = json!({ "brief": "Research failed: no network", "sources": [] });
		assert_eq!(ended("research", build_subagent_steer(&job("research"), &failed)), ("Research failed: no network".to_owned(), false, true));
		assert_eq!(ended("pdf", build_abort_steer(&job("pdf"))), (TOOL_STOPPED.to_owned(), false, true));
	}

	#[test]
	fn a_long_brief_is_cut_and_keeps_its_sources() {
		let result = json!({ "brief": "word ".repeat(10_000), "sources": [{ "title": "a.example", "url": "https://a.example/x" }] });
		let (preview, trimmed) = brief_preview(&result);
		assert!(trimmed);
		assert!(preview.unwrap().ends_with("\n\nSources:\nhttps://a.example/x"));
	}
}
