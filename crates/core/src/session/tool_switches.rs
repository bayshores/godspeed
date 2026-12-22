//! The teacher's tool switches. The learner has one, web search; a chat in a folder also runs
//! with the tools only the window can show switched off. Names are the model-facing tool names.

use gs_json::Json;

use super::jobs::JobKind;

/// The figure tool. Its result carries the render for the teacher to look at once.
pub const VISUAL_TOOL: &str = "visual";

/// The keys Settings keeps in agent.tools: the research switch and the quizzing switch
/// (`explain: true` arms free-recall quizzing and drops the multiple-choice quiz).
pub const WRITABLE_TOOL_KEYS: [&str; 2] = [JobKind::Research.name(), "explain"];

/// An explicit `false` for this tool in the resolved settings; a missing key means enabled.
pub fn switched_off(enabled: Option<&Json>, name: &str) -> bool {
	enabled.is_some_and(|e| e[name] == Json::Bool(false))
}

/// Drops every tool the resolved settings mark as disabled, keeping the order of the rest.
pub fn filter_enabled_tools<T>(tools: Vec<(String, T)>, enabled: Option<&Json>) -> Vec<(String, T)> {
	tools.into_iter().filter(|(name, _)| !switched_off(enabled, name)).collect()
}

/// Whether the teacher may search the web. The Web search switch is kept under the research tool's
/// name, and it covers the agent's own web search too.
pub fn web_search_on(enabled: Option<&Json>) -> bool {
	!switched_off(enabled, JobKind::Research.name())
}

/// One system-prompt line while the learner has web search switched off, so the doctrine's
/// mentions of it don't send the model planning around a tool it no longer has. Empty otherwise.
pub fn switched_off_tools_note(enabled: Option<&Json>) -> &'static str {
	if web_search_on(enabled) {
		""
	} else {
		"Web search is off: the learner switched it off in Settings. Don't search the web, plan around it or offer it. The `research` tool is gone too. You can still open a link they give you."
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn only_an_explicit_false_removes_a_tool() {
		let enabled = json!({ "demo": false, "pdf": true, "research": null });
		let kept = filter_enabled_tools(vec![("demo".to_owned(), 1), ("pdf".to_owned(), 2), ("research".to_owned(), 3)], Some(&enabled));
		assert_eq!(kept, [("pdf".to_owned(), 2), ("research".to_owned(), 3)]);
		assert_eq!(filter_enabled_tools(vec![("demo".to_owned(), 1)], None).len(), 1);
		assert!(switched_off(Some(&json!({ "pdf": false })), "pdf") && !switched_off(Some(&enabled), "pdf") && !switched_off(None, "pdf"));
	}

	#[test]
	fn the_note_is_there_only_while_web_search_is_off() {
		assert_eq!(switched_off_tools_note(None), "");
		assert_eq!(switched_off_tools_note(Some(&json!({ "research": true }))), "");
		assert!(switched_off_tools_note(Some(&json!({ "research": false }))).starts_with("Web search is off"));
	}
}
