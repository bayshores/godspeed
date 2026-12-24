//! A space's file list: adding, replacing, re-kinding, retrying and removing files (spaces.ts).
//! The list is a read-modify-write record, so every change runs under the space's lock.

use std::path::Path;
use std::sync::Arc;

use gs_base::config::is_absolute;
use gs_base::hash::sha256_text;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::text::same_name;
use gs_base::{events::EventKind, fsx, ids, time};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::lecture_transcript::recordings_to_recheck;
use gs_core::spaces::tex_source::pair_tex_files;
use gs_core::contracts::space::{GOOGLE_DOCS_HINT, safe_name, supported_space_file_extensions};
use gs_core::graph::graph_deletion::delete_source_traces;
use gs_files::text::{is_readable_space_file, looks_like_text};
use gs_json::{Json, Obj, json};

use super::folder::remove_copy_dir;
use super::folder_ops::{move_to_trash, trash_tree_entry, validate_entry_name};
use super::space_card::space_file_path;
use super::pipeline::enqueue_file;
use super::text_cache::drop_file_texts;
use super::{SpaceOutcome, fail, no_space};
use crate::App;
use crate::graph::extraction_runs::extraction_statuses;
use crate::turns::attachments::attached_pdf_name;
use crate::turns::files_lesson::covers;

/// The extraction_running refusal for the agent, and for the learner who moves the file to the Trash.
pub(crate) const AGENT_FILE_READING_REFUSAL: &str = "This file is still being turned into facts. Try again once that is done.";

/// The notes-source id a space file's facts are born under: unique per space + file, so the same
/// filename in two spaces never collides.
pub fn source_id_for(space_id: &str, file_id: &str) -> String {
	format!("src_{}", &sha256_text(&format!("{space_id}:{file_id}"))[..12])
}

pub(super) fn file_in<'a>(record: &'a Json, file_id: &str) -> Option<&'a Json> {
	record["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id))
}

/// The space's deadlines that use the file, the interview still waiting for its date included.
pub(super) fn deadlines_linking<'a>(record: &'a Json, file_id: &str) -> Vec<&'a Json> {
	record["deadlines"].items().iter().chain([&record["waitingDeadline"]]).filter(|d| covers(d, file_id)).collect()
}

/// A character a file name must not hold: a control character, or one that turns the writing
/// around (a right-to-left override), which can make a name look like another.
pub(super) fn is_unseen(c: char) -> bool {
	c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn new_file_id() -> String {
	ids::uuid_hex("f", 12)
}

/// Replaces the space's file list with `change(files)` and records `removed` in the Recent
/// changes. Recordings a transcript now covers (or no longer covers), and .tex files whose PDF
/// came or went, go back to pending and are queued. The record as saved; None for an unknown space.
pub(super) fn mutate_files(app: &Arc<App>, space_id: &str, change: impl FnOnce(Vec<Json>) -> Vec<Json>, removed: &[Json]) -> Option<Json> {
	let (next, recheck) = {
		let _guard = app.locks.lock(LockKey::Space(space_id));
		let record = app.stores.spaces.get_space(space_id)?;
		let mut files = change(record["files"].items().to_vec());
		let mut recheck = recordings_to_recheck(&files);
		recheck.extend(pair_tex_files(&mut files));
		for file in &mut files {
			if file["id"].as_str().is_some_and(|id| recheck.iter().any(|r| r == id))
				&& let Some(obj) = file.as_obj_mut()
			{
				obj.insert("status", FileStatus::Pending);
				obj.remove("transcriptId");
			}
		}
		match app.stores.spaces.save_files(space_id, files, removed) {
			Ok(next) => (next, recheck),
			Err(err) => {
				eprintln!("[spaces] could not save the files of {space_id}: {err}");
				return None;
			}
		}
	};
	app.events.emit(EventKind::SpacesChanged, json!({}));
	for id in &recheck {
		enqueue_file(app, space_id, id);
	}
	Some(next)
}

/// A file change: each key set, or removed where the value is None (`undefined` in the TS patch).
pub(super) type Patch<'a> = &'a [(&'a str, Option<Json>)];

/// Patches one file; the file as stored.
pub(super) fn patch_file(app: &Arc<App>, space_id: &str, file_id: &str, patch: Patch) -> Option<Json> {
	let next = mutate_files(
		app,
		space_id,
		|files| {
			files
				.into_iter()
				.map(|mut f| {
					if f["id"].as_str() == Some(file_id)
						&& let Some(obj) = f.as_obj_mut()
					{
						for (key, value) in patch {
							match value {
								Some(v) => obj.insert(*key, v.clone()),
								None => obj.remove(key),
							};
						}
					}
					f
				})
				.collect()
		},
		&[],
	)?;
	file_in(&next, file_id).cloned()
}

/// Said when a change to a file could not be saved.
pub(super) const LIST_NOT_SAVED: &str = "Could not save the file list.";

/// The refusal when `drop_file` says no: its facts or the list could not be saved.
pub(super) const FILE_NOT_REMOVED: &str = "Could not take the file out of the space.";

/// `patch_file` for a change the learner or the teacher asked for: one that was not saved is an
/// error, never told as done.
fn save_file_change(app: &Arc<App>, space_id: &str, file_id: &str, patch: Patch) -> SpaceOutcome<Json> {
	patch_file(app, space_id, file_id, patch).map_or_else(|| fail("save_failed", LIST_NOT_SAVED), Ok)
}

/// Why a file can't be copied into a space; None when it can.
pub(crate) fn copied_file_problem(name: &str, bytes: &[u8]) -> Option<String> {
	let clean = safe_name(name);
	if is_readable_space_file(&clean, || Some(looks_like_text(bytes))) == Some(true) {
		return None;
	}
	let supported: Vec<&str> = supported_space_file_extensions().collect();
	Some(format!("{clean}: unsupported file type. Supported: {}, and plain text with no extension. {GOOGLE_DOCS_HINT}", supported.join(" ")))
}

/// Copies a file the learner added into the space (Add files, a drop on the Files page, the
/// first-run setup): study material until its first read sorts it.
pub fn add_copied_file(app: &Arc<App>, space_id: &str, name: &str, bytes: &[u8]) -> SpaceOutcome<Json> {
	add_file(app, space_id, name, bytes, None, false, true)
}

/// Whether the teacher wrote `file` and it is still the space's own copy. A file of the linked
/// folder is the learner's, also one saved with the teacher's mark.
pub(super) fn is_teachers_copy(file: &Json) -> bool {
	file["written"].truthy() && file["origin"].str_or_empty() == "copied"
}

/// A file the agent writes from text (add_space_file with name and text, import_notes), marked
/// `written`: a later write by that name replaces only such a file and keeps its id, and the
/// learner's own file by that name is never written over. Ok holds the file and whether it was
/// replaced; Err is the words for the agent.
pub(crate) fn write_agent_file(app: &Arc<App>, space_id: &str, name: &str, bytes: &[u8], kind: FileKind) -> Result<(Json, bool), String> {
	validate_entry_name(&safe_name(name)).map_err(|failure| failure.error)?;
	let record = app.stores.spaces.get_space(space_id);
	let same = record.as_ref().and_then(|r| file_named(r, name)).cloned();
	let written = match same {
		Some(file) if is_teachers_copy(&file) => replace_copied_file(app, space_id, file["id"].str_or_empty(), bytes, kind).map(|f| (f, true)),
		Some(file) if file["origin"].str_or_empty() == "linked" => return Err(format!("{name} is a file in the learner's linked folder, which this tool can't replace. Pick another name.")),
		Some(_) => return Err(format!("This space already has a file named {name} that this tool can't replace. Pick another name, or ask the learner to pick Move to Trash in the menu on the old file's row in the sidebar.")),
		None => add_file(app, space_id, name, bytes, Some(kind), true, false).map(|f| (f, false)),
	};
	written.map_err(|failure| failure.error)
}

/// The list entry of a file copied into `files/<id>/<name>`, waiting for its first read. `kind`:
/// the kind the agent gave, which stays; None for the learner's own file, which that read sorts.
/// A file the teacher `written` needs no approval before its facts.
pub(super) fn copied_entry(id: &str, name: &str, kind: Option<FileKind>, written: bool) -> Obj {
	let mut file = Obj::new();
	file.insert("id", id);
	file.insert("origin", "copied");
	file.insert("name", name);
	file.insert("path", format!("{id}/{name}"));
	file.insert("kind", kind.unwrap_or(FileKind::Study));
	if kind.is_some() {
		file.insert("kindChosen", true);
	}
	file.insert("contentFp", "");
	file.insert("status", FileStatus::Pending);
	file.insert("addedAt", time::iso_now());
	if written {
		file.insert("written", true);
		file.insert("approvedForFacts", true);
	}
	file
}

/// The space's file saved under `name` (`same_name`), its linked folder's files included, since the
/// Files list shows both by name. The learner's copies and the teacher's writes both match names
/// this way.
fn file_named<'a>(record: &'a Json, name: &str) -> Option<&'a Json> {
	let clean = safe_name(name);
	record["files"].items().iter().find(|f| same_name(f["name"].str_or_empty(), &clean))
}

/// `kind`: the kind the agent gave, which stays; None for the learner's own file, which its first
/// read sorts. `refuse_taken_name`: a file the learner adds never takes a name the space already
/// has; a file the agent builds, or a PDF attached in a chat, may.
fn add_file(app: &Arc<App>, space_id: &str, name: &str, bytes: &[u8], kind: Option<FileKind>, written: bool, refuse_taken_name: bool) -> SpaceOutcome<Json> {
	// Held from the check to the list entry: a space deleted in between would leave the copy in a
	// folder nothing lists.
	let _held = app.locks.lock(LockKey::Space(space_id));
	let Some(record) = app.stores.spaces.get_space(space_id) else {
		return no_space();
	};
	if let Some(problem) = copied_file_problem(name, bytes) {
		return fail("unsupported_type", problem);
	}
	let clean = safe_name(name);
	if refuse_taken_name && file_named(&record, name).is_some() {
		return fail("duplicate_name", format!("This space already has a file named {clean}."));
	}
	let id = new_file_id();
	let Ok(dir) = app.stores.spaces.files_dir(space_id) else { return no_space() };
	let abs = dir.join(&id).join(&clean);
	if let Err(err) = fsx::write_atomic(&abs, bytes, None) {
		eprintln!("[spaces] {}", fsx::node_error_message(&err, "open", &abs));
		return Err(super::SpaceFailure::thrown(format!("Couldn't save {clean}. {}", fsx::plain_reason(&err))));
	}
	let file = Json::Obj(copied_entry(&id, &clean, kind, written));
	let added = file.clone();
	if mutate_files(
		app,
		space_id,
		move |mut files| {
			files.push(added);
			files
		},
		&[],
	)
	.is_none()
	{
		if let Err(err) = std::fs::remove_dir_all(dir.join(&id)) {
			eprintln!("[spaces] could not remove unsaved copy {}: {err}", dir.join(&id).display());
		}
		return fail("save_failed", LIST_NOT_SAVED);
	}
	enqueue_file(app, space_id, &id);
	Ok(file)
}

/// Writes new contents over a file the agent wrote, keeping its id so deadlines that cover it still
/// do; its facts are rebuilt. The agent's kind stays, as when it was added.
pub(crate) fn replace_copied_file(app: &Arc<App>, space_id: &str, file_id: &str, bytes: &[u8], kind: FileKind) -> SpaceOutcome<Json> {
	// Held from the check to the list entry, as in `add_file`.
	let _held = app.locks.lock(LockKey::Space(space_id));
	let record = app.stores.spaces.get_space(space_id);
	let file = record.as_ref().and_then(|r| file_in(r, file_id)).cloned();
	let (Some(record), Some(file)) = (record, file.filter(|f| f["origin"].str_or_empty() == "copied")) else {
		return fail("not_found", "No such copied space file");
	};
	if import_running(app, space_id, &file) {
		return fail("extraction_running", AGENT_FILE_READING_REFUSAL);
	}
	// Marked as not read before the new contents land: a stop in between leaves a file the next
	// start reads, never new text under the old facts.
	let patched = patch_file(app, space_id, file_id, &[("kind", Some(kind.into())), ("kindChosen", Some(true.into())), ("approvedForFacts", Some(true.into())), ("status", Some(FileStatus::Pending.into())), ("contentFp", Some("".into())), ("error", None)]);
	if let Some(abs) = space_file_path(app, &record, &file)
		&& let Err(err) = fsx::write_atomic(Path::new(&abs), bytes, None)
	{
		// The old contents are still there with their facts, so their marks go back.
		patch_file(app, space_id, file_id, &["kind", "kindChosen", "approvedForFacts", "status", "contentFp", "error"].map(|key| (key, file.get(key).cloned())));
		return Err(super::SpaceFailure::thrown(fsx::node_error_message(&err, "open", Path::new(&abs))));
	}
	enqueue_file(app, space_id, file_id);
	Ok(patched.unwrap_or(file))
}

/// The bytes of the file at an absolute path on this computer.
fn read_at(abs_path: &str) -> SpaceOutcome<Vec<u8>> {
	if !is_absolute(abs_path) {
		return fail("bad_path", "Give the file's full (absolute) path");
	}
	let Ok(meta) = std::fs::metadata(abs_path) else {
		return fail("file_not_found", format!("No file at {abs_path}"));
	};
	if !meta.is_file() {
		return fail("not_a_file", format!("{abs_path} is not a file"));
	}
	std::fs::read(abs_path).map_err(|err| super::SpaceFailure::thrown(fsx::node_error_message(&err, "open", Path::new(abs_path))))
}

/// Copies a file from an absolute path on this computer (add_space_file), as the agent's kind. A
/// PDF the learner attached in a chat keeps the name they gave it.
pub(crate) fn add_file_from_path(app: &Arc<App>, space_id: &str, abs_path: &str, kind: FileKind) -> SpaceOutcome<Json> {
	let name = attached_pdf_name(app, abs_path).unwrap_or_else(|| node_basename(abs_path));
	add_file(app, space_id, &name, &read_at(abs_path)?, Some(kind), false, false)
}

/// Copies in a file the agent built in the godspeed folder's made/ (a practice test, its .tex).
/// It is the agent's own, as one it writes from text: adding it again by that name replaces it
/// and keeps its id. `made_from` is where its source stays, from the godspeed folder, so a later
/// session finds it to change and build again.
pub(crate) fn add_made_file(app: &Arc<App>, space_id: &str, abs_path: &str, made_from: &str, kind: FileKind) -> Result<(Json, bool), String> {
	let bytes = read_at(abs_path).map_err(|failure| failure.error)?;
	let (file, replaced) = write_agent_file(app, space_id, &node_basename(abs_path), &bytes, kind)?;
	let kept = patch_file(app, space_id, file["id"].str_or_empty(), &[("madeFrom", Some(made_from.into()))]);
	Ok((kept.unwrap_or(file), replaced))
}

/// Marks a file as made or added for a lesson, so the agent's briefing lists it with that lesson.
pub(crate) fn tie_file_to_lesson(app: &Arc<App>, space_id: &str, file_id: &str, lesson_id: &str) -> Option<Json> {
	patch_file(app, space_id, file_id, &[("lessonId", Some(lesson_id.into()))])
}

/// `path.basename`: the last part, trailing separators ignored.
fn node_basename(p: &str) -> String {
	Path::new(p).file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Switches a file between study material and space info (Move to …, set_space_file_kind):
/// godspeed never sorts it by itself again. Study to info removes its facts; info to study builds them.
pub(crate) fn set_file_kind(app: &Arc<App>, space_id: &str, file_id: &str, kind: FileKind) -> SpaceOutcome<Json> {
	let Some(file) = app.stores.spaces.get_space(space_id).and_then(|r| file_in(&r, file_id).cloned()) else {
		return fail("not_found", "No such space file");
	};
	let chosen = [("kindChosen", Some(Json::from(true))), ("sortedAsInfo", None)];
	if FileKind::of(&file) == Some(kind) {
		return save_file_change(app, space_id, file_id, &chosen);
	}
	let patch = [
		chosen[0].clone(),
		chosen[1].clone(),
		("kind", Some(kind.into())),
		("status", Some(FileStatus::Pending.into())),
		("contentFp", Some("".into())),
		("transcriptId", None),
		("error", None),
	];
	let saved = save_file_change(app, space_id, file_id, &patch)?;
	enqueue_file(app, space_id, file_id);
	Ok(saved)
}

/// Reads a failed (or any) file again. Reading costs no tokens and a retry approves nothing more: a
/// study file nobody approved waits for the learner before its facts are built. `contentFp` stays,
/// since it says which contents an approval was given for.
pub(crate) fn retry_file(app: &Arc<App>, space_id: &str, file_id: &str) -> SpaceOutcome<()> {
	if app.stores.spaces.get_space(space_id).and_then(|r| file_in(&r, file_id).cloned()).is_none() {
		return fail("not_found", "No such space file");
	}
	save_file_change(app, space_id, file_id, &[("status", Some(FileStatus::Pending.into())), ("factsSkipped", None), ("error", None)])?;
	enqueue_file(app, space_id, file_id);
	Ok(())
}

/// The files that go to the Trash with `file_id`: the file itself and, for one copied into the
/// space, the other of a .tex and its PDF, since the two are one item. The .tex comes first, so it
/// is never left without its PDF and read on its own. Empty when the space has no such file.
pub fn trashed_together<'a>(record: &'a Json, file_id: &str) -> Vec<&'a Json> {
	let Some(file) = file_in(record, file_id) else { return Vec::new() };
	if file["origin"].str_or_empty() == "linked" {
		return vec![file];
	}
	let pdf_id = file["pdfId"].as_str().unwrap_or(file_id);
	let mut together: Vec<&Json> = record["files"].items().iter().filter(|f| f["id"].as_str() == Some(pdf_id) || f["pdfId"].as_str() == Some(pdf_id)).collect();
	together.sort_by_key(|f| !f["pdfId"].truthy());
	together
}

/// Moves a file of the space, and those `trashed_together` with it, to the computer's Trash and
/// takes them out of the space with their facts. A copy no longer on the computer only leaves the
/// space.
pub fn trash_file(app: &Arc<App>, space_id: &str, file_id: &str) -> SpaceOutcome<()> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	let Some(file) = file_in(&record, file_id) else {
		return fail("not_found", "This file is no longer in the space.");
	};
	if file["origin"].str_or_empty() == "linked" {
		return trash_tree_entry(app, space_id, file["path"].str_or_empty());
	}
	let together = trashed_together(&record, file_id);
	if together.iter().any(|f| import_running(app, space_id, f)) {
		return fail("extraction_running", AGENT_FILE_READING_REFUSAL);
	}
	for file in together {
		// A place that cannot be read counts as there, so the move to the Trash says what is wrong.
		if let Some(copy) = space_file_path(app, &record, file).filter(|copy| Path::new(copy).try_exists().unwrap_or(true)) {
			move_to_trash(Path::new(&copy), file["name"].str_or_empty())?;
		}
		if !drop_file(app, &record, file, true) {
			return fail("save_failed", FILE_NOT_REMOVED);
		}
	}
	Ok(())
}

/// A file's import runs under `source_id_for`, which a first import has not saved on the file
/// yet.
pub(super) fn import_running(app: &Arc<App>, space_id: &str, file: &Json) -> bool {
	let source_id = source_id_for(space_id, file["id"].str_or_empty());
	extraction_statuses(app).iter().any(|run| run["chatId"].as_str() == Some(source_id.as_str()))
}

/// Facts by `source_id` leave the space graph (shared facts survive by the deletion law).
pub(super) fn drop_source_facts(app: &Arc<App>, space_id: &str, source_id: &str) -> Result<(), String> {
	app.stores.graphs.apply(Some(space_id), |ledgers| delete_source_traces(ledgers, source_id)).map(drop)
}

/// Takes a file out of the space's search index in the background.
pub(super) fn drop_from_search(app: &Arc<App>, space_id: &str, file_id: &str) {
	let (app, space_id, file_id) = (app.clone(), space_id.to_owned(), file_id.to_owned());
	detach("spaces", async move {
		if let Err(err) = app.search.drop_space_file(&space_id, &file_id).await {
			eprintln!("[spaces] could not drop {file_id} from search: {err}");
		}
	});
}

/// The removal: facts, transcript, copy, list entry. Facts go by `source_id_for`, so an import
/// that never saved its id leaves nothing. `listed` puts it in the Recent changes (not when a
/// folder is unlinked). False when the facts or the list could not be saved, so the entry is still
/// in it: facts whose file has left could never be removed.
pub(super) fn drop_file(app: &Arc<App>, record: &Json, file: &Json, listed: bool) -> bool {
	let space_id = record["id"].str_or_empty();
	let file_id = file["id"].str_or_empty();
	if let Err(err) = drop_source_facts(app, space_id, &source_id_for(space_id, file_id)) {
		eprintln!("[spaces] could not drop the facts of {file_id}: {err}");
		return false;
	}
	drop_file_texts(app, space_id, file_id);
	drop_from_search(app, space_id, file_id);
	if file["origin"].str_or_empty() == "copied" {
		remove_copy_dir(app, space_id, file_id);
	}
	let removed = if listed { vec![json!({ "id": file_id, "name": file["name"], "at": time::iso_now() })] } else { Vec::new() };
	mutate_files(app, space_id, |files| files.into_iter().filter(|f| f["id"].as_str() != Some(file_id)).collect(), &removed).is_some()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn source_ids_hash_space_and_file() {
		assert_eq!(source_id_for("cls_a", "f_1"), format!("src_{}", &sha256_text("cls_a:f_1")[..12]));
		assert_eq!(source_id_for("cls_a", "f_1").len(), 16);
	}

	#[test]
	fn a_file_name_is_taken_however_it_keeps_its_accents() {
		let record = json!({ "files": [{ "id": "f_cv", "name": "Re\u{301}sume\u{301}.pdf" }] });
		assert_eq!(file_named(&record, "r\u{e9}sum\u{e9}.pdf").map(|file| &file["id"]), Some(&json!("f_cv")));
		assert_eq!(file_named(&record, "resume.pdf"), None);
	}

	#[test]
	fn a_file_added_as_its_space_goes_leaves_no_copy() {
		let root = scratch_dir("add-copy");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		// The delete holds the space while the add arrives.
		let held = app.locks.lock(LockKey::Space(&id));
		let (adding, space_id) = (app.clone(), id.clone());
		let add = std::thread::spawn(move || add_copied_file(&adding, &space_id, "week1.md", b"# Week 1\n").map_err(|failure| failure.code));
		std::thread::sleep(std::time::Duration::from_millis(100));
		app.stores.spaces.delete_space(&id).unwrap();
		drop(held);
		assert_eq!(add.join().unwrap().map(drop), Err("not_found".to_owned()));
		assert!(!app.paths.spaces.join(&id).exists());
	}

	#[test]
	fn a_file_replaced_as_its_space_goes_leaves_no_copy() {
		let root = scratch_dir("replace-copy");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		let file = json!({ "id": "f_week1", "origin": "copied", "name": "week1.md", "path": "f_week1/week1.md", "kind": "study", "contentFp": "", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file], &[]).unwrap();
		// The delete holds the space while the replace arrives.
		let held = app.locks.lock(LockKey::Space(&id));
		let (replacing, space_id) = (app.clone(), id.clone());
		let replace = std::thread::spawn(move || replace_copied_file(&replacing, &space_id, "f_week1", b"# Week 1, again\n", FileKind::Study).map_err(|failure| failure.code));
		std::thread::sleep(std::time::Duration::from_millis(100));
		app.stores.spaces.delete_space(&id).unwrap();
		drop(held);
		assert_eq!(replace.join().unwrap().map(drop), Err("not_found".to_owned()));
		assert!(!app.paths.spaces.join(&id).exists());
	}

	#[tokio::test]
	async fn a_replaced_file_is_marked_as_not_read_first_and_a_failed_write_puts_its_marks_back() {
		let root = scratch_dir("replace-order");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "copied", "name": "Guide.md", "path": "f1/Guide.md", "kind": "info", "contentFp": "old", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z", "written": true });
		app.stores.spaces.save_files(&id, vec![file], &[]).unwrap();
		let saved = || file_in(&app.stores.spaces.get_space(&id).unwrap(), "f1").unwrap().clone();
		let before = saved();
		let replace = || replace_copied_file(&app, &id, "f1", b"# Mitosis, again\n", FileKind::Study);

		// A folder that holds something is in the file's place, so nothing can be written over it.
		let copy = app.stores.spaces.files_dir(&id).unwrap().join("f1/Guide.md");
		std::fs::create_dir_all(copy.join("held")).unwrap();
		let mut events = app.events.subscribe();
		assert!(replace().is_err());
		assert!(events.try_recv().is_ok_and(|e| e.kind == EventKind::SpacesChanged), "the file was not marked before its new text was written");
		assert_eq!(saved(), before, "the old text lost its marks");
		assert!(app.spaces.queued.lock().is_empty(), "the old text is read again");

		std::fs::remove_dir_all(&copy).unwrap();
		replace().unwrap();
		// The queue's task has not run yet: this test's thread has not awaited anything.
		let after = saved();
		assert_eq!((after["status"].as_str(), after["contentFp"].as_str()), (Some("pending"), Some("")), "{after:?}");
		assert_eq!(std::fs::read(&copy).unwrap(), b"# Mitosis, again\n");
		assert!(app.spaces.queued.lock().contains(&format!("{id}:f1")), "the new text is never read");
	}

	/// A space with a .tex, its PDF and a file of its own, whose copies are not on the disk.
	fn space_with_a_tex_pair(app: &Arc<App>) -> String {
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = |fid: &str, name: &str| json!({ "id": fid, "origin": "copied", "name": name, "path": format!("{fid}/{name}"), "kind": "study", "contentFp": "", "status": "pending", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file("f_pdf", "HW 3.pdf"), file("f_tex", "HW 3.tex"), file("f_notes", "Notes.md")], &[]).unwrap();
		let saved = mutate_files(app, &id, |files| files, &[]).unwrap();
		assert_eq!(saved["files"][1]["pdfId"].as_str(), Some("f_pdf"));
		id
	}

	fn names<'a>(files: impl IntoIterator<Item = &'a Json>) -> Vec<String> {
		files.into_iter().map(|f| f["name"].str_or_empty().to_owned()).collect()
	}

	#[tokio::test]
	async fn a_tex_and_its_pdf_go_to_the_trash_together_and_free_their_names() {
		for picked in ["f_pdf", "f_tex"] {
			let root = scratch_dir(&format!("trash-{picked}"));
			let app = test_app(&root);
			let id = space_with_a_tex_pair(&app);
			let record = app.stores.spaces.get_space(&id).unwrap();
			assert_eq!(names(trashed_together(&record, picked)), ["HW 3.tex", "HW 3.pdf"], "{picked}");
			assert_eq!(names(trashed_together(&record, "f_notes")), ["Notes.md"]);

			trash_file(&app, &id, picked).unwrap();
			assert_eq!(names(app.stores.spaces.get_space(&id).unwrap()["files"].items()), ["Notes.md"], "{picked}");
			assert_eq!(trash_file(&app, &id, picked).unwrap_err().code, "not_found");
			add_copied_file(&app, &id, "HW 3.pdf", b"%PDF-1.4\nsecond").unwrap();
		}
	}

	#[tokio::test]
	async fn a_copied_file_goes_to_the_trash_and_is_not_deleted() {
		let root = scratch_dir("trash-copy");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = add_copied_file(&app, &id, "Notes.md", b"# Sets").unwrap();
		trash_file(&app, &id, file["id"].str_or_empty()).unwrap();
		assert_eq!(std::fs::read(app.stores.spaces.files_dir(&id).unwrap().join("trashed-Notes.md")).unwrap(), b"# Sets");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_file_whose_leaving_is_not_saved_is_an_error() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("trash-save-fails");
		let app = test_app(&root);
		let id = space_with_a_tex_pair(&app);
		let space_dir = app.paths.spaces.join(&id);
		set_writable(&space_dir, false);
		let refused = trash_file(&app, &id, "f_notes");
		set_writable(&space_dir, true);
		assert_eq!(refused.unwrap_err().code, "save_failed");
		assert_eq!(app.stores.spaces.get_space(&id).unwrap()["files"].items().len(), 3);
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_file_whose_facts_cannot_be_removed_stays_until_they_can() {
		use gs_store::graph::Ledger;

		use crate::app::test_support::{give_fact, set_writable};

		let root = scratch_dir("trash-facts-fail");
		let app = test_app(&root);
		let id = space_with_a_tex_pair(&app);
		let graph_dir = give_fact(&app, &id, "f_notes");
		let left = || (app.stores.spaces.get_space(&id).unwrap()["files"].items().len(), app.stores.graphs.read(Some(&id), Ledger::Nodes).unwrap().len());
		set_writable(&graph_dir, false);
		let refused = trash_file(&app, &id, "f_notes");
		set_writable(&graph_dir, true);
		assert_eq!(refused.unwrap_err().code, "save_failed");
		assert_eq!(left(), (3, 1));

		trash_file(&app, &id, "f_notes").unwrap();
		assert_eq!(left(), (2, 0));
	}

	#[test]
	fn basenames_like_node() {
		assert_eq!(node_basename("/a/b/c.txt"), "c.txt");
		assert_eq!(node_basename("/a/b/"), "b");
		assert_eq!(node_basename("/"), "");
	}

	#[cfg(unix)]
	#[test]
	fn a_file_whose_list_save_fails_leaves_no_copy() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("add-save-fails");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		let space_dir = app.paths.spaces.join(&id);
		let files_dir = app.stores.spaces.files_dir(&id).unwrap();
		std::fs::create_dir_all(&files_dir).unwrap();
		// Read-only space dir: the copy lands in writable files/, then saving space.json fails.
		set_writable(&space_dir, false);
		let result = add_copied_file(&app, &id, "week1.md", b"# Week 1\n");
		set_writable(&space_dir, true);
		let failure = result.expect_err("a failed list save must fail the add");
		assert_eq!(failure.code, "save_failed");
		assert!(std::fs::read_dir(&files_dir).unwrap().next().is_none(), "the unsaved copy is removed");
	}

	#[cfg(unix)]
	#[test]
	fn a_change_to_a_file_that_is_not_saved_is_an_error() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("change-save-fails");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "copied", "name": "Syllabus.pdf", "path": "f1/Syllabus.pdf", "kind": "study", "contentFp": "x", "status": "failed", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file], &[]).unwrap();
		let space_dir = app.paths.spaces.join(&id);
		set_writable(&space_dir, false);
		let moved = set_file_kind(&app, &id, "f1", FileKind::Info).map(drop);
		let kept = set_file_kind(&app, &id, "f1", FileKind::Study).map(drop);
		let retried = retry_file(&app, &id, "f1");
		set_writable(&space_dir, true);
		for outcome in [moved, kept, retried] {
			assert_eq!(outcome.unwrap_err().code, "save_failed");
		}
		assert!(app.spaces.queued.lock().is_empty(), "a file whose change was not saved is not read again");
	}

	#[tokio::test]
	async fn a_retried_study_file_is_not_approved_for_facts_by_the_retry() {
		let app = test_app(&scratch_dir("retry-approval"));
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "copied", "name": "week1.pdf", "path": "f1/week1.pdf", "kind": "study", "contentFp": "x", "status": "failed", "error": "Operation timed out", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file], &[]).unwrap();
		retry_file(&app, &id, "f1").unwrap();
		// The queue's task has not run yet: this test's thread has not awaited anything.
		let saved = file_in(&app.stores.spaces.get_space(&id).unwrap(), "f1").unwrap().clone();
		assert_eq!((saved["status"].as_str(), saved.get("error"), saved.get("approvedForFacts")), (Some("pending"), None, None), "{saved:?}");
		assert!(app.spaces.queued.lock().contains(&format!("{id}:f1")), "the file is read again");
	}

	#[test]
	fn a_file_with_a_very_long_name_is_added_with_its_extension() {
		let app = test_app(&scratch_dir("long-name"));
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let long = "a".repeat(230);
		let pdf = add_copied_file(&app, &id, &format!("{long}.pdf"), b"%PDF-1.4\n\xe2\xe3\xcf\xd3").unwrap();
		assert_eq!(pdf["name"].as_str(), Some(format!("{}.pdf", "a".repeat(196)).as_str()));

		// The teacher's own long file keeps its ending too, and its next write finds it again.
		let write = |text: &[u8]| write_agent_file(&app, &id, &format!("{long}.md"), text, FileKind::Study).unwrap();
		let (first, _) = write(b"Veins.");
		let (again, replaced) = write(b"Veins and stomata.");
		assert_eq!(first["name"].as_str(), Some(format!("{}.md", "a".repeat(197)).as_str()));
		assert!(replaced && again["id"] == first["id"], "{again:?}");
	}

	/// Windows takes none of these signs in a name, and `C:` leads out of the folder there.
	#[test]
	fn a_name_the_disk_cannot_take_is_refused_before_anything_is_written() {
		let app = test_app(&scratch_dir("windows-signs"));
		for (at, name) in ["HW 3: plan.md", "C: pointers.md", "What is a limit?.md"].into_iter().enumerate() {
			let id = app.stores.spaces.create_space(&json!({ "name": format!("Space {at}") })).unwrap()["id"].str_or_empty().to_owned();
			let written = write_agent_file(&app, &id, name, b"Sets.", FileKind::Study);
			assert_eq!(written.as_ref().is_err_and(|why| why.contains("Pick another name.")), cfg!(windows), "{name}: {written:?}");
			assert_eq!(app.stores.spaces.get_space(&id).unwrap()["files"].items().len(), usize::from(cfg!(unix)), "{name}");
		}
	}

	#[test]
	fn adding_a_duplicate_file_name_is_rejected() {
		let root = scratch_dir("duplicate-name");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		add_copied_file(&app, &id, "Lecture 1.pdf", b"%PDF-1.4\nfirst").unwrap();

		let exact = add_copied_file(&app, &id, "Lecture 1.pdf", b"%PDF-1.4\nsecond").expect_err("exact duplicate must fail");
		assert_eq!(exact.code, "duplicate_name");
		let case_diff = add_copied_file(&app, &id, "lecture 1.pdf", b"%PDF-1.4\nthird").expect_err("case-insensitive duplicate must fail");
		assert_eq!(case_diff.code, "duplicate_name");

		let teacher = write_agent_file(&app, &id, "LECTURE 1.pdf", b"%PDF-1.4\nfourth", FileKind::Study).expect_err("the teacher never writes over the learner's file");
		assert!(teacher.contains("can't replace"), "{teacher}");

		let saved = app.stores.spaces.get_space(&id).unwrap();
		assert_eq!(saved["files"].items().len(), 1);
	}

	#[test]
	fn a_name_that_differs_only_in_the_case_of_an_accented_letter_is_the_same_file() {
		let root = scratch_dir("accented-case");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Deutsch" })).unwrap()["id"].str_or_empty().to_owned();
		add_copied_file(&app, &id, "\u{dc}bung 3.pdf", b"%PDF-1.4\nfirst").unwrap();
		let again = add_copied_file(&app, &id, "\u{fc}bung 3.pdf", b"%PDF-1.4\nsecond").expect_err("the space has this file");
		assert_eq!(again.code, "duplicate_name");

		let write = |name: &str, text: &[u8]| write_agent_file(&app, &id, name, text, FileKind::Study).unwrap();
		let (first, _) = write("\u{c9}cole.md", b"The school.");
		let (newer, replaced) = write("\u{e9}cole.md", b"The school, again.");
		assert!(replaced && newer["id"] == first["id"], "{newer:?}");
		assert_eq!(app.stores.spaces.get_space(&id).unwrap()["files"].items().len(), 2);
	}
}
