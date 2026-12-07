//! The tools every lesson-like session may add beside its own: the space card and search, the
//! graph search, the learner's rules, the deadline changes, opening a page, writing a vault note and drawing a figure. Each is
//! present only when the composition root passes its reader.

use std::sync::Arc;

use gs_core::session::tool_switches::{VISUAL_TOOL, filter_enabled_tools, switched_off};
use gs_engine::turn::tool::Tool;
use gs_json::Json;

use crate::fs_tools::find::find_tool;
use crate::fs_tools::grep::grep_tool;
use crate::fs_tools::ls::ls_tool;
use crate::fs_tools::read::read_tool;

use super::space::{SpaceToolContext, space_tools};
use super::fn_tool::FnTool;
use super::graph::{SearchGraph, search_graph_tool};
use super::open_page::{OpenPage, open_page_tool};
use super::rules::{SaveRule, save_rule_tool};
use super::space_actions::{LessonDeadlines, lesson_deadline_tools};
use super::vault_note::{WriteVaultNote, write_vault_note_tool};
use super::visual::visual_tool;
use crate::subagents::headless::HeadlessApi;

#[derive(Clone, Default)]
pub struct LessonSide {
	/// The lesson's space, when it has one.
	pub space: Option<SpaceToolContext>,
	/// The lesson's own graph, when the settings open it to the agent.
	pub search_graph: Option<SearchGraph>,
	pub save_rule: Option<SaveRule>,
	/// The deadline changes a learner may ask for mid-lesson.
	pub deadlines: Option<LessonDeadlines>,
	/// "Open my cheat sheet", asked mid-lesson.
	pub open_page: Option<OpenPage>,
	/// "Note this", and the notes a lesson writes; only in a lesson started with a vault picked.
	pub write_vault_note: Option<WriteVaultNote>,
	/// What draws the teacher's figures, in a lesson that teaches.
	pub visual: Option<Arc<dyn HeadlessApi>>,
}

impl LessonSide {
	/// What draws a problem's figure, while the teacher may draw (the visual tool is on).
	pub(crate) fn figures(&self, enabled: Option<&Json>) -> Option<Arc<dyn HeadlessApi>> {
		self.visual.clone().filter(|_| !switched_off(enabled, VISUAL_TOOL))
	}

	pub fn tools(&self) -> Vec<FnTool> {
		let mut tools = Vec::new();
		if let Some(space) = &self.space {
			tools.extend(space_tools(space));
		}
		if let Some(search) = &self.search_graph {
			tools.push(search_graph_tool(search.clone()));
		}
		if let Some(save_rule) = &self.save_rule {
			tools.push(save_rule_tool(save_rule.clone()));
		}
		if let Some(deadlines) = &self.deadlines {
			tools.extend(lesson_deadline_tools(deadlines));
		}
		if let Some(open) = &self.open_page {
			tools.push(open_page_tool(open.clone()));
		}
		if let Some(write) = &self.write_vault_note {
			tools.push(write_vault_note_tool(write.clone()));
		}
		if let Some(headless) = &self.visual {
			tools.push(visual_tool(headless));
		}
		tools
	}
}

/// The read-only tools over the learner's own files, in every agent's registry. When the lesson
/// belongs to a space, `read` and `grep` steer space PDFs directly to `read_passage`.
pub(crate) fn file_tools(side: &LessonSide) -> Vec<FnTool> {
	let lookup = side.space.as_ref().and_then(|space| space.lookup_file.clone());
	[read_tool(lookup.clone()), ls_tool(), find_tool(), grep_tool(lookup)].into_iter().map(FnTool::from_tool).collect()
}

/// Drops every tool the resolved settings switch off, keeping the order of the rest.
pub(crate) fn filter_enabled(tools: Vec<FnTool>, enabled: Option<&Json>) -> Vec<FnTool> {
	filter_enabled_tools(tools.into_iter().map(|t| (t.name().to_owned(), t)).collect(), enabled).into_iter().map(|(_, tool)| tool).collect()
}
