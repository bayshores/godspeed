//! Typed records and direct `gs_services::plugins` calls for Settings → Plugins.

use std::collections::HashMap;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::tasks;
use gs_json::{Json, Obj, json};
use gs_services::plugins::{
	install_from_folder, install_from_list, installed_manifest, list_plugins, listed_plugins, plugin_view, remove_plugin, set_state,
};

use crate::records::files_ops::stop_text;

/// One manifest-declared plugin setting specification.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PluginSettingSpec {
	pub(crate) key: String,
	pub(crate) label: String,
	pub(crate) kind: PluginSettingKind,
	pub(crate) default: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PluginSettingKind {
	Toggle,
	Choice(Vec<String>),
	Number { min: Option<f64>, max: Option<f64> },
	Text,
}

/// Catalog origin saved beside a plugin installed from godspeed's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginSourceRecord {
	pub(crate) repo: String,
	pub(crate) tag: String,
	pub(crate) path: Option<String>,
}

/// Loaded manifest and saved values for one installed plugin.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LoadedPlugin {
	pub(crate) name: String,
	pub(crate) description: String,
	pub(crate) version: String,
	pub(crate) author: String,
	pub(crate) network: Vec<String>,
	pub(crate) uses: Vec<String>,
	pub(crate) enabled: bool,
	pub(crate) values: HashMap<String, Json>,
	pub(crate) settings: Vec<PluginSettingSpec>,
	pub(crate) source: Option<PluginSourceRecord>,
}

/// Loaded manifest + saved settings, or load error when a plugin's manifest is broken.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InstalledPluginState {
	Loaded(Box<LoadedPlugin>),
	Broken { error: String },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InstalledPluginRecord {
	pub(crate) id: String,
	pub(crate) folder: String,
	pub(crate) state: InstalledPluginState,
}

impl InstalledPluginRecord {
	pub(crate) fn display_name(&self) -> &str {
		match &self.state {
			InstalledPluginState::Loaded(loaded) => &loaded.name,
			InstalledPluginState::Broken { .. } => &self.id,
		}
	}

	pub(crate) fn is_disabled(&self) -> bool {
		matches!(&self.state, InstalledPluginState::Loaded(loaded) if !loaded.enabled)
	}
}

/// One entry in godspeed's reviewed plugin catalog (`listed_plugins`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListedPluginRecord {
	pub(crate) id: String,
	pub(crate) repo: String,
	pub(crate) tag: String,
	pub(crate) path: Option<String>,
	pub(crate) name: String,
	pub(crate) description: String,
	pub(crate) network: Vec<String>,
	pub(crate) uses: Vec<String>,
}

pub(crate) fn parse_installed_plugin(raw: &Json) -> InstalledPluginRecord {
	let id = raw["id"].str_or_empty().to_owned();
	let folder = raw["folder"].str_or_empty().to_owned();
	let list_of = |v: &Json| v.items().iter().filter_map(|x| x.as_str().map(str::to_owned)).collect::<Vec<_>>();
	let state = if let Some(manifest) = raw["manifest"].as_obj() {
		let m = Json::Obj(manifest.clone());
		let settings = m["settings"]
			.items()
			.iter()
			.map(|s| {
				let kind = match s["kind"].as_str() {
					Some("toggle") => PluginSettingKind::Toggle,
					Some("choice") => PluginSettingKind::Choice(list_of(&s["options"])),
					Some("number") => PluginSettingKind::Number { min: s["min"].as_f64(), max: s["max"].as_f64() },
					_ => PluginSettingKind::Text,
				};
				PluginSettingSpec {
					key: s["key"].str_or_empty().to_owned(),
					label: s["label"].str_or_empty().to_owned(),
					kind,
					default: s["default"].clone(),
				}
			})
			.collect();
		let mut values = HashMap::new();
		for (k, v) in raw["values"].as_obj().into_iter().flatten() {
			values.insert(k.clone(), v.clone());
		}
		let source = raw["source"].as_obj().map(|s| {
			let s = Json::Obj(s.clone());
			PluginSourceRecord {
				repo: s["repo"].str_or_empty().to_owned(),
				tag: s["tag"].str_or_empty().to_owned(),
				path: s["path"].as_str().filter(|p| !p.is_empty()).map(str::to_owned),
			}
		});
		InstalledPluginState::Loaded(Box::new(LoadedPlugin {
			name: m["name"].str_or_empty().to_owned(),
			description: m["description"].str_or_empty().to_owned(),
			version: m["version"].str_or_empty().to_owned(),
			author: m["author"].str_or_empty().to_owned(),
			network: list_of(&m["network"]),
			uses: list_of(&m["uses"]),
			enabled: raw["enabled"].as_bool().unwrap_or(true),
			values,
			settings,
			source,
		}))
	} else {
		InstalledPluginState::Broken { error: raw["error"].str_or_empty().to_owned() }
	};
	InstalledPluginRecord { id, folder, state }
}

pub(crate) fn parse_listed_plugin(raw: &Json) -> ListedPluginRecord {
	let list_of = |v: &Json| v.items().iter().filter_map(|x| x.as_str().map(str::to_owned)).collect::<Vec<_>>();
	ListedPluginRecord {
		id: raw["id"].str_or_empty().to_owned(),
		repo: raw["repo"].str_or_empty().to_owned(),
		tag: raw["tag"].str_or_empty().to_owned(),
		path: raw["path"].as_str().filter(|p| !p.is_empty()).map(str::to_owned),
		name: raw["name"].str_or_empty().to_owned(),
		description: raw["description"].str_or_empty().to_owned(),
		network: list_of(&raw["network"]),
		uses: list_of(&raw["uses"]),
	}
}

pub(crate) async fn read_installed_plugins(app: Arc<gs_services::App>) -> Result<Vec<InstalledPluginRecord>, String> {
	let raw = tasks::spawn_blocking("list plugins", move || list_plugins(&app)).await.map_err(|e| e.to_string())??;
	Ok(raw.items().iter().map(parse_installed_plugin).collect())
}

pub(crate) async fn read_listed_plugins(app: Arc<gs_services::App>) -> Vec<ListedPluginRecord> {
	let raw = listed_plugins(&app).await;
	raw.items().iter().map(parse_listed_plugin).collect()
}

pub(crate) async fn change_plugin_state(app: Arc<gs_services::App>, id: String, enabled: Option<bool>, values: Option<(String, Json)>) -> Result<InstalledPluginRecord, String> {
	tasks::spawn_blocking("change plugin state", move || {
		let manifest = installed_manifest(&app, &id).map_err(stop_text)?;
		let mut body = Obj::new();
		if let Some(on) = enabled {
			body.insert("enabled", on);
		}
		if let Some((key, val)) = values {
			let mut map = Obj::new();
			map.insert(key.as_str(), val);
			body.insert("values", Json::Obj(map));
		}
		set_state(&app, &id, &manifest, &Json::Obj(body)).map_err(stop_text)?;
		let view = plugin_view(&app, &manifest)?;
		app.events.emit(EventKind::RecordChanged, json!({}));
		Ok(parse_installed_plugin(&view))
	})
	.await
	.map_err(|e| e.to_string())?
}

pub(crate) async fn install_folder_plugin(app: Arc<gs_services::App>, folder: String) -> Result<InstalledPluginRecord, String> {
	let raw = tasks::spawn_blocking("install plugin from folder", move || {
		let installed = install_from_folder(&app, &folder).map_err(stop_text)?;
		app.events.emit(EventKind::RecordChanged, json!({}));
		Ok::<_, String>(installed)
	})
	.await
	.map_err(|e| e.to_string())??;
	Ok(parse_installed_plugin(&raw))
}

pub(crate) async fn install_listed_plugin(app: Arc<gs_services::App>, id: String) -> Result<InstalledPluginRecord, String> {
	let raw = install_from_list(&app, &id).await.map_err(stop_text)?;
	app.events.emit(EventKind::RecordChanged, json!({}));
	Ok(parse_installed_plugin(&raw))
}

pub(crate) async fn remove_installed_plugin(app: Arc<gs_services::App>, id: String) -> Result<(), String> {
	tasks::spawn_blocking("remove plugin", move || {
		remove_plugin(&app, &id).map_err(stop_text)?;
		app.events.emit(EventKind::RecordChanged, json!({}));
		Ok::<_, String>(())
	})
	.await
	.map_err(|e| e.to_string())?
}
