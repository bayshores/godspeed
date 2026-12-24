//! godspeed's workspace data tools, available inside every Chat session: lessons and graphs
//! (`lessons`, `graph`), spaces (`spaces`), memory (`memory`), and the notes vault (`vault`).
//! Deleting a space is app-only on purpose. tools.json is the list (order, titles, descriptions,
//! annotations, JSON Schemas); a call's arguments are checked against its schema (`schema`) before
//! its handler runs.

mod graph;
mod lessons;
mod memory;
pub mod reply;
mod schema;
mod spaces;
mod vault;

use std::sync::{Arc, LazyLock};

use gs_agent::tools::fn_tool::FnTool;
use gs_core::contracts::space::parse_space_scope;
use gs_core::session::lesson_steps::SPACE_DEFAULT_TOOLS;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::Json;

use crate::App;
use crate::app::open_page::open_page;
use reply::{failure, outcome};
use schema::check_arguments;

static TOOLS: LazyLock<Json> = LazyLock::new(|| gs_json::parse(include_str!("tools.json")).unwrap_or_default());

/// The tools: each one's name, title, description, annotations and JSON Schema.
pub(crate) fn tool_list() -> &'static Json {
	&TOOLS
}

fn input_schema(name: &str) -> Option<&'static Json> {
	TOOLS.as_arr()?.iter().find(|t| t["name"].as_str() == Some(name)).map(|t| &t["inputSchema"])
}

/// One tool call: the app, the calling agent's name, and the chat id when running in chat.
pub struct ToolCall<'a> {
	pub app: &'a Arc<App>,
	pub caller: Option<&'a str>,
	pub chat_id: Option<&'a str>,
}

/// A chat turn's notes tools.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notes {
	/// The chat has none (`vault::has_notes`).
	Off,
	/// search_vault, and write_vault_note in a space. `asked` is read as false, so a note the
	/// learner removed stays removed.
	On,
	/// The same in a turn the learner started by asking (`learner_asks`), where `asked` counts.
	Asked,
}

/// Builds workspace `FnTool`s for a chat turn: the `notes` tools, write_vault_note only in a
/// space and only for that space, and `search_graph` by the graph switch. Defaults `space_id` to
/// this chat's space when omitted on space-scoped tools, and validates arguments against
/// `tools.json`.
pub(crate) fn workspace_fn_tools(app: &Arc<App>, agent: FolderAgent, chat_id: &str, effective: &Json, notes: Notes) -> Vec<FnTool> {
	let caller = agent.label();
	let chat_id = chat_id.to_owned();
	let in_space = own_space(app, &chat_id).is_some();
	let has_graph = effective["graph"]["enabled"].truthy();
	tool_list()
		.items()
		.iter()
		.filter(|tool| match tool["name"].as_str() {
			Some("search_vault") => notes != Notes::Off,
			Some("write_vault_note") => notes != Notes::Off && in_space,
			Some("search_graph") => has_graph,
			_ => true,
		})
		.map(|tool| {
			let name = tool["name"].str_or_empty().to_owned();
			let default_space = SPACE_DEFAULT_TOOLS.contains(&name.as_str());
			let pins_space = name == "write_vault_note";
			let (run_app, prep_app) = (Arc::downgrade(app), Arc::downgrade(app));
			let run_name = name.clone();
			let (run_chat, prep_chat) = (chat_id.clone(), chat_id.clone());
			FnTool::immediate_async(&name, tool["description"].str_or_empty(), tool["inputSchema"].clone(), move |args| {
				let (app, name, chat_id) = (run_app.clone(), run_name.clone(), run_chat.clone());
				async move {
					let Some(app) = app.upgrade() else { return failure("godspeed is closing") };
					let args = match checked_arguments(&name, &args) {
						Ok(args) => args,
						Err(why) => return failure(&why),
					};
					run_tool(&ToolCall { app: &app, caller: Some(caller), chat_id: Some(&chat_id) }, &name, &args).await
				}
			})
			.prepared(move |mut args| {
				let Some(obj) = args.as_obj_mut() else { return Ok(args) };
				let blank = obj.get("space_id").is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()));
				let own = || prep_app.upgrade().and_then(|app| own_space(&app, &prep_chat));
				if pins_space {
					// A chat writes notes only for its own space, as a lesson does.
					let own = own().ok_or("This chat is in no space now, so it writes no notes.")?;
					if !blank && obj.get("space_id").and_then(Json::as_str).map(str::trim) != Some(own.as_str()) {
						return Err(format!("This chat writes notes only for its own space, {own}."));
					}
					obj.insert("space_id", own);
					if notes != Notes::Asked {
						obj.insert("asked", false);
					}
				} else if default_space && blank {
					match own() {
						Some(id) => {
							obj.insert("space_id", id);
						}
						None => {
							obj.remove("space_id");
						}
					}
				}
				Ok(args)
			})
		})
		.collect()
}

/// The space of the chat `chat_id`, if it is in one.
pub(crate) fn own_space(app: &App, chat_id: &str) -> Option<String> {
	app.stores.chats.get_chat(chat_id).and_then(|record| record["spaceId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned))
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
	match gs_base::tasks::spawn_blocking("workspace-tool", move || {
		let owned = ToolCall { app: &app, caller: caller.as_deref(), chat_id: chat_id.as_deref() };
		run(&owned, &args)
	})
	.await
	{
		Ok(reply) => reply,
		Err(err) => {
			eprintln!("[workspace-tool] worker failed: {err}");
			failure("Tool call failed.")
		}
	}
}

/// Shows an interactive Plan Card on the chat's desk and returns the learner's choice.
async fn propose_plan(call: &ToolCall<'_>, args: &Json) -> Json {
	let Some(chat_id) = call.chat_id else {
		return failure("propose_plan can only be called inside a chat.");
	};
	let item_labels: Vec<(String, String)> = gs_core::session::approval_card::normalized_plan_items(args)
		.into_iter()
		.map(|(id, label, _)| (id, label))
		.collect();
	match crate::turns::approvals::await_plan(call.app, chat_id, args).await {
		crate::turns::approvals::PlanAnswer::Approved { selected_ids } => {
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
		crate::turns::approvals::PlanAnswer::Alternative { message } => reply::result(&gs_json::json!({
			"status": "alternative",
			"message": message,
			"note": format!("Learner wants to do this differently: \"{message}\". Adjust your approach accordingly (call propose_plan again if the new plan is still multi-step or heavy)."),
		})),
		crate::turns::approvals::PlanAnswer::Cancelled => reply::result(&gs_json::json!({
			"status": "cancelled",
			"note": "Learner cancelled this plan. Do not make any changes; briefly acknowledge and ask if they want something else.",
		})),
	}
}

#[cfg(test)]
mod tests {
	use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
	use gs_core::contracts::space::{MAX_PATH_TOPICS, NOTE_MAX, PATH_GOAL_MAX, Replies, UNSORTED};
	use gs_core::messages::input_events::{ChatInput, TurnInput};
	use gs_core::records::agent_notes::NOTE_MAX_CHARS;
	use gs_core::session::teacher_steps::{StepNames, round_call};
	use gs_core::session::turn_cause::learner_asks;
	use gs_core::spaces::space_path::PATH_COVERS_MAX;
	use gs_core::spaces::space_tools::{SPACE_ARG_TEXT, SPACE_TOOL_TEXT};
	use gs_engine::turn::abort::Abort;
	use gs_engine::turn::tool::{Tool, ToolContext};
	use gs_json::json;

	use super::*;
	use crate::app::agent_actions::recent_agent_actions;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::space_actions::{CLOSED_SPACE, MISSING_SPACE_ID};

	#[test]
	fn lists_every_tool_in_order() {
		let names: Vec<&str> = tool_list().as_arr().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
		assert_eq!(names.len(), 25);
		assert_eq!(names[..3], ["list_lessons", "read_lesson", "search_graph"]);
		assert!(names.contains(&"set_space_note"));
		assert_eq!(names[20..], ["open_page", "unlink_space_folder", "search_vault", "write_vault_note", "propose_plan"]);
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
		assert_eq!(create["name"]["description"].as_str(), Some(SPACE_ARG_TEXT.name));
		assert_eq!(create["signature"]["description"].as_str(), Some(SPACE_ARG_TEXT.signature.as_str()));
		assert_eq!(create["icon"]["description"].as_str(), Some(SPACE_ARG_TEXT.icon.as_str()));
		assert_eq!(input_schema("open_page").unwrap()["properties"]["page"]["description"].as_str(), Some(SPACE_ARG_TEXT.page), "the Ask chat's open_page");
		for tool in ["create_space", "update_space"] {
			let path = &input_schema(tool).unwrap()["properties"]["path"];
			assert_eq!(path["description"].as_str(), Some(SPACE_ARG_TEXT.path), "{tool}");
			assert_eq!(path["properties"]["goal"]["description"].as_str(), Some(SPACE_ARG_TEXT.path_goal), "{tool}");
			assert_eq!(path["properties"]["goal"]["maxLength"].as_f64(), Some(PATH_GOAL_MAX as f64), "{tool}");
			assert_eq!(path["properties"]["topics"]["maxItems"].as_f64(), Some(MAX_PATH_TOPICS as f64), "{tool}");
			let covers = &path["properties"]["topics"]["items"]["properties"]["covers"];
			assert_eq!(covers["description"].as_str(), Some(SPACE_ARG_TEXT.path_covers), "{tool}");
			assert_eq!(covers["maxLength"].as_f64(), Some(PATH_COVERS_MAX as f64), "{tool}");
			assert_eq!(path["properties"]["topics"]["items"]["properties"]["after"]["description"].as_str(), Some(SPACE_ARG_TEXT.path_after), "{tool}");
		}
		let replies: Vec<&str> = input_schema("update_space").unwrap()["properties"]["replies"]["enum"].items().iter().filter_map(Json::as_str).collect();
		assert_eq!(replies, Replies::ALL.map(Replies::as_str), "update_space takes every reply length by its saved name");
		assert_eq!(input_schema("remember").unwrap()["properties"]["text"]["maxLength"].as_f64(), Some(NOTE_MAX_CHARS as f64));
		assert_eq!(input_schema("set_space_note").unwrap()["properties"]["text"]["maxLength"].as_f64(), Some(NOTE_MAX as f64));
		for tool in ["add_space_deadline", "update_space_deadline"] {
			let lesson = &input_schema(tool).unwrap()["properties"]["lesson_id"];
			assert_eq!(lesson["description"].as_str(), Some(SPACE_ARG_TEXT.deadline_lesson), "{tool}");
		}
	}

	#[test]
	fn the_deadline_tools_say_where_a_deadline_id_comes_from() {
		for tool in ["update_space_deadline", "remove_space_deadline"] {
			assert_eq!(input_schema(tool).unwrap()["properties"]["deadline_id"]["description"].as_str(), Some(SPACE_ARG_TEXT.deadline_id), "{tool}");
		}
	}

	async fn run_fn(tools: &[FnTool], name: &str, args: Json) -> Json {
		let tool = tools.iter().find(|t| t.name() == name).unwrap().clone().healed();
		let prepared = match tool.prepare_arguments(args) {
			Ok(args) => args,
			Err(why) => return failure(&why),
		};
		tool.execute(prepared, ToolContext { tool_call_id: "c1".to_owned(), abort: Abort::new() }).await.unwrap()
	}

	/// The ask to name a new space stays in its chat, so the teacher may follow it late or twice.
	#[tokio::test]
	async fn naming_a_new_space_changes_nothing_once_the_space_has_a_name() {
		let root = scratch_dir("workspace-tools-name-new-space");
		let app = test_app(&root);
		let id = crate::spaces::add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let chat = app.stores.chats.create_chat("Eigenvalues", Some("study"), Some(&id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let tools = workspace_fn_tools(&app, FolderAgent::Claude, &chat, &app.stores.settings.effective_settings().unwrap(), Notes::Off);
		let space = || app.stores.spaces.get_space(&id).unwrap();

		let named = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Linear algebra", "description": "Second year, from Strang." })).await;
		assert!(named.get("isError").is_none(), "{named:?}");
		assert_eq!((space()["name"].as_str(), space()["description"].as_str()), (Some("Linear algebra"), Some("Second year, from Strang.")));

		crate::spaces::update_space(&app, &id, &json!({ "name": "Math 18" })).unwrap();
		let again = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Eigenvalues", "description": "Other words." })).await;
		assert!(again.get("isError").is_none(), "{again:?}");
		assert!(again["content"][0]["text"].str_or_empty().contains("already has a name"), "{again:?}");
		assert_eq!((space()["name"].as_str(), space()["description"].as_str()), (Some("Math 18"), Some("Second year, from Strang.")), "the learner's name was written over");

		// The subject's map sent with the naming is still saved while the space has none, and only once.
		let map = |topic: &str| json!({ "goal": "linear algebra", "topics": [{ "name": topic, "covers": "c" }] });
		let mapped = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Eigenvalues", "description": "Other words.", "path": map("Vectors") })).await;
		assert!(mapped["content"][0]["text"].str_or_empty().contains("only its path was saved"), "{mapped:?}");
		assert_eq!((space()["name"].as_str(), space()["description"].as_str()), (Some("Math 18"), Some("Second year, from Strang.")));
		assert_eq!(space()["path"]["topics"][0]["name"].as_str(), Some("Vectors"));
		let remapped = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Eigenvalues", "path": map("Matrices") })).await;
		assert!(remapped["content"][0]["text"].str_or_empty().contains("Nothing changed"), "{remapped:?}");
		assert_eq!(space()["path"]["topics"][0]["name"].as_str(), Some("Vectors"));

		let asked = run_fn(&tools, "update_space", json!({ "space_id": id, "name": "Math 18 final" })).await;
		assert!(asked.get("isError").is_none(), "{asked:?}");
		assert_eq!(space()["name"].as_str(), Some("Math 18 final"), "a rename the learner asks for still goes");
	}

	#[tokio::test]
	async fn naming_a_new_space_may_say_which_other_space_its_chat_fits() {
		let root = scratch_dir("workspace-tools-fits");
		let app = test_app(&root);
		let other = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let closed = app.stores.spaces.create_space(&json!({ "name": "Old" })).unwrap()["id"].str_or_empty().to_owned();
		crate::spaces::update_space(&app, &closed, &json!({ "closed": true })).unwrap();
		let new_space = || {
			let id = crate::spaces::add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
			let chat = app.stores.chats.create_chat("Induction", Some("study"), Some(&id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			(workspace_fn_tools(&app, FolderAgent::Claude, &chat, &app.stores.settings.effective_settings().unwrap(), Notes::Off), id)
		};
		let fits = |id: &str| app.stores.spaces.get_space(id).unwrap().get("fits").cloned();

		let (tools, id) = new_space();
		let named = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Induction proofs", "fits_space_id": other })).await;
		assert!(named["content"][0]["text"].str_or_empty().contains("moveTo"), "{named:?}");
		assert_eq!(fits(&id), Some(json!(other)));
		// Named now, it is a space like any other: a later call offers nothing.
		crate::spaces::update_space(&app, &id, &json!({ "fits": null })).unwrap();
		let later = run_fn(&tools, "update_space", json!({ "space_id": id, "description": "More", "fits_space_id": other })).await;
		assert!(later["content"][0]["text"].str_or_empty().contains("No move was offered"), "{later:?}");
		assert_eq!(fits(&id), None);

		// A space that is closed, gone, or the new space itself is no place to move to.
		for wrong in [closed.as_str(), "spc_gone"] {
			let (tools, id) = new_space();
			let named = run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Induction proofs", "fits_space_id": wrong })).await;
			assert!(named["content"][0]["text"].str_or_empty().contains("No move was offered"), "{named:?}");
			assert_eq!((fits(&id), app.stores.spaces.get_space(&id).unwrap()["name"].as_str()), (None, Some("Induction proofs")), "the name was not saved");
		}
		let (tools, id) = new_space();
		run_fn(&tools, "update_space", json!({ "space_id": id, "only_if_unnamed": true, "name": "Induction proofs", "fits_space_id": id })).await;
		assert_eq!(fits(&id), None);
	}

	#[tokio::test]
	async fn workspace_fn_tools_defaults_space_id_without_overwriting_cross_space_or_global_calls() {
		let root = scratch_dir("workspace-tools-default-space");
		let app = test_app(&root);
		let a_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let b_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].str_or_empty().to_owned();
		let spaced_chat = app.stores.chats.create_chat("Matrices", Some("study"), Some(&a_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let no_space_chat = app.stores.chats.create_chat("Loose", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();

		let tools = workspace_fn_tools(&app, FolderAgent::Claude, &spaced_chat, &effective, Notes::Off);
		assert!(!tools.iter().any(|t| matches!(t.name(), "search_vault" | "write_vault_note")));
		assert!(tools.iter().any(|t| t.name() == "search_graph"));

		// Omitting space_id on read_space and set_space_note targets this chat's space.
		let read = run_fn(&tools, "read_space", json!({})).await;
		assert!(read.get("isError").is_none(), "{read:?}");
		assert!(read["content"][0]["text"].str_or_empty().contains("Algebra"));
		let saved = run_fn(&tools, "set_space_note", json!({ "text": "Finished matrices. Eigenvalues next." })).await;
		assert!(saved.get("isError").is_none(), "{saved:?}");
		assert_eq!(app.stores.spaces.get_space(&a_id).unwrap()["note"]["text"], json!("Finished matrices. Eigenvalues next."));

		// Explicit cross-space space_id is preserved.
		let cross = run_fn(&tools, "read_space", json!({ "space_id": b_id })).await;
		assert!(cross.get("isError").is_none(), "{cross:?}");
		assert!(cross["content"][0]["text"].str_or_empty().contains("Biology"));

		// Adding a deadline never auto-injects lesson_id.
		let added = run_fn(&tools, "add_space_deadline", json!({ "deadlines": [{ "kind": "quiz", "name": "Quiz 1", "date": "2099-05-01" }] })).await;
		assert!(added.get("isError").is_none(), "{added:?}");
		assert!(app.stores.chats.get_chat(&spaced_chat).unwrap()["deadlineId"].is_null());

		// save_rule omitting space_id stays global ("every lesson") instead of binding to the space.
		let rule = run_fn(&tools, "save_rule", json!({ "rule": "Use Python examples." })).await;
		assert!(rule.get("isError").is_none(), "{rule:?}");
		assert!(rule["content"][0]["text"].str_or_empty().contains("every lesson"), "{rule:?}");

		// No-space chat refuses missing space_id cleanly on space-scoped tools.
		let loose_tools = workspace_fn_tools(&app, FolderAgent::Claude, &no_space_chat, &effective, Notes::Off);
		let refused = run_fn(&loose_tools, "set_space_note", json!({ "text": "Note." })).await;
		assert_eq!(refused["isError"], json!(true));
		assert_eq!(refused["content"][0]["text"], json!(MISSING_SPACE_ID));

		// Closed space is refused by set_space_note.
		app.stores.spaces.update_space(&b_id, &json!({ "closed": true })).unwrap();
		let closed = run_fn(&tools, "set_space_note", json!({ "space_id": b_id, "text": "Note." })).await;
		assert_eq!(closed["isError"], json!(true));
		assert_eq!(closed["content"][0]["text"], json!(CLOSED_SPACE));

		// Graph switch off drops search_graph.
		let mut off = effective.clone();
		off.get_mut("graph").and_then(Json::as_obj_mut).unwrap().insert("enabled", false);
		let no_graph = workspace_fn_tools(&app, FolderAgent::Claude, &spaced_chat, &off, Notes::Off);
		assert!(!no_graph.iter().any(|t| t.name() == "search_graph"));
	}

	#[tokio::test]
	async fn a_chat_has_the_notes_tools_only_with_notes_and_writes_only_for_its_own_space() {
		let fx = crate::vault::test_support::Fixture::new(&[("t1", "Sets")]);
		let other = fx.app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = fx.app.stores.chats.create_chat("Sets", Some("study"), Some(&fx.space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let effective = fx.app.stores.settings.effective_settings().unwrap();
		let without = workspace_fn_tools(&fx.app, FolderAgent::Claude, &chat_id, &effective, Notes::Off);
		assert!(!without.iter().any(|t| t.name().contains("vault")), "a chat with no notes has neither notes tool, though a folder is picked");
		let tools = workspace_fn_tools(&fx.app, FolderAgent::Claude, &chat_id, &effective, Notes::On);
		let refused = run_fn(&tools, "write_vault_note", json!({ "space_id": other, "topic_id": "t1", "text": "Sets hold things." })).await;
		assert_eq!(refused["content"][0]["text"], json!(format!("This chat writes notes only for its own space, {}.", fx.space_id)));
		let written = run_fn(&tools, "write_vault_note", json!({ "topic_id": "t1", "text": "Sets hold things." })).await;
		assert!(written.get("isError").is_none(), "{written:?}");
		fx.app.stores.chats.set_chat_space(&chat_id, None, &[]).unwrap();
		let moved = run_fn(&tools, "write_vault_note", json!({ "topic_id": "t1", "text": "Sets hold things." })).await;
		assert_eq!(moved["content"][0]["text"], json!("This chat is in no space now, so it writes no notes."));
	}

	/// Whether `asked: true` writes again a note the learner removed, in a chat turn begun by
	/// `input`.
	async fn asked_brings_it_back(input: &TurnInput) -> bool {
		let fx = crate::vault::test_support::Fixture::new(&[("t1", "Sets")]);
		let chat_id = fx.app.stores.chats.create_chat("Sets", Some("study"), Some(&fx.space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let effective = fx.app.stores.settings.effective_settings().unwrap();
		let notes = if learner_asks(input) { Notes::Asked } else { Notes::On };
		let tools = workspace_fn_tools(&fx.app, FolderAgent::Claude, &chat_id, &effective, notes);
		let first = run_fn(&tools, "write_vault_note", json!({ "topic_id": "t1", "text": "Sets hold things." })).await;
		assert!(first.get("isError").is_none(), "{first:?}");
		std::fs::remove_file(fx.vault.join("CSE 21/Sets.md")).unwrap();
		let unasked = run_fn(&tools, "write_vault_note", json!({ "topic_id": "t1", "text": "Again." })).await;
		assert_eq!(unasked["isError"], json!(true), "a removed note came back unasked");
		let asked = run_fn(&tools, "write_vault_note", json!({ "topic_id": "t1", "text": "Again.", "asked": true })).await;
		asked.get("isError").is_none()
	}

	#[tokio::test]
	async fn asked_brings_back_a_removed_note_only_in_a_turn_the_learner_started() {
		let typed = TurnInput::Chat(ChatInput::Text { text: "Note how sets work".to_owned(), attachments: None, about: None });
		assert!(asked_brings_it_back(&typed).await, "a typed line");
		let note_this = TurnInput::Chat(ChatInput::Idea { pick: IdeaPick::NoteThis, on: IdeaOn::Chat("Sets".to_owned()) });
		assert!(asked_brings_it_back(&note_this).await, "Note this");
		assert!(!asked_brings_it_back(&TurnInput::Chat(ChatInput::Next)).await, "the go-ahead");
		let job = TurnInput::Steers(vec![json!({ "id": "steer_job_1", "role": "custom", "customType": "subagent-steer" })]);
		assert!(!asked_brings_it_back(&job).await, "a job's result");
	}

	/// The code cannot judge what a typed line asks for, so the prompt's line is the only guard.
	#[tokio::test]
	async fn a_typed_line_about_something_else_still_lets_asked_bring_back_a_removed_note() {
		let typed = TurnInput::Chat(ChatInput::Text { text: "What is a pointer?".to_owned(), attachments: None, about: None });
		assert!(asked_brings_it_back(&typed).await);
	}

	#[tokio::test]
	async fn set_space_note_rejects_whitespace_and_logs_activity() {
		let root = scratch_dir("workspace-tools-set-space-note");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Matrices", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		let tools = workspace_fn_tools(&app, FolderAgent::Claude, &chat_id, &effective, Notes::Off);

		let blank = run_fn(&tools, "set_space_note", json!({ "text": "   \t\n  " })).await;
		assert_eq!(blank["isError"], json!(true));
		assert!(app.stores.spaces.get_space(&space_id).unwrap().get("note").is_none_or(Json::is_null));
		assert!(recent_agent_actions(&app).is_empty());

		let saved = run_fn(&tools, "set_space_note", json!({ "text": "  Eigenvalues next.  " })).await;
		assert!(saved.get("isError").is_none(), "{saved:?}");
		assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["note"]["text"], json!("Eigenvalues next."));
		let actions = recent_agent_actions(&app);
		assert_eq!(actions.len(), 1);
		assert_eq!(actions[0]["label"], json!("Updating Algebra's note"));
		assert_eq!(actions[0]["spaceId"], json!(space_id));
		assert_eq!(actions[0]["page"], json!("/space"));
	}

	#[tokio::test]
	async fn workspace_fn_tools_heals_encoded_arrays_and_normalizes_blank_or_null_space_id() {
		let root = scratch_dir("workspace-tools-heal-and-space-id");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let spaced_chat = app.stores.chats.create_chat("Matrices", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let no_space_chat = app.stores.chats.create_chat("Loose", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		std::fs::create_dir_all(root.join("vault")).unwrap();
		crate::vault::change_vault(&app, &json!({ "path": root.join("vault").to_string_lossy() })).unwrap();

		let spaced_tools = workspace_fn_tools(&app, FolderAgent::Claude, &spaced_chat, &effective, Notes::On);
		// Stringified deadlines array is healed before checked_arguments runs.
		let healed = run_fn(
			&spaced_tools,
			"add_space_deadline",
			json!({ "deadlines": r#"[{"kind":"quiz","name":"Quiz 2","date":"2099-05-02"}]"# }),
		)
		.await;
		assert!(healed.get("isError").is_none(), "{healed:?}");

		// Explicit empty or whitespace space_id in a spaced chat defaults to the chat's space.
		let blank_spaced = run_fn(&spaced_tools, "read_space", json!({ "space_id": "" })).await;
		assert!(blank_spaced.get("isError").is_none(), "{blank_spaced:?}");
		assert!(blank_spaced["content"][0]["text"].str_or_empty().contains("Algebra"));

		// A chat in no space searches notes and writes none; a null space_id is no space.
		let loose_tools = workspace_fn_tools(&app, FolderAgent::Claude, &no_space_chat, &effective, Notes::On);
		let names: Vec<&str> = loose_tools.iter().map(FnTool::name).filter(|name| name.contains("vault")).collect();
		assert_eq!(names, ["search_vault"]);

		let null_space = run_fn(&loose_tools, "read_space", json!({ "space_id": null })).await;
		assert_eq!(null_space["isError"], json!(true));
		assert_eq!(null_space["content"][0]["text"], json!(MISSING_SPACE_ID));
	}

	/// The learner reads "Unsorted" on screen, so the teacher must not call the same place by another name.
	#[tokio::test]
	async fn a_lesson_in_no_space_is_listed_under_the_name_the_learner_sees() {
		let root = scratch_dir("workspace-tools-unsorted");
		let app = test_app(&root);
		app.stores.chats.create_chat("Loose", Some("study"), None, None, &[]).unwrap();
		let call = ToolCall { app: &app, caller: Some("Claude Code"), chat_id: None };
		let reply = run_tool(&call, "list_lessons", &json!({})).await;
		let listed = gs_json::parse(reply["content"][0]["text"].str_or_empty()).unwrap();
		assert_eq!(listed["lessons"][0]["spaceName"], json!(UNSORTED), "{listed:?}");
	}

	#[tokio::test]
	async fn run_tool_caps_oversized_read_lesson_list_lessons_and_search_graph() {
		use gs_engine::turn::tool_execute::TOOL_RESULT_MAX_CHARS;

		let root = scratch_dir("workspace-tools-cap");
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
