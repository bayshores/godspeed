//! Free talk: the learner's chats with the teacher on the Ask page. A talk chat is a chat
//! record of kind "talk" in the lessons' store, so its turns run like a lesson's (the same lock,
//! stream, Stop, desk and Allow cards); only its instructions and tools differ (`setup`). It is
//! made on its first message, named by the learner's first line in it (`name`), and keeps its own model and effort. The
//! chats from the teacher's terminal in an older build carry over the first time the chats are
//! read (`old_chats`).

mod name;
mod old_chats;
mod prompt;
mod setup;
#[cfg(test)]
mod talk_tests;
pub mod tools;

use gs_core::contracts::chat::{ChatKind, TALK_CHAT_ID};
use gs_json::Json;

use crate::App;
use crate::app::agent_folder::{DEFAULT_PICK, chat_effort, chat_model, folder_agent, own_effort_text, own_model_text, set_sticky_effort, set_sticky_model, start_model, usable_effort, usable_model};
use crate::turns::turn_liveness::is_turn_running;
use crate::turns::turn_runs::turn_failure;
pub(crate) use setup::{talk_opening, talk_setup};

/// Every talk chat, newest first (`{id, title, createdAt, updatedAt,
/// kind, model, agent, running, answered}`), `model` being the one its next reply runs on (None: the
/// agent's own default) and `answered` whether its newest reply ended whole, neither stopped nor
/// failed. The terminal's old chats carry over first, and one an older build named by a paste's
/// wrapper is named again.
pub fn talk_chats(app: &App) -> Vec<Json> {
	old_chats::carry_over(app);
	let mut chats = app.stores.chats.list_talk_chats();
	enrich_sessions(app, &mut chats);
	chats
}

/// Every session (lessons and talk chats together), newest first, carrying over terminal chats
/// first and enriching each entry with live `running`, `model`, and failure status.
pub fn all_sessions(app: &App) -> Vec<Json> {
	old_chats::carry_over(app);
	let mut sessions = app.stores.chats.list_all_sessions();
	enrich_sessions(app, &mut sessions);
	sessions
}

fn enrich_sessions(app: &App, sessions: &mut [Json]) {
	let agent = folder_agent(app);
	let start = start_model(app, agent);
	old_chats::rename_wrapped(app, sessions);
	for session in sessions.iter_mut() {
		let id = session["id"].str_or_empty();
		let running = is_turn_running(app, id);
		let unsaved = turn_failure(app, id).is_some();
		let model = chat_model(session, agent, start.clone());
		let is_talk = ChatKind::of(session) == ChatKind::Talk;
		if let Some(fields) = session.as_obj_mut() {
			fields.insert("running", running);
			if is_talk && unsaved {
				fields.insert("answered", false);
			}
			fields.insert("model", model.map_or(Json::Null, Json::from));
		}
	}
}

/// A new talk chat from `text`, `model` and `space_id`, named by the first
/// line of the learner's words in the message it is made for (`name`), on the model and effort
/// picked before it was made (as `set_chat_effort` takes it), about the open space the learner
/// picked. Err is the refusal.
pub fn create_talk_chat(app: &App, text: &str, model: Option<&str>, effort: Option<Option<&str>>, space_id: Option<&str>) -> Result<Json, String> {
	if model.is_some_and(|model| !usable_model(model)) {
		return Err(MODEL_REFUSED.to_owned());
	}
	if effort.flatten().is_some_and(|effort| !usable_effort(effort)) {
		return Err(EFFORT_REFUSED.to_owned());
	}
	let space_id = space_id.filter(|id| !id.is_empty());
	if let Some(id) = space_id
		&& !app.stores.spaces.get_space(id).is_some_and(|space| !space["closed"].truthy())
	{
		return Err(format!("no open space {id}"));
	}
	app.stores.chats.create_talk_chat(&name::chat_name(text), model, effort.map(own_effort_text), folder_agent(app), space_id)
}

const MODEL_REFUSED: &str = "model must be one line naming one of the agent's models";
const EFFORT_REFUSED: &str = "effort must be one word, an effort level's name";

/// Sets the model a chat's next reply runs on (a lesson or a talk chat), picked on the agent
/// picked now, and saves it as that agent's default for new chats and lessons. None brings the
/// agent's own default back. Err is the refusal.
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

/// Sets the reasoning effort a chat's next replies ask for (a lesson or a talk chat), picked on
/// the agent picked now, and saves it as that agent's default for new chats and lessons. None
/// brings the model's own default back. Err is the refusal.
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

/// What a talk chat carried over from the terminal said before it came to godspeed, for its read:
/// `[{role, text}]`, or None for a chat made here.
pub fn earlier_words(app: &App, record: &Json) -> Option<Json> {
	let session = record["terminalChat"].as_str()?;
	let first = record["messages"].items().first().and_then(|m| m["timestamp"].as_f64()).map(|ms| gs_base::time::iso(ms as i64));
	Some(Json::Arr(old_chats::earlier_words(app, session, first.as_deref())))
}
