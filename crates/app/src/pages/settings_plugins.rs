//! Settings → Plugins page state: installed plugins list, manifest-driven setting values,
//! catalog listing, folder/catalog install, updates, and removal.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_base::events::EventKind;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_json::Json;
use gs_services::app::teacher_name;

use crate::bridge;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::records::Read;
use crate::records::settings_plugins::{
	InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, PluginSettingKind, change_plugin_state, install_folder_plugin, install_listed_plugin, read_installed_plugins,
	read_listed_plugins, remove_installed_plugin,
};

/// Live state for Settings → Plugins.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
pub(crate) struct SettingsPluginsPage {
	app: Option<Arc<gs_services::App>>,
	pub(crate) teacher_name: SharedString,
	pub(crate) plugins: Read<Vec<InstalledPluginRecord>>,
	pub(crate) listed: Vec<ListedPluginRecord>,
	pub(crate) picked_id: Option<String>,
	pub(crate) show_add: bool,
	pub(crate) asking_remove: bool,
	pub(crate) busy: Option<String>,
	pub(crate) error: Option<SharedString>,
	pub(crate) text_inputs: HashMap<(String, String), Entity<InputState>>,
	input_subs: HashMap<(String, String), Subscription>,
	pub(crate) scroll: ScrollHandle,
	read_gen: u64,
	_events: Option<Task<()>>,
	_read: Option<Task<()>>,
	_action: Option<Task<()>>,
	_picker: Option<Task<()>>,
}

#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
impl SettingsPluginsPage {
	pub(crate) fn new(app: Option<Arc<gs_services::App>>, cx: &mut Context<Self>) -> Self {
		let name = app.as_ref().map(|svc| teacher_name(svc)).unwrap_or_else(|| DEFAULT_TEACHER_NAME.to_owned());
		let events = app.as_ref().map(|svc| {
			bridge::on_event(&svc.events, &[EventKind::RecordChanged], cx, |this, _, cx| {
				this.reload(cx);
			})
		});
		let mut page = Self {
			app,
			teacher_name: name.into(),
			plugins: Read::Waiting { since: Instant::now() },
			listed: Vec::new(),
			picked_id: None,
			show_add: false,
			asking_remove: false,
			busy: None,
			error: None,
			text_inputs: HashMap::new(),
			input_subs: HashMap::new(),
			scroll: ScrollHandle::new(),
			read_gen: 0,
			_events: events,
			_read: None,
			_action: None,
			_picker: None,
		};
		page.reload(cx);
		page
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.read_gen = self.read_gen.wrapping_add(1);
		let token = self.read_gen;
		self._read = Some(bridge::run(
			cx,
			"load plugins",
			async move {
				let installed = read_installed_plugins(app.clone()).await;
				let listed = read_listed_plugins(app.clone()).await;
				let name = teacher_name(&app);
				(installed, listed, name)
			},
			move |this, res, cx| {
				if this.read_gen != token {
					return;
				}
				match res {
					Ok((Ok(items), listed, name)) => {
						this.teacher_name = name.into();
						this.listed = listed;
						if !this.show_add {
							let still_there = this.picked_id.as_ref().is_some_and(|id| items.iter().any(|p| &p.id == id));
							if !still_there {
								this.picked_id = items.first().map(|p| p.id.clone());
							}
						}
						this.plugins = Read::Ready(items);
					}
					Ok((Err(err), _, _)) | Err(err) => this.plugins = Read::Failed(err),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn pick_plugin(&mut self, id: String, cx: &mut Context<Self>) {
		self.picked_id = Some(id);
		self.show_add = false;
		self.asking_remove = false;
		self.error = None;
		cx.notify();
	}

	pub(crate) fn open_add(&mut self, cx: &mut Context<Self>) {
		self.show_add = true;
		self.asking_remove = false;
		self.error = None;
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
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"toggle plugin",
			async move { change_plugin_state(app, id, Some(enabled), None).await },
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
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"update plugin setting",
			async move { change_plugin_state(app, id, None, Some((key, val))).await },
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

	pub(crate) fn install_from_catalog(&mut self, id: String, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = Some(id.clone());
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"install listed plugin",
			async move { install_listed_plugin(app, id).await },
			|this, res, cx| {
				this.busy = None;
				match res {
					Ok(Ok(installed)) => {
						let id = installed.id.clone();
						this.replace_plugin(installed);
						this.picked_id = Some(id);
						this.show_add = false;
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn pick_folder_dialog(&mut self, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let entity = cx.entity().downgrade();
		self._picker = Some(pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Choose plugin folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(first) = paths.into_iter().next() {
					let folder = first.to_string_lossy().into_owned();
					let _ = entity.update(cx, |this, cx| this.install_folder(folder, cx));
				}
			}),
			cx,
		));
	}

	pub(crate) fn install_folder(&mut self, folder: String, cx: &mut Context<Self>) {
		if self.busy.is_some() || folder.trim().is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.busy = Some("folder".to_owned());
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"install plugin from folder",
			async move { install_folder_plugin(app, folder).await },
			|this, res, cx| {
				this.busy = None;
				match res {
					Ok(Ok(installed)) => {
						let id = installed.id.clone();
						this.replace_plugin(installed);
						this.picked_id = Some(id);
						this.show_add = false;
					}
					Ok(Err(err)) | Err(err) => this.error = Some(err.into()),
				}
				cx.notify();
			},
		));
	}

	pub(crate) fn confirm_remove(&mut self, id: String, cx: &mut Context<Self>) {
		if self.busy.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let rm_id = id.clone();
		self.busy = Some(id);
		self.error = None;
		cx.notify();
		self._action = Some(bridge::run(
			cx,
			"remove plugin",
			async move { remove_installed_plugin(app, rm_id.clone()).await.map(|()| rm_id) },
			|this, res, cx| {
				this.busy = None;
				this.asking_remove = false;
				match res {
					Ok(Ok(removed)) => {
						this.text_inputs.retain(|(pid, _), _| pid != &removed);
						this.input_subs.retain(|(pid, _), _| pid != &removed);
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
		self.listed = listed;
		self.picked_id = picked_id.map(str::to_owned);
		self.show_add = show_add;
		self.asking_remove = asking_remove;
		self.busy = None;
		self.error = None;
		self.text_inputs.clear();
		self.input_subs.clear();
		cx.notify();
	}
}

/// Helper to read a setting's current string display value from `values` or its manifest `default`.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by Settings Plugins controls; verified in layout_check::screens_settings_agent"))]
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
