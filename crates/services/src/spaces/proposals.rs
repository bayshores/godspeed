//! Workspace proposals: the unified server-side view and actions for locally detected, zero-token
//! tasks waiting for the learner's approval (new study files waiting for graph extraction, and
//! pending space checks).

use std::collections::HashSet;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_core::spaces::deadline_requests::{check_extra_tokens, learner_reason_lines};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::work_weight::{check_weight_json, file_size_label, files_weight_json};
use gs_json::{Json, json};

use super::files::{LIST_NOT_SAVED, Patch, drop_source_facts, file_in, patch_file};
use super::pipeline::{enqueue_file, still_there};
use super::space_checks::pending_checks_in;
use crate::App;
use crate::app::graph_is_on;
use crate::outcome::{Outcome, refuse};

/// Saves the learner's choice about one file: an error when it was not saved, false when the file
/// left the space meanwhile, which leaves nothing to save.
fn save_choice(app: &Arc<App>, space_id: &str, file_id: &str, patch: Patch) -> Outcome<bool> {
	if patch_file(app, space_id, file_id, patch).is_some() {
		return Ok(true);
	}
	if still_there(app, space_id, file_id) { refuse(LIST_NOT_SAVED) } else { Ok(false) }
}

/// Refuses while the Graph is off: a file approved then only waits, and no facts are built.
pub(super) fn needs_graph_on(app: &App) -> Outcome<()> {
	if graph_is_on(app)? { Ok(()) } else { refuse("The Graph is off. Turn it on in Settings, Teacher, to build facts.") }
}

/// Approves a file's facts and queues it, once that is saved. False when the file left the space.
fn queue_for_facts(app: &Arc<App>, space_id: &str, file_id: &str) -> Outcome<bool> {
	let saved = save_choice(
		app,
		space_id,
		file_id,
		&[
			("status", Some(FileStatus::Pending.into())),
			("approvedForFacts", Some(true.into())),
			("factsSkipped", None),
			("error", None),
		],
	)?;
	if saved {
		enqueue_file(app, space_id, file_id);
	}
	Ok(saved)
}

/// Every pending workspace proposal across all open spaces: waiting study files first, then
/// pending space checks. Computed locally with zero AI calls.
pub fn list_proposals(app: &Arc<App>) -> Json {
	let spaces = app.stores.spaces.list_space_records();
	let mut proposals = Vec::new();
	for space in &spaces {
		if space["closed"].truthy() {
			continue;
		}
		let space_id = space["id"].str_or_empty();
		let space_name = space["name"].str_or_empty();
		let waiting: Vec<&Json> = space["files"]
			.items()
			.iter()
			.filter(|f| FileKind::of(f) == Some(FileKind::Study) && FileStatus::of(f) == Some(FileStatus::WaitingApproval))
			.collect();
		if waiting.is_empty() {
			continue;
		}
		let mut total_pages = 0u32;
		let mut total_tokens = 0u64;
		let mut files = Vec::with_capacity(waiting.len());
		for file in &waiting {
			let pages = file["localPages"].as_f64().filter(|p| *p > 0.0).map(|p| p as u32);
			let tokens = file["estimatedTokens"].as_f64().filter(|t| *t > 0.0).map_or(1_500, |t| t as u64);
			total_pages = total_pages.saturating_add(pages.unwrap_or(0));
			total_tokens = total_tokens.saturating_add(tokens);
			files.push(json!({
				"id": file["id"].str_or_empty(),
				"name": file["name"].str_or_empty(),
				"pages": pages,
				"estimatedTokens": tokens,
				"sizeLabel": file_size_label(pages, tokens),
			}));
		}
		let count = files.len();
		let title = if count == 1 {
			format!("1 new file in {space_name}")
		} else {
			format!("{count} new files in {space_name}")
		};
		proposals.push(json!({
			"id": format!("files:{space_id}"),
			"kind": "files",
			"spaceId": space_id,
			"title": title,
			"weight": files_weight_json(count, total_pages, total_tokens),
			"files": files,
		}));
	}

	for (space, reasons) in pending_checks_in(app, &spaces) {
		let space_id = space["id"].str_or_empty();
		let space_name = space["name"].str_or_empty();
		let lines = learner_reason_lines(&reasons);
		if lines.is_empty() {
			continue;
		}
		let extra = check_extra_tokens(&reasons, &space);
		proposals.push(json!({
			"id": format!("check:{space_id}"),
			"kind": "space-check",
			"spaceId": space_id,
			"title": format!("Check {space_name}"),
			"reasons": lines,
			"weight": check_weight_json(lines.len(), extra),
			"askPrompt": format!("Update {space_name}"),
		}));
	}

	json!({ "proposals": proposals })
}

/// Applies the learner's decision on waiting study files in `space_id`:
/// - `extract_ids`: approved for AI graph extraction (`approvedForFacts: true`, queued).
/// - `keep_searchable_ids`: kept as Study material, searchable locally with 0 tokens (`ready` + `factsSkipped: true`).
pub(crate) fn decide_files(app: &Arc<App>, space_id: &str, extract_ids: &[String], keep_searchable_ids: &[String]) -> Outcome<Json> {
	let Some(space) = app.stores.spaces.get_space(space_id) else {
		return refuse("Unknown space");
	};
	let decided = save_decisions(app, space_id, &space, extract_ids, keep_searchable_ids);
	// Told after an error too: the files decided before it are saved.
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	let (extracted, kept) = decided?;
	Ok(json!({ "extracted": extracted, "keptSearchable": kept }))
}

/// Saves each decision and counts the files queued for facts and those kept searchable. It stops at
/// the first one that can't be saved.
fn save_decisions(app: &Arc<App>, space_id: &str, space: &Json, extract_ids: &[String], keep_searchable_ids: &[String]) -> Outcome<(usize, usize)> {
	let extract_set: HashSet<&str> = extract_ids.iter().map(String::as_str).collect();
	let keep_set: HashSet<&str> = keep_searchable_ids.iter().map(String::as_str).filter(|id| !extract_set.contains(id)).collect();
	let (mut extracted, mut kept) = (0usize, 0usize);
	for id in keep_set {
		let Some(file) = file_in(space, id) else { continue };
		if FileKind::of(file) != Some(FileKind::Study) || FileStatus::of(file) != Some(FileStatus::WaitingApproval) {
			continue;
		}
		if let Some(source_id) = file["sourceId"].as_str().filter(|s| !s.is_empty()) {
			drop_source_facts(app, space_id, source_id)?;
		}
		let saved = save_choice(
			app,
			space_id,
			id,
			&[
				("status", Some(FileStatus::Ready.into())),
				("factsSkipped", Some(true.into())),
				("approvedForFacts", None),
				("sourceId", None),
				("error", None),
			],
		)?;
		kept += usize::from(saved);
	}
	for id in extract_set {
		let Some(file) = file_in(space, id) else { continue };
		if FileKind::of(file) != Some(FileKind::Study) || FileStatus::of(file) != Some(FileStatus::WaitingApproval) {
			continue;
		}
		extracted += usize::from(queue_for_facts(app, space_id, id)?);
	}
	Ok((extracted, kept))
}

/// Starts AI graph fact extraction on a single study file (e.g. from "Build facts" in the Files menu).
pub fn build_file_facts(app: &Arc<App>, space_id: &str, file_id: &str) -> Outcome<()> {
	let Some(space) = app.stores.spaces.get_space(space_id) else {
		return refuse("Unknown space");
	};
	let Some(file) = file_in(&space, file_id) else {
		return refuse("Unknown file");
	};
	if FileKind::of(file) != Some(FileKind::Study) {
		return refuse("Only study files can build graph facts.");
	}
	needs_graph_on(app)?;
	if !queue_for_facts(app, space_id, file_id)? {
		return refuse("Unknown file");
	}
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	Ok(())
}

#[cfg(test)]
mod tests {
	use gs_base::clock;
	use gs_runtime::fake::FakeAgent;

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::put_settings_section;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::add_copied_file;
	use crate::spaces::space_checks::check_spaces_now;

	#[tokio::test]
	async fn added_files_wait_locally_with_zero_ai_calls_and_can_be_kept_searchable() {
		let root = scratch_dir("proposals-files");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let f1 = add_copied_file(&app, &space_id, "Lecture 1.md", b"--- Page 1 ---\nSets and graphs.\n--- Page 2 ---\nInduction.").unwrap()["id"].str_or_empty().to_owned();

		for _ in 0..200 {
			let status = file_in(&app.stores.spaces.get_space(&space_id).unwrap(), &f1).unwrap()["status"].clone();
			if status == json!("waiting-approval") {
				break;
			}
			clock::sleep(10).await;
		}
		assert!(agent.sent().is_empty(), "zero AI calls before learner approves");
		let listed = list_proposals(&app);
		let prop = &listed["proposals"][0];
		assert_eq!((prop["kind"].as_str(), prop["spaceId"].as_str(), prop["title"].as_str()), (Some("files"), Some(space_id.as_str()), Some("1 new file in CSE 21")));
		assert_eq!(prop["files"][0]["pages"], json!(2));

		let decided = decide_files(&app, &space_id, &[], std::slice::from_ref(&f1)).unwrap();
		assert_eq!(decided, json!({ "extracted": 0, "keptSearchable": 1 }));
		let updated = file_in(&app.stores.spaces.get_space(&space_id).unwrap(), &f1).unwrap().clone();
		assert_eq!((updated["kind"].as_str(), updated["status"].as_str(), updated["factsSkipped"].as_bool()), (Some("study"), Some("ready"), Some(true)));
		assert!(list_proposals(&app)["proposals"].items().is_empty());
		assert!(agent.sent().is_empty(), "keeping searchable spends zero tokens");
	}

	#[cfg(unix)]
	#[test]
	fn a_choice_that_is_not_saved_is_an_error_and_a_file_that_left_is_not() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("proposals-save-fails");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "waiting-approval", "addedAt": "2026-11-01T10:00:00.000Z" });
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		let ids = ["f1".to_owned()];
		let space_dir = app.paths.spaces.join(&space_id);
		set_writable(&space_dir, false);
		let extracted = decide_files(&app, &space_id, &ids, &[]).map(drop);
		let kept = decide_files(&app, &space_id, &[], &ids).map(drop);
		let built = build_file_facts(&app, &space_id, "f1");
		set_writable(&space_dir, true);
		for outcome in [extracted, kept, built] {
			assert_eq!(outcome, refuse(LIST_NOT_SAVED));
		}
		assert!(app.spaces.queued.lock().is_empty(), "a file whose approval was not saved is not read");

		assert_eq!(save_choice(&app, &space_id, "f_gone", &[("error", None)]), Ok(false));
	}

	#[test]
	fn building_facts_while_the_graph_is_off_is_refused_and_approves_nothing() {
		let root = scratch_dir("proposals-graph-off");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "waiting-approval", "addedAt": "2026-11-01T10:00:00.000Z" });
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();

		assert_eq!(build_file_facts(&app, &space_id, "f1"), refuse("The Graph is off. Turn it on in Settings, Teacher, to build facts."));
		let kept = file_in(&app.stores.spaces.get_space(&space_id).unwrap(), "f1").unwrap().clone();
		assert_eq!((kept["status"].as_str(), kept["approvedForFacts"].truthy()), (Some("waiting-approval"), false));
		assert!(app.spaces.queued.lock().is_empty(), "nothing is read");
	}

	#[tokio::test]
	async fn space_checks_propose_without_running_ai() {
		let root = scratch_dir("proposals-check");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap();

		check_spaces_now(&app, clock::now_ms());
		assert!(agent.sent().is_empty(), "scanner does not auto-run AI");
		let listed = list_proposals(&app);
		let prop = &listed["proposals"][0];
		assert_eq!((prop["kind"].as_str(), prop["title"].as_str()), (Some("space-check"), Some("Check Wave Optics")));
		assert_eq!(prop["reasons"], json!(["Final has no linked study files yet"]));
	}

	#[test]
	fn keeping_an_edited_study_file_searchable_drops_its_stale_graph_facts() {
		let root = scratch_dir("proposals-drop-stale");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let source_id = crate::spaces::files::source_id_for(&space_id, "f1");
		app.stores
			.graphs
			.append(
				Some(&space_id),
				gs_store::graph::Ledger::Nodes,
				&json!({
					"id": "n1",
					"name": "Old fact",
					"statement": "Stale",
					"aliases": [],
					"createdAt": "2026-11-01T10:00:00.000Z",
					"provenance": [{ "chatId": source_id, "messageId": "m1" }],
				}),
			)
			.unwrap();
		app.stores.spaces.save_files(&space_id, vec![json!({
			"id": "f1",
			"origin": "copied",
			"name": "Notes.md",
			"path": "f1/Notes.md",
			"kind": "study",
			"contentFp": "fp_v2",
			"status": "waiting-approval",
			"sourceId": source_id,
			"addedAt": "2026-11-01T10:00:00.000Z",
		})], &[]).unwrap();

		let decided = decide_files(&app, &space_id, &[], &["f1".to_owned()]).unwrap();
		assert_eq!(decided, json!({ "extracted": 0, "keptSearchable": 1 }));
		let nodes = app.stores.graphs.read(Some(&space_id), gs_store::graph::Ledger::Nodes).unwrap();
		assert!(nodes.is_empty(), "stale facts from the old file version were dropped");
		let updated = file_in(&app.stores.spaces.get_space(&space_id).unwrap(), "f1").unwrap().clone();
		assert_eq!((updated["status"].as_str(), updated["factsSkipped"].as_bool(), updated["sourceId"].is_null()), (Some("ready"), Some(true), true));
	}
}
