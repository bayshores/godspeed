//! State for who the teacher is and how it starts, on Settings → Teacher: wraps the shared
//! `AgentSetupState` with the teacher's name, the godspeed folder picker, the per-agent custom
//! start command editor and the terminal command.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use gs_base::tasks;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::teacher_name;

use super::settings::picker::SettingsPicker;
use crate::bridge;
use crate::kit::agent_card::AgentSetupState;
use crate::kit::field::on_left;
use crate::kit::files_in::PICK_AGAIN;
use crate::os::terminal_command::CommandState;
use crate::records::settings_agent::{change_agent_folder, install_terminal_command, read_terminal_command, save_start_command, save_teacher_name};

/// Live state for the teacher's own half of Settings → Teacher.
pub(crate) struct SettingsTeacherPage {
	app: Option<Arc<gs_services::App>>,
	window: AnyWindowHandle,
	pub(crate) agent_setup: Entity<AgentSetupState>,
	pub(crate) teacher_name: SharedString,
	/// The Setup card is unfolded. Not kept: the tab opens with it folded.
	pub(crate) setup_open: bool,
	pub(crate) name_input: Entity<InputState>,
	pub(crate) command_input: Entity<InputState>,
	/// The agent whose start command is being changed: the typed command is saved for this one.
	pub(crate) changing_command: Option<FolderAgent>,
	/// Where the command that opens a chat in a terminal is.
	pub(crate) terminal_command: CommandState,
	/// The terminal command was copied since the page was opened.
	pub(crate) terminal_copied: bool,
	pub(crate) busy: bool,
	/// Why the typed name was not kept.
	pub(crate) name_error: Option<SharedString>,
	/// Why a Setup row's change was not kept.
	pub(crate) error: Option<SharedString>,
	_read: Option<Task<()>>,
	_command: Option<Task<()>>,
	_action: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

impl SettingsTeacherPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let initial_name = DEFAULT_TEACHER_NAME.to_owned();
		let agent_setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let agent_sub = cx.observe(&agent_setup, |this, setup, cx| {
			// The editor holds one agent's command, so it closes when another agent is picked.
			let agent = setup.read(cx).current_agent();
			if this.changing_command.is_some_and(|changing| changing != agent) {
				this.close_command_editor(cx);
			}
			cx.notify();
		});
		let name_clone = initial_name.clone();
		let name_input = cx.new(|cx| InputState::new(window, cx).default_value(name_clone).placeholder(DEFAULT_TEACHER_NAME));
		let command_input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. claude --model sonnet"));
		let name_sub = cx.subscribe_in(&name_input, window, |this, _, event: &InputEvent, window, cx| match event {
			InputEvent::Change => cx.notify(),
			InputEvent::PressEnter { .. } => this.save_name(window, cx),
			_ => {}
		});
		let name_left = on_left(&name_input, window, cx, Self::save_name);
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
			setup_open: false,
			name_input,
			command_input,
			changing_command: None,
			terminal_command: CommandState::Unavailable,
			terminal_copied: false,
			busy: false,
			name_error: None,
			error: None,
			_read: None,
			_command: None,
			_action: None,
			_subs: vec![agent_sub, name_sub, name_left, cmd_sub],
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
				move || teacher_name(&app)
			},
			move |this, res, cx| {
				if let Ok(name) = res {
					let prev = this.teacher_name.clone();
					this.teacher_name = name.clone().into();
					// Writing a field drops its selection, caret and undo, so a name read again unchanged
					// leaves it alone.
					if name.as_str() != prev.as_ref() && this.name_input.read(cx).value().trim() == prev.as_ref() {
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

	pub(crate) fn toggle_setup(&mut self, cx: &mut Context<Self>) {
		self.setup_open = !self.setup_open;
		if !self.setup_open {
			self.changing_command = None;
		}
		cx.notify();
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

	/// The name in the field, when it is not the saved one.
	fn new_name(&self, cx: &App) -> Option<String> {
		let typed = self.name_input.read(cx).value().trim().to_owned();
		(typed != self.teacher_name.as_ref()).then_some(typed)
	}

	/// Saves a name still being typed, before the app quits or its window closes.
	pub(crate) fn save_before_closing(&self, cx: &App) {
		let Some((app, name)) = self.app.as_ref().zip(self.new_name(cx)) else { return };
		if let Err(why) = save_teacher_name(app, &name) {
			eprintln!("[settings teacher] couldn't save the name before closing: {why}");
		}
	}

	/// Saves the typed teacher name when it changed.
	pub(crate) fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let Some((app, name)) = self.app.clone().zip(self.new_name(cx)) else { return };
		self.busy = true;
		self.name_error = None;
		cx.notify();
		let window_handle = window.window_handle();
		self._action = Some(bridge::read(
			cx,
			"save teacher name",
			move || save_teacher_name(&app, &name),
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
					Ok(Err(err)) | Err(err) => this.name_error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn open_command_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let setup = self.agent_setup.read(cx);
		let agent = setup.current_agent();
		let current = setup.folder.as_ref().and_then(|f| f.start_command(agent)).unwrap_or_default().to_owned();
		self.command_input.update(cx, |input, cx| input.set_value(current, window, cx));
		self.changing_command = Some(agent);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn close_command_editor(&mut self, cx: &mut Context<Self>) {
		self.changing_command = None;
		self.error = None;
		cx.notify();
	}

	/// Closes the inline custom start command editor if it is open.
	pub(crate) fn escape(&mut self, cx: &mut Context<Self>) -> bool {
		if self.changing_command.is_none() {
			return false;
		}
		self.close_command_editor(cx);
		true
	}

	/// Saves the typed custom start command for the agent it was opened for (or clears it when blank).
	pub(crate) fn save_command(&mut self, command_override: Option<String>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let (Some(app), Some(agent)) = (self.app.clone(), self.changing_command) else { return };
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
						this.changing_command = None;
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
		let Some(app) = self.app.clone() else { return };
		SettingsPicker {
			prompt: "Choose godspeed folder",
			file: false,
			land: |page: &mut Self, folder, cx| page.land_picked_folder(folder.to_string_lossy().into_owned(), cx),
			error: |page| &mut page.error,
			save: |app, folder| tasks::spawn_blocking("change agent folder", move || change_agent_folder(&app, &folder.to_string_lossy()).map(drop)),
		}
		.open(app, cx);
	}

	/// The folder chosen in the picker. One chosen while another change runs is not taken, and the
	/// page says so.
	pub(crate) fn land_picked_folder(&mut self, folder: String, cx: &mut Context<Self>) {
		if self.busy {
			self.error = Some(PICK_AGAIN.into());
			cx.notify();
			return;
		}
		self.change_folder(folder, cx);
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
		self.setup_open |= open;
		self.changing_command = open.then(|| self.agent_setup.read(cx).current_agent());
		self.command_input.update(cx, |input, cx| input.set_value(draft.to_owned(), window, cx));
		cx.notify();
	}
}
