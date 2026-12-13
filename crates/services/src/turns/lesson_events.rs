//! What the learner does in a lesson that is no input for the agent: Keep going at a stop, and
//! discarding the open problem. Each is written to the
//! lesson at once, even while a turn runs, so nothing is lost if he quits during a long wait, and
//! none starts a turn.

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::messages::input_events::{DismissInput, dismiss_appends};
use gs_core::messages::lesson_markers::new_keep_going_marker;
use gs_core::study::topic_end::{has_opener, has_stop};
use gs_json::json;

use super::active_turns::{is_turn_running, park_dismissal};
use super::chat_handler::read_only;
use crate::App;

/// How Keep going landed.
#[derive(Debug, PartialEq, Eq)]
pub enum KeepGoing {
	/// Written; `opener`: a stored opener waits on that stop, so the window shows it at once;
	/// `running`: a turn was running, and its end drives the next step.
	Kept { opener: bool, running: bool },
	UnknownLesson,
	/// No turn runs and the record holds no stop on that call.
	NoStop,
	/// The chat is in no space, so it reads only; the text says how to go on with it.
	InNoSpace(&'static str),
}

/// Keep going at the stop the call `stop_of` carries. During a turn the stop may exist only in the
/// live stream, so the marker is stored unchecked; one whose stop never lands is ignored when the
/// lesson is read. Err: the lesson could not be saved.
pub fn keep_going(app: &App, chat_id: &str, stop_of: &str) -> Result<KeepGoing, String> {
	let kept = {
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(KeepGoing::UnknownLesson) };
		if let Some(why) = read_only(&record) {
			return Ok(KeepGoing::InNoSpace(why));
		}
		let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
		let running = is_turn_running(app, chat_id);
		if !running && !has_stop(&messages, stop_of) {
			return Ok(KeepGoing::NoStop);
		}
		messages.push(new_keep_going_marker(stop_of));
		app.stores.chats.save_messages(chat_id, &messages)?;
		KeepGoing::Kept { opener: has_opener(&messages, stop_of), running }
	};
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	Ok(kept)
}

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
	use crate::turns::active_turns::begin_turn;

	/// Regularization ends on a conclude; with `opener`, topic_done stores the next topic's opener.
	fn ended(opener: bool) -> Vec<Json> {
		let stop = json!({ "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": "2026-11-18T21:48:00.000Z" });
		let mut messages = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": 1 }),
			json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": stop }, "isError": false, "timestamp": 1 }),
		];
		if opener {
			messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg", "opener": { "lead": "Now split.", "quiz": { "question": "?", "type": "predict", "nodeId": "cv" } } } }], "timestamp": 2 }));
			messages.push(json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Now split." }, "isError": false, "timestamp": 2 }));
		}
		messages
	}

	/// A lesson in a space of its own, since a chat in no space takes no write.
	fn lesson(app: &App, messages: &[Json]) -> String {
		let space = app.stores.spaces.create_space(&json!({ "name": "Midterm" })).unwrap();
		let id = app.stores.chats.create_chat("Midterm", Some("study"), space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.chats.save_messages(&id, messages).unwrap();
		id
	}

	fn markers(app: &App, id: &str) -> Vec<Json> {
		let record = app.stores.chats.get_chat(id).unwrap();
		record["messages"].as_arr().unwrap().iter().filter(|m| is_custom(m, "keep-going")).map(|m| m["details"]["stopOf"].clone()).collect()
	}

	#[test]
	fn keep_going_writes_its_marker_and_says_whether_an_opener_shows() {
		let root = scratch_dir("keep-going");
		let app = test_app(&root);
		let with = lesson(&app, &ended(true));
		let mut events = app.events.subscribe();
		assert_eq!(keep_going(&app, &with, "c1"), Ok(KeepGoing::Kept { opener: true, running: false }));
		assert_eq!(markers(&app, &with), [json!("c1")]);
		assert_eq!(events.try_recv().unwrap().kind, EventKind::RecordChanged);
		let without = lesson(&app, &ended(false));
		assert_eq!(keep_going(&app, &without, "c1"), Ok(KeepGoing::Kept { opener: false, running: false }), "no topic_done: the window sends the go-ahead");
	}

	#[test]
	fn with_no_turn_running_the_stop_must_be_in_the_record() {
		let root = scratch_dir("keep-going-refused");
		let app = test_app(&root);
		let id = lesson(&app, &ended(true));
		assert_eq!(keep_going(&app, &id, "t1"), Ok(KeepGoing::NoStop), "topic_done carries no stop here");
		assert_eq!(keep_going(&app, &id, "nope"), Ok(KeepGoing::NoStop));
		assert_eq!(keep_going(&app, "chat_gone", "c1"), Ok(KeepGoing::UnknownLesson));
		assert!(markers(&app, &id).is_empty());
	}

	#[test]
	fn during_a_turn_it_is_stored_unchecked() {
		let root = scratch_dir("keep-going-turn");
		let app = test_app(&root);
		let id = lesson(&app, &[]);
		let guard = begin_turn(&app, &id, TurnCause::First).unwrap();
		assert_eq!(keep_going(&app, &id, "c9"), Ok(KeepGoing::Kept { opener: false, running: true }));
		drop(guard);
		assert_eq!(markers(&app, &id), [json!("c9")]);
	}

	#[test]
	fn dismiss_problem_writes_when_idle_parks_during_a_turn_and_rejects_unknown_lesson() {
		let root = scratch_dir("dismiss-problem");
		let app = test_app(&root);
		let problem_msgs = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "1", "question": "Prove it." } }], "timestamp": 1 }),
			json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": { "part": "problem" }, "isError": false, "timestamp": 1 }),
		];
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
