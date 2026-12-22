//! search_graph and import_notes: a space's knowledge graph, read and added to directly.

use std::sync::{Arc, LazyLock};

use gs_agent::extraction::extraction::NotesImportInput;
use gs_base::re::Re;
use gs_base::tasks::detach;
use gs_core::contracts::space::safe_name;
use gs_core::spaces::file_state::FileKind;
use gs_json::{Json, json};

use crate::App;
use crate::app::agent_actions::note_agent_action;
use crate::graph::extraction::extraction;

use super::reply::{failure, result};
use super::{ToolCall, space_arg};

static NOTE_EXT: LazyLock<Re> = LazyLock::new(|| Re::new(r"\.(md|markdown|txt)$", "i"));

pub(crate) async fn search_graph(call: &ToolCall<'_>, args: &Json) -> Json {
	let app = call.app;
	let scope = match space_arg(app, args["space_id"].as_str()) {
		Ok(scope) => scope,
		Err(error) => return failure(&error),
	};
	let limit = args["limit"].as_i64().unwrap_or(30) as usize;
	match crate::graph::graph::search_graph(app, scope.as_deref(), args["query"].as_str(), limit).await {
		Ok(found) => result(&found),
		Err(error) => failure(&error),
	}
}

pub(crate) fn import_notes(call: &ToolCall<'_>, args: &Json) -> Json {
	let app = call.app;
	let scope = match space_arg(app, args["space_id"].as_str()) {
		Ok(scope) => scope,
		Err(error) => return failure(&error),
	};
	let name = args["name"].str_or_empty();
	let text = args["text"].str_or_empty();
	let Some(space_id) = scope else {
		note_agent_action(app, call.caller, &json!({ "label": format!("Reading {name}"), "spaceId": null, "target": null, "page": "/graph" }));
		import_in_background(app, name, text);
		return result(&json!({ "status": "started", "note": "Import started." }));
	};
	// Compare as stored, so "week1/notes.md" finds "notes.md".
	let clean = safe_name(name);
	let file_name = if NOTE_EXT.test(&clean) { clean } else { format!("{clean}.md") };
	// Only a note it imported or wrote before is replaced; the learner's own file never is.
	let file = match crate::spaces::write_agent_file(app, &space_id, &file_name, &gs_base::text::utf8_bytes(text), FileKind::Study) {
		Ok((file, _)) => file,
		Err(refused) => return failure(&refused),
	};
	let file_id = file["id"].clone();
	note_agent_action(app, call.caller, &json!({ "label": format!("Reading {file_name}"), "spaceId": space_id, "target": { "kind": "file", "id": file_id }, "page": "/space/files" }));
	result(&json!({ "status": "started", "fileId": file_id, "note": "Import started." }))
}

/// No-space notes are read in the background, and a failure is only logged.
fn import_in_background(app: &Arc<App>, name: &str, text: &str) {
	let (app, name, text) = (app.clone(), name.to_owned(), text.to_owned());
	detach("import notes", async move {
		let input = NotesImportInput { file_path: name.clone(), text, scope: None, source_id: None, may_be_space_info: false };
		if let Err(err) = extraction(&app).import_notes(input).await {
			eprintln!("[import notes] import of {name} failed: {err}");
		}
	});
}

#[cfg(test)]
mod tests {
	use crate::spaces::add_copied_file;
	use crate::spaces::space_card::space_file_path;

	use super::*;

	#[tokio::test]
	async fn an_import_never_writes_over_the_learner_s_own_file() {
		let root = std::env::temp_dir().join(format!("gs-import-notes-{}", gs_base::ids::uuid()));
		for name in ["data", "home", "tmp", "res"] {
			std::fs::create_dir_all(root.join(name)).unwrap();
		}
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res")), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Botany" })).unwrap()["id"].as_str().unwrap().to_owned();
		let own = add_copied_file(&app, &space_id, "notes.md", b"My own notes.").unwrap();
		let call = ToolCall { app: &app, caller: None, chat_id: None };
		let import = |name: &str, text: &str| import_notes(&call, &json!({ "space_id": space_id, "name": name, "text": text }));

		let refused = import("notes", "The agent's notes.");
		assert_eq!(refused["isError"], json!(true));
		assert_eq!(refused["content"][0]["text"], json!("This space already has a file named notes.md that this tool can't replace. Pick another name, or ask the learner to pick Move to Trash in the menu on the old file's row in the sidebar."));
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		assert_eq!(std::fs::read_to_string(space_file_path(&app, &record, &own).unwrap()).unwrap(), "My own notes.");

		// Its own import by that name is replaced and keeps its id.
		let first = import("Leaves", "Veins.");
		let again = import("Leaves.md", "Veins and stomata.");
		let id = |reply: &Json| gs_json::parse(reply["content"][0]["text"].as_str().unwrap()).unwrap()["fileId"].clone();
		assert!(first.get("isError").is_none() && again.get("isError").is_none(), "{again:?}");
		assert_eq!(id(&first), id(&again));
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		assert_eq!(record["files"].as_arr().unwrap().len(), 2);
		let _ = std::fs::remove_dir_all(&root);
	}
}
