//! Workspace data tools refuse bad arguments with zod's texts, byte for byte
//! (tests/golden/talk_tool_arguments.json, first recorded from the Node server's MCP handler).
//! Arguments that pass the schema run, and the tool's own refusal is the answer.

use gs_base::config::Paths;
use gs_base::ids;
use gs_json::{Json, json, parse};
use gs_services::App;
use gs_services::workspace::tools::reply::failure;
use gs_services::workspace::tools::{ToolCall, checked_arguments, run_tool};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/talk_tool_arguments.json");

#[tokio::test]
async fn bad_arguments_are_refused_like_the_ts_handler() {
	let root = std::env::temp_dir().join(format!("gs-talk-arguments-{}", ids::uuid()));
	for name in ["data", "home", "tmp", "res"] {
		std::fs::create_dir_all(root.join(name)).unwrap();
	}
	let app = App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res")), None);
	let golden = parse(&std::fs::read_to_string(GOLDEN).unwrap()).unwrap();
	for case in golden.as_arr().unwrap() {
		let (name, tool) = (case["name"].str_or_empty(), case["tool"].str_or_empty());
		let answer = match checked_arguments(tool, &case["arguments"]) {
			Err(refused) => failure(&refused),
			Ok(args) => run_tool(&ToolCall { app: &app, caller: None, chat_id: None }, tool, &args).await,
		};
		assert_eq!(answer["isError"], Json::Bool(true), "{name}: refused");
		assert_eq!(answer["content"][0]["text"], case["refusal"], "{name}: text");
	}
	let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn set_space_note_checks_arguments_and_requires_open_space() {
	let root = std::env::temp_dir().join(format!("gs-set-space-note-args-{}", ids::uuid()));
	for name in ["data", "home", "tmp", "res"] {
		std::fs::create_dir_all(root.join(name)).unwrap();
	}
	let app = App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res")), None);
	let empty = checked_arguments("set_space_note", &json!({ "text": "" })).unwrap_err();
	assert_eq!(empty, "Input validation error: Invalid arguments for tool set_space_note: text: Too small: expected string to have >=1 characters");
	let too_long = checked_arguments("set_space_note", &json!({ "text": "x".repeat(281) })).unwrap_err();
	assert_eq!(too_long, "Input validation error: Invalid arguments for tool set_space_note: text: Too big: expected string to have <=280 characters");

	let ok_args = checked_arguments("set_space_note", &json!({ "text": "Solid progress." })).unwrap();
	let missing_space = run_tool(&ToolCall { app: &app, caller: None, chat_id: None }, "set_space_note", &ok_args).await;
	assert_eq!(missing_space["isError"], Json::Bool(true));
	assert_eq!(missing_space["content"][0]["text"], json!("Give space_id (this chat is in No space; use list_spaces)."));

	let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
	let saved_args = checked_arguments("set_space_note", &json!({ "space_id": space_id, "text": "  Finished chapter 2.  " })).unwrap();
	let saved = run_tool(&ToolCall { app: &app, caller: None, chat_id: None }, "set_space_note", &saved_args).await;
	assert!(saved.get("isError").is_none(), "{saved:?}");
	assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["note"]["text"], json!("Finished chapter 2."));
	let _ = std::fs::remove_dir_all(&root);
}
