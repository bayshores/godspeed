//! Pure logic for the Space Files tab: grouping via `gs_core::spaces::file_groups`, picking files
//! to study, confirmation copy, linked-folder status lines, and recent changes.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_base::time;
use gs_core::contracts::space::{MAX_LINKED_FILES, SPEECH_TOOL_INSTALL};
use gs_core::spaces::file_groups::{FileGroup, file_groups};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::linked_folder::{folder_name, is_google_drive_folder};
use gs_core::spaces::new_files::{is_recent, is_recent_change};
use gs_json::Json;
pub(crate) use gs_services::turns::files_lesson::MAX_LESSON_FILES;

use crate::derive::home::weekday;
use crate::records::files::{FileCoverage, FileOrigin, FolderProblem, FolderStatus, RemovedFile, SkippedFiles, SpaceFile};

/// Why a row no longer picks once the lesson's file limit is reached.
pub(crate) const FULL_LINE: &str = "A lesson takes 8 files at most.";

/// How many recent changes show before "Show N more".
pub(crate) const FIRST_RECENT_SHOWN: usize = 8;
/// How many new files show in the pinned top "New files" card before "Show N more".
pub(crate) const FIRST_NEW_SHOWN: usize = 6;

/// Saved pane width keys in `view_state`.
pub(crate) const SPLIT_WIDTH_KEY: &str = "files-split";
pub(crate) const DRAWER_WIDTH_KEY: &str = "file-tree";

/// Which layout the Files tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FilesViewMode {
	#[default]
	Groups,
	Folders,
}

/// How a file row is picked in the Files tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowPick {
	Picked,
	Held,
	Free,
}

/// What a file row shows after its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileRowState {
	Coverage { facts: usize, in_lessons: usize },
	Building,
	Waiting(&'static str),
	Failed { label: &'static str, install: Option<&'static str> },
	Transcript(&'static str),
	None,
}

/// A file-tab change that asks the learner to confirm first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FileConfirm {
	Unlink,
	Remove(SpaceFile),
	MoveToInfo(SpaceFile),
	TrashTree { name: SharedString, rel_path: SharedString, is_dir: bool, supported: bool },
}

/// Words for a confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfirmCopy {
	pub(crate) title: SharedString,
	pub(crate) body: SharedString,
	pub(crate) action: SharedString,
	pub(crate) danger: bool,
}

/// One grouped entry after pairing a `.tex` source with its PDF.
#[derive(Clone, Debug)]
pub(crate) struct EntryRow {
	pub(crate) file: SpaceFile,
	pub(crate) ext: SharedString,
	pub(crate) has_tex_source: bool,
}

/// One grouped item ready to draw.
#[derive(Clone, Debug)]
pub(crate) struct ShownItem {
	pub(crate) key: SharedString,
	pub(crate) label: Option<SharedString>,
	pub(crate) date: Option<String>,
	pub(crate) rows: Vec<EntryRow>,
}

/// One file group ready to draw (filtered when Find has text).
#[derive(Clone, Debug)]
pub(crate) struct ShownGroup {
	pub(crate) key: SharedString,
	pub(crate) label: SharedString,
	pub(crate) count: usize,
	pub(crate) items: Vec<ShownItem>,
}

/// One recent addition or removal for the Recent changes card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentChange {
	pub(crate) removed: bool,
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) at: String,
}

/// The computer's file browser by name, for "Show in ..." labels.
pub(crate) fn file_browser_name() -> &'static str {
	if cfg!(target_os = "macos") {
		"Finder"
	} else if cfg!(target_os = "windows") {
		"File Explorer"
	} else {
		"Files"
	}
}

/// A file row's display state from its pipeline status and coverage.
pub(crate) fn file_state(file: &SpaceFile, coverage: Option<FileCoverage>) -> FileRowState {
	match file.status {
		FileStatus::Extracting => FileRowState::Building,
		FileStatus::Pending => {
			if file.kind == FileKind::Study {
				FileRowState::Waiting(if file.approved_for_facts { "Queued for facts" } else { "Reading file..." })
			} else {
				FileRowState::None
			}
		}
		FileStatus::WaitingApproval => if file.kind == FileKind::Study { FileRowState::Waiting("Needs review") } else { FileRowState::None },
		FileStatus::Failed => FileRowState::Failed { label: "Failed", install: None },
		FileStatus::NeedsWhisper => FileRowState::Failed { label: "Needs a speech tool", install: Some(SPEECH_TOOL_INSTALL) },
		FileStatus::Ready => {
			if file.transcript_id.is_some() {
				return FileRowState::Transcript("Uses its transcript");
			}
			if file.kind == FileKind::Study && file.facts_skipped {
				return FileRowState::Transcript("Searchable");
			}
			if file.kind != FileKind::Study {
				return FileRowState::None;
			}
			match coverage {
				Some(cov) => FileRowState::Coverage { facts: cov.facts, in_lessons: cov.in_lessons },
				None => FileRowState::None,
			}
		}
	}
}

pub(crate) fn can_build_facts(file: &SpaceFile) -> bool {
	crate::records::files::can_build_facts_of(file.kind, file.status, file.facts_skipped)
}

pub(crate) fn can_retry(file: &SpaceFile) -> bool {
	file.status == FileStatus::Pending
}

pub(crate) fn can_remove(file: &SpaceFile) -> bool {
	file.origin == FileOrigin::Copied
}

pub(crate) fn studied_fill(facts: usize, in_lessons: usize) -> f32 {
	if facts == 0 { 0.0 } else { (in_lessons as f32 / facts as f32).clamp(0.0, 1.0) }
}

pub(crate) fn kind_title(kind: FileKind) -> &'static str {
	match kind {
		FileKind::Study => "Study material",
		FileKind::Info => "Space info",
	}
}

/// Uppercase extension badge ("PDF", "MD"), or empty when there is no short extension.
pub(crate) fn file_type(name: &str) -> String {
	let Some(ext) = name.rsplit_once('.').map(|(_, ext)| ext) else { return String::new() };
	if (1..=4).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
		ext.to_ascii_uppercase()
	} else {
		String::new()
	}
}

/// Extension badge label for file rows ("PDF", "MD", or "FILE" when none).
pub(crate) fn file_badge_label(name: &str) -> SharedString {
	let ext = file_type(name);
	if ext.is_empty() { SharedString::from("FILE") } else { SharedString::from(ext) }
}

/// "27 study material, 19 space info"; a kind with none is left out.
pub(crate) fn files_summary(files: &[SpaceFile]) -> String {
	let info = files.iter().filter(|f| f.kind == FileKind::Info).count();
	let study = files.len().saturating_sub(info);
	let mut parts = Vec::new();
	if study > 0 {
		parts.push(format!("{study} study material"));
	}
	if info > 0 {
		parts.push(format!("{info} space info"));
	}
	parts.join(", ")
}

/// Groups `files` using `gs_core::spaces::file_groups`, pairs `.tex` sources onto their PDF rows,
/// and filters entries by `query` (case-insensitive substring match).
pub(crate) fn grouped_and_filtered(files: &[SpaceFile], query: &str) -> Vec<ShownGroup> {
	let raw: Vec<Json> = files.iter().map(|f| f.raw.clone()).collect();
	let by_id: HashMap<&str, &SpaceFile> = files.iter().map(|f| (f.id.as_ref(), f)).collect();
	let q = query.trim().to_lowercase();
	file_groups(&raw)
		.into_iter()
		.filter_map(|group: FileGroup<'_>| {
			let items: Vec<ShownItem> = group
				.items
				.into_iter()
				.filter_map(|item| {
					let item_files: Vec<&SpaceFile> = item.files.iter().filter_map(|f| by_id.get(f["id"].str_or_empty()).copied()).collect();
					if !q.is_empty() && !item_files.iter().any(|f| f.name.to_lowercase().contains(&q)) {
						return None;
					}
					let rows = pair_entry_rows(&item_files);
					(!rows.is_empty()).then(|| ShownItem { key: item.key.into(), label: item.label.map(SharedString::from), date: item.date, rows })
				})
				.collect();
			let count: usize = items.iter().map(|i| i.rows.len()).sum();
			(!items.is_empty()).then(|| ShownGroup { key: group.key.into(), label: group.label.into(), count, items })
		})
		.collect()
}

fn pair_entry_rows(files: &[&SpaceFile]) -> Vec<EntryRow> {
	let mut out = Vec::with_capacity(files.len());
	let mut skip_next = false;
	for (idx, file) in files.iter().enumerate() {
		if skip_next {
			skip_next = false;
			continue;
		}
		let has_tex_source = files.get(idx + 1).is_some_and(|next| next.pdf_id.as_ref() == Some(&file.id));
		if has_tex_source {
			skip_next = true;
		}
		out.push(EntryRow { ext: file_badge_label(&file.name), file: (*file).clone(), has_tex_source });
	}
	out
}

/// Selection state for `file_id` given the currently `picked` ids (capped at `MAX_LESSON_FILES`).
pub(crate) fn pick_of(picked: &[SharedString], file_id: &SharedString) -> RowPick {
	if picked.contains(file_id) {
		RowPick::Picked
	} else if picked.len() >= MAX_LESSON_FILES {
		RowPick::Held
	} else {
		RowPick::Free
	}
}

/// Toggles `file_id` in click order while staying within `MAX_LESSON_FILES`.
pub(crate) fn toggle_pick(picked: &[SharedString], file_id: &SharedString) -> Vec<SharedString> {
	if picked.contains(file_id) {
		return picked.iter().filter(|id| *id != file_id).cloned().collect();
	}
	let mut next = picked.to_vec();
	if next.len() < MAX_LESSON_FILES {
		next.push(file_id.clone());
	}
	next
}

/// Drops any picked file id no longer listed in the space's visible groups.
pub(crate) fn keep_listed(picked: &[SharedString], listed: &HashSet<SharedString>) -> Vec<SharedString> {
	picked.iter().filter(|id| listed.contains(*id)).cloned().collect()
}

/// The PickedBar line: picked file names in click order.
pub(crate) fn picked_names(picked: &[SharedString], files: &[SpaceFile]) -> String {
	let names: HashMap<&str, &str> = files.iter().map(|f| (f.id.as_ref(), f.name.as_ref())).collect();
	picked.iter().map(|id| names.get(id.as_ref()).copied().unwrap_or(id.as_ref())).collect::<Vec<_>>().join(", ")
}

/// Line handing a name search to the teacher with control characters stripped.
pub(crate) fn ask_inside_line(query: &str) -> String {
	let clean: String = query.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect();
	format!("Find \"{}\" in my files", clean.trim())
}

/// Confirmation dialog copy for Unlink, Remove, Move to Space info, and Move to Trash.
pub(crate) fn confirm_copy(change: &FileConfirm, space_name: &str, files: &[SpaceFile], coverage: &HashMap<SharedString, FileCoverage>) -> ConfirmCopy {
	let known = !coverage.is_empty();
	let facts_of = |list: &[&SpaceFile]| -> Option<usize> { known.then(|| list.iter().map(|f| coverage.get(&f.id).map_or(0, |c| c.facts)).sum()) };
	let with_facts = |facts: Option<usize>, from: &str| match facts {
		Some(0) => String::new(),
		None => format!(", along with the facts built from {from}"),
		Some(1) => format!(", along with the 1 fact built from {from}"),
		Some(n) => format!(", along with the {n} facts built from {from}"),
	};
	match change {
		FileConfirm::Unlink => {
			let linked: Vec<&SpaceFile> = files.iter().filter(|f| f.origin == FileOrigin::Linked).collect();
			let leave = if linked.is_empty() {
				String::new()
			} else {
				let noun = if linked.len() == 1 { "file leaves" } else { "files leave" };
				format!("Its {} {noun} {space_name}{}. ", linked.len(), with_facts(facts_of(&linked), "them"))
			};
			let note = "To switch to another folder, use Pick folder again instead. It keeps the facts of files that are also in the new folder.";
			ConfirmCopy {
				title: "Unlink this folder?".into(),
				body: format!("{leave}The folder on your computer is not touched. This cannot be undone. {note}").into(),
				action: "Unlink".into(),
				danger: true,
			}
		}
		FileConfirm::Remove(file) => {
			if let Some(source) = files.iter().find(|f| f.pdf_id.as_ref() == Some(&file.id)) {
				let what = if file.kind == FileKind::Study { with_facts(facts_of(&[file]), "them") } else { String::new() };
				return ConfirmCopy {
					title: "Remove 2 files?".into(),
					body: format!("{} and {} leave {space_name}{what}. Your original files are not touched. This cannot be undone.", file.name, source.name).into(),
					action: "Remove files".into(),
					danger: true,
				};
			}
			let what = if file.kind == FileKind::Study { with_facts(facts_of(&[file]), "it") } else { String::new() };
			ConfirmCopy {
				title: format!("Remove {}?", file.name).into(),
				body: format!("It leaves {space_name}{what}. Your original file is not touched. This cannot be undone.").into(),
				action: "Remove file".into(),
				danger: true,
			}
		}
		FileConfirm::MoveToInfo(file) => {
			let facts = known.then(|| coverage.get(&file.id).map_or(0, |c| c.facts));
			let leave = match facts {
				Some(0) => String::new(),
				None => "Its facts leave the graph. ".to_owned(),
				Some(1) => "Its 1 fact leaves the graph. ".to_owned(),
				Some(n) => format!("Its {n} facts leave the graph. "),
			};
			ConfirmCopy {
				title: "Move to Space info?".into(),
				body: format!("{leave}The teacher can still read it.").into(),
				action: "Move file".into(),
				danger: false,
			}
		}
		FileConfirm::TrashTree { name, is_dir, supported, .. } => {
			let body = if *is_dir {
				"This folder and everything inside it move to your Trash, and any tracked study files inside leave this space. You can restore them from Trash later.".to_owned()
			} else if *supported {
				"This file moves to your Trash and leaves this space along with its facts. You can restore it from Trash later.".to_owned()
			} else {
				"This file moves to your Trash. You can restore it from Trash later.".to_owned()
			};
			ConfirmCopy { title: format!("Move {name} to Trash?").into(), body: body.into(), action: "Move to Trash".into(), danger: true }
		}
	}
}

/// Explanation shown in the Linked folder popover when a folder has a problem.
pub(crate) fn problem_line(problem: FolderProblem) -> String {
	match problem {
		FolderProblem::Missing => "Can't find this folder. It may have been moved, renamed or on a drive that isn't plugged in. Its files and facts are kept.".to_owned(),
		FolderProblem::NotResponding => "This folder isn't answering right now, so nothing is removed. If it's on Google Drive, make sure Drive is open and not paused.".to_owned(),
		FolderProblem::Empty => "This folder shows no files right now, so nothing is removed. If you emptied it on purpose, unlink it.".to_owned(),
		FolderProblem::TooManyFiles => format!("Only the first {MAX_LINKED_FILES} files were added. Link a smaller folder to choose which ones."),
	}
}

/// Live status line below the Files summary ("Watching CSE 21, checked just now") and warning flag.
pub(crate) fn folder_status_line(folder: &str, status: &FolderStatus, now_ms: i64) -> (String, bool) {
	let drive = is_google_drive_folder(folder);
	match status.problem {
		Some(FolderProblem::Missing) => return (if drive { "Can't find this folder. Is Google Drive open?" } else { "Can't find this folder" }.to_owned(), true),
		Some(FolderProblem::NotResponding) => {
			return (if drive { "Google Drive isn't responding. It may be paused or offline. Your files stay." } else { "This folder isn't responding. Your files stay." }.to_owned(), true);
		}
		Some(FolderProblem::Empty) => return (if drive { "Google Drive is starting, waiting to check" } else { "This folder looks empty, waiting to check" }.to_owned(), true),
		Some(FolderProblem::TooManyFiles) | None => {}
	}
	if status.settling > 0 {
		let n = status.settling;
		let noun = if n == 1 { "file" } else { "files" };
		let verb = if drive { "downloading" } else { "being saved" };
		return (format!("{n} {noun} still {verb}"), false);
	}
	let mut parts = vec![format!("Watching {}{}", folder_name(folder), if drive { " on Google Drive" } else { "" })];
	if let Some(skipped) = &status.skipped
		&& skipped.count > 0
	{
		parts.push(format!("{} can't be read", skipped.count));
	}
	if let Some(at) = status.checked_at.as_deref()
		&& let Some(ago) = checked_ago(at, now_ms)
	{
		parts.push(format!("checked {ago}"));
	}
	(parts.join(", "), false)
}

/// Lines explaining skipped files inside a linked folder.
pub(crate) fn skipped_lines(skipped: Option<&SkippedFiles>) -> Vec<String> {
	let Some(skipped) = skipped.filter(|s| s.count > 0) else { return Vec::new() };
	let more = skipped.count.saturating_sub(skipped.examples.len());
	let names = if more > 0 {
		format!("{} and {more} more", skipped.examples.join(", "))
	} else if skipped.examples.len() > 1 {
		let last = &skipped.examples[skipped.examples.len() - 1];
		format!("{} and {last}", skipped.examples[..skipped.examples.len() - 1].join(", "))
	} else {
		skipped.examples.join("")
	};
	let mut lines = vec![format!("{} {} be read: {names}.", skipped.count, if skipped.count == 1 { "file here can't" } else { "files here can't" })];
	if skipped.google > 0 {
		lines.push("Google Docs need saving as PDF or Word to be read.".to_owned());
	}
	lines
}

fn checked_ago(at: &str, now_ms: i64) -> Option<String> {
	let at_ms = time::parse_date(at)?;
	let minutes = ((now_ms - at_ms) / 60_000).max(0);
	Some(if minutes < 1 {
		"just now".to_owned()
	} else if minutes < 60 {
		format!("{minutes} {} ago", if minutes == 1 { "minute" } else { "minutes" })
	} else {
		let hours = minutes / 60;
		format!("{hours} {} ago", if hours == 1 { "hour" } else { "hours" })
	})
}

/// True when a file arrived via a later linked-folder scan in the last few days.
pub(crate) fn is_new_folder_file(file: &SpaceFile, now_ms: i64) -> bool {
	file.found_by_scan && is_recent(Some(&file.added_at), now_ms)
}

/// "3 new since Tue", or `None` when no recent scan additions exist.
pub(crate) fn new_since(files: &[SpaceFile], now_ms: i64) -> Option<String> {
	let fresh: Vec<i64> = files.iter().filter(|f| is_new_folder_file(f, now_ms)).filter_map(|f| time::parse_date(&f.added_at)).collect();
	let oldest = fresh.iter().copied().min()?;
	let day = weekday(oldest).get(..3).unwrap_or("day");
	Some(format!("{} new since {day}", fresh.len()))
}

/// "2 removed", or `None` when none left lately.
pub(crate) fn removed_lately(removed: &[RemovedFile], now_ms: i64) -> Option<String> {
	let count = removed.iter().filter(|r| is_recent(Some(&r.at), now_ms)).count();
	(count > 0).then(|| format!("{count} removed"))
}

/// Newly arrived or waiting-for-review files for the pinned top "New files" sheet, sorted with
/// waiting-review files first, then newest additions first.
pub(crate) fn new_files_list(files: &[SpaceFile], dismissed_at: Option<&str>, now_ms: i64) -> Vec<EntryRow> {
	let pdf_ids: HashSet<&str> = files.iter().map(|f| f.id.as_ref()).collect();
	let has_tex: HashSet<&str> = files.iter().filter_map(|f| f.pdf_id.as_deref()).collect();
	let mut picked: Vec<&SpaceFile> = files
		.iter()
		.filter(|f| {
			// Skip paired .tex sources whose PDF is in this space (shown as ".tex" on the PDF row).
			if let Some(pid) = f.pdf_id.as_deref()
				&& pdf_ids.contains(pid)
			{
				return false;
			}
			let needs_review = f.kind == FileKind::Study && f.status == FileStatus::WaitingApproval;
			if needs_review {
				return true;
			}
			let fresh = (f.found_by_scan || f.origin == FileOrigin::Copied) && is_recent(Some(&f.added_at), now_ms);
			if !fresh {
				return false;
			}
			dismissed_at.is_none_or(|cut| f.added_at.as_str() > cut)
		})
		.collect();
	picked.sort_by(|a, b| {
		let rank = |f: &SpaceFile| match (f.kind, f.status) {
			(FileKind::Study, FileStatus::WaitingApproval) => 0u8,
			(FileKind::Study, FileStatus::Pending | FileStatus::Extracting) => 1u8,
			_ => 2u8,
		};
		rank(a).cmp(&rank(b)).then_with(|| b.added_at.cmp(&a.added_at)).then_with(|| a.name.cmp(&b.name))
	});
	picked
		.into_iter()
		.map(|f| EntryRow { ext: file_badge_label(&f.name), has_tex_source: has_tex.contains(f.id.as_ref()), file: f.clone() })
		.collect()
}

/// Files added or removed within the recent-change window: Added always before Removed, newest
/// first within each group so Google Drive removals never hide new additions.
pub(crate) fn recent_changes(files: &[SpaceFile], removed: &[RemovedFile], now_ms: i64) -> Vec<RecentChange> {
	let mut out: Vec<RecentChange> = files
		.iter()
		.filter(|f| (f.found_by_scan || f.origin == FileOrigin::Copied) && is_recent_change(&f.added_at, now_ms))
		.map(|f| RecentChange { removed: false, id: f.id.clone(), name: f.name.clone(), at: f.added_at.clone() })
		.collect();
	out.extend(removed.iter().filter(|r| is_recent_change(&r.at, now_ms)).map(|r| RecentChange { removed: true, id: r.id.clone(), name: r.name.clone(), at: r.at.clone() }));
	out.sort_by(|a, b| a.removed.cmp(&b.removed).then_with(|| b.at.cmp(&a.at)).then_with(|| a.name.cmp(&b.name)));
	out
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::files::parse_space_file;

	fn sample_file(id: &str, name: &str, kind: &str, origin: &str) -> SpaceFile {
		parse_space_file(&json!({
			"id": id,
			"name": name,
			"path": name,
			"kind": kind,
			"origin": origin,
			"status": "ready",
			"addedAt": "2026-11-28T10:00:00.000Z"
		}))
	}

	#[test]
	fn pick_cap_and_names_keep_click_order() {
		let files: Vec<SpaceFile> = (1..=10).map(|n| sample_file(&format!("f_{n}"), &format!("Lecture {n}.pdf"), "study", "copied")).collect();
		let mut picked: Vec<SharedString> = Vec::new();
		for f in &files {
			picked = toggle_pick(&picked, &f.id);
		}
		assert_eq!(picked.len(), MAX_LESSON_FILES);
		assert_eq!(picked_names(&picked[..2], &files), "Lecture 1.pdf, Lecture 2.pdf");
		picked = toggle_pick(&picked, &SharedString::from("f_2"));
		assert_eq!(picked.len(), MAX_LESSON_FILES - 1);
	}

	#[test]
	fn confirm_copy_counts_facts_and_pairs_tex_sources() {
		let pdf = sample_file("f_pdf", "HW 1.pdf", "study", "copied");
		let mut tex = sample_file("f_tex", "HW 1.tex", "study", "copied");
		tex.pdf_id = Some("f_pdf".into());
		let cov = HashMap::from([(SharedString::from("f_pdf"), FileCoverage { facts: 6, in_lessons: 2 })]);
		let remove = confirm_copy(&FileConfirm::Remove(pdf.clone()), "Prob", &[pdf.clone(), tex], &cov);
		assert_eq!(remove.title.as_ref(), "Remove 2 files?");
		assert!(remove.body.contains("6 facts"));
		let mv = confirm_copy(&FileConfirm::MoveToInfo(pdf), "Prob", &[], &cov);
		assert!(!mv.danger);
		assert!(mv.body.contains("Its 6 facts leave the graph."));
	}

	#[test]
	fn file_state_distinguishes_reading_queued_needs_review_and_searchable() {
		let reading = parse_space_file(&json!({ "id": "f1", "name": "a.pdf", "path": "a.pdf", "kind": "study", "origin": "linked", "status": "pending", "addedAt": "2026-12-04T10:00:00Z" }));
		assert_eq!(file_state(&reading, None), FileRowState::Waiting("Reading file..."));

		let queued = parse_space_file(&json!({ "id": "f2", "name": "b.pdf", "path": "b.pdf", "kind": "study", "origin": "linked", "status": "pending", "approvedForFacts": true, "addedAt": "2026-12-04T10:00:00Z" }));
		assert_eq!(file_state(&queued, None), FileRowState::Waiting("Queued for facts"));

		let review = parse_space_file(&json!({ "id": "f3", "name": "c.pdf", "path": "c.pdf", "kind": "study", "origin": "linked", "status": "waiting-approval", "addedAt": "2026-12-04T10:00:00Z" }));
		assert_eq!(file_state(&review, None), FileRowState::Waiting("Needs review"));

		let searchable = parse_space_file(&json!({ "id": "f4", "name": "d.pdf", "path": "d.pdf", "kind": "study", "origin": "linked", "status": "ready", "factsSkipped": true, "addedAt": "2026-12-04T10:00:00Z" }));
		assert_eq!(file_state(&searchable, None), FileRowState::Transcript("Searchable"));
	}

	#[test]
	fn recent_changes_always_puts_added_before_removed() {
		let now = time::parse_date("2026-12-05T12:00:00Z").unwrap();
		let added = parse_space_file(&json!({ "id": "f_new", "name": "Day 28 Trees.pdf", "path": "Day 28 Trees.pdf", "kind": "study", "origin": "linked", "status": "ready", "foundByScan": true, "addedAt": "2026-12-04T10:00:00Z" }));
		let removed = vec![RemovedFile { id: "f_rm".into(), name: "Old Rename.pdf".into(), at: "2026-12-05T11:00:00Z".into() }];
		let list = recent_changes(&[added], &removed, now);
		assert_eq!(list.len(), 2);
		assert!(!list[0].removed && list[0].id.as_ref() == "f_new");
		assert!(list[1].removed && list[1].id.as_ref() == "f_rm");
	}

	#[test]
	fn new_files_list_orders_waiting_review_first_and_respects_dismiss() {
		let now = time::parse_date("2026-12-05T12:00:00Z").unwrap();
		let ready_new = parse_space_file(&json!({ "id": "f_ready", "name": "Notes.pdf", "path": "Notes.pdf", "kind": "study", "origin": "linked", "status": "ready", "factsSkipped": true, "foundByScan": true, "addedAt": "2026-12-05T11:00:00Z" }));
		let waiting = parse_space_file(&json!({ "id": "f_wait", "name": "Graphs.pdf", "path": "Graphs.pdf", "kind": "study", "origin": "linked", "status": "waiting-approval", "foundByScan": true, "addedAt": "2026-12-04T09:00:00Z" }));
		let list = new_files_list(&[ready_new.clone(), waiting.clone()], None, now);
		let ids: Vec<&str> = list.iter().map(|r| r.file.id.as_ref()).collect();
		assert_eq!(ids, ["f_wait", "f_ready"]);

		// Dismissing hides already-ready files up to that timestamp, while waiting-review files stay visible.
		let after_dismiss = new_files_list(&[ready_new, waiting], Some("2026-12-05T11:00:00Z"), now);
		let ids_after: Vec<&str> = after_dismiss.iter().map(|r| r.file.id.as_ref()).collect();
		assert_eq!(ids_after, ["f_wait"]);
	}
}
