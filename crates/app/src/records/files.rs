//! Typed views and JSON parsers for a space's files and the file pane's preview.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_json::Json;

use super::JsonExt as _;
use crate::records::progress::Count;

/// Where a space file lives: copied into the app's space folder, or watched in a linked folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileOrigin {
	Copied,
	Linked,
}

impl FileOrigin {
	fn parse(raw: &str) -> FileOrigin {
		if raw == "linked" { FileOrigin::Linked } else { FileOrigin::Copied }
	}
}

/// One file listed on a space record, with the fields the Files tab shows and acts on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpaceFile {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) path: SharedString,
	pub(crate) origin: FileOrigin,
	pub(crate) kind: FileKind,
	pub(crate) status: FileStatus,
	pub(crate) error: Option<SharedString>,
	pub(crate) added_at: String,
	pub(crate) found_by_scan: bool,
	pub(crate) sorted_as_info: bool,
	pub(crate) transcript_id: Option<SharedString>,
	pub(crate) pdf_id: Option<SharedString>,
	pub(crate) facts_skipped: bool,
	pub(crate) approved_for_facts: bool,
	/// The teacher made it: it is listed under Made, not under Files.
	pub(crate) written: bool,
	/// Raw JSON preserved for `gs_core::spaces::file_groups::file_groups`.
	pub(crate) raw: Json,
}

/// Study coverage for one file from the progress payload.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FileCoverage {
	pub(crate) facts: usize,
	pub(crate) in_lessons: usize,
}

/// Problem-list progress and linked lesson for one file from the progress payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileWork {
	pub(crate) problems: Count,
	pub(crate) lesson_id: Option<SharedString>,
}

/// Whether a space file is eligible for manual "Build facts" extraction.
pub(crate) fn can_build_facts_of(kind: FileKind, status: FileStatus, facts_skipped: bool) -> bool {
	kind == FileKind::Study && (status == FileStatus::WaitingApproval || (status == FileStatus::Ready && facts_skipped))
}

/// Inline preview data returned by `tree_file_preview`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FilePreviewData {
	Markdown { name: SharedString, text: SharedString },
	Text { name: SharedString, text: SharedString },
	Pdf { name: SharedString, page_count: usize, aspect: f32 },
	Image { name: SharedString, bytes: Arc<[u8]> },
	Binary { name: SharedString, reason: SharedString },
}

pub(crate) fn parse_space_file(file: &Json) -> SpaceFile {
	SpaceFile {
		id: file["id"].shared(),
		name: file["name"].shared(),
		path: file["path"].shared(),
		origin: FileOrigin::parse(file["origin"].str_or_empty()),
		kind: FileKind::of(file).unwrap_or(FileKind::Study),
		status: FileStatus::of(file).unwrap_or(FileStatus::Pending),
		error: file["error"].opt_shared(),
		added_at: file["addedAt"].str_or_empty().to_owned(),
		found_by_scan: file["foundByScan"].as_bool() == Some(true),
		sorted_as_info: file["sortedAsInfo"].as_bool() == Some(true),
		transcript_id: file["transcriptId"].opt_shared(),
		pdf_id: file["pdfId"].opt_shared(),
		facts_skipped: file["factsSkipped"].as_bool() == Some(true),
		approved_for_facts: file["approvedForFacts"].as_bool() == Some(true),
		written: file["written"].as_bool() == Some(true),
		raw: file.clone(),
	}
}

pub(crate) fn parse_progress_files(payload: &Json) -> (HashMap<SharedString, FileCoverage>, HashMap<SharedString, FileWork>) {
	let mut coverage = HashMap::new();
	for item in payload["files"].items() {
		let Some(id) = item["fileId"].opt_shared().or_else(|| item["id"].opt_shared()) else { continue };
		coverage.insert(
			id,
			FileCoverage {
				facts: item["facts"].as_f64().unwrap_or(0.0) as usize,
				in_lessons: item["inLessons"].as_f64().unwrap_or(0.0) as usize,
			},
		);
	}
	let mut work = HashMap::new();
	for item in payload["fileWork"].items() {
		let Some(id) = item["fileId"].opt_shared() else { continue };
		let done = item["problems"]["done"].as_f64().map(|n| n as u32);
		let total = item["problems"]["total"].as_f64().map(|n| n as u32);
		if let (Some(done), Some(total)) = (done, total) {
			work.insert(id, FileWork { problems: Count { done, total }, lesson_id: item["lessonId"].opt_shared() });
		}
	}
	(coverage, work)
}

/// A page's width over its height, within what a box can take. A web page saved as one long sheet
/// keeps its shape: a box of another one would hold it small, between blank sides, and the marks
/// laid over the box would miss its words.
pub(crate) fn page_shape(shape: f32) -> f32 {
	shape.clamp(0.02, 50.0)
}

pub(crate) fn parse_file_preview(json: &Json) -> FilePreviewData {
	let name = json["name"].shared();
	match json["kind"].as_str().unwrap_or("binary") {
		"markdown" => FilePreviewData::Markdown { name, text: json["text"].shared() },
		"text" => FilePreviewData::Text { name, text: json["text"].shared() },
		"pdf" => FilePreviewData::Pdf {
			name,
			page_count: json["pageCount"].as_f64().unwrap_or(1.0).max(1.0) as usize,
			aspect: page_shape(json["aspect"].as_f64().unwrap_or(0.77) as f32),
		},
		"image" => {
			let bytes = gs_base::base64::decode(json["data"].str_or_empty());
			if !bytes.is_empty() {
				FilePreviewData::Image { name, bytes: Arc::from(bytes.as_slice()) }
			} else {
				FilePreviewData::Binary { name, reason: "This image could not be decoded for preview.".into() }
			}
		}
		_ => FilePreviewData::Binary { name, reason: json["reason"].as_str().unwrap_or("Preview is unavailable for this file.").to_owned().into() },
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn parses_preview_and_progress_payloads() {
		let preview = parse_file_preview(&json!({ "kind": "pdf", "name": "lec1.pdf", "pageCount": 4, "aspect": 0.77 }));
		assert_eq!(preview, FilePreviewData::Pdf { name: "lec1.pdf".into(), page_count: 4, aspect: 0.77 });
		let long = parse_file_preview(&json!({ "kind": "pdf", "name": "article.pdf", "pageCount": 1, "aspect": 0.125 }));
		assert_eq!(long, FilePreviewData::Pdf { name: "article.pdf".into(), page_count: 1, aspect: 0.125 }, "a page saved as one long sheet lost its shape");

		let progress = json!({
			"files": [{ "fileId": "f_1", "facts": 12, "inLessons": 8 }],
			"fileWork": [{ "fileId": "f_2", "problems": { "done": 2, "total": 5 }, "lessonId": "chat_hw" }]
		});
		let (cov, work) = parse_progress_files(&progress);
		assert_eq!(cov.get(&SharedString::from("f_1")), Some(&FileCoverage { facts: 12, in_lessons: 8 }));
		assert_eq!(work.get(&SharedString::from("f_2")), Some(&FileWork { problems: Count { done: 2, total: 5 }, lesson_id: Some("chat_hw".into()) }));
	}
}
