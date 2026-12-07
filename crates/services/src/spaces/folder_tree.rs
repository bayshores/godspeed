//! Enriched folder tree and space-scoped inline file preview (Markdown, plain text/code, and PDF
//! pages) for the Files tab split view and Quick File Tree drawer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::{fsx, text};
use gs_files::tree::{DiskNode, MAX_TREE_ENTRIES, walk_tree};
use gs_json::{Json, Obj, json};

use super::space_card::space_file_path;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::app::reading_pages::{ReadingError, TEXT_MAX_BYTES, is_pdf, render_pdf_page};

/// Builds `{ linkedRoot, tree, copiedFiles, truncated, maxEntries, readError? }` for a space's
/// folder tree.
pub fn space_tree(app: &Arc<App>, space_id: &str) -> SpaceOutcome<Json> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	super::folder_watch::sync_folder_watchers(app);
	let linked_root = record["linkedFolder"].as_str().filter(|p| !p.is_empty()).map(str::to_owned);

	let mut linked_by_path: HashMap<&str, &Json> = HashMap::new();
	let mut copied_files: Vec<Json> = Vec::new();
	for file in record["files"].items() {
		if file["origin"].str_or_empty() == "linked" {
			linked_by_path.insert(file["path"].str_or_empty(), file);
		} else {
			let full_path = space_file_path(app, &record, file);
			let size = full_path
				.as_deref()
				.and_then(|p| std::fs::metadata(p).ok())
				.map(|m| m.len())
				.unwrap_or(0);
			copied_files.push(enriched_copied_node(file, full_path, size));
		}
	}

	let (tree_nodes, truncated, read_error) = match linked_root.as_deref() {
		Some(root) => match walk_tree(Path::new(root), MAX_TREE_ENTRIES) {
			Ok(walked) => {
				let nodes: Vec<Json> = walked.children.into_iter().map(|n| enrich_node(n, &linked_by_path)).collect();
				(Json::Arr(nodes), walked.truncated, None)
			}
			Err(err) => {
				eprintln!("[spaces] could not read linked folder {root} for {space_id}: {err}");
				(Json::Arr(Vec::new()), false, Some("Can't read this linked folder right now. Check that it exists and is accessible.".to_owned()))
			}
		},
		None => (Json::Arr(Vec::new()), false, None),
	};

	let mut out = Obj::new();
	out.insert("linkedRoot", linked_root.map_or(Json::Null, Json::from));
	out.insert("tree", tree_nodes);
	out.insert("copiedFiles", copied_files);
	out.insert("truncated", truncated);
	out.insert("maxEntries", MAX_TREE_ENTRIES as f64);
	if let Some(err) = read_error {
		out.insert("readError", err);
	}
	Ok(Json::Obj(out))
}

fn enrich_node(node: DiskNode, tracked: &HashMap<&str, &Json>) -> Json {
	match node {
		DiskNode::Dir { name, rel_path, children } => {
			let kids: Vec<Json> = children.into_iter().map(|c| enrich_node(c, tracked)).collect();
			json!({
				"kind": "dir",
				"name": name,
				"relPath": rel_path,
				"children": kids,
			})
		}
		DiskNode::File { name, rel_path, size } => {
			let mut obj = Obj::new();
			obj.insert("kind", "file");
			obj.insert("name", name);
			obj.insert("relPath", rel_path.clone());
			obj.insert("size", size as f64);
			if let Some(file) = tracked.get(rel_path.as_str()) {
				obj.insert("supported", true);
				obj.insert("fileId", file["id"].clone());
				obj.insert("spaceKind", file["kind"].clone());
				obj.insert("status", file["status"].clone());
				if file["addedAt"].truthy() {
					obj.insert("addedAt", file["addedAt"].clone());
				}
				if file["foundByScan"].truthy() {
					obj.insert("foundByScan", true);
				}
			} else {
				obj.insert("supported", false);
			}
			Json::Obj(obj)
		}
	}
}

fn enriched_copied_node(file: &Json, full_path: Option<String>, size: u64) -> Json {
	let mut obj = Obj::new();
	obj.insert("kind", "file");
	obj.insert("name", file["name"].clone());
	obj.insert("relPath", file["name"].clone());
	obj.insert("fullPath", full_path.map_or(Json::Null, Json::from));
	obj.insert("size", size as f64);
	obj.insert("supported", true);
	obj.insert("copied", true);
	obj.insert("fileId", file["id"].clone());
	obj.insert("spaceKind", file["kind"].clone());
	obj.insert("status", file["status"].clone());
	Json::Obj(obj)
}

/// Resolves a preview target (either a relative path in `linkedFolder` or a `fileId` in the space).
fn resolve_preview_target(app: &App, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>) -> SpaceOutcome<(PathBuf, String)> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	if let Some(fid) = file_id.filter(|s| !s.is_empty()) {
		let Some(file) = record["files"].items().iter().find(|f| f["id"].as_str() == Some(fid)) else {
			return fail(404, "not_found", "No such file");
		};
		let Some(abs) = space_file_path(app, &record, file) else {
			return fail(404, "not_found", "Can't find this file on your computer");
		};
		return Ok((PathBuf::from(abs), file["name"].str_or_empty().to_owned()));
	}
	let Some(rel) = rel_path.filter(|s| !s.is_empty()) else {
		return fail(400, "bad_path", "path or fileId is required");
	};
	let Some(root) = record["linkedFolder"].as_str().filter(|p| !p.is_empty()) else {
		return fail(404, "no_folder", "This space has no linked folder");
	};
	let abs = super::folder_ops::resolve_existing_inside(Path::new(root), rel)?;
	let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| rel.to_owned());
	Ok((abs, name))
}

fn is_markdown(path: &Path) -> bool {
	path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

fn is_image(path: &Path) -> bool {
	path.extension().is_some_and(|e| {
		e.eq_ignore_ascii_case("png")
			|| e.eq_ignore_ascii_case("jpg")
			|| e.eq_ignore_ascii_case("jpeg")
			|| e.eq_ignore_ascii_case("gif")
			|| e.eq_ignore_ascii_case("webp")
	})
}

fn is_audio(path: &Path) -> bool {
	path.extension().is_some_and(|e| {
		e.eq_ignore_ascii_case("mp3")
			|| e.eq_ignore_ascii_case("m4a")
			|| e.eq_ignore_ascii_case("wav")
			|| e.eq_ignore_ascii_case("ogg")
			|| e.eq_ignore_ascii_case("aac")
			|| e.eq_ignore_ascii_case("flac")
	})
}

const IMAGE_MAX_BYTES: u64 = 12 * 1024 * 1024;

/// Inline preview metadata & content for a space file or linked-folder file.
pub async fn tree_file_preview(app: &Arc<App>, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>) -> SpaceOutcome<Json> {
	let (abs, name) = resolve_preview_target(app, space_id, rel_path, file_id)?;
	let meta = tokio::fs::metadata(&abs).await.ok().filter(std::fs::Metadata::is_file);
	let Some(meta) = meta else {
		return fail(404, "not_found", "No such file");
	};
	let size = meta.len();
	let modified_at = gs_base::time::iso(fsx::modified_ms(&meta) as i64);

	if is_pdf(&abs) {
		return match app.pdf.pdf_shape(&abs).await {
			Ok(shape) => Ok(json!({
				"kind": "pdf",
				"name": name,
				"modifiedAt": modified_at,
				"pageCount": shape.page_count,
				"aspect": shape.aspect,
			})),
			Err(_) => Ok(json!({
				"kind": "binary",
				"name": name,
				"modifiedAt": modified_at,
				"reason": "This PDF could not be previewed here. Use Show in Finder to open it.",
			})),
		};
	}

	if is_image(&abs) {
		if size > IMAGE_MAX_BYTES {
			return Ok(json!({
				"kind": "binary",
				"name": name,
				"modifiedAt": modified_at,
				"reason": "This image is too large to preview here.",
			}));
		}
		let bytes = tokio::fs::read(&abs).await.map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "open", &abs)))?;
		return Ok(json!({
			"kind": "image",
			"name": name,
			"modifiedAt": modified_at,
			"data": gs_base::base64::encode(&bytes),
		}));
	}

	if is_audio(&abs) {
		return Ok(json!({
			"kind": "binary",
			"name": name,
			"modifiedAt": modified_at,
			"reason": "Audio recording. Open it in your file browser to play it, or ask a question about it below.",
		}));
	}

	if size > TEXT_MAX_BYTES {
		return Ok(json!({
			"kind": "binary",
			"name": name,
			"modifiedAt": modified_at,
			"reason": "File is too large to preview inline. Use Open to view it.",
		}));
	}

	let bytes = tokio::fs::read(&abs).await.map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "open", &abs)))?;
	let sample = &bytes[..bytes.len().min(8192)];
	if sample.contains(&0) {
		return Ok(json!({
			"kind": "binary",
			"name": name,
			"modifiedAt": modified_at,
			"reason": "Preview is available for text, Markdown and PDF files.",
		}));
	}

	let contents = text::from_utf8_lossy(&bytes);
	let kind = if is_markdown(&abs) { "markdown" } else { "text" };
	Ok(json!({
		"kind": kind,
		"name": name,
		"modifiedAt": modified_at,
		"text": contents,
	}))
}

/// Renders one page of a PDF inside a space as a PNG (reusing reading_pages's cache & renderer).
pub async fn tree_pdf_page(app: &Arc<App>, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>, page: i64) -> Result<Arc<Vec<u8>>, ReadingError> {
	let (abs, _) = resolve_preview_target(app, space_id, rel_path, file_id).map_err(|f| ReadingError::Refused(f.status, "No such file"))?;
	if !is_pdf(&abs) {
		return Err(ReadingError::Refused(415, "Not a PDF"));
	}
	let meta = tokio::fs::metadata(&abs).await.ok().filter(std::fs::Metadata::is_file).ok_or(ReadingError::Refused(404, "No such file"))?;
	render_pdf_page(app, &abs, fsx::modified_ms(&meta), page).await
}
