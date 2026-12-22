//! Workspace tools, session listing, per-chat model/effort picks, chat naming, and one-time
//! carry-over of older terminal chats.

pub(crate) mod name;
mod old_chats;
#[cfg(test)]
mod talk_tests;
pub mod tools;

use gs_core::contracts::chat::TALK_CHAT_ID;
use gs_json::Json;

use crate::App;
use crate::app::agent_folder::{DEFAULT_PICK, chat_effort, chat_model, folder_agent, own_effort_text, own_model_text, set_sticky_effort, set_sticky_model, start_model, usable_effort, usable_model};
use crate::turns::active_turns::{is_turn_running, turn_failure};
use crate::turns::terminal_views::in_terminal;
pub(crate) use tools::{Notes, workspace_fn_tools};

/// Every session, newest first, carrying over terminal chats first and enriching each entry with
/// live `running`, `agent`, `model`, and failure status.
pub fn all_sessions(app: &App) -> Vec<Json> {
	old_chats::carry_over(app);
	let mut sessions = app.stores.chats.list_chats();
	enrich_sessions(app, &mut sessions);
	sessions
}

fn enrich_sessions(app: &App, sessions: &mut [Json]) {
	let agent = folder_agent(app);
	let start = start_model(app, agent);
	old_chats::save_words(app, sessions);
	old_chats::rename_wrapped(app, sessions);
	for session in sessions.iter_mut() {
		let id = session["id"].str_or_empty();
		let running = is_turn_running(app, id);
		let in_terminal = in_terminal(app, id);
		let unsaved = turn_failure(app, id).is_some();
		let model = chat_model(session, agent, start.clone());
		let session_agent = session["agent"].as_str().or_else(|| session["agentSession"]["agent"].as_str()).map(str::to_owned);
		if let Some(fields) = session.as_obj_mut() {
			fields.insert("running", running);
			// A terminal shows the chat, so a reply that settles there was read.
			fields.insert("inTerminal", in_terminal);
			if unsaved {
				fields.insert("answered", false);
				fields.insert("failed", true);
			}
			fields.insert("agent", session_agent.map_or(Json::Null, Json::from));
			fields.insert("model", model.map_or(Json::Null, Json::from));
		}
	}
}

const MODEL_REFUSED: &str = "model must be one line naming one of the agent's models";
const EFFORT_REFUSED: &str = "effort must be one word, an effort level's name";

/// Sets the model a chat's next reply runs on, picked on the agent picked now, and saves it as
/// that agent's default for new chats. None brings the agent's own default back. Err is the refusal.
pub fn set_chat_model(app: &App, chat_id: &str, model: Option<&str>) -> Result<(), String> {
	let model = model.filter(|model| *model != DEFAULT_PICK);
	if model.is_some_and(|model| !usable_model(model)) {
		return Err(MODEL_REFUSED.to_owned());
	}
	editable_chat(app, chat_id)?;
	let agent = folder_agent(app);
	app.stores.chats.set_chat_model(chat_id, own_model_text(model), agent)?;
	set_sticky_model(app, agent, model)
}

/// Sets the reasoning effort a chat's next replies ask for, picked on the agent picked now, and
/// saves it as that agent's default for new chats. None brings the model's own default back.
pub fn set_chat_effort(app: &App, chat_id: &str, effort: Option<&str>) -> Result<(), String> {
	let effort = effort.filter(|effort| *effort != DEFAULT_PICK);
	if effort.is_some_and(|effort| !usable_effort(effort)) {
		return Err(EFFORT_REFUSED.to_owned());
	}
	editable_chat(app, chat_id)?;
	let agent = folder_agent(app);
	app.stores.chats.set_chat_effort(chat_id, own_effort_text(effort), agent)?;
	set_sticky_effort(app, agent, effort)
}

/// The model a chat's next reply runs on; None is the agent's own default.
pub fn chat_model_view(app: &App, record: &Json) -> Option<String> {
	let agent = folder_agent(app);
	chat_model(record, agent, start_model(app, agent))
}

/// The effort a chat's next reply asks for, before its model is checked for it; None is the
/// model's own default.
pub fn chat_effort_view(app: &App, record: &Json) -> Option<String> {
	chat_effort(app, record, folder_agent(app))
}

fn editable_chat(app: &App, chat_id: &str) -> Result<(), String> {
	if chat_id == TALK_CHAT_ID {
		return Err("The Talk chat is kept as it was and can't be changed".to_owned());
	}
	match app.stores.chats.get_chat(chat_id) {
		Some(_) => Ok(()),
		None => Err("no such chat".to_owned()),
	}
}
