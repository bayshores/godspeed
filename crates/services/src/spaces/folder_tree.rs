//! A space file's inline preview: Markdown, plain text or code, an image, and PDF pages.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::encoding::{decode_text, looks_binary};
use gs_base::fsx;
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

/// Inline preview metadata & content for a space file or linked-folder file. None, with nothing read,
/// when the file was last changed at `shown_at`, the time of the preview the caller already has.
pub async fn tree_file_preview(app: &Arc<App>, space_id: &str, rel_path: Option<&str>, file_id: Option<&str>, shown_at: Option<&str>) -> SpaceOutcome<Option<Json>> {
	let (abs, name) = resolve_preview_target(app, space_id, rel_path, file_id)?;
	let meta = tokio::fs::metadata(&abs).await.ok().filter(std::fs::Metadata::is_file);
	let Some(meta) = meta else {
		return fail("not_found", "No such file");
	};
	let modified_at = gs_base::time::iso(fsx::modified_ms(&meta) as i64);
	if shown_at == Some(modified_at.as_str()) {
		return Ok(None);
	}
	file_preview(app, &abs, name, meta.len(), modified_at).await.map(Some)
}

async fn file_preview(app: &Arc<App>, abs: &Path, name: String, size: u64, modified_at: String) -> SpaceOutcome<Json> {
	if is_pdf(abs) {
		if size == 0 {
			return Ok(json!({
				"kind": "binary",
				"name": name,
				"modifiedAt": modified_at,
				"reason": "This PDF is empty.",
			}));
		}
		return match app.pdf.pdf_shape(abs).await {
			Ok(shape) => Ok(json!({
				"kind": "pdf",
				"name": name,
				"modifiedAt": modified_at,
				"pageCount": shape.page_count,
				"aspect": shape.aspect,
			})),
			Err(err) => Ok(json!({
				"kind": "binary",
				"name": name,
				"modifiedAt": modified_at,
				"reason": unshown_pdf_reason(abs, err)?,
			})),
		};
	}

	if is_image(abs) {
		if size > IMAGE_MAX_BYTES {
			return Ok(json!({
				"kind": "binary",
				"name": name,
				"modifiedAt": modified_at,
				"reason": "This image is too large to preview here.",
			}));
		}
		let bytes = tokio::fs::read(abs).await.map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "open", abs)))?;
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
			"reason": "godspeed can't play recordings here. Open it from its folder to play it.",
		}));
	}

	if size > TEXT_MAX_BYTES {
		return Ok(json!({
			"kind": "binary",
			"name": name,
			"modifiedAt": modified_at,
			"reason": "This file is too large to show here. Open it from its folder.",
		}));
	}

	let bytes = tokio::fs::read(abs).await.map_err(|err| SpaceFailure::thrown(fsx::node_error_message(&err, "open", abs)))?;
	let sample = &bytes[..bytes.len().min(8192)];
	if looks_binary(sample) {
		return Ok(json!({
			"kind": "binary",
			"name": name,
			"modifiedAt": modified_at,
			"reason": "Preview is available for text, Markdown and PDF files.",
		}));
	}

	let contents = decode_text(&bytes);
	let kind = if is_markdown(abs) { "markdown" } else { "text" };
	Ok(json!({
		"kind": kind,
		"name": name,
		"modifiedAt": modified_at,
		"text": contents,
	}))
}

/// What the pane says about a PDF that did not open. An error that may pass is a failure instead, so
/// the pane says the error's own words and offers to try again.
fn unshown_pdf_reason(file: &Path, err: String) -> SpaceOutcome<&'static str> {
	if gs_pdf::may_open_later(&err) {
		return Err(SpaceFailure::thrown(err));
	}
	if err == gs_pdf::LOCKED {
		return Ok(gs_pdf::LOCKED);
	}
	eprintln!("[spaces] could not preview {}: {err}", file.display());
	Ok("This PDF could not be previewed here. Open it directly from its folder.")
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

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::add_copied_file;

	/// What the file pane gets for a file `name` of `bytes` in a space's linked folder.
	async fn preview(name: &str, bytes: &[u8]) -> Json {
		let root = scratch_dir("preview");
		let app = test_app(&root);
		let folder = root.join("linked");
		fsx::write_atomic(&folder.join(name), bytes, None).unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.update_space(&space, &json!({ "linkedFolder": folder.to_str().unwrap() })).unwrap();
		tree_file_preview(&app, &space, Some(name), None, None).await.unwrap().unwrap()
	}

	#[tokio::test]
	async fn a_utf16_file_shows_its_words() {
		let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain("Caf\u{e9} notes".encode_utf16().flat_map(u16::to_le_bytes)).collect();
		let shown = preview("notes.txt", &bytes).await;
		assert_eq!((shown["kind"].as_str(), shown["text"].as_str()), (Some("text"), Some("Caf\u{e9} notes")));
	}

	#[tokio::test]
	async fn a_file_that_did_not_change_is_not_read_again() {
		let root = scratch_dir("preview-unchanged");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		let file = add_copied_file(&app, &space, "notes.md", b"# Notes").unwrap();
		let read = async |shown_at: Option<&str>| tree_file_preview(&app, &space, None, file["id"].as_str(), shown_at).await.unwrap();
		let shown = read(None).await.unwrap();
		assert_eq!(shown["text"].as_str(), Some("# Notes"));
		assert_eq!(read(shown["modifiedAt"].as_str()).await, None);
		assert_eq!(read(Some("2020-01-01T00:00:00.000Z")).await, Some(shown));
	}

	#[tokio::test]
	async fn an_empty_pdf_says_so() {
		let shown = preview("empty.pdf", b"").await;
		assert_eq!((shown["kind"].as_str(), shown["reason"].as_str()), (Some("binary"), Some("This PDF is empty.")));
	}

	#[test]
	fn an_online_only_pdf_fails_with_its_own_words_and_a_damaged_one_does_not() {
		let reason = |err: &str| unshown_pdf_reason(Path::new("/linked/Lecture 1.pdf"), err.to_owned());
		assert_eq!(reason(fsx::DATALESS_FILE_ERROR), Err(SpaceFailure::thrown(fsx::DATALESS_FILE_ERROR)));
		assert_eq!(reason(gs_pdf::LOCKED), Ok(gs_pdf::LOCKED));
		assert_eq!(reason("Invalid PDF structure."), Ok("This PDF could not be previewed here. Open it directly from its folder."));
	}

	/// It needs pdfium.
	#[tokio::test]
	async fn a_locked_pdf_says_it_has_a_password() {
		let Some(pdfium) = gs_pdf::test_support::pdfium_dir() else { return };
		let root = scratch_dir("preview-locked");
		for name in ["data", "home", "tmp"] {
			std::fs::create_dir_all(root.join(name)).unwrap();
		}
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), pdfium), None);
		let space = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].str_or_empty().to_owned();
		let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../pdf/tests/fixtures/encrypted.pdf")).unwrap();
		let file = add_copied_file(&app, &space, "midterm.pdf", &bytes).unwrap();
		let shown = tree_file_preview(&app, &space, None, file["id"].as_str(), None).await.unwrap().unwrap();
		assert_eq!((shown["kind"].as_str(), shown["reason"].as_str()), (Some("binary"), Some(gs_pdf::LOCKED)));
	}

	#[tokio::test]
	async fn a_file_the_pane_cannot_show_says_to_open_it_from_its_folder() {
		let long = vec![b'a'; TEXT_MAX_BYTES as usize + 1];
		for (name, bytes, reason) in [
			("lecture.mp4", b"video".as_slice(), "godspeed can't play recordings here. Open it from its folder to play it."),
			("long.txt", long.as_slice(), "This file is too large to show here. Open it from its folder."),
		] {
			let shown = preview(name, bytes).await;
			assert_eq!((shown["kind"].as_str(), shown["reason"].as_str()), (Some("binary"), Some(reason)), "{name}");
		}
	}
}
