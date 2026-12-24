//! Lesson deletion and the per-lesson coverage read (chats.ts). Deleting refuses while a turn or a
//! live job runs, true-cancels the lesson's extraction and waits it out, then purges the graph
//! traces, the record and the jobs under the lesson's lock.

use std::sync::Arc;

use gs_agent::subagents::aborts::is_job_live;
use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::contracts::chat::TALK_CHAT_ID;
use gs_core::graph::coverage::coverage_of;
use gs_core::graph::graph_deletion::ChatDeleteMode;
use gs_core::messages::input_events::{ChatInput, dismissed_answer_payload, input_appends};
use gs_core::messages::lesson_markers::{PLAN_ENDED, new_plan_ended_marker, new_plan_resumed_marker};
use gs_core::messages::native_messages::{self, dangling_question_of, new_answer_result};
use gs_core::messages::pending::tool_question_kind;
use gs_core::messages::role::is_custom;
use gs_core::session::plan::{LessonPlanState, plan_running_now};
use gs_core::study::topic_end::shown_openers;
use gs_json::{Json, json};
use gs_store::graph::Ledger;

use super::active_turns::{clear_turn_failure, is_turn_running};
use super::chat_handler::read_only;
use crate::App;
use crate::graph::extraction_runs::{abort_extraction, extraction_statuses, runs};
use crate::graph::graph::{delete_chat_from_graph, graph_revision};
use crate::jobs::discard_chat_deliveries;

/// True while chat `chat_id` ends with the learner's input and no reply after it
/// (`native_messages::awaits_reply`). False for a chat that cannot be read.
pub fn awaits_reply(app: &App, chat_id: &str) -> bool {
	app.stores.chats.get_chat(chat_id).is_some_and(|record| native_messages::awaits_reply(record["messages"].items()))
}

/// How long the wind-down may take before the caller is told to try again.
const WIND_DOWN_TIMEOUT_MS: i64 = 10_000;
const WIND_DOWN_POLL_MS: i64 = 50;
/// A lesson with a message that is null cannot be read.
pub(crate) const EMPTY_MESSAGE: &str = "A message in this lesson is empty.";

/// A refused delete or move: a machine code and the message.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
	pub code: &'static str,
	pub error: &'static str,
}

/// What a delete did.
pub struct Deleted {
	pub mode: ChatDeleteMode,
	pub stats: Json,
	pub jobs_removed: usize,
	pub graph_revision: f64,
}

/// The refusal when a turn or a live background job runs in this session.
pub(crate) fn running_work_blocker(app: &Arc<App>, chat_id: &str) -> Option<Refusal> {
	if is_turn_running(app, chat_id) {
		return Some(Refusal { code: "turn_in_flight", error: "A turn is running in this chat. Try again when it finishes." });
	}
	// A saved result without a live loop is pending data, not running work.
	let running = app.stores.jobs.list_jobs(chat_id).iter().any(|job| job["status"].as_str() == Some("running") && (!job["result"].truthy() || job_live(app, job)));
	running.then_some(Refusal { code: "jobs_running", error: "Background jobs are still running in this chat. Try again when they finish." })
}

fn job_live(app: &Arc<App>, job: &Json) -> bool {
	job["id"].as_str().is_some_and(|id| is_job_live(&app.jobs.aborts, id))
}

/// An extraction of the lesson runs: from its claim, before it lists itself in the dock, to its
/// last batch.
fn extracting(app: &App, chat_id: &str) -> bool {
	runs(app).in_flight(chat_id) || extraction_statuses(app).iter().any(|run| run["chatId"].as_str() == Some(chat_id))
}

fn winding_down() -> Refusal {
	Refusal { code: "extraction_winding_down", error: "This lesson is still finishing its graph work. Try again in a moment." }
}

/// Quiesces one lesson before a graph rewrite (a delete or a space move): refuses while a turn or
/// job runs, aborts and waits out its extraction. None: take the lesson's lock and check
/// `rewrite_blocker` under it, since a turn or an extraction may start before the lock is taken.
pub(crate) async fn quiesce_chat_for_rewrite(app: &Arc<App>, chat_id: &str) -> Option<Refusal> {
	if let Some(blocker) = running_work_blocker(app, chat_id) {
		return Some(blocker);
	}
	let deadline = clock::now_ms() + WIND_DOWN_TIMEOUT_MS;
	while extracting(app, chat_id) {
		// Aborted on every pass: each batch lists itself with a new abort when it starts.
		abort_extraction(app, chat_id);
		if clock::now_ms() > deadline {
			return Some(winding_down());
		}
		clock::sleep(WIND_DOWN_POLL_MS).await;
	}
	// A result wake or a worker may have started during the wind-down.
	running_work_blocker(app, chat_id)
}

/// The last check before a rewrite, under the lesson's lock: a turn begins under it and an
/// extraction reads the lesson under it, so neither can start until the rewrite is done.
pub(crate) fn rewrite_blocker(app: &Arc<App>, chat_id: &str) -> Option<Refusal> {
	running_work_blocker(app, chat_id).or_else(|| extracting(app, chat_id).then(winding_down))
}

fn no_lesson() -> Refusal {
	Refusal { code: "not_found", error: "No such lesson" }
}

/// Deletes a lesson: the gates, then the ledgers and the record (in that order, so a crash leaves a
/// deletable lesson, never live traces of a deleted one), then the jobs. A record that can't go
/// keeps its jobs, and nothing reads the jobs of a lesson that is gone.
pub async fn delete_chat_session(app: &Arc<App>, chat_id: &str, mode: ChatDeleteMode) -> Result<Result<Deleted, Refusal>, String> {
	// On its own task: a request whose client goes away is dropped at its next await, and once the
	// wind-down has aborted the lesson's extraction the delete must still finish.
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	gs_base::tasks::spawn("chat", async move { run_delete(&app, &chat_id, mode).await }).await.unwrap_or_else(|err| Err(err.to_string()))
}

async fn run_delete(app: &Arc<App>, chat_id: &str, mode: ChatDeleteMode) -> Result<Result<Deleted, Refusal>, String> {
	if chat_id == TALK_CHAT_ID {
		return Ok(Err(Refusal { code: "talk_kept", error: "The archived Talk chat cannot be deleted" }));
	}
	if app.stores.chats.get_chat(chat_id).is_none() {
		return Ok(Err(no_lesson()));
	}
	if let Some(blocker) = quiesce_chat_for_rewrite(app, chat_id).await {
		return Ok(Err(blocker));
	}
	// A turn begins under this lock, so none can start between the check and the removal. The
	// record is read again: a move may have changed its space during the wind-down.
	let _held = app.locks.lock(LockKey::Chat(chat_id));
	if let Some(blocker) = rewrite_blocker(app, chat_id) {
		return Ok(Err(blocker));
	}
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(Err(no_lesson())) };
	let scope = record["spaceId"].as_str();
	let stats = delete_chat_from_graph(app, scope, chat_id, mode)?;
	app.stores.chats.delete_chat(chat_id).map_err(|err| {
		eprintln!("[chat {chat_id}] could not delete the chat: {err}");
		"Couldn't delete this chat. Try again.".to_owned()
	})?;
	let jobs_removed = forget_deleted_chat(app, chat_id);
	Ok(Ok(Deleted { mode, stats: stats.to_json(), jobs_removed, graph_revision: graph_revision(app, scope) }))
}

/// Removes what is left of a chat whose record is gone: its job records, and what the services keep
/// in memory of it. How many jobs there were.
pub(crate) fn forget_deleted_chat(app: &App, chat_id: &str) -> usize {
	discard_chat_deliveries(app, chat_id);
	clear_turn_failure(app, chat_id);
	app.stores.jobs.delete_jobs_for_chat(chat_id)
}

/// Ends the active study plan in `chat_id` without starting a turn: dismisses any waiting check
/// question and skips any shown next-topic opener before appending `plan-ended`, then notifies
/// views. Returns the exact IDs of the tail messages appended (empty when no plan was running).
/// Refuses while a turn is running or when the chat is read-only.
pub fn end_chat_plan(app: &Arc<App>, chat_id: &str) -> Result<Vec<String>, String> {
	let added_ids = {
		let _held = app.locks.lock(LockKey::Chat(chat_id));
		if is_turn_running(app, chat_id) {
			return Err("Wait for the current reply to finish before ending the plan.".to_owned());
		}
		let Some(mut record) = app.stores.chats.get_chat(chat_id) else {
			return Err("Chat not found.".to_owned());
		};
		if let Some(why) = read_only(&record) {
			return Err(why.to_owned());
		}
		if !plan_running_now(&record) {
			return Ok(Vec::new());
		}
		let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
		let start_len = messages.len();
		while let Some(pending) = dangling_question_of(&messages) {
			if pending.tool_call_id.is_empty() {
				break;
			}
			let dismissed = dismissed_answer_payload(tool_question_kind(&pending.tool), pending.input["question"].str_or_empty());
			messages.push(new_answer_result(&pending.tool_call_id, &pending.tool, &dismissed, Some(&pending.input)));
		}
		let pending_openers: Vec<String> = shown_openers(&messages)
			.iter()
			.filter(|(_, opener)| opener.get("answer").is_none())
			.map(|(id, _)| id.clone())
			.collect();
		for topic_done_call_id in pending_openers {
			if let Some(obj) = record.as_obj_mut() {
				obj.insert("messages", messages.clone());
			}
			let appends = input_appends(&record, &ChatInput::OpenerAnswer { topic_done_call_id, answer: None }, &[]).map_err(|e| e.0)?;
			messages.extend(appends);
		}
		messages.push(new_plan_ended_marker());
		let added_ids: Vec<String> = messages[start_len..].iter().map(|m| m["id"].str_or_empty().to_owned()).collect();
		app.stores.chats.save_messages(chat_id, &messages)?;
		// Going on ends a reply that failed, and no turn starts here to end it.
		clear_turn_failure(app, chat_id);
		added_ids
	};
	if !added_ids.is_empty() {
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	}
	Ok(added_ids)
}

/// Computes the step hint (`"Step N: <title>"` or `"Step N"`) for the paused plan once resumed.
fn resumed_step_hint(messages: &[Json], tree: Option<&Json>) -> Option<String> {
	let mut probe = Vec::with_capacity(messages.len() + 1);
	probe.extend_from_slice(messages);
	probe.push(new_plan_resumed_marker(None));
	let bar = LessonPlanState::derive_parts(&probe, tree).step_bar?;
	if bar.total == 0 {
		return None;
	}
	let step = if bar.step > 0 { bar.step } else { (bar.done + 1).min(bar.total) };
	match bar.current_title.as_ref().and_then(Json::as_str).map(str::trim).filter(|t| !t.is_empty()) {
		Some(title) => Some(format!("Step {step}: {title}")),
		None => Some(format!("Step {step}")),
	}
}

/// Resumes a paused study plan while holding `LockKey::Chat(chat_id)`. Returns `true` when
/// messages were saved.
fn resume_chat_plan_locked(app: &Arc<App>, chat_id: &str, record: &Json) -> Result<bool, String> {
	let state = LessonPlanState::derive(record);
	if state.resumable_end_index.is_none() {
		return Ok(false);
	}
	let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
	if messages.last().is_some_and(|m| is_custom(m, PLAN_ENDED)) {
		messages.pop();
	} else {
		let tree = record.get("tree").filter(|t| !t.is_null());
		let hint = resumed_step_hint(&messages, tree);
		messages.push(new_plan_resumed_marker(hint.as_deref()));
	}
	app.stores.chats.save_messages(chat_id, &messages)?;
	// As in `end_chat_plan`: no turn starts here to end the reply that failed.
	clear_turn_failure(app, chat_id);
	Ok(true)
}

/// Undoes an immediate `end_chat_plan` by popping the exact tail messages it appended (restoring
/// the plan and any check or opener that `end_chat_plan` just dismissed) when zero messages landed
/// after it; otherwise cleanly falls back to `resume_chat_plan`.
pub fn undo_end_chat_plan(app: &Arc<App>, chat_id: &str, added_ids: &[String]) -> Result<(), String> {
	let changed = {
		let _held = app.locks.lock(LockKey::Chat(chat_id));
		if is_turn_running(app, chat_id) {
			return Err("Wait for the current reply to finish before resuming the plan.".to_owned());
		}
		let Some(record) = app.stores.chats.get_chat(chat_id) else {
			return Err("Chat not found.".to_owned());
		};
		if let Some(why) = read_only(&record) {
			return Err(why.to_owned());
		}
		let state = LessonPlanState::derive(&record);
		if state.resumable_end_index.is_none() {
			return Ok(());
		}
		let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
		let tail_matches = !added_ids.is_empty()
			&& messages.len() >= added_ids.len()
			&& messages[messages.len() - added_ids.len()..]
				.iter()
				.zip(added_ids)
				.all(|(m, expected)| !expected.is_empty() && m["id"].as_str() == Some(expected.as_str()));
		if tail_matches {
			messages.truncate(messages.len() - added_ids.len());
			app.stores.chats.save_messages(chat_id, &messages)?;
			true
		} else {
			resume_chat_plan_locked(app, chat_id, &record)?
		}
	};
	if changed {
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	}
	Ok(())
}

/// Resumes a paused study plan in `chat_id` without starting a turn: if no messages landed after
/// `plan-ended`, pops that trailing marker; otherwise appends `plan-resumed` with the restored
/// step hint (keeping any open free-chat quiz intact). Idempotent when not resumable; refuses
/// while a turn is running or when read-only.
pub fn resume_chat_plan(app: &Arc<App>, chat_id: &str) -> Result<(), String> {
	let changed = {
		let _held = app.locks.lock(LockKey::Chat(chat_id));
		if is_turn_running(app, chat_id) {
			return Err("Wait for the current reply to finish before resuming the plan.".to_owned());
		}
		let Some(record) = app.stores.chats.get_chat(chat_id) else {
			return Err("Chat not found.".to_owned());
		};
		if let Some(why) = read_only(&record) {
			return Err(why.to_owned());
		}
		resume_chat_plan_locked(app, chat_id, &record)?
	};
	if changed {
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	}
	Ok(())
}

/// The sidebar menu's coverage block for one lesson, derived per request.
pub fn session_coverage(app: &Arc<App>, record: &Json) -> Result<Json, String> {
	let chat_id = record["id"].str_or_empty();
	let entries = app.stores.graphs.read(record["spaceId"].as_str(), Ledger::Coverage)?;
	let messages = record["messages"].items();
	if messages.iter().any(Json::is_null) {
		return Err(EMPTY_MESSAGE.to_owned());
	}
	let cov = coverage_of(messages, &entries, chat_id);
	let mut last_folded_at: Option<&str> = None;
	for entry in entries.iter().filter(|e| e["chatId"].as_str() == Some(chat_id)) {
		let folded_at = entry["foldedAt"].str_or_empty();
		if last_folded_at.is_none_or(|last| folded_at > last) {
			last_folded_at = Some(folded_at);
		}
	}
	let running = extraction_statuses(app).iter().any(|run| run["kind"].as_str() == Some("chat") && run["chatId"].as_str() == Some(chat_id));
	Ok(json!({
		"totalMessages": cov.covered_count + cov.uncovered_count,
		"coveredCount": cov.covered_count,
		"uncoveredCount": cov.uncovered_count,
		"coveredTokens": cov.covered_tokens,
		"uncoveredTokens": cov.uncovered_tokens,
		"running": running,
		"lastFoldedAt": last_folded_at,
	}))
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gs_core::graph::coverage::message_fingerprint;
	use gs_json::stringify;
	#[cfg(unix)]
	use gs_store::jobs::CreateJobInit;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use gs_core::session::turn_cause::TurnCause;
	use crate::turns::active_turns::{begin_turn, remember_turn_failure, turn_failure};

	fn fact(id: &str, chat_id: &str) -> Json {
		json!({ "id": id, "name": id, "statement": id, "createdAt": "2030-01-01T00:00:00.000Z", "aliases": [], "provenance": [{ "chatId": chat_id, "messageId": "m1" }] })
	}

	/// Runs the delete on its own thread, as a request would.
	fn delete_on_another_thread(app: &Arc<App>, chat_id: &str) -> std::thread::JoinHandle<Result<Deleted, Refusal>> {
		let (app, chat_id) = (app.clone(), chat_id.to_owned());
		std::thread::spawn(move || {
			let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
			runtime.block_on(delete_chat_session(&app, &chat_id, ChatDeleteMode::DeleteNodes)).unwrap()
		})
	}

	#[test]
	fn a_fact_merged_while_a_lesson_is_deleted_stays() {
		let root = scratch_dir("delete-merge");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.graphs.append(None, Ledger::Nodes, &fact("n_gone", &chat_id)).unwrap();
		// An extraction's merge holds the graph while the delete arrives.
		let merging = app.locks.lock(LockKey::Graph(None));
		let delete = delete_on_another_thread(&app, &chat_id);
		std::thread::sleep(Duration::from_millis(100));
		app.stores.graphs.append(None, Ledger::Nodes, &fact("n_new", "chat_other")).unwrap();
		drop(merging);
		assert!(delete.join().unwrap().is_ok());
		let ids: Vec<String> = app.stores.graphs.read(None, Ledger::Nodes).unwrap().iter().map(|n| stringify(&n["id"])).collect();
		assert_eq!(ids, [r#""n_new""#]);
	}

	#[test]
	fn a_delete_waits_out_an_extraction_that_claimed_the_lesson_but_is_not_listed_yet() {
		let root = scratch_dir("delete-claimed");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		assert!(runs(&app).claim(&chat_id));
		let delete = delete_on_another_thread(&app, &chat_id);
		std::thread::sleep(Duration::from_millis(200));
		assert!(!delete.is_finished());
		runs(&app).release(&chat_id);
		assert!(delete.join().unwrap().is_ok());
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_delete_whose_request_goes_away_during_the_wind_down_still_finishes() {
		let root = scratch_dir("delete-gone");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		assert!(runs(&app).claim(&chat_id));
		// The window closes while the delete waits out the extraction.
		tokio::select! {
			_ = delete_chat_session(&app, &chat_id, ChatDeleteMode::DeleteNodes) => panic!("the delete ended before the extraction"),
			() = clock::sleep(100) => {}
		}
		runs(&app).release(&chat_id);
		for _ in 0..200 {
			if app.stores.chats.get_chat(&chat_id).is_none() {
				break;
			}
			clock::sleep(10).await;
		}
		assert!(app.stores.chats.get_chat(&chat_id).is_none());
	}

	#[test]
	fn a_turn_that_starts_while_a_delete_waits_refuses_the_delete() {
		let root = scratch_dir("delete-turn");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		// The learner's message is being written ahead of its turn.
		let writing = app.locks.lock(LockKey::Chat(&chat_id));
		let delete = delete_on_another_thread(&app, &chat_id);
		std::thread::sleep(Duration::from_millis(100));
		let _turn = begin_turn(&app, &chat_id, TurnCause::First).unwrap();
		drop(writing);
		assert_eq!(delete.join().unwrap().err().map(|refusal| refusal.code), Some("turn_in_flight"));
		assert!(app.stores.chats.get_chat(&chat_id).is_some());
	}

	#[tokio::test]
	async fn talk_chat_can_be_deleted_and_archived_talk_is_refused() {
		let root = scratch_dir("delete-talk");
		let app = test_app(&root);
		let talk = app.stores.chats.create_chat("Quick check", Some("talk"), None, None, &[]).unwrap();
		let talk_id = talk["id"].as_str().unwrap().to_owned();
		let res = delete_chat_session(&app, &talk_id, ChatDeleteMode::DeleteNodes).await.unwrap();
		assert!(res.is_ok());
		assert!(app.stores.chats.get_chat(&talk_id).is_none());

		let refused = delete_chat_session(&app, TALK_CHAT_ID, ChatDeleteMode::DeleteNodes).await.unwrap().err().unwrap();
		assert_eq!(refused.code, "talk_kept");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_delete_whose_record_cannot_be_removed_says_so_and_keeps_the_chat_and_its_jobs() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("delete-fails-chat");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Sets", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let job = app.stores.jobs.create_job(&CreateJobInit { kind: "pdf", chat_id: &chat_id, tool_call_id: "c1", activity: None, input: None }).unwrap();
		app.stores.jobs.update_job(job["id"].str_or_empty(), &json!({ "status": "done", "result": { "brief": "ok" } })).unwrap();
		set_writable(&app.paths.chats, false);
		let failed = delete_chat_session(&app, &chat_id, ChatDeleteMode::PreserveGraph).await;
		set_writable(&app.paths.chats, true);
		assert_eq!(failed.err().as_deref(), Some("Couldn't delete this chat. Try again."));
		assert!(app.stores.chats.get_chat(&chat_id).is_some());
		assert_eq!(app.stores.jobs.list_jobs(&chat_id).len(), 1, "a chat that stayed lost its jobs");

		let deleted = delete_chat_session(&app, &chat_id, ChatDeleteMode::PreserveGraph).await.unwrap().unwrap_or_else(|refusal| panic!("{refusal:?}"));
		assert_eq!(deleted.jobs_removed, 1);
		assert!(app.stores.chats.get_chat(&chat_id).is_none() && app.stores.jobs.list_jobs(&chat_id).is_empty());
	}

	#[test]
	fn the_covered_messages_reach_the_total_once_every_teacher_message_is_read() {
		let root = scratch_dir("coverage-full");
		let app = test_app(&root);
		let reply = json!({ "id": "m2", "role": "assistant", "content": [{ "type": "text", "text": "A set holds each thing once." }] });
		let record = json!({ "id": "chat_sets", "messages": [{ "id": "m1", "role": "user", "content": "What is a set?" }, reply.clone()] });
		let counts = || {
			let coverage = session_coverage(&app, &record).unwrap();
			(coverage["coveredCount"].as_f64(), coverage["totalMessages"].as_f64())
		};
		assert_eq!(counts(), (Some(0.), Some(1.)));
		let read = json!({ "chatId": "chat_sets", "fp": message_fingerprint(&reply, None), "tokens": 7, "foldedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.graphs.append(None, Ledger::Coverage, &read).unwrap();
		assert_eq!(counts(), (Some(1.), Some(1.)), "the learner's own message counts as one never read");
	}

	/// A study chat in a space of its own, since a chat in no space takes no write.
	fn study_chat(app: &App, title: &str) -> String {
		let space = app.stores.spaces.create_space(&json!({ "name": title })).unwrap();
		app.stores.chats.create_chat(title, Some("study"), space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned()
	}

	#[test]
	fn end_chat_plan_clears_active_plan_and_stop_at_checkpoint() {
		use gs_core::messages::role::is_custom;
		use gs_core::study::topic_end::lesson_stop;

		let plan_ended = new_plan_ended_marker()["customType"].str_or_empty().to_owned();
		let root = scratch_dir("end-plan-stop");
		let app = test_app(&root);
		let chat_id = study_chat(&app, "Bayes");
		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] });
		app.stores.chats.save_tree(&chat_id, &tree).unwrap();
		app.stores.chats
			.save_messages(
				&chat_id,
				&[
					json!({ "role": "user", "content": "Teach me regularization", "timestamp": 1 }),
					json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg" } }], "timestamp": 2 }),
					json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 10, "at": "2026-12-01T10:00:00.000Z" } }, "isError": false, "timestamp": 2 }),
				],
			)
			.unwrap();

		let before = app.stores.chats.get_chat(&chat_id).unwrap();
		assert!(plan_running_now(&before));
		assert!(lesson_stop(before["messages"].items(), Some(&tree)).is_some());

		let mut events = app.events.subscribe();
		end_chat_plan(&app, &chat_id).unwrap();
		let emitted: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
		assert!(emitted.iter().any(|e| e.kind == EventKind::RecordChanged && e.payload["chatId"] == json!(chat_id)));

		let after = app.stores.chats.get_chat(&chat_id).unwrap();
		assert!(!plan_running_now(&after));
		assert_eq!(lesson_stop(after["messages"].items(), Some(&tree)), None);
		assert!(is_custom(after["messages"].items().last().unwrap(), &plan_ended));
	}

	#[test]
	fn end_chat_plan_ends_the_failure_of_a_reply_that_could_not_start() {
		let root = scratch_dir("end-plan-failure");
		let app = test_app(&root);
		let chat_id = study_chat(&app, "Bayes");
		app.stores.chats.save_messages(&chat_id, &[json!({ "role": "user", "content": "Teach me", "timestamp": 1 })]).unwrap();
		remember_turn_failure(&app, &chat_id, "Claude Code took too long to open a session");
		assert_eq!(end_chat_plan(&app, &chat_id), Ok(Vec::new()));
		assert!(turn_failure(&app, &chat_id).is_some(), "with no plan to end, the failure stays");

		app.stores.chats.save_tree(&chat_id, &json!({ "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] })).unwrap();
		assert_eq!(end_chat_plan(&app, &chat_id).unwrap().len(), 1);
		assert_eq!(turn_failure(&app, &chat_id), None, "the old error would come back with the reload");
	}

	#[test]
	fn a_resumed_plan_ends_the_failure_of_the_reply_before_it() {
		use gs_core::messages::lesson_markers::PLAN_RESUMED;

		let root = scratch_dir("resume-plan-failure");
		let app = test_app(&root);
		for undone in [false, true] {
			let chat_id = study_chat(&app, "Bayes");
			app.stores.chats.save_tree(&chat_id, &json!({ "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] })).unwrap();
			app.stores.chats.save_messages(&chat_id, &[json!({ "id": "u1", "role": "user", "content": "Teach me", "timestamp": 1 })]).unwrap();
			let ended = end_chat_plan(&app, &chat_id).unwrap();
			let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].as_arr().unwrap().clone();
			messages.push(json!({ "id": "u2", "role": "user", "content": "One more thing", "timestamp": 2 }));
			messages.push(json!({ "id": "a2", "role": "assistant", "content": [], "stopReason": "error", "errorMessage": "limit", "timestamp": 3 }));
			app.stores.chats.save_messages(&chat_id, &messages).unwrap();
			remember_turn_failure(&app, &chat_id, "limit");

			if undone { undo_end_chat_plan(&app, &chat_id, &ended) } else { resume_chat_plan(&app, &chat_id) }.unwrap();
			assert_eq!(turn_failure(&app, &chat_id), None, "the old error would come back over the resumed plan");
			let resumed = app.stores.chats.get_chat(&chat_id).unwrap();
			assert!(is_custom(resumed["messages"].items().last().unwrap(), PLAN_RESUMED));
		}
	}

	#[test]
	fn end_chat_plan_dismisses_open_check_and_skips_shown_opener_before_plan_ended() {
		use gs_core::messages::role::{Role, is_custom};

		let plan_ended = new_plan_ended_marker()["customType"].str_or_empty().to_owned();
		let root = scratch_dir("end-plan-pending");
		let app = test_app(&root);
		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] });

		// 1. Open plan quiz check is dismissed before plan-ended.
		let quiz_chat = study_chat(&app, "Quiz");
		app.stores.chats.save_tree(&quiz_chat, &tree).unwrap();
		app.stores.chats
			.save_messages(
				&quiz_chat,
				&[
					json!({ "role": "user", "content": "Start", "timestamp": 1 }),
					json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "reg", "type": "check", "question": "What does lambda control?" } }], "timestamp": 2 }),
				],
			)
			.unwrap();
		end_chat_plan(&app, &quiz_chat).unwrap();
		let saved_quiz = app.stores.chats.get_chat(&quiz_chat).unwrap();
		let msgs = saved_quiz["messages"].items();
		assert!(!plan_running_now(&saved_quiz));
		assert_eq!(dangling_question_of(msgs), None, "zero dangling tool calls remain");
		let dismissed_idx = msgs.iter().position(|m| Role::ToolResult.is(m) && m["toolCallId"].as_str() == Some("q1")).unwrap();
		let ended_idx = msgs.iter().position(|m| is_custom(m, &plan_ended)).unwrap();
		assert!(dismissed_idx < ended_idx, "dismissed tool result lands before plan-ended");
		assert_eq!(msgs[dismissed_idx]["details"]["dismissed"], json!(true));
		assert_eq!(msgs[dismissed_idx]["details"]["kind"], json!("quiz"));
		assert_eq!(msgs[dismissed_idx]["isError"], json!(false));

		// 2. Shown unanswered opener is skipped before plan-ended.
		let opener_chat = study_chat(&app, "Opener");
		app.stores.chats.save_tree(&opener_chat, &tree).unwrap();
		app.stores.chats
			.save_messages(
				&opener_chat,
				&[
					json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": 1 }),
					json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 15, "at": "2026-12-01T10:00:00.000Z" } }, "isError": false, "timestamp": 1 }),
					json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg", "opener": { "lead": "Next, splits.", "quiz": { "question": "?", "type": "predict", "nodeId": "cv" } } } }], "timestamp": 2 }),
					json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Next, splits." }, "isError": false, "timestamp": 2 }),
					json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "c1", "at": "2026-12-01T10:01:00.000Z" }, "timestamp": 3 }),
				],
			)
			.unwrap();
		end_chat_plan(&app, &opener_chat).unwrap();
		let saved_opener = app.stores.chats.get_chat(&opener_chat).unwrap();
		let o_msgs = saved_opener["messages"].items();
		assert!(!plan_running_now(&saved_opener));
		assert!(shown_openers(o_msgs).iter().all(|(_, opener)| opener.get("answer").is_some()), "no unanswered opener waits");
		let skip_idx = o_msgs.iter().position(|m| is_custom(m, "opener-answer")).unwrap();
		let o_end_idx = o_msgs.iter().position(|m| is_custom(m, &plan_ended)).unwrap();
		assert!(skip_idx < o_end_idx, "opener skip lands before plan-ended");
		assert_eq!(o_msgs[skip_idx]["details"]["topicDoneCallId"], json!("t1"));
		assert!(o_msgs[skip_idx]["details"]["answer"].is_null());
	}

	#[test]
	fn end_chat_plan_refuses_while_running_is_noop_without_plan_and_preserves_kept_sentences() {
		use gs_core::study::kept::kept_sentences;

		let root = scratch_dir("end-plan-guards");
		let app = test_app(&root);
		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] });

		// 1. No running plan: clean idempotent no-op.
		let plain_id = study_chat(&app, "Plain");
		app.stores.chats.save_messages(&plain_id, &[json!({ "role": "user", "content": "Hello", "timestamp": 1 })]).unwrap();
		let mut events = app.events.subscribe();
		assert_eq!(end_chat_plan(&app, &plain_id), Ok(Vec::new()));
		assert_eq!(app.stores.chats.get_chat(&plain_id).unwrap()["messages"].items().len(), 1);
		assert!(events.try_recv().is_err(), "no-op emits no RecordChanged");

		// 2. Active turn refuses and leaves messages unchanged.
		let plan_id = study_chat(&app, "Planned");
		app.stores.chats.save_tree(&plan_id, &tree).unwrap();
		let keep = json!({ "text": "Lambda prices large weights; it does not cap them.", "phrase": "Price, not cap" });
		app.stores.chats
			.save_messages(
				&plan_id,
				&[
					json!({ "id": "m1", "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "reg", "question": "Q?", "keep": keep } }], "timestamp": 1 }),
					json!({ "id": "kc1", "role": "custom", "customType": "keep-check", "content": "", "display": false, "details": { "quizCallId": "q1", "keep": "shown", "fits": false, "phrase": true }, "timestamp": 2 }),
					json!({ "id": "r1", "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true, "answers": [] }, "timestamp": 3 }),
				],
			)
			.unwrap();
		let guard = begin_turn(&app, &plan_id, TurnCause::First).unwrap();
		let err = end_chat_plan(&app, &plan_id).unwrap_err();
		assert!(err.contains("Wait for the current reply"), "{err}");
		assert_eq!(app.stores.chats.get_chat(&plan_id).unwrap()["messages"].items().len(), 3);
		drop(guard);

		// 3. Ending the plan preserves all kept takeaways from before plan-ended.
		end_chat_plan(&app, &plan_id).unwrap();
		let ended = app.stores.chats.get_chat(&plan_id).unwrap();
		assert!(!plan_running_now(&ended));
		let kept = kept_sentences(&plan_id, ended["messages"].items());
		assert_eq!(kept.len(), 1);
		assert_eq!(kept[0].node_id, "reg");
		assert_eq!(kept[0].sentence["text"], json!("Lambda prices large weights; it does not cap them."));
		assert_eq!(kept[0].sentence["phrase"], json!("Price, not cap"));

		// Calling end_chat_plan a second time is idempotent.
		let count = ended["messages"].items().len();
		assert_eq!(end_chat_plan(&app, &plan_id), Ok(Vec::new()));
		assert_eq!(app.stores.chats.get_chat(&plan_id).unwrap()["messages"].items().len(), count);
	}

	#[test]
	fn undo_end_chat_plan_restores_dismissed_quiz_and_falls_back_after_free_chat() {
		use gs_core::messages::lesson_markers::PLAN_RESUMED;

		let root = scratch_dir("undo-resume-plan");
		let app = test_app(&root);
		let tree = json!({
			"nodes": [
				{ "id": "reg", "title": "Regularization" },
				{ "id": "cv", "title": "Cross-validation" },
			],
			"edges": [],
		});

		// 1. Immediate Undo pops dismissed quiz + plan-ended, restoring both the plan and the open quiz.
		let chat_id = study_chat(&app, "UndoQuiz");
		app.stores.chats.save_tree(&chat_id, &tree).unwrap();
		app.stores.chats
			.save_messages(
				&chat_id,
				&[
					json!({ "id": "u1", "role": "user", "content": "Start", "timestamp": 1 }),
					json!({ "id": "a1", "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "reg", "type": "check", "question": "What is lambda?" } }], "timestamp": 2 }),
				],
			)
			.unwrap();
		let added = end_chat_plan(&app, &chat_id).unwrap();
		assert_eq!(added.len(), 2, "dismissed toolResult + plan-ended marker");
		assert!(!plan_running_now(&app.stores.chats.get_chat(&chat_id).unwrap()));
		assert_eq!(dangling_question_of(app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items()), None);

		undo_end_chat_plan(&app, &chat_id, &added).unwrap();
		let restored = app.stores.chats.get_chat(&chat_id).unwrap();
		assert!(plan_running_now(&restored), "plan restored");
		assert_eq!(restored["messages"].items().len(), 2, "zero clutter left behind");
		assert_eq!(dangling_question_of(restored["messages"].items()).map(|q| q.tool_call_id), Some("q1".to_owned()), "open quiz restored");

		// 2. If free chat + open free-chat quiz landed after end_chat_plan, Undo falls back to resume_chat_plan,
		//    appending plan-resumed with step hint while keeping the free-chat quiz intact and answerable.
		let added_again = end_chat_plan(&app, &chat_id).unwrap();
		let mut msgs = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].as_arr().unwrap().clone();
		msgs.push(json!({ "id": "u2", "role": "user", "content": "Quick free chat", "timestamp": 3 }));
		msgs.push(json!({ "id": "a2", "role": "assistant", "content": [{ "type": "toolCall", "id": "q_free", "name": "quiz", "arguments": { "question": "Free check?" } }], "timestamp": 4 }));
		app.stores.chats.save_messages(&chat_id, &msgs).unwrap();

		undo_end_chat_plan(&app, &chat_id, &added_again).unwrap();
		let resumed = app.stores.chats.get_chat(&chat_id).unwrap();
		assert!(plan_running_now(&resumed));
		let last = resumed["messages"].items().last().unwrap();
		assert!(is_custom(last, PLAN_RESUMED));
		assert!(last["content"].str_or_empty().contains("Step 1: Regularization"), "{:?}", last["content"]);
		assert_eq!(dangling_question_of(resumed["messages"].items()).map(|q| q.tool_call_id), Some("q_free".to_owned()), "open free-chat quiz stays intact");

		// 3. Resume when trailing message is PLAN_ENDED pops it cleanly; calling again is idempotent.
		let simple_id = study_chat(&app, "ResumeSimple");
		app.stores.chats.save_tree(&simple_id, &tree).unwrap();
		app.stores.chats.save_messages(&simple_id, &[json!({ "id": "u1", "role": "user", "content": "Go", "timestamp": 1 })]).unwrap();
		end_chat_plan(&app, &simple_id).unwrap();
		assert_eq!(app.stores.chats.get_chat(&simple_id).unwrap()["messages"].items().len(), 2);
		resume_chat_plan(&app, &simple_id).unwrap();
		assert!(plan_running_now(&app.stores.chats.get_chat(&simple_id).unwrap()));
		assert_eq!(app.stores.chats.get_chat(&simple_id).unwrap()["messages"].items().len(), 1, "trailing plan-ended popped");
		let mut events = app.events.subscribe();
		assert_eq!(resume_chat_plan(&app, &simple_id), Ok(()));
		assert!(events.try_recv().is_err(), "idempotent resume emits no RecordChanged");

		// 4. Busy turn refuses resume_chat_plan and undo_end_chat_plan.
		let ids = end_chat_plan(&app, &simple_id).unwrap();
		let guard = begin_turn(&app, &simple_id, TurnCause::First).unwrap();
		assert!(resume_chat_plan(&app, &simple_id).unwrap_err().contains("Wait for the current reply"));
		assert!(undo_end_chat_plan(&app, &simple_id, &ids).unwrap_err().contains("Wait for the current reply"));
		drop(guard);
	}
}
