//! Study's reply nudges against a stored lesson. A reply's words are shown as they come, so their
//! nudges become notes for the next reply, each once a topic: a new topic gets its own. Only a
//! Study lesson gets any. A wall of prose after his own message or a miss is noted once a learner
//! input, unless the lesson's space asks for longer replies.

use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::ids;
use gs_core::study::reply_nudges::{Nudge, OPEN_PROBLEM_NOTE, wall_note};
use gs_json::{Json, json};
use gs_services::App;
use gs_services::turns::reply_nudges::reply_notes;

struct Fixture {
	app: Arc<App>,
	dir: PathBuf,
}

impl Fixture {
	fn new() -> Fixture {
		let dir = std::env::temp_dir().join(format!("gs-reply-nudges-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		Fixture { app, dir }
	}

	fn lesson(&self, kind: Option<&str>) -> String {
		let chat_id = self.app.stores.chats.create_chat("Study for Midterm", kind, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] });
		self.app.stores.chats.save_tree(&chat_id, &tree).unwrap();
		chat_id
	}

	fn record(&self, chat_id: &str, messages: &[Json]) {
		self.app.stores.chats.save_messages(chat_id, messages).unwrap();
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

const QUESTIONS: &str = "1. What is the score?\n2. Which lambda wins?";

/// An assistant message with these words and calls.
fn reply(text: &str, calls: &[(&str, Json)]) -> Json {
	let words = std::iter::once(json!({ "type": "text", "text": text }));
	let calls = calls.iter().enumerate().map(|(i, (name, arguments))| json!({ "type": "toolCall", "id": format!("c{i}"), "name": name, "arguments": arguments }));
	json!({ "role": "assistant", "content": words.chain(calls).collect::<Vec<_>>() })
}

/// The notes a reply's words leave for the next one.
fn notes(fx: &Fixture, chat_id: &str, text: &str, calls: &[(&str, Json)]) -> Vec<String> {
	reply_notes(&fx.app, chat_id, &reply(text, calls), text, &[])
}

fn note(n: Nudge) -> String {
	n.note().to_owned()
}

#[test]
fn each_nudge_is_noted_once_a_topic() {
	let fx = Fixture::new();
	let chat_id = fx.lesson(Some("study"));
	assert_eq!(notes(&fx, &chat_id, QUESTIONS, &[]), [note(Nudge::QuestionList)]);
	assert!(notes(&fx, &chat_id, QUESTIONS, &[]).is_empty(), "the same words again are not noted again");
	let next = [("quiz", json!({ "nodeId": "cv" }))];
	assert_eq!(notes(&fx, &chat_id, QUESTIONS, &next), [note(Nudge::QuestionList)], "the next topic gets its own");
	assert!(notes(&fx, &chat_id, "Plain words.", &[]).is_empty());
}

#[test]
fn only_a_study_lesson_is_nudged() {
	let fx = Fixture::new();
	for kind in [None, Some("practice")] {
		let chat_id = fx.lesson(kind);
		assert!(notes(&fx, &chat_id, QUESTIONS, &[]).is_empty(), "{kind:?}");
	}
	assert!(notes(&fx, "chat_missing", QUESTIONS, &[]).is_empty());
}

#[test]
fn with_a_problem_open_the_question_list_says_its_parts_are_asked() {
	let fx = Fixture::new();
	let chat_id = fx.lesson(Some("study"));
	let posed = [
		json!({ "id": "a1", "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "nodeId": "reg", "statement": "(a) Fit. (b) Score." } }] }),
		json!({ "id": "r1", "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "content": [], "details": {}, "isError": false }),
	];
	fx.record(&chat_id, &posed);
	assert_eq!(notes(&fx, &chat_id, QUESTIONS, &[]), [format!("{} {OPEN_PROBLEM_NOTE}", Nudge::QuestionList.note())]);
}

/// A reply of `n` words of prose, then a table and code that are not counted.
fn wall(n: usize) -> String {
	format!("{}\n\n| a | b |\n|---|---|\n| one two | three |\n\n```\nfour five six\n```", vec!["word"; n].join(" "))
}

#[test]
fn a_wall_after_his_own_message_is_noted_once_that_input() {
	let fx = Fixture::new();
	let chat_id = fx.lesson(Some("study"));
	let typed = |id: &str| json!({ "id": id, "role": "user", "content": "Why?", "timestamp": 1 });
	let said = |id: &str| json!({ "id": id, "role": "assistant", "content": [{ "type": "text", "text": "Because." }] });
	fx.record(&chat_id, &[typed("m0")]);
	assert!(notes(&fx, &chat_id, &wall(300), &[]).is_empty(), "the first reply to the lesson's goal may be long");
	fx.record(&chat_id, &[typed("m0"), said("a0"), typed("m1")]);
	assert!(notes(&fx, &chat_id, &wall(150), &[]).is_empty(), "150 words is not over");
	assert_eq!(notes(&fx, &chat_id, &wall(151), &[]), [wall_note(151)]);
	assert!(notes(&fx, &chat_id, &wall(300), &[]).is_empty(), "once that input");

	fx.record(&chat_id, &[typed("m0"), said("a0"), typed("m1"), said("a1"), typed("m2")]);
	assert_eq!(notes(&fx, &chat_id, &wall(200), &[]), [wall_note(200)], "his next message gets its own");
	let both = format!("{}\n\n{QUESTIONS}", wall(200));
	assert_eq!(notes(&fx, &chat_id, &both, &[]), [note(Nudge::QuestionList)], "the next reply for that input passes the wall; the question list still stands");
}

#[test]
fn a_wall_in_a_space_with_longer_replies_is_not_noted() {
	let fx = Fixture::new();
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Constitutional law" })).unwrap();
	let space_id = space["id"].as_str().unwrap();
	let chat_id = fx.app.stores.chats.create_chat("Read the argument", Some("study"), Some(space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let typed = |id: &str| json!({ "id": id, "role": "user", "content": "Why?", "timestamp": 1 });
	fx.record(&chat_id, &[typed("m0"), json!({ "id": "a0", "role": "assistant", "content": [{ "type": "text", "text": "Because." }] }), typed("m1")]);
	assert_eq!(notes(&fx, &chat_id, &wall(200), &[]), [wall_note(200)], "Short replies, the default, note the wall");
	fx.record(&chat_id, &[typed("m0"), json!({ "id": "a0", "role": "assistant", "content": [{ "type": "text", "text": "Because." }] }), typed("m1"), json!({ "id": "a1", "role": "assistant", "content": [{ "type": "text", "text": "So." }] }), typed("m2")]);
	fx.app.stores.spaces.update_space(space_id, &json!({ "replies": "longer" })).unwrap();
	assert!(notes(&fx, &chat_id, &wall(200), &[]).is_empty(), "Longer replies leave the wall out");
	assert_eq!(notes(&fx, &chat_id, &format!("{}\n\n{QUESTIONS}", wall(200)), &[]), [note(Nudge::QuestionList)], "the question list still stands");
}

#[test]
fn a_wall_after_a_right_card_answer_is_not_noted() {
	let fx = Fixture::new();
	let chat_id = fx.lesson(Some("study"));
	let answered = |details: Json| {
		[
			json!({ "id": "a1", "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "reg" } }] }),
			json!({ "id": "r1", "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "content": [], "details": details, "isError": false }),
		]
	};
	fx.record(&chat_id, &answered(json!({ "kind": "quiz", "correct": true })));
	assert!(notes(&fx, &chat_id, &wall(200), &[]).is_empty());
	fx.record(&chat_id, &answered(json!({ "kind": "quiz", "correct": false })));
	assert_eq!(notes(&fx, &chat_id, &wall(200), &[]), [wall_note(200)], "a miss wants a short reply");
}
