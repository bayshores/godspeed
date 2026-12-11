//! Typed records and direct `gs_services` calls for Agent setup (the agent card), Settings → Teacher,
//! and Settings → Teaching (rules, tool switches, prompt segments, remembered notes, web search).

use std::collections::HashMap;
use std::sync::Arc;

use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};
use gs_services::app::agent_folder::{SetUpError, agent_folder_view, set_active_agent_effort, set_active_agent_model, set_folder_agent, set_start_command, set_up_agent_folder};
use gs_services::app::agent_health::{check_health, health_view};
use gs_services::app::agent_login::{cancel_login, send_login_code, start_login};
use gs_services::app::agent_memory::agent_notes_view;
use gs_services::app::agent_models::{Model, agent_model_list};
use gs_services::app::agent_rules::agent_saved_rules;
use gs_services::app::agent_update::start_update;
use gs_services::app::agents::terminal_path;
use gs_services::app::prompt_segments::{prompt_segments, reset_prompt_segment, save_prompt_segment};
use gs_services::app::web_search::{KeyError, remove_search_key, save_search_key, web_search_view};
use gs_services::app::{patch_settings_section, put_settings_section, teacher_name};

use super::JsonExt as _;
use super::files_ops::stop_text;
use crate::derive::settings_agent::saved_rule_times_map;
use crate::os::terminal_command::{self, CommandState};

// ─── Agent health, folder, models, login, update ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentFailure {
	pub(crate) check: String,
	pub(crate) problem: String,
	pub(crate) reason: Option<String>,
	pub(crate) needs: Option<String>,
	pub(crate) link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentCheckRow {
	pub(crate) check: String,
	pub(crate) state: String,
	pub(crate) fact: Option<String>,
	pub(crate) failure: Option<AgentFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AgentLoginState {
	Running { url: String, code: bool },
	Failed { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentUpdateState {
	pub(crate) state: String,
	pub(crate) line: Option<String>,
	pub(crate) command: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgentHealthView {
	pub(crate) agent: FolderAgent,
	pub(crate) checking: bool,
	pub(crate) own_command: bool,
	pub(crate) checks: Vec<AgentCheckRow>,
	pub(crate) failing: Option<AgentFailure>,
	pub(crate) login: Option<AgentLoginState>,
	pub(crate) update: Option<AgentUpdateState>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgentFolderView {
	pub(crate) short: String,
	pub(crate) start_commands: HashMap<&'static str, String>,
	pub(crate) picked_agent: Option<FolderAgent>,
	pub(crate) models: HashMap<&'static str, String>,
	pub(crate) efforts: HashMap<&'static str, String>,
}

impl AgentFolderView {
	pub(crate) fn start_command(&self, agent: FolderAgent) -> Option<&str> {
		self.start_commands.get(agent.name()).map(String::as_str)
	}

	pub(crate) fn saved_model(&self, agent: FolderAgent) -> Option<&str> {
		self.models.get(agent.name()).map(String::as_str)
	}

	pub(crate) fn saved_effort(&self, agent: FolderAgent) -> Option<&str> {
		self.efforts.get(agent.name()).map(String::as_str)
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgentModelsList {
	pub(crate) agent: FolderAgent,
	pub(crate) models: Vec<Model>,
}

fn parse_failure(raw: &Json) -> Option<AgentFailure> {
	let problem = raw["problem"].as_str()?;
	Some(AgentFailure {
		check: raw["check"].str_or_empty().to_owned(),
		problem: problem.to_owned(),
		reason: raw["reason"].non_empty().map(str::to_owned),
		needs: raw["needs"].non_empty().map(str::to_owned),
		link: raw["link"].non_empty().map(str::to_owned),
	})
}

pub(crate) fn parse_update(raw: &Json) -> Option<AgentUpdateState> {
	let state = raw["state"].as_str()?;
	Some(AgentUpdateState {
		state: state.to_owned(),
		line: raw["line"].non_empty().map(str::to_owned),
		command: raw["command"].str_or_empty().to_owned(),
	})
}

pub(crate) fn parse_health_view(raw: &Json) -> AgentHealthView {
	let agent = raw["agent"].as_str().and_then(FolderAgent::from_name).unwrap_or(FolderAgent::Claude);
	let checks = raw["checks"]
		.items()
		.iter()
		.map(|row| {
			let state = row["state"].str_or_empty().to_owned();
			let failure = (state == "failed").then(|| parse_failure(row)).flatten();
			AgentCheckRow {
				check: row["check"].str_or_empty().to_owned(),
				state,
				fact: row["fact"].non_empty().map(str::to_owned),
				failure,
			}
		})
		.collect();
	let login = if let Some(url) = raw["login"]["url"].as_str() {
		Some(AgentLoginState::Running { url: url.to_owned(), code: raw["login"]["code"] == Json::Bool(true) })
	} else {
		raw["login"]["failed"].as_str().map(|reason| AgentLoginState::Failed { reason: reason.to_owned() })
	};
	AgentHealthView {
		agent,
		checking: raw["checking"] == Json::Bool(true),
		own_command: raw["ownCommand"] == Json::Bool(true),
		checks,
		failing: parse_failure(&raw["failing"]),
		login,
		update: parse_update(&raw["update"]),
	}
}

pub(crate) fn parse_folder_view(raw: &Json) -> AgentFolderView {
	let per_agent = |key: &str| -> HashMap<&'static str, String> {
		FolderAgent::ALL.iter().filter_map(|agent| raw[key][agent.name()].non_empty().map(|value| (agent.name(), value.to_owned()))).collect()
	};
	AgentFolderView {
		short: raw["short"].str_or_empty().to_owned(),
		start_commands: per_agent("startCommands"),
		picked_agent: raw["agent"].as_str().and_then(FolderAgent::from_name),
		models: per_agent("model"),
		efforts: per_agent("effort"),
	}
}

pub(crate) fn read_agent_health(app: &Arc<gs_services::App>) -> AgentHealthView {
	parse_health_view(&health_view(app))
}

pub(crate) fn trigger_health_check(app: &Arc<gs_services::App>) -> AgentHealthView {
	check_health(app);
	read_agent_health(app)
}

pub(crate) fn read_agent_folder(app: &gs_services::App) -> AgentFolderView {
	parse_folder_view(&agent_folder_view(app))
}

pub(crate) async fn read_agent_models(app: Arc<gs_services::App>) -> Result<AgentModelsList, String> {
	let (agent, models) = agent_model_list(&app).await?;
	Ok(AgentModelsList { agent, models })
}

/// Where the terminal command is, for the terminal the learner types in.
pub(crate) async fn read_terminal_command(app: Arc<gs_services::App>) -> Result<CommandState, String> {
	let searched = terminal_path(&app).await;
	tasks::spawn_blocking("read terminal command", move || terminal_command::state(&app.paths.home, searched.as_deref())).await.map_err(|e| e.to_string())
}

/// Installs the terminal command and says where it is now.
pub(crate) async fn install_terminal_command(app: Arc<gs_services::App>) -> Result<CommandState, String> {
	let searched = terminal_path(&app).await;
	tasks::spawn_blocking("install terminal command", move || terminal_command::install(&app.paths.home, searched.as_deref())).await.map_err(|e| e.to_string())?
}

pub(crate) fn pick_folder_agent(app: &Arc<gs_services::App>, agent: FolderAgent) -> Result<AgentFolderView, String> {
	Ok(parse_folder_view(&set_folder_agent(app, agent)?))
}

fn setup_err(err: SetUpError) -> String {
	match err {
		SetUpError::Folder(msg) | SetUpError::Disk(msg) => msg,
	}
}

pub(crate) fn pick_agent_model(app: &Arc<gs_services::App>, model: Option<&str>) -> Result<AgentFolderView, String> {
	set_active_agent_model(app, model).map(|raw| parse_folder_view(&raw)).map_err(setup_err)
}

pub(crate) fn pick_agent_effort(app: &Arc<gs_services::App>, effort: Option<&str>) -> Result<AgentFolderView, String> {
	set_active_agent_effort(app, effort).map(|raw| parse_folder_view(&raw)).map_err(setup_err)
}

pub(crate) fn save_start_command(app: &Arc<gs_services::App>, agent: FolderAgent, command: &str) -> Result<AgentFolderView, String> {
	set_start_command(app, agent, command).map(|raw| parse_folder_view(&raw)).map_err(setup_err)
}

pub(crate) fn change_agent_folder(app: &Arc<gs_services::App>, folder: &str) -> Result<AgentFolderView, String> {
	set_up_agent_folder(app, Some(folder)).map(|raw| parse_folder_view(&raw)).map_err(setup_err)
}

pub(crate) async fn start_agent_login(app: Arc<gs_services::App>) -> Result<String, String> {
	start_login(&app).await.map_err(|e| e.message().to_owned())
}

pub(crate) async fn send_agent_login_code(app: Arc<gs_services::App>, code: String) -> Result<(), String> {
	send_login_code(&app, &code).await.map_err(|e| e.message().to_owned())
}

pub(crate) async fn cancel_agent_login(app: Arc<gs_services::App>) -> Result<(), String> {
	cancel_login(&app).await.map_err(|e| e.message().to_owned())
}

pub(crate) async fn start_agent_update(app: Arc<gs_services::App>) -> Result<Option<AgentUpdateState>, String> {
	let raw = start_update(&app).await?;
	Ok(parse_update(&raw))
}

pub(crate) fn save_teacher_name(app: &Arc<gs_services::App>, name: Option<&str>) -> Result<String, String> {
	let saved = patch_settings_section(app, "general", &json!({ "teacherName": name })).map_err(stop_text)?;
	Ok(saved["general"]["teacherName"].str_or_empty().to_owned())
}

// ─── Teaching settings, prompt segments, remembered notes, web search ────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceRulesRecord {
	pub(crate) space_id: String,
	pub(crate) name: String,
	pub(crate) color_index: usize,
	pub(crate) rules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TeachingSettingsView {
	pub(crate) teacher_name: String,
	pub(crate) agent_raw: Json,
	pub(crate) graph_enabled: bool,
	pub(crate) saved_rule_times: HashMap<(String, String), String>,
	pub(crate) space_rules: Vec<SpaceRulesRecord>,
}

impl TeachingSettingsView {
	pub(crate) fn tool_on(&self, id: &str) -> bool {
		self.agent_raw["tools"][id].as_bool().unwrap_or(true)
	}

	pub(crate) fn free_recall(&self) -> bool {
		self.agent_raw["tools"]["explain"] == Json::Bool(true)
	}

	pub(crate) fn graph_tools_on(&self) -> bool {
		self.agent_raw["graphTools"]["enabled"].as_bool().unwrap_or(true)
	}

	pub(crate) fn rules_for(&self, area_id: &str) -> Vec<String> {
		self.agent_raw["rules"][area_id].items().iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PromptSegmentRecord {
	pub(crate) path: String,
	pub(crate) source_text: String,
	pub(crate) override_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RememberedNoteRecord {
	pub(crate) id: String,
	pub(crate) text: String,
	pub(crate) space_name: Option<String>,
	pub(crate) created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WebSearchRecord {
	pub(crate) key_end: Option<String>,
	pub(crate) used: Option<u64>,
	pub(crate) limit: Option<u64>,
	pub(crate) error: Option<String>,
}

pub(crate) fn read_teaching_settings(app: &Arc<gs_services::App>) -> Result<TeachingSettingsView, String> {
	let effective = app.stores.settings.effective_settings()?;
	let raw = app.stores.settings.read_settings()?.unwrap_or_else(|| json!({}));
	let agent_raw = if raw["agent"].as_obj().is_some() { raw["agent"].clone() } else { json!({}) };
	let saved = match agent_saved_rules(app) {
		Ok(rules) => rules,
		Err(err) => {
			eprintln!("[settings-teaching] couldn't read saved rules: {err}");
			Vec::new()
		}
	};
	let space_rules: Vec<SpaceRulesRecord> = app
		.stores
		.spaces
		.list_space_records()
		.into_iter()
		.filter(|r| !r["closed"].truthy())
		.map(|r| SpaceRulesRecord {
			space_id: r["id"].str_or_empty().to_owned(),
			name: r["name"].str_or_empty().to_owned(),
			color_index: r["color"].as_f64().map_or(0, |n| n.max(0.0) as usize),
			rules: r["rules"].items().iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
		})
		.collect();
	Ok(TeachingSettingsView {
		teacher_name: teacher_name(app),
		agent_raw,
		graph_enabled: effective["graph"]["enabled"].as_bool().unwrap_or(true),
		saved_rule_times: saved_rule_times_map(&saved),
		space_rules,
	})
}

/// Replaces one space's custom rules list via `gs_services::spaces::update_space`.
pub(crate) fn save_space_rules(app: &Arc<gs_services::App>, space_id: &str, rules: &[String]) -> Result<TeachingSettingsView, String> {
	gs_services::spaces::update_space(app, space_id, &json!({ "rules": rules })).map_err(|f| f.error)?;
	read_teaching_settings(app)
}

/// Saves only the Teaching fields `patch` names; the services merge it under their lock.
pub(crate) fn save_agent_patch(app: &Arc<gs_services::App>, patch: &Json) -> Result<(), String> {
	patch_settings_section(app, "agent", patch).map(drop).map_err(stop_text)
}

pub(crate) fn save_graph_enabled(app: &Arc<gs_services::App>, enabled: bool) -> Result<(), String> {
	put_settings_section(app, "graph", &json!({ "enabled": enabled })).map(drop).map_err(stop_text)
}

pub(crate) fn read_prompt_segments(app: &gs_services::App) -> Vec<PromptSegmentRecord> {
	prompt_segments(app)["segments"]
		.items()
		.iter()
		.map(|s| PromptSegmentRecord {
			path: s["path"].str_or_empty().to_owned(),
			source_text: s["sourceText"].str_or_empty().to_owned(),
			override_text: s["overrideText"].as_str().map(str::to_owned),
		})
		.collect()
}

pub(crate) fn save_prompt_override(app: &gs_services::App, path: &str, text: &str) -> Result<(), String> {
	save_prompt_segment(app, path, text).map_err(stop_text)
}

pub(crate) fn reset_prompt_override(app: &gs_services::App, path: &str) -> Result<(), String> {
	reset_prompt_segment(app, path).map_err(stop_text)
}

pub(crate) fn read_remembered_notes(app: &gs_services::App) -> Vec<RememberedNoteRecord> {
	agent_notes_view(app)
		.items()
		.iter()
		.map(|n| RememberedNoteRecord {
			id: n["id"].str_or_empty().to_owned(),
			text: n["text"].str_or_empty().to_owned(),
			space_name: n["spaceName"].non_empty().map(str::to_owned),
			created_at: n["createdAt"].str_or_empty().to_owned(),
		})
		.collect()
}

pub(crate) fn delete_remembered_note(app: &gs_services::App, id: &str) -> Result<Vec<RememberedNoteRecord>, String> {
	app.stores.agent_notes.remove_agent_note(id)?;
	Ok(read_remembered_notes(app))
}

fn parse_web_search(raw: &Json) -> WebSearchRecord {
	WebSearchRecord {
		key_end: raw["keyEnd"].non_empty().map(str::to_owned),
		used: raw["used"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.round() as u64),
		limit: raw["limit"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.round() as u64),
		error: raw["error"].non_empty().map(str::to_owned),
	}
}

pub(crate) async fn read_web_search(app: Arc<gs_services::App>) -> Result<WebSearchRecord, String> {
	let raw = web_search_view(&app).await;
	Ok(parse_web_search(&raw))
}

pub(crate) async fn save_tavily_key(app: Arc<gs_services::App>, key: String) -> Result<WebSearchRecord, String> {
	match save_search_key(&app, &key).await {
		Ok(raw) => Ok(parse_web_search(&raw)),
		Err(KeyError::Refused(msg) | KeyError::Disk(msg)) => Err(msg),
	}
}

pub(crate) fn remove_tavily_key(app: &gs_services::App) -> Result<WebSearchRecord, String> {
	Ok(parse_web_search(&remove_search_key(app)?))
}
