//! Saved notes about the learner, as Settings lists them and the [Today] note gives them to the
//! teacher.

use gs_json::{Json, json};

use crate::App;

/// The notes with their space names, oldest first.
pub fn agent_notes_view(app: &App) -> Json {
	app.stores
		.agent_notes
		.list_agent_notes()
		.iter()
		.map(|note| {
			let space_name = note["spaceId"].as_str().and_then(|id| app.stores.spaces.get_space(id)).map(|space| space["name"].clone());
			json!({ "id": note["id"], "text": note["text"], "spaceName": space_name, "createdAt": note["createdAt"] })
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn notes_show_their_space_name_or_none() {
		let root = scratch_dir("memory-notes");
		let app = test_app(&root);
		app.stores.agent_notes.add_agent_note("Prefers short answers", None).unwrap();
		app.stores.agent_notes.add_agent_note("Test is open book", Some("cls_gone")).unwrap();
		let view = agent_notes_view(&app);
		assert_eq!(stringify(&json!([view[0]["text"], view[0]["spaceName"], view[1]["text"], view[1]["spaceName"]])), r#"["Prefers short answers",null,"Test is open book",null]"#);
		assert_eq!(view[0].as_obj().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["id", "text", "spaceName", "createdAt"]);
	}
}
