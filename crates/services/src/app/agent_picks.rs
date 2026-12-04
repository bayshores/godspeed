//! Per-agent and per-chat model and reasoning-effort picks saved in `<data>/agent-folder.json`.
//! None picked leaves the agent or model on its own default.

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj};
use gs_store::chats::picked_on;

use super::agent_folder::{STATE, SetUpError, agent_folder_view, read_state, write_state};
use crate::App;

/// What the learner picks for each agent's new lessons and chats, saved under its own key as
/// `{claude?, codex?}`. None picked is the agent's own default.
#[derive(Clone, Copy)]
pub(super) enum Pick {
	Model,
	Effort,
}

impl Pick {
	pub(super) fn key(self) -> &'static str {
		match self {
			Pick::Model => "model",
			Pick::Effort => "effort",
		}
	}

	fn usable(self, value: &str) -> bool {
		match self {
			Pick::Model => usable_model(value),
			Pick::Effort => usable_effort(value),
		}
	}

	fn shape(self) -> &'static str {
		match self {
			Pick::Model => "model must name \"claude\" or \"codex\", each with a model's name or null",
			Pick::Effort => "effort must name \"claude\" or \"codex\", each with an effort level or null",
		}
	}
}

/// The longest model name kept; the agents' own are far shorter.
const MODEL_MAX: usize = 200;

/// A model's name as the agents give them: one line, not empty, not overlong.
pub(crate) fn usable_model(model: &str) -> bool {
	!model.is_empty() && model.len() <= MODEL_MAX && !model.contains(['\n', '\r'])
}

/// The longest effort level kept; the agents' own are one short word.
const EFFORT_MAX: usize = 40;

/// An effort level as the agents name them: one short word.
pub(crate) fn usable_effort(effort: &str) -> bool {
	!effort.is_empty() && effort.len() <= EFFORT_MAX && effort.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The saved pick of each agent that has a usable one, by agent name.
pub(super) fn saved_picks(raw: &Json, pick: Pick) -> Obj {
	let mut saved = Obj::new();
	for agent in FolderAgent::ALL {
		if let Some(value) = raw[agent.name()].as_str().filter(|value| pick.usable(value)) {
			saved.insert(agent.name(), value);
		}
	}
	saved
}

fn start_pick(app: &App, agent: FolderAgent, pick: Pick) -> Option<String> {
	read_state(app).get(pick.key()).and_then(|saved| saved[agent.name()].as_str().map(str::to_owned))
}

/// The model `agent`'s new lessons start on, if the learner picked one; none is the agent's own
/// default.
pub(crate) fn start_model(app: &App, agent: FolderAgent) -> Option<String> {
	start_pick(app, agent, Pick::Model)
}

/// The reasoning effort `agent`'s new lessons start on, if the learner picked one; none is the
/// model's own default.
fn start_effort(app: &App, agent: FolderAgent) -> Option<String> {
	start_pick(app, agent, Pick::Effort)
}

/// The model a chat's next reply runs on: its own pick when it was made on `agent`, else `start`,
/// `agent`'s start model; None is the agent's own default.
pub(crate) fn chat_model(record: &Json, agent: FolderAgent, start: Option<String>) -> Option<String> {
	let own = record["model"].as_str().filter(|_| picked_on_agent(record, agent));
	own.map(str::to_owned).or(start)
}

/// Whether the chat's own picks were made on `agent`: a pick made on the other agent names what
/// this one would refuse.
fn picked_on_agent(record: &Json, agent: FolderAgent) -> bool {
	picked_on(record).is_none_or(|on| on == agent.name())
}

/// What a talk chat's own effort pick saves for the model's own default, which a chat may pick
/// over the learner's saved effort.
const DEFAULT_EFFORT: &str = "default";

/// A talk chat's own effort pick, or one kept for the next new chat: None when it has none and
/// runs at the saved effort, Some(None) for the model's own default.
pub fn own_effort(record: &Json) -> Option<Option<String>> {
	let own = record["effort"].as_str().filter(|effort| usable_effort(effort))?;
	Some((own != DEFAULT_EFFORT).then(|| own.to_owned()))
}

/// The effort a chat's next reply asks for: its own pick when it was made on `agent`, else
/// `agent`'s start effort; None is the model's own default.
pub(crate) fn chat_effort(app: &App, record: &Json, agent: FolderAgent) -> Option<String> {
	own_effort(record).filter(|_| picked_on_agent(record, agent)).unwrap_or_else(|| start_effort(app, agent))
}

/// The text a chat's own effort pick saves: the level, or the model's own default for None.
pub fn own_effort_text(effort: Option<&str>) -> &str {
	effort.unwrap_or(DEFAULT_EFFORT)
}

/// PATCH /api/agent-folder `{model: {claude?, codex?}}`: each agent named gets its model, and
/// null clears one. Agents not named keep theirs.
pub fn set_agent_models(app: &App, models: &Json) -> Result<Json, SetUpError> {
	set_agent_picks(app, models, Pick::Model)
}

/// `{effort: {claude?, codex?}}`: each agent named gets its reasoning effort, and null clears
/// one. Agents not named keep theirs.
pub fn set_agent_efforts(app: &App, efforts: &Json) -> Result<Json, SetUpError> {
	set_agent_picks(app, efforts, Pick::Effort)
}

fn set_agent_picks(app: &App, given: &Json, pick: Pick) -> Result<Json, SetUpError> {
	let shape = || SetUpError::Folder(pick.shape().to_owned());
	let Some(given) = given.as_obj().filter(|given| !given.is_empty()) else { return Err(shape()) };
	let mut changes = Vec::new();
	for (name, value) in given.iter() {
		let agent = FolderAgent::from_name(name).ok_or_else(shape)?;
		match value {
			Json::Null => changes.push((agent, None)),
			Json::Str(value) if pick.usable(value) => changes.push((agent, Some(value.clone()))),
			_ => return Err(shape()),
		}
	}
	{
		let _held = app.locks.lock(STATE);
		let mut state = read_state(app);
		let mut saved = match state.get(pick.key()) {
			Some(Json::Obj(saved)) => saved.clone(),
			_ => Obj::new(),
		};
		for (agent, value) in changes {
			match value {
				Some(value) => saved.insert(agent.name(), value),
				None => saved.remove(agent.name()),
			};
		}
		if saved.is_empty() {
			state.remove(pick.key());
		} else {
			state.insert(pick.key(), Json::Obj(saved));
		}
		write_state(app, state).map_err(SetUpError::Disk)?;
	}
	Ok(agent_folder_view(app))
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::super::agent_folder::state_file;
	use super::super::disk::write_file_atomic;
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn each_agent_keeps_its_own_picked_model_and_null_brings_its_default_back() {
		let root = scratch_dir("folder-model");
		let app = test_app(&root);
		assert_eq!(stringify(&agent_folder_view(&app)["model"]), "{}");
		let view = set_agent_models(&app, &json!({ "claude": "sonnet" })).unwrap();
		assert_eq!(stringify(&view["model"]), r#"{"claude":"sonnet"}"#);
		let view = set_agent_models(&app, &json!({ "codex": "gpt-6-luna" })).unwrap();
		assert_eq!(stringify(&view["model"]), r#"{"claude":"sonnet","codex":"gpt-6-luna"}"#, "one agent's pick leaves the other's");
		assert_eq!((start_model(&app, FolderAgent::Claude).as_deref(), start_model(&app, FolderAgent::Codex).as_deref()), (Some("sonnet"), Some("gpt-6-luna")));
		set_agent_models(&app, &json!({ "claude": null })).unwrap();
		assert_eq!(start_model(&app, FolderAgent::Claude), None);
		set_agent_models(&app, &json!({ "codex": null })).unwrap();
		assert_eq!(std::fs::read_to_string(state_file(&app)).unwrap(), "{}\n", "no picks, no model key");
		for bad in [json!({}), json!({ "gemini": "x" }), json!({ "claude": 3 }), json!({ "claude": "" }), json!({ "claude": "a\nb" }), json!("sonnet")] {
			assert!(matches!(set_agent_models(&app, &bad), Err(SetUpError::Folder(_))), "{}", stringify(&bad));
		}
		write_file_atomic(&state_file(&app), r#"{"model":{"claude":"opus","codex":7,"gemini":"x"}}"#).unwrap();
		assert_eq!(stringify(&agent_folder_view(&app)["model"]), r#"{"claude":"opus"}"#, "only usable picks are read");
	}

	#[test]
	fn each_agent_keeps_its_own_effort_beside_its_model_and_null_brings_the_default_back() {
		let root = scratch_dir("folder-effort");
		let app = test_app(&root);
		assert_eq!(stringify(&agent_folder_view(&app)["effort"]), "{}");
		set_agent_models(&app, &json!({ "claude": "opus" })).unwrap();
		let view = set_agent_efforts(&app, &json!({ "claude": "high" })).unwrap();
		assert_eq!((stringify(&view["model"]), stringify(&view["effort"])), (r#"{"claude":"opus"}"#.to_owned(), r#"{"claude":"high"}"#.to_owned()), "the effort leaves the model");
		set_agent_efforts(&app, &json!({ "codex": "minimal" })).unwrap();
		assert_eq!((start_effort(&app, FolderAgent::Claude).as_deref(), start_effort(&app, FolderAgent::Codex).as_deref()), (Some("high"), Some("minimal")), "one agent's pick leaves the other's");
		set_agent_efforts(&app, &json!({ "claude": null, "codex": null })).unwrap();
		assert_eq!(start_effort(&app, FolderAgent::Claude), None);
		assert_eq!(std::fs::read_to_string(state_file(&app)).unwrap(), "{\n\t\"model\": {\n\t\t\"claude\": \"opus\"\n\t}\n}\n", "no picks, no effort key");
		for bad in [json!({}), json!({ "claude": 3 }), json!({ "claude": "two words" }), json!({ "claude": "" }), json!({ "gemini": "high" }), json!("high")] {
			assert!(matches!(set_agent_efforts(&app, &bad), Err(SetUpError::Folder(_))), "{}", stringify(&bad));
		}
		write_file_atomic(&state_file(&app), r#"{"effort":{"claude":"max","codex":"x\ny"}}"#).unwrap();
		assert_eq!(stringify(&agent_folder_view(&app)["effort"]), r#"{"claude":"max"}"#, "only usable picks are read");
	}

	#[test]
	fn a_chats_own_effort_wins_over_the_saved_one_when_it_was_made_on_the_same_agent() {
		let app = test_app(&scratch_dir("folder-chat-effort"));
		set_agent_efforts(&app, &json!({ "claude": "high" })).unwrap();
		let effort = |record: Json| chat_effort(&app, &record, FolderAgent::Claude);
		assert_eq!(effort(json!({})).as_deref(), Some("high"));
		assert_eq!(effort(json!({ "effort": "low" })).as_deref(), Some("low"));
		assert_eq!(effort(json!({ "effort": own_effort_text(None) })), None, "the chat picked the model's own default");
		assert_eq!(own_effort(&json!({ "effort": "default" })), Some(None));
		assert_eq!(own_effort(&json!({ "effort": 7 })), None);
		let on_codex = json!({ "effort": "low", "agentSession": { "agent": "codex", "id": "t" } });
		assert_eq!(effort(on_codex).as_deref(), Some("high"), "an older chat's pick holds on its session's agent only");
		let picked_here = json!({ "effort": "low", "pickedOn": "claude", "agentSession": { "agent": "codex", "id": "t" } });
		assert_eq!(effort(picked_here).as_deref(), Some("low"), "a pick made on this agent holds before its session moves");
		assert_eq!(effort(json!({ "effort": "low", "pickedOn": "codex" })).as_deref(), Some("high"), "one made on the other agent does not");
	}
}
