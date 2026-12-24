//! Pure multi-space file-sync overview rules. Classifies each open space (linked folder, manual
//! uploads, or no files) and computes which files or spaces need the learner's attention.

use gs_base::time::{DAY_MS, parse_date};
use gs_json::Json;

use crate::contracts::space::{GOOGLE_DOCS_HINT, is_space_color, is_upcoming};
use crate::spaces::file_state::{FileKind, FileStatus};
use crate::spaces::today_note::local_day;
use crate::spaces::work_weight::file_size_label;
use crate::study::progress::days_between;

/// Upcoming deadline window (days) in which a manual-upload space nudges if stale.
const MANUAL_DEADLINE_WINDOW_DAYS: i64 = 5;
/// Days since last upload before a manual space nudges ahead of a deadline.
const MANUAL_DEADLINE_STALE_DAYS: i64 = 7;
/// Days since last upload before an active manual space (3+ files) shows a quiet stale note.
const MANUAL_QUIET_STALE_DAYS: i64 = 14;
/// Minimum files in a manual space before quiet staleness applies without an upcoming deadline.
const MANUAL_QUIET_MIN_FILES: usize = 3;
/// How long "Up to date" snoozes manual-upload reminders for a space.
pub const MANUAL_SNOOZE_DAYS: i64 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceSyncMode {
	LinkedFolder,
	ManualUploads,
	NoFiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncItemKind {
	FailedRead,
	WaitingApproval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncFileItem {
	pub file_id: String,
	pub name: String,
	pub kind: SyncItemKind,
	pub error: Option<String>,
	pub estimated_tokens: u64,
	pub size_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManualReminder {
	BeforeDeadline {
		deadline_name: String,
		days_until: i64,
		days_since_upload: i64,
	},
	Stale {
		days_since_upload: i64,
	},
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceSyncStatus {
	pub space_id: String,
	pub space_name: String,
	/// 0-based space color index (0..=7, stored as 1..=8 in space records).
	pub color_index: usize,
	pub mode: SpaceSyncMode,
	pub linked_folder: Option<String>,
	pub folder_problem: Option<String>,
	pub items: Vec<SyncFileItem>,
	/// Names the files of a linked folder that can't be read, when it holds any. They wait for
	/// nothing, so they never count as attention.
	pub unreadable_line: Option<String>,
	/// Files godspeed is still reading. They need nothing from the learner.
	pub reading: usize,
	pub manual_reminder: Option<ManualReminder>,
	pub muted: bool,
	pub snoozed: bool,
}

impl SpaceSyncStatus {
	/// Number of actionable items needing the learner's attention in this space.
	pub fn attention_count(&self) -> usize {
		self.items.len() + usize::from(self.folder_problem.is_some()) + usize::from(self.manual_reminder.is_some())
	}

	/// True when the space has a folder problem or at least one failed file read.
	pub fn has_error(&self) -> bool {
		self.folder_problem.is_some() || self.items.iter().any(|item| item.kind == SyncItemKind::FailedRead)
	}
}

/// The line about the files a folder's scan `skipped` (`{ count, examples, google }`, or null when
/// there were none), naming the few it kept.
fn unreadable_line(skipped: &Json) -> Option<String> {
	let count = skipped["count"].as_f64().filter(|c| *c > 0.0)? as usize;
	let named = skipped["examples"].strs();
	let noun = if count == 1 { "file" } else { "files" };
	let mut line = format!("{count} {noun} can't be read: {}", named.join(", "));
	if count > named.len() {
		line.push_str(&format!(" and {} more", count - named.len()));
	}
	if skipped["google"].as_f64().is_some_and(|google| google > 0.0) {
		line.push_str(&format!(". {GOOGLE_DOCS_HINT}"));
	}
	Some(line)
}

/// Computes a space's sync status from its stored record and `folder`, what the last scan of its
/// linked folder found (`{ problem, skipped? }`).
pub fn space_sync_status(space: &Json, folder: &Json, now_ms: i64) -> SpaceSyncStatus {
	let space_id = space["id"].str_or_empty().to_owned();
	let space_name = space["name"].str_or_empty().to_owned();
	let color_index = is_space_color(&space["color"])
		.then(|| space["color"].as_f64())
		.flatten()
		.map_or(0, |n| n as usize - 1);
	let linked_folder = space["linkedFolder"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
	let files = space["files"].items();
	let mode = if linked_folder.is_some() {
		SpaceSyncMode::LinkedFolder
	} else if !files.is_empty() {
		SpaceSyncMode::ManualUploads
	} else {
		SpaceSyncMode::NoFiles
	};
	let muted = space["fileRemindersMuted"].as_bool().unwrap_or(false);
	let snoozed = space["fileCheckSnoozedUntil"].as_str().and_then(parse_date).is_some_and(|until| until > now_ms);

	let mut items = Vec::new();
	let mut reading = 0;
	for file in files {
		let Some(status) = FileStatus::of(file) else { continue };
		let id = file["id"].str_or_empty();
		let name = file["name"].str_or_empty();
		if id.is_empty() || name.is_empty() {
			continue;
		}
		match status {
			FileStatus::Failed | FileStatus::NeedsWhisper => {
				items.push(SyncFileItem {
					file_id: id.to_owned(),
					name: name.to_owned(),
					kind: SyncItemKind::FailedRead,
					error: file["error"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
					estimated_tokens: 0,
					size_label: String::new(),
				});
			}
			FileStatus::WaitingApproval if FileKind::of(file) == Some(FileKind::Study) => {
				let pages = file["localPages"].as_f64().filter(|p| *p > 0.0).map(|p| p as u32);
				let tokens = file["estimatedTokens"].as_f64().filter(|t| *t > 0.0).map_or(1_500, |t| t as u64);
				items.push(SyncFileItem {
					file_id: id.to_owned(),
					name: name.to_owned(),
					kind: SyncItemKind::WaitingApproval,
					error: None,
					estimated_tokens: tokens,
					size_label: file_size_label(pages, tokens),
				});
			}
			// One that carries an error is parked until the Graph is on again, and nothing reads it.
			_ if status.is_waiting() && file["error"].str_or_empty().is_empty() => reading += 1,
			_ => {}
		}
	}

	let manual_reminder = if mode == SpaceSyncMode::ManualUploads && !muted && !snoozed {
		manual_reminder_for(space, files, now_ms)
	} else {
		None
	};

	let linked = mode == SpaceSyncMode::LinkedFolder;
	// A scan that did not read the folder keeps the skipped files of the one before.
	let read_through = !matches!(folder["problem"].as_str(), Some("missing" | "not-responding" | "refused" | "empty"));
	SpaceSyncStatus {
		space_id,
		space_name,
		color_index,
		mode,
		linked_folder,
		folder_problem: folder["problem"].as_str().filter(|s| linked && !s.is_empty()).map(str::to_owned),
		unreadable_line: if linked && read_through { unreadable_line(&folder["skipped"]) } else { None },
		items,
		reading,
		manual_reminder,
		muted,
		snoozed,
	}
}

fn manual_reminder_for(space: &Json, files: &[Json], now_ms: i64) -> Option<ManualReminder> {
	let last_upload_ms = files.iter().filter_map(|f| f["addedAt"].as_str().and_then(parse_date)).max()?;
	let days_since = ((now_ms - last_upload_ms).max(0)) / DAY_MS;
	let today = local_day(now_ms);

	// Check for an upcoming open deadline within MANUAL_DEADLINE_WINDOW_DAYS.
	let mut soonest: Option<(String, i64)> = None;
	for ddl in space["deadlines"].items() {
		if !is_upcoming(ddl, now_ms) {
			continue;
		}
		let days_until = days_between(&today, ddl["date"].str_or_empty());
		if days_until <= MANUAL_DEADLINE_WINDOW_DAYS {
			let name = ddl["name"].str_or_empty().to_owned();
			if !name.is_empty() && soonest.as_ref().is_none_or(|(_, best)| days_until < *best) {
				soonest = Some((name, days_until));
			}
		}
	}

	if let Some((deadline_name, days_until)) = soonest
		&& days_since >= MANUAL_DEADLINE_STALE_DAYS
	{
		return Some(ManualReminder::BeforeDeadline { deadline_name, days_until, days_since_upload: days_since });
	}
	if files.len() >= MANUAL_QUIET_MIN_FILES && days_since >= MANUAL_QUIET_STALE_DAYS {
		return Some(ManualReminder::Stale { days_since_upload: days_since });
	}
	None
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	const NOW: i64 = 1_796_342_400_000; // 2026-12-04T00:00:00Z

	#[test]
	fn linked_space_collects_failed_and_waiting_files_and_normalizes_color() {
		let space = json!({
			"id": "s1",
			"name": "CSE 29",
			"color": 8,
			"linkedFolder": "/tmp/cse29",
			"files": [
				{ "id": "f1", "name": "ok.pdf", "kind": "study", "status": "ready", "addedAt": "2026-12-01T00:00:00Z" },
				{ "id": "f2", "name": "bad.txt", "kind": "study", "status": "failed", "error": "Operation timed out", "addedAt": "2026-12-01T00:00:00Z" },
				{ "id": "f3", "name": "new.pdf", "kind": "study", "status": "waiting-approval", "estimatedTokens": 2000, "addedAt": "2026-12-02T00:00:00Z" },
				{ "id": "f4", "name": "info.pdf", "kind": "info", "status": "waiting-approval", "addedAt": "2026-12-02T00:00:00Z" }
			]
		});
		let status = space_sync_status(&space, &Json::Null, NOW);
		assert_eq!(status.color_index, 7);
		assert_eq!(status.mode, SpaceSyncMode::LinkedFolder);
		assert_eq!(status.items.len(), 2);
		assert_eq!(status.items[0].kind, SyncItemKind::FailedRead);
		assert_eq!(status.items[0].error.as_deref(), Some("Operation timed out"));
		assert_eq!(status.items[1].kind, SyncItemKind::WaitingApproval);
		assert!(status.has_error());
		assert_eq!(status.attention_count(), 2);
		assert!(status.manual_reminder.is_none());
	}

	#[test]
	fn files_still_being_read_are_counted_and_need_no_attention() {
		let space = json!({
			"id": "s1",
			"name": "CSE 29",
			"files": [
				{ "id": "f1", "name": "lecture-9.mp4", "kind": "study", "status": "pending", "addedAt": "2026-12-03T00:00:00Z" },
				{ "id": "f2", "name": "notes.pdf", "kind": "study", "status": "extracting", "addedAt": "2026-12-03T00:00:00Z" },
				{ "id": "f3", "name": "parked.pdf", "kind": "study", "status": "pending", "error": "The knowledge graph is turned off", "addedAt": "2026-12-03T00:00:00Z" },
				{ "id": "f4", "name": "ok.pdf", "kind": "study", "status": "ready", "addedAt": "2026-12-03T00:00:00Z" }
			]
		});
		let status = space_sync_status(&space, &Json::Null, NOW);
		assert_eq!((status.reading, status.attention_count()), (2, 0));
	}

	#[test]
	fn a_recording_without_the_programs_it_needs_is_listed_with_its_reason() {
		let space = json!({
			"id": "s1",
			"name": "CSE 29",
			"files": [
				{ "id": "f1", "name": "lecture-9.mp3", "kind": "study", "status": "needs-whisper", "error": "Recordings need whisper.cpp and ffmpeg.", "addedAt": "2026-12-03T00:00:00Z" }
			]
		});
		let status = space_sync_status(&space, &Json::Null, NOW);
		assert_eq!(status.items.len(), 1);
		assert_eq!(status.items[0].kind, SyncItemKind::FailedRead);
		assert_eq!(status.items[0].error.as_deref(), Some("Recordings need whisper.cpp and ffmpeg."));
		assert!(status.has_error());
	}

	#[test]
	fn linked_space_folder_problem_counts_as_error_and_attention() {
		let space = json!({
			"id": "s1",
			"name": "CSE 29",
			"color": 99,
			"linkedFolder": "/tmp/cse29",
			"files": []
		});
		let status = space_sync_status(&space, &json!({ "problem": "missing" }), NOW);
		assert_eq!(status.color_index, 0);
		assert_eq!(status.folder_problem.as_deref(), Some("missing"));
		assert!(status.has_error());
		assert_eq!(status.attention_count(), 1);
	}

	#[test]
	fn a_linked_folders_unreadable_files_are_named_and_need_no_attention() {
		let space = json!({ "id": "s1", "name": "CSE 29", "linkedFolder": "/tmp/cse29", "files": [] });
		let status = |skipped: Json| space_sync_status(&space, &json!({ "problem": null, "skipped": skipped }), NOW);
		let line = |skipped: Json| status(skipped).unreadable_line;
		assert_eq!(line(Json::Null), None);
		assert_eq!(line(json!({ "count": 1, "examples": ["photo.heic"], "google": 0 })).as_deref(), Some("1 file can't be read: photo.heic"));
		assert_eq!(
			line(json!({ "count": 2, "examples": ["Lecture 3.gdoc", "photo.heic"], "google": 1 })).as_deref(),
			Some("2 files can't be read: Lecture 3.gdoc, photo.heic. Google Docs need saving as PDF or Word first.")
		);
		let many = json!({ "count": 5, "examples": ["a.zip", "b.zip", "c.zip"], "google": 0 });
		assert_eq!(line(many.clone()).as_deref(), Some("5 files can't be read: a.zip, b.zip, c.zip and 2 more"));
		assert_eq!((status(many.clone()).attention_count(), status(many.clone()).has_error()), (0, false));
		for (problem, told) in [("missing", false), ("not-responding", false), ("refused", false), ("empty", false), ("too-many-files", true)] {
			let folder = json!({ "problem": problem, "skipped": many.clone() });
			assert_eq!(space_sync_status(&space, &folder, NOW).unreadable_line.is_some(), told, "{problem}");
		}
	}

	#[test]
	fn manual_space_nudges_before_deadline_when_stale() {
		// Local times, so the days are the same in every time zone.
		let now = parse_date("2026-12-04T12:00").unwrap();
		let space = json!({
			"id": "s2",
			"name": "BIO 101",
			"files": [
				{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-20T12:00" }
			],
			"deadlines": [
				{ "id": "d0", "name": "Done Quiz", "date": "2026-12-05", "done": true },
				{ "id": "d1", "name": "Final", "date": "2026-12-07" }
			]
		});
		let status = space_sync_status(&space, &Json::Null, now);
		assert_eq!(status.mode, SpaceSyncMode::ManualUploads);
		assert_eq!(status.manual_reminder, Some(ManualReminder::BeforeDeadline { deadline_name: "Final".into(), days_until: 3, days_since_upload: 14 }));
		assert_eq!(status.attention_count(), 1);
		assert!(!status.has_error());
	}

	#[test]
	fn manual_space_counts_a_deadlines_days_on_the_local_calendar_until_its_own_time() {
		let days_until = |now: &str, time: Option<&str>| {
			let space = json!({
				"id": "s2",
				"name": "BIO 101",
				"files": [{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-12-01T12:00" }],
				"deadlines": [{ "id": "d1", "name": "Final", "date": "2026-12-23", "time": time }]
			});
			match space_sync_status(&space, &Json::Null, parse_date(now).unwrap()).manual_reminder {
				Some(ManualReminder::BeforeDeadline { days_until, .. }) => Some(days_until),
				_ => None,
			}
		};
		assert_eq!(days_until("2026-12-22T00:30", None), Some(1), "just after midnight the day before");
		assert_eq!(days_until("2026-12-22T23:30", None), Some(1), "late the evening before");
		assert_eq!(days_until("2026-12-23T00:30", None), Some(0), "early on its day");
		assert_eq!(days_until("2026-12-23T23:30", None), Some(0), "its own evening, with no time given");
		assert_eq!(days_until("2026-12-23T09:00", Some("10:00")), Some(0), "before its time");
		assert_eq!(days_until("2026-12-23T12:00", Some("10:00")), None, "past its time");
	}

	#[test]
	fn manual_space_quiet_when_recently_uploaded_or_few_files_without_deadline() {
		let recent = json!({
			"id": "s2",
			"name": "BIO 101",
			"files": [
				{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-12-01T00:00:00Z" }
			],
			"deadlines": [{ "id": "d1", "name": "Final", "date": "2026-12-06" }]
		});
		assert!(space_sync_status(&recent, &Json::Null, NOW).manual_reminder.is_none());

		let few_files = json!({
			"id": "s2",
			"name": "BIO 101",
			"files": [
				{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-01T00:00:00Z" },
				{ "id": "f2", "name": "lec2.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-01T00:00:00Z" }
			]
		});
		assert!(space_sync_status(&few_files, &Json::Null, NOW).manual_reminder.is_none());
	}

	#[test]
	fn manual_space_nudges_stale_with_three_or_more_files_without_deadline() {
		let stale = json!({
			"id": "s2",
			"name": "BIO 101",
			"files": [
				{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-10T00:00:00Z" },
				{ "id": "f2", "name": "lec2.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-12T00:00:00Z" },
				{ "id": "f3", "name": "lec3.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-15T00:00:00Z" }
			]
		});
		let status = space_sync_status(&stale, &Json::Null, NOW);
		assert_eq!(status.manual_reminder, Some(ManualReminder::Stale { days_since_upload: 19 }));
	}

	#[test]
	fn manual_space_respects_mute_and_active_vs_expired_snooze() {
		let muted = json!({
			"id": "s2",
			"name": "BIO 101",
			"fileRemindersMuted": true,
			"files": [{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-20T00:00:00Z" }],
			"deadlines": [{ "id": "d1", "name": "Final", "date": "2026-12-07" }]
		});
		assert!(space_sync_status(&muted, &Json::Null, NOW).manual_reminder.is_none());

		let snoozed = json!({
			"id": "s2",
			"name": "BIO 101",
			"fileCheckSnoozedUntil": "2026-12-10T00:00:00Z",
			"files": [{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-20T00:00:00Z" }],
			"deadlines": [{ "id": "d1", "name": "Final", "date": "2026-12-07" }]
		});
		let status = space_sync_status(&snoozed, &Json::Null, NOW);
		assert!(status.snoozed);
		assert!(status.manual_reminder.is_none());

		let expired = json!({
			"id": "s2",
			"name": "BIO 101",
			"fileCheckSnoozedUntil": "2026-12-03T00:00:00Z",
			"files": [{ "id": "f1", "name": "lec1.pdf", "kind": "study", "status": "ready", "addedAt": "2026-11-20T00:00:00Z" }],
			"deadlines": [{ "id": "d1", "name": "Final", "date": "2026-12-07" }]
		});
		let status = space_sync_status(&expired, &Json::Null, NOW);
		assert!(!status.snoozed);
		assert!(status.manual_reminder.is_some());
	}

	#[test]
	fn no_file_space_is_always_quiet() {
		let space = json!({
			"id": "s3",
			"name": "System Design Prep",
			"files": [],
			"deadlines": [{ "id": "d1", "name": "Interview", "date": "2026-12-06" }]
		});
		let status = space_sync_status(&space, &json!({ "problem": "ignored" }), NOW);
		assert_eq!(status.mode, SpaceSyncMode::NoFiles);
		assert!(status.folder_problem.is_none());
		assert_eq!(status.attention_count(), 0);
		assert!(status.manual_reminder.is_none());
	}
}
