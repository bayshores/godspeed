//! The universal argument heal: every tool of a registry heals
//! what is mechanically recognizable (a JSON-encoded stand-in for the schema's shape) after its
//! own preparation, so no tool can ship unwrapped and validation rejects the rest.

use gs_core::messages::citations::write_out_shown_marks;
use gs_core::messages::pending::is_question_tool;
use gs_engine::turn::tool::Tool as _;

use super::fn_tool::FnTool;

/// Heals every tool of a registry. Idempotent, so a tool's own heal under this one is harmless.
pub(crate) fn heal_tool_record(tools: Vec<FnTool>) -> Vec<FnTool> {
	tools.into_iter().map(FnTool::healed).map(|tool| if shows_its_words(tool.name()) { tool.then_prepared(write_out_shown_marks) } else { tool }).collect()
}

/// Whether the learner reads a call's own words, on a card that draws no source marks.
fn shows_its_words(name: &str) -> bool {
	is_question_tool(name) || matches!(name, "problem" | "conclude" | "post_problems")
}
