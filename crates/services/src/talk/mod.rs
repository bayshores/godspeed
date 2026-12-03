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

use gs_core::contracts::chat::ChatKind;
use gs_json::Json;

use crate::App;
use crate::app::agent_folder::{chat_effort, chat_model, folder_agent, own_effort_text, start_model, usable_effort, usable_model};
use crate::turns::turn_liveness::is_turn_running;
use crate::turns::turn_runs::turn_failure;
pub(crate) use setup::{talk_opening, talk_setup};

/// GET /api/chats?kind=talk: every talk chat, newest first (`{id, title, createdAt, updatedAt,
/// kind, model, agent, running, answered}`), `model` being the one its next reply runs on (None: the
/// agent's own default) and `answered` whether its newest reply ended whole, neither stopped nor
/// failed. The terminal's old chats carry over first, and one an older build named by a paste's
/// wrapper is named again.
pub fn talk_chats(app: &App) -> Vec<Json> {
	old_chats::carry_over(app);
	let agent = folder_agent(app);
	let start = start_model(app, agent);
	let mut chats = app.stores.chats.list_talk_chats();
	old_chats::rename_wrapped(app, &mut chats);
	for chat in &mut chats {
		let id = chat["id"].str_or_empty();
		let running = is_turn_running(app, id);
		// The turn ended in a failure: its reply, saved or not, is not an answer.
		let unsaved = turn_failure(app, id).is_some();
		let model = chat_model(chat, agent, start.clone());
		if let Some(fields) = chat.as_obj_mut() {
			fields.insert("running", running);
			if unsaved {
				fields.insert("answered", false);
			}
			fields.insert("model", model.map_or(Json::Null, Json::from));
		}
	}
	chats
}

/// POST /api/chats `{kind: "talk", text, model?, spaceId?}`: a new talk chat, named by the first
/// line of the learner's words in the message it is made for (`name`), on the model and effort
/// picked before it was made (as `set_talk_effort` takes it), about the open space the learner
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

/// PATCH /api/chats/{id} `{model}`: the model the chat's next reply runs on, picked on the agent
/// picked now (a pick made on the other agent goes). Err is the refusal.
pub fn set_talk_model(app: &App, chat_id: &str, model: &str) -> Result<(), String> {
	if !usable_model(model) {
		return Err(MODEL_REFUSED.to_owned());
	}
	talk_chat(app, chat_id)?;
	app.stores.chats.set_chat_model(chat_id, model, folder_agent(app))
}

/// The reasoning effort the chat's next replies ask for, over the learner's saved one, picked on
/// the agent picked now as `set_talk_model` is; None is the model's own default. Err is the
/// refusal.
pub fn set_talk_effort(app: &App, chat_id: &str, effort: Option<&str>) -> Result<(), String> {
	if effort.is_some_and(|effort| !usable_effort(effort)) {
		return Err(EFFORT_REFUSED.to_owned());
	}
	talk_chat(app, chat_id)?;
	app.stores.chats.set_chat_effort(chat_id, own_effort_text(effort), folder_agent(app))
}

/// The model a talk chat's next reply runs on; None is the agent's own default.
pub fn talk_model(app: &App, record: &Json) -> Option<String> {
	let agent = folder_agent(app);
	chat_model(record, agent, start_model(app, agent))
}

/// The effort a talk chat's next reply asks for, before its model is checked for it; None is the
/// model's own default.
pub fn talk_effort(app: &App, record: &Json) -> Option<String> {
	chat_effort(app, record, folder_agent(app))
}

fn talk_chat(app: &App, chat_id: &str) -> Result<(), String> {
	match app.stores.chats.get_chat(chat_id) {
		Some(chat) if ChatKind::of(&chat) == ChatKind::Talk => Ok(()),
		_ => Err("no such talk chat".to_owned()),
	}
}

/// What a talk chat carried over from the terminal said before it came to godspeed, for its read:
/// `[{role, text}]`, or None for a chat made here.
pub fn earlier_words(app: &App, record: &Json) -> Option<Json> {
	let session = record["terminalChat"].as_str()?;
	let first = record["messages"].items().first().and_then(|m| m["timestamp"].as_f64()).map(|ms| gs_base::time::iso(ms as i64));
	Some(Json::Arr(old_chats::earlier_words(app, session, first.as_deref())))
}
