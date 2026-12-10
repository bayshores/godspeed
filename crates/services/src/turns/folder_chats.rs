//! A chat the learner started from a terminal in a folder of their own. It remembers that folder,
//! its agent works there, and the same folder goes on with the same chat. The agent changes files
//! inside the folder without asking, unless the learner's home lies in it or it shares a path with
//! the godspeed folder.

use std::path::{Path, PathBuf};

use gs_core::session::approval_card::CHANGE_TOOLS;
use gs_json::Json;
use gs_runtime::Ask;

use super::lessons::create_chat_in;
use crate::App;
use crate::app::inside_folder::{is_path_inside_folder, real_path};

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

/// Where the chat's agent changes files without asking: `folder`. Every change still asks when
/// the learner's `home` is that folder or lies inside it, and when the `godspeed` folder does or
/// holds it: godspeed's own files change as they do in any other chat.
pub(super) fn free_writes_in(folder: &Path, home: &Path, godspeed: &Path) -> Option<PathBuf> {
	// A folder whose real place cannot be read is never free.
	let real = real_path(folder)?;
	let holds = |kept: &Path| is_path_inside_folder(&kept.to_string_lossy(), &real, true);
	let in_godspeed = is_path_inside_folder(&real.to_string_lossy(), godspeed, true);
	(!holds(home) && !holds(godspeed) && !in_godspeed).then(|| folder.to_path_buf())
}

/// True when `ask`, a turn's permission question, is one of Claude Code's file changes on a file
/// inside `folder`, the folder the agent works in, with links followed.
pub(super) fn changes_file_inside(ask: &Ask, folder: &Path) -> bool {
	let Ask::Tool { name, input } = ask else { return false };
	if !CHANGE_TOOLS.contains(&name.as_str()) {
		return false;
	}
	// The one path the tool writes to, so no second path in the question is judged in its place.
	let path_key = if name == "NotebookEdit" { "notebook_path" } else { "file_path" };
	input[path_key].as_str().is_some_and(|file| is_path_inside_folder(file, folder, false))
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
		assert!(changes_file_inside(&change("Write", Path::new("swap.c")), &code), "a bare name is a file of the folder the agent works in");
		assert!(!changes_file_inside(&change("Write", Path::new("../other/x.c")), &code));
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
	fn a_folder_that_holds_the_learners_home_or_shares_a_path_with_the_godspeed_folder_keeps_asking() {
		let root = scratch_dir("folder-home");
		let (home, godspeed) = (root.join("home"), root.join("home/Documents/godspeed"));
		std::fs::create_dir_all(&godspeed).unwrap();
		let free_writes = |folder: &Path| free_writes_in(folder, &home, &godspeed);
		assert_eq!(free_writes(&home), None);
		assert_eq!(free_writes(&root), None, "a folder above the home");
		assert_eq!(free_writes(&godspeed), None);
		assert_eq!(free_writes(&home.join("Documents")), None, "a folder that holds the godspeed folder");
		let (code, beside) = (home.join("code/cse29"), home.join("Documents/godspeed-notes"));
		let own = [".godspeed", "spaces/cse29", "made/hw3"].map(|inside| godspeed.join(inside));
		for folder in own.iter().chain([&code, &beside]) {
			std::fs::create_dir_all(folder).unwrap();
		}
		for folder in &own {
			assert_eq!(free_writes(folder), None, "{folder:?}: a folder of godspeed's own");
		}
		assert_eq!(free_writes(&code), Some(code.clone()));
		assert_eq!(free_writes(&beside), Some(beside.clone()), "a folder whose name only begins like the godspeed folder's");
		assert_eq!(free_writes(&home.join("code/gone")), None, "a folder that is not there");
		// A godspeed folder still to be made is kept by the folder that will hold it.
		assert_eq!(free_writes_in(&code, &home, &code.join("godspeed")), None);
		assert_eq!(free_writes_in(&code, &home, &home.join("later/godspeed")), Some(code.clone()));
	}
}
