//! The scanner: catches up files left unfinished, and each minute rescans linked folders, fails
//! files whose read could not be saved, asks again for the lesson reads and topic groupings that
//! failed, and checks the notes vault and the spaces.

use std::sync::Arc;

use gs_base::clock;
use gs_base::tasks::{detach, spawn_blocking};
use gs_core::spaces::file_state::FileStatus;
use gs_json::Json;

use super::enqueue_file;
use super::indexing::index_unindexed_files;
use super::queue::fail_unsaved_reads;
use crate::spaces::folder::{ScanFor, scan_linked_folder};
use crate::App;
use crate::graph::topics::{retry_failed_groupings, schedule_topic_grouping};
use crate::turns::agent_catch_up::retry_failed_reads;

/// How long after launch the catch-up of unfinished files waits.
const STARTUP_SCAN_DELAY_MS: i64 = 10_000;
const SCAN_PERIOD_MS: i64 = 60_000;

/// Takes up the work every space still owes (app start, the graph turned back on).
pub(crate) fn resume_spaces(app: &Arc<App>) {
	for record in app.stores.spaces.list_space_records() {
		resume_space(app, &record);
	}
}

/// Queues the files one space left waiting or unfinished, and asks for the topic grouping it may
/// owe. A closed space's work waits until it is reopened.
pub(crate) fn resume_space(app: &Arc<App>, record: &Json) {
	if record["closed"].truthy() {
		return;
	}
	for file in record["files"].items() {
		if FileStatus::of(file).is_some_and(FileStatus::is_waiting) {
			enqueue_file(app, record["id"].str_or_empty(), file["id"].str_or_empty());
		}
	}
	schedule_topic_grouping(app, record["id"].str_or_empty());
}

/// Starts the 60-second linked-folder scan, unsaved reads, lesson read and grouping retries, vault
/// check and space check, once per process. Ten seconds after the start (so it never competes with
/// the window's first load) every space is gone over once (`scan_at_start`).
pub fn start_space_scanner(app: &Arc<App>) {
	if app.spaces.scanner_started.swap(true, std::sync::atomic::Ordering::SeqCst) {
		return;
	}
	crate::spaces::folder_watch::sync_folder_watchers(app);
	let timer = app.clone();
	detach("spaces", async move {
		let mut due = clock::now_ms() + SCAN_PERIOD_MS;
		loop {
			clock::sleep(due - clock::now_ms()).await;
			due = clock::now_ms() + SCAN_PERIOD_MS;
			crate::spaces::folder_watch::sync_folder_watchers(&timer);
			for summary in timer.stores.spaces.list_spaces() {
				if !summary["closed"].truthy() && summary["linkedFolder"].truthy() {
					scan_linked_folder(&timer, summary["id"].str_or_empty(), ScanFor::Changes);
				}
			}
			let check_app = timer.clone();
			if let Err(err) = spawn_blocking("spaces-scan", move || {
				fail_unsaved_reads(&check_app);
				crate::vault::minute_check(&check_app);
				retry_failed_reads(&check_app, clock::now_ms());
				// Before the notes are sent, so they can ride in a grouping asked for here.
				retry_failed_groupings(&check_app, clock::now_ms());
				crate::vault::send_waiting(&check_app);
				crate::spaces::space_checks::check_spaces(&check_app, clock::now_ms());
			})
			.await
			{
				eprintln!("[spaces] minute check failed: {err}");
			}
		}
	});
	let startup = app.clone();
	detach("spaces", async move {
		clock::sleep(STARTUP_SCAN_DELAY_MS).await;
		scan_at_start(&startup).await;
	});
}

/// Waiting files queued, linked folders rescanned, a topic grouping asked for, the spaces checked
/// and unindexed files indexed. A grouping the last run of the app still owed was only in memory;
/// one on a space whose facts are all grouped asks no model. The agent jobs run on is there from
/// the start, so the spaces are checked now rather than at the first minute's scan.
async fn scan_at_start(app: &Arc<App>) {
	resume_spaces(app);
	for record in app.stores.spaces.list_space_records() {
		if !record["closed"].truthy() {
			scan_linked_folder(app, record["id"].str_or_empty(), ScanFor::Changes);
		}
	}
	let check_app = app.clone();
	if let Err(err) = spawn_blocking("spaces-scan", move || {
		crate::spaces::space_checks::check_spaces(&check_app, clock::now_ms());
	})
	.await
	{
		eprintln!("[spaces] startup space check failed: {err}");
	}
	index_unindexed_files(app).await;
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::graph::topics::topic_grouping_pending;

	#[tokio::test]
	async fn each_open_space_is_asked_at_the_start_for_a_grouping_the_last_run_owed() {
		let app = test_app(&scratch_dir("scan-owed-grouping"));
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (open, closed) = (space("Algebra"), space("Sets"));
		app.stores.spaces.update_space(&closed, &json!({ "closed": true })).unwrap();
		scan_at_start(&app).await;
		assert!(topic_grouping_pending(&app, &open));
		assert!(!topic_grouping_pending(&app, &closed));
	}

	#[tokio::test]
	async fn the_spaces_are_checked_at_the_start() {
		let app = test_app(&scratch_dir("scan-at-start"));
		let id = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		app.stores.spaces.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap();
		scan_at_start(&app).await;
		assert!(app.spaces.requests.running.lock().checking.is_none(), "checks wait for learner approval instead of auto-running");
		let proposed = crate::spaces::proposals::list_proposals(&app);
		assert_eq!(proposed["proposals"][0]["spaceId"].as_str(), Some(id.as_str()), "the exam with nothing linked is proposed");
	}
}
