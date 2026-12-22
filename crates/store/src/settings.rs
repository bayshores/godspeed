//! data/settings.json, the one user settings record.
//!
//! Every read sanitizes what is on disk and runs the lazy upgrades (the rename of
//! general.activeClass to activeSpace in version 3, the background read into `look` in version 4,
//! and the retired prompt switches). Every write
//! sanitizes again, so the file can never hold a value that shifts a knob.

use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::fsx;
use gs_base::locks::{LockKey, Locks};
use gs_core::contracts::space::is_space_id;
use gs_core::records::settings::sanitize_user_settings;
use gs_core::records::settings_look::backdrop_from_old_background;
use gs_core::records::settings_resolution::resolve_settings;
use gs_json::Json;

use crate::file_cache::{CacheLookup, FileCache};
use crate::prompt_overrides::PromptOverrides;

const FILE_LOCK: &str = "settings.json";

pub struct SettingsStore {
	paths: Paths,
	locks: Locks,
	overrides: PromptOverrides,
	cache: FileCache<(), Arc<Json>>,
}

impl SettingsStore {
	pub fn new(paths: &Paths, locks: &Locks) -> SettingsStore {
		SettingsStore { paths: paths.clone(), locks: locks.clone(), overrides: PromptOverrides::new(paths), cache: FileCache::new() }
	}

	/// The saved record, or None on first boot or when the file was unusable (it is kept aside
	/// then). A record that needed an upgrade is saved before it is returned; Err when that save
	/// fails, or when the file is there but cannot be read, so nobody saves a bare record over it.
	pub fn read_settings(&self) -> Result<Option<Json>, String> {
		let _guard = self.locks.lock(LockKey::AppFile(FILE_LOCK));
		let file = &self.paths.settings_file;
		let stamp = match self.cache.lookup(&(), file) {
			CacheLookup::Hit(hit) => return Ok(Some((*hit).clone())),
			CacheLookup::Miss(stamp) => Some(stamp),
			CacheLookup::Missing => None,
		};
		let Some(parsed) = fsx::load_json(file).map_err(|err| fsx::node_error_message(&err, "open", file))? else { return Ok(None) };
		let Some(mut record) = sanitize_user_settings(&parsed) else {
			fsx::set_aside_corrupt(file);
			return Ok(None);
		};
		let renamed = upgrade_to_v3(&mut record, &parsed);
		let backdrop = upgrade_to_v4(&mut record, &parsed);
		if self.drop_prompt_switches(&parsed) || renamed || backdrop {
			self.write_settings(&record)?;
		} else if let Some(stamp) = stamp {
			self.cache.put_stamp((), stamp, Arc::new(record.clone()));
		}
		Ok(Some(record))
	}

	/// Saves the record (sanitized) and returns what was written.
	pub fn write_settings(&self, raw: &Json) -> Result<Json, String> {
		let settings = sanitize_user_settings(raw).ok_or("settings record must be a JSON object")?;
		let _guard = self.locks.lock(LockKey::AppFile(FILE_LOCK));
		let file = &self.paths.settings_file;
		self.cache.invalidate_after(&(), || fsx::write_json_atomic(file, &settings))?;
		Ok(settings)
	}

	/// Every knob concrete: the saved choices over the factory defaults.
	pub fn effective_settings(&self) -> Result<Json, String> {
		Ok(resolve_settings(self.read_settings()?.as_ref()))
	}

	/// Prompt parts used to have an on/off switch; a saved version is now always in use. One that
	/// was switched off is deleted so nothing turns on by surprise. True when the old switch map
	/// was there (the caller rewrites the record without it).
	fn drop_prompt_switches(&self, parsed: &Json) -> bool {
		let switches = &parsed["agent"]["prompts"];
		if !matches!(switches, Json::Obj(_) | Json::Arr(_)) {
			return false;
		}
		for segment in self.overrides.list_overrides() {
			if switches.get(&segment).and_then(Json::as_bool) != Some(true)
				&& let Err(err) = self.overrides.delete_override(&segment)
			{
				eprintln!("[settings] could not delete the switched-off prompt part {segment}: {err}");
			}
		}
		true
	}
}

/// v2 to v3: the open space was saved as general.activeClass, a key the sanitizer drops, so it is
/// read from the raw file. True when the file needs saving.
fn upgrade_to_v3(record: &mut Json, parsed: &Json) -> bool {
	if record["version"].as_f64().is_some_and(|v| v >= 3.0) {
		return false;
	}
	let Some(obj) = record.as_obj_mut() else { return false };
	obj.insert("version", 3);
	let Some(old) = parsed["general"]["activeClass"].as_str().filter(|c| *c == "none" || is_space_id(c)) else { return false };
	let mut general = obj.get("general").and_then(Json::as_obj).cloned().unwrap_or_default();
	general.insert("activeSpace", old);
	obj.insert("general", general);
	true
}

/// v3 to v4: a dark color the learner typed as `appearance.background` becomes the plain-color
/// `look.backdrop`; every other old background is the fog, which needs no key. The old key stays
/// as stored. True when the file needs saving.
fn upgrade_to_v4(record: &mut Json, parsed: &Json) -> bool {
	if record["version"].as_f64().is_some_and(|v| v >= 4.0) {
		return false;
	}
	let Some(obj) = record.as_obj_mut() else { return false };
	obj.insert("version", 4);
	if obj.get("look").is_some_and(|look| look.get("backdrop").is_some()) {
		return false;
	}
	let Some(backdrop) = backdrop_from_old_background(&parsed["appearance"]["background"]) else { return false };
	let mut look = obj.get("look").and_then(Json::as_obj).cloned().unwrap_or_default();
	look.insert("backdrop", backdrop);
	obj.insert("look", look);
	true
}

#[cfg(test)]
mod tests {
	use gs_json::parse;

	use super::*;

	#[test]
	fn the_open_class_becomes_the_open_space() {
		let upgrade = |raw: &str| {
			let parsed = parse(raw).unwrap();
			let mut record = sanitize_user_settings(&parsed).unwrap();
			let save = upgrade_to_v3(&mut record, &parsed);
			(save, gs_json::stringify(&record))
		};
		assert_eq!(upgrade(r#"{"version":2,"general":{"activeClass":"cls_a1","sounds":false}}"#), (true, r#"{"version":3,"general":{"sounds":false,"activeSpace":"cls_a1"}}"#.to_owned()));
		assert_eq!(upgrade(r#"{"version":1,"general":{"activeClass":"none"}}"#), (true, r#"{"version":3,"general":{"activeSpace":"none"}}"#.to_owned()));
		assert_eq!(upgrade(r#"{"version":2}"#), (false, r#"{"version":3}"#.to_owned()));
		assert_eq!(upgrade(r#"{"version":2,"general":{"activeClass":"../x"}}"#), (false, r#"{"version":3,"general":{}}"#.to_owned()));
		assert_eq!(upgrade(r#"{"version":3,"general":{"activeClass":"cls_a1"}}"#), (false, r#"{"version":3,"general":{}}"#.to_owned()));
	}

	#[test]
	fn a_read_saves_the_moved_open_space_only() {
		let dir = std::env::temp_dir().join(format!("gs-settings-v3-{}", gs_base::ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let store = SettingsStore::new(&paths, &Locks::new());
		fsx::write_text_atomic(&paths.settings_file, r#"{"version":2,"general":{"activeClass":"spc_b2"}}"#).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["general"]["activeSpace"], Json::from("spc_b2"));
		assert_eq!(std::fs::read_to_string(&paths.settings_file).unwrap(), "{\n\t\"version\": 4,\n\t\"general\": {\n\t\t\"activeSpace\": \"spc_b2\"\n\t}\n}");
		let plain = r#"{"version":2,"general":{"sounds":true}}"#;
		fsx::write_text_atomic(&paths.settings_file, plain).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["version"], Json::from(4));
		assert_eq!(std::fs::read_to_string(&paths.settings_file).unwrap(), plain);
	}

	#[test]
	fn a_dark_typed_background_becomes_the_plain_color_and_every_other_one_the_fog() {
		let upgrade = |raw: &str| {
			let parsed = parse(raw).unwrap();
			let mut record = sanitize_user_settings(&parsed).unwrap();
			let save = upgrade_to_v4(&mut record, &parsed);
			(save, gs_json::stringify(&record))
		};
		assert_eq!(
			upgrade(r##"{"version":3,"appearance":{"background":"#12203A","fontFamily":"Inter"}}"##),
			(true, r##"{"version":4,"appearance":{"background":"#12203A","fontFamily":"Inter"},"look":{"backdrop":{"kind":"color","color":"#12203a"}}}"##.to_owned())
		);
		for fog in ["null", r##""#1b1b19""##, r##""#000000""##, r##""#0d1320""##, r##""#0e1712""##, r##""#c9c7bd""##, r##""#F4F1EA""##, r##""#7fa0c0""##, "5"] {
			let raw = format!(r#"{{"version":3,"appearance":{{"background":{fog}}}}}"#);
			assert_eq!(upgrade(&raw), (false, format!(r#"{{"version":4,"appearance":{{"background":{fog}}}}}"#)), "{fog}");
		}
		// A background already chosen, or a file already at 4, is left alone.
		let chosen = r##"{"version":3,"appearance":{"background":"#12203a"},"look":{"backdrop":{"kind":"fog"},"darkLayer":0.45}}"##;
		assert_eq!(upgrade(chosen), (false, chosen.replace(r#""version":3"#, r#""version":4"#)));
		let done = r##"{"version":4,"appearance":{"background":"#12203a"}}"##;
		assert_eq!(upgrade(done), (false, done.to_owned()));
		// The other look keys stay beside the new background.
		assert_eq!(upgrade(r##"{"version":3,"appearance":{"background":"#101010"},"look":{"darkLayer":0.45}}"##).1, r##"{"version":4,"appearance":{"background":"#101010"},"look":{"darkLayer":0.45,"backdrop":{"kind":"color","color":"#101010"}}}"##);
	}

	#[test]
	fn a_read_saves_the_plain_color_and_keeps_the_old_key() {
		let dir = std::env::temp_dir().join(format!("gs-settings-v4-{}", gs_base::ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let store = SettingsStore::new(&paths, &Locks::new());
		fsx::write_text_atomic(&paths.settings_file, r##"{"version":3,"appearance":{"background":"#101820"}}"##).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["look"]["backdrop"]["color"], Json::from("#101820"));
		assert_eq!(std::fs::read_to_string(&paths.settings_file).unwrap(), "{\n\t\"version\": 4,\n\t\"appearance\": {\n\t\t\"background\": \"#101820\"\n\t},\n\t\"look\": {\n\t\t\"backdrop\": {\n\t\t\t\"kind\": \"color\",\n\t\t\t\"color\": \"#101820\"\n\t\t}\n\t}\n}");
		// A light pick is the fog: nothing to save.
		let light = r##"{"version":3,"appearance":{"background":"#c9c7bd"}}"##;
		fsx::write_text_atomic(&paths.settings_file, light).unwrap();
		assert!(store.read_settings().unwrap().unwrap().get("look").is_none());
		assert_eq!(std::fs::read_to_string(&paths.settings_file).unwrap(), light);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn a_darkness_saved_under_the_least_reads_as_the_least_and_the_file_waits_for_a_save() {
		use gs_core::records::settings_look::DARKNESS_LEAST;

		let dir = std::env::temp_dir().join(format!("gs-settings-least-{}", gs_base::ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let store = SettingsStore::new(&paths, &Locks::new());
		for old in ["0.06", "0.07"] {
			let saved = format!(r#"{{"version":4,"look":{{"darkLayer":{old}}}}}"#);
			fsx::write_text_atomic(&paths.settings_file, &saved).unwrap();
			assert_eq!(store.read_settings().unwrap().unwrap()["look"]["darkLayer"], Json::from(DARKNESS_LEAST));
			assert_eq!(std::fs::read_to_string(&paths.settings_file).unwrap(), saved, "the file keeps {old} until the next save");
		}
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn cache_invalidates_on_same_size_writes_and_external_edits() {
		let dir = std::env::temp_dir().join(format!("gs-settings-cache-{}", gs_base::ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let store = SettingsStore::new(&paths, &Locks::new());
		store.write_settings(&gs_json::json!({ "version": 3, "general": { "teacherName": "Ada" } })).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["general"]["teacherName"], Json::from("Ada"));
		// Same-length overwrite inside the same clock tick must invalidate cache.
		store.write_settings(&gs_json::json!({ "version": 3, "general": { "teacherName": "Bob" } })).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["general"]["teacherName"], Json::from("Bob"));
		// External change with different size also reloads.
		fsx::write_text_atomic(&paths.settings_file, r#"{"version":3,"general":{"teacherName":"Grace"}}"#).unwrap();
		assert_eq!(store.read_settings().unwrap().unwrap()["general"]["teacherName"], Json::from("Grace"));
		let _ = std::fs::remove_dir_all(&dir);
	}
}
