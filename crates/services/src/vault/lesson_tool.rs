//! Whether a chat has the notes tools, kept on its record as its `vaultPicked` stamp so a turn's
//! tools never change under it, and the lesson's write_vault_note.

use std::sync::Arc;

use gs_agent::tools::vault_note::WriteVaultNote;
use gs_core::contracts::chat::ChatKind;
use gs_core::session::plan_step_bar::current_step_id;
use gs_core::study::progress::graph_topics_of;
use gs_json::Json;

use super::write::{picked_vault, write_vault_note};
use crate::App;
use crate::graph::progress::progress_for;

/// Whether the chat `record` has the notes tools; a build that is not a `look` saves the answer as
/// its stamp. A plain chat, in a space or not, takes the folder picked at its build: with no
/// stamp, or stamped no while a folder is picked now, it is stamped again, and a yes never goes
/// back, so no chat loses the tools and one gains them at most once. Every other kind keeps the
/// lesson rule: only in a space, stamped once at its first build, and a lesson that already has
/// teacher messages and no stamp began before vaults and has none.
pub(crate) fn has_notes(app: &App, chat_id: &str, record: &Json, look: bool) -> bool {
	let stamp = record["vaultPicked"].as_bool();
	let notes = if ChatKind::of(record) == ChatKind::Chat {
		stamp == Some(true) || picked_vault(app)
	} else if record["spaceId"].as_str().is_none() {
		return false;
	} else {
		stamp.unwrap_or_else(|| {
			let begun = record["messages"].items().iter().any(|m| m["role"].as_str() == Some("assistant"));
			!begun && picked_vault(app)
		})
	};
	if !look
		&& stamp != Some(notes)
		&& let Err(why) = app.stores.chats.set_vault_picked(chat_id, notes)
	{
		eprintln!("[vault] could not stamp {chat_id}: {why}");
	}
	notes
}

/// The tool for the lesson `chat_id`, which writes for the lesson's space; none outside a space.
/// A topic left out is the topic of the lesson's current step, and a path topic is the Graph topic
/// of its name, since notes are kept by Graph topic. `asked` counts only in a turn the
/// learner started by asking (`learner_asks`).
pub(crate) fn lesson_vault_tool(app: &Arc<App>, chat_id: &str, record: &Json, learner_asks: bool) -> Option<WriteVaultNote> {
	let space_id = record["spaceId"].as_str()?.to_owned();
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	Some(Arc::new(move |args: &Json| {
		let mut args = args.clone();
		args.try_set("space_id", space_id.as_str())?;
		if !learner_asks {
			args.try_set("asked", false)?;
		}
		let topic = match args["topic_id"].as_str().filter(|id| !id.is_empty()) {
			Some(sent) => sent.to_owned(),
			None => {
				let chat = app.stores.chats.get_chat(&chat_id).ok_or("This lesson is gone.")?;
				current_step_id(&chat["tree"], chat["messages"].items()).ok_or("No step is under way yet, so send topic_id.")?
			}
		};
		let progress = progress_for(&app, space_id.as_str(), None)?.unwrap_or(Json::Null);
		let graph_topics = graph_topics_of(&progress["path"]);
		args.try_set("topic_id", graph_topics.get(topic.as_str()).copied().unwrap_or(topic.as_str()))?;
		write_vault_note(&app, &args)
	}))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::super::setup::change_vault;
	use super::super::test_support::Fixture;
	use super::*;

	fn lesson(fx: &Fixture) -> String {
		fx.app.stores.chats.create_chat("Binary search", Some("practice"), Some(&fx.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned()
	}

	/// The tool as a turn the learner started builds it: only for a chat that has notes.
	fn tool_for(fx: &Fixture, chat_id: &str) -> Option<WriteVaultNote> {
		let record = fx.app.stores.chats.get_chat(chat_id).unwrap();
		has_notes(&fx.app, chat_id, &record, false).then(|| lesson_vault_tool(&fx.app, chat_id, &record, true)).flatten()
	}

	#[test]
	fn the_tool_writes_for_the_lessons_space_and_takes_the_current_step_when_no_topic_is_sent() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let chat_id = lesson(&fx);
		let tree = json!({ "nodes": [{ "id": "t1", "title": "Binary search" }], "edges": [] });
		fx.app.stores.chats.save_tree(&chat_id, &tree).unwrap();
		let tool = tool_for(&fx, &chat_id).expect("a vault was picked at the start");
		assert_eq!(tool(&json!({ "text": "x" })).unwrap_err(), "No step is under way yet, so send topic_id.");
		let asked = json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": "quiz", "arguments": { "nodeId": "t1" } }] });
		fx.app.stores.chats.save_messages(&chat_id, &[asked]).unwrap();
		let answer = tool(&json!({ "text": "Halve the range." })).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21/Binary search.md"));
		assert_eq!(tool(&json!({ "topic_id": "nope" })).unwrap_err(), "No topic \"nope\" in this space. Use read_space.");
	}

	#[test]
	fn a_path_topic_writes_the_one_note_of_the_graph_topic_of_its_name() {
		let fx = Fixture::new(&[("tpc_sets", "Sets")]);
		fx.add_path(&[("pth_sets", "sets"), ("pth_maps", "Maps")]);
		let chat_id = lesson(&fx);
		fx.app.stores.chats.save_tree(&chat_id, &json!({ "nodes": [{ "id": "pth_sets", "title": "Sets" }], "edges": [] })).unwrap();
		let asked = json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": "quiz", "arguments": { "nodeId": "pth_sets" } }] });
		fx.app.stores.chats.save_messages(&chat_id, &[asked]).unwrap();
		let record = fx.app.stores.chats.get_chat(&chat_id).unwrap();
		let tool = lesson_vault_tool(&fx.app, &chat_id, &record, true).unwrap();
		let first = tool(&json!({ "text": "A collection of distinct things." })).unwrap();
		assert_eq!((first["status"].as_str(), first["path"].as_str()), (Some("written"), Some("CSE 21/Sets.md")), "the current step is the path topic");
		for id in ["pth_sets", "tpc_sets"] {
			let again = tool(&json!({ "topic_id": id, "text": "Distinct things, in no order." })).unwrap();
			assert_eq!((again["status"].as_str(), again["path"].as_str()), (Some("updated"), Some("CSE 21/Sets.md")), "{id}");
		}
		let saved = fx.app.stores.vault_notes.read();
		assert_eq!(saved["notes"].as_obj().unwrap().keys().collect::<Vec<_>>(), ["tpc_sets"], "one topic has one note");
		assert_eq!(tool(&json!({ "topic_id": "pth_maps", "text": "x" })).unwrap_err(), "No topic \"pth_maps\" in this space. Use read_space.", "the Graph has no such topic yet");
	}

	#[test]
	fn a_lesson_keeps_its_tool_list_whatever_settings_do_later() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let with = lesson(&fx);
		assert!(tool_for(&fx, &with).is_some());
		change_vault(&fx.app, &json!({ "path": null })).unwrap();
		assert!(tool_for(&fx, &with).is_some(), "stamped at its start");
		let without = lesson(&fx);
		assert!(tool_for(&fx, &without).is_none());
		change_vault(&fx.app, &json!({ "path": fx.vault.to_string_lossy() })).unwrap();
		assert!(tool_for(&fx, &without).is_none(), "a vault picked mid-lesson does not add the tool");
	}

	#[test]
	fn a_look_saves_no_stamp_so_a_vault_picked_before_the_first_turn_still_counts() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		change_vault(&fx.app, &json!({ "path": null })).unwrap();
		let chat_id = lesson(&fx);
		let look = |fx: &Fixture| has_notes(&fx.app, &chat_id, &fx.app.stores.chats.get_chat(&chat_id).unwrap(), true);
		assert!(!look(&fx));
		assert!(fx.app.stores.chats.get_chat(&chat_id).unwrap()["vaultPicked"].is_null(), "a look saved a stamp");
		change_vault(&fx.app, &json!({ "path": fx.vault.to_string_lossy() })).unwrap();
		assert!(look(&fx));
		assert!(tool_for(&fx, &chat_id).is_some(), "the first turn takes the vault picked now");
	}

	#[test]
	fn a_lesson_that_began_before_vaults_has_no_tool() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let chat_id = lesson(&fx);
		let said = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Hello." }] });
		fx.app.stores.chats.save_messages(&chat_id, &[said]).unwrap();
		assert!(tool_for(&fx, &chat_id).is_none());
	}

	#[test]
	fn a_lesson_outside_any_space_has_no_tool_and_no_stamp() {
		let fx = Fixture::new(&[]);
		let chat_id = fx.app.stores.chats.create_chat("Loose", Some("practice"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		assert!(tool_for(&fx, &chat_id).is_none());
		assert!(fx.app.stores.chats.get_chat(&chat_id).unwrap()["vaultPicked"].is_null(), "a lesson in no space was stamped");
	}

	#[test]
	fn a_lesson_stamped_no_stays_no_when_a_vault_is_picked_later() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let chat_id = lesson(&fx);
		fx.app.stores.chats.set_vault_picked(&chat_id, false).unwrap();
		assert!(tool_for(&fx, &chat_id).is_none());
		assert_eq!(fx.app.stores.chats.get_chat(&chat_id).unwrap()["vaultPicked"], json!(false));
	}

	#[test]
	fn a_lesson_brings_back_a_removed_note_only_in_a_turn_the_learner_started() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let chat_id = lesson(&fx);
		let record = fx.app.stores.chats.get_chat(&chat_id).unwrap();
		assert!(has_notes(&fx.app, &chat_id, &record, false));
		let tool = |asks: bool| lesson_vault_tool(&fx.app, &chat_id, &record, asks).unwrap();
		tool(false)(&json!({ "topic_id": "t1", "text": "Halve the range." })).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		let again = json!({ "topic_id": "t1", "text": "Again.", "asked": true });
		assert!(tool(false)(&again).unwrap_err().starts_with("The learner removed this note"), "asked counted in a turn the learner did not start");
		assert!(tool(true)(&again).is_ok());
	}
}
