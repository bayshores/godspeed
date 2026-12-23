//! The active agent's model list and sticky defaults held on `Feed`. Each agent's list is loaded the
//! first time that agent is ready and remembered until it can no longer run, so going back to an
//! agent shows its models at once.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_models::Model;
use gs_services::workspace::{chat_effort_view, chat_model_view};

use super::feed::Feed;
use crate::bridge;
use crate::derive::settings_agent::agent_ready;
use crate::records::settings_agent::{pick_agent_effort, pick_agent_model, read_agent_folder, read_agent_health, read_agent_models};

/// The active agent's model list as far as it is known.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum ModelList {
	/// The agent cannot run, or has not been read yet.
	#[default]
	Off,
	/// The agent is being checked or asked for its models.
	Loading,
	Ready(Rc<[Model]>),
	/// The agent runs but gave no models.
	Failed,
}

impl ModelList {
	/// The models to pick from: none until they are ready.
	pub(crate) fn models(&self) -> &[Model] {
		match self {
			ModelList::Ready(models) => models,
			ModelList::Off | ModelList::Loading | ModelList::Failed => &[],
		}
	}
}

/// The active agent's listed models and sticky defaults from `agent-folder.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AgentModels {
	pub(crate) agent: Option<FolderAgent>,
	pub(crate) list: ModelList,
	pub(crate) default_model: Option<SharedString>,
	pub(crate) default_effort: Option<SharedString>,
}

/// What a model list was asked of: the agent, and the learner's own start command for it, as
/// another command can be another version with other models.
#[derive(Clone, PartialEq)]
struct Source {
	agent: FolderAgent,
	command: Option<String>,
}

/// The lists loaded so far and the one being loaded, so repeated health events or page switches
/// never spawn duplicate model-list calls.
pub(super) struct ModelsCache {
	known: Vec<(Source, Rc<[Model]>)>,
	loading: Option<Source>,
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
			known: Vec::new(),
			loading: None,
			read_defaults: Task::ready(()),
			read_list: Task::ready(()),
			save_default_model: Task::ready(()),
			save_default_effort: Task::ready(()),
			pick_failure: None,
		}
	}

	/// Lets go of the list being loaded, whose answer then never lands.
	fn stop_loading(&mut self) {
		self.loading = None;
		self.read_list = Task::ready(());
	}
}

/// Reads the resolved model and effort for any saved Study chat or lesson.
pub(crate) fn read_chat_picks(app: &Arc<gs_services::App>, chat_id: &str) -> Option<(Option<SharedString>, Option<SharedString>)> {
	let raw = app.stores.chats.get_chat(chat_id)?;
	Some((chat_model_view(app, &raw).map(SharedString::from), chat_effort_view(app, &raw).map(SharedString::from)))
}

struct AgentDefaultsRead {
	source: Source,
	ready: bool,
	/// The last check found that the agent cannot run.
	failing: bool,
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
	let source = Source { agent, command: folder.start_command(agent).map(str::to_owned) };
	AgentDefaultsRead { source, ready, failing: health.failing.is_some(), default_model, default_effort }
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
		if !matches!(self.data.models.list, ModelList::Ready(_)) && self.models_cache.loading.is_none() {
			self.sync_agent_models(cx);
		}
	}

	/// Reads the active agent's health and sticky defaults, and shows its remembered model list or
	/// loads it once the agent is ready.
	pub(crate) fn sync_agent_models(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.models_cache.read_defaults = bridge::read(cx, "agent-models-defaults", move || read_agent_defaults(&app), |feed, res, cx| {
			let read = match res {
				Ok(read) => read,
				Err(why) => {
					eprintln!("[feed] couldn't read agent defaults: {why}");
					// With no list on its way either, nothing would end the wait.
					if feed.data.models.list == ModelList::Loading && feed.models_cache.loading.is_none() {
						feed.show_models(AgentModels { list: ModelList::Failed, ..feed.data.models.clone() }, cx);
					}
					return;
				}
			};
			let agent = Some(read.source.agent);
			let list = feed.list_of(read.source, read.ready, read.failing, cx);
			feed.show_models(AgentModels { agent, list, default_model: read.default_model, default_effort: read.default_effort }, cx);
		});
	}

	fn show_models(&mut self, models: AgentModels, cx: &mut Context<Self>) {
		if self.data.models != models {
			self.data.models = models;
			self.bump_models(cx);
		}
	}

	/// The list to show for `source`, which starts loading when it is not known yet.
	fn list_of(&mut self, source: Source, ready: bool, failing: bool, cx: &mut Context<Self>) -> ModelList {
		let cache = &mut self.models_cache;
		if failing {
			// What is fixed next, an update or another account, can bring other models.
			cache.known.retain(|(known, _)| known.agent != source.agent);
			cache.stop_loading();
			return ModelList::Off;
		}
		if let Some((_, models)) = cache.known.iter().find(|(known, _)| *known == source) {
			let models = models.clone();
			cache.stop_loading();
			return ModelList::Ready(models);
		}
		if cache.loading.as_ref() != Some(&source) {
			cache.stop_loading();
			if ready {
				self.load_agent_models(source, cx);
			}
		}
		ModelList::Loading
	}

	fn load_agent_models(&mut self, source: Source, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.models_cache.loading = Some(source.clone());
		self.models_cache.read_list = bridge::run(cx, "agent-models-list", read_agent_models(app), move |feed, res, cx| {
			feed.models_cache.loading = None;
			let list = match res.and_then(|listed| listed) {
				// The learner switched as the list was asked for, so it is another agent's.
				Ok(listed) if listed.agent != source.agent => return feed.sync_agent_models(cx),
				Ok(listed) if !listed.models.is_empty() => {
					let models: Rc<[Model]> = listed.models.into();
					feed.models_cache.known.retain(|(known, _)| known.agent != source.agent);
					feed.models_cache.known.push((source, models.clone()));
					ModelList::Ready(models)
				}
				Ok(_) => {
					eprintln!("[feed] {} listed no models", source.agent.name());
					ModelList::Failed
				}
				Err(err) => {
					eprintln!("[feed] couldn't load agent models: {err}");
					ModelList::Failed
				}
			};
			feed.show_models(AgentModels { list, ..feed.data.models.clone() }, cx);
		});
	}

	/// Asks the active agent for its models again after it gave none.
	pub(crate) fn reload_agent_models(&mut self, cx: &mut Context<Self>) {
		self.show_models(AgentModels { list: ModelList::Loading, ..self.data.models.clone() }, cx);
		self.sync_agent_models(cx);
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
