//! Shared cached model list and per-agent sticky defaults held on `Feed`, loaded once when the
//! active agent becomes ready and invalidated when switching agents.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_models::Model;
use gs_services::workspace::{chat_effort_view, chat_model_view};

use super::feed::Feed;
use crate::bridge;
use crate::derive::settings_agent::agent_ready;
use crate::records::settings_agent::{pick_agent_effort, pick_agent_model, read_agent_folder, read_agent_health, read_agent_models};

/// The active agent's listed models and sticky defaults from `agent-folder.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AgentModels {
	pub(crate) agent: Option<FolderAgent>,
	pub(crate) models: Vec<Model>,
	pub(crate) default_model: Option<SharedString>,
	pub(crate) default_effort: Option<SharedString>,
}

/// In-flight state for `Feed`'s shared model list so repeated health events or page switches
/// never spawn duplicate model-list calls.
pub(super) struct ModelsCache {
	loaded_for: Option<FolderAgent>,
	loading_for: Option<FolderAgent>,
	list_gen: u64,
	read_defaults: Task<()>,
	read_list: Task<()>,
	save_default_model: Task<()>,
	save_default_effort: Task<()>,
	/// What to tell the learner about a pick that was not saved, until the window takes it.
	pick_failure: Option<SharedString>,
}

impl ModelsCache {
	pub(super) fn idle() -> Self {
		Self {
			loaded_for: None,
			loading_for: None,
			list_gen: 0,
			read_defaults: Task::ready(()),
			read_list: Task::ready(()),
			save_default_model: Task::ready(()),
			save_default_effort: Task::ready(()),
			pick_failure: None,
		}
	}
}

/// Reads the resolved model and effort for any saved Study chat or lesson.
pub(crate) fn read_chat_picks(app: &Arc<gs_services::App>, chat_id: &str) -> Option<(Option<SharedString>, Option<SharedString>)> {
	let raw = app.stores.chats.get_chat(chat_id)?;
	Some((chat_model_view(app, &raw).map(SharedString::from), chat_effort_view(app, &raw).map(SharedString::from)))
}

struct AgentDefaultsRead {
	agent: FolderAgent,
	ready: bool,
	default_model: Option<SharedString>,
	default_effort: Option<SharedString>,
}

fn read_agent_defaults(app: &Arc<gs_services::App>) -> AgentDefaultsRead {
	let health = read_agent_health(app);
	let folder = read_agent_folder(app);
	let agent = health.agent;
	let ready = agent_ready(Some(&health));
	let default_model = folder.saved_model(agent).filter(|m| *m != "default").map(|m| SharedString::from(m.to_owned()));
	let default_effort = folder.saved_effort(agent).filter(|e| *e != "default").map(|e| SharedString::from(e.to_owned()));
	AgentDefaultsRead { agent, ready, default_model, default_effort }
}

fn normalize_pick(pick: Option<SharedString>) -> Option<SharedString> {
	pick.filter(|value| !value.is_empty() && value.as_ref() != "default")
}

impl Feed {
	/// Ensures the active agent's model list and sticky defaults are loaded when entering Study or a
	/// Lesson, without repeating a listing that already succeeded or is in flight.
	pub(crate) fn ensure_agent_models(&mut self, cx: &mut Context<Self>) {
		if self.app.is_none() {
			return;
		}
		if self.models_cache.loaded_for.is_none() && self.models_cache.loading_for.is_none() {
			self.sync_agent_models(cx);
		}
	}

	/// Reads the active agent's health and sticky defaults, invalidating the cached model list if
	/// the agent switched or became unready, and loading the list once when ready.
	pub(crate) fn sync_agent_models(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.models_cache.read_defaults = bridge::read(cx, "agent-models-defaults", move || read_agent_defaults(&app), |feed, res, cx| {
			let read = match res {
				Ok(read) => read,
				Err(why) => {
					eprintln!("[feed] couldn't read agent defaults: {why}");
					return;
				}
			};
			let switched = feed.data.models.agent != Some(read.agent);
			let mut changed = switched;
			if switched {
				feed.data.models.agent = Some(read.agent);
				feed.data.models.models.clear();
				feed.models_cache.loaded_for = None;
				feed.models_cache.loading_for = None;
				feed.models_cache.list_gen = feed.models_cache.list_gen.wrapping_add(1);
				feed.models_cache.read_list = Task::ready(());
			}
			if feed.data.models.default_model != read.default_model {
				feed.data.models.default_model = read.default_model;
				changed = true;
			}
			if feed.data.models.default_effort != read.default_effort {
				feed.data.models.default_effort = read.default_effort;
				changed = true;
			}
			if !read.ready {
				if !feed.data.models.models.is_empty() || feed.models_cache.loaded_for.is_some() {
					feed.data.models.models.clear();
					feed.models_cache.loaded_for = None;
					feed.models_cache.loading_for = None;
					changed = true;
				}
			} else if feed.models_cache.loaded_for != Some(read.agent) && feed.models_cache.loading_for != Some(read.agent) {
				feed.load_agent_models(read.agent, cx);
			}
			if changed {
				feed.bump_models(cx);
			}
		});
	}

	fn load_agent_models(&mut self, agent: FolderAgent, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.models_cache.loading_for = Some(agent);
		self.models_cache.list_gen = self.models_cache.list_gen.wrapping_add(1);
		let generation = self.models_cache.list_gen;
		self.models_cache.read_list = bridge::run(cx, "agent-models-list", read_agent_models(app), move |feed, res, cx| {
			if feed.models_cache.list_gen != generation {
				return;
			}
			feed.models_cache.loading_for = None;
			match res {
				Ok(Ok(list)) if list.agent == agent => {
					if !list.models.is_empty() {
						feed.models_cache.loaded_for = Some(agent);
					}
					if feed.data.models.models != list.models {
						feed.data.models.models = list.models;
						feed.bump_models(cx);
					}
				}
				Ok(Ok(_)) => {}
				Ok(Err(err)) | Err(err) => eprintln!("[feed] couldn't load agent models: {err}"),
			}
		});
	}

	/// Keeps the in-memory sticky default model in sync after an open chat saves one.
	pub(crate) fn note_sticky_model(&mut self, model: Option<SharedString>, cx: &mut Context<Self>) {
		let model = normalize_pick(model);
		if self.data.models.default_model != model {
			self.data.models.default_model = model;
			self.bump_models(cx);
		}
	}

	/// Keeps the in-memory sticky default effort in sync after an open chat saves one.
	pub(crate) fn note_sticky_effort(&mut self, effort: Option<SharedString>, cx: &mut Context<Self>) {
		let effort = normalize_pick(effort);
		if self.data.models.default_effort != effort {
			self.data.models.default_effort = effort;
			self.bump_models(cx);
		}
	}

	/// Saves a sticky default model pick made before a session exists (Study's new session).
	pub(crate) fn pick_default_model(&mut self, model: Option<SharedString>, cx: &mut Context<Self>) {
		let model = normalize_pick(model);
		self.note_sticky_model(model.clone(), cx);
		let Some(app) = self.app.clone() else { return };
		self.models_cache.save_default_model = bridge::read(cx, "save-default-model", move || pick_agent_model(&app, model.as_deref()), |feed, res, cx| {
			if let Err(why) = res.and_then(|saved| saved) {
				eprintln!("[feed] couldn't save default model: {why}");
				feed.pick_not_saved("Couldn't change the model. Try again.", cx);
			}
		});
	}

	/// Saves a sticky default effort pick made before a session exists (Study's new session).
	pub(crate) fn pick_default_effort(&mut self, effort: Option<SharedString>, cx: &mut Context<Self>) {
		let effort = normalize_pick(effort);
		self.note_sticky_effort(effort.clone(), cx);
		let Some(app) = self.app.clone() else { return };
		self.models_cache.save_default_effort = bridge::read(cx, "save-default-effort", move || pick_agent_effort(&app, effort.as_deref()), |feed, res, cx| {
			if let Err(why) = res.and_then(|saved| saved) {
				eprintln!("[feed] couldn't save default effort: {why}");
				feed.pick_not_saved("Couldn't change the effort. Try again.", cx);
			}
		});
	}

	/// Puts the saved pick back on screen and has the window tell the learner.
	fn pick_not_saved(&mut self, words: &'static str, cx: &mut Context<Self>) {
		self.models_cache.pick_failure = Some(words.into());
		self.sync_agent_models(cx);
		cx.notify();
	}

	/// The words about a pick that was not saved, once.
	pub(crate) fn take_pick_failure(&mut self) -> Option<SharedString> {
		self.models_cache.pick_failure.take()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_models(&mut self, models: AgentModels, cx: &mut Context<Self>) {
		self.data.models = models;
		self.bump_models(cx);
	}
}
