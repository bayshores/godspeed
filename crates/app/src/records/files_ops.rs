//! Service reads, writes, inline previews, and PDF page renders for space files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_services::app::reading_pages::ReadingError;
use gs_services::outcome::Stop;
use gs_services::spaces::proposals::build_file_facts;
use gs_services::spaces::space_card::{space_file_folder, space_file_path};
use gs_services::spaces::{
	SpaceFailure, add_copied_file, create_tree_folder, link_folder, move_tree_entry, space_tree, trash_tree_entry, tree_file_preview, tree_pdf_page,
};
use gs_services::vault::vault_status;

use super::files::{FilePreviewData, SpaceTreeData, parse_file_preview, parse_space_tree};

/// Reads the live folder tree for `space_id` via `gs_services::spaces::space_tree`.
pub(crate) fn read_space_tree(app: &Arc<gs_services::App>, space_id: &str) -> Result<SpaceTreeData, String> {
	let json = space_tree(app, space_id).map_err(|err| err.error)?;
	Ok(parse_space_tree(&json))
}

/// Reads inline preview metadata and text via `gs_services::spaces::tree_file_preview`.
pub(crate) async fn read_file_preview(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<FilePreviewData, String> {
	let json = tree_file_preview(app, space_id, None, Some(file_id)).await.map_err(|err| err.error)?;
	Ok(parse_file_preview(&json))
}

/// Renders one PDF page as PNG bytes via `gs_services::spaces::tree_pdf_page`.
pub(crate) async fn fetch_tree_pdf_page(app: &Arc<gs_services::App>, space_id: &str, file_id: &str, page: usize) -> Result<Arc<[u8]>, String> {
	tree_pdf_page(app, space_id, None, Some(file_id), page as i64)
		.await
		.map(|bytes| Arc::<[u8]>::from(bytes.as_slice()))
		.map_err(reading_error_text)
}

/// Copies files from disk paths into `space_id`, returning the first failure if any.
pub(crate) fn copy_paths_into_space(app: &Arc<gs_services::App>, space_id: &str, paths: &[PathBuf]) -> Result<usize, String> {
	let mut added = 0usize;
	for path in paths {
		let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("Couldn't read file name for {}", path.display()))?;
		let bytes = std::fs::read(path).map_err(|err| format!("Couldn't read {name}: {err}"))?;
		add_copied_file(app, space_id, name, &bytes).map_err(failure_text)?;
		added += 1;
	}
	Ok(added)
}

pub(crate) fn link_folder_now(app: &Arc<gs_services::App>, space_id: &str, folder: &str) -> Result<(), String> {
	link_folder(app, space_id, folder).map(|_| ()).map_err(failure_text)
}

pub(crate) fn build_facts_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	build_file_facts(app, space_id, file_id).map_err(stop_text)
}

pub(crate) fn create_folder_now(app: &Arc<gs_services::App>, space_id: &str, parent_rel: &str, name: &str) -> Result<(), String> {
	create_tree_folder(app, space_id, parent_rel, name).map(|_| ()).map_err(failure_text)
}

pub(crate) fn move_entry_now(app: &Arc<gs_services::App>, space_id: &str, from_rel: &str, to_rel: &str) -> Result<(), String> {
	move_tree_entry(app, space_id, from_rel, to_rel).map(|_| ()).map_err(failure_text)
}

pub(crate) fn trash_entry_now(app: &Arc<gs_services::App>, space_id: &str, rel_path: &str) -> Result<(), String> {
	trash_tree_entry(app, space_id, rel_path).map_err(failure_text)
}

/// Where a space file is on this computer: its full path, and the folder it belongs in (the
/// space's own files, or its linked folder). None when the space, the file or that folder is gone.
pub(crate) fn space_file_place(app: &gs_services::App, space_id: &str, file_id: &str) -> Option<(String, PathBuf)> {
	let record = app.stores.spaces.get_space(space_id)?;
	let file = record["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id))?;
	Some((space_file_path(app, &record, file)?, space_file_folder(app, &record, file)?))
}

/// Opens `path` with the OS default handler, or reveals it in Finder/File Explorer when `reveal`.
pub(crate) fn reveal_or_open_path(path: &str, reveal: bool) -> Result<(), String> {
	if !Path::new(path).exists() {
		return Err("Can't find this file on your computer.".to_owned());
	}
	if reveal { crate::os::open::show_in_folder(path) } else { crate::os::open::open_path(path) }
}

/// Where the notes folder is and whether Obsidian knows it, to open a note in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NotesFolder {
	pub(crate) obsidian: bool,
	pub(crate) root: Option<String>,
}

/// Reads the notes folder. One that cannot be read counts as none, and is logged as `who`'s.
pub(crate) fn notes_folder(app: &gs_services::App, who: &str) -> NotesFolder {
	match vault_status(app) {
		Ok(status) => NotesFolder { obsidian: status.obsidian, root: status.folder.map(|folder| folder.path).filter(|path| !path.trim().is_empty()) },
		Err(err) => {
			eprintln!("[{who}] couldn't read the notes folder: {err}");
			NotesFolder::default()
		}
	}
}

/// Resolves a vault note path against `vault_root`, returning `None` when a relative path has no
/// vault root to join onto.
pub(crate) fn resolve_vault_note_path(rel: &str, vault_root: Option<&str>) -> Option<SharedString> {
	if Path::new(rel).is_absolute() {
		Some(SharedString::from(rel.to_owned()))
	} else {
		vault_root.map(|root| SharedString::from(Path::new(root).join(rel).to_string_lossy().into_owned()))
	}
}

/// Opens a vault note or folder in Obsidian when `obsidian` is true, else reveals it in the system
/// file browser.
pub(crate) fn open_vault_path(path: &str, obsidian: bool) -> Result<(), String> {
	if obsidian { crate::os::open::open_in_obsidian(path) } else { reveal_or_open_path(path, true) }
}

fn failure_text(failure: SpaceFailure) -> String {
	failure.error
}

pub(crate) fn stop_text(err: Stop) -> String {
	match err {
		Stop::Refuse(msg) | Stop::Throw(msg) => msg,
	}
}

fn reading_error_text(err: ReadingError) -> String {
	match err {
		ReadingError::Refused(msg) => msg.to_owned(),
		ReadingError::Failed(msg) => msg,
	}
}

#[cfg(test)]
mod tests {
	use gs_base::clock;
	use gs_base::config::Paths;
	use gs_base::fsx::write_text_atomic;
	use gs_json::json;

	use super::*;
	use crate::records::files::TreeNode;

	fn scratch_dir(label: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-files-ops-{label}-{}-{}", std::process::id(), clock::now_ms()));
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	#[test]
	fn service_round_trips_linked_folder_tree_preview_and_refusals() {
		let root = scratch_dir("roundtrip");
		let course = root.join("course");
		std::fs::create_dir_all(&course).unwrap();
		write_text_atomic(&course.join("notes.md"), "# Bayes\n\nConditioning flips the order.\n").unwrap();
		write_text_atomic(&course.join("readme.txt"), "Plain text note.\n").unwrap();

		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let created = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
		let space_id = created["id"].str_or_empty().to_owned();

		link_folder_now(&app, &space_id, &course.to_string_lossy()).unwrap();

		create_folder_now(&app, &space_id, "", "Lectures").unwrap();
		move_entry_now(&app, &space_id, "notes.md", "Lectures/notes.md").unwrap();

		let tree = read_space_tree(&app, &space_id).unwrap();
		let has_lectures = tree.tree.iter().any(|node| matches!(node, TreeNode::Dir(d) if d.name.as_ref() == "Lectures"));
		assert!(has_lectures, "expected Lectures folder in live tree");

		let err = build_facts_now(&app, &space_id, "missing_file").unwrap_err();
		assert!(!err.contains("Refuse(") && !err.contains("Throw("), "raw Debug Stop leaked: {err}");
		assert!(!err.is_empty(), "expected non-empty refusal message");

		let _ = std::fs::remove_dir_all(&root);
	}
}
