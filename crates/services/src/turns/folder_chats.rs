//! A chat the learner started from a terminal in a folder of their own. It remembers that folder,
//! its agent works there, and the same folder goes on with the same chat. The agent changes files
//! inside the folder without asking, unless the learner's home lies in it or it shares a path with
//! the godspeed folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::fsx::{is_path_inside_folder, real_path};
use gs_core::contracts::chat::is_plain_chat;
use gs_core::session::approval_card::CHANGE_TOOLS;
use gs_core::session::teacher_steps::normalize_own_tool;
use gs_engine::turn::session_turn::AskRule;
use gs_json::Json;
use gs_runtime::Ask;
use gs_store::chats::FolderRefused;

use super::lessons::{NotFound, create_chat_in};
use super::test_watch;
use crate::App;
use crate::spaces::new_space_with;

const NOT_A_FOLDER: &str = "That folder is not there.";
/// Said when the picked chat took another folder meanwhile.
const IN_ANOTHER_FOLDER: &str = "That chat works in another folder now.";
/// Said when the picked chat was deleted meanwhile.
pub const CHAT_GONE: &str = "That chat was deleted.";
/// Said when the picked chat's folder could not be written.
const NOT_SAVED: &str = "That chat could not be saved. Please try again.";
/// How many of a space's chats a new folder chat offers to go on with instead.
const CHATS_TO_GO_ON_WITH: usize = 5;

/// Creates a plain chat that works in `folder`, inside `space_id`, which it needs (`create_chat`).
pub fn create_folder_chat(app: &App, text: &str, space_id: Option<&str>, folder: &str) -> Result<Result<Json, NotFound>, String> {
	checked_folder(folder)?;
	create_chat_in(app, text, space_id, Some(folder))
}

/// Creates a plain chat that works in `folder`, inside a new space nobody has named, made with
/// it: the teacher names the space in its next reply.
pub fn create_folder_chat_in_new_space(app: &App, text: &str, folder: &str) -> Result<Result<Json, NotFound>, String> {
	checked_folder(folder)?;
	new_space_with(app, |space| create_chat_in(app, text, space["id"].as_str(), Some(folder))).map_err(|failure| failure.error)?
}

/// Refuses with `NOT_A_FOLDER` all but the whole path of a folder that is there.
fn checked_folder(folder: &str) -> Result<(), String> {
	let path = Path::new(folder);
	if path.is_absolute() && path.is_dir() { Ok(()) } else { Err(NOT_A_FOLDER.to_owned()) }
}

/// The open space a new chat in `folder` takes without asking: the one whose linked folder holds
/// it, the nearest when several do. None when none does, or two link that same nearest folder.
pub fn space_holding(app: &App, folder: &str) -> Option<Json> {
	let mut holding: Vec<(usize, Json)> = app
		.stores
		.spaces
		.list_spaces()
		.into_iter()
		.filter(|space| !space["closed"].truthy())
		.filter_map(|space| {
			let linked = real_path(Path::new(space["linkedFolder"].as_str().filter(|linked| !linked.is_empty())?))?;
			is_path_inside_folder(folder, &linked, true).then(|| (linked.components().count(), space))
		})
		.collect();
	holding.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
	match holding.as_slice() {
		[(depth, space), rest @ ..] if rest.first().is_none_or(|(next, _)| next < depth) => Some(space.clone()),
		_ => None,
	}
}

/// The newest chats of space `space_id` a folder with no chat may go on with instead of a new one:
/// plain chats (lessons, homework and practice stay in the window) that work in no folder yet.
pub fn chats_to_go_on_with(app: &App, space_id: &str) -> Vec<Json> {
	let free = |chat: &Json| is_plain_chat(chat) && chat["folder"].as_str().is_none_or(str::is_empty);
	app.stores.chats.list_space_chats(space_id).into_iter().filter(free).take(CHATS_TO_GO_ON_WITH).collect()
}

/// Chat `chat_id`, one of `chats_to_go_on_with`, works in `folder` from now on and goes on there.
pub fn go_on_in_folder(app: &App, chat_id: &str, folder: &str) -> Result<Json, String> {
	checked_folder(folder)?;
	match app.stores.chats.set_chat_folder(chat_id, folder) {
		Ok(chat) => Ok(chat),
		Err(FolderRefused::Taken) => Err(IN_ANOTHER_FOLDER.to_owned()),
		Err(FolderRefused::Gone) => Err(CHAT_GONE.to_owned()),
		Err(FolderRefused::NotSaved(why)) => {
			eprintln!("[folder chats] {chat_id} did not take {folder}: {why}");
			Err(NOT_SAVED.to_owned())
		}
	}
}

/// The chat that goes on in `folder`: of those started there, the one last worked in.
pub fn folder_chat(app: &App, folder: &str) -> Option<Json> {
	app.stores.chats.list_chats().into_iter().find(|chat| chat["folder"].as_str() == Some(folder))
}

/// The folder a folder chat works in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChatFolder {
	pub(super) path: PathBuf,
	/// The chat's agent changes files inside it without asking.
	pub(super) free_writes: bool,
}

impl ChatFolder {
	/// True when `raw`, a path the teacher names, is a file inside the folder, with links followed.
	pub(super) fn holds_file(&self, raw: &str) -> bool {
		is_path_inside_folder(raw, &self.path, false) && self.path.join(raw).is_file()
	}
}

/// The folder `record`'s chat works in, while it is still there.
pub(super) fn chat_folder(record: &Json, home: &Path, godspeed: &Path) -> Option<ChatFolder> {
	let path = record["folder"].as_str().map(PathBuf::from).filter(|folder| folder.is_dir())?;
	Some(ChatFolder { free_writes: free_writes_in(&path, home, godspeed), path })
}

/// True when the chat's agent changes files in `folder` without asking. Every change still asks
/// when the learner's `home` is that folder or lies inside it, and when the `godspeed` folder does
/// or holds it: godspeed's own files change as they do in any other chat.
fn free_writes_in(folder: &Path, home: &Path, godspeed: &Path) -> bool {
	// A folder whose real place cannot be read is never free.
	let Some(real) = real_path(folder) else { return false };
	let holds = |kept: &Path| is_path_inside_folder(&kept.to_string_lossy(), &real, true);
	let in_godspeed = is_path_inside_folder(&real.to_string_lossy(), godspeed, true);
	!holds(home) && !holds(godspeed) && !in_godspeed
}

/// The ask rule of a chat that works in the learner's `folder` (`works_in`: its real place): it
/// changes files inside it without asking. A watch of a problem's test there ends before the
/// change is made, which no other hearing of the change is sure to be.
pub(super) fn free_changes(app: &Arc<App>, chat_id: &str, folder: PathBuf, works_in: PathBuf) -> AskRule {
	let (app, chat_id) = (Arc::downgrade(app), chat_id.to_owned());
	Arc::new(move |ask| {
		let free = changes_file_inside(ask, &folder);
		if free && let Some(app) = app.upgrade() {
			test_watch::teacher_may_change_files(&app, &chat_id, &works_in);
		}
		free
	})
}

/// True when `ask`, a turn's permission question, is one of the agent's file changes on a file
/// inside `folder`, the folder the agent works in, with links followed.
fn changes_file_inside(ask: &Ask, folder: &Path) -> bool {
	let Ask::Tool { name, input } = ask else { return false };
	let normalized = normalize_own_tool(name);
	if !CHANGE_TOOLS.contains(&normalized) {
		return false;
	}
	// The one path the tool writes to, so no second path in the question is judged in its place.
	let path_key = match name.as_str() {
		"NotebookEdit" => "notebook_path",
		"write_file" | "edit_file" => "Path",
		"write_to_file" | "replace_file_content" | "multi_replace_file_content" => "TargetFile",
		_ => "file_path",
	};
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
		let space_id = app.stores.spaces.create_space(&json!({ "name": "C" })).unwrap()["id"].str_or_empty().to_owned();

		let made = create_folder_chat(&app, "Pointers", Some(&space_id), &folder).unwrap().unwrap();
		assert_eq!(made["folder"], json!(folder));
		let (home, godspeed) = (root.join("home"), root.join("home/godspeed"));
		assert_eq!(chat_folder(&made, &home, &godspeed), Some(ChatFolder { path: code.clone(), free_writes: true }));
		assert_eq!(chat_folder(&made, &code, &godspeed), Some(ChatFolder { path: code.clone(), free_writes: false }), "the learner's home");
		create_folder_chat(&app, "Structs", Some(&space_id), &other.to_string_lossy()).unwrap().unwrap();
		create_chat(&app, "No folder", Some(&space_id)).unwrap().unwrap();
		assert_eq!(folder_chat(&app, &folder).unwrap()["id"], made["id"]);

		assert_eq!(create_folder_chat(&app, "Hi", None, &root.join("gone").to_string_lossy()), Err(NOT_A_FOLDER.to_owned()));
		assert_eq!(create_folder_chat(&app, "Hi", None, "code"), Err(NOT_A_FOLDER.to_owned()));
		assert_eq!(create_folder_chat_in_new_space(&app, "Hi", "code"), Err(NOT_A_FOLDER.to_owned()));
		assert_eq!(app.stores.spaces.list_spaces().len(), 1, "a folder that is not one made a space");
		let in_new = create_folder_chat_in_new_space(&app, "Hi", &other.to_string_lossy()).unwrap().unwrap();
		let new_space = app.stores.spaces.get_space(in_new["spaceId"].str_or_empty()).expect("the chat's new space");
		assert_eq!((new_space["name"].as_str(), new_space["unnamed"].as_bool()), (Some("New space"), Some(true)));
		std::fs::remove_dir_all(&code).unwrap();
		assert_eq!(chat_folder(&made, &home, &godspeed), None, "a folder that went away holds no chat");
	}

	#[test]
	fn a_new_chat_takes_the_open_space_whose_linked_folder_is_nearest_around_its_folder() {
		let root = scratch_dir("folder-chat-space");
		let app = test_app(&root);
		let (course, code) = (root.join("cse29"), root.join("cse29/pa3"));
		std::fs::create_dir_all(&code).unwrap();
		let space = |name: &str, linked: &Path| {
			let id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
			app.stores.spaces.update_space(&id, &json!({ "linkedFolder": linked.to_string_lossy() })).unwrap();
			id
		};
		let folder = code.to_string_lossy().into_owned();
		assert_eq!(space_holding(&app, &folder), None, "no space links a folder around it");
		space("Systems", &root);
		let cse29 = space("CSE 29", &course);
		assert_eq!(space_holding(&app, &folder).map(|space| space["id"].clone()), Some(json!(cse29)), "the nearest linked folder");
		assert_eq!(space_holding(&app, &course.to_string_lossy()).map(|space| space["id"].clone()), Some(json!(cse29)), "the linked folder itself");
		space("CSE 29 again", &course);
		assert_eq!(space_holding(&app, &folder), None, "two spaces link the nearest folder, so the learner picks");
		app.stores.spaces.update_space(&cse29, &json!({ "closed": true })).unwrap();
		assert_eq!(space_holding(&app, &folder).map(|space| space["name"].clone()), Some(json!("CSE 29 again")), "a closed space takes no chat");
	}

	#[test]
	fn a_folder_with_no_chat_may_go_on_with_one_of_its_spaces_newest_plain_chats() {
		let root = scratch_dir("folder-chat-go-on");
		let app = test_app(&root);
		let (code, other) = (root.join("code"), root.join("other"));
		std::fs::create_dir_all(&code).unwrap();
		std::fs::create_dir_all(&other).unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		let chat = |title: &str, kind: &str| app.stores.chats.create_chat(title, Some(kind), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let titles = |chats: Vec<Json>| chats.iter().map(|chat| chat["title"].str_or_empty().to_owned()).collect::<Vec<_>>();
		for at in 1..=6 {
			chat(&format!("Chat {at}"), "study");
			std::thread::sleep(std::time::Duration::from_millis(5));
		}
		chat("A lesson", "teach");
		chat("Homework 3", "homework");
		let planned = chat("Study for the midterm", "study");
		app.stores.chats.save_tree(&planned, &json!({ "nodes": [{ "id": "n1", "title": "Pointers" }], "edges": [] })).unwrap();
		create_folder_chat(&app, "Elsewhere", Some(&space_id), &other.to_string_lossy()).unwrap().unwrap();
		assert_eq!(titles(chats_to_go_on_with(&app, &space_id)), ["Chat 6", "Chat 5", "Chat 4", "Chat 3", "Chat 2"], "the five newest plain chats in no folder");

		let picked = chats_to_go_on_with(&app, &space_id)[1]["id"].str_or_empty().to_owned();
		let folder = code.to_string_lossy().into_owned();
		assert_eq!(go_on_in_folder(&app, &picked, &folder).unwrap()["folder"], json!(folder));
		assert_eq!(folder_chat(&app, &folder).unwrap()["id"], json!(picked), "the folder goes on with it");
		assert!(!titles(chats_to_go_on_with(&app, &space_id)).contains(&"Chat 5".to_owned()), "a chat in a folder is offered no more");
		assert_eq!(go_on_in_folder(&app, &picked, &other.to_string_lossy()), Err(IN_ANOTHER_FOLDER.to_owned()), "a chat keeps the folder it took");
		assert_eq!(app.stores.chats.get_chat(&picked).unwrap()["folder"], json!(folder));
		assert_eq!(go_on_in_folder(&app, &picked, "code"), Err(NOT_A_FOLDER.to_owned()));
		assert_eq!(go_on_in_folder(&app, "chat_gone", &folder), Err(CHAT_GONE.to_owned()));
	}

	#[test]
	fn the_folder_holds_only_the_files_inside_it() {
		let root = scratch_dir("folder-holds");
		let code = root.join("code");
		std::fs::create_dir_all(code.join("src")).unwrap();
		for file in [code.join("two_sum.py"), code.join("src/lib.rs"), root.join("secret.py")] {
			gs_base::fsx::write_text_atomic(&file, "").unwrap();
		}
		let folder = ChatFolder { path: code.clone(), free_writes: true };
		assert!(folder.holds_file("two_sum.py") && folder.holds_file("src/lib.rs") && folder.holds_file(&code.join("two_sum.py").to_string_lossy()));
		for outside in ["missing.py", "src", "../secret.py", &root.join("secret.py").to_string_lossy(), ""] {
			assert!(!folder.holds_file(outside), "{outside:?} is no file of the folder");
		}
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
		assert!(changes_file_inside(&Ask::Tool { name: "write_file".to_owned(), input: json!({ "Path": code.join("swap.c").to_string_lossy().into_owned() }) }, &code));
		assert!(changes_file_inside(&Ask::Tool { name: "edit_file".to_owned(), input: json!({ "Path": code.join("src/main.c").to_string_lossy().into_owned() }) }, &code));
		assert!(changes_file_inside(&Ask::Tool { name: "replace_file_content".to_owned(), input: json!({ "TargetFile": code.join("swap.c").to_string_lossy().into_owned() }) }, &code));
		assert!(!changes_file_inside(&Ask::Tool { name: "write_file".to_owned(), input: json!({ "Path": other.join("x.c").to_string_lossy().into_owned() }) }, &code));
		assert!(!changes_file_inside(&Ask::Tool { name: "read_file".to_owned(), input: json!({ "Path": code.join("swap.c").to_string_lossy().into_owned() }) }, &code));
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
		assert!(!free_writes(&home));
		assert!(!free_writes(&root), "a folder above the home");
		assert!(!free_writes(&godspeed));
		assert!(!free_writes(&home.join("Documents")), "a folder that holds the godspeed folder");
		let (code, beside) = (home.join("code/cse29"), home.join("Documents/godspeed-notes"));
		let own = [".godspeed", "spaces/cse29", "made/hw3"].map(|inside| godspeed.join(inside));
		for folder in own.iter().chain([&code, &beside]) {
			std::fs::create_dir_all(folder).unwrap();
		}
		for folder in &own {
			assert!(!free_writes(folder), "{folder:?}: a folder of godspeed's own");
		}
		assert!(free_writes(&code));
		assert!(free_writes(&beside), "a folder whose name only begins like the godspeed folder's");
		assert!(!free_writes(&home.join("code/gone")), "a folder that is not there");
		// A godspeed folder still to be made is kept by the folder that will hold it.
		assert!(!free_writes_in(&code, &home, &code.join("godspeed")));
		assert!(free_writes_in(&code, &home, &home.join("later/godspeed")));
	}
}
