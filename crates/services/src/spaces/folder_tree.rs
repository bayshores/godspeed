//! A space file's inline preview: Markdown, plain text or code, an image, and PDF pages.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::{fsx, text};
use gs_json::{Json, json};

use super::space_card::space_file_path;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::app::reading_pages::{ReadingError, TEXT_MAX_BYTES, is_pdf, render_pdf_page};

/// Resolves a preview target (either a relative path in `linkedFolder` or a `fileId` in the space).
fn resolve_preview_target(app: &App, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>) -> SpaceOutcome<(PathBuf, String)> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	if let Some(fid) = file_id.filter(|s| !s.is_empty()) {
		let Some(file) = record["files"].items().iter().find(|f| f["id"].as_str() == Some(fid)) else {
			return fail("not_found", "No such file");
		};
		let Some(abs) = space_file_path(app, &record, file) else {
			return fail("not_found", "Can't find this file on your computer");
		};
		return Ok((PathBuf::from(abs), file["name"].str_or_empty().to_owned()));
	}
	let Some(rel) = rel_path.filter(|s| !s.is_empty()) else {
		return fail("bad_path", "path or fileId is required");
	};
	let Some(root) = record["linkedFolder"].as_str().filter(|p| !p.is_empty()) else {
		return fail("no_folder", "This space has no linked folder");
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

const IMAGE_MAX_BYTES: u64 = 12 * 1024 * 1024;

/// Inline preview metadata & content for a space file or linked-folder file.
pub async fn tree_file_preview(app: &Arc<App>, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>) -> SpaceOutcome<Json> {
	let (abs, name) = resolve_preview_target(app, space_id, rel_path, file_id)?;
	let meta = tokio::fs::metadata(&abs).await.ok().filter(std::fs::Metadata::is_file);
	let Some(meta) = meta else {
		return fail("not_found", "No such file");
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
				"reason": "This PDF could not be previewed here. Open it directly from its folder.",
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

	if gs_core::contracts::space::is_recording_file(&name) {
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
	let (abs, _) = resolve_preview_target(app, space_id, rel_path, file_id).map_err(|_| ReadingError::Refused("No such file"))?;
	if !is_pdf(&abs) {
		return Err(ReadingError::Refused("Not a PDF"));
	}
	let meta = tokio::fs::metadata(&abs).await.ok().filter(std::fs::Metadata::is_file).ok_or(ReadingError::Refused("No such file"))?;
	render_pdf_page(app, &abs, fsx::modified_ms(&meta), page).await
}
