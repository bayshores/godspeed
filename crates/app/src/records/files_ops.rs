//! Service reads, writes, inline previews, and PDF page renders for space files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::fsx::plain_reason;
use gs_services::app::reading_pages::ReadingError;
use gs_services::outcome::Stop;
use gs_services::spaces::proposals::build_file_facts;
use gs_services::spaces::space_card::{space_file_folder, space_file_path};
use gs_services::spaces::{
	SpaceFailure, add_copied_file, link_first_folder, link_folder, move_tree_entry, trash_file, trashed_together, tree_file_preview, tree_pdf_page, validate_entry_name,
};
use gs_services::vault::vault_status;

use super::JsonExt as _;
use super::files::{FilePreviewData, parse_file_preview};

/// Reads inline preview metadata and text via `gs_services::spaces::tree_file_preview`, and when the
/// file on disk was last changed. None when that is still `shown_at`.
pub(crate) async fn read_file_preview(app: &Arc<gs_services::App>, space_id: &str, file_id: &str, shown_at: Option<&str>) -> Result<Option<(FilePreviewData, SharedString)>, String> {
	let json = tree_file_preview(app, space_id, None, Some(file_id), shown_at).await.map_err(|err| err.error)?;
	Ok(json.map(|json| (parse_file_preview(&json), json["modifiedAt"].shared())))
}

/// Renders one PDF page as PNG bytes via `gs_services::spaces::tree_pdf_page`.
pub(crate) async fn fetch_tree_pdf_page(app: &Arc<gs_services::App>, space_id: &str, file_id: &str, page: usize) -> Result<Arc<[u8]>, String> {
	tree_pdf_page(app, space_id, None, Some(file_id), page as i64)
		.await
		.map(|bytes| Arc::<[u8]>::from(bytes.as_slice()))
		.map_err(reading_error_text)
}

/// Copies files from disk paths into `space_id`. A file that can't go in (a name the space already
/// has, a kind it can't read) never stops the rest: Err names each one, a line apiece.
pub(crate) fn copy_paths_into_space(app: &Arc<gs_services::App>, space_id: &str, paths: &[PathBuf]) -> Result<(), String> {
	let failed: Vec<String> = paths.iter().filter_map(|path| copy_path_into_space(app, space_id, path).err()).collect();
	if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
}

fn copy_path_into_space(app: &Arc<gs_services::App>, space_id: &str, path: &Path) -> Result<(), String> {
	let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("Couldn't read file name for {}", path.display()))?;
	let bytes = std::fs::read(path).map_err(|err| {
		eprintln!("[files] could not read {}: {err}", path.display());
		format!("Couldn't read {name}. {}", plain_reason(&err))
	})?;
	add_copied_file(app, space_id, name, &bytes).map(|_| ()).map_err(failure_text)
}

/// A drop on a space's Files: its files are copied in, and its first folder is linked when the
/// space has none. Err names each thing that did not go in, a line apiece.
pub(crate) fn drop_into_space(app: &Arc<gs_services::App>, space_id: &str, paths: &[PathBuf]) -> Result<(), String> {
	let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|path| path.is_dir());
	let mut failed: Vec<String> = copy_paths_into_space(app, space_id, &files).err().into_iter().collect();
	if let Some((first, rest)) = folders.split_first() {
		failed.extend(link_first_folder_now(app, space_id, &first.to_string_lossy()).err());
		failed.extend(rest.iter().map(|folder| format!("A space links one folder, so {} was left out.", folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned()))));
	}
	if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
}

pub(crate) fn link_folder_now(app: &Arc<gs_services::App>, space_id: &str, folder: &str) -> Result<(), String> {
	link_folder(app, space_id, folder).map(|_| ()).map_err(failure_text)
}

pub(crate) fn link_first_folder_now(app: &Arc<gs_services::App>, space_id: &str, folder: &str) -> Result<(), String> {
	link_first_folder(app, space_id, folder).map(|_| ()).map_err(failure_text)
}

pub(crate) fn build_facts_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	build_file_facts(app, space_id, file_id).map_err(stop_text)
}

/// Fails with the reason when no file can take this name.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
	validate_entry_name(name).map(|_| ()).map_err(failure_text)
}

pub(crate) fn move_entry_now(app: &Arc<gs_services::App>, space_id: &str, from_rel: &str, to_rel: &str) -> Result<(), String> {
	move_tree_entry(app, space_id, from_rel, to_rel).map(|_| ()).map_err(failure_text)
}

pub(crate) fn trash_file_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	trash_file(app, space_id, file_id).map_err(failure_text)
}

/// The names of the files that go to the Trash with a file, its own among them. Empty when it is
/// no longer in the space.
pub(crate) fn names_trashed_with(app: &gs_services::App, space_id: &str, file_id: &str) -> Vec<String> {
	let record = app.stores.spaces.get_space(space_id).unwrap_or_default();
	trashed_together(&record, file_id).into_iter().map(|file| file["name"].str_or_empty().to_owned()).collect()
}

/// Where a space file is on this computer: its full path, and the folder it belongs in (the
/// space's own files, or its linked folder). None when the space, the file or that folder is gone.
pub(crate) fn space_file_place(app: &gs_services::App, space_id: &str, file_id: &str) -> Option<(String, PathBuf)> {
	let record = app.stores.spaces.get_space(space_id)?;
	let file = record["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id))?;
	Some((space_file_path(app, &record, file)?, space_file_folder(app, &record, file)?))
}

/// The openers of `os::open` do nothing when `path` is gone, so the learner is told here. `what` is
/// how the sentence names it.
fn still_there(path: &str, what: &str) -> Result<(), String> {
	if Path::new(path).exists() { Ok(()) } else { Err(format!("Can't find {what} on your computer.")) }
}

/// Shows a folder in Finder/File Explorer.
pub(crate) fn show_folder(path: &str) -> Result<(), String> {
	still_there(path, "this folder")?;
	crate::os::open::show_in_folder(path)
}

/// Opens `path` with the OS default handler, or reveals it in Finder/File Explorer when `reveal`.
pub(crate) fn reveal_or_open_path(path: &str, reveal: bool) -> Result<(), String> {
	still_there(path, "this file")?;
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
	still_there(path, "this")?;
	if obsidian { crate::os::open::open_in_obsidian(path) } else { crate::os::open::show_in_folder(path) }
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

	fn scratch_dir(label: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-files-ops-{label}-{}-{}", std::process::id(), clock::now_ms()));
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	#[test]
	fn opening_a_missing_note_or_folder_says_it_cannot_be_found() {
		let root = scratch_dir("missing");
		let gone = root.join("gone").to_string_lossy().into_owned();
		for obsidian in [true, false] {
			assert_eq!(open_vault_path(&gone, obsidian), Err("Can't find this on your computer.".to_owned()));
		}
		assert_eq!(show_folder(&gone), Err("Can't find this folder on your computer.".to_owned()));
		std::fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_file_that_cannot_be_read_is_named_with_a_plain_reason() {
		let root = scratch_dir("unread");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let refused = copy_paths_into_space(&app, "sp_any", &[root.join("gone.md")]);
		assert_eq!(refused, Err("Couldn't read gone.md. It isn't there any more.".to_owned()));
		std::fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn service_round_trips_a_linked_folder_rename_and_refusals() {
		let root = scratch_dir("roundtrip");
		let course = root.join("course");
		std::fs::create_dir_all(&course).unwrap();
		write_text_atomic(&course.join("notes.md"), "# Bayes\n\nConditioning flips the order.\n").unwrap();
		write_text_atomic(&course.join("readme.txt"), "Plain text note.\n").unwrap();

		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let created = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
		let space_id = created["id"].str_or_empty().to_owned();

		link_folder_now(&app, &space_id, &course.to_string_lossy()).unwrap();

		move_entry_now(&app, &space_id, "notes.md", "bayes.md").unwrap();
		assert!(course.join("bayes.md").is_file() && !course.join("notes.md").exists(), "the file kept its old name");

		let err = build_facts_now(&app, &space_id, "missing_file").unwrap_err();
		assert!(!err.contains("Refuse(") && !err.contains("Throw("), "raw Debug Stop leaked: {err}");
		assert!(!err.is_empty(), "expected non-empty refusal message");

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn copying_files_goes_past_a_refused_one_and_names_it() {
		let root = scratch_dir("copy-past-refused");
		let picked = root.join("picked");
		std::fs::create_dir_all(&picked).unwrap();
		let paths: Vec<PathBuf> = ["a.md", "b.md", "c.md"].iter().map(|name| picked.join(name)).collect();
		for path in &paths {
			write_text_atomic(path, "# Notes\n").unwrap();
		}
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let created = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
		let space_id = created["id"].str_or_empty().to_owned();
		copy_paths_into_space(&app, &space_id, &paths[..1]).unwrap();

		let err = copy_paths_into_space(&app, &space_id, &paths).unwrap_err();
		assert_eq!(err, "This space already has a file named a.md.");
		let mut names: Vec<String> = app.stores.spaces.get_space(&space_id).unwrap()["files"].items().iter().map(|f| f["name"].str_or_empty().to_owned()).collect();
		names.sort_unstable();
		assert_eq!(names, ["a.md", "b.md", "c.md"], "the files after the refused one still went in");

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn a_drop_copies_its_files_links_one_folder_and_names_the_rest() {
		let root = scratch_dir("mixed-drop");
		let (first, second, loose) = (root.join("first"), root.join("second"), root.join("loose.md"));
		std::fs::create_dir_all(&first).unwrap();
		std::fs::create_dir_all(&second).unwrap();
		write_text_atomic(&loose, "# Loose\n").unwrap();
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let created = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
		let space_id = created["id"].str_or_empty().to_owned();

		let err = drop_into_space(&app, &space_id, &[first.clone(), loose, second]).unwrap_err();
		assert_eq!(err, "A space links one folder, so second was left out.");
		let space = app.stores.spaces.get_space(&space_id).unwrap();
		assert!(space["linkedFolder"].str_or_empty().ends_with("first"), "the first folder is linked");
		assert!(space["files"].items().iter().any(|f| f["name"].str_or_empty() == "loose.md"), "the loose file went in");

		let again = drop_into_space(&app, &space_id, std::slice::from_ref(&first)).unwrap_err();
		assert_eq!(again, "This space already has a folder.");

		let _ = std::fs::remove_dir_all(&root);
	}
}
