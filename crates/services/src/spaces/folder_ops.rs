//! Safe in-app file and folder operations inside a space's linked folder: create folder,
//! rename/move (preserving SpaceFile IDs and facts atomically), move to OS Trash/Recycle Bin, and
//! upload dropped files directly into a chosen subfolder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::fsx;
use gs_core::contracts::space::safe_name;
use gs_json::{Json, json};

use super::files::{drop_file, import_running, mutate_files};
use super::folder::{scan_linked_folder, stat_sig};
use super::folder_watch::suppress_watch_echo;
use super::state::SeenFile;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;

/// Validates a relative POSIX path (no empty segments, no `.`/`..`, no hidden segments, no `\`).
fn validate_rel_path(rel: &str, allow_empty: bool) -> SpaceOutcome<Vec<&str>> {
	let trimmed = rel.trim_matches('/');
	if trimmed.is_empty() {
		return if allow_empty { Ok(Vec::new()) } else { fail(400, "bad_path", "A file or folder path is required") };
	}
	if rel.contains('\\') || rel.contains('\0') {
		return fail(400, "bad_path", "Path contains invalid characters");
	}
	let mut parts = Vec::new();
	for seg in trimmed.split('/') {
		if seg.is_empty() || seg == "." || seg == ".." || seg.starts_with('.') {
			return fail(400, "bad_path", "Invalid file or folder path");
		}
		parts.push(seg);
	}
	Ok(parts)
}

/// Validates a single folder or file name segment.
fn validate_entry_name(name: &str) -> SpaceOutcome<&str> {
	let trimmed = name.trim();
	if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.starts_with('.') || trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
		return fail(400, "bad_name", "Give a valid file or folder name");
	}
	Ok(trimmed)
}

fn canonical_root(root: &Path) -> SpaceOutcome<PathBuf> {
	std::fs::canonicalize(root).map_err(|_| SpaceFailure { status: 404, code: "folder_not_found".to_owned(), error: "Can't find this space's linked folder".to_owned() })
}

/// Resolves an existing entry strictly inside `root` (never `root` itself, never outside via symlink).
pub(super) fn resolve_existing_inside(root: &Path, rel: &str) -> SpaceOutcome<PathBuf> {
	let parts = validate_rel_path(rel, false)?;
	let canon_root = canonical_root(root)?;
	let mut target = canon_root.clone();
	for part in parts {
		target.push(part);
	}
	let canon = std::fs::canonicalize(&target).map_err(|_| SpaceFailure { status: 404, code: "not_found".to_owned(), error: "No such file or folder".to_owned() })?;
	if !canon.starts_with(&canon_root) || canon == canon_root {
		return fail(403, "outside_folder", "That path is outside this space's linked folder");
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
	let canon = std::fs::canonicalize(&target).map_err(|_| SpaceFailure { status: 404, code: "not_found".to_owned(), error: "No such folder".to_owned() })?;
	if !canon.starts_with(&canon_root) || !canon.is_dir() {
		return fail(400, "not_a_folder", "Target is not a folder inside this space");
	}
	Ok(canon)
}

fn linked_root_of(app: &App, space_id: &str) -> SpaceOutcome<(Json, PathBuf)> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	if record["closed"].truthy() {
		return fail(409, "closed", "This space is closed. Reopen it first.");
	}
	let Some(root) = record["linkedFolder"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from) else {
		return fail(400, "no_folder", "Link a folder first to manage folders here");
	};
	Ok((record, root))
}

/// Creates a new folder inside `parent_rel` (empty string for linked folder root).
pub fn create_tree_folder(app: &Arc<App>, space_id: &str, parent_rel: &str, name: &str) -> SpaceOutcome<Json> {
	let (_, root) = linked_root_of(app, space_id)?;
	let clean_name = validate_entry_name(name)?;
	let parent_dir = resolve_dir_inside(&root, parent_rel)?;
	let dest = parent_dir.join(clean_name);
	if dest.exists() {
		return fail(409, "already_exists", format!("A file or folder named \"{clean_name}\" already exists here"));
	}
	suppress_watch_echo(app, space_id);
	std::fs::create_dir(&dest).map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "mkdir", &dest)))?;
	let clean_parent = parent_rel.trim_matches('/');
	let rel_path = if clean_parent.is_empty() { clean_name.to_owned() } else { format!("{clean_parent}/{clean_name}") };
	app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	Ok(json!({ "relPath": rel_path, "name": clean_name }))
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
		return fail(400, "invalid_move", "You can't move a folder inside itself");
	}

	let abs_from = resolve_existing_inside(&root, &norm_from)?;
	let to_parent_rel = if to_parts.len() > 1 { to_parts[..to_parts.len() - 1].join("/") } else { String::new() };
	let to_name = validate_entry_name(to_parts[to_parts.len() - 1])?;
	let abs_to_parent = resolve_dir_inside(&root, &to_parent_rel)?;
	let abs_to = abs_to_parent.join(to_name);
	if abs_to.exists() {
		return fail(409, "already_exists", format!("\"{to_name}\" already exists at that destination"));
	}

	for file in record["files"].items() {
		if file["origin"].str_or_empty() == "linked" {
			let p = file["path"].str_or_empty();
			if (p == norm_from || p.starts_with(&prefix)) && import_running(app, space_id, file) {
				return fail(409, "extraction_running", "A file here is still being turned into facts. Try again in a moment.");
			}
		}
	}

	suppress_watch_echo(app, space_id);
	std::fs::rename(&abs_from, &abs_to).map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "rename", &abs_from)))?;

	// Update any tracked SpaceFile paths & stat signatures immediately so facts stay bound.
	let new_prefix = format!("{norm_to}/");
	let mut moved_paths: Vec<(String, String)> = Vec::new();
	mutate_files(
		app,
		space_id,
		|files| files.into_iter().map(|f| retarget_moved_file(f, &root, &norm_from, &norm_to, &prefix, &new_prefix, &mut moved_paths)).collect(),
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
	root: &Path,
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
		obj.insert("path", new_p.clone());
		obj.insert("name", new_name);
		if let Ok(sig) = stat_sig(&root.join(&new_p)) {
			obj.insert("statSig", sig);
		}
	}
	file
}

/// Moves a file or folder inside the linked folder to the OS Trash / Recycle Bin and drops any
/// tracked SpaceFiles inside it.
pub fn trash_tree_entry(app: &Arc<App>, space_id: &str, rel_path: &str) -> SpaceOutcome<()> {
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
			return fail(409, "extraction_running", "A file here is still being turned into facts. Try again in a moment.");
		}
	}

	suppress_watch_echo(app, space_id);
	trash::delete(&abs).map_err(|err| SpaceFailure::thrown(format!("Could not move to Trash: {err}")))?;

	// Drop .tex sources before their PDFs so a .tex is never queued on its own.
	let (sources, rest): (Vec<&Json>, Vec<&Json>) = affected.iter().partition(|f| f["pdfId"].truthy());
	for file in sources.into_iter().chain(rest) {
		drop_file(app, &record, file, true);
	}
	if let Some(seen) = app.spaces.seen_files.lock().get_mut(space_id) {
		seen.retain(|k, _| k != &norm && !k.starts_with(&prefix));
	}
	app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	Ok(())
}

/// Picks a non-colliding file path in `dir` ("notes.pdf", then "notes (2).pdf", ...).
fn unique_dest(dir: &Path, name: &str) -> (PathBuf, String) {
	let clean = safe_name(name);
	let candidate = dir.join(&clean);
	if !candidate.exists() {
		return (candidate, clean);
	}
	let path = Path::new(&clean);
	let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&clean);
	let ext = path.extension().and_then(|e| e.to_str());
	for n in 2..1000 {
		let next = match ext {
			Some(e) => format!("{stem} ({n}).{e}"),
			None => format!("{stem} ({n})"),
		};
		let p = dir.join(&next);
		if !p.exists() {
			return (p, next);
		}
	}
	(candidate, clean)
}

/// Writes an uploaded file directly into a subfolder of the space's linked folder and triggers a
/// scan so it shows up in both the tree and space files immediately.
pub fn upload_to_tree_folder(app: &Arc<App>, space_id: &str, parent_rel: &str, name: &str, bytes: &[u8]) -> SpaceOutcome<Json> {
	let (_, root) = linked_root_of(app, space_id)?;
	let target_dir = resolve_dir_inside(&root, parent_rel)?;
	let (dest, final_name) = unique_dest(&target_dir, name);
	suppress_watch_echo(app, space_id);
	fsx::write_atomic(&dest, bytes, None).map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "open", &dest)))?;
	let clean_parent = parent_rel.trim_matches('/');
	let rel_path = if clean_parent.is_empty() { final_name.clone() } else { format!("{clean_parent}/{final_name}") };
	// Pre-seed only this freshly written file as settled so it registers right away without
	// rushing other files in the folder that may still be downloading.
	if let Ok(sig) = stat_sig(&dest) {
		app.spaces
			.seen_files
			.lock()
			.entry(space_id.to_owned())
			.or_default()
			.insert(rel_path.clone(), SeenFile { sig: Some(sig), since: 0 });
	}
	scan_linked_folder(app, space_id, false);
	app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	Ok(json!({ "relPath": rel_path, "name": final_name }))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::link_folder;

	#[test]
	fn create_folder_rename_and_move_preserve_space_file_id() {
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

		create_tree_folder(&app, &id, "", "Week 1").unwrap();
		assert!(folder.join("Week 1").is_dir());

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

	#[test]
	fn refuses_path_traversal_and_self_move() {
		let dir = scratch_dir("tree-sec");
		let folder = dir.join("linked");
		std::fs::create_dir_all(folder.join("A")).unwrap();

		let app = test_app(&dir);
		let id = app.stores.spaces.create_space(&json!({ "name": "Sec" })).unwrap()["id"].str_or_empty().to_owned();
		link_folder(&app, &id, folder.to_str().unwrap()).unwrap();

		assert!(create_tree_folder(&app, &id, "..", "bad").is_err());
		assert!(create_tree_folder(&app, &id, "", ".hidden").is_err());
		assert!(move_tree_entry(&app, &id, "A", "A/B").is_err());
		assert!(trash_tree_entry(&app, &id, "").is_err());
		assert!(trash_tree_entry(&app, &id, "../linked").is_err());
	}
}
