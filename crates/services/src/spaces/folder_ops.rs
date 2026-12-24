//! Safe in-app file and folder operations inside a space's linked folder: create folder,
//! rename/move (preserving SpaceFile IDs and facts atomically), move to OS Trash/Recycle Bin, and
//! upload dropped files directly into a chosen subfolder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::fsx;
use gs_core::contracts::space::extension_of;
use gs_files::text::is_readable_space_file;
use gs_files::walk::is_ignored_name;
use gs_json::{Json, json};

use super::files::{FILE_NOT_REMOVED, drop_file, import_running, mutate_files};
use super::folder_watch::suppress_watch_echo;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;

/// Validates a relative POSIX path (no empty segments, no `.`/`..`, no hidden segments). A `\`
/// splits folders on Windows only: on a Mac or Linux a file in the folder may have one in its name.
fn validate_rel_path(rel: &str, allow_empty: bool) -> SpaceOutcome<Vec<&str>> {
	let trimmed = rel.trim_matches('/');
	if trimmed.is_empty() {
		return if allow_empty { Ok(Vec::new()) } else { fail("bad_path", "A file or folder path is required") };
	}
	if (cfg!(windows) && rel.contains('\\')) || rel.contains('\0') {
		return fail("bad_path", "Path contains invalid characters");
	}
	let mut parts = Vec::new();
	for seg in trimmed.split('/') {
		if seg.is_empty() || seg == "." || seg == ".." || seg.starts_with('.') {
			return fail("bad_path", "Invalid file or folder path");
		}
		parts.push(seg);
	}
	Ok(parts)
}

/// Validates a single folder or file name segment. On Windows a name such as `C: Notes.pdf` would
/// lead out of the folder, and Windows takes none of these signs in a name.
pub fn validate_entry_name(name: &str) -> SpaceOutcome<&str> {
	let trimmed = name.trim();
	if trimmed.is_empty() || trimmed.contains(char::is_control) {
		return fail("bad_name", "Give a valid file or folder name");
	}
	if trimmed.starts_with('.') {
		return fail("bad_name", "A name can't start with a dot. Pick another name.");
	}
	let refused = if cfg!(windows) { "/\\:*?\"<>|" } else { "/\\" };
	match trimmed.chars().find(|sign| refused.contains(*sign)) {
		Some(sign) => fail("bad_name", format!("A name can't have {sign} in it. Pick another name.")),
		None => Ok(trimmed),
	}
}

fn canonical_root(root: &Path) -> SpaceOutcome<PathBuf> {
	fsx::real_path(root).ok_or_else(|| SpaceFailure { code: "folder_not_found".to_owned(), error: "Can't find this space's linked folder".to_owned() })
}

/// Resolves an existing entry strictly inside `root` (never `root` itself, never outside via symlink).
pub(super) fn resolve_existing_inside(root: &Path, rel: &str) -> SpaceOutcome<PathBuf> {
	let parts = validate_rel_path(rel, false)?;
	let canon_root = canonical_root(root)?;
	let mut target = canon_root.clone();
	for part in parts {
		target.push(part);
	}
	let canon = fsx::real_path(&target).ok_or_else(|| SpaceFailure { code: "not_found".to_owned(), error: "No such file or folder".to_owned() })?;
	if !canon.starts_with(&canon_root) || canon == canon_root {
		return fail("outside_folder", "That path is outside this space's linked folder");
	}
	Ok(canon)
}

/// Resolves an existing directory inside `root` (empty `rel` resolves to `root` itself).
fn resolve_dir_inside(root: &Path, rel: &str) -> SpaceOutcome<PathBuf> {
	let parts = validate_rel_path(rel, true)?;
	let canon_root = canonical_root(root)?;
	let mut target = canon_root.clone();
	for part in parts {
		target.push(part);
	}
	let canon = fsx::real_path(&target).ok_or_else(|| SpaceFailure { code: "not_found".to_owned(), error: "No such folder".to_owned() })?;
	if !canon.starts_with(&canon_root) || !canon.is_dir() {
		return fail("not_a_folder", "Target is not a folder inside this space");
	}
	Ok(canon)
}

fn linked_root_of(app: &App, space_id: &str) -> SpaceOutcome<(Json, PathBuf)> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	if record["closed"].truthy() {
		return fail("closed", "This space is closed. Reopen it first.");
	}
	let Some(root) = record["linkedFolder"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from) else {
		return fail("no_folder", "Link a folder first to manage folders here");
	};
	Ok((record, root))
}

/// Why a file of the space can't take the name `to_name`: the folder scan leaves a file with such a
/// name out, so it would leave the space and lose its facts. None when it can.
fn unreadable_name_problem(app: &App, abs_from: &Path, from: &str, to_name: &str) -> Option<String> {
	let readable = is_readable_space_file(to_name, || app.spaces.text_checks.file_looks_like_text(abs_from)) != Some(false);
	if readable && !is_ignored_name(to_name) {
		return None;
	}
	let ext = extension_of(from);
	Some(if ext.is_empty() || ext == extension_of(to_name) {
		"godspeed can't read a file with this name. Pick another name.".to_owned()
	} else {
		format!("Keep the {ext} at the end of the name, or godspeed can't read the file.")
	})
}

/// Renames or moves a file or folder inside the linked folder, updating tracked SpaceFile entries
/// atomically so facts, deadlines and problem lists stay intact.
pub fn move_tree_entry(app: &Arc<App>, space_id: &str, from_rel: &str, to_rel: &str) -> SpaceOutcome<Json> {
	let (record, root) = linked_root_of(app, space_id)?;
	let from_parts = validate_rel_path(from_rel, false)?;
	let to_parts = validate_rel_path(to_rel, false)?;
	let norm_from = from_parts.join("/");
	let norm_to = to_parts.join("/");
	if norm_from == norm_to {
		return Ok(json!({ "relPath": norm_to }));
	}
	let prefix = format!("{norm_from}/");
	if norm_to.starts_with(&prefix) {
		return fail("invalid_move", "You can't move a folder inside itself");
	}

	let abs_from = resolve_existing_inside(&root, &norm_from)?;
	let to_parent_rel = if to_parts.len() > 1 { to_parts[..to_parts.len() - 1].join("/") } else { String::new() };
	let to_name = validate_entry_name(to_parts[to_parts.len() - 1])?;
	let abs_to_parent = resolve_dir_inside(&root, &to_parent_rel)?;
	let abs_to = abs_to_parent.join(to_name);
	// Where the disk ignores case, a name changed only in its case finds the entry itself.
	if abs_to.exists() && fsx::real_path(&abs_to).as_ref() != Some(&abs_from) {
		return fail("already_exists", format!("\"{to_name}\" already exists at that destination"));
	}

	for file in record["files"].items() {
		if file["origin"].str_or_empty() == "linked" {
			let p = file["path"].str_or_empty();
			if (p == norm_from || p.starts_with(&prefix)) && import_running(app, space_id, file) {
				return fail("extraction_running", "A file here is still being turned into facts. Try again in a moment.");
			}
			if p == norm_from
				&& let Some(problem) = unreadable_name_problem(app, &abs_from, &norm_from, to_name)
			{
				return fail("unreadable_name", problem);
			}
		}
	}

	suppress_watch_echo(app, space_id);
	std::fs::rename(&abs_from, &abs_to).map_err(|err| {
		eprintln!("[spaces] {}", fsx::node_error_message(&err, "rename", &abs_from));
		SpaceFailure::thrown(format!("Couldn't rename {}. {}", from_parts[from_parts.len() - 1], fsx::plain_reason(&err)))
	})?;

	// Update any tracked SpaceFile paths immediately so facts stay bound. The saved signature stays
	// that of the contents last read, so the next scan still sees an edit made before the rename.
	let new_prefix = format!("{norm_to}/");
	let mut moved_paths: Vec<(String, String)> = Vec::new();
	mutate_files(
		app,
		space_id,
		|files| files.into_iter().map(|f| retarget_moved_file(f, &norm_from, &norm_to, &prefix, &new_prefix, &mut moved_paths)).collect(),
		&[],
	);

	// Keep seen_files in sync so the next scan does not treat the moved paths as brand new.
	if let Some(seen) = app.spaces.seen_files.lock().get_mut(space_id) {
		for (old_p, new_p) in moved_paths {
			if let Some(entry) = seen.remove(&old_p) {
				seen.insert(new_p, entry);
			}
		}
	}

	app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	Ok(json!({ "relPath": norm_to, "name": to_name }))
}

fn retarget_moved_file(
	mut file: Json,
	from: &str,
	to: &str,
	from_prefix: &str,
	to_prefix: &str,
	moved: &mut Vec<(String, String)>,
) -> Json {
	if file["origin"].str_or_empty() != "linked" {
		return file;
	}
	let old_p = file["path"].str_or_empty().to_owned();
	let next_p = if old_p == from {
		Some(to.to_owned())
	} else {
		old_p.strip_prefix(from_prefix).map(|rest| format!("{to_prefix}{rest}"))
	};
	let Some(new_p) = next_p else { return file };
	moved.push((old_p, new_p.clone()));
	let new_name = new_p.rsplit('/').next().unwrap_or(&new_p).to_owned();
	if let Some(obj) = file.as_obj_mut() {
		obj.insert("path", new_p);
		obj.insert("name", new_name);
	}
	file
}

#[cfg(not(test))]
use trash::delete as to_trash;

/// Tests fill no real Trash: the file goes to `trashed-<name>` beside the folder it was in.
#[cfg(test)]
fn to_trash(abs: &Path) -> std::io::Result<()> {
	let folder = abs.parent().expect("a file in a folder");
	fsx::rename_over(abs, &folder.with_file_name(format!("trashed-{}", abs.file_name().expect("a file with a name").to_string_lossy())))
}

/// Moves what is at `abs`, which the learner knows as `name`, to the OS Trash / Recycle Bin.
pub(super) fn move_to_trash(abs: &Path, name: &str) -> SpaceOutcome<()> {
	to_trash(abs).map_err(|err| {
		eprintln!("[spaces] could not move {} to the Trash: {err}", abs.display());
		SpaceFailure::thrown(format!("Couldn't move {name} to the Trash."))
	})
}

/// Moves a file or folder inside the linked folder to the OS Trash / Recycle Bin and drops any
/// tracked SpaceFiles inside it.
pub(super) fn trash_tree_entry(app: &Arc<App>, space_id: &str, rel_path: &str) -> SpaceOutcome<()> {
	let (record, root) = linked_root_of(app, space_id)?;
	let parts = validate_rel_path(rel_path, false)?;
	let norm = parts.join("/");
	let abs = resolve_existing_inside(&root, &norm)?;
	let prefix = format!("{norm}/");

	let affected: Vec<Json> = record["files"]
		.items()
		.iter()
		.filter(|f| {
			f["origin"].str_or_empty() == "linked" && {
				let p = f["path"].str_or_empty();
				p == norm || p.starts_with(&prefix)
			}
		})
		.cloned()
		.collect();

	for file in &affected {
		if import_running(app, space_id, file) {
			return fail("extraction_running", "A file here is still being turned into facts. Try again in a moment.");
		}
	}

	suppress_watch_echo(app, space_id);
	move_to_trash(&abs, parts[parts.len() - 1])?;

	// Drop .tex sources before their PDFs so a .tex is never queued on its own.
	let (sources, rest): (Vec<&Json>, Vec<&Json>) = affected.iter().partition(|f| f["pdfId"].truthy());
	let mut saved = true;
	for file in sources.into_iter().chain(rest) {
		saved &= drop_file(app, &record, file, true);
	}
	if let Some(seen) = app.spaces.seen_files.lock().get_mut(space_id) {
		seen.retain(|k, _| k != &norm && !k.starts_with(&prefix));
	}
	app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	if saved { Ok(()) } else { fail("save_failed", FILE_NOT_REMOVED) }
}

#[cfg(test)]
mod tests {
	use super::*;
	#[cfg(unix)]
	use crate::app::test_support::set_writable;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::files::patch_file;
	use crate::spaces::folder::stat_sig;
	use crate::spaces::link_folder;

	#[test]
	fn a_name_that_leads_out_of_its_folder_is_refused() {
		for name in ["Old/week1.pdf", "Week 1\\2.pdf", ".notes.md", "..", "", " ", "a\nb.md"] {
			assert!(validate_entry_name(name).is_err(), "{name:?}");
		}
		for name in ["C: Pointers.pdf", "C:Pointers.pdf", "Why?.md"] {
			assert_eq!(validate_entry_name(name).is_err(), cfg!(windows), "{name:?}");
		}
		assert_eq!(validate_entry_name(" Week 1. Limits.pdf ").ok(), Some("Week 1. Limits.pdf"));
	}

	#[cfg(unix)]
	#[test]
	fn a_file_with_a_backslash_in_its_name_can_be_renamed_and_one_never_gets_such_a_name() {
		let dir = scratch_dir("tree-backslash");
		let (app, folder, id, file_id) = linked_space(&dir, "Week 1\\Lecture 2.md", b"# Sets\nHello");
		let refused = move_tree_entry(&app, &id, "Week 1\\Lecture 2.md", "Week 2\\Lecture 2.md").unwrap_err();
		assert_eq!(refused.code, "bad_name");
		move_tree_entry(&app, &id, "Week 1\\Lecture 2.md", "Lecture 2.md").unwrap();
		assert!(folder.join("Lecture 2.md").is_file());
		assert_eq!(app.stores.spaces.get_space(&id).unwrap()["files"][0]["id"].str_or_empty(), file_id);
	}

	#[test]
	fn rename_and_move_preserve_space_file_id() {
		let dir = scratch_dir("tree-ops");
		let folder = dir.join("linked");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_atomic(&folder.join("notes.md"), b"# Chapter 1\nHello", None).unwrap();

		let app = test_app(&dir);
		let id = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		link_folder(&app, &id, folder.to_str().unwrap()).unwrap();

		let before = app.stores.spaces.get_space(&id).unwrap();
		let file_id = before["files"][0]["id"].str_or_empty().to_owned();
		assert!(!file_id.is_empty());

		std::fs::create_dir(folder.join("Week 1")).unwrap();

		move_tree_entry(&app, &id, "notes.md", "Week 1/lec1.md").unwrap();
		assert!(folder.join("Week 1/lec1.md").is_file());
		assert!(!folder.join("notes.md").exists());

		let after = app.stores.spaces.get_space(&id).unwrap();
		assert_eq!(after["files"][0]["id"].str_or_empty(), file_id);
		assert_eq!(after["files"][0]["path"].str_or_empty(), "Week 1/lec1.md");
		assert_eq!(after["files"][0]["name"].str_or_empty(), "lec1.md");

		// Moving a folder updates nested tracked files too.
		move_tree_entry(&app, &id, "Week 1", "Module 1").unwrap();
		let after_dir = app.stores.spaces.get_space(&id).unwrap();
		assert_eq!(after_dir["files"][0]["id"].str_or_empty(), file_id);
		assert_eq!(after_dir["files"][0]["path"].str_or_empty(), "Module 1/lec1.md");
	}

	/// A space linked to a folder that holds `name`, and the id of that file.
	fn linked_space(root: &Path, name: &str, bytes: &[u8]) -> (Arc<App>, PathBuf, String, String) {
		let folder = root.join("linked");
		fsx::write_atomic(&folder.join(name), bytes, None).unwrap();
		let app = test_app(root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		link_folder(&app, &id, folder.to_str().unwrap()).unwrap();
		let file_id = app.stores.spaces.get_space(&id).unwrap()["files"][0]["id"].str_or_empty().to_owned();
		assert!(!file_id.is_empty());
		(app, folder, id, file_id)
	}

	#[test]
	fn a_file_edited_and_then_renamed_still_differs_from_the_contents_last_read() {
		let dir = scratch_dir("tree-edited");
		let (app, folder, id, file_id) = linked_space(&dir, "notes.md", b"# Bayes");
		let last_read = stat_sig(&folder.join("notes.md")).unwrap();
		patch_file(&app, &id, &file_id, &[("statSig", Some(last_read.as_str().into()))]).unwrap();
		fsx::write_atomic(&folder.join("notes.md"), b"# Bayes\n\nPriors and evidence.", None).unwrap();

		move_tree_entry(&app, &id, "notes.md", "week1.md").unwrap();
		let file = app.stores.spaces.get_space(&id).unwrap()["files"][0].clone();
		assert_eq!((file["path"].as_str(), file["statSig"].as_str()), (Some("week1.md"), Some(last_read.as_str())));
		assert_ne!(stat_sig(&folder.join("week1.md")).unwrap(), last_read, "the next scan reads the edit");
	}

	fn names_in(folder: &Path) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
		names.sort();
		names
	}

	#[cfg(unix)]
	#[test]
	fn a_rename_the_disk_refuses_says_so_in_plain_words() {
		let dir = scratch_dir("tree-refused");
		let (app, folder, id, _) = linked_space(&dir, "notes.md", b"# Bayes");
		set_writable(&folder, false);
		let refused = move_tree_entry(&app, &id, "notes.md", "week 1.md");
		set_writable(&folder, true);
		assert_eq!(refused.unwrap_err().error, "Couldn't rename notes.md. godspeed has no permission to do this.");
		assert_eq!(names_in(&folder), ["notes.md"]);
	}

	#[test]
	fn a_file_never_takes_a_name_the_folder_scan_leaves_out() {
		let dir = scratch_dir("tree-ext");
		let (app, folder, id, file_id) = linked_space(&dir, "Lecture 1.pdf", b"%PDF-1.4\n\x00\x01");
		for name in ["Bayes", "Lecture 1.2"] {
			let refused = move_tree_entry(&app, &id, "Lecture 1.pdf", name).unwrap_err();
			assert_eq!((refused.code.as_str(), refused.error.as_str()), ("unreadable_name", "Keep the .pdf at the end of the name, or godspeed can't read the file."), "{name}");
		}
		let refused = move_tree_entry(&app, &id, "Lecture 1.pdf", "~$Lecture 1.pdf").unwrap_err();
		assert_eq!(refused.error, "godspeed can't read a file with this name. Pick another name.");
		assert_eq!(names_in(&folder), ["Lecture 1.pdf"]);

		move_tree_entry(&app, &id, "Lecture 1.pdf", "Bayes.pdf").unwrap();
		let file = app.stores.spaces.get_space(&id).unwrap()["files"][0].clone();
		assert_eq!((file["id"].as_str(), file["path"].as_str()), (Some(file_id.as_str()), Some("Bayes.pdf")));
	}

	#[test]
	fn a_text_file_can_lose_its_extension_since_it_still_reads_as_text() {
		let dir = scratch_dir("tree-text");
		let (app, folder, id, _) = linked_space(&dir, "notes.md", b"# Chapter 1\nHello");
		move_tree_entry(&app, &id, "notes.md", "notes").unwrap();
		assert_eq!(names_in(&folder), ["notes"]);
	}

	#[test]
	fn a_name_can_change_only_in_its_case_but_never_takes_another_files_name() {
		let dir = scratch_dir("tree-case");
		let (app, folder, id, file_id) = linked_space(&dir, "notes.md", b"# Chapter 1\nHello");
		move_tree_entry(&app, &id, "notes.md", "Notes.md").unwrap();
		assert_eq!(names_in(&folder), ["Notes.md"]);
		let file = app.stores.spaces.get_space(&id).unwrap()["files"][0].clone();
		assert_eq!((file["id"].as_str(), file["path"].as_str()), (Some(file_id.as_str()), Some("Notes.md")));

		fsx::write_atomic(&folder.join("week1.md"), b"# Week 1", None).unwrap();
		assert_eq!(move_tree_entry(&app, &id, "Notes.md", "week1.md").unwrap_err().code, "already_exists");
	}

	#[test]
	fn refuses_path_traversal_and_self_move() {
		let dir = scratch_dir("tree-sec");
		let folder = dir.join("linked");
		std::fs::create_dir_all(folder.join("A")).unwrap();

		let app = test_app(&dir);
		let id = app.stores.spaces.create_space(&json!({ "name": "Sec" })).unwrap()["id"].str_or_empty().to_owned();
		link_folder(&app, &id, folder.to_str().unwrap()).unwrap();

		assert!(move_tree_entry(&app, &id, "A", "../A").is_err());
		assert!(move_tree_entry(&app, &id, "A", ".hidden").is_err());
		assert!(move_tree_entry(&app, &id, "A", "A/B").is_err());
		assert!(trash_tree_entry(&app, &id, "").is_err());
		assert!(trash_tree_entry(&app, &id, "../linked").is_err());
	}

	#[cfg(unix)]
	#[test]
	fn a_linked_file_in_the_trash_whose_leaving_is_not_saved_is_an_error() {
		let dir = scratch_dir("tree-trash-unsaved");
		let folder = dir.join("linked");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_atomic(&folder.join("notes.md"), b"# Chapter 1", None).unwrap();
		let app = test_app(&dir);
		let id = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		link_folder(&app, &id, folder.to_str().unwrap()).unwrap();
		let space_dir = app.paths.spaces.join(&id);
		set_writable(&space_dir, false);
		let refused = trash_tree_entry(&app, &id, "notes.md");
		set_writable(&space_dir, true);
		assert_eq!(refused.unwrap_err().code, "save_failed");
		assert!(dir.join("trashed-notes.md").is_file(), "the file did not go to the Trash");
	}
}
