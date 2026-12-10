//! A chat the learner started from a terminal in a folder of their own. It remembers that folder,
//! its agent works there, and the same folder goes on with the same chat. The agent changes files
//! inside the folder without asking, unless the learner's whole home lies in it.

use std::path::{Path, PathBuf};

use gs_core::session::approval_card::CHANGE_TOOLS;
use gs_json::Json;

use super::lessons::create_chat;
use crate::App;

const NOT_A_FOLDER: &str = "That folder is not there.";

/// Creates a plain chat that works in `folder`, inside `space_id` when given (`create_chat`).
pub fn create_folder_chat(app: &App, text: &str, space_id: Option<&str>, folder: &str) -> Result<Json, String> {
	let path = Path::new(folder);
	if !path.is_absolute() || !path.is_dir() {
		return Err(NOT_A_FOLDER.to_owned());
	}
	let chat = create_chat(app, text, space_id)?;
	app.stores.chats.set_chat_folder(chat["id"].str_or_empty(), folder)
}

/// The chat that goes on in `folder`: of those started there, the one last worked in.
pub fn folder_chat(app: &App, folder: &str) -> Option<Json> {
	app.stores.chats.list_chats().into_iter().find(|chat| chat["folder"].as_str() == Some(folder))
}

/// The folder `record`'s chat works in, while it is still there.
pub(super) fn chat_folder(record: &Json) -> Option<PathBuf> {
	record["folder"].as_str().map(PathBuf::from).filter(|folder| folder.is_dir())
}

/// Where the chat's agent changes files without asking: `folder`, unless the learner's home is
/// that folder or lies inside it, where every change still asks.
pub(super) fn free_writes_in(app: &App, folder: &Path) -> Option<PathBuf> {
	let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
	(!real(&app.paths.home).starts_with(real(folder))).then(|| folder.to_path_buf())
}

/// True when `ask`, a turn's permission question, is one of Claude Code's file changes on a file
/// inside `folder`, with links followed.
pub(super) fn changes_file_inside(ask: &Json, folder: &Path) -> bool {
	if ask["kind"].as_str() != Some("tool") || !CHANGE_TOOLS.contains(&ask["name"].str_or_empty()) {
		return false;
	}
	let input = &ask["input"];
	let Some(file) = input["file_path"].as_str().or_else(|| input["notebook_path"].as_str()) else { return false };
	let (Ok(folder), Some(file)) = (folder.canonicalize(), real_path(Path::new(file))) else { return false };
	file != folder && file.starts_with(&folder)
}

/// `path` with its links followed as far as it exists on disk. The name of a file still to be
/// made, and of folders still to be made for it, stays as written. None for a path that is not
/// absolute, or that climbs with `..` through a folder that is not there.
fn real_path(path: &Path) -> Option<PathBuf> {
	if !path.is_absolute() {
		return None;
	}
	let mut to_make = Vec::new();
	let mut at = path;
	loop {
		if let Ok(real) = at.canonicalize() {
			return Some(to_make.iter().rev().fold(real, |path, name| path.join(name)));
		}
		to_make.push(at.file_name()?.to_owned());
		at = at.parent()?;
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn change(tool: &str, path: &Path) -> Json {
		json!({ "kind": "tool", "name": tool, "input": { "file_path": path.to_string_lossy().into_owned() } })
	}

	#[test]
	fn a_folder_chat_remembers_its_folder_and_the_folder_goes_on_with_it() {
		let root = scratch_dir("folder-chats");
		let app = test_app(&root);
		let (code, other) = (root.join("code"), root.join("other"));
		std::fs::create_dir_all(&code).unwrap();
		std::fs::create_dir_all(&other).unwrap();
		let folder = code.to_string_lossy().into_owned();
		assert_eq!(folder_chat(&app, &folder), None);

		let made = create_folder_chat(&app, "Pointers", None, &folder).unwrap();
		assert_eq!(made["folder"], json!(folder));
		assert_eq!(chat_folder(&made), Some(code.clone()));
		create_folder_chat(&app, "Structs", None, &other.to_string_lossy()).unwrap();
		create_chat(&app, "No folder", None).unwrap();
		assert_eq!(folder_chat(&app, &folder).unwrap()["id"], made["id"]);

		assert_eq!(create_folder_chat(&app, "Hi", None, &root.join("gone").to_string_lossy()), Err(NOT_A_FOLDER.to_owned()));
		assert_eq!(create_folder_chat(&app, "Hi", None, "code"), Err(NOT_A_FOLDER.to_owned()));
		std::fs::remove_dir_all(&code).unwrap();
		assert_eq!(chat_folder(&made), None, "a folder that went away holds no chat");
	}

	#[test]
	fn only_a_file_change_inside_the_folder_goes_without_asking() {
		let root = scratch_dir("folder-writes");
		let (code, other) = (root.join("code"), root.join("other"));
		std::fs::create_dir_all(code.join("src")).unwrap();
		std::fs::create_dir_all(&other).unwrap();

		assert!(changes_file_inside(&change("Write", &code.join("swap.c")), &code));
		assert!(changes_file_inside(&change("Edit", &code.join("src/main.c")), &code));
		assert!(changes_file_inside(&change("Write", &code.join("tests/new/test_swap.c")), &code), "folders still to be made");
		assert!(changes_file_inside(&json!({ "kind": "tool", "name": "NotebookEdit", "input": { "notebook_path": code.join("a.ipynb").to_string_lossy().into_owned() } }), &code));

		assert!(!changes_file_inside(&change("Write", &other.join("x.c")), &code));
		assert!(!changes_file_inside(&change("Write", &code), &code), "the folder itself is no file in it");
		assert!(!changes_file_inside(&change("Write", &code.join("../other/x.c")), &code));
		assert!(!changes_file_inside(&change("Write", &code.join("new/../../other/x.c")), &code));
		assert!(!changes_file_inside(&change("Write", Path::new("swap.c")), &code), "a path that is not absolute");
		assert!(!changes_file_inside(&change("Read", &code.join("swap.c")), &code));
		assert!(!changes_file_inside(&json!({ "kind": "tool", "name": "Bash", "input": { "command": "rm -rf ." } }), &code));
		assert!(!changes_file_inside(&json!({ "kind": "fileChange", "reason": null }), &code));
	}

	#[cfg(unix)]
	#[test]
	fn a_link_out_of_the_folder_is_followed() {
		let root = scratch_dir("folder-links");
		let (code, other) = (root.join("code"), root.join("other"));
		std::fs::create_dir_all(&code).unwrap();
		std::fs::create_dir_all(&other).unwrap();
		std::os::unix::fs::symlink(&other, code.join("out")).unwrap();
		assert!(!changes_file_inside(&change("Write", &code.join("out/x.c")), &code));
	}

	#[test]
	fn a_folder_that_holds_the_learners_home_keeps_asking() {
		let root = scratch_dir("folder-home");
		let app = test_app(&root);
		let home = app.paths.home.clone();
		assert_eq!(free_writes_in(&app, &home), None);
		if let Some(above) = home.parent() {
			assert_eq!(free_writes_in(&app, above), None);
		}
		let code = home.join("code/cse29");
		assert_eq!(free_writes_in(&app, &code), Some(code));
	}
}
