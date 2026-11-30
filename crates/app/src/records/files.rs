//! Typed views and JSON parsers for a space's Files tab and Quick File Tree drawer.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_json::Json;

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
	/// Raw JSON preserved for `gs_core::spaces::file_groups::file_groups`.
	pub(crate) raw: Json,
}

/// A file removed from a space lately, shown in Recent changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemovedFile {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) at: String,
}

/// A problem the linked-folder scanner reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderProblem {
	Missing,
	NotResponding,
	Empty,
	TooManyFiles,
}

impl FolderProblem {
	fn parse(raw: &str) -> Option<FolderProblem> {
		match raw {
			"missing" => Some(FolderProblem::Missing),
			"not-responding" => Some(FolderProblem::NotResponding),
			"empty" => Some(FolderProblem::Empty),
			"too-many-files" => Some(FolderProblem::TooManyFiles),
			_ => None,
		}
	}
}

/// Files inside a linked folder that could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SkippedFiles {
	pub(crate) count: usize,
	pub(crate) examples: Vec<String>,
	pub(crate) google: usize,
}

/// The linked folder's latest scan state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FolderStatus {
	pub(crate) problem: Option<FolderProblem>,
	pub(crate) checked_at: Option<String>,
	pub(crate) settling: usize,
	pub(crate) skipped: Option<SkippedFiles>,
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

/// One study file waiting for learner approval before graph fact extraction runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaitingFileProposal {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) size_label: SharedString,
}

/// Pending zero-token file-extraction proposal for a space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaitingFilesProposal {
	pub(crate) title: SharedString,
	pub(crate) files: Vec<WaitingFileProposal>,
}

/// Complete Files-tab snapshot for one space.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpaceFilesData {
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) linked_folder: Option<SharedString>,
	pub(crate) folder_status: FolderStatus,
	pub(crate) shortcuts_dir: Option<SharedString>,
	pub(crate) files: Vec<SpaceFile>,
	pub(crate) removed_files: Vec<RemovedFile>,
	pub(crate) coverage: HashMap<SharedString, FileCoverage>,
	pub(crate) work: HashMap<SharedString, FileWork>,
	pub(crate) waiting_proposal: Option<WaitingFilesProposal>,
}

/// One node in the live folder tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TreeNode {
	Dir(TreeDirNode),
	File(TreeFileNode),
}

impl TreeNode {
	pub(crate) fn name(&self) -> &str {
		match self {
			TreeNode::Dir(dir) => &dir.name,
			TreeNode::File(file) => &file.name,
		}
	}

	pub(crate) fn rel_path(&self) -> &str {
		match self {
			TreeNode::Dir(dir) => &dir.rel_path,
			TreeNode::File(file) => &file.rel_path,
		}
	}

	pub(crate) fn is_dir(&self) -> bool {
		matches!(self, TreeNode::Dir(_))
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeDirNode {
	pub(crate) name: SharedString,
	pub(crate) rel_path: SharedString,
	pub(crate) children: Vec<TreeNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeFileNode {
	pub(crate) name: SharedString,
	pub(crate) rel_path: SharedString,
	pub(crate) full_path: Option<SharedString>,
	pub(crate) size: u64,
	pub(crate) supported: bool,
	pub(crate) copied: bool,
	pub(crate) file_id: Option<SharedString>,
	pub(crate) space_kind: Option<FileKind>,
	pub(crate) status: Option<FileStatus>,
}

/// Live folder tree payload for one space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpaceTreeData {
	pub(crate) linked_root: Option<SharedString>,
	pub(crate) tree: Vec<TreeNode>,
	pub(crate) copied_files: Vec<TreeNode>,
	pub(crate) truncated: bool,
	pub(crate) max_entries: usize,
	pub(crate) read_error: Option<SharedString>,
}

/// Which file the inline preview reads: a copied file by `fileId` or a linked file by `relPath`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PreviewTarget {
	FileId(SharedString),
	RelPath(SharedString),
}

/// Inline preview data returned by `tree_file_preview`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FilePreviewData {
	Markdown { name: SharedString, text: String },
	Text { name: SharedString, text: String },
	Pdf { name: SharedString, page_count: usize, aspect: f32 },
	Binary { name: SharedString, reason: SharedString },
}

/// One passage match returned by searching inside a space's indexed files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchFilesHit {
	pub(crate) file_id: SharedString,
	pub(crate) file_name: SharedString,
	pub(crate) range: SharedString,
	pub(crate) excerpt: SharedString,
}

/// Result of searching inside a space's indexed files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchFilesResult {
	pub(crate) query: SharedString,
	pub(crate) summary: SharedString,
	pub(crate) hits: Vec<SearchFilesHit>,
}

pub(crate) fn parse_space_files(
	record: &Json,
	folder_status: FolderStatus,
	shortcuts_dir: Option<SharedString>,
	coverage: HashMap<SharedString, FileCoverage>,
	work: HashMap<SharedString, FileWork>,
	waiting_proposal: Option<WaitingFilesProposal>,
) -> SpaceFilesData {
	let files = record["files"].items().iter().map(parse_space_file).collect();
	let removed_files = record["removedFiles"]
		.items()
		.iter()
		.filter_map(|item| {
			let id = item["id"].as_str().filter(|s| !s.is_empty())?;
			Some(RemovedFile { id: id.to_owned().into(), name: item["name"].str_or_empty().to_owned().into(), at: item["at"].str_or_empty().to_owned() })
		})
		.collect();
	SpaceFilesData {
		space_id: record["id"].str_or_empty().to_owned().into(),
		space_name: record["name"].str_or_empty().to_owned().into(),
		linked_folder: record["linkedFolder"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
		folder_status,
		shortcuts_dir,
		files,
		removed_files,
		coverage,
		work,
		waiting_proposal,
	}
}

pub(crate) fn parse_space_file(file: &Json) -> SpaceFile {
	SpaceFile {
		id: file["id"].str_or_empty().to_owned().into(),
		name: file["name"].str_or_empty().to_owned().into(),
		path: file["path"].str_or_empty().to_owned().into(),
		origin: FileOrigin::parse(file["origin"].str_or_empty()),
		kind: FileKind::of(file).unwrap_or(FileKind::Study),
		status: FileStatus::of(file).unwrap_or(FileStatus::Pending),
		error: file["error"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
		added_at: file["addedAt"].str_or_empty().to_owned(),
		found_by_scan: file["foundByScan"].as_bool() == Some(true),
		sorted_as_info: file["sortedAsInfo"].as_bool() == Some(true),
		transcript_id: file["transcriptId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
		pdf_id: file["pdfId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
		facts_skipped: file["factsSkipped"].as_bool() == Some(true),
		raw: file.clone(),
	}
}

pub(crate) fn parse_folder_status(json: &Json) -> FolderStatus {
	let skipped = json["skipped"].as_obj().and_then(|obj| {
		let count = obj.get("count").and_then(Json::as_f64).unwrap_or(0.0) as usize;
		(count > 0).then(|| SkippedFiles {
			count,
			examples: obj.get("examples").map(|arr| arr.items().iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
			google: obj.get("google").and_then(Json::as_f64).unwrap_or(0.0) as usize,
		})
	});
	FolderStatus {
		problem: json["problem"].as_str().and_then(FolderProblem::parse),
		checked_at: json["checkedAt"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
		settling: json["settling"].as_f64().unwrap_or(0.0) as usize,
		skipped,
	}
}

pub(crate) fn parse_progress_files(payload: &Json) -> (HashMap<SharedString, FileCoverage>, HashMap<SharedString, FileWork>) {
	let mut coverage = HashMap::new();
	for item in payload["files"].items() {
		let Some(id) = item["fileId"].as_str().or_else(|| item["id"].as_str()).filter(|s| !s.is_empty()) else {
			continue;
		};
		coverage.insert(
			SharedString::from(id.to_owned()),
			FileCoverage {
				facts: item["facts"].as_f64().unwrap_or(0.0) as usize,
				in_lessons: item["inLessons"].as_f64().unwrap_or(0.0) as usize,
			},
		);
	}
	let mut work = HashMap::new();
	for item in payload["fileWork"].items() {
		let Some(id) = item["fileId"].as_str().filter(|s| !s.is_empty()) else { continue };
		let done = item["problems"]["done"].as_f64().map(|n| n as u32);
		let total = item["problems"]["total"].as_f64().map(|n| n as u32);
		if let (Some(done), Some(total)) = (done, total) {
			work.insert(
				SharedString::from(id.to_owned()),
				FileWork {
					problems: Count { done, total },
					lesson_id: item["lessonId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
				},
			);
		}
	}
	(coverage, work)
}

pub(crate) fn parse_waiting_files_proposal(listed: &Json, space_id: &str) -> Option<WaitingFilesProposal> {
	let prop = listed["proposals"].items().iter().find(|p| p["kind"].as_str() == Some("files") && p["spaceId"].as_str() == Some(space_id))?;
	let files: Vec<WaitingFileProposal> = prop["files"]
		.items()
		.iter()
		.filter_map(|f| {
			let id = f["id"].as_str().filter(|s| !s.is_empty())?;
			Some(WaitingFileProposal {
				id: id.to_owned().into(),
				name: f["name"].str_or_empty().to_owned().into(),
				size_label: f["sizeLabel"].str_or_empty().to_owned().into(),
			})
		})
		.collect();
	(!files.is_empty()).then(|| WaitingFilesProposal { title: prop["title"].str_or_empty().to_owned().into(), files })
}

pub(crate) fn parse_space_tree(json: &Json) -> SpaceTreeData {
	SpaceTreeData {
		linked_root: json["linkedRoot"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
		tree: json["tree"].items().iter().filter_map(parse_tree_node).collect(),
		copied_files: json["copiedFiles"].items().iter().filter_map(parse_tree_node).collect(),
		truncated: json["truncated"].as_bool() == Some(true),
		max_entries: json["maxEntries"].as_f64().unwrap_or(0.0) as usize,
		read_error: json["readError"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
	}
}

fn parse_tree_node(json: &Json) -> Option<TreeNode> {
	match json["kind"].as_str()? {
		"dir" => Some(TreeNode::Dir(TreeDirNode {
			name: json["name"].str_or_empty().to_owned().into(),
			rel_path: json["relPath"].str_or_empty().to_owned().into(),
			children: json["children"].items().iter().filter_map(parse_tree_node).collect(),
		})),
		"file" => Some(TreeNode::File(TreeFileNode {
			name: json["name"].str_or_empty().to_owned().into(),
			rel_path: json["relPath"].str_or_empty().to_owned().into(),
			full_path: json["fullPath"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
			size: json["size"].as_f64().unwrap_or(0.0) as u64,
			supported: json["supported"].as_bool() == Some(true),
			copied: json["copied"].as_bool() == Some(true),
			file_id: json["fileId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_owned().into()),
			space_kind: json["spaceKind"].as_str().and_then(FileKind::parse),
			status: FileStatus::of(&gs_json::json!({ "status": json["status"].clone() })),
		})),
		_ => None,
	}
}

pub(crate) fn parse_file_preview(json: &Json) -> FilePreviewData {
	let name: SharedString = json["name"].str_or_empty().to_owned().into();
	match json["kind"].as_str().unwrap_or("binary") {
		"markdown" => FilePreviewData::Markdown { name, text: json["text"].str_or_empty().to_owned() },
		"text" => FilePreviewData::Text { name, text: json["text"].str_or_empty().to_owned() },
		"pdf" => FilePreviewData::Pdf {
			name,
			page_count: json["pageCount"].as_f64().unwrap_or(1.0).max(1.0) as usize,
			aspect: (json["aspect"].as_f64().unwrap_or(0.77) as f32).clamp(0.4, 2.5),
		},
		_ => FilePreviewData::Binary { name, reason: json["reason"].as_str().unwrap_or("Preview is unavailable for this file.").to_owned().into() },
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn parses_space_tree_preview_and_progress_payloads() {
		let tree_json = json!({
			"linkedRoot": "/Users/me/Course",
			"tree": [{
				"kind": "dir",
				"name": "Week 1",
				"relPath": "Week 1",
				"children": [{
					"kind": "file",
					"name": "notes.md",
					"relPath": "Week 1/notes.md",
					"size": 1024,
					"supported": true,
					"fileId": "f_1",
					"spaceKind": "study",
					"status": "ready"
				}]
			}],
			"copiedFiles": [{
				"kind": "file",
				"name": "syllabus.pdf",
				"relPath": "syllabus.pdf",
				"fullPath": "/data/syllabus.pdf",
				"size": 20480,
				"supported": true,
				"copied": true,
				"fileId": "f_2",
				"spaceKind": "info",
				"status": "ready"
			}],
			"truncated": false,
			"maxEntries": 1500
		});
		let tree = parse_space_tree(&tree_json);
		assert_eq!(tree.linked_root.as_deref(), Some("/Users/me/Course"));
		assert_eq!(tree.tree.len(), 1);
		assert_eq!(tree.copied_files.len(), 1);

		let preview = parse_file_preview(&json!({ "kind": "pdf", "name": "lec1.pdf", "pageCount": 4, "aspect": 0.77 }));
		assert_eq!(preview, FilePreviewData::Pdf { name: "lec1.pdf".into(), page_count: 4, aspect: 0.77 });

		let progress = json!({
			"files": [{ "fileId": "f_1", "facts": 12, "inLessons": 8 }],
			"fileWork": [{ "fileId": "f_2", "problems": { "done": 2, "total": 5 }, "lessonId": "chat_hw" }]
		});
		let (cov, work) = parse_progress_files(&progress);
		assert_eq!(cov.get(&SharedString::from("f_1")), Some(&FileCoverage { facts: 12, in_lessons: 8 }));
		assert_eq!(work.get(&SharedString::from("f_2")), Some(&FileWork { problems: Count { done: 2, total: 5 }, lesson_id: Some("chat_hw".into()) }));
	}
}
