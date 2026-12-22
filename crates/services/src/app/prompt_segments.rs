//! The teacher's prompt, as Settings lists, saves and resets it: the segments the app ships, each
//! with the learner's saved version. A saved version is used in place of the source; deleting it
//! brings the source back.

use gs_agent::teacher::prompt_segments::{AgentKind, PromptSegment, all_segment_paths, effective_prompt_segments};
use gs_core::records::prompt_segments::is_valid_segment_path;
use gs_json::{Json, json};

use crate::App;
use crate::outcome::{Outcome, Stop, refuse};

/// The agents a session started today runs on: a chat, which on files reads every part a chat
/// can, and homework.
const NEW_SESSIONS: [AgentKind; 2] = [AgentKind::ChatFiles, AgentKind::Homework];
/// The agents only an older lesson still goes on with.
const OLDER_SESSIONS: [AgentKind; 3] = [AgentKind::Teacher, AgentKind::Prober, AgentKind::Practice];

/// Every segment a new session composes, each listed once. One only older lessons read is listed
/// while the learner has a saved version of it, so they can still see and reset that version.
pub fn prompt_segments(app: &App) -> Json {
	let of = |kind| effective_prompt_segments(kind, &app.stores.prompt_overrides);
	let older = OLDER_SESSIONS.into_iter().flat_map(of).filter(|s| s.override_text.is_some());
	let mut listed: Vec<PromptSegment> = Vec::new();
	for segment in NEW_SESSIONS.into_iter().flat_map(of).chain(older) {
		if !listed.iter().any(|seen| seen.path == segment.path) {
			listed.push(segment);
		}
	}
	let segments: Vec<Json> = listed.into_iter().map(|s| json!({ "path": s.path, "sourceText": s.source_text, "overrideText": s.override_text, "shared": s.shared })).collect();
	json!({ "segments": segments })
}

/// Saves the learner's version `text` of one segment.
pub fn save_prompt_segment(app: &App, path: &str, text: &str) -> Outcome<()> {
	if !is_valid_segment_path(path) {
		return refuse(INVALID_PATH);
	}
	if !all_segment_paths().contains(&path) {
		return refuse(format!("\"{path}\" is not a current source segment"));
	}
	app.stores.prompt_overrides.write_override(path, text).map_err(Stop::Throw)
}

/// Resets one segment to the shipped text (already reset counts as done).
pub fn reset_prompt_segment(app: &App, path: &str) -> Outcome<()> {
	if !is_valid_segment_path(path) {
		return refuse(INVALID_PATH);
	}
	app.stores.prompt_overrides.delete_override(path).map_err(Stop::Throw)
}

const INVALID_PATH: &str = "invalid segment path";

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn the_list_shows_source_and_saved_text_with_shared_parts_once() {
		let root = scratch_dir("segments-list");
		let app = test_app(&root);
		save_prompt_segment(&app, "teacher/20-teaching.md", "Mine").unwrap();
		let list = prompt_segments(&app);
		let segments = list["segments"].as_arr().unwrap();
		let paths: Vec<&str> = segments.iter().filter_map(|s| s["path"].as_str()).collect();
		assert_eq!(paths.iter().filter(|p| **p == "shared/10-voice.md").count(), 1);
		assert_eq!(paths[0], "system-prompt.md");
		let teaching = segments.iter().find(|s| s["path"].as_str() == Some("teacher/20-teaching.md")).unwrap();
		assert_eq!((teaching["overrideText"].as_str(), teaching["shared"].as_bool()), (Some("Mine"), Some(false)));
		assert!(teaching["sourceText"].as_str().unwrap().len() > 100);
		assert_eq!(segments[0]["overrideText"], Json::Null);
		assert_eq!(segments[0].as_obj().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["path", "sourceText", "overrideText", "shared"]);
	}

	#[test]
	fn saving_and_resetting_refuse_what_is_not_a_current_segment() {
		let root = scratch_dir("segments-save");
		let app = test_app(&root);
		let invalid = || -> Outcome<()> { Err(Stop::Refuse(INVALID_PATH.to_owned())) };
		assert_eq!(save_prompt_segment(&app, "teacher/notes.md", "x"), invalid());
		assert_eq!(save_prompt_segment(&app, "talk/00-base.md", "x"), invalid());
		assert_eq!(save_prompt_segment(&app, "teacher/98-gone.md", "x"), Err(Stop::Refuse("\"teacher/98-gone.md\" is not a current source segment".to_owned())));
		assert_eq!(all_segment_paths().len(), 29);
		assert_eq!(save_prompt_segment(&app, "system-prompt.md", ""), Ok(()));
		assert_eq!(app.stores.prompt_overrides.list_overrides(), ["system-prompt.md"]);
		assert_eq!(reset_prompt_segment(&app, "system-prompt.md"), Ok(()));
		assert_eq!(reset_prompt_segment(&app, "system-prompt.md"), Ok(()), "already reset counts as done");
		assert_eq!(reset_prompt_segment(&app, "teacher/notes.md"), invalid());
		assert_eq!(app.stores.prompt_overrides.list_overrides(), Vec::<String>::new());
	}
}
