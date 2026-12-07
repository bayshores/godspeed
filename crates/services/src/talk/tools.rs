//! godspeed's data tools, which the agent calls in free talk: lessons and graphs (`lessons`, `graph`), spaces (`spaces`), memory (`memory`) and the notes
//! vault (`vault`). Deleting a space is app-only on purpose. tools.json is the list (order,
//! titles, descriptions, annotations, JSON Schemas); a call's arguments are checked against its
//! schema (`schema`) before its handler runs.

mod graph;
mod lessons;
mod memory;
pub mod reply;
mod schema;
mod spaces;
mod vault;

use std::sync::{Arc, LazyLock};

use gs_core::contracts::space::parse_space_scope;
use gs_json::{Json, json};

use crate::App;
use crate::app::open_page::open_page;
use reply::{failure, outcome, result};
use schema::check_arguments;

static TOOLS: LazyLock<Json> = LazyLock::new(|| gs_json::parse(include_str!("tools.json")).unwrap_or_default());

/// ask_deadline_date changes nothing: the call in the chat's record is what shows the Skip key.
const DATE_ASKED: &str = "The key is under your reply. Write your question and end your turn; start no lesson.";

/// The tools: each one's name, title, description, annotations and JSON Schema.
pub(crate) fn tool_list() -> &'static Json {
	&TOOLS
}

fn input_schema(name: &str) -> Option<&'static Json> {
	TOOLS.as_arr()?.iter().find(|t| t["name"].as_str() == Some(name)).map(|t| &t["inputSchema"])
}

/// One tool call: the app, the calling agent's name, and the Ask chat id when running in chat.
pub struct ToolCall<'a> {
	pub app: &'a Arc<App>,
	pub caller: Option<&'a str>,
	pub chat_id: Option<&'a str>,
}

/// A tool's space_id argument, checked: absent or "none" is No space; otherwise the space must
/// exist. The scope, or the refusal text.
pub(crate) fn space_arg(app: &App, space_id: Option<&str>) -> Result<Option<String>, String> {
	let Some(scope) = parse_space_scope(space_id) else {
		return Err(format!("\"{}\" is not a space id. Use list_spaces.", space_id.unwrap_or_default()));
	};
	if let Some(id) = &scope
		&& app.stores.spaces.get_space(id).is_none()
	{
		return Err(format!("No space \"{id}\". Use list_spaces."));
	}
	Ok(scope)
}

/// A listed tool's raw arguments, checked against its schema; Err is the refusal text.
pub fn checked_arguments(name: &str, args: &Json) -> Result<Json, String> {
	let Some(schema) = input_schema(name) else { return Err(format!("Tool {name} not found")) };
	check_arguments(name, schema, args)
}

/// Runs a listed tool on arguments `checked_arguments` passed, enforcing the single central
/// character limit across every returned MCP content block.
pub async fn run_tool(call: &ToolCall<'_>, name: &str, args: &Json) -> Json {
	let out = match name {
		"list_lessons" => run_blocking_tool(call, args, lessons::list_lessons).await,
		"read_lesson" => run_blocking_tool(call, args, lessons::read_lesson).await,
		"search_graph" => graph::search_graph(call, args).await,
		"import_notes" => run_blocking_tool(call, args, graph::import_notes).await,
		"remember" => memory::remember(call, args),
		"forget" => memory::forget(call, args),
		"save_rule" => memory::save_rule(call, args),
		"open_page" => outcome(open_page(call.app, call.caller, args)),
		"ask_deadline_date" => result(&json!(DATE_ASKED)),
		"search_vault" => run_blocking_tool(call, args, vault::search_vault).await,
		"write_vault_note" => run_blocking_tool(call, args, vault::write_vault_note).await,
		"propose_plan" => propose_plan(call, args).await,
		other => spaces::space_tool(call, other, args).await.unwrap_or_else(|| failure(&format!("Tool {other} not found"))),
	};
	reply::cap_reply(out)
}

/// Runs a synchronous disk- or vault-heavy tool off the Tokio executor.
async fn run_blocking_tool(call: &ToolCall<'_>, args: &Json, run: fn(&ToolCall<'_>, &Json) -> Json) -> Json {
	let app = call.app.clone();
	let caller = call.caller.map(str::to_owned);
	let chat_id = call.chat_id.map(str::to_owned);
	let args = args.clone();
	match gs_base::tasks::spawn_blocking("talk-tool", move || {
		let owned = ToolCall { app: &app, caller: caller.as_deref(), chat_id: chat_id.as_deref() };
		run(&owned, &args)
	})
	.await
	{
		Ok(reply) => reply,
		Err(err) => {
			eprintln!("[talk-tool] worker failed: {err}");
			failure("Tool call failed.")
		}
	}
}

/// Shows an interactive Plan Card on the Ask chat's desk and returns the learner's choice.
async fn propose_plan(call: &ToolCall<'_>, args: &Json) -> Json {
	let Some(chat_id) = call.chat_id else {
		return failure("propose_plan can only be called inside an Ask chat.");
	};
	let item_labels: Vec<(String, String)> = gs_core::session::approval_card::normalized_plan_items(args)
		.into_iter()
		.map(|(id, label, _)| (id, label))
		.collect();
	match crate::turns::turn_work::await_plan_approval(call.app, chat_id, args).await {
		crate::turns::turn_work::PlanAnswer::Approved { selected_ids } => {
			let (approved, skipped): (Vec<String>, Vec<String>) = match selected_ids {
				Some(selected) => {
					let kept = item_labels.iter().filter(|(id, _)| selected.contains(id)).map(|(id, label)| format!("{id} ({label})")).collect();
					let dropped = item_labels.iter().filter(|(id, _)| !selected.contains(id)).map(|(id, label)| format!("{id} ({label})")).collect();
					(kept, dropped)
				}
				None => (item_labels.iter().map(|(id, label)| format!("{id} ({label})")).collect(), Vec::new()),
			};
			let mut note = format!("Learner approved this plan. Proceed with: {}.", approved.join(", "));
			if !skipped.is_empty() {
				note.push_str(&format!(" Do NOT do unchecked items: {}.", skipped.join(", ")));
			}
			reply::result(&gs_json::json!({ "status": "approved", "approved": approved, "skipped": skipped, "note": note }))
		}
		crate::turns::turn_work::PlanAnswer::Alternative { message } => reply::result(&gs_json::json!({
			"status": "alternative",
			"message": message,
			"note": format!("Learner wants to do this differently: \"{message}\". Adjust your approach accordingly (call propose_plan again if the new plan is still multi-step or heavy)."),
		})),
		crate::turns::turn_work::PlanAnswer::Cancelled => reply::result(&gs_json::json!({
			"status": "cancelled",
			"note": "Learner cancelled this plan. Do not make any changes; briefly acknowledge and ask if they want something else.",
		})),
	}
}

#[cfg(test)]
mod tests {
	use gs_core::contracts::space::{MAX_PATH_TOPICS, PATH_GOAL_MAX};
	use gs_core::session::teacher_steps::{StepNames, round_call};
	use gs_core::spaces::space_path::PATH_COVERS_MAX;
	use gs_core::spaces::space_tools::{SPACE_ARG_TEXT, SPACE_TOOL_TEXT};
	use gs_core::records::agent_notes::NOTE_MAX_CHARS;
	use crate::turns::files_lesson::MAX_LESSON_FILES;

	use super::*;

	#[test]
	fn lists_every_tool_in_order() {
		let names: Vec<&str> = tool_list().as_arr().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
		assert_eq!(names.len(), 26);
		assert_eq!(names[..3], ["list_lessons", "read_lesson", "search_graph"]);
		assert_eq!(names[19..], ["ask_deadline_date", "start_lesson", "open_page", "unlink_space_folder", "search_vault", "write_vault_note", "propose_plan"]);
	}

	struct NoNames;

	impl StepNames for NoNames {
		fn space(&self, _: &str) -> Option<String> {
			None
		}
		fn file(&self, _: &str, _: &str) -> Option<String> {
			None
		}
		fn lesson(&self, _: &str) -> Option<String> {
			None
		}
		fn obsidian(&self) -> bool {
			false
		}
	}

	/// A new tool fails here until teacher_steps.rs says what it is for Follow: a change the
	/// activity log names, or a step in words.
	#[test]
	fn every_tool_is_decided_for_the_teacher_s_round() {
		for tool in tool_list().as_arr().unwrap() {
			let name = tool["name"].as_str().unwrap();
			assert!(round_call(name, &gs_json::json!({}), &NoNames).is_some(), "{name}");
		}
	}

	/// Clients and listings read a missing hint as the risky default, so every tool states all four.
	#[test]
	fn every_tool_states_all_four_hints() {
		for tool in tool_list().as_arr().unwrap() {
			for hint in ["readOnlyHint", "destructiveHint", "idempotentHint", "openWorldHint"] {
				assert!(tool["annotations"][hint].as_bool().is_some(), "{} {hint}", tool["name"].as_str().unwrap());
			}
		}
	}

	/// The listed texts are the shared space-tool texts, so the two never drift apart.
	#[test]
	fn space_tool_texts_match_the_shared_ones() {
		for (name, description) in SPACE_TOOL_TEXT {
			let tool = tool_list().as_arr().unwrap().iter().find(|t| t["name"].as_str() == Some(name)).unwrap();
			assert_eq!(tool["description"].as_str(), Some(description), "{name}");
		}
		let create = &input_schema("create_space").unwrap()["properties"];
		assert_eq!(create["signature"]["description"].as_str(), Some(SPACE_ARG_TEXT.signature.as_str()));
		assert_eq!(create["icon"]["description"].as_str(), Some(SPACE_ARG_TEXT.icon.as_str()));
		for tool in ["create_space", "update_space"] {
			let path = &input_schema(tool).unwrap()["properties"]["path"];
			assert_eq!(path["description"].as_str(), Some(SPACE_ARG_TEXT.path), "{tool}");
			assert_eq!(path["properties"]["goal"]["description"].as_str(), Some(SPACE_ARG_TEXT.path_goal), "{tool}");
			assert_eq!(path["properties"]["goal"]["maxLength"].as_f64(), Some(PATH_GOAL_MAX as f64), "{tool}");
			assert_eq!(path["properties"]["topics"]["maxItems"].as_f64(), Some(MAX_PATH_TOPICS as f64), "{tool}");
			let covers = &path["properties"]["topics"]["items"]["properties"]["covers"];
			assert_eq!(covers["description"].as_str(), Some(SPACE_ARG_TEXT.path_covers), "{tool}");
			assert_eq!(covers["maxLength"].as_f64(), Some(PATH_COVERS_MAX as f64), "{tool}");
		}
		assert_eq!(input_schema("remember").unwrap()["properties"]["text"]["maxLength"].as_f64(), Some(NOTE_MAX_CHARS as f64));
		for tool in ["add_space_deadline", "update_space_deadline"] {
			let lesson = &input_schema(tool).unwrap()["properties"]["lesson_id"];
			assert_eq!(lesson["description"].as_str(), Some(SPACE_ARG_TEXT.deadline_lesson), "{tool}");
		}
		let files = &input_schema("start_lesson").unwrap()["properties"]["file_ids"];
		assert_eq!((files["description"].as_str(), files["maxItems"].as_f64()), (Some(SPACE_ARG_TEXT.lesson_files), Some(MAX_LESSON_FILES as f64)));
	}

	#[tokio::test]
	async fn run_tool_caps_oversized_read_lesson_list_lessons_and_search_graph() {
		use gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS;
		use crate::app::test_support::{scratch_dir, test_app};

		let root = scratch_dir("talk-tools-cap");
		let app = test_app(&root);
		let call = ToolCall { app: &app, caller: Some("Claude Code"), chat_id: None };
		let total_chars = |reply: &Json| -> usize {
			reply["content"].items().iter().filter(|b| b["type"].as_str() == Some("text")).map(|b| b["text"].str_or_empty().chars().count()).sum()
		};

		// Multi-page `read_lesson` must stay <= 30,000 chars even with a huge message.
		let chat = app.stores.chats.create_chat("Huge lesson", Some("teach"), None, None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		let huge_msg = "a".repeat(35_000);
		app.stores.chats.save_messages(&chat_id, &[json!({ "role": "user", "content": huge_msg }), json!({ "role": "assistant", "content": [{ "type": "text", "text": "b".repeat(35_000) }] })]).unwrap();
		let lesson_reply = run_tool(&call, "read_lesson", &json!({ "lesson_id": chat_id, "page": 1 })).await;
		assert!(total_chars(&lesson_reply) <= TOOL_RESULT_MAX_CHARS, "read_lesson exceeded cap: {}", total_chars(&lesson_reply));

		// `list_lessons` with limit: 200 and long titles must stay <= 30,000 chars.
		for i in 0..200 {
			app.stores.chats.create_chat(&format!("Lesson {i:03} {}", "title".repeat(35)), Some("teach"), None, None, &[]).unwrap();
		}
		let list_reply = run_tool(&call, "list_lessons", &json!({ "limit": 200 })).await;
		assert!(total_chars(&list_reply) <= TOOL_RESULT_MAX_CHARS, "list_lessons exceeded cap: {}", total_chars(&list_reply));

		// `search_graph` with limit: 200 and 200 long facts must stay <= 30,000 chars.
		for i in 0..200 {
			let node = json!({
				"id": format!("p_{i}"),
				"name": format!("Topic {i}"),
				"statement": format!("Statement {i}: {}", "detail ".repeat(40)),
				"aliases": [],
				"createdAt": "2026-11-01T00:00:00Z",
				"provenance": [{ "chatId": "c", "messageId": "" }],
			});
			app.stores.graphs.append(None, gs_store::graph::Ledger::Nodes, &node).unwrap();
		}
		let graph_reply = run_tool(&call, "search_graph", &json!({ "limit": 200 })).await;
		assert!(total_chars(&graph_reply) <= TOOL_RESULT_MAX_CHARS, "search_graph exceeded cap: {}", total_chars(&graph_reply));
	}
}
