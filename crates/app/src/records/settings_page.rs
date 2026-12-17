//! Typed records and direct `gs_services` reads/writes for Settings -> General, Appearance,
//! Notes folder (Obsidian / vault), and Boot "What's new" checks.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::config::VERSION;
use gs_core::contracts::oklch::parse_hex;
use gs_core::records::settings::DEFAULT_TEACHER_NAME;
use gs_core::records::settings_look::{DARKNESS_START, FOG_COLOR_START};
use gs_core::spaces::agent_folder::short_folder;
use gs_json::{Json, Obj, json};
use gs_services::app::background_picture::{background_picture_path, choose_background_picture};
use gs_services::app::boot::boot_info;
use gs_services::outcome::Stop;
use gs_services::app::old_setup::remove_old_setup;
use gs_services::app::{patch_settings_section, put_settings_section};
use gs_services::vault::{VaultStatus, vault_status};

use super::JsonExt;
use super::files_ops::stop_text;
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

/// Stored Settings -> Appearance fields, and the window's background from `look`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppearanceSettingsRecord {
	pub(crate) font_family: Option<String>,
	/// The background picked.
	pub(crate) kind: BackgroundKind,
	/// The learner's own picture, the softened copy's file name under the data folder's
	/// `backgrounds/`. It is kept whichever background is picked.
	pub(crate) picture: Option<String>,
	/// The learner's plain color, `0xrrggbb` as picked, kept the same way.
	pub(crate) color: Option<u32>,
	/// The color the fog is washed in, `0xrrggbb`, kept the same way.
	pub(crate) fog: u32,
	/// Black over the background at this alpha, from `DARKNESS_LEAST` to `DARKNESS_MAX`.
	pub(crate) darkness: f32,
}

/// The kinds of background Settings offers, in the order its tiles show them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BackgroundKind {
	#[default]
	Fog,
	SeeThrough,
	Picture,
	Color,
}

impl BackgroundKind {
	pub(crate) const ALL: [BackgroundKind; 4] = [BackgroundKind::Fog, BackgroundKind::SeeThrough, BackgroundKind::Picture, BackgroundKind::Color];

	/// The kind as `look.backdrop.kind` names it.
	pub(crate) fn stored(self) -> &'static str {
		match self {
			BackgroundKind::Fog => "fog",
			BackgroundKind::SeeThrough => "desktop",
			BackgroundKind::Picture => "picture",
			BackgroundKind::Color => "color",
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			BackgroundKind::Fog => "Fog",
			BackgroundKind::SeeThrough => "See-through",
			BackgroundKind::Picture => "Your picture",
			BackgroundKind::Color => "Plain color",
		}
	}
}

/// The background the window draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Background {
	/// The fog, washed in this color.
	Fog(u32),
	SeeThrough,
	Picture(String),
	Color(u32),
}

impl BackgroundKind {
	/// Reads `look.backdrop.kind` as the services resolved it; a kind this build cannot draw is
	/// the fog.
	fn from_look(look: &Json) -> BackgroundKind {
		let stored = look["backdrop"]["kind"].str_or_empty();
		BackgroundKind::ALL.into_iter().find(|kind| kind.stored() == stored).unwrap_or_default()
	}
}

impl Default for AppearanceSettingsRecord {
	fn default() -> Self {
		Self { font_family: None, kind: BackgroundKind::Fog, picture: None, color: None, fog: FOG_COLOR_START, darkness: DARKNESS_START as f32 }
	}
}

impl AppearanceSettingsRecord {
	/// The background the window draws: the kind picked with what it shows. A kind whose picture or
	/// color is not kept draws the fog.
	pub(crate) fn background(&self) -> Background {
		match self.kind {
			BackgroundKind::Fog => Background::Fog(self.fog),
			BackgroundKind::SeeThrough => Background::SeeThrough,
			BackgroundKind::Picture => self.picture.clone().map_or(Background::Fog(self.fog), Background::Picture),
			BackgroundKind::Color => self.color.map_or(Background::Fog(self.fog), Background::Color),
		}
	}

	/// The record with `background` picked, its picture or color kept in place of the one before.
	pub(crate) fn showing(mut self, background: Background) -> Self {
		self.kind = match background {
			Background::Fog(rgb) => {
				self.fog = rgb;
				BackgroundKind::Fog
			}
			Background::SeeThrough => BackgroundKind::SeeThrough,
			Background::Picture(name) => {
				self.picture = Some(name);
				BackgroundKind::Picture
			}
			Background::Color(rgb) => {
				self.color = Some(rgb);
				BackgroundKind::Color
			}
		};
		self
	}

	pub(crate) fn to_spec(&self, text_size: f32) -> AppearanceSpec {
		AppearanceSpec { font_family: self.font_family.clone(), text_size }
	}

	/// The `appearance` section the record saves; the background and the darkness are `look`'s.
	pub(crate) fn to_put_json(&self) -> Json {
		json!({ "fontFamily": self.font_family.as_deref() })
	}
}

/// Snapshot owned by `SettingsPage`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SettingsSnapshot {
	pub(crate) general: GeneralSettingsRecord,
	pub(crate) appearance: AppearanceSettingsRecord,
	pub(crate) vault: Option<VaultStatus>,
	pub(crate) vault_read_failed: bool,
	pub(crate) data_dir: SharedString,
	pub(crate) data_dir_short: SharedString,
	pub(crate) godspeed_dir: SharedString,
	pub(crate) godspeed_dir_short: SharedString,
	pub(crate) version: SharedString,
}

pub(crate) fn parse_general(effective: &Json) -> GeneralSettingsRecord {
	let g = &effective["general"];
	GeneralSettingsRecord {
		sounds: g["sounds"].as_bool().unwrap_or(true),
		startup_sound: g["startupSound"].as_bool().unwrap_or(true),
		deadline_reminders: g["deadlineReminders"].as_bool().unwrap_or(true),
		menu_bar_countdown: g["menuBarCountdown"].as_bool().unwrap_or(true),
		auto_update: g["autoUpdate"].as_bool().unwrap_or(true),
		teacher_name: g["teacherName"].opt_shared().unwrap_or_else(|| DEFAULT_TEACHER_NAME.into()),
	}
}

/// The appearance from the saved `appearance` section and the resolved `look` section, which
/// always holds both its keys.
pub(crate) fn parse_appearance(appearance: &Json, look: &Json) -> AppearanceSettingsRecord {
	AppearanceSettingsRecord {
		font_family: appearance["fontFamily"].as_str().map(str::to_owned),
		kind: BackgroundKind::from_look(look),
		picture: look["backdrop"]["picture"].as_str().map(str::to_owned),
		color: look["backdrop"]["color"].as_str().and_then(parse_hex),
		fog: look["backdrop"]["fog"].as_str().and_then(parse_hex).unwrap_or(FOG_COLOR_START),
		// A look that could not be read starts as a new learner's does.
		darkness: look["darkLayer"].as_f64().unwrap_or(DARKNESS_START) as f32,
	}
}

/// Everything read once on app launch from `boot_info` and `old_setup`.
#[derive(Clone, Debug, PartialEq)]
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
	// No look when the settings could not be read, and the window starts on the fog.
	let appearance = parse_appearance(&info["appearance"], &info["look"]);
	let home = app.paths.home.to_string_lossy().into_owned();
	let folder_view = gs_services::app::agent_folder::agent_folder_view(app);
	let old_setup_plugin = folder_view["oldSetup"]["plugin"].as_bool() == Some(true);
	let old_setup_codex = folder_view["oldSetup"]["codex"].as_bool() == Some(true);
	let godspeed_path = folder_view["folder"]
		.non_empty()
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
		Ok(status) => (Some(status), false),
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
		.non_empty()
		.map(str::to_owned)
		.unwrap_or_else(|| app.paths.home.join("godspeed").to_string_lossy().into_owned());
	let godspeed_dir_short = short_folder(&godspeed_path, &home);
	Ok(SettingsSnapshot {
		general: parse_general(&effective),
		appearance: parse_appearance(raw.as_ref().map_or(&Json::Null, |r| &r["appearance"]), &effective["look"]),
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
	patch_section(app, "general", patch)
}

/// Patches one field of the window's look: `backdrop` or `darkLayer`.
pub(crate) fn patch_look_now(app: &Arc<gs_services::App>, patch: &Json) -> Result<(), String> {
	patch_section(app, "look", patch)
}

fn patch_section(app: &Arc<gs_services::App>, section: &str, patch: &Json) -> Result<(), String> {
	patch_settings_section(app, section, patch).map(drop).map_err(stop_text)
}

/// Makes the picture at `source` the window's background: the services soften a copy and save
/// it. Err is the sentence Appearance shows, such as the services' refusal of the file.
pub(crate) async fn choose_background_picture_now(app: &Arc<gs_services::App>, source: PathBuf) -> Result<(), String> {
	match choose_background_picture(app, source).await {
		Ok(_) => Ok(()),
		Err(Stop::Refuse(sentence)) => Err(sentence),
		Err(Stop::Throw(why)) => {
			eprintln!("[settings] choosing a background picture failed: {why}");
			Err("Couldn't use this picture. Try again, or pick another.".to_owned())
		}
	}
}

/// Where the learner's picture `name` is, to draw it. Err holds the services' sentence for
/// Appearance (the picture is missing or damaged) and what to log.
pub(crate) fn background_picture(app: &gs_services::App, name: &str) -> Result<PathBuf, (Option<&'static str>, String)> {
	background_picture_path(app, name).map_err(|sentence| (Some(sentence), sentence.to_owned()))
}

/// Replaces Settings -> Appearance through `put_settings_section`.
pub(crate) fn put_appearance_now(app: &Arc<gs_services::App>, next: &AppearanceSettingsRecord) -> Result<(), String> {
	put_settings_section(app, "appearance", &next.to_put_json()).map(drop).map_err(stop_text)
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

	/// When the look could not be read at launch, the window starts as a new learner's does.
	#[test]
	fn an_unread_look_starts_on_the_fog_at_the_start_darkness() {
		let start = parse_appearance(&gs_json::Json::Null, &gs_json::Json::Null);
		assert_eq!((start.background(), start.darkness), (Background::Fog(FOG_COLOR_START), DARKNESS_START as f32));
	}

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
		let next = AppearanceSettingsRecord { font_family: Some("Georgia".to_owned()), ..Default::default() };
		put_appearance_now(&app, &next).unwrap();
		patch_look_now(&app, &json!({ "backdrop": { "kind": "color", "color": "#10141a" } })).unwrap();
		patch_look_now(&app, &json!({ "darkLayer": 0.45 })).unwrap();

		let vault_dir = root.join("Notes");
		std::fs::create_dir_all(vault_dir.join(".obsidian")).unwrap();
		write_text_atomic(&vault_dir.join("Bayes.md"), "# Bayes\n").unwrap();
		let status = gs_services::vault::change_vault(&app, &vault_path_body(Some(&vault_dir.to_string_lossy()))).unwrap();
		assert_eq!(status.state, gs_services::vault::VaultHealth::Ok);
		assert!(status.obsidian);
		assert_eq!(status.notes, 1);

		let snap = read_settings_snapshot(&app).unwrap();
		assert!(!snap.general.sounds);
		assert!(!snap.general.menu_bar_countdown);
		assert_eq!((snap.appearance.background(), snap.appearance.darkness), (Background::Color(0x10141a), 0.45));
		assert_eq!(snap.appearance.font_family.as_deref(), Some("Georgia"));
		assert_eq!(snap.vault.as_ref().map(|v| v.notes), Some(1));

		let unlinked = gs_services::vault::change_vault(&app, &vault_path_body(None)).unwrap();
		assert_eq!(unlinked.state, gs_services::vault::VaultHealth::None);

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
		assert!(!second.onboarding, "onboarded learner should boot straight to its start page");
		assert_eq!(second.active_space, None);
		let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		patch_general_now(&app, &json!({ "activeSpace": space })).unwrap();
		assert_eq!(read_boot_launch(&app).active_space.as_deref(), Some(space.as_str()), "the next launch starts in the space the learner was last in");

		let _ = std::fs::remove_dir_all(&root);
	}
}
