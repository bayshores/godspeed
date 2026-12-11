//! Legacy "talk" records (including retired tool calls from older versions) and older
//! "study" records both open and run turns cleanly through chat_handler and lesson_setup.

use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::{clock, ids};
use gs_core::contracts::chat::{ChatKind, extracts_facts};
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_services::turns::learner_sent::SentFrom;
use gs_core::messages::role::Role;
use gs_core::session::plan::plan_running_now;
use gs_json::{Json, json};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::App;
use gs_services::app::agents::use_runtime;
use gs_services::turns::lessons::create_chat;
use gs_services::turns::{TurnStartOutcome, handle_chat_input, is_turn_running};
use gs_services::workspace::all_sessions;

struct Fixture {
	app: Arc<App>,
	agent: FakeAgent,
	dir: PathBuf,
}

impl Fixture {
	fn new() -> Fixture {
		let dir = std::env::temp_dir().join(format!("gs-legacy-chat-flow-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		Fixture { app, agent, dir }
	}

	async fn run_text(&self, chat_id: &str, words: &str, steps: Vec<FakeStep>) {
		self.agent.push(steps);
		let reply = handle_chat_input(&self.app, chat_id, TurnInput::Chat(ChatInput::Text { text: words.to_owned(), attachments: None, about: None }), Some(SentFrom::Window)).await;
		assert_eq!(reply, TurnStartOutcome::Accepted);
		for _ in 0..2000 {
			if !is_turn_running(&self.app, chat_id) {
				return;
			}
			clock::sleep(5).await;
		}
		panic!("turn never settled for {chat_id}");
	}

	fn tool_names_of_last_open(&self) -> Vec<String> {
		self.agent
			.sent()
			.into_iter()
			.rfind(|m| m["type"].as_str() == Some("open"))
			.expect("an open message")
			["tools"]
			.items()
			.iter()
			.filter_map(|t| t["name"].as_str().map(str::to_owned))
			.collect()
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_talk_record_opens_and_runs_turns_cleanly() {
	let fx = Fixture::new();
	let space_id = fx.app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();

	// Legacy "talk" record holding retired tool calls from older builds.
	let talk = fx.app.stores.chats.create_chat("Exam prep", Some("talk"), Some(&space_id), None, &[]).unwrap();
	let talk_id = talk["id"].str_or_empty().to_owned();
	let legacy_messages = vec![
		json!({ "id": "m1", "role": "user", "content": "Help me prep for Exam 2", "timestamp": 1000 }),
		json!({
			"id": "m2", "role": "assistant", "timestamp": 1001, "stopReason": "toolUse",
			"content": [
				{ "type": "toolCall", "id": "call_date", "name": "retired_date_tool", "arguments": { "name": "Exam 2" } },
				{ "type": "text", "text": "Which day is Exam 2?" }
			]
		}),
		json!({
			"id": "m3", "role": "toolResult", "toolCallId": "call_date", "toolName": "retired_date_tool",
			"content": [{ "type": "text", "text": "The key is under your reply." }], "isError": false, "timestamp": 1002
		}),
		json!({ "id": "m4", "role": "user", "content": "Skip, go ahead", "timestamp": 1003 }),
		json!({
			"id": "m5", "role": "assistant", "timestamp": 1004, "stopReason": "toolUse",
			"content": [
				{ "type": "toolCall", "id": "call_start", "name": "retired_launch_tool", "arguments": { "space_id": space_id, "topic": "Dynamic programming" } },
				{ "type": "text", "text": "Started in godspeed." }
			]
		}),
		json!({
			"id": "m6", "role": "toolResult", "toolCallId": "call_start", "toolName": "retired_launch_tool",
			"content": [{ "type": "text", "text": "{\"status\":\"started\",\"lessonId\":\"chat_old\"}" }], "isError": false, "timestamp": 1005
		}),
	];
	fx.app.stores.chats.save_messages(&talk_id, &legacy_messages).unwrap();

	let loaded_talk = fx.app.stores.chats.get_chat(&talk_id).unwrap();
	assert_eq!(ChatKind::of(&loaded_talk), ChatKind::Chat);
	assert!(!plan_running_now(&loaded_talk));
	assert!(!extracts_facts(&loaded_talk));
	assert!(fx.app.stores.chats.list_chats().iter().any(|c| c["id"] == json!(&talk_id)));
	assert!(all_sessions(&fx.app).iter().any(|c| c["id"] == json!(&talk_id)));

	// Run a follow-up turn using a workspace tool with omitted space_id (defaults to space_id).
	fx.run_text(
		&talk_id,
		"What files do I have here?",
		vec![
			FakeStep::Tool { name: "read_space".to_owned(), args: json!({}) },
			FakeStep::Text("You have no files in Algorithms yet.".to_owned()),
		],
	)
	.await;
	let talk_tools = fx.tool_names_of_last_open();
	for expected in ["plan_init", "quiz", "read_space", "set_space_note", "add_space_deadline", "propose_plan"] {
		assert!(talk_tools.iter().any(|t| t == expected), "missing {expected} in {talk_tools:?}");
	}
	assert!(!talk_tools.iter().any(|t| t == "work_plan"), "work_plan should not be offered: {talk_tools:?}");
	let after_talk = fx.app.stores.chats.get_chat(&talk_id).unwrap();
	assert!(!extracts_facts(&after_talk), "plain chat with no plan or checks still skips extraction");
	assert!(after_talk["messages"].items().iter().any(|m| Role::Assistant.is(m) && gs_json::stringify(m).contains("no files in Algorithms")));

	// Posing an ignorable quiz check (no nodeId) turns fact extraction on cleanly.
	fx.run_text(
		&talk_id,
		"Explain memoization briefly.",
		vec![
			FakeStep::Text("Memoization caches subproblem outputs.".to_owned()),
			FakeStep::Tool {
				name: "quiz".to_owned(),
				args: json!({
					"question": "What does memoization store?",
					"options": [{ "label": "Computed subproblem results" }, { "label": "Loop variables" }],
					"correctAnswer": "Computed subproblem results",
					"explanation": "It avoids recomputing overlapping subproblems."
				}),
			},
		],
	)
	.await;
	let after_check = fx.app.stores.chats.get_chat(&talk_id).unwrap();
	assert!(extracts_facts(&after_check), "a posed check enables fact extraction");
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_study_and_no_space_chats_run_turns_cleanly() {
	let fx = Fixture::new();
	let space_id = fx.app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();

	// Legacy "study" record with an existing app-made plan tree.
	let study = fx.app.stores.chats.create_chat("Graphs", Some("study"), Some(&space_id), None, &[]).unwrap();
	let study_id = study["id"].str_or_empty().to_owned();
	fx.app.stores.chats.save_tree(&study_id, &json!({ "nodes": [{ "id": "bfs", "title": "BFS" }], "edges": [] })).unwrap();
	fx.app
		.stores
		.chats
		.save_messages(
			&study_id,
			&[
				json!({ "id": "s1", "role": "custom", "customType": "study-context", "content": "[Study plan]\n1. BFS", "display": false, "timestamp": 2000 }),
				json!({ "id": "s2", "role": "user", "content": "Teach me BFS", "timestamp": 2001 }),
				json!({ "id": "s3", "role": "assistant", "content": [{ "type": "text", "text": "BFS visits nodes layer by layer." }], "timestamp": 2002 }),
			],
		)
		.unwrap();

	let loaded_study = fx.app.stores.chats.get_chat(&study_id).unwrap();
	assert_eq!(ChatKind::of(&loaded_study), ChatKind::Chat);
	assert!(plan_running_now(&loaded_study));
	assert!(extracts_facts(&loaded_study));

	fx.run_text(
		&study_id,
		"Note my progress on the space cover.",
		vec![
			FakeStep::Tool { name: "set_space_note".to_owned(), args: json!({ "text": "Covered BFS layers. Shortest paths next." }) },
			FakeStep::Text("Updated your space cover note.".to_owned()),
		],
	)
	.await;
	let study_tools = fx.tool_names_of_last_open();
	for expected in ["plan_init", "quiz", "problem", "topic_done", "read_space", "set_space_note", "add_space_deadline"] {
		assert!(study_tools.iter().any(|t| t == expected), "missing {expected} in {study_tools:?}");
	}
	assert_eq!(fx.app.stores.spaces.get_space(&space_id).unwrap()["note"]["text"], json!("Covered BFS layers. Shortest paths next."));

	// 3. No-space plain chat created via create_chat runs cleanly and refuses space-scoped tools without space_id.
	let loose = create_chat(&fx.app, "Quick question", None).unwrap();
	let loose_id = loose["id"].str_or_empty().to_owned();
	fx.run_text(
		&loose_id,
		"Save a space note",
		vec![
			FakeStep::Tool { name: "set_space_note".to_owned(), args: json!({ "text": "Hi." }) },
			FakeStep::Text("Which space should I put that note on?".to_owned()),
		],
	)
	.await;
	let loose_record = fx.app.stores.chats.get_chat(&loose_id).unwrap();
	let tool_res = loose_record["messages"].items().iter().find(|m| Role::ToolResult.is(m) && m["toolName"].as_str() == Some("set_space_note")).unwrap();
	assert_eq!(tool_res["isError"], Json::Bool(true));
	assert!(gs_json::stringify(tool_res).contains("Give space_id (this chat is in No space; use list_spaces)."));
}
