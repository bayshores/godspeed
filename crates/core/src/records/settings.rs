//! The settings record's defaults and its sanitizer.
//!
//! The record stores explicit choices only (absent keys resolve to the factory defaults), unknown
//! keys ride along untouched, and nothing read from disk or the network is trusted raw.

use gs_json::{Json, Obj, json};

use super::changelog::is_version;
use super::plugin_settings::sanitize_plugin_settings;
use super::settings_look::{look_defaults, sanitize_look};
use super::teaching_areas::{clean_line, sanitize_area_rules};
use crate::contracts::space::is_space_id;

/// v3: `general.activeSpace`. v4: `look`, read once from the retired `appearance.background`.
pub const CURRENT_SETTINGS_VERSION: i64 = 4;
pub const DEFAULT_TEACHER_NAME: &str = "Teacher";
pub const OUTSIDE_AGENT_PROVIDER: &str = "agent";
pub const OUTSIDE_AGENT_MODEL_ID: &str = "outside-agent";
pub const OUTSIDE_AGENT_CONTEXT_WINDOW: i64 = 200_000;
/// The longest teacher name kept.
const TEACHER_NAME_MAX: usize = 40;

/// Names `key in {}` is true for in JavaScript: an unknown key like these never rides along.
const OBJECT_PROTOTYPE_KEYS: [&str; 12] = [
	"constructor",
	"hasOwnProperty",
	"isPrototypeOf",
	"propertyIsEnumerable",
	"toLocaleString",
	"toString",
	"valueOf",
	"__proto__",
	"__defineGetter__",
	"__defineSetter__",
	"__lookupGetter__",
	"__lookupSetter__",
];

/// FACTORY_SETTINGS: every knob's default (absent keys in settings.json resolve to these).
pub fn factory_settings() -> Json {
	json!({
		"version": CURRENT_SETTINGS_VERSION,
		"general": { "autoUpdate": true, "activeSpace": "none", "teacherName": DEFAULT_TEACHER_NAME, "startupSound": true, "sounds": true, "deadlineReminders": true, "menuBarCountdown": true },
		"appearance": { "fontFamily": null },
		"look": look_defaults(),
		"graph": { "enabled": true, "extractionChunkTokens": 4096 },
		"compaction": { "thresholdTokens": 40000 },
	})
}

/// A teacher name made safe to show. "" = use the default.
pub fn sanitize_teacher_name(raw: &str) -> String {
	clean_line(raw, TEACHER_NAME_MAX)
}

fn sanitize_general(raw: &Json) -> Json {
	let mut out = Obj::new();
	if let Some(auto_update) = raw["autoUpdate"].as_bool() {
		out.insert("autoUpdate", auto_update);
	}
	if let Some(space) = raw["activeSpace"].as_str().filter(|c| *c == "none" || is_space_id(c)) {
		out.insert("activeSpace", space);
	}
	if let Some(onboarded) = raw["onboarded"].as_bool() {
		out.insert("onboarded", onboarded);
	}
	if is_version(&raw["lastSeenVersion"]) {
		out.insert("lastSeenVersion", raw["lastSeenVersion"].clone());
	}
	if let Some(name) = raw["teacherName"].as_str().map(sanitize_teacher_name).filter(|n| !n.is_empty()) {
		out.insert("teacherName", name);
	}
	if let Some(startup) = raw["startupSound"].as_bool() {
		out.insert("startupSound", startup);
	}
	if let Some(sounds) = raw["sounds"].as_bool() {
		out.insert("sounds", sounds);
	}
	if let Some(reminders) = raw["deadlineReminders"].as_bool() {
		out.insert("deadlineReminders", reminders);
	}
	if let Some(countdown) = raw["menuBarCountdown"].as_bool() {
		out.insert("menuBarCountdown", countdown);
	}
	Json::Obj(out)
}

/// The boolean entries of an object, or None when there are none. A `__proto__` entry is lost,
/// as in JS, where assigning it sets the prototype instead of a key.
fn sanitize_boolean_map(raw: &Json) -> Option<Json> {
	let map: Obj = raw.as_obj()?.iter().filter(|(k, v)| v.as_bool().is_some() && *k != "__proto__").map(|(k, v)| (k.clone(), v.clone())).collect();
	(!map.is_empty()).then_some(Json::Obj(map))
}

fn sanitize_agent(raw: &Json) -> Json {
	let mut out = Obj::new();
	if let Some(tools) = sanitize_boolean_map(&raw["tools"]) {
		out.insert("tools", tools);
	}
	let rules = sanitize_area_rules(&raw["rules"]);
	if rules.as_obj().is_some_and(|r| !r.is_empty()) {
		out.insert("rules", rules);
	}
	// Lenient read side: a bad shape drops the key and the default (on) resumes.
	if raw["graphTools"].as_obj().is_some() {
		match raw["graphTools"].get("enabled") {
			None => {
				out.insert("graphTools", Json::Obj(Obj::new()));
			}
			Some(Json::Bool(enabled)) => {
				out.insert("graphTools", json!({ "enabled": *enabled }));
			}
			Some(_) => {}
		}
	}
	if let Some(use_own_tools) = raw["useOwnTools"].as_bool() {
		out.insert("useOwnTools", use_own_tools);
	}
	Json::Obj(out)
}

/// Whether the learner's own agent skills, plugins, and MCP servers are enabled in interactive
/// lessons and chats (default on unless explicitly set to `false`).
pub fn use_own_tools_enabled(settings: Option<&Json>) -> bool {
	settings.and_then(|s| s["agent"]["useOwnTools"].as_bool()).unwrap_or(true)
}

/// Who writes a note's "My words": the teacher, or the learner at a lesson's end.
const VAULT_WORDS: [&str; 2] = ["teacher", "mine"];
const DEFAULT_VAULT_WORDS: &str = "teacher";

/// The vault section: the folder notes go in and who writes "My words". A bad value drops.
pub fn sanitize_vault(raw: &Json) -> Json {
	let mut out = Obj::new();
	if let Some(path) = raw["path"].as_str().map(gs_base::text::trim).filter(|p| !p.is_empty()) {
		out.insert("path", path);
	}
	if let Some(words) = raw["words"].as_str().filter(|w| VAULT_WORDS.contains(w)) {
		out.insert("words", words);
	}
	Json::Obj(out)
}

/// The vault folder and the words choice with the default filled in. `record` is the saved
/// settings, None on first boot.
pub fn resolve_vault(record: Option<&Json>) -> (Option<String>, &'static str) {
	let vault = record.map_or(&Json::Null, |r| &r["vault"]);
	let words = VAULT_WORDS.iter().find(|w| vault["words"].as_str() == Some(w)).copied().unwrap_or(DEFAULT_VAULT_WORDS);
	(vault["path"].as_str().map(str::to_owned), words)
}

/// The app icons Settings offers besides the app's own, as `appearance.appIcon` names them.
pub const APP_ICONS: [&str; 2] = ["paper", "classic"];

fn sanitize_appearance(raw: &Json) -> Json {
	let mut out = Obj::new();
	// Retired by `look`: an old file's background stays as stored for an older app until the next
	// save of Appearance; version 4 read it once.
	out.insert_present("background", raw.get("background"));
	if let Some(font) = raw.get("fontFamily") {
		let named = font.as_str().filter(|f| !gs_base::text::trim(f).is_empty());
		out.insert("fontFamily", named.map_or(Json::Null, Json::from));
	}
	if let Some(icon) = raw.get("appIcon") {
		let offered = icon.as_str().filter(|name| APP_ICONS.contains(name));
		out.insert("appIcon", offered.map_or(Json::Null, Json::from));
	}
	// Retired: an old file's heading weight and bold and italic colors stay as stored and are never read.
	out.insert_present("mdRendering", raw.get("mdRendering"));
	Json::Obj(out)
}

fn sanitize_graph(raw: &Json) -> Json {
	let mut out = Obj::new();
	if let Some(enabled) = raw["enabled"].as_bool() {
		out.insert("enabled", enabled);
	}
	// A retired knob: an old file's value stays as stored and is never read.
	out.insert_present("extractionChunkTokens", raw.get("extractionChunkTokens"));
	Json::Obj(out)
}

/// One section's cleaner.
type Section = fn(&Json) -> Json;

/// Arbitrary JSON (disk file, network body) as a valid settings record: known fields validated
/// (invalid ones drop or clamp), unknown keys kept as they are. None when it is not an object.
pub fn sanitize_user_settings(raw: &Json) -> Option<Json> {
	let record = raw.as_obj()?;
	let mut out = Obj::new();
	let version = raw["version"].as_f64().filter(|v| v.is_finite() && v.fract() == 0.0 && *v >= 1.0);
	out.insert("version", version.unwrap_or(CURRENT_SETTINGS_VERSION as f64));
	// `compaction` held only a retired knob: an old file's section rides along as stored.
	let sections: [(&str, Section); 7] = [("general", sanitize_general), ("agent", sanitize_agent), ("appearance", sanitize_appearance), ("look", sanitize_look), ("graph", sanitize_graph), ("plugins", sanitize_plugin_settings), ("vault", sanitize_vault)];
	for (key, sanitize) in sections {
		if raw[key].as_obj().is_some() {
			out.insert(key, sanitize(&raw[key]));
		}
	}
	// `chat` and `models` are removed sections: a fossil copy must never come back through a read.
	for (key, value) in record {
		if key != "chat" && key != "models" && !out.contains_key(key) && !OBJECT_PROTOTYPE_KEYS.contains(&key.as_str()) {
			out.insert(key.clone(), value.clone());
		}
	}
	Some(Json::Obj(out))
}

#[cfg(test)]
mod tests {
	use gs_json::{parse, stringify};

	use super::*;

	fn clean(raw: &str) -> String {
		stringify(&sanitize_user_settings(&parse(raw).unwrap()).unwrap())
	}

	#[test]
	fn clamps_drops_and_keeps_unknown_keys() {
		let messy = r##"{"version":7,"general":{"teacherName":5,"sounds":"x","activeSpace":"zzz","autoUpdate":true,"keep":1},"chat":{},"future":{"a":[1]},"appearance":{"background":"#FFFFFF","proseFontSize":18,"fontFamily":"  ","mdRendering":{"headingWeight":5000.4,"boldColor":"zzz","italicColor":null}},"graph":{"extractionChunkTokens":10,"enabled":"y"},"compaction":{"thresholdTokens":-5},"agent":{"tools":{"a":true,"b":"x"},"graphTools":{"enabled":"x"},"rules":{"voice":[" a ","a",3],"nope":["x"]}}}"##;
		assert_eq!(
			clean(messy),
			r##"{"version":7,"general":{"autoUpdate":true},"agent":{"tools":{"a":true},"rules":{"voice":["a"]}},"appearance":{"background":"#FFFFFF","fontFamily":null,"mdRendering":{"headingWeight":5000.4,"boldColor":"zzz","italicColor":null}},"graph":{"extractionChunkTokens":10},"future":{"a":[1]},"compaction":{"thresholdTokens":-5}}"##
		);
	}

	#[test]
	fn an_app_icon_is_one_of_the_offered_ones_or_the_app_s_own() {
		assert_eq!(clean(r#"{"appearance":{"appIcon":"classic"}}"#), r#"{"version":4,"appearance":{"appIcon":"classic"}}"#);
		for other in [r#""gold""#, "7", "null"] {
			assert_eq!(clean(&format!(r#"{{"appearance":{{"appIcon":{other}}}}}"#)), r#"{"version":4,"appearance":{"appIcon":null}}"#, "{other}");
		}
	}

	#[test]
	fn the_vault_keeps_a_path_and_a_known_words_choice() {
		assert_eq!(clean(r#"{"vault":{"path":" /Users/me/Notes ","words":"mine","x":1}}"#), r#"{"version":4,"vault":{"path":"/Users/me/Notes","words":"mine"}}"#);
		assert_eq!(clean(r#"{"vault":{"path":"  ","words":"nobody"}}"#), r#"{"version":4,"vault":{}}"#);
		assert_eq!(clean(r#"{"vault":{"path":5,"words":true}}"#), r#"{"version":4,"vault":{}}"#);
	}

	#[test]
	fn the_vault_words_default_to_the_teacher() {
		assert_eq!(resolve_vault(None), (None, "teacher"));
		assert_eq!(resolve_vault(Some(&parse(r#"{"vault":{"path":"/n","words":"mine"}}"#).unwrap())), (Some("/n".to_owned()), "mine"));
		assert_eq!(resolve_vault(Some(&parse(r#"{"vault":{"words":"x"}}"#).unwrap())), (None, "teacher"));
	}

	#[test]
	fn version_and_shapes() {
		assert_eq!(clean("{}"), r#"{"version":4}"#);
		assert_eq!(clean(r#"{"version":0}"#), r#"{"version":4}"#);
		assert_eq!(clean(r#"{"version":1.5}"#), r#"{"version":4}"#);
		assert_eq!(clean(r#"{"version":"2","general":[],"constructor":1,"x":2}"#), r#"{"version":4,"general":[],"x":2}"#);
		assert!(sanitize_user_settings(&parse("[1]").unwrap()).is_none());
		assert!(sanitize_user_settings(&Json::Null).is_none());
		assert_eq!(clean(r#"{"agent":{"graphTools":{}}}"#), r#"{"version":4,"agent":{"graphTools":{}}}"#);
		assert_eq!(clean(r#"{"plugins":{"memes":{"enabled":false},"Bad Id":{}}}"#), r#"{"version":4,"plugins":{"memes":{"enabled":false}}}"#);
		assert_eq!(clean(r#"{"agent":{"graphTools":{"enabled":false}}}"#), r#"{"version":4,"agent":{"graphTools":{"enabled":false}}}"#);
	}

	#[test]
	fn the_look_section_is_cleaned_and_the_old_background_rides_along() {
		assert_eq!(clean(r#"{"look":{"darkLayer":0.45,"grain":true,"motion":"zen"}}"#), r#"{"version":4,"look":{"darkLayer":0.45}}"#);
		assert_eq!(clean(r#"{"appearance":{"background":5}}"#), r#"{"version":4,"appearance":{"background":5}}"#);
	}

	#[test]
	fn deadline_reminders_keep_only_a_boolean() {
		assert_eq!(clean(r#"{"general":{"deadlineReminders":false}}"#), r#"{"version":4,"general":{"deadlineReminders":false}}"#);
		assert_eq!(clean(r#"{"general":{"deadlineReminders":"no"}}"#), r#"{"version":4,"general":{}}"#);
	}

	#[test]
	fn menu_bar_countdown_keeps_only_a_boolean() {
		assert_eq!(clean(r#"{"general":{"menuBarCountdown":false}}"#), r#"{"version":4,"general":{"menuBarCountdown":false}}"#);
		assert_eq!(clean(r#"{"general":{"menuBarCountdown":"no"}}"#), r#"{"version":4,"general":{}}"#);
	}

	#[test]
	fn a_teacher_name_is_one_clean_line() {
		assert_eq!(sanitize_teacher_name("  Zed\n the  great "), "Zed the great");
	}

	#[test]
	fn use_own_tools_defaults_on_and_keeps_only_a_boolean() {
		assert!(use_own_tools_enabled(None));
		assert!(use_own_tools_enabled(Some(&parse("{}").unwrap())));
		assert!(!use_own_tools_enabled(Some(&parse(r#"{"agent":{"useOwnTools":false}}"#).unwrap())));
		assert!(use_own_tools_enabled(Some(&parse(r#"{"agent":{"useOwnTools":true}}"#).unwrap())));
		assert_eq!(clean(r#"{"agent":{"useOwnTools":false}}"#), r#"{"version":4,"agent":{"useOwnTools":false}}"#);
		assert_eq!(clean(r#"{"agent":{"useOwnTools":"yes"}}"#), r#"{"version":4,"agent":{}}"#);
	}
}
