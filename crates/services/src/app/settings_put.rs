//! `put_settings_section`: one section of the settings record replaced whole.
//! `patch_settings_section`: single fields of that section changed, the rest kept.

use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::records::settings_look::backdrop_picture;
use gs_json::{Json, Obj, json};

use super::settings_body::{NOT_A_RECORD, parse_section};
use super::settings_record::record_or_new;
use crate::App;
use crate::outcome::{Outcome, Stop, refuse};
use crate::spaces::resume_spaces;
use crate::turns::agent_catch_up::catch_up_lessons_later;

/// Replaces `section` with `body` and answers the saved settings record. A refusal is worded for
/// the learner.
pub fn put_settings_section(app: &Arc<App>, section: &str, body: &Json) -> Outcome<Json> {
	let parsed = match parse_section(section, body) {
		None => return refuse(format!("unknown settings section \"{section}\"")),
		Some(Err(error)) => return refuse(error),
		Some(Ok(parsed)) => parsed,
	};
	let graph_was_on = graph_is_on(app)?;
	let next = store_section(app, section, parsed)?;
	// Space files saved, groupings due and lessons taught while the graph was off wait for it to
	// come back on.
	if section == "graph" && !graph_was_on && graph_is_on(app)? {
		resume_spaces(app);
		catch_up_lessons_later(app, None);
	}
	Ok(next)
}

/// `body` holds the fields to change: a value sets its field, null removes it, and an object
/// changes only the fields it names (`{"tools": {"research": false}}` leaves the other tools). The
/// merged section goes through the parser a put of it would, so a bad value is refused the same way.
/// Answers the saved settings record.
pub fn patch_settings_section(app: &Arc<App>, section: &str, body: &Json) -> Outcome<Json> {
	if !PATCHABLE_SECTIONS.contains(&section) {
		return refuse(format!("settings section \"{section}\" cannot be patched"));
	}
	let Some(changes) = body.as_obj() else { return refuse(NOT_A_RECORD) };
	// The merge and the save share one hold, so no other save lands between them.
	let _held = app.locks.lock(LockKey::AppFile("settings.json"));
	let record = record_or_new(app.stores.settings.read_settings()?);
	let mut merged = record[section].as_obj().cloned().unwrap_or_default();
	merge_changes(&mut merged, changes);
	match parse_section(section, &Json::Obj(merged)) {
		Some(Ok(parsed)) => store_section(app, section, parsed).map_err(Stop::Throw),
		Some(Err(error)) => refuse(error),
		None => refuse(format!("unknown settings section \"{section}\"")),
	}
}

/// The sections a patch may change. The teacher saves its own rules into "agent", so a learner's
/// change there must not send the whole section back; each tap in Appearance sends one `look` field.
const PATCHABLE_SECTIONS: [&str; 3] = ["general", "agent", "look"];

/// Applies `changes` to `fields` as a patch does: null removes a field, an object over an object
/// merges into it, anything else replaces it.
pub fn merge_changes(fields: &mut Obj, changes: &Obj) {
	for (key, value) in changes.iter() {
		match (value, fields.get_mut(key)) {
			(Json::Null, _) => {
				fields.remove(key);
			}
			(Json::Obj(inner), Some(Json::Obj(existing))) => merge_changes(existing, inner),
			(Json::Obj(inner), _) => {
				let mut fresh = Obj::new();
				merge_changes(&mut fresh, inner);
				fields.insert(key.as_str(), Json::Obj(fresh));
			}
			_ => {
				fields.insert(key.as_str(), value.clone());
			}
		}
	}
}

/// The settings record with `section` set to `parsed`, saved. The learner's own picture goes once
/// the saved background no longer keeps its name: when another picture replaces it, or when it is
/// removed. Picking another background keeps it.
fn store_section(app: &App, section: &str, parsed: Json) -> Result<Json, String> {
	// Every other section is written back as read, so no other save may land in between.
	let _held = app.locks.lock(LockKey::AppFile("settings.json"));
	let mut next = record_or_new(app.stores.settings.read_settings()?);
	let old_picture = backdrop_picture(&next["look"]).map(str::to_owned);
	if let Some(fields) = next.as_obj_mut() {
		fields.insert(section, parsed);
	}
	app.stores.settings.write_settings(&next)?;
	app.misc.settings_saved.notify_one();
	app.events.emit(EventKind::RecordChanged, json!({}));
	if let Some(old) = old_picture.filter(|old| backdrop_picture(&next["look"]) != Some(old)) {
		app.stores.backgrounds.remove(&old);
	}
	Ok(next)
}

fn graph_is_on(app: &App) -> Result<bool, String> {
	Ok(app.stores.settings.effective_settings()?["graph"]["enabled"].truthy())
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::graph::topics::topic_grouping_pending;
	use crate::turns::agent_catch_up::tests::{handed_out, taught_lesson, waits_to_be_read};

	#[test]
	fn a_section_replaces_only_itself_and_the_record_starts_bare() {
		let root = scratch_dir("put-section");
		let app = test_app(&root);
		let saved = put_settings_section(&app, "general", &json!({ "teacherName": "Zed" })).unwrap();
		assert_eq!(stringify(&saved), r#"{"version":4,"general":{"teacherName":"Zed"}}"#);
		let saved = put_settings_section(&app, "graph", &json!({})).unwrap();
		assert_eq!(saved["general"]["teacherName"].as_str(), Some("Zed"));
		assert!(saved["graph"].as_obj().is_some());
		let saved = put_settings_section(&app, "general", &json!({})).unwrap();
		assert_eq!(stringify(&saved["general"]), "{}");
	}

	#[test]
	fn an_old_heading_weight_stays_until_the_appearance_section_is_saved() {
		let root = scratch_dir("put-retired-rendering");
		let app = test_app(&root);
		let old = r##"{"version":4,"appearance":{"mdRendering":{"headingWeight":800,"boldColor":"#f00"}}}"##;
		gs_base::fsx::write_text_atomic(&app.paths.settings_file, old).unwrap();
		let saved = put_settings_section(&app, "general", &json!({ "teacherName": "Zed" })).unwrap();
		assert_eq!(stringify(&saved["appearance"]), r##"{"mdRendering":{"headingWeight":800,"boldColor":"#f00"}}"##);
		let saved = put_settings_section(&app, "appearance", &json!({ "fontFamily": "Inter" })).unwrap();
		assert_eq!(stringify(&saved["appearance"]), r#"{"fontFamily":"Inter"}"#);
	}

	#[test]
	fn two_sections_saved_at_once_both_stay() {
		let root = scratch_dir("put-together");
		let app = test_app(&root);
		for round in 0..30 {
			let _ = std::fs::remove_file(&app.paths.settings_file);
			let start = Arc::new(std::sync::Barrier::new(2));
			let put = |section: &'static str, body: Json| {
				let (app, start) = (app.clone(), start.clone());
				std::thread::spawn(move || {
					start.wait();
					put_settings_section(&app, section, &body).unwrap();
				})
			};
			let threads = [put("general", json!({ "teacherName": "Zed" })), put("graph", json!({}))];
			threads.into_iter().for_each(|t| t.join().unwrap());
			let saved = app.stores.settings.read_settings().unwrap().unwrap();
			assert!(saved["general"].truthy() && saved["graph"].truthy(), "round {round}: {}", stringify(&saved));
		}
	}

	#[test]
	fn unknown_sections_and_bad_bodies_are_refused_with_their_words() {
		let root = scratch_dir("put-refused");
		let app = test_app(&root);
		assert_eq!(put_settings_section(&app, "nope", &json!({})), Err(Stop::Refuse(r#"unknown settings section "nope""#.to_owned())));
		for name in ["constructor", "isPrototypeOf", "__proto__"] {
			assert_eq!(put_settings_section(&app, name, &json!({})), Err(Stop::Refuse(format!(r#"unknown settings section "{name}""#))));
		}
		assert!(matches!(put_settings_section(&app, "general", &Json::Null), Err(Stop::Refuse(_))));
		assert!(app.stores.settings.read_settings().unwrap().is_none());
	}

	#[tokio::test]
	async fn turning_the_graph_on_asks_for_the_groupings_that_came_due_while_it_was_off() {
		let root = scratch_dir("graph-back-on");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		assert!(!topic_grouping_pending(&app, &id));
		put_settings_section(&app, "graph", &json!({ "enabled": true })).unwrap();
		assert!(topic_grouping_pending(&app, &id));
	}

	#[tokio::test]
	async fn turning_the_graph_on_reads_the_lessons_taught_while_it_was_off() {
		let root = scratch_dir("graph-back-on-lessons");
		let app = test_app(&root);
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		let lesson = taught_lesson(&app, None);
		put_settings_section(&app, "general", &json!({})).unwrap();
		assert!(!waits_to_be_read(&app, &lesson), "the graph is still off");
		put_settings_section(&app, "graph", &json!({ "enabled": true })).unwrap();
		handed_out(&app, &lesson).await;
	}

	#[test]
	fn a_patch_changes_one_general_field_and_keeps_every_other() {
		let root = scratch_dir("patch-field");
		let app = test_app(&root);
		put_settings_section(&app, "general", &json!({ "teacherName": "Zed", "sounds": false })).unwrap();
		put_settings_section(&app, "graph", &json!({ "enabled": true })).unwrap();
		let saved = patch_settings_section(&app, "general", &json!({ "onboarded": true })).unwrap();
		assert_eq!(stringify(&saved["general"]), r#"{"onboarded":true,"teacherName":"Zed","sounds":false}"#);
		assert_eq!(stringify(&saved["graph"]), r#"{"enabled":true}"#);
		assert_eq!(app.stores.settings.read_settings().unwrap().unwrap(), saved);
	}

	#[test]
	fn a_patch_with_null_removes_the_field() {
		let root = scratch_dir("patch-null");
		let app = test_app(&root);
		put_settings_section(&app, "general", &json!({ "teacherName": "Zed", "sounds": false })).unwrap();
		let saved = patch_settings_section(&app, "general", &json!({ "teacherName": Json::Null })).unwrap();
		assert_eq!(stringify(&saved["general"]), r#"{"sounds":false}"#);
	}

	/// A Teaching switch changes its own tool and leaves a rule the teacher saved meanwhile.
	#[test]
	fn an_agent_patch_changes_one_nested_field_and_keeps_the_rest() {
		let root = scratch_dir("patch-agent");
		let app = test_app(&root);
		put_settings_section(&app, "agent", &json!({ "tools": { "research": true, "explain": false }, "rules": { "voice": ["Keep answers short."] } })).unwrap();
		let saved = patch_settings_section(&app, "agent", &json!({ "tools": { "research": false } })).unwrap();
		let agent = &saved["agent"];
		assert_eq!(stringify(&agent["tools"]), r#"{"research":false,"explain":false}"#);
		assert_eq!(stringify(&agent["rules"]), r#"{"voice":["Keep answers short."]}"#);
		let saved = patch_settings_section(&app, "agent", &json!({ "rules": { "voice": Json::Null }, "useOwnTools": false })).unwrap();
		let agent = &saved["agent"];
		assert!(agent["rules"]["voice"].is_null(), "{agent:?}");
		assert_eq!(agent["useOwnTools"], json!(false));
	}

	#[test]
	fn a_patch_with_a_bad_value_is_refused_as_a_put_would_and_saves_nothing() {
		let root = scratch_dir("patch-bad");
		let app = test_app(&root);
		put_settings_section(&app, "general", &json!({ "sounds": false })).unwrap();
		let before = app.stores.settings.read_settings().unwrap();
		assert_eq!(patch_settings_section(&app, "general", &json!({ "onboarded": "yes" })), Err(Stop::Refuse("onboarded must be a boolean".to_owned())));
		assert_eq!(app.stores.settings.read_settings().unwrap(), before);
	}

	#[test]
	fn a_patch_needs_an_object_and_only_general_agent_and_look_can_be_patched() {
		let root = scratch_dir("patch-refused");
		let app = test_app(&root);
		for body in [Json::Null, json!([]), json!("x")] {
			assert_eq!(patch_settings_section(&app, "general", &body), Err(Stop::Refuse("Invalid JSON body".to_owned())));
		}
		assert_eq!(patch_settings_section(&app, "graph", &json!({})), Err(Stop::Refuse(r#"settings section "graph" cannot be patched"#.to_owned())));
		assert!(app.stores.settings.read_settings().unwrap().is_none());
	}

	#[test]
	fn a_look_patch_changes_one_field_and_keeps_the_rest() {
		let root = scratch_dir("patch-look");
		let app = test_app(&root);
		patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "color", "color": "#10141a" }, "darkLayer": 0.45 })).unwrap();
		let saved = patch_settings_section(&app, "look", &json!({ "darkLayer": 0.35 })).unwrap();
		assert_eq!(stringify(&saved["look"]), r##"{"backdrop":{"kind":"color","color":"#10141a"},"darkLayer":0.35}"##);
		// A new kind keeps the color, so going back to a plain color finds it.
		let saved = patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "fog" } })).unwrap();
		assert_eq!(stringify(&saved["look"]["backdrop"]), r##"{"kind":"fog","color":"#10141a"}"##);
		let saved = patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "color" } })).unwrap();
		assert_eq!(stringify(&saved["look"]["backdrop"]), r##"{"kind":"color","color":"#10141a"}"##);
		// A kind that has nothing of its own kept is refused.
		assert_eq!(
			patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "picture" } })),
			Err(Stop::Refuse("backdrop.picture must be a picture's file name like bg-0a1b2c3d.jpg".to_owned()))
		);
		assert_eq!(patch_settings_section(&app, "look", &json!({ "darkLayer": 1.1 })), Err(Stop::Refuse("darkLayer must be a number from 0.08 to 1".to_owned())));
	}

	#[test]
	fn the_picture_stays_under_another_background_and_goes_when_replaced_or_removed() {
		let root = scratch_dir("patch-look-picture");
		let app = test_app(&root);
		let first = app.stores.backgrounds.save(b"first").unwrap();
		let second = app.stores.backgrounds.save(b"second").unwrap();
		let picture = |name: &str| json!({ "backdrop": { "kind": "picture", "picture": name } });
		patch_settings_section(&app, "look", &picture(&first)).unwrap();
		patch_settings_section(&app, "look", &json!({ "darkLayer": 0.35 })).unwrap();
		patch_settings_section(&app, "look", &picture(&first)).unwrap();
		assert!(app.stores.backgrounds.read(&first).unwrap().is_some(), "still named");
		// A refused patch saves nothing and removes nothing.
		assert!(patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "picture", "picture": "x.png" } })).is_err());
		assert!(app.stores.backgrounds.read(&first).unwrap().is_some());
		patch_settings_section(&app, "look", &picture(&second)).unwrap();
		assert!(app.stores.backgrounds.read(&first).unwrap().is_none());
		// Another background keeps the picture, and one press goes back to it.
		patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "fog" } })).unwrap();
		assert!(app.stores.backgrounds.read(&second).unwrap().is_some(), "kept under the fog");
		let saved = patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "picture" } })).unwrap();
		assert_eq!(saved["look"]["backdrop"]["picture"].as_str(), Some(second.as_str()));
		// Remove picture: the fog, and the picture's name taken away.
		patch_settings_section(&app, "look", &json!({ "backdrop": { "kind": "fog", "picture": null } })).unwrap();
		assert!(app.stores.backgrounds.read(&second).unwrap().is_none());
	}

	#[test]
	fn use_own_tools_defaults_on_and_round_trips_through_agent_patch() {
		let root = scratch_dir("patch-own-tools");
		let app = test_app(&root);
		assert!(crate::app::settings_record::agent_use_own_tools(&app), "defaults on when unset");
		patch_settings_section(&app, "agent", &json!({ "useOwnTools": false })).unwrap();
		assert!(!crate::app::settings_record::agent_use_own_tools(&app));
		patch_settings_section(&app, "agent", &json!({ "useOwnTools": true })).unwrap();
		assert!(crate::app::settings_record::agent_use_own_tools(&app));
	}
}
