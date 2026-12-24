//! Global multi-space file sync: overview across all open spaces, on-demand folder rescan, batch
//! apply for selected retries and waiting-file decisions, and manual-space snooze/mute.

use std::collections::HashMap;
use std::sync::Arc;

use gs_base::{clock, time};
use gs_core::spaces::sync_overview::{MANUAL_SNOOZE_DAYS, SpaceSyncMode, SpaceSyncStatus, space_sync_status};
use gs_json::json;

use super::files::retry_file;
use super::folder::{ScanFor, folder_status_of, scan_linked_folder};
use super::lifecycle::update_space;
use super::proposals::{decide_files, needs_graph_on};
use crate::App;
use crate::outcome::Stop;

/// Sync status across every open space, ordered with spaces needing attention first, then linked
/// and manual spaces, then quiet no-file spaces.
pub fn global_sync_overview(app: &App) -> Vec<SpaceSyncStatus> {
	let now_ms = clock::now_ms();
	let mut out: Vec<SpaceSyncStatus> = app
		.stores
		.spaces
		.list_space_records()
		.into_iter()
		.filter(|space| !space["closed"].truthy())
		.map(|space| {
			let folder = folder_status_of(app, space["id"].str_or_empty());
			space_sync_status(&space, &folder, now_ms)
		})
		.collect();

	out.sort_by(|a, b| {
		let a_needs = a.attention_count() > 0;
		let b_needs = b.attention_count() > 0;
		b_needs
			.cmp(&a_needs)
			.then_with(|| b.has_error().cmp(&a.has_error()))
			.then_with(|| mode_rank(a.mode).cmp(&mode_rank(b.mode)))
			.then_with(|| a.space_name.to_lowercase().cmp(&b.space_name.to_lowercase()))
	});
	out
}

fn mode_rank(mode: SpaceSyncMode) -> u8 {
	match mode {
		SpaceSyncMode::LinkedFolder => 0,
		SpaceSyncMode::ManualUploads => 1,
		SpaceSyncMode::NoFiles => 2,
	}
}

/// Immediately scans every open space that has a linked folder. Returns how many folders were
/// scanned.
pub fn scan_all_linked_folders(app: &Arc<App>) -> usize {
	let mut scanned = 0usize;
	for summary in app.stores.spaces.list_spaces() {
		if !summary["closed"].truthy() && summary["linkedFolder"].truthy() {
			scan_linked_folder(app, summary["id"].str_or_empty(), ScanFor::Changes);
			scanned += 1;
		}
	}
	scanned
}

/// Applies the learner's file-level selection from the Sync dialog:
/// - `retries`: `(space_id, file_id)` pairs for failed files to re-read.
/// - `extract`: `(space_id, file_id)` pairs for waiting study files approved for fact extraction.
/// - `keep_searchable`: `(space_id, file_id)` pairs for waiting study files kept searchable only.
///
/// Files picked for facts while the Graph is off are refused before any part of the selection starts.
pub fn apply_sync_selection(
	app: &Arc<App>,
	retries: &[(String, String)],
	extract: &[(String, String)],
	keep_searchable: &[(String, String)],
) -> Result<(), String> {
	let words = |stop: Stop| match stop {
		Stop::Refuse(msg) | Stop::Throw(msg) => msg,
	};
	if !extract.is_empty() {
		needs_graph_on(app).map_err(words)?;
	}
	for (space_id, file_id) in retries {
		if let Err(failure) = retry_file(app, space_id, file_id) {
			return Err(failure.error);
		}
	}
	let mut grouped: HashMap<&str, (Vec<String>, Vec<String>)> = HashMap::new();
	for (space_id, file_id) in extract {
		grouped.entry(space_id.as_str()).or_default().0.push(file_id.clone());
	}
	for (space_id, file_id) in keep_searchable {
		grouped.entry(space_id.as_str()).or_default().1.push(file_id.clone());
	}
	for (space_id, (ext, keep)) in grouped {
		decide_files(app, space_id, &ext, &keep).map_err(words)?;
	}
	Ok(())
}

/// Marks a manual-upload space as "Up to date", snoozing its file reminder for `MANUAL_SNOOZE_DAYS`.
pub fn snooze_manual_sync(app: &Arc<App>, space_id: &str) -> Result<(), String> {
	let until_ms = clock::now_ms() + MANUAL_SNOOZE_DAYS * time::DAY_MS;
	let until = time::iso(until_ms);
	update_space(app, space_id, &json!({ "fileCheckSnoozedUntil": until }))
		.map(|_| ())
		.map_err(|failure| failure.error)
}

/// Mutes or unmutes file-update reminders for a space.
pub fn set_file_reminders_muted(app: &Arc<App>, space_id: &str, muted: bool) -> Result<(), String> {
	update_space(app, space_id, &json!({ "fileRemindersMuted": muted }))
		.map(|_| ())
		.map_err(|failure| failure.error)
}

#[cfg(test)]
mod tests {
	use gs_base::fsx;

	use super::*;
	use crate::app::put_settings_section;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn snooze_and_mute_persist_without_bumping_updated_at() {
		let app = test_app(&scratch_dir("sync-all-prefs"));
		let created = app.stores.spaces.create_space(&json!({ "name": "BIO 101" })).unwrap();
		let id = created["id"].str_or_empty().to_owned();
		let updated_before = created["updatedAt"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&id,
				vec![json!({ "id": "f1", "origin": "copied", "name": "lec1.pdf", "path": "f1/lec1.pdf", "kind": "study", "contentFp": "fp", "status": "ready", "addedAt": "2020-01-01T00:00:00Z" })],
				&[],
			)
			.unwrap();

		snooze_manual_sync(&app, &id).unwrap();
		let overview = global_sync_overview(&app);
		assert_eq!(overview.len(), 1);
		assert!(overview[0].snoozed);
		assert!(!overview[0].muted);
		assert_eq!(app.stores.spaces.get_space(&id).unwrap()["updatedAt"].str_or_empty(), updated_before);

		set_file_reminders_muted(&app, &id, true).unwrap();
		let overview = global_sync_overview(&app);
		assert!(overview[0].muted);
		assert_eq!(app.stores.spaces.get_space(&id).unwrap()["updatedAt"].str_or_empty(), updated_before);

		set_file_reminders_muted(&app, &id, false).unwrap();
		let overview = global_sync_overview(&app);
		assert!(!overview[0].muted);
	}

	#[test]
	fn overview_orders_errors_then_attention_then_mode_and_skips_closed() {
		let app = test_app(&scratch_dir("sync-all-order"));
		let quiet_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let closed_id = app.stores.spaces.create_space(&json!({ "name": "Archived" })).unwrap()["id"].str_or_empty().to_owned();
		update_space(&app, &closed_id, &json!({ "closed": true })).unwrap();

		let waiting_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&waiting_id,
				vec![json!({ "id": "fw", "origin": "copied", "name": "lec1.pdf", "path": "fw/lec1.pdf", "kind": "study", "contentFp": "fp", "status": "waiting-approval", "addedAt": "2026-12-01T00:00:00Z" })],
				&[],
			)
			.unwrap();

		let failed_id = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&failed_id,
				vec![json!({ "id": "ff", "origin": "copied", "name": "bad.pdf", "path": "ff/bad.pdf", "kind": "study", "contentFp": "fp", "status": "failed", "error": "Operation timed out", "addedAt": "2026-12-01T00:00:00Z" })],
				&[],
			)
			.unwrap();

		let overview = global_sync_overview(&app);
		let ids: Vec<&str> = overview.iter().map(|s| s.space_id.as_str()).collect();
		assert_eq!(ids, vec![failed_id.as_str(), waiting_id.as_str(), quiet_id.as_str()]);
	}

	#[tokio::test]
	async fn a_linked_folders_google_docs_are_named() {
		let root = scratch_dir("sync-all-unreadable");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		for name in ["a.txt", "b.gdoc"] {
			fsx::write_text_atomic(&folder.join(name), "Cells divide.").unwrap();
		}
		let id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		scan_linked_folder(&app, &id, ScanFor::Changes);
		let overview = global_sync_overview(&app);
		assert_eq!(overview[0].unreadable_line.as_deref(), Some("1 file can't be read: b.gdoc. Google Docs need saving as PDF or Word first."));
		assert_eq!(overview[0].attention_count(), 0);
	}

	#[test]
	fn files_picked_for_facts_while_the_graph_is_off_are_refused_before_anything_starts() {
		let app = test_app(&scratch_dir("sync-all-graph-off"));
		let id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		let file = |name: &str, status: &str| {
			json!({ "id": name, "origin": "copied", "name": format!("{name}.pdf"), "path": format!("{name}/{name}.pdf"), "kind": "study", "contentFp": "fp", "status": status, "addedAt": "2026-12-01T00:00:00Z" })
		};
		app.stores.spaces.save_files(&id, vec![file("f1", "waiting-approval"), file("f2", "waiting-approval"), file("f3", "failed")], &[]).unwrap();
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		let files = || app.stores.spaces.get_space(&id).unwrap()["files"].clone();
		let pick = |file: &str| [(id.clone(), file.to_owned())];

		let before = files();
		let err = apply_sync_selection(&app, &pick("f3"), &pick("f1"), &pick("f2")).unwrap_err();
		assert_eq!(err, "The Graph is off. Turn it on in Settings, Teacher, to build facts.");
		assert_eq!(files(), before, "no retry, approval or keep choice is saved");

		apply_sync_selection(&app, &[], &[], &pick("f2")).unwrap();
		assert_eq!(files()[1]["factsSkipped"].as_bool(), Some(true), "keeping a file searchable needs no Graph");
	}

	#[test]
	fn apply_sync_selection_keeps_waiting_files_searchable() {
		let app = test_app(&scratch_dir("sync-all-apply"));
		let id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores
			.spaces
			.save_files(
				&id,
				vec![json!({
					"id": "f1", "origin": "copied", "name": "lec1.pdf", "path": "f1/lec1.pdf",
					"kind": "study", "contentFp": "fp", "status": "waiting-approval",
					"estimatedTokens": 2500, "addedAt": "2026-12-01T00:00:00Z"
				})],
				&[],
			)
			.unwrap();

		assert_eq!(global_sync_overview(&app)[0].items.len(), 1);
		apply_sync_selection(&app, &[], &[], &[(id.clone(), "f1".to_owned())]).unwrap();
		assert_eq!(global_sync_overview(&app)[0].items.len(), 0);

		let err = apply_sync_selection(&app, &[], &[], &[("missing-space".to_owned(), "f1".to_owned())]).unwrap_err();
		assert!(!err.contains("Refuse(") && !err.contains("Throw("), "raw Stop debug leaked into UI error: {err}");
	}
}
