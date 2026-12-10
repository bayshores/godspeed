//! The PUT body parsers, one per settings
//! section. Replace-whole: the body is the complete section, unknown body keys are dropped and
//! every known field is strict (a bad type is an error message for the 400, never a clamp).

use gs_base::text;
use gs_core::contracts::space::is_space_id;
use gs_core::records::changelog::is_version;
use gs_core::records::settings::{APP_ICONS, sanitize_teacher_name};
use gs_core::records::settings_look::{LOOK_KEYS, check_look_field};
use gs_core::records::teaching_areas::{TEACHING_AREAS, sanitize_area_rules};
use gs_core::session::tool_switches::WRITABLE_TOOL_KEYS;
use gs_json::{Json, Obj};

/// The settings sections, in the order `put_settings_section` takes them.
pub(crate) const SETTINGS_SECTIONS: [&str; 5] = ["general", "agent", "appearance", "look", "graph"];

/// The 400's message for a body that is not an object.
pub(crate) const NOT_A_RECORD: &str = "Invalid JSON body";

/// The parsed section, or the 400's message.
type Parsed = Result<Json, String>;

/// The section's parser, or None for a section that does not exist.
pub fn parse_section(section: &str, body: &Json) -> Option<Parsed> {
	Some(match section {
		"general" => parse_general(body),
		"agent" => parse_agent(body),
		"appearance" => parse_appearance(body),
		"look" => parse_look(body),
		"graph" => parse_graph(body),
		_ => return None,
	})
}

/// The body as an object; null, arrays and scalars are not records.
fn as_record(body: &Json) -> Result<&Obj, String> {
	body.as_obj().ok_or_else(|| NOT_A_RECORD.to_owned())
}

fn type_error(field: &str, kind: &str) -> String {
	format!("{field} must be {kind}")
}

/// A boolean field: absent is fine, present must be a boolean.
fn boolean(raw: &Obj, key: &str) -> Result<Option<bool>, String> {
	match raw.get(key) {
		None => Ok(None),
		Some(Json::Bool(b)) => Ok(Some(*b)),
		Some(_) => Err(type_error(key, "a boolean")),
	}
}

fn parse_general(body: &Json) -> Parsed {
	let raw = as_record(body)?;
	let mut out = Obj::new();
	if let Some(v) = boolean(raw, "autoUpdate")? {
		out.insert("autoUpdate", v);
	}
	if let Some(v) = raw.get("activeSpace") {
		match v.as_str() {
			Some(id) if id == "none" || is_space_id(id) => out.insert("activeSpace", id),
			_ => return Err("activeSpace must be a space id or \"none\"".to_owned()),
		};
	}
	if let Some(v) = boolean(raw, "onboarded")? {
		out.insert("onboarded", v);
	}
	if let Some(v) = raw.get("lastSeenVersion") {
		if !is_version(v) {
			return Err("lastSeenVersion must be a version like \"0.4.1\"".to_owned());
		}
		out.insert("lastSeenVersion", v.clone());
	}
	if let Some(v) = raw.get("teacherName") {
		let Some(name) = v.as_str() else { return Err(type_error("teacherName", "a string")) };
		// "" (or only spaces) clears it back to the default name.
		let name = sanitize_teacher_name(name);
		if !name.is_empty() {
			out.insert("teacherName", name);
		}
	}
	if let Some(v) = boolean(raw, "startupSound")? {
		out.insert("startupSound", v);
	}
	if let Some(v) = boolean(raw, "sounds")? {
		out.insert("sounds", v);
	}
	if let Some(v) = boolean(raw, "deadlineReminders")? {
		out.insert("deadlineReminders", v);
	}
	if let Some(v) = boolean(raw, "menuBarCountdown")? {
		out.insert("menuBarCountdown", v);
	}
	Ok(Json::Obj(out))
}

/// A boolean map (tool switches): every value must be boolean.
fn parse_boolean_map(value: Option<&Json>, field: &str) -> Result<Option<Obj>, String> {
	let Some(value) = value else { return Ok(None) };
	let Some(raw) = value.as_obj() else { return Err(type_error(field, "an object")) };
	let mut out = Obj::new();
	for (key, entry) in raw.iter() {
		let Json::Bool(b) = entry else { return Err(format!("{field}.{key} must be a boolean")) };
		out.insert(key.as_str(), *b);
	}
	Ok(Some(out))
}

fn parse_agent(body: &Json) -> Parsed {
	let raw = as_record(body)?;
	let mut out = Obj::new();
	if let Some(tools) = parse_boolean_map(raw.get("tools"), "tools")? {
		// A bogus key that was saved would drift once the bridge honors it, so it is refused here.
		if let Some(key) = tools.keys().find(|k| !WRITABLE_TOOL_KEYS.contains(&k.as_str())) {
			return Err(format!("unknown tool \"{key}\" (supported: {})", WRITABLE_TOOL_KEYS.join(", ")));
		}
		out.insert("tools", Json::Obj(tools));
	}
	if let Some(rules) = raw.get("rules") {
		let Some(rules_obj) = rules.as_obj() else { return Err(type_error("rules", "an object")) };
		let areas: Vec<&str> = TEACHING_AREAS.iter().map(|a| a.id).collect();
		for (key, list) in rules_obj.iter() {
			if !areas.contains(&key.as_str()) {
				return Err(format!("unknown area \"{key}\" (supported: {})", areas.join(", ")));
			}
			if !list.as_arr().is_some_and(|items| items.iter().all(|r| r.as_str().is_some())) {
				return Err(format!("rules.{key} must be a list of strings"));
			}
		}
		out.insert("rules", sanitize_area_rules(rules));
	}
	if let Some(graph_tools) = raw.get("graphTools") {
		let Some(graph_tools) = graph_tools.as_obj() else { return Err(type_error("graphTools", "an object")) };
		let mut kept = Obj::new();
		match graph_tools.get("enabled") {
			None => {}
			Some(Json::Bool(b)) => {
				kept.insert("enabled", *b);
			}
			Some(_) => return Err("graphTools.enabled must be a boolean".to_owned()),
		}
		out.insert("graphTools", Json::Obj(kept));
	}
	if let Some(v) = boolean(raw, "useOwnTools")? {
		out.insert("useOwnTools", v);
	}
	Ok(Json::Obj(out))
}

fn parse_appearance(body: &Json) -> Parsed {
	let raw = as_record(body)?;
	let mut out = Obj::new();
	if let Some(v) = raw.get("fontFamily") {
		let usable = match v {
			Json::Null => true,
			Json::Str(s) => !text::trim(s).is_empty(),
			_ => false,
		};
		if !usable {
			return Err("fontFamily must be a non-empty string or null".to_owned());
		}
		out.insert("fontFamily", v.clone());
	}
	if let Some(v) = raw.get("appIcon") {
		let offered = v.is_null() || v.as_str().is_some_and(|name| APP_ICONS.contains(&name));
		if !offered {
			return Err(format!("appIcon must be one of {APP_ICONS:?} or null"));
		}
		out.insert("appIcon", v.clone());
	}
	Ok(Json::Obj(out))
}

/// Each key through the check the read side uses, so a value saved here always reads back.
fn parse_look(body: &Json) -> Parsed {
	let raw = as_record(body)?;
	let mut out = Obj::new();
	for key in LOOK_KEYS {
		if let Some(checked) = raw.get(key).and_then(|value| check_look_field(key, value)) {
			out.insert(key, checked?);
		}
	}
	Ok(Json::Obj(out))
}

fn parse_graph(body: &Json) -> Parsed {
	let raw = as_record(body)?;
	let mut out = Obj::new();
	if let Some(v) = boolean(raw, "enabled")? {
		out.insert("enabled", v);
	}
	Ok(Json::Obj(out))
}

#[cfg(test)]
mod tests {
	use super::*;
	use gs_json::{json, parse, stringify};

	fn run(section: &str, body: &str) -> Result<String, String> {
		parse_section(section, &parse(body).unwrap()).unwrap().map(|v| stringify(&v))
	}

	#[test]
	fn general_keeps_known_keys_in_parser_order() {
		assert_eq!(run("general", r#"{"sounds":false,"teacherName":"  Zed\n ","x":1,"autoUpdate":true}"#).unwrap(), r#"{"autoUpdate":true,"teacherName":"Zed","sounds":false}"#);
		assert_eq!(run("general", r#"{"teacherName":"  "}"#).unwrap(), "{}");
		assert_eq!(run("general", r#"{"activeSpace":"zzz"}"#).unwrap_err(), "activeSpace must be a space id or \"none\"");
		assert_eq!(run("general", r#"{"lastSeenVersion":"1.2"}"#).unwrap_err(), "lastSeenVersion must be a version like \"0.4.1\"");
		assert_eq!(run("general", "[]").unwrap_err(), "Invalid JSON body");
		assert_eq!(run("general", "null").unwrap_err(), "Invalid JSON body");
		assert_eq!(run("general", r#"{"onboarded":null}"#).unwrap_err(), "onboarded must be a boolean");
		assert_eq!(run("general", r#"{"deadlineReminders":false,"sounds":true}"#).unwrap(), r#"{"sounds":true,"deadlineReminders":false}"#);
		assert_eq!(run("general", r#"{"deadlineReminders":"off"}"#).unwrap_err(), "deadlineReminders must be a boolean");
		assert_eq!(run("general", r#"{"menuBarCountdown":false}"#).unwrap(), r#"{"menuBarCountdown":false}"#);
		assert_eq!(run("general", r#"{"menuBarCountdown":"off"}"#).unwrap_err(), "menuBarCountdown must be a boolean");
	}

	#[test]
	fn agent_checks_tools_rules_and_graph_tools() {
		assert_eq!(run("agent", r#"{"tools":{"pdf":false}}"#).unwrap(), r#"{"tools":{"pdf":false}}"#);
		assert_eq!(run("agent", r#"{"tools":{"x":true}}"#).unwrap_err(), "unknown tool \"x\" (supported: research, demo, visual, pdf, explain)");
		assert_eq!(run("agent", r#"{"tools":{"pdf":1}}"#).unwrap_err(), "tools.pdf must be a boolean");
		assert_eq!(run("agent", r#"{"rules":{"nope":[]}}"#).unwrap_err(), "unknown area \"nope\" (supported: voice, teaching, questions, facts, demos, files)");
		assert_eq!(run("agent", r#"{"rules":{"voice":[1]}}"#).unwrap_err(), "rules.voice must be a list of strings");
		assert_eq!(run("agent", r#"{"rules":{"voice":[" a ","a"]}}"#).unwrap(), r#"{"rules":{"voice":["a"]}}"#);
		assert_eq!(run("agent", r#"{"graphTools":{"enabled":false,"z":1}}"#).unwrap(), r#"{"graphTools":{"enabled":false}}"#);
		assert_eq!(run("agent", r#"{"graphTools":{}}"#).unwrap(), r#"{"graphTools":{}}"#);
		assert_eq!(run("agent", r#"{"graphTools":{"enabled":"y"}}"#).unwrap_err(), "graphTools.enabled must be a boolean");
		assert_eq!(run("agent", r#"{"useOwnTools":false}"#).unwrap(), r#"{"useOwnTools":false}"#);
		assert_eq!(run("agent", r#"{"useOwnTools":true}"#).unwrap(), r#"{"useOwnTools":true}"#);
		assert_eq!(run("agent", r#"{"useOwnTools":"on"}"#).unwrap_err(), "useOwnTools must be a boolean");
	}

	#[test]
	fn appearance_is_strict() {
		assert_eq!(run("appearance", r#"{"fontFamily":" "}"#).unwrap_err(), "fontFamily must be a non-empty string or null");
		assert_eq!(run("appearance", r#"{"appIcon":"classic"}"#).unwrap(), r#"{"appIcon":"classic"}"#);
		assert_eq!(run("appearance", r#"{"appIcon":null}"#).unwrap(), r#"{"appIcon":null}"#);
		assert_eq!(run("appearance", r#"{"appIcon":"gold"}"#).unwrap_err(), r#"appIcon must be one of ["paper", "classic"] or null"#);
	}

	#[test]
	fn the_reading_size_and_the_heading_weight_and_bold_and_italic_colors_can_no_longer_be_set() {
		assert_eq!(run("appearance", r##"{"proseFontSize":15,"mdRendering":{"headingWeight":700,"boldColor":"#fff"}}"##).unwrap(), "{}");
		assert_eq!(run("appearance", r#"{"mdRendering":"x"}"#).unwrap(), "{}");
	}

	#[test]
	fn the_background_is_set_in_look_now() {
		assert_eq!(run("appearance", r##"{"background":"#123456","fontFamily":"Inter"}"##).unwrap(), r#"{"fontFamily":"Inter"}"#);
	}

	#[test]
	fn look_keeps_known_keys_in_order_and_names_a_bad_value() {
		assert_eq!(
			run("look", r##"{"grain":true,"backdrop":{"kind":"color","color":"#10141a","x":1},"darkLayer":0.45,"motion":"light"}"##).unwrap(),
			r##"{"backdrop":{"kind":"color","color":"#10141a"},"darkLayer":0.45}"##
		);
		assert_eq!(run("look", r#"{"backdrop":{"kind":"aurora","speed":2}}"#).unwrap(), r#"{"backdrop":{"kind":"aurora","speed":2}}"#);
		assert_eq!(run("look", r#"{"darkLayer":0.9}"#).unwrap_err(), "darkLayer must be a number from 0.03 to 0.6");
		assert_eq!(run("look", r#"{"backdrop":{"kind":"picture","picture":"me.png"}}"#).unwrap_err(), "backdrop.picture must be a picture's file name like bg-0a1b2c3d.jpg");
		assert_eq!(run("look", "[]").unwrap_err(), "Invalid JSON body");
	}

	#[test]
	fn the_batch_size_and_the_threshold_can_no_longer_be_set() {
		assert_eq!(run("graph", r#"{"enabled":false,"extractionChunkTokens":700}"#).unwrap(), r#"{"enabled":false}"#);
		assert!(parse_section("compaction", &json!({ "thresholdTokens": 90000 })).is_none());
		assert!(parse_section("other", &json!({})).is_none());
	}
}
