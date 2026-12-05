//! A talk turn's instructions and tools: godspeed's data tools, each run as the learner asked for
//! it in godspeed itself, so the window opens what it starts.

use std::collections::HashSet;
use std::sync::Arc;

use gs_agent::teacher::teacher_agent::LessonSetup;
use gs_agent::tools::fn_tool::FnTool;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_engine::turn::tool::Tool;
use gs_engine::turn::tool_host::ToolHost;

use super::prompt::talk_prompt;
use super::tools::reply::failure;
use super::tools::{ToolCall, checked_arguments, run_tool, tool_list};
use crate::App;
use crate::app::agent_memory::current_agent_briefing;

/// The most the "Where you left off" briefing takes of a new session's first message.
const BRIEFING_MAX_CHARS: usize = 8_000;

/// The talk session's instructions and tools on `agent`. No tool ends the turn: the agent ends it
/// when it has answered. Each tool is godspeed's data tool as the agent calls it; the agent's name
/// is what the activity log and saved rules show.
pub(crate) fn talk_setup(app: &Arc<App>, agent: FolderAgent, chat_id: &str) -> LessonSetup {
	let caller = agent.label();
	let chat_id = chat_id.to_owned();
	let has_vault = app.stores.settings.effective_settings().ok().and_then(|s| s["vault"]["path"].as_str().map(|p| !p.trim().is_empty())).unwrap_or(false);
	let tools: Vec<Arc<dyn Tool>> = tool_list()
		.items()
		.iter()
		.filter(|tool| has_vault || !matches!(tool["name"].as_str(), Some("search_vault" | "write_vault_note")))
		.map(|tool| {
			let name = tool["name"].str_or_empty().to_owned();
			let (app, run_name, check_name, chat_id) = (Arc::downgrade(app), name.clone(), name.clone(), chat_id.clone());
			FnTool::immediate_async(&name, tool["description"].str_or_empty(), tool["inputSchema"].clone(), move |args| {
				let (app, name, chat_id) = (app.clone(), run_name.clone(), chat_id.clone());
				async move {
					let Some(app) = app.upgrade() else { return failure("godspeed is closing") };
					run_tool(&ToolCall { app: &app, caller: Some(caller), chat_id: Some(&chat_id) }, &name, &args).await
				}
			})
			.prepared(move |args| checked_arguments(&check_name, &args))
			.into_arc()
		})
		.collect();
	LessonSetup { prompt: talk_prompt(), host: ToolHost::new(tools, None, HashSet::new()), parts: None }
}

/// The first message of a new talk session: where the learner is now, and the space the learner
/// picked for this chat, if any.
pub(crate) fn talk_opening(app: &App, space_id: Option<&str>) -> String {
	let briefing = current_agent_briefing(app, BRIEFING_MAX_CHARS);
	match space_id.and_then(|id| app.stores.spaces.get_space(id)) {
		Some(space) => format!("{briefing}\n\nThe learner started this chat in the space \"{}\" (space_id {}).", space["name"].str_or_empty(), space["id"].str_or_empty()),
		None => briefing,
	}
}
