//! Discarding the open problem: no input for the agent. It is written to the lesson at once, or
//! parked while a turn runs, so nothing is lost if he quits during a long wait, and it starts no
//! turn.

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::messages::input_events::{DismissInput, dismiss_appends};
use gs_json::json;

use super::active_turns::{clear_turn_failure, park_dismissal};
use super::chat_handler::read_only;
use crate::App;
/// How discarding an open problem landed.
#[derive(Debug, PartialEq, Eq)]
pub enum DismissOutcome {
	Done,
	/// A turn was running, so the dismissal is parked until the turn settles.
	Parked,
	UnknownLesson,
	/// The request does not match the open problem; the text says why.
	Refused(String),
}

/// Discards the open problem in `chat_id`, parking it when a turn is currently running.
/// Err: the lesson could not be saved.
pub fn dismiss_problem(app: &App, chat_id: &str, input: DismissInput) -> Result<DismissOutcome, String> {
	{
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let Some(chat) = app.stores.chats.get_chat(chat_id) else { return Ok(DismissOutcome::UnknownLesson) };
		if let Some(why) = read_only(&chat) {
			return Ok(DismissOutcome::Refused(why.to_owned()));
		}
		let input = match park_dismissal(app, chat_id, input) {
			Ok(()) => return Ok(DismissOutcome::Parked),
			Err(input) => input,
		};
		let appends = match dismiss_appends(&chat, &input) {
			Ok(appends) => appends,
			Err(err) => return Ok(DismissOutcome::Refused(err.0)),
		};
		let mut messages = chat["messages"].as_arr().cloned().unwrap_or_default();
		messages.extend(appends);
		app.stores.chats.save_messages(chat_id, &messages)?;
		// Going on ends a reply that failed, and no turn starts here to end it.
		clear_turn_failure(app, chat_id);
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	Ok(DismissOutcome::Done)
}

#[cfg(test)]
mod tests {
	use gs_core::messages::role::is_custom;
	use gs_core::session::turn_cause::TurnCause;
	use gs_json::Json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::active_turns::{begin_turn, remember_turn_failure, turn_failure};

	/// A lesson in a space of its own, since a chat in no space takes no write.
	fn lesson(app: &App, messages: &[Json]) -> String {
		let space = app.stores.spaces.create_space(&json!({ "name": "Midterm" })).unwrap();
		let id = app.stores.chats.create_chat("Midterm", Some("study"), space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.chats.save_messages(&id, messages).unwrap();
		id
	}

	/// The problem `p1`, posed and open.
	fn open_problem() -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "1", "question": "Prove it." } }], "timestamp": 1 }),
			json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": { "part": "problem" }, "isError": false, "timestamp": 1 }),
		]
	}

	#[test]
	fn discarding_the_problem_ends_the_failure_of_a_reply_that_could_not_start() {
		let root = scratch_dir("dismiss-failure");
		let app = test_app(&root);
		let id = lesson(&app, &open_problem());
		remember_turn_failure(&app, &id, "Claude Code took too long to open a session");

		let other = DismissInput { problem_call_id: "p9".to_owned() };
		assert!(matches!(dismiss_problem(&app, &id, other), Ok(DismissOutcome::Refused(_))));
		assert!(turn_failure(&app, &id).is_some(), "a refused discard ends nothing");

		assert_eq!(dismiss_problem(&app, &id, DismissInput { problem_call_id: "p1".to_owned() }), Ok(DismissOutcome::Done));
		assert_eq!(turn_failure(&app, &id), None, "the old error would come back with the reload");
	}

	#[test]
	fn dismiss_problem_writes_when_idle_parks_during_a_turn_and_rejects_unknown_lesson() {
		let root = scratch_dir("dismiss-problem");
		let app = test_app(&root);
		let problem_msgs = open_problem();
		let parked_id = lesson(&app, &problem_msgs);
		let idle_id = lesson(&app, &problem_msgs);
		let input = DismissInput { problem_call_id: "p1".to_owned() };
		assert_eq!(dismiss_problem(&app, "chat_gone", input.clone()), Ok(DismissOutcome::UnknownLesson));

		// Parked during an active turn and applied atomically when the turn ends.
		let guard = begin_turn(&app, &parked_id, TurnCause::Message).unwrap();
		assert_eq!(dismiss_problem(&app, &parked_id, input.clone()), Ok(DismissOutcome::Parked));
		drop(guard);
		let saved_parked = app.stores.chats.get_chat(&parked_id).unwrap();
		assert!(saved_parked["messages"].items().iter().any(|m| is_custom(m, "problem-dismissed")));

		// Written immediately when no turn is running.
		let mut events = app.events.subscribe();
		assert_eq!(dismiss_problem(&app, &idle_id, input), Ok(DismissOutcome::Done));
		assert_eq!(events.try_recv().unwrap().kind, EventKind::RecordChanged);
		let saved = app.stores.chats.get_chat(&idle_id).unwrap();
		assert!(saved["messages"].items().iter().any(|m| is_custom(m, "problem-dismissed")));
	}
}
