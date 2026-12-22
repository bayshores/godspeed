//! What the window reads on each launch before its first paint. Asking also
//! does what a launch does: it decides onboarding, records the version for "What's new",
//! refreshes the godspeed folder (once per start) and uses up this server's welcome screen.

use std::sync::Arc;

use gs_base::config::VERSION;
use gs_core::records::settings_resolution::resolve_settings;
use gs_json::{Json, json};

use super::agent_folder::{folder_notice_agent, refresh_agent_folder};
use super::onboarding::onboarding_needed;
use super::welcome::first_load_screen;
use super::whats_new::whats_new_since;
use crate::App;

pub fn boot_info(app: &Arc<App>) -> Json {
	// An unwritable data folder shows the app.
	let onboarding = onboarding_needed(app).unwrap_or(false);
	// Decided after onboarding, which marks existing users. Unwritable: skip the notes this launch.
	let whats_new = whats_new_since(app, VERSION).unwrap_or(None);
	refresh_agent_folder(app);
	// The move notice waits for a launch without onboarding or "What's new".
	let folder_notice = if !onboarding && whats_new.is_none() { folder_notice_agent(app) } else { None };
	// Asked even during onboarding, so finishing it doesn't open the welcome screen right after
	// "You're all set".
	let first_load = first_load_screen(app);
	let mut boot = json!({
		"onboarding": onboarding,
		"firstLoad": first_load,
		"whatsNewSince": whats_new,
		"folderNotice": folder_notice,
		"activeSpace": null,
		"startupSound": true,
		"sounds": true,
	});
	// Unreadable settings: No space. The steps above ended for the same reason, so it is logged once.
	let record = app.stores.settings.read_settings().inspect_err(|err| eprintln!("[boot] the settings were not read: {err}"));
	if let (Ok(record), Some(fields)) = (record, boot.as_obj_mut()) {
		let general = record.as_ref().map_or(Json::Null, |r| r["general"].clone());
		// A space deleted behind the app's back falls back to No space.
		let active = general["activeSpace"].as_str().filter(|id| !id.is_empty() && *id != "none" && app.stores.spaces.get_space(id).is_some());
		fields.insert("activeSpace", active);
		fields.insert("spaces", app.stores.spaces.list_spaces());
		fields.insert_present("teacherName", general.get("teacherName"));
		fields.insert("startupSound", general["startupSound"].as_bool() != Some(false));
		fields.insert("sounds", general["sounds"].as_bool() != Some(false));
		// The saved appearance and the look with every key concrete, so the first paint already has
		// its colors and background.
		fields.insert_present("appearance", record.as_ref().and_then(|r| r.get("appearance")));
		fields.insert("look", resolve_settings(record.as_ref())["look"].clone());
	}
	boot
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn a_first_launch_boots_into_onboarding_and_welcomes_once() {
		let root = scratch_dir("boot-first");
		let app = test_app(&root);
		let first = boot_info(&app);
		assert_eq!(first["onboarding"].as_bool(), Some(true));
		assert_eq!(first["firstLoad"].as_str(), Some("welcome"));
		assert_eq!(first["whatsNewSince"], Json::Null);
		assert_eq!(stringify(&first["spaces"]), "[]");
		assert_eq!(first["sounds"].as_bool(), Some(true));
		assert!(first.get("teacherName").is_none() && first.get("appearance").is_none());
		assert_eq!(stringify(&first["look"]), r#"{"backdrop":{"kind":"fog"},"darkLayer":0.3}"#, "the look with every key concrete");
		let again = boot_info(&app);
		assert_eq!(again["firstLoad"], Json::Null);
		assert_eq!(again["onboarding"].as_bool(), Some(true));
	}

	/// The file takes no reads while its folder takes saves, which is when a save could replace it.
	#[cfg(unix)]
	#[test]
	fn settings_that_cannot_be_read_open_the_app_and_are_not_replaced() {
		use std::os::unix::fs::PermissionsExt;
		let root = scratch_dir("boot-unreadable");
		test_app(&root).stores.settings.write_settings(&json!({ "general": { "onboarded": true, "lastSeenVersion": VERSION, "teacherName": "Zed" } })).unwrap();
		let app = test_app(&root);
		let file = &app.paths.settings_file;
		let before = std::fs::read(file).unwrap();
		std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
		let boot = boot_info(&app);
		std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).unwrap();
		assert_eq!(boot["onboarding"].as_bool(), Some(false), "the first-run setup opened over a learner's settings");
		assert_eq!(std::fs::read(file).unwrap(), before, "a bare record was saved over the settings");
		assert_eq!(boot_info(&app)["teacherName"].as_str(), Some("Zed"));
	}

	#[test]
	fn the_answer_keeps_the_keys_in_order_and_reads_the_learners_choices() {
		let root = scratch_dir("boot-general");
		let app = test_app(&root);
		app.stores.settings.write_settings(&json!({ "version": 2, "general": { "onboarded": true, "lastSeenVersion": VERSION, "teacherName": "Zed", "sounds": false, "activeSpace": "cls_gone" }, "appearance": { "background": "#123456", "proseFontSize": 18 }, "look": { "darkLayer": 0.45 } })).unwrap();
		let boot = boot_info(&app);
		assert_eq!(boot.as_obj().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["onboarding", "firstLoad", "whatsNewSince", "folderNotice", "activeSpace", "startupSound", "sounds", "spaces", "teacherName", "appearance", "look"]);
		assert_eq!(stringify(&boot["appearance"]), r##"{"background":"#123456"}"##);
		assert_eq!(stringify(&boot["look"]), r#"{"backdrop":{"kind":"fog"},"darkLayer":0.45}"#);
		assert_eq!(boot["activeSpace"], Json::Null);
		assert_eq!(boot["teacherName"].as_str(), Some("Zed"));
		assert_eq!(boot["sounds"].as_bool(), Some(false));
	}
}
