//! Settings → Plugins page state: installed plugins list, manifest-driven setting values,
//! catalog listing, folder/catalog install, updates, and removal.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_json::Json;
use gs_services::app::teacher_name;

use crate::bridge;
use crate::kit::files_in::{PICK_AGAIN, PickOptions, pick_paths};
use crate::records::Read;
use crate::records::files_ops::reveal_or_open_path;
use crate::records::settings_plugins::{
	InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, PluginSettingKind, change_plugin_state, install_folder_plugin, install_listed_plugin, read_installed_plugins,
	read_listed_plugins, remove_installed_plugin,
};

/// Live state for Settings → Plugins.
pub(crate) struct SettingsPluginsPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) teacher_name: SharedString,
	pub(crate) plugins: Read<Vec<InstalledPluginRecord>>,
	pub(crate) listed: Read<Vec<ListedPluginRecord>>,
	pub(crate) picked_id: Option<String>,
	pub(crate) show_add: bool,
	pub(crate) asking_remove: bool,
	/// The plugin whose switch or setting is being saved, or that is being removed.
	pub(crate) busy: Option<String>,
	/// The plugin being installed or updated, or "folder". A download can take minutes, so it
	/// leaves the installed plugins free to change.
	pub(crate) installing: Option<String>,
	pub(crate) error: Option<SharedString>,
	/// The install that failed, by the name `installing` had for it, and why.
	install_error: Option<(String, SharedString)>,
	pub(crate) text_inputs: HashMap<(String, String), Entity<InputState>>,
	input_subs: HashMap<(String, String), Subscription>,
	read_gen: u64,
	listed_gen: u64,
	_read: Option<Task<()>>,
	_listed_read: Option<Task<()>>,
	_action: Option<Task<()>>,
	_install: Option<Task<()>>,
	_picker: Option<Task<()>>,
}

impl SettingsPluginsPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, _cx: &mut Context<Self>) -> Self {
		Self {
			app,
			teacher_name: DEFAULT_TEACHER_NAME.into(),
			plugins: Read::Waiting { since: Instant::now() },
			listed: Read::Waiting { since: Instant::now() },
			picked_id: None,
			show_add: false,
			asking_remove: false,
			busy: None,
			installing: None,
			error: None,
			install_error: None,
			text_inputs: HashMap::new(),
			input_subs: HashMap::new(),
			read_gen: 0,
			listed_gen: 0,
			_read: None,
			_listed_read: None,
			_action: None,
			_install: None,
			_picker: None,
		}
	}

	/// Reloads both local installed plugins and the remote catalog independently so slow/offline
	/// catalog fetches never block rendering installed plugins.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		self.reload_installed(cx);
		self.reload_listed(cx);
	}

	pub(crate) fn reload_installed(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.read_gen = self.read_gen.wrapping_add(1);
		let token = self.read_gen;
		self._read = Some(bridge::read(
			cx,
			"load plugins",
			move || (read_installed_plugins(&app), teacher_name(&app)),
			move |this, res, cx| {
				if this.read_gen != token {
					return;
				}
				match res {
					Ok((Ok(items), name)) => {
						this.teacher_name = name.into();
						if !this.show_add {
							let still_there = this.picked_id.as_ref().is_some_and(|id| items.iter().any(|p| &p.id == id));
							if !still_there {
								this.picked_id = items.first().map(|p| p.id.clone());
								this.asking_remove = false;
							}
						}
						this.plugins = Read::Ready(items);
					}
					Ok((Err(err), _)) | Err(err) => this.plugins = Read::Failed(err),
				}
				cx.notify();
			},
		));
	}

	/// Reads the catalog again. One already read stays shown meanwhile.
	pub(crate) fn reload_listed(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.listed.ready().is_none() {
			self.listed = Read::Waiting { since: Instant::now() };
			cx.notify();
		}
		self.listed_gen = self.listed_gen.wrapping_add(1);
		let token = self.listed_gen;
		self._listed_read = Some(bridge::run(
			cx,
			"load plugin catalog",
			async move { read_listed_plugins(app).await },
			move |this, res, cx| {
				if this.listed_gen != token {
					return;
				}
				this.listed = match res {
					Ok(Ok(listed)) => Read::Ready(listed),
					Ok(Err(err)) | Err(err) => Read::Failed(err),
				};
				cx.notify();
			},
		));
	}

	pub(crate) fn reveal_plugin_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
		self.error = reveal_or_open_path(folder, true).err().map(SharedString::from);
		cx.notify();
	}

	/// Why the last install failed, when the open sheet is the one it was asked for on: the
	/// plugin's own for an update, the Add sheet for a new plugin.
	fn install_error_here(&self) -> Option<SharedString> {
		let (id, line) = self.install_error.as_ref()?;
		let installed = self.plugins.ready().is_some_and(|items| items.iter().any(|p| p.id == *id));
		let here = if installed { !self.show_add && self.picked_id.as_ref() == Some(id) } else { self.show_add };
		here.then(|| line.clone())
	}

	/// The error line of the open sheet.
	pub(crate) fn sheet_error(&self) -> Option<SharedString> {
		self.error.clone().or_else(|| self.install_error_here())
	}

	/// Clears the open sheet's error line. A failed install that belongs on another sheet waits
	/// until the learner has seen it there.
	pub(crate) fn clear_error(&mut self) {
		self.error = None;
		if self.install_error_here().is_some() {
			self.install_error = None;
		}
	}

	pub(crate) fn pick_plugin(&mut self, id: String, cx: &mut Context<Self>) {
		self.clear_error();
		self.picked_id = Some(id);
		self.show_add = false;
		self.asking_remove = false;
		cx.notify();
	}

	pub(crate) fn open_add(&mut self, cx: &mut Context<Self>) {
		self.clear_error();
		self.show_add = true;
		self.asking_remove = false;
		cx.notify();
	}

	pub(crate) fn ensure_text_input(&mut self, plugin_id: &str, key: &str, kind: PluginSettingKind, initial: String, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
		let map_key = (plugin_id.to_owned(), key.to_owned());
		if let Some(existing) = self.text_inputs.get(&map_key) {
			return existing.clone();
		}
		let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
		let pid = plugin_id.to_owned();
		let skey = key.to_owned();
		let sub = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				this.save_field_setting(pid.clone(), skey.clone(), kind.clone(), cx);
			}
		});
		self.text_inputs.insert(map_key.clone(), input.clone());
		self.input_subs.insert(map_key, sub);
		input
	}

	/// Lets go of the plugin's setting boxes. Each holds the value and the limits it was made with,
	/// so the next draw makes them again from the plugin as it is then.
	fn drop_text_inputs(&mut self, id: &str) {
		self.text_inputs.retain(|(pid, _), _| pid != id);
		self.input_subs.retain(|(pid, _), _| pid != id);
	}

	fn replace_plugin(&mut self, updated: InstalledPluginRecord) {
		if let Read::Ready(items) = &mut self.plugins {
			if let Some(slot) = items.iter_mut().find(|p| p.id == updated.id) {
				*slot = updated;
			} else {
				items.push(updated);
			}
		}
	}

	pub(crate) fn toggle_enabled(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = Some(id.clone());
		self.clear_error();
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"toggle plugin",
			move || change_plugin_state(&app, &id, Some(enabled), None),
			|this, res, cx| {
				this.busy = None;
				match res {
					Ok(Ok(updated)) => this.replace_plugin(updated),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn set_setting_value(&mut self, id: String, key: String, val: Json, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = Some(id.clone());
		self.clear_error();
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"update plugin setting",
			move || change_plugin_state(&app, &id, None, Some((key, val))),
			|this, res, cx| {
				this.busy = None;
				match res {
					Ok(Ok(updated)) => this.replace_plugin(updated),
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn save_field_setting(&mut self, id: String, key: String, kind: PluginSettingKind, cx: &mut Context<Self>) {
		let Some(input) = self.text_inputs.get(&(id.clone(), key.clone())) else { return };
		let raw = input.read(cx).value().trim().to_owned();
		let value = match kind {
			PluginSettingKind::Number { min, max } => {
				let Ok(n) = raw.parse::<f64>() else {
					self.error = Some("Enter a valid number.".into());
					cx.notify();
					return;
				};
				if !n.is_finite() {
					self.error = Some("Enter a valid number.".into());
					cx.notify();
					return;
				}
				if let Some(lo) = min
					&& n < lo
				{
					self.error = Some(format!("Must be at least {lo}.").into());
					cx.notify();
					return;
				}
				if let Some(hi) = max
					&& n > hi
				{
					self.error = Some(format!("Must be at most {hi}.").into());
					cx.notify();
					return;
				}
				Json::from(n)
			}
			_ => Json::from(raw),
		};
		self.set_setting_value(id, key, value, cx);
	}

	fn begin_install(&mut self, id: String, cx: &mut Context<Self>) {
		self.installing = Some(id);
		self.clear_error();
		cx.notify();
	}

	/// Shows how the running install ended. The learner may have gone to another plugin meanwhile,
	/// perhaps to remove it, so only the Add sheet and the empty page give way to the new plugin.
	pub(crate) fn land_install(&mut self, res: Result<InstalledPluginRecord, String>, cx: &mut Context<Self>) {
		let Some(asked) = self.installing.take() else { return };
		match res {
			Ok(installed) => {
				let id = installed.id.clone();
				self.drop_text_inputs(&id);
				self.replace_plugin(installed);
				// A line about a folder picked meanwhile is still to be read on the open sheet.
				if self.error.is_none() && (self.show_add || self.picked_id.is_none()) {
					self.pick_plugin(id, cx);
				}
			}
			Err(err) => {
				self.install_error = Some((asked, err.into()));
				if self.install_error_here().is_some() {
					self.error = None;
				}
			}
		}
		cx.notify();
	}

	pub(crate) fn install_from_catalog(&mut self, id: String, cx: &mut Context<Self>) {
		if self.installing.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.begin_install(id.clone(), cx);
		self._install = Some(bridge::run(
			cx,
			"install listed plugin",
			async move { install_listed_plugin(app, id).await },
			|this, res, cx| this.land_install(res.and_then(|installed| installed), cx),
		));
	}

	pub(crate) fn pick_folder_dialog(&mut self, cx: &mut Context<Self>) {
		if self.installing.is_some() {
			return;
		}
		let (entity, failed) = (cx.weak_entity(), cx.weak_entity());
		self._picker = Some(pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Choose plugin folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(first) = paths.into_iter().next() {
					let folder = first.to_string_lossy().into_owned();
					let _ = entity.update(cx, |this, cx| this.land_picked_folder(folder, cx));
				}
			}),
			move |why, cx| {
				let _ = failed.update(cx, |this, cx| {
					this.error = Some(why);
					cx.notify();
				});
			},
			cx,
		));
	}

	/// The folder chosen in the picker. One chosen while another plugin installs is not taken, and
	/// the open sheet says so.
	pub(crate) fn land_picked_folder(&mut self, folder: String, cx: &mut Context<Self>) {
		if self.installing.is_some() {
			self.error = Some(PICK_AGAIN.into());
			cx.notify();
			return;
		}
		self.install_folder(folder, cx);
	}

	pub(crate) fn install_folder(&mut self, folder: String, cx: &mut Context<Self>) {
		if self.installing.is_some() || folder.trim().is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.begin_install("folder".to_owned(), cx);
		self._install = Some(bridge::read(
			cx,
			"install plugin from folder",
			move || install_folder_plugin(&app, &folder),
			|this, res, cx| this.land_install(res.and_then(|installed| installed), cx),
		));
	}

	pub(crate) fn confirm_remove(&mut self, id: String, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let rm_id = id.clone();
		self.busy = Some(id);
		self.clear_error();
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"remove plugin",
			move || remove_installed_plugin(&app, &rm_id).map(|()| rm_id),
			|this, res, cx| {
				this.busy = None;
				this.asking_remove = false;
				match res {
					Ok(Ok(removed)) => {
						this.drop_text_inputs(&removed);
						if let Read::Ready(items) = &mut this.plugins {
							items.retain(|p| p.id != removed);
							this.picked_id = items.first().map(|p| p.id.clone());
						}
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	/// Cancels an open plugin removal confirmation if one is showing.
	pub(crate) fn escape(&mut self, cx: &mut Context<Self>) -> bool {
		if !self.asking_remove {
			return false;
		}
		self.asking_remove = false;
		cx.notify();
		true
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn current_plugin(&self) -> Option<&InstalledPluginRecord> {
		let items = self.plugins.ready()?;
		let id = self.picked_id.as_deref()?;
		items.iter().find(|p| p.id == id)
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		plugins: Vec<InstalledPluginRecord>,
		listed: Vec<ListedPluginRecord>,
		picked_id: Option<&str>,
		show_add: bool,
		asking_remove: bool,
		cx: &mut Context<Self>,
	) {
		self.plugins = Read::Ready(plugins);
		self.listed = Read::Ready(listed);
		self.picked_id = picked_id.map(str::to_owned);
		self.show_add = show_add;
		self.asking_remove = asking_remove;
		self.busy = None;
		self.installing = None;
		self.error = None;
		self.install_error = None;
		self.text_inputs.clear();
		self.input_subs.clear();
		cx.notify();
	}
}

/// Helper to read a setting's current string display value from `values` or its manifest `default`.
pub(crate) fn setting_text_value(plugin: &InstalledPluginRecord, key: &str, default: &Json) -> String {
	let current = match &plugin.state {
		InstalledPluginState::Loaded(loaded) => loaded.values.get(key).unwrap_or(default),
		InstalledPluginState::Broken { .. } => default,
	};
	if let Some(s) = current.as_str() {
		s.to_owned()
	} else if let Some(n) = current.as_f64() {
		if n.fract() == 0.0 { format!("{}", n as i64) } else { n.to_string() }
	} else {
		String::new()
	}
}
