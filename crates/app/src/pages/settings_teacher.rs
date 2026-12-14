//! Settings → Teacher page state: wraps the shared `AgentSetupState` with teacher name,
//! godspeed folder picker, per-agent custom start command editor, and the terminal command.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_json::json;
use gs_services::app::{agent_use_own_tools, teacher_name};

use crate::bridge;
use crate::kit::agent_card::AgentSetupState;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::os::terminal_command::CommandState;
use crate::records::settings_agent::{change_agent_folder, install_terminal_command, read_terminal_command, save_agent_patch, save_start_command, save_teacher_name};

/// Live state for Settings → Teacher.
pub(crate) struct SettingsTeacherPage {
	app: Option<Arc<gs_services::App>>,
	window: AnyWindowHandle,
	pub(crate) agent_setup: Entity<AgentSetupState>,
	pub(crate) teacher_name: SharedString,
	pub(crate) use_own_tools: bool,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) command_input: Entity<InputState>,
	pub(crate) changing_command: bool,
	/// Where the command that opens a chat in a terminal is.
	pub(crate) terminal_command: CommandState,
	/// The terminal command was copied since the page was opened.
	pub(crate) terminal_copied: bool,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	_read: Option<Task<()>>,
	_command: Option<Task<()>>,
	_action: Option<Task<()>>,
	_picker: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

impl SettingsTeacherPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let initial_name = DEFAULT_TEACHER_NAME.to_owned();
		let agent_setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let agent_sub = cx.observe(&agent_setup, |_, _, cx| cx.notify());
		let name_clone = initial_name.clone();
		let name_input = cx.new(|cx| InputState::new(window, cx).default_value(name_clone).placeholder(DEFAULT_TEACHER_NAME));
		let command_input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. claude --model sonnet"));
		let name_sub = cx.subscribe_in(&name_input, window, |this, _, event: &InputEvent, window, cx| match event {
			InputEvent::Change => cx.notify(),
			// Kept on Return or on leaving the field, when it changed.
			InputEvent::PressEnter { .. } | InputEvent::Blur if this.name_input.read(cx).value().trim() != this.teacher_name.as_ref() => this.save_name(window, cx),
			_ => {}
		});
		let cmd_sub = cx.subscribe(&command_input, |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.save_command(None, cx);
			}
		});
		Self {
			app,
			window: window.window_handle(),
			agent_setup,
			teacher_name: initial_name.into(),
			use_own_tools: true,
			name_input,
			command_input,
			changing_command: false,
			terminal_command: CommandState::Unavailable,
			terminal_copied: false,
			busy: false,
			error: None,
			_read: None,
			_command: None,
			_action: None,
			_picker: None,
			_subs: vec![agent_sub, name_sub, cmd_sub],
		}
	}

	pub(crate) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
		self.agent_setup.update(cx, |setup, cx| setup.set_active(active, cx));
		if active {
			self.refresh_teacher_name(cx);
		} else {
			self._read = None;
			self._command = None;
			self.terminal_copied = false;
		}
	}

	/// The installed terminal command was put on the clipboard.
	pub(crate) fn mark_terminal_copied(&mut self, cx: &mut Context<Self>) {
		self.terminal_copied = true;
		cx.notify();
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		self.refresh_teacher_name(cx);
		self.agent_setup.update(cx, AgentSetupState::reload);
	}

	pub(crate) fn refresh_teacher_name(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let window_handle = self.window;
		self._read = Some(bridge::read(
			cx,
			"read teacher settings",
			{
				let app = app.clone();
				move || (teacher_name(&app), agent_use_own_tools(&app))
			},
			move |this, res, cx| {
				if let Ok((name, use_own_tools)) = res {
					let prev = this.teacher_name.clone();
					this.teacher_name = name.clone().into();
					this.use_own_tools = use_own_tools;
					if this.name_input.read(cx).value().trim() == prev.as_ref() {
						let _ = window_handle.update(cx, |_, window, cx| {
							this.name_input.update(cx, |input, cx| input.set_value(name, window, cx));
						});
					}
					cx.notify();
				}
			},
		));
		// Its own read: the first one of a run waits for the learner's shell to answer.
		self._command = Some(bridge::run(cx, "read terminal command", read_terminal_command(app), |this, res, cx| match res {
			Ok(Ok(command)) => {
				this.terminal_command = command;
				cx.notify();
			}
			Ok(Err(err)) | Err(err) => eprintln!("[settings teacher] the terminal command could not be read: {err}"),
		}));
	}

	/// Toggles loading the learner's own agent skills, plugins, and MCP servers in lessons and chats.
	pub(crate) fn toggle_own_tools(&mut self, on: bool, cx: &mut Context<Self>) {
		let prev = self.use_own_tools;
		self.use_own_tools = on;
		self.error = None;
		cx.notify();
		let Some(app) = self.app.clone() else { return };
		self._action = Some(bridge::read(
			cx,
			"save own tools setting",
			move || save_agent_patch(&app, &json!({ "useOwnTools": on })),
			move |this, res, cx| {
				if let Ok(Err(err)) | Err(err) = res {
					this.use_own_tools = prev;
					this.error = Some(err.into());
					cx.notify();
				}
			},
		));
	}

	/// Puts the terminal command on the learner's command path.
	pub(crate) fn install_terminal_command(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"install terminal command",
			install_terminal_command(app),
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(command)) => this.terminal_command = command,
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	/// Saves the typed teacher name (blank resets to the default teacher name).
	pub(crate) fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let raw = self.name_input.read(cx).value().trim().to_owned();
		let next = (!raw.is_empty()).then_some(raw);
		self.busy = true;
		self.error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._action = Some(bridge::read(
			cx,
			"save teacher name",
			move || save_teacher_name(&app, next.as_deref()),
			move |this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(saved)) => {
						let display = if saved.is_empty() { DEFAULT_TEACHER_NAME.to_owned() } else { saved };
						this.teacher_name = display.clone().into();
						let _ = window_handle.update(cx, |_, window, cx| {
							this.name_input.update(cx, |input, cx| input.set_value(display, window, cx));
						});
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn open_command_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let current = {
			let setup = self.agent_setup.read(cx);
			let agent = setup.current_agent();
			setup.folder.as_ref().and_then(|f| f.start_command(agent)).unwrap_or_default().to_owned()
		};
		self.command_input.update(cx, |input, cx| input.set_value(current, window, cx));
		self.changing_command = true;
		self.error = None;
		cx.notify();
	}

	pub(crate) fn close_command_editor(&mut self, cx: &mut Context<Self>) {
		self.changing_command = false;
		self.error = None;
		cx.notify();
	}

	/// Closes the inline custom start command editor if it is open.
	pub(crate) fn escape(&mut self, cx: &mut Context<Self>) -> bool {
		if !self.changing_command {
			return false;
		}
		self.close_command_editor(cx);
		true
	}

	/// Saves the typed custom start command for the active agent (or clears it when blank).
	pub(crate) fn save_command(&mut self, command_override: Option<String>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let agent = self.agent_setup.read(cx).current_agent();
		let command = command_override.unwrap_or_else(|| self.command_input.read(cx).value().trim().to_owned());
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"save start command",
			move || save_start_command(&app, agent, &command),
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(folder)) => {
						this.changing_command = false;
						this.agent_setup.update(cx, |setup, cx| setup.apply_folder(folder, cx));
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	/// Opens the native folder picker and moves godspeed's folder to the chosen directory.
	pub(crate) fn pick_folder_dialog(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let entity = cx.entity().downgrade();
		self._picker = Some(pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Choose godspeed folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(first) = paths.into_iter().next() {
					let path = first.to_string_lossy().into_owned();
					let _ = entity.update(cx, |this, cx| this.change_folder(path, cx));
				}
			}),
			cx,
		));
	}

	/// Points godspeed's agent folder to `folder` via `set_up_agent_folder`.
	pub(crate) fn change_folder(&mut self, folder: String, cx: &mut Context<Self>) {
		if self.busy || folder.trim().is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"change agent folder",
			move || change_agent_folder(&app, &folder),
			|this, res, cx| {
				this.busy = false;
				match res {
					Ok(Ok(view)) => this.agent_setup.update(cx, |setup, cx| setup.apply_folder(view, cx)),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_terminal_command(&mut self, command: CommandState, cx: &mut Context<Self>) {
		self.terminal_command = command;
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_command_editor_open(&mut self, open: bool, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
		self.changing_command = open;
		self.command_input.update(cx, |input, cx| input.set_value(draft.to_owned(), window, cx));
		cx.notify();
	}
}
