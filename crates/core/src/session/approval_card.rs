//! What a lesson's desk says about a permission question the agent waits on: one sentence in the
//! teacher's name, and what it is about (the command, the file, the site, the search, the tool or
//! the question) as its own object, which the window draws beside the sentence. Pure.

use gs_base::text;
use gs_json::{Json, json};

use super::teacher_steps::{external_mcp_parts, normalize_own_tool};
use crate::contracts::space::base_name;
use crate::spaces::work_weight::WeightTier;

/// Claude Code's tools that change files.
pub const CHANGE_TOOLS: [&str; 4] = ["Edit", "MultiEdit", "Write", "NotebookEdit"];

/// The kinds of desk approval cards, in order (mirrored as `APPROVAL_KINDS` in TypeScript).
const APPROVAL_KINDS: [&str; 2] = ["permission", "plan"];

/// What a card's subject is, by name, in `Subject` order (the window's `APPROVAL_SUBJECTS`).
const APPROVAL_SUBJECTS: [&str; 6] = ["command", "file", "site", "search", "tool", "words"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Subject {
	/// A command to run, in the agent's own type.
	Command,
	/// A file's name.
	File,
	/// A site's name.
	Site,
	/// The words of a web search.
	Search,
	/// One of the agent's own tools, by its name.
	Tool,
	/// What the agent asks, in its own words; or a search's plain words.
	Words,
}

/// What one of Claude Code's own tools works on, in the words the learner knows it by: a file's
/// name (for a read or a change), a site's name, the web search's words, or a search's words when
/// they are plain. No folder, page address, query or command shows. None when the call names none.
pub(super) fn own_tool_subject(name: &str, input: &Json) -> Option<(Subject, String)> {
	let tool = normalize_own_tool(name);
	let field = |key: &str| input[key].as_str().map(text::trim).filter(|v| !v.is_empty());
	match tool {
		"Read" | "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => field("file_path")
			.or_else(|| field("notebook_path"))
			.or_else(|| field("Path"))
			.or_else(|| field("TargetFile"))
			.or_else(|| field("AbsolutePath"))
			.map(|path| (Subject::File, base_name(path).to_owned())),
		"WebFetch" => url::Url::parse(field("url").or_else(|| field("Url"))?).ok()?.host_str().map(|site| (Subject::Site, site.to_owned())),
		"WebSearch" => field("query").or_else(|| field("Query")).map(|query| (Subject::Search, query.to_owned())),
		"Grep" => {
			let pattern = field("pattern").or_else(|| field("Query"))?;
			pattern.chars().all(|c| c.is_alphanumeric() || c == ' ').then(|| (Subject::Words, pattern.to_owned()))
		}
		_ => None,
	}
}

/// The card's sentence, and its subject when it has one.
fn card(text: String, subject: Option<(Subject, &str)>) -> Json {
	let subject = subject.map(|(kind, words)| json!({ "kind": APPROVAL_SUBJECTS[kind as usize], "text": words }));
	json!({ "kind": APPROVAL_KINDS[0], "text": text, "subject": subject })
}

/// Normalized checkable plan steps shared by `plan_card` and `propose_plan` so the browser and
/// tool result always compare the exact same step ids.
pub fn normalized_plan_items(args: &Json) -> Vec<(String, String, Option<String>)> {
	args["items"]
		.items()
		.iter()
		.enumerate()
		.filter_map(|(i, item)| {
			let label = item["label"].as_str().map(str::trim).filter(|v| !v.is_empty())?.to_owned();
			let id = item["id"].as_str().map(str::trim).filter(|v| !v.is_empty()).map_or_else(|| format!("step_{}", i + 1), str::to_owned);
			let detail = item["detail"].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
			Some((id, label, detail))
		})
		.collect()
}

/// Formats an interactive workspace plan proposal card for the Ask page's desk.
fn plan_card(ask: &Json, teacher: &str) -> Json {
	let field = |key: &str| ask[key].as_str().map(str::trim).filter(|v| !v.is_empty());
	let title = field("title").map_or_else(|| format!("{teacher} proposed a plan."), str::to_owned);
	let summary = field("summary").unwrap_or("").to_owned();
	let tier = field("weight").and_then(WeightTier::parse).unwrap_or(WeightTier::Medium).as_str();
	let scope = field("scope").unwrap_or("").to_owned();
	let items: Vec<Json> = normalized_plan_items(ask).into_iter().map(|(id, label, detail)| json!({ "id": id, "label": label, "detail": detail })).collect();
	json!({
		"kind": APPROVAL_KINDS[1],
		"text": title,
		"title": title,
		"summary": summary,
		"weight": { "tier": tier, "label": scope },
		"items": items,
	})
}

/// One of the agent's own tools, by what it does to the learner's computer.
fn tool_card(teacher: &str, name: &str, input: &Json) -> Json {
	let tool = normalize_own_tool(name);
	let field = |key: &str| input[key].as_str().map(str::trim).filter(|v| !v.is_empty());
	let subject = own_tool_subject(tool, input);
	let with_subject = |named: String, unnamed: String| match &subject {
		Some((kind, words)) => card(named, Some((*kind, words))),
		None => card(unnamed, None),
	};
	match tool {
		"Bash" => card(format!("{teacher} wants to run this command."), field("command").or_else(|| field("CommandLine")).map(|c| (Subject::Command, c))),
		_ if CHANGE_TOOLS.contains(&tool) => with_subject(format!("{teacher} wants to change this file."), format!("{teacher} wants to change a file.")),
		"Read" => with_subject(format!("{teacher} wants to read this file."), format!("{teacher} wants to read a file.")),
		"WebFetch" => with_subject(format!("{teacher} wants to open a page on this site."), format!("{teacher} wants to open a web page.")),
		"WebSearch" => with_subject(format!("{teacher} wants to search the web for this."), format!("{teacher} wants to search the web.")),
		"Skill" => match field("skill") {
			Some(skill) => card(format!("{teacher} wants to use this skill."), Some((Subject::Tool, skill))),
			None => card(format!("{teacher} wants to use a skill."), None),
		},
		_ => {
			if let Some((server, mcp_tool)) = external_mcp_parts(name) {
				let label = if mcp_tool.is_empty() { server.to_owned() } else { format!("{server} / {mcp_tool}") };
				card(format!("{teacher} wants to use this tool."), Some((Subject::Tool, label.as_str())))
			} else {
				card(format!("{teacher} wants to use this tool."), Some((Subject::Tool, name)))
			}
		}
	}
}

/// The card for `ask`, a permission question as the lesson's turn passes it on (`{kind, ...}`):
/// `{text, subject}`, where `subject` is `{kind, text}` or null.
pub fn approval_card(ask: &Json, teacher: &str) -> Json {
	let field = |key: &str| ask[key].as_str().map(str::trim).filter(|v| !v.is_empty());
	match ask["kind"].as_str() {
		Some("plan") => plan_card(ask, teacher),
		Some("tool") => tool_card(teacher, ask["name"].str_or_empty(), &ask["input"]),
		Some("command") => card(format!("{teacher} wants to run this command."), field("command").map(|c| (Subject::Command, c))),
		Some("fileChange") => card(format!("{teacher} wants to change files."), None),
		Some("permissions") => card(format!("{teacher} wants more access to your computer."), None),
		Some("question") => {
			let asked: Vec<&str> = ask["questions"].items().iter().filter_map(|q| q["question"].as_str().map(str::trim).filter(|q| !q.is_empty())).collect();
			let words = asked.join("\n");
			card(format!("{teacher} has a question."), (!words.is_empty()).then_some((Subject::Words, words.as_str())))
		}
		Some("elicitation") => card(format!("{teacher} asks for your answer."), field("message").map(|m| (Subject::Words, m))),
		_ => card(format!("{teacher} wants your permission."), None),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn said(ask: Json) -> (String, Json) {
		let card = approval_card(&ask, "Claude");
		(card["text"].str_or_empty().to_owned(), card["subject"].clone())
	}

	fn subject(kind: &str, text: &str) -> Json {
		json!({ "kind": kind, "text": text })
	}

	#[test]
	fn a_command_is_its_own_object_under_the_sentence() {
		assert_eq!(said(json!({ "kind": "tool", "name": "Bash", "input": { "command": " ls -la " } })), ("Claude wants to run this command.".to_owned(), subject("command", "ls -la")));
		assert_eq!(said(json!({ "kind": "command", "command": "npm test", "cwd": "/w", "reason": null })), ("Claude wants to run this command.".to_owned(), subject("command", "npm test")));
		assert_eq!(said(json!({ "kind": "tool", "name": "Bash", "input": {} })).1, Json::Null);
	}

	#[test]
	fn a_tool_names_its_file_site_or_search_as_the_subject() {
		assert_eq!(said(json!({ "kind": "tool", "name": "Edit", "input": { "file_path": "/Users/a/notes/week 3.md" } })), ("Claude wants to change this file.".to_owned(), subject("file", "week 3.md")));
		assert_eq!(said(json!({ "kind": "tool", "name": "Write", "input": {} })), ("Claude wants to change a file.".to_owned(), Json::Null));
		assert_eq!(said(json!({ "kind": "tool", "name": "Read", "input": { "file_path": "C:\\work\\hw.pdf" } })), ("Claude wants to read this file.".to_owned(), subject("file", "hw.pdf")));
		assert_eq!(said(json!({ "kind": "tool", "name": "WebFetch", "input": { "url": "https://docs.python.org/3/x.html" } })), ("Claude wants to open a page on this site.".to_owned(), subject("site", "docs.python.org")));
		assert_eq!(said(json!({ "kind": "tool", "name": "WebFetch", "input": { "url": "nope" } })), ("Claude wants to open a web page.".to_owned(), Json::Null));
		assert_eq!(said(json!({ "kind": "tool", "name": "WebSearch", "input": { "query": "limits" } })), ("Claude wants to search the web for this.".to_owned(), subject("search", "limits")));
		assert_eq!(said(json!({ "kind": "tool", "name": "Glob", "input": {} })), ("Claude wants to use this tool.".to_owned(), subject("tool", "Glob")));
		assert_eq!(said(json!({ "kind": "tool", "name": "Skill", "input": { "skill": "pdf" } })), ("Claude wants to use this skill.".to_owned(), subject("tool", "pdf")));
		assert_eq!(said(json!({ "kind": "tool", "name": "mcp__github__search_code", "input": {} })), ("Claude wants to use this tool.".to_owned(), subject("tool", "github / search_code")));
		assert_eq!(said(json!({ "kind": "tool", "name": "run_command", "input": { "CommandLine": "cargo check" } })), ("Claude wants to run this command.".to_owned(), subject("command", "cargo check")));
		assert_eq!(said(json!({ "kind": "tool", "name": "write_file", "input": { "Path": "/Users/a/notes/hw.md" } })), ("Claude wants to change this file.".to_owned(), subject("file", "hw.md")));
		assert_eq!(said(json!({ "kind": "tool", "name": "replace_file_content", "input": { "TargetFile": "/Users/a/notes/hw.md" } })), ("Claude wants to change this file.".to_owned(), subject("file", "hw.md")));
		assert_eq!(said(json!({ "kind": "tool", "name": "read_file", "input": { "Path": "/Users/a/notes/hw.pdf" } })), ("Claude wants to read this file.".to_owned(), subject("file", "hw.pdf")));
		assert_eq!(said(json!({ "kind": "tool", "name": "search_web", "input": { "Query": "limits" } })), ("Claude wants to search the web for this.".to_owned(), subject("search", "limits")));
		assert_eq!(said(json!({ "kind": "tool", "name": "read_url_content", "input": { "Url": "https://docs.python.org/3/" } })), ("Claude wants to open a page on this site.".to_owned(), subject("site", "docs.python.org")));
		assert_eq!(said(json!({ "kind": "tool", "name": "mcp_github_search_code", "input": {} })), ("Claude wants to use this tool.".to_owned(), subject("tool", "github / search_code")));
	}

	#[test]
	fn codex_s_other_asks_are_plain_words() {
		assert_eq!(said(json!({ "kind": "fileChange", "reason": null })), ("Claude wants to change files.".to_owned(), Json::Null));
		assert_eq!(said(json!({ "kind": "permissions", "reason": null, "permissions": {} })), ("Claude wants more access to your computer.".to_owned(), Json::Null));
		assert_eq!(said(json!({ "kind": "question", "questions": [{ "id": "q", "question": "Which file?" }, { "id": "r" }, { "question": "Why?" }] })), ("Claude has a question.".to_owned(), subject("words", "Which file?\nWhy?")));
		assert_eq!(said(json!({ "kind": "question", "questions": [] })).1, Json::Null);
		assert_eq!(said(json!({ "kind": "elicitation", "server": "github", "message": "Pick a repo." })), ("Claude asks for your answer.".to_owned(), subject("words", "Pick a repo.")));
		assert_eq!(said(json!({ "kind": "launch" })), ("Claude wants your permission.".to_owned(), Json::Null));
	}

	#[test]
	fn no_sentence_has_a_long_dash() {
		for kind in ["fileChange", "permissions", "question", "elicitation", "launch"] {
			assert!(!said(json!({ "kind": kind })).0.contains('—'), "{kind}");
		}
	}

	#[test]
	fn a_plan_card_keeps_its_title_weight_and_items() {
		let card = approval_card(
			&json!({
				"kind": "plan",
				"title": "Update CSE 21",
				"summary": "Check the syllabus and add new homework deadlines.",
				"weight": "medium",
				"scope": "2 files, ~8k tokens",
				"items": [
					{ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" },
					{ "id": "syl", "label": "Link Syllabus.pdf" }
				]
			}),
			"Claude",
		);
		assert_eq!(card["kind"], json!("plan"));
		assert_eq!(card["title"], json!("Update CSE 21"));
		assert_eq!(card["text"], json!("Update CSE 21"));
		assert_eq!(card["weight"], json!({ "tier": "medium", "label": "2 files, ~8k tokens" }));
		assert_eq!(card["items"].items().len(), 2);
		assert_eq!(card["items"][0], json!({ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" }));
	}
}
