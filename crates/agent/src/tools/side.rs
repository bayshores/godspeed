//! The tools every lesson-like session may add beside its own: the space card and search, the
//! graph search, the learner's rules, the deadline changes, opening a page, writing a vault note and drawing a figure. Each is
//! present only when the composition root passes its reader.

use std::sync::Arc;

use gs_core::session::tool_switches::{VISUAL_TOOL, filter_enabled_tools, switched_off};
use gs_engine::turn::tool::Tool;
use gs_json::Json;

use crate::fs_tools::find::find_tool;
use crate::fs_tools::fs_shared::SpaceFileLookup;
use crate::fs_tools::grep::grep_tool;
use crate::fs_tools::ls::ls_tool;
use crate::fs_tools::protected::Protected;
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
	/// "Open Midterm 2", asked mid-lesson.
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

/// The read-only tools over the learner's own files, optionally redirecting space PDFs in `read`
/// and `grep` directly to `read_passage`.
pub(crate) fn file_tools_with_lookup(lookup: Option<SpaceFileLookup>, protected: &Arc<Protected>) -> Vec<FnTool> {
	[read_tool(lookup.clone(), protected.clone()), ls_tool(protected.clone()), find_tool(protected.clone()), grep_tool(lookup, protected.clone())].into_iter().map(FnTool::from_tool).collect()
}

/// The read-only tools over the learner's own files, in every agent's registry. When the lesson
/// belongs to a space with search tools (`read_passage`), `read` and `grep` steer space PDFs
/// directly to `read_passage`.
pub(crate) fn file_tools(side: &LessonSide, protected: &Arc<Protected>) -> Vec<FnTool> {
	let lookup = side.space.as_ref().filter(|space| space.search.is_some()).and_then(|space| space.lookup_file.clone());
	file_tools_with_lookup(lookup, protected)
}

/// Drops every tool the resolved settings switch off, keeping the order of the rest.
pub(crate) fn filter_enabled(tools: Vec<FnTool>, enabled: Option<&Json>) -> Vec<FnTool> {
	filter_enabled_tools(tools.into_iter().map(|t| (t.name().to_owned(), t)).collect(), enabled).into_iter().map(|(_, tool)| tool).collect()
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::{Tool, ToolContext};
	use gs_json::json;

	use super::*;
	use crate::fs_tools::fs_shared::SpaceFileMatch;
	use crate::fs_tools::tests::TempDir;
	use crate::tools::space::SpaceSearch;

	#[tokio::test]
	async fn file_tools_only_redirect_space_pdfs_when_read_passage_is_registered() {
		let dir = TempDir::new("side-pdf-gate");
		dir.put("HW7.pdf", "%PDF-1.4\nbody");
		let lookup = Arc::new(|_: &std::path::Path| Some(SpaceFileMatch { id: "f_hw7".to_owned(), name: "HW7.pdf".to_owned() }));
		let base_space = |with_search: bool| SpaceToolContext {
			space_card: Arc::new(|| Ok(None)),
			today_note: None,
			search: with_search.then(|| {
				Arc::new(SpaceSearch {
					search_files: Box::new(|_, _| Box::pin(async { Ok(String::new()) })),
					read_passage: Box::new(|_| String::new()),
				})
			}),
			set_note: None,
			lookup_file: Some(lookup.clone()),
		};

		let protected = Arc::new(Protected::new(dir.path(), &dir.path().join("data")));
		let without_search = file_tools(&LessonSide { space: Some(base_space(false)), ..LessonSide::default() }, &protected);
		let read_no_search = without_search.iter().find(|t| t.name() == "read").unwrap();
		let res = read_no_search.execute(json!({ "path": dir.text("HW7.pdf") }), ToolContext { tool_call_id: "c1".to_owned(), abort: Abort::new() }).await.unwrap();
		assert!(res["content"][0]["text"].str_or_empty().contains("dispatch a pdf job"));

		let with_search = file_tools(&LessonSide { space: Some(base_space(true)), ..LessonSide::default() }, &protected);
		let read_with_search = with_search.iter().find(|t| t.name() == "read").unwrap();
		let res = read_with_search.execute(json!({ "path": dir.text("HW7.pdf") }), ToolContext { tool_call_id: "c2".to_owned(), abort: Abort::new() }).await.unwrap();
		assert!(res["content"][0]["text"].str_or_empty().contains("read_passage(file_id: \"f_hw7\", range: \"p. 1\")"));
	}
}
