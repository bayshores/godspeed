use std::collections::HashMap;

use gs_json::Json;

use super::role::is_ok_tool_result;
use crate::contracts::chat::GRADE_ANSWER_TOOL;

const QUESTION_TOOLS: [&str; 6] = ["quiz", "probe", "ask_user_question", "explain", "recall", "write_code"];

pub fn is_question_tool(name: &str) -> bool {
	QUESTION_TOOLS.contains(&name)
}

/// The tools godspeed grades itself, whose options it shuffles.
pub fn is_graded_tool(name: &str) -> bool {
	name == "quiz" || name == "probe"
}

/// Free-recall and code tools graded by the teacher via `grade_answer`.
pub fn is_open_graded_tool(name: &str) -> bool {
	matches!(name, "explain" | "recall" | "write_code")
}

/// The details of the teacher's grade of each written answer, by the call that asked for it.
pub fn answer_grades(messages: &[Json]) -> HashMap<&str, &Json> {
	let graded = messages.iter().filter(|m| is_ok_tool_result(m) && m["toolName"].as_str() == Some(GRADE_ANSWER_TOOL));
	graded.filter_map(|m| Some((m["details"]["targetCallId"].as_str()?, &m["details"]))).collect()
}

/// The question kind a tool asks: "quiz", "explain", "code" or "ask".
pub fn tool_question_kind(tool: &str) -> &'static str {
	match tool {
		"quiz" | "probe" => "quiz",
		"explain" | "recall" => "explain",
		"write_code" => "code",
		_ => "ask",
	}
}
