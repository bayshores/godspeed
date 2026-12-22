//! remember, forget and save_rule: short notes about the learner (they ride in the [Today] note
//! every chat gets), and the learner's teaching rules.

use gs_base::events::EventKind;
use gs_json::{Json, json};

use super::reply::{failure, result};
use super::{ToolCall, space_arg};

pub(crate) fn remember(call: &ToolCall<'_>, args: &Json) -> Json {
	let scope = match space_arg(call.app, args["space_id"].as_str()) {
		Ok(scope) => scope,
		Err(error) => return failure(&error),
	};
	match call.app.stores.agent_notes.add_agent_note(args["text"].str_or_empty(), scope.as_deref()) {
		Ok(note) => {
			call.app.events.emit(EventKind::AgentNotesChanged, json!({}));
			result(&json!({ "note": note }))
		}
		Err(error) => failure(&error),
	}
}

pub(crate) fn forget(call: &ToolCall<'_>, args: &Json) -> Json {
	let id = args["note_id"].str_or_empty();
	match call.app.stores.agent_notes.remove_agent_note(id) {
		Ok(true) => {
			call.app.events.emit(EventKind::AgentNotesChanged, json!({}));
			result(&json!({ "removed": id }))
		}
		Ok(false) => failure(&format!("No note \"{id}\".")),
		Err(error) => failure(&error),
	}
}

pub(crate) fn save_rule(call: &ToolCall<'_>, args: &Json) -> Json {
	let scope = match space_arg(call.app, args["space_id"].as_str()) {
		Ok(scope) => scope,
		Err(error) => return failure(&error),
	};
	let place = match scope {
		Some(space_id) => json!({ "spaceId": space_id }),
		None => json!({ "area": args["area"].as_str().unwrap_or("teaching") }),
	};
	let rule = args["rule"].str_or_empty();
	match crate::app::agent_rules::save_rule_by_agent(call.app, rule, &place) {
		Ok(saved) => result(&json!({ "saved": saved["rule"], "for": saved["for"], "note": "The learner sees a notice in the godspeed window and can undo it there, or change it later in Settings, Teacher (one space's rule: in Edit space)." })),
		Err(error) => failure(&error),
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn a_note_remembered_or_forgotten_is_told_once_and_a_refused_call_is_not() {
		let root = scratch_dir("workspace-tools-memory");
		let app = test_app(&root);
		let call = ToolCall { app: &app, caller: Some("Claude Code"), chat_id: None };
		let mut events = app.events.subscribe();
		let mut told = || std::iter::from_fn(|| events.try_recv().ok()).filter(|event| event.kind == EventKind::AgentNotesChanged).count();

		remember(&call, &json!({ "text": "Prefers proofs by picture." }));
		assert_eq!(told(), 1);
		let id = app.stores.agent_notes.list_agent_notes()[0]["id"].clone();
		remember(&call, &json!({ "text": "" }));
		forget(&call, &json!({ "note_id": "no-such-note" }));
		assert_eq!(told(), 0, "a call that changed nothing was told");
		forget(&call, &json!({ "note_id": id }));
		assert_eq!(told(), 1);
	}
}
