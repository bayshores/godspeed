//! Service reads, writes, inline previews, PDF page renders, and passage search for space files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_services::app::agent_folder::space_shortcut_dir;
use gs_services::app::reading_pages::ReadingError;
use gs_services::graph::progress::progress_for;
use gs_services::outcome::Stop;
use gs_services::spaces::file_links::space_file_links;
use gs_services::spaces::proposals::{build_file_facts, decide_files};
use gs_services::spaces::space_card::space_file_path;
use gs_services::spaces::{
	SpaceFailure, add_copied_file, create_tree_folder, folder_status_of, link_folder, move_tree_entry, remove_file, retry_file, set_file_kind, space_tree, trash_tree_entry, tree_file_preview, tree_pdf_page, unlink_folder, upload_to_tree_folder,
};

use super::files::{
	FilePreviewData, FileTopicLink, PreviewTarget, RelatedFileLink, SearchFilesHit, SearchFilesResult, SpaceFilesData, SpaceTreeData, parse_file_preview, parse_folder_status, parse_progress_files, parse_space_files, parse_space_tree,
};

/// Reads the full Files-tab snapshot for `space_id` directly from `gs_services`.
pub(crate) fn read_space_files(app: &Arc<gs_services::App>, space_id: &str) -> Result<SpaceFilesData, String> {
	let Some(raw_record) = app.stores.spaces.get_space(space_id) else {
		return Err("No such space".to_owned());
	};
	let record = with_problem_lists(&raw_record);
	let folder_status = parse_folder_status(&folder_status_of(app, space_id));
	let shortcuts_dir = space_shortcut_dir(app, space_id).map(SharedString::from);
	let progress = match progress_for(app, Some(space_id), None) {
		Ok(value) => value,
		Err(err) => {
			eprintln!("[files] couldn't read space progress for {space_id}: {err}");
			None
		}
	};
	let (coverage, work) = progress.as_ref().map(parse_progress_files).unwrap_or_default();
	let mut data = parse_space_files(&record, folder_status, shortcuts_dir, coverage, work);
	let links = space_file_links(app, space_id);
	let names: HashMap<&str, SharedString> = data.files.iter().map(|f| (f.id.as_ref(), f.name.clone())).collect();
	data.file_topics = links
		.file_topics
		.iter()
		.map(|(fid, list)| {
			let items = list
				.iter()
				.map(|t| FileTopicLink { topic_id: SharedString::from(t.topic_id.clone()), topic_name: SharedString::from(t.topic_name.clone()) })
				.collect();
			(SharedString::from(fid.clone()), items)
		})
		.collect();
	data.related_files = links
		.related_files
		.iter()
		.filter_map(|(fid, list)| {
			let items: Vec<RelatedFileLink> = list
				.iter()
				.filter_map(|r| names.get(r.file_id.as_str()).map(|name| RelatedFileLink { file_id: SharedString::from(r.file_id.clone()), file_name: name.clone() }))
				.collect();
			(!items.is_empty()).then(|| (SharedString::from(fid.clone()), items))
		})
		.collect();
	Ok(data)
}

/// Reads the live folder tree for `space_id` via `gs_services::spaces::space_tree`.
pub(crate) fn read_space_tree(app: &Arc<gs_services::App>, space_id: &str) -> Result<SpaceTreeData, String> {
	let json = space_tree(app, space_id).map_err(|err| err.error)?;
	Ok(parse_space_tree(&json))
}

/// Reads inline preview metadata and text via `gs_services::spaces::tree_file_preview`.
pub(crate) async fn read_file_preview(app: &Arc<gs_services::App>, space_id: &str, target: &PreviewTarget) -> Result<FilePreviewData, String> {
	let (rel, file_id) = match target {
		PreviewTarget::FileId(id) => (None, Some(id.as_ref())),
		PreviewTarget::RelPath(path) => (Some(path.as_ref()), None),
	};
	let json = tree_file_preview(app, space_id, rel, file_id).await.map_err(|err| err.error)?;
	Ok(parse_file_preview(&json))
}

/// Renders one PDF page as PNG bytes via `gs_services::spaces::tree_pdf_page`.
pub(crate) async fn fetch_tree_pdf_page(app: &Arc<gs_services::App>, space_id: &str, target: &PreviewTarget, page: usize) -> Result<Arc<[u8]>, String> {
	let (rel, file_id) = match target {
		PreviewTarget::FileId(id) => (None, Some(id.as_ref())),
		PreviewTarget::RelPath(path) => (Some(path.as_ref()), None),
	};
	tree_pdf_page(app, space_id, rel, file_id, page as i64)
		.await
		.map(|bytes| Arc::<[u8]>::from(bytes.as_slice()))
		.map_err(reading_error_text)
}

/// Searches inside indexed space files using `gs_services`'s local hybrid search index.
pub(crate) async fn search_inside_files(app: &Arc<gs_services::App>, space_id: &str, query: &str) -> Result<SearchFilesResult, String> {
	let files = app.stores.spaces.get_space(space_id).and_then(|record| record["files"].as_arr().cloned()).unwrap_or_default();
	let names: HashMap<String, String> = files.iter().map(|file| (file["id"].str_or_empty().to_owned(), file["name"].str_or_empty().to_owned())).collect();
	let (summary, raw_hits) = app.search.search_space_files(space_id, &files, query, 8).await?;
	let hits = raw_hits
		.iter()
		.map(|hit| {
			let file_id = hit["fileId"].str_or_empty().to_owned();
			let file_name = names.get(&file_id).cloned().unwrap_or_else(|| file_id.clone());
			let excerpt = first_lines(hit["text"].str_or_empty(), 220);
			SearchFilesHit { file_id: file_id.into(), file_name: file_name.into(), range: hit["range"].str_or_empty().to_owned().into(), excerpt: excerpt.into() }
		})
		.collect();
	Ok(SearchFilesResult { query: query.trim().to_owned().into(), summary: summary.into(), hits })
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

/// Copies dropped files directly into a linked-folder subfolder `parent_rel`.
pub(crate) fn upload_paths_to_folder(app: &Arc<gs_services::App>, space_id: &str, parent_rel: &str, paths: &[PathBuf]) -> Result<usize, String> {
	let mut added = 0usize;
	for path in paths {
		let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("Couldn't read file name for {}", path.display()))?;
		let bytes = std::fs::read(path).map_err(|err| format!("Couldn't read {name}: {err}"))?;
		upload_to_tree_folder(app, space_id, parent_rel, name, &bytes).map_err(failure_text)?;
		added += 1;
	}
	Ok(added)
}

pub(crate) fn set_kind_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str, kind: FileKind) -> Result<(), String> {
	set_file_kind(app, space_id, file_id, kind).map(|_| ()).map_err(failure_text)
}

pub(crate) fn retry_file_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	retry_file(app, space_id, file_id).map(|_| ()).map_err(failure_text)
}

pub(crate) fn remove_file_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	remove_file(app, space_id, file_id).map(|_| ()).map_err(failure_text)
}

pub(crate) fn link_folder_now(app: &Arc<gs_services::App>, space_id: &str, folder: &str) -> Result<(), String> {
	link_folder(app, space_id, folder).map(|_| ()).map_err(failure_text)
}

pub(crate) fn unlink_folder_now(app: &Arc<gs_services::App>, space_id: &str) -> Result<(), String> {
	unlink_folder(app, space_id).map(|_| ()).map_err(failure_text)
}

pub(crate) fn build_facts_now(app: &Arc<gs_services::App>, space_id: &str, file_id: &str) -> Result<(), String> {
	build_file_facts(app, space_id, file_id).map_err(stop_text)
}

pub(crate) fn decide_waiting_files_now(app: &Arc<gs_services::App>, space_id: &str, extract_ids: &[String], keep_ids: &[String]) -> Result<(), String> {
	decide_files(app, space_id, extract_ids, keep_ids).map(|_| ()).map_err(stop_text)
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

/// Resolves the full on-disk path for a space file.
pub(crate) fn resolved_file_path(app: &gs_services::App, space_id: &str, file_id: &str) -> Option<String> {
	let record = app.stores.spaces.get_space(space_id)?;
	let file = record["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id))?;
	space_file_path(app, &record, file)
}

/// Opens `path` with the OS default handler, or reveals it in Finder/File Explorer when `reveal`.
pub(crate) fn reveal_or_open_path(path: &str, reveal: bool) -> Result<(), String> {
	if !Path::new(path).exists() {
		return Err("Can't find this file on your computer.".to_owned());
	}
	if reveal { crate::os::open::show_in_folder(path) } else { crate::os::open::open_path(path) }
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
		Stop::Refuse(_, msg) | Stop::Throw(msg) => msg,
	}
}

fn reading_error_text(err: ReadingError) -> String {
	match err {
		ReadingError::Refused(_, msg) => msg.to_owned(),
		ReadingError::Failed(msg) => msg,
	}
}

fn first_lines(text: &str, max_chars: usize) -> String {
	let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
	if collapsed.chars().count() <= max_chars {
		return collapsed;
	}
	let cut: String = collapsed.chars().take(max_chars).collect();
	format!("{cut}...")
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

		let files = read_space_files(&app, &space_id).unwrap();
		assert_eq!(files.space_name.as_ref(), "Probability");
		assert!(files.linked_folder.is_some());

		create_folder_now(&app, &space_id, "", "Lectures").unwrap();
		move_entry_now(&app, &space_id, "notes.md", "Lectures/notes.md").unwrap();

		let tree = read_space_tree(&app, &space_id).unwrap();
		let has_lectures = tree.tree.iter().any(|node| matches!(node, TreeNode::Dir(d) if d.name.as_ref() == "Lectures"));
		assert!(has_lectures, "expected Lectures folder in live tree");

		let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		let md = rt.block_on(read_file_preview(&app, &space_id, &PreviewTarget::RelPath("Lectures/notes.md".into()))).unwrap();
		assert!(matches!(md, FilePreviewData::Markdown { ref text, .. } if text.contains("Conditioning flips")));
		let txt = rt.block_on(read_file_preview(&app, &space_id, &PreviewTarget::RelPath("readme.txt".into()))).unwrap();
		assert!(matches!(txt, FilePreviewData::Text { ref text, .. } if text.contains("Plain text note")));

		let err = build_facts_now(&app, &space_id, "missing_file").unwrap_err();
		assert!(!err.contains("Refuse(") && !err.contains("Throw("), "raw Debug Stop leaked: {err}");
		assert!(!err.is_empty(), "expected non-empty refusal message");

		let _ = std::fs::remove_dir_all(&root);
	}
}
