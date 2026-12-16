//! THE SPACE CARD (space-card.ts): the short [Space context] message a lesson in a space opens
//! with: space name, the learner's description, the space files (size, state, and the path the
//! teacher can open) and the topics of the space's graph with their fact counts. It is a snapshot
//! from when the lesson started; the read_space tool gives the current version.

use std::path::{Path, PathBuf};

use gs_agent::fs_tools::fs_shared::SpaceFileMatch;
use gs_base::config::resolve;
use gs_base::fsx;
use gs_base::locks::LockKey;
use gs_core::messages::role::is_custom;
use gs_core::contracts::chat::ChatKind;
use gs_core::contracts::space::is_recording_file;
use gs_core::graph::topics::resolve_topics;
use gs_core::messages::native_messages::new_space_context_message;
use gs_core::spaces::space_record::{fits_into, is_unnamed};
use gs_json::{Json, Obj, json};

use crate::App;
use crate::graph::graph::graph_of;

/// The folder a space file is in on this computer: the space's own files folder for a copied file,
/// its linked folder otherwise (None when it has none).
pub fn space_file_folder(app: &App, record: &Json, file: &Json) -> Option<PathBuf> {
	if file["origin"].as_str() == Some("copied") {
		app.stores.spaces.files_dir(record["id"].as_str()?).ok()
	} else {
		record["linkedFolder"].as_str().filter(|f| !f.is_empty()).map(PathBuf::from)
	}
}

/// Absolute path of a space file on this computer (None when its linked folder is gone).
pub fn space_file_path(app: &App, record: &Json, file: &Json) -> Option<String> {
	let abs = resolve(&space_file_folder(app, record, file)?.join(file["path"].str_or_empty()));
	Some(abs.to_string_lossy().into_owned())
}

/// Where a space file's text is on this computer: a recording's is its transcript (its lecture's
/// transcript file, or the one made from it). None when there is none to read.
pub(crate) fn readable_path(app: &App, record: &Json, file: &Json) -> Option<String> {
	let covering = file["transcriptId"].as_str().filter(|t| !t.is_empty()).and_then(|t| record["files"].items().iter().find(|f| f["id"].as_str() == Some(t)));
	if let Some(covering) = covering {
		return space_file_path(app, record, covering);
	}
	let path = space_file_path(app, record, file)?;
	if !is_recording_file(file["name"].str_or_empty()) {
		return Some(path);
	}
	transcript_path_of(app, record["id"].as_str()?, file["id"].str_or_empty()).filter(|t| t.exists()).map(|t| t.to_string_lossy().into_owned())
}

/// Where a recording's transcript is kept (inside the app's own space folder: a linked folder is
/// never written to).
pub(crate) fn transcript_path_of(app: &App, space_id: &str, file_id: &str) -> Option<PathBuf> {
	Some(app.stores.spaces.files_dir(space_id).ok()?.join("transcripts").join(format!("{file_id}.txt")))
}

/// Canonicalizes a path when it exists on disk, falling back to lexical resolution so symlinks
/// (such as shortcuts under the godspeed folder) match their underlying space file.
fn normalized_path(path: &Path) -> PathBuf {
	fsx::real_path(path).unwrap_or_else(|| resolve(path))
}

/// Matches `path` against each file's derived path in `record`, checking lexical paths first
/// (zero syscalls) and only canonicalizing candidates whose file name matches `target_real` so
/// unrelated files in a linked Google Drive folder are never touched on disk.
fn match_file_paths(record: &Json, path: &Path, path_of: impl Fn(&Json) -> Option<String>) -> Option<SpaceFileMatch> {
	let target_resolved = resolve(path);
	let mut candidates: Vec<(&Json, PathBuf)> = Vec::new();
	for file in record["files"].items() {
		let Some(candidate) = path_of(file) else { continue };
		let candidate_path = PathBuf::from(candidate);
		if resolve(&candidate_path) == target_resolved {
			return Some(SpaceFileMatch { id: file["id"].str_or_empty().to_owned(), name: file["name"].str_or_empty().to_owned() });
		}
		candidates.push((file, candidate_path));
	}
	let target_real = normalized_path(path);
	let target_name = target_real.file_name().map(|n| n.to_string_lossy().to_lowercase());
	for (file, candidate_path) in candidates {
		let cand_name = candidate_path.file_name().map(|n| n.to_string_lossy().to_lowercase());
		if target_name.is_some() && cand_name != target_name {
			continue;
		}
		if normalized_path(&candidate_path) == target_real {
			return Some(SpaceFileMatch { id: file["id"].str_or_empty().to_owned(), name: file["name"].str_or_empty().to_owned() });
		}
	}
	None
}

/// Returns the space file that `path` points to, checking direct file paths first and then
/// readable paths (such as generated recording transcripts).
pub(crate) fn space_file_for_path(app: &App, space_id: &str, path: &Path) -> Option<SpaceFileMatch> {
	let record = app.stores.spaces.get_space(space_id)?;
	match_file_paths(&record, path, |file| space_file_path(app, &record, file))
		.or_else(|| match_file_paths(&record, path, |file| readable_path(app, &record, file)))
}

/// The card's data for a space as it stands now. A recording is listed by its transcript
/// (`readable_path`); unreadable files are listed without a path. Err when the space's graph
/// cannot be read.
pub fn space_card_for(app: &App, record: &Json) -> Result<Json, String> {
	let id = record["id"].str_or_empty();
	let sizes = app.search.file_extents(id);
	let topics = space_topics(app, id)?;
	let files = record["files"].items();
	let listed: Vec<Json> = files
		.iter()
		.map(|file| {
			let p = readable_path(app, record, file);
			let mut entry = Obj::new();
			entry.insert("id", file["id"].clone());
			entry.insert("name", file["name"].clone());
			entry.insert("kind", file["kind"].clone());
			entry.insert("path", p.map_or(Json::Null, Json::from));
			if let Some(size) = sizes.get(file["id"].str_or_empty()).filter(|s| s.truthy()) {
				entry.insert("size", size.clone());
			}
			entry.insert("status", file["status"].clone());
			Json::Obj(entry)
		})
		.collect();
	let mut card = Obj::new();
	card.insert("spaceId", record["id"].clone());
	card.insert("name", record["name"].clone());
	card.insert("description", record["description"].clone());
	if let Some(folder) = record["linkedFolder"].as_str().filter(|f| !f.is_empty()) {
		card.insert("linkedFolder", folder);
	}
	card.insert("files", listed);
	if !topics.is_empty() {
		card.insert("topics", topics);
	}
	Ok(Json::Obj(card))
}

/// The space graph's topics with how many facts each holds.
pub(crate) fn space_topics(app: &App, space_id: &str) -> Result<Vec<Json>, String> {
	let graph = graph_of(app, Some(space_id))?;
	let snapshot = app.stores.graphs.read_topics(Some(space_id))?;
	let fact_ids: Vec<String> = graph.nodes.iter().filter_map(|n| n["id"].as_str().map(str::to_owned)).collect();
	Ok(resolve_topics(snapshot.as_ref(), &fact_ids).iter().map(|t| json!({ "id": t["id"], "name": t["name"], "facts": t["members"].as_arr().map_or(0, Vec::len) })).collect())
}

/// A plain chat's space card: `space_card_for`, with `unnamed` while nobody has named the space,
/// which asks the teacher to name it, and then `others`, the learner's other open spaces, of which
/// the teacher may say the chat fits one. Only a plain chat's teacher has the tool that does both.
pub(crate) fn chat_space_card(app: &App, record: &Json) -> Result<Json, String> {
	let mut card = space_card_for(app, record)?;
	if is_unnamed(record) && let Some(obj) = card.as_obj_mut() {
		obj.insert("unnamed", true);
		let others: Vec<Json> = app.stores.spaces.list_space_records().iter().filter(|other| fits_into(other, record)).map(|other| json!({ "id": other["id"], "name": other["name"], "description": other["description"] })).collect();
		if !others.is_empty() {
			obj.insert("others", others);
		}
	}
	Ok(card)
}

/// Puts (or replaces) a lesson's space card: the first space-context marker is swapped for the
/// new space's card; a lesson without one gets it as its first message. Under the lesson's lock,
/// so a message saved meanwhile is not written over.
pub(crate) fn apply_space_card(app: &App, chat_id: &str, record: &Json) -> Result<(), String> {
	let _held = app.locks.lock(LockKey::Chat(chat_id));
	let Some(chat) = app.stores.chats.get_chat(chat_id) else { return Ok(()) };
	let mut messages = chat["messages"].as_arr().cloned().unwrap_or_default();
	let card = if ChatKind::of(&chat) == ChatKind::Chat { chat_space_card(app, record) } else { space_card_for(app, record) };
	let mut card = new_space_context_message(&card?);
	match messages.iter().position(|m| is_custom(m, "space-context")) {
		Some(at) => {
			if let Some(obj) = card.as_obj_mut() {
				obj.insert("id", messages[at]["id"].clone());
			}
			messages[at] = card;
		}
		None => messages.insert(0, card),
	}
	app.stores.chats.save_messages(chat_id, &messages)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn space_file_for_path_resolves_copied_files_and_symlinks() {
		let root = scratch_dir("space-card-lookup");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let added = crate::spaces::add_copied_file(&app, &space_id, "HW7.pdf", b"%PDF-1.4").unwrap();
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let abs = PathBuf::from(space_file_path(&app, &record, &added).unwrap());
		let expected = SpaceFileMatch { id: added["id"].str_or_empty().to_owned(), name: "HW7.pdf".to_owned() };
		assert_eq!(space_file_for_path(&app, &space_id, &abs), Some(expected.clone()));
		#[cfg(unix)]
		{
			let shortcut = root.join("HW7-shortcut.pdf");
			std::os::unix::fs::symlink(&abs, &shortcut).unwrap();
			assert_eq!(space_file_for_path(&app, &space_id, &shortcut), Some(expected));
		}
		assert_eq!(space_file_for_path(&app, &space_id, &root.join("other.pdf")), None);

		// A PDF inside a linkedFolder also resolves via both its linked path and a separate symlink.
		let drive = root.join("GoogleDrive/CSE21");
		std::fs::create_dir_all(drive.join("Homework")).unwrap();
		let linked_pdf = drive.join("Homework/HW8.pdf");
		fsx::write_atomic(&linked_pdf, b"%PDF-1.4", None).unwrap();
		app.stores.spaces
			.rewrite_space(&space_id, |r| {
				let mut next = r.clone();
				let obj = next.as_obj_mut().unwrap();
				obj.insert("linkedFolder", drive.to_string_lossy().into_owned());
				let mut files = obj.get("files").and_then(Json::as_arr).cloned().unwrap_or_default();
				files.push(json!({ "id": "f_linked_hw8", "origin": "linked", "name": "HW8.pdf", "path": "Homework/HW8.pdf", "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" }));
				obj.insert("files", files);
				next
			})
			.unwrap();
		let expected_linked = SpaceFileMatch { id: "f_linked_hw8".to_owned(), name: "HW8.pdf".to_owned() };
		assert_eq!(space_file_for_path(&app, &space_id, &linked_pdf), Some(expected_linked.clone()));
		#[cfg(unix)]
		{
			let spaces_shortcut_dir = root.join("godspeed/spaces/CSE21");
			std::fs::create_dir_all(&spaces_shortcut_dir).unwrap();
			let shortcut = spaces_shortcut_dir.join("HW8_alias.pdf");
			std::os::unix::fs::symlink(&linked_pdf, &shortcut).unwrap();
			assert_eq!(space_file_for_path(&app, &space_id, &shortcut), Some(expected_linked));
		}
	}
}
