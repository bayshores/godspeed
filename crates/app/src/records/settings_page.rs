//! Typed records and direct `gs_services` reads/writes for Settings -> General, Appearance,
//! Notes folder (Obsidian / vault), and Boot "What's new" checks.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::config::VERSION;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_core::spaces::agent_folder::short_folder;
use gs_json::{Json, Obj, json};
use gs_services::app::boot::boot_info;
use gs_services::app::old_setup::remove_old_setup;
use gs_services::app::{patch_settings_section, put_settings_section};
use gs_services::vault::{change_vault, retry_vault, vault_status};

use crate::look::derive_theme::AppearanceSpec;
use crate::sound::SoundSettings;

/// Resolved Settings -> General flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GeneralSettingsRecord {
	pub(crate) sounds: bool,
	pub(crate) startup_sound: bool,
	pub(crate) deadline_reminders: bool,
	pub(crate) menu_bar_countdown: bool,
	pub(crate) auto_update: bool,
	pub(crate) teacher_name: SharedString,
}

impl Default for GeneralSettingsRecord {
	fn default() -> Self {
		Self {
			sounds: true,
			startup_sound: true,
			deadline_reminders: true,
			menu_bar_countdown: true,
			auto_update: true,
			teacher_name: DEFAULT_TEACHER_NAME.into(),
		}
	}
}

impl GeneralSettingsRecord {
	pub(crate) fn sound_settings(&self) -> SoundSettings {
		SoundSettings { sounds: self.sounds, startup_sound: self.startup_sound }
	}
}

/// Stored Settings -> Appearance delta fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AppearanceSettingsRecord {
	pub(crate) background: Option<String>,
	pub(crate) font_family: Option<String>,
	pub(crate) app_icon: Option<String>,
}

impl AppearanceSettingsRecord {
	pub(crate) fn to_spec(&self, text_size: f32) -> AppearanceSpec {
		AppearanceSpec { background: self.background.clone(), font_family: self.font_family.clone(), text_size }
	}

	pub(crate) fn to_put_json(&self) -> Json {
		let mut obj = Obj::new();
		if let Some(bg) = &self.background {
			obj.insert("background", bg.as_str());
		} else {
			obj.insert("background", Json::Null);
		}
		if let Some(font) = &self.font_family {
			obj.insert("fontFamily", font.as_str());
		} else {
			obj.insert("fontFamily", Json::Null);
		}
		if let Some(icon) = &self.app_icon {
			obj.insert("appIcon", icon.as_str());
		} else {
			obj.insert("appIcon", Json::Null);
		}
		Json::Obj(obj)
	}
}

/// One folder entry returned by `vault_status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VaultFolderRecord {
	pub(crate) path: SharedString,
	pub(crate) name: SharedString,
	pub(crate) short: SharedString,
	pub(crate) parent: SharedString,
}

/// Health state of the learner's notes folder / Obsidian vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VaultState {
	None,
	Ok,
	Missing,
	Failed,
}

/// Pending vault notes that could not yet be written, with the server's reason and note titles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VaultWaitingRecord {
	pub(crate) why: SharedString,
	pub(crate) names: Vec<SharedString>,
}

/// Live vault status read from `gs_services::vault::vault_status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VaultStatusRecord {
	pub(crate) folder: Option<VaultFolderRecord>,
	pub(crate) words: SharedString,
	pub(crate) obsidian: bool,
	pub(crate) vaults: Vec<VaultFolderRecord>,
	pub(crate) notes: usize,
	pub(crate) capped: bool,
	pub(crate) state: VaultState,
	pub(crate) message: Option<SharedString>,
	pub(crate) waiting: Option<VaultWaitingRecord>,
}

/// Snapshot owned by `SettingsPage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingsSnapshot {
	pub(crate) general: GeneralSettingsRecord,
	pub(crate) appearance: AppearanceSettingsRecord,
	pub(crate) vault: Option<VaultStatusRecord>,
	pub(crate) vault_read_failed: bool,
	pub(crate) data_dir: SharedString,
	pub(crate) data_dir_short: SharedString,
	pub(crate) godspeed_dir: SharedString,
	pub(crate) godspeed_dir_short: SharedString,
	pub(crate) version: SharedString,
}

fn parse_folder(raw: &Json) -> Option<VaultFolderRecord> {
	let path = raw["path"].as_str()?;
	Some(VaultFolderRecord {
		path: path.to_owned().into(),
		name: raw["name"].str_or_empty().to_owned().into(),
		short: raw["short"].str_or_empty().to_owned().into(),
		parent: raw["parent"].str_or_empty().to_owned().into(),
	})
}

pub(crate) fn parse_vault_status(raw: &Json) -> VaultStatusRecord {
	let state = match raw["state"].str_or_empty() {
		"ok" => VaultState::Ok,
		"missing" => VaultState::Missing,
		"failed" => VaultState::Failed,
		_ => VaultState::None,
	};
	let waiting = raw["waiting"].as_obj().and_then(|obj| {
		let why = obj.get("why")?.as_str().filter(|s| !s.is_empty())?;
		let names: Vec<SharedString> = obj
			.get("names")
			.map(Json::items)
			.unwrap_or(&[])
			.iter()
			.filter_map(|n| n.as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned())))
			.collect();
		(!names.is_empty()).then(|| VaultWaitingRecord { why: SharedString::from(why.to_owned()), names })
	});
	VaultStatusRecord {
		folder: parse_folder(&raw["folder"]),
		words: raw["words"].as_str().unwrap_or("teacher").to_owned().into(),
		obsidian: raw["obsidian"].truthy(),
		vaults: raw["vaults"].items().iter().filter_map(parse_folder).collect(),
		notes: raw["notes"].as_f64().unwrap_or(0.0) as usize,
		capped: raw["capped"].truthy(),
		state,
		message: raw["message"].as_str().map(|s| s.to_owned().into()),
		waiting,
	}
}

pub(crate) fn parse_general(effective: &Json) -> GeneralSettingsRecord {
	let g = &effective["general"];
	GeneralSettingsRecord {
		sounds: g["sounds"].as_bool().unwrap_or(true),
		startup_sound: g["startupSound"].as_bool().unwrap_or(true),
		deadline_reminders: g["deadlineReminders"].as_bool().unwrap_or(true),
		menu_bar_countdown: g["menuBarCountdown"].as_bool().unwrap_or(true),
		auto_update: g["autoUpdate"].as_bool().unwrap_or(true),
		teacher_name: g["teacherName"].as_str().filter(|s| !s.is_empty()).unwrap_or(DEFAULT_TEACHER_NAME).to_owned().into(),
	}
}

pub(crate) fn parse_appearance(raw_settings: Option<&Json>) -> AppearanceSettingsRecord {
	let a = raw_settings.map(|r| &r["appearance"]);
	AppearanceSettingsRecord {
		background: a.and_then(|v| v["background"].as_str()).map(str::to_owned),
		font_family: a.and_then(|v| v["fontFamily"].as_str()).map(str::to_owned),
		app_icon: a.and_then(|v| v["appIcon"].as_str()).map(str::to_owned),
	}
}

/// Everything read once on app launch from `boot_info` and `old_setup`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BootLaunch {
	pub(crate) onboarding: bool,
	pub(crate) whats_new_since: Option<String>,
	pub(crate) appearance: AppearanceSettingsRecord,
	pub(crate) old_setup_plugin: bool,
	pub(crate) old_setup_codex: bool,
	pub(crate) godspeed_dir_short: SharedString,
	/// The space the learner was last in (`general.activeSpace`), when it still exists.
	pub(crate) active_space: Option<SharedString>,
}

/// Calls `boot_info` and `agent_folder_view` once on launch.
pub(crate) fn read_boot_launch(app: &Arc<gs_services::App>) -> BootLaunch {
	let info = boot_info(app);
	let onboarding = info["onboarding"].as_bool() == Some(true);
	let whats_new_since = info["whatsNewSince"].as_str().map(str::to_owned);
	let appearance = parse_appearance(info.get("appearance").map(|_| &info));
	let home = app.paths.home.to_string_lossy().into_owned();
	let folder_view = gs_services::app::agent_folder::agent_folder_view(app);
	let old_setup_plugin = folder_view["oldSetup"]["plugin"].as_bool() == Some(true);
	let old_setup_codex = folder_view["oldSetup"]["codex"].as_bool() == Some(true);
	let godspeed_path = folder_view["folder"]
		.as_str()
		.filter(|s| !s.is_empty())
		.map(str::to_owned)
		.unwrap_or_else(|| app.paths.home.join("godspeed").to_string_lossy().into_owned());
	let godspeed_dir_short = short_folder(&godspeed_path, &home).into();
	let active_space = info["activeSpace"].as_str().map(|id| SharedString::from(id.to_owned()));
	BootLaunch { onboarding, whats_new_since, appearance, old_setup_plugin, old_setup_codex, godspeed_dir_short, active_space }
}

/// Removes any retired Claude Code plugin or Codex MCP entry left on disk.
pub(crate) fn remove_old_setup_now(app: &Arc<gs_services::App>) -> Result<(), String> {
	remove_old_setup(app)
}

/// Reads the full P5-1 Settings snapshot directly from `gs_services`.
pub(crate) fn read_settings_snapshot(app: &Arc<gs_services::App>) -> Result<SettingsSnapshot, String> {
	let effective = app.stores.settings.effective_settings()?;
	let raw = app.stores.settings.read_settings()?;
	let (vault, vault_read_failed) = match vault_status(app) {
		Ok(v) => (Some(parse_vault_status(&v)), false),
		Err(err) => {
			eprintln!("[settings] couldn't read vault status: {err}");
			(None, true)
		}
	};
	let home = app.paths.home.to_string_lossy().into_owned();
	let data_dir = app.paths.data.to_string_lossy().into_owned();
	let data_dir_short = short_folder(&data_dir, &home);
	let folder_view = gs_services::app::agent_folder::agent_folder_view(app);
	let godspeed_path = folder_view["folder"]
		.as_str()
		.filter(|s| !s.is_empty())
		.map(str::to_owned)
		.unwrap_or_else(|| app.paths.home.join("godspeed").to_string_lossy().into_owned());
	let godspeed_dir_short = short_folder(&godspeed_path, &home);
	Ok(SettingsSnapshot {
		general: parse_general(&effective),
		appearance: parse_appearance(raw.as_ref()),
		vault,
		vault_read_failed,
		data_dir: data_dir.into(),
		data_dir_short: data_dir_short.into(),
		godspeed_dir: godspeed_path.into(),
		godspeed_dir_short: godspeed_dir_short.into(),
		version: VERSION.into(),
	})
}

/// Patches one or more fields of Settings -> General through `patch_settings_section`.
pub(crate) fn patch_general_now(app: &Arc<gs_services::App>, patch: &Json) -> Result<(), String> {
	let (status, answer) = patch_settings_section(app, "general", patch)?;
	if status == 200 {
		Ok(())
	} else {
		Err(answer["error"].as_str().unwrap_or("Couldn't save settings.").to_owned())
	}
}

/// Replaces Settings -> Appearance through `put_settings_section`.
pub(crate) fn put_appearance_now(app: &Arc<gs_services::App>, next: &AppearanceSettingsRecord) -> Result<(), String> {
	let (status, answer) = put_settings_section(app, "appearance", &next.to_put_json())?;
	if status == 200 {
		Ok(())
	} else {
		Err(answer["error"].as_str().unwrap_or("Couldn't save appearance.").to_owned())
	}
}

/// Updates the notes folder (`path`) or who writes notes (`words`).
pub(crate) fn change_vault_now(app: &Arc<gs_services::App>, body: &Json) -> Result<VaultStatusRecord, String> {
	change_vault(app, body).map(|v| parse_vault_status(&v))
}

/// Retries a missing or failed notes folder.
pub(crate) fn retry_vault_now(app: &Arc<gs_services::App>) -> Result<VaultStatusRecord, String> {
	retry_vault(app).map(|v| parse_vault_status(&v))
}

/// Builds a patch JSON body for one boolean field of Settings -> General.
pub(crate) fn general_bool_patch(field: &str, value: bool) -> Json {
	let mut obj = Obj::new();
	obj.insert(field, value);
	Json::Obj(obj)
}

/// Builds a vault path update body (`Some(path)` to link, `None` to unlink).
pub(crate) fn vault_path_body(path: Option<&str>) -> Json {
	match path {
		Some(p) => json!({ "path": p }),
		None => json!({ "path": null }),
	}
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use gs_base::clock;
	use gs_base::config::Paths;
	use gs_base::fsx::write_text_atomic;

	use super::*;

	fn scratch_dir(label: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-settings-ops-{label}-{}-{}", std::process::id(), clock::now_ms()));
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	#[test]
	fn service_round_trips_general_appearance_and_vault() {
		let root = scratch_dir("roundtrip");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);

		patch_general_now(&app, &general_bool_patch("sounds", false)).unwrap();
		patch_general_now(&app, &general_bool_patch("menuBarCountdown", false)).unwrap();
		put_appearance_now(
			&app,
			&AppearanceSettingsRecord { background: Some("#c9c7bd".to_owned()), font_family: Some("Georgia".to_owned()), app_icon: Some("paper".to_owned()) },
		)
		.unwrap();

		let vault_dir = root.join("Notes");
		std::fs::create_dir_all(vault_dir.join(".obsidian")).unwrap();
		write_text_atomic(&vault_dir.join("Bayes.md"), "# Bayes\n").unwrap();
		let status = change_vault_now(&app, &vault_path_body(Some(&vault_dir.to_string_lossy()))).unwrap();
		assert_eq!(status.state, VaultState::Ok);
		assert!(status.obsidian);
		assert_eq!(status.notes, 1);

		let snap = read_settings_snapshot(&app).unwrap();
		assert!(!snap.general.sounds);
		assert!(!snap.general.menu_bar_countdown);
		assert_eq!(snap.appearance.background.as_deref(), Some("#c9c7bd"));
		assert_eq!(snap.appearance.font_family.as_deref(), Some("Georgia"));
		assert_eq!(snap.appearance.app_icon.as_deref(), Some("paper"));
		assert_eq!(snap.vault.as_ref().map(|v| v.notes), Some(1));

		let unlinked = change_vault_now(&app, &vault_path_body(None)).unwrap();
		assert_eq!(unlinked.state, VaultState::None);

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn boot_launch_reads_onboarding_and_old_setup_and_clears_on_patch() {
		let root = scratch_dir("boot-launch");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);

		let first = read_boot_launch(&app);
		assert!(first.onboarding, "fresh data folder should require first-run onboarding");

		patch_general_now(&app, &general_bool_patch("onboarded", true)).unwrap();
		let second = read_boot_launch(&app);
		assert!(!second.onboarding, "onboarded learner should boot straight to Home");
		assert_eq!(second.active_space, None);
		let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		patch_general_now(&app, &json!({ "activeSpace": space })).unwrap();
		assert_eq!(read_boot_launch(&app).active_space.as_deref(), Some(space.as_str()), "the next launch starts in the space the learner was last in");

		let parsed = parse_vault_status(&json!({
			"folder": { "path": "/tmp/v", "name": "v", "short": "/tmp/v", "parent": "/tmp" },
			"words": "teacher",
			"obsidian": true,
			"vaults": [],
			"notes": 2,
			"capped": false,
			"state": "missing",
			"message": "Can't find this vault.",
			"waiting": { "why": "Can't find this vault.", "names": ["Bayes", "Graphs"] }
		}));
		assert_eq!(
			parsed.waiting,
			Some(VaultWaitingRecord { why: "Can't find this vault.".into(), names: vec!["Bayes".into(), "Graphs".into()] })
		);

		let _ = std::fs::remove_dir_all(&root);
	}
}
