//! Live state entity (`AgentSetupState`) for the shared Quiet `AgentCard` and `AgentCompact`.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, ClipboardItem, Context, Entity, SharedString, Subscription, Task, Window};
use gs_base::events::EventKind;
use gs_core::spaces::agent_folder::FolderAgent;

use crate::bridge;
use crate::derive::settings_agent::agent_ready;
use crate::records::settings_agent::{
	AgentFolderView, AgentHealthView, AgentModelsList, AgentUpdateState, cancel_agent_login, parse_update, pick_agent_model, pick_folder_agent, read_agent_folder,
	read_agent_health, read_agent_models, send_agent_login_code, start_agent_login, start_agent_update, trigger_health_check,
};

/// Shared live state for agent setup checks, browser login, updates, and model selection.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by Settings Teacher and Onboarding; verified in layout_check::screens_settings_agent"))]
pub(crate) struct AgentSetupState {
	app: Option<Arc<gs_services::App>>,
	pub(crate) health: Option<AgentHealthView>,
	pub(crate) folder: Option<AgentFolderView>,
	pub(crate) models: Option<AgentModelsList>,
	pub(crate) update: Option<AgentUpdateState>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) copied: bool,
	pub(crate) code_input: Entity<InputState>,
	read_gen: u64,
	health_gen: u64,
	_events: Option<Task<()>>,
	_read: Option<Task<()>>,
	_health_read: Option<Task<()>>,
	_models_read: Option<Task<()>>,
	_action: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by Settings Teacher and Onboarding; verified in layout_check::screens_settings_agent"))]
impl AgentSetupState {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let code_input = cx.new(|cx| InputState::new(window, cx).placeholder("Paste the code from your browser"));
		let code_sub = cx.subscribe_in(&code_input, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.send_code(window, cx);
			}
		});
		let events = app.as_ref().map(|svc| {
			bridge::on_event(&svc.events, &[EventKind::AgentHealth, EventKind::AgentUpdate], cx, |this, event, cx| match event.kind {
				EventKind::AgentHealth => this.refresh_health(cx),
				EventKind::AgentUpdate => {
					if let Some(u) = parse_update(&event.payload) {
						this.update = Some(u);
						cx.notify();
					}
				}
				_ => {}
			})
		});
		let mut state = Self {
			app,
			health: None,
			folder: None,
			models: None,
			update: None,
			busy: false,
			error: None,
			copied: false,
			code_input,
			read_gen: 0,
			health_gen: 0,
			_events: events,
			_read: None,
			_health_read: None,
			_models_read: None,
			_action: None,
			_subs: vec![code_sub],
		};
		state.reload(cx);
		state
	}

	/// Re-reads the live health view when `EventKind::AgentHealth` signals a status change.
	pub(crate) fn refresh_health(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.health_gen = self.health_gen.wrapping_add(1);
		let token = self.health_gen;
		self._health_read = Some(bridge::run(
			cx,
			"refresh agent health",
			async move { read_agent_health(app).await },
			move |this, res, cx| {
				if this.health_gen != token {
					return;
				}
				match res {
					Ok(Ok(view)) => {
						let ready = agent_ready(Some(&view));
						this.update = view.update.clone().or(this.update.take());
						this.health = Some(view);
						if ready {
							this.load_models(cx);
						}
					}
					Ok(Err(err)) | Err(err) => eprintln!("[agent-card] couldn't refresh health: {err}"),
				}
				cx.notify();
			},
		));
	}

	/// Current agent chosen for the folder, defaulting to Claude Code before reads land.
	pub(crate) fn current_agent(&self) -> FolderAgent {
		self.health.as_ref().map(|h| h.agent).or_else(|| self.folder.as_ref().and_then(|f| f.picked_agent)).unwrap_or(FolderAgent::Claude)
	}

	/// Applies an updated folder view saved by the Teacher section (folder path or start command).
	pub(crate) fn apply_folder(&mut self, folder: AgentFolderView, cx: &mut Context<Self>) {
		self.folder = Some(folder);
		cx.notify();
	}

	/// Reloads health and folder views from `gs_services`.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.read_gen = self.read_gen.wrapping_add(1);
		let token = self.read_gen;
		self._read = Some(bridge::run(
			cx,
			"load agent setup",
			async move {
				let health = read_agent_health(app.clone()).await;
				let folder = read_agent_folder(app).await;
				(health, folder)
			},
			move |this, res, cx| {
				if this.read_gen != token {
					return;
				}
				match res {
					Ok((Ok(health), Ok(folder))) => {
						let ready = agent_ready(Some(&health));
						this.update = health.update.clone().or(this.update.take());
						this.health = Some(health);
						this.folder = Some(folder);
						this.error = None;
						if ready {
							this.load_models(cx);
						}
					}
					Ok((Err(err), _)) | Ok((_, Err(err))) | Err(err) => {
						this.error = Some(err.into());
					}
				}
				cx.notify();
			},
		));
	}

	fn load_models(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let expected = self.current_agent();
		self._models_read = Some(bridge::run(
			cx,
			"load agent models",
			async move { read_agent_models(app).await },
			move |this, res, cx| {
				if this.current_agent() != expected {
					return;
				}
				match res {
					Ok(Ok(list)) => this.models = Some(list),
					Ok(Err(err)) | Err(err) => eprintln!("[agent-card] couldn't load models: {err}"),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn pick_agent(&mut self, agent: FolderAgent, cx: &mut Context<Self>) {
		if self.busy || self.current_agent() == agent {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		self.models = None;
		self.copied = false;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"pick agent",
			async move {
				let folder = pick_folder_agent(app.clone(), agent).await?;
				let health = read_agent_health(app).await?;
				Ok::<_, String>((folder, health))
			},
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok((folder, health))) => {
						let ready = agent_ready(Some(&health));
						this.folder = Some(folder);
						this.update = health.update.clone();
						this.health = Some(health);
						if ready {
							this.load_models(cx);
						}
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn pick_model(&mut self, model: Option<String>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let agent = self.current_agent();
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"pick agent model",
			async move { pick_agent_model(app, agent, model).await },
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(folder)) => this.folder = Some(folder),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn check_again(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"check agent health",
			async move { trigger_health_check(app).await },
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(health)) => this.health = Some(health),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn start_login(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"start agent login",
			async move { start_agent_login(app).await },
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(url)) => cx.open_url(&url),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let code = self.code_input.read(cx).value().trim().to_owned();
		if code.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		self.code_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"send login code",
			async move { send_agent_login_code(app, code).await },
			|this, res, cx| {
				this.busy = false;
				if let Ok(Err(err)) | Err(err) = res {
					this.error = Some(err.into());
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn cancel_login(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"cancel agent login",
			async move { cancel_agent_login(app).await },
			|this, res, cx| {
				this.busy = false;
				if let Ok(Err(err)) | Err(err) = res {
					this.error = Some(err.into());
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn start_update(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		self.copied = false;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"start agent update",
			async move { start_agent_update(app).await },
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(Some(u))) => this.update = Some(u),
					Ok(Ok(None)) => {}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn copy_command(&mut self, command: String, cx: &mut Context<Self>) {
		cx.write_to_clipboard(ClipboardItem::new_string(command));
		self.copied = true;
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		health: Option<AgentHealthView>,
		folder: Option<AgentFolderView>,
		models: Option<AgentModelsList>,
		update: Option<AgentUpdateState>,
		cx: &mut Context<Self>,
	) {
		self.health = health;
		self.folder = folder;
		self.models = models;
		self.update = update;
		self.busy = false;
		self.error = None;
		cx.notify();
	}
}
