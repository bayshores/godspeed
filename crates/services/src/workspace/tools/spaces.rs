//! The space tools: the agent sets up the learner's spaces (create, edit, close, cover note, add
//! files, link folders, deadlines). Deleting a space is app-only on purpose.

use gs_base::{text, time};
use gs_json::{Json, json};

use crate::app::agent_actions::note_agent_action;
use crate::spaces::space_actions::{CLOSED_SPACE, Mark, folder_name, no_space_text, space_actions};
use crate::spaces::{AGENT_FILE_READING_REFUSAL, unlink_folder};

use super::ToolCall;
use super::reply::{failure, outcome, result};

/// Runs one space tool; None for a name that is not one.
pub(crate) async fn space_tool(call: &ToolCall<'_>, name: &str, args: &Json) -> Option<Json> {
	// The learner asked in godspeed itself, so the window opens what it starts even with Follow off.
	let actions = space_actions(call.app, call.caller, Mark::Started);
	match name {
		"set_space_note" => Some(set_space_note(call, args)),
		"unlink_space_folder" => Some(unlink_space_folder(call, args)),
		_ => actions.run(name, args).await.map(outcome),
	}
}

fn set_space_note(call: &ToolCall<'_>, args: &Json) -> Json {
	let space_id = args["space_id"].str_or_empty();
	let Some(space) = call.app.stores.spaces.get_space(space_id) else {
		return failure(&no_space_text(space_id));
	};
	if space["closed"].truthy() {
		return failure(CLOSED_SPACE);
	}
	let note = text::trim(args["text"].str_or_empty());
	if note.is_empty() {
		return failure("text cannot be empty.");
	}
	match call.app.stores.spaces.update_space(space_id, &json!({ "note": { "text": note, "at": time::iso_now() } })) {
		Ok(_) => {
			let action = json!({
				"label": format!("Updating {}'s note", space["name"].str_or_empty()),
				"spaceId": space_id,
				"target": { "kind": "space", "id": space_id },
				"page": "/space",
			});
			note_agent_action(call.app, call.caller, &action);
			result(&json!({ "saved": true, "spaceId": space_id }))
		}
		Err(err) => failure(&err),
	}
}

fn unlink_space_folder(call: &ToolCall<'_>, args: &Json) -> Json {
	let app = call.app;
	let space_id = args["space_id"].str_or_empty();
	let Some(before) = app.stores.spaces.get_space(space_id) else {
		return failure(&no_space_text(space_id));
	};
	if let Err(refused) = unlink_folder(app, space_id) {
		return failure(if refused.code == "extraction_running" { AGENT_FILE_READING_REFUSAL } else { &refused.error });
	}
	let folder = before["linkedFolder"].as_str();
	let action = json!({
		"label": format!("Unlinking {}", folder_name(folder)),
		"spaceId": space_id,
		"target": { "kind": "space", "id": space_id },
		"page": "/space/files",
	});
	note_agent_action(app, call.caller, &action);
	let removed = before["files"].items().iter().filter(|f| f["origin"].as_str() == Some("linked")).count();
	let mut answer = json!({ "spaceId": space_id });
	if let (Some(fields), Some(folder)) = (answer.as_obj_mut(), before.get("linkedFolder")) {
		fields.insert("unlinked", folder.clone());
	}
	if let Some(fields) = answer.as_obj_mut() {
		fields.insert("filesRemoved", removed);
	}
	result(&answer)
}
