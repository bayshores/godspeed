//! A chat the learner started from a terminal in a folder of their own. It remembers that folder,
//! its agent works there, and the same folder goes on with the same chat. The agent changes files
//! inside the folder without asking, unless the learner's whole home lies in it.

use std::path::{Path, PathBuf};

use gs_core::session::approval_card::CHANGE_TOOLS;
use gs_json::Json;
use gs_runtime::Ask;

use super::lessons::create_chat_in;
use crate::App;

const NOT_A_FOLDER: &str = "That folder is not there.";

/// Creates a plain chat that works in `folder`, inside `space_id` when given (`create_chat`).
pub fn create_folder_chat(app: &App, text: &str, space_id: Option<&str>, folder: &str) -> Result<Json, String> {
	let path = Path::new(folder);
	if !path.is_absolute() || !path.is_dir() {
		return Err(NOT_A_FOLDER.to_owned());
	}
	create_chat_in(app, text, space_id, Some(folder))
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
pub(super) fn changes_file_inside(ask: &Ask, folder: &Path) -> bool {
	let Ask::Tool { name, input } = ask else { return false };
	if !CHANGE_TOOLS.contains(&name.as_str()) {
		return false;
	}
	// The one path the tool writes to, so no second path in the question is judged in its place.
	let path_key = if name == "NotebookEdit" { "notebook_path" } else { "file_path" };
	let Some(file) = input[path_key].as_str() else { return false };
	let (Ok(folder), Some(file)) = (folder.canonicalize(), real_path(Path::new(file))) else { return false };
	file != folder && file.starts_with(&folder)
}

/// `path` with its links followed as far as it exists on disk. The name of a file still to be
/// made, and of folders still to be made for it, stays as written. None for a path that is not
/// absolute, that climbs with `..` through a folder that is not there, or that passes through a
/// link to a place that is not there: a write through such a link lands where the link points.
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
		// Only a name with nothing behind it is still to be made.
		if !matches!(at.symlink_metadata(), Err(err) if err.kind() == std::io::ErrorKind::NotFound) {
			return None;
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
	use crate::turns::lessons::create_chat;

	fn change(tool: &str, path: &Path) -> Ask {
		Ask::Tool { name: tool.to_owned(), input: json!({ "file_path": path.to_string_lossy().into_owned() }) }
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
		let notebook = |inside: &Path, named: &Path| Ask::Tool {
			name: "NotebookEdit".to_owned(),
			input: json!({ "file_path": inside.to_string_lossy().into_owned(), "notebook_path": named.to_string_lossy().into_owned() }),
		};
		assert!(changes_file_inside(&notebook(&other.join("x.c"), &code.join("a.ipynb")), &code));
		assert!(!changes_file_inside(&notebook(&code.join("x.c"), &other.join("a.ipynb")), &code), "a notebook is judged by the path its tool writes to");
		assert!(!changes_file_inside(&Ask::Tool { name: "Write".to_owned(), input: json!({ "notebook_path": code.join("a.ipynb").to_string_lossy().into_owned() }) }, &code));

		assert!(!changes_file_inside(&change("Write", &other.join("x.c")), &code));
		assert!(!changes_file_inside(&change("Write", &code), &code), "the folder itself is no file in it");
		assert!(!changes_file_inside(&change("Write", &code.join("../other/x.c")), &code));
		assert!(!changes_file_inside(&change("Write", &code.join("new/../../other/x.c")), &code));
		assert!(!changes_file_inside(&change("Write", Path::new("swap.c")), &code), "a path that is not absolute");
		assert!(!changes_file_inside(&change("Read", &code.join("swap.c")), &code));
		assert!(!changes_file_inside(&Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "rm -rf ." }) }, &code));
		assert!(!changes_file_inside(&Ask::FileChange { reason: None }, &code), "Codex names no path");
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
		// A link to a file still to be made: writing "through" it makes that file outside the folder.
		std::os::unix::fs::symlink(other.join("new.c"), code.join("later.c")).unwrap();
		assert!(!changes_file_inside(&change("Write", &code.join("later.c")), &code));
		std::os::unix::fs::symlink(other.join("gone"), code.join("gone")).unwrap();
		assert!(!changes_file_inside(&change("Write", &code.join("gone/x.c")), &code));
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
