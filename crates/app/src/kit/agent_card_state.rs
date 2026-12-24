//! Live state entity (`AgentSetupState`) for the shared Quiet agent card and compact agent card.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use gs_base::events::{Event, EventKind};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::Json;

use crate::bridge;
use crate::records::settings_agent::{
	AgentFolderView, AgentHealthView, AgentUpdateState, cancel_agent_login, parse_update, pick_folder_agent, read_agent_folder, read_agent_health, send_agent_login_code, start_agent_login,
	start_agent_update, trigger_health_check,
};

/// Shared live state for agent setup checks, browser login, and updates.
pub(crate) struct AgentSetupState {
	app: Option<Arc<gs_services::App>>,
	active: bool,
	pub(crate) health: Option<AgentHealthView>,
	pub(crate) folder: Option<AgentFolderView>,
	pub(crate) update: Option<AgentUpdateState>,
	update_agent: Option<FolderAgent>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) copied: bool,
	pub(crate) code_input: Entity<InputState>,
	read_gen: u64,
	health_gen: u64,
	_events: Option<Task<()>>,
	_read: Option<Task<()>>,
	_health_read: Option<Task<()>>,
	_action: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

/// Resolves the next `update` banner state when a health snapshot arrives: uses the server's
/// `view.update` when present, otherwise keeps a transient `"done"` event only while the same
/// agent's post-update health check is still running.
fn resolve_update_state(
	prev: Option<&AgentUpdateState>,
	prev_agent: Option<FolderAgent>,
	view: &AgentHealthView,
) -> (Option<AgentUpdateState>, Option<FolderAgent>) {
	if let Some(u) = &view.update {
		return (Some(u.clone()), Some(view.agent));
	}
	if view.checking && prev_agent == Some(view.agent) && prev.is_some_and(|u| u.state == "done") {
		return (prev.cloned(), prev_agent);
	}
	(None, None)
}

/// The update an `agent-update` event tells, when it is the picked agent's. Another agent's update
/// may still run after the learner picked this one, and must not show on this one's card.
fn told_update(payload: &Json, picked: FolderAgent) -> Option<AgentUpdateState> {
	parse_update(payload).filter(|_| payload["agent"].as_str() == Some(picked.name()))
}

impl AgentSetupState {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let mut state = Self::new_deferred(app, window, cx);
		state.set_active(true, cx);
		state
	}

	/// Creates `AgentSetupState` without subscribing or loading until `set_active(true, cx)` is called.
	pub(crate) fn new_deferred(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let code_input = cx.new(|cx| InputState::new(window, cx).placeholder("Paste the code from your browser"));
		let code_sub = cx.subscribe_in(&code_input, window, |this, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.send_code(window, cx);
			}
		});
		Self {
			app,
			active: false,
			health: None,
			folder: None,
			update: None,
			update_agent: None,
			busy: false,
			error: None,
			copied: false,
			code_input,
			read_gen: 0,
			health_gen: 0,
			_events: None,
			_read: None,
			_health_read: None,
			_action: None,
			_subs: vec![code_sub],
		}
	}

	/// Enables or pauses background agent-health/update subscriptions and cancels idle reads when hidden.
	pub(crate) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
		if self.active == active {
			return;
		}
		self.active = active;
		if active {
			self._events = self.app.as_ref().map(|svc| {
				bridge::on_event(&svc.events, &[EventKind::AgentHealth, EventKind::AgentUpdate], cx, Self::handle_event)
			});
			self.reload(cx);
		} else {
			self._events = None;
			self._read = None;
			self._health_read = None;
		}
	}

	fn handle_event(&mut self, event: Event, cx: &mut Context<Self>) {
		if !self.active {
			return;
		}
		match event.kind {
			EventKind::AgentHealth => self.refresh_health(cx),
			EventKind::AgentUpdate => {
				let agent = self.current_agent();
				if let Some(u) = told_update(&event.payload, agent) {
					self.update = Some(u);
					self.update_agent = Some(agent);
					cx.notify();
				}
			}
			_ => {}
		}
	}

	/// Re-reads the live health view when `EventKind::AgentHealth` signals a status change.
	pub(crate) fn refresh_health(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.health_gen = self.health_gen.wrapping_add(1);
		let token = self.health_gen;
		self._health_read = Some(bridge::read(cx, "refresh agent health", move || read_agent_health(&app), move |this, res, cx| {
			if this.health_gen != token {
				return;
			}
			match res {
				Ok(view) => this.take_health(view),
				Err(err) => eprintln!("[agent-card] couldn't refresh health: {err}"),
			}
			cx.notify();
		}));
	}

	/// What a check of the agent found.
	pub(crate) fn take_health(&mut self, view: AgentHealthView) {
		// What went wrong while the agent could not run is over once it can.
		if self.cannot_run() && view.failing.is_none() {
			self.error = None;
		}
		(self.update, self.update_agent) = resolve_update_state(self.update.as_ref(), self.update_agent, &view);
		self.health = Some(view);
	}

	/// Current agent chosen for the folder, defaulting to Claude Code before reads land.
	pub(crate) fn current_agent(&self) -> FolderAgent {
		self.health.as_ref().map(|h| h.agent).or_else(|| self.folder.as_ref().and_then(|f| f.picked_agent)).unwrap_or(FolderAgent::Claude)
	}

	/// Whether the last check found that the agent cannot run, so its compact card has something to say.
	pub(crate) fn cannot_run(&self) -> bool {
		self.health.as_ref().is_some_and(|health| health.failing.is_some())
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
		self._read = Some(bridge::read(cx, "load agent setup", move || (read_agent_health(&app), read_agent_folder(&app)), move |this, res, cx| {
			if this.read_gen != token {
				return;
			}
			match res {
				Ok((health, folder)) => {
					this.take_health(health);
					this.folder = Some(folder);
					this.error = None;
				}
				Err(err) => this.error = Some(err.into()),
			}
			cx.notify();
		}));
	}

	pub(crate) fn pick_agent(&mut self, agent: FolderAgent, cx: &mut Context<Self>) {
		if self.busy || self.current_agent() == agent {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		self.copied = false;
		cx.notify();
		self._action = Some(bridge::read(cx, "pick agent", move || Ok::<_, String>((pick_folder_agent(&app, agent)?, read_agent_health(&app))), |this, res, cx| {
			this.busy = false;
			match res.and_then(|picked| picked) {
				Ok((folder, health)) => {
					this.folder = Some(folder);
					this.take_health(health);
				}
				Err(err) => this.error = Some(err.into()),
			}
			cx.notify();
		}));
	}

	pub(crate) fn check_again(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::read(cx, "check agent health", move || trigger_health_check(&app), |this, res, cx| {
			this.busy = false;
			match res {
				Ok(health) => this.take_health(health),
				Err(err) => this.error = Some(err.into()),
			}
			cx.notify();
		}));
	}

	pub(crate) fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
		self.error = crate::os::open::open_external_url(url).err().map(SharedString::from);
		cx.notify();
	}

	pub(crate) fn start_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		// A code works only for the sign-in whose page showed it.
		self.code_input.update(cx, |input, cx| input.set_value("", window, cx));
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
					Ok(Ok(url)) => {
						if let Err(err) = crate::os::open::open_external_url(&url) {
							this.error = Some(err.into());
						}
					}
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
		// A code broken over two lines is pasted with a space in it, and no code holds one.
		let code: String = self.code_input.read(cx).value().split_whitespace().collect();
		if code.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let window_handle = window.window_handle();
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"send login code",
			async move { send_agent_login_code(app, code).await },
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(())) => {
						let _ = window_handle.update(cx, |_, window, cx| {
							this.code_input.update(cx, |input, cx| input.set_value("", window, cx));
						});
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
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
					Ok(Ok(Some(u))) => {
						this.update = Some(u);
						this.update_agent = Some(this.current_agent());
					}
					Ok(Ok(None)) => {}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	/// The run command was put on the clipboard.
	pub(crate) fn mark_copied(&mut self, cx: &mut Context<Self>) {
		self.copied = true;
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		health: Option<AgentHealthView>,
		folder: Option<AgentFolderView>,
		update: Option<AgentUpdateState>,
		cx: &mut Context<Self>,
	) {
		self.update_agent = health.as_ref().map(|h| h.agent);
		self.health = health;
		self.folder = folder;
		self.update = update;
		self.busy = false;
		self.error = None;
		cx.notify();
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn view(agent: FolderAgent, checking: bool, update: Option<AgentUpdateState>) -> AgentHealthView {
		AgentHealthView { agent, checking, own_command: false, checks: Vec::new(), failing: None, login: None, update }
	}

	#[test]
	fn only_the_picked_agents_update_is_taken_from_an_event() {
		for state in ["running", "failed", "done"] {
			let told = json!({ "state": state, "line": "Downloading…", "command": "claude update", "agent": "claude" });
			assert_eq!(told_update(&told, FolderAgent::Codex), None, "Claude Code's {state} update on Codex's card");
			assert_eq!(told_update(&told, FolderAgent::Claude).map(|update| update.state).as_deref(), Some(state));
		}
	}

	#[test]
	fn resolve_update_state_clears_stale_running_failed_and_settled_done() {
		let running = AgentUpdateState { state: "running".to_owned(), line: None, command: String::new(), link: None };
		let done = AgentUpdateState { state: "done".to_owned(), line: None, command: String::new(), link: None };

		assert_eq!(resolve_update_state(Some(&running), Some(FolderAgent::Claude), &view(FolderAgent::Claude, false, None)), (None, None));
		assert_eq!(
			resolve_update_state(Some(&done), Some(FolderAgent::Claude), &view(FolderAgent::Claude, true, None)),
			(Some(done.clone()), Some(FolderAgent::Claude)),
			"transient done stays while post-update check is still settling for the same agent"
		);
		assert_eq!(resolve_update_state(Some(&done), Some(FolderAgent::Claude), &view(FolderAgent::Claude, false, None)), (None, None));
		assert_eq!(resolve_update_state(Some(&done), Some(FolderAgent::Claude), &view(FolderAgent::Codex, true, None)), (None, None));
	}
}
