//! godspeed scans spaces locally for free (zero AI tokens). Each minute, and at once when a
//! deadline is added, spaces with a reason (`core::spaces::deadline_requests`) are published as
//! waiting proposals. A background run of the learner's agent titled "Check: {space}" starts only
//! when the learner approves it (`run_approved_check`). One check runs at a time, never on a space
//! with a page request running. A run that ends well marks its reasons asked, even when it changed
//! nothing; one that fails marks nothing and leaves its space alone for an hour. A run that changed
//! something keeps, in memory, each changed deadline's copy before its first change and after its
//! last, goes out as "space-checked", and can be undone. What the learner changed between two of
//! the run's writes is never undone.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gs_agent::subagents::deadline_request::{DeadlineRequest, run_deadline_request};
use gs_agent::tools::fn_tool::FnTool;
use gs_agent::tools::space_actions::space_check_tools;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::{clock, ids, time};
use gs_core::spaces::check_lines::{DeadlineChange, FieldChange, change_lines};
use gs_core::spaces::deadline_requests::{Reason, check_text, space_reasons};
use gs_core::spaces::problem_list::{hides_new_list, is_as_left, own_list, problem_list};
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::RunError;
use gs_json::{Json, Obj, json};
use parking_lot::Mutex;

use super::deadline_requests::{RunWrites, asked, cancel_deadline_request, change_record, last_line, read_record, writing_actions};
use super::lifecycle::update_space;
use super::space_actions::Mark;
use crate::App;
use crate::app::agent_actions::record_check_undo;
use crate::app::settings_record::teacher_name;
use crate::graph::study_start::{path_for, path_lessons};
use crate::jobs::job_agent::job_agent;
use crate::outcome::{Outcome, Stop, refuse};
use crate::turns::homework::has_homework_lesson;

/// A space whose check failed is not checked again for this long.
const COOL_MS: i64 = 60 * 60_000;
/// The newest runs kept for Undo.
const RUNS_KEPT: usize = 20;

/// What a check may write: each tool with the arguments it may give. `update_space` is among its
/// tools only when the path is a reason.
const CHECK_WRITES: [(&str, &[&str]); 3] = [
	("add_space_deadline", &["space_id", "deadlines"]),
	("update_space_deadline", &["space_id", "deadline_id", "kind", "name", "date", "time", "file_ids", "left_out_ids", "add_file_ids", "add_left_out_ids", "source", "assignment_file_id", "about_file_id"]),
	("update_space", &["space_id", "path", "description"]),
];

/// The space fields a check may change, kept before and after like its deadlines.
const CHECK_FIELDS: [&str; 2] = ["path", "description"];

const GONE: &str = "This change can no longer be undone.";

/// What one run changed, oldest first: each deadline by id, and each space field. One that the
/// learner changed between two of the run's writes has an entry for each stretch.
#[derive(Default)]
struct Copies {
	deadlines: Vec<(String, DeadlineChange)>,
	fields: Vec<FieldChange>,
}

impl Copies {
	fn is_empty(&self) -> bool {
		self.deadlines.is_empty() && self.fields.is_empty()
	}
}

/// The newest entry of each thing in `entries`, by its `key`, with whether the learner changed that
/// thing between two of the run's writes.
fn newest<T>(entries: &[T], key: impl Fn(&T) -> &str) -> Vec<(&T, bool)> {
	let same = |a: &T, b: &T| key(a) == key(b);
	let last = entries.iter().enumerate().filter(|&(at, entry)| !entries[at + 1..].iter().any(|later| same(later, entry)));
	last.map(|(at, entry)| (entry, entries[..at].iter().any(|earlier| same(earlier, entry)))).collect()
}

struct CheckRun {
	id: String,
	space_id: String,
	copies: Copies,
	/// The deadlines (by id) and fields that an Undo put back before one of its saves failed.
	put_back: Vec<String>,
}

/// The checks' state, in memory only: Undo is gone after a restart.
#[derive(Default)]
pub(crate) struct SpaceChecksState {
	/// Spaces whose last check failed, and when they may be checked again.
	cooling: Mutex<HashMap<String, i64>>,
	/// The newest runs that changed something, oldest first.
	runs: Mutex<VecDeque<CheckRun>>,
	/// When the spaces were last scanned for reasons.
	scanned_at: Mutex<Option<i64>>,
	/// Pending check reasons detected locally (zero AI tokens), keyed by space id.
	pending: Mutex<HashMap<String, Vec<Reason>>>,
}

impl SpaceChecksState {
	/// Keeps a run for Undo as the newest, and lets the oldest go past `RUNS_KEPT`.
	fn keep(&self, run: CheckRun) {
		let mut runs = self.runs.lock();
		runs.push_back(run);
		if runs.len() > RUNS_KEPT {
			runs.pop_front();
		}
	}
}

/// A check's writes: only to its space, only with the arguments `CHECK_WRITES` lists.
pub(super) struct CheckWrites {
	space_id: String,
	copies: Mutex<Copies>,
}

impl CheckWrites {
	fn new(space_id: &str) -> CheckWrites {
		CheckWrites { space_id: space_id.to_owned(), copies: Mutex::new(Copies::default()) }
	}

	/// Err refuses the call; for a write, the space as it is before it.
	pub(super) fn before(&self, app: &App, name: &str, args: &Json) -> Result<Option<Json>, String> {
		let Some((_, allowed)) = CHECK_WRITES.iter().find(|(tool, _)| *tool == name) else { return Ok(None) };
		if args["space_id"].as_str() != Some(self.space_id.as_str()) {
			return Err(format!("This check changes only space {}.", self.space_id));
		}
		if let Some(key) = args.as_obj().into_iter().flat_map(Obj::keys).find(|key| !allowed.contains(&key.as_str())) {
			return Err(format!("{key} is not for this check."));
		}
		Ok(app.stores.spaces.get_space(&self.space_id))
	}

	/// After a write went through: each deadline and field it changed, against `before`. A copy is
	/// carried on only while the thing was still as the run left it.
	pub(super) fn after(&self, app: &App, before: &Json) {
		let Some(after) = app.stores.spaces.get_space(&self.space_id) else { return };
		let mut copies = self.copies.lock();
		for d in after["deadlines"].items() {
			let id = d["id"].str_or_empty();
			let was = before["deadlines"].items().iter().find(|b| b["id"].as_str() == Some(id));
			// A check writes no list, so one that moved followed another deadline's file.
			if was.is_some_and(|was| is_as_left(d, was, Some(was))) {
				continue;
			}
			match copies.deadlines.iter_mut().rfind(|(seen, _)| seen == id) {
				Some((_, change)) if was.is_some_and(|was| is_as_left(was, &change.after, change.before.as_ref())) => change.after = d.clone(),
				_ => {
					let waiting = before.get("waitingDeadline").filter(|w| w["id"].as_str() == Some(id)).cloned();
					copies.deadlines.push((id.to_owned(), DeadlineChange { before: was.cloned(), after: d.clone(), waiting }));
				}
			}
		}
		for key in CHECK_FIELDS {
			if before[key] == after[key] {
				continue;
			}
			match copies.fields.iter_mut().rfind(|f| f.key == key) {
				Some(change) if before[key] == change.after => change.after = after[key].clone(),
				_ => copies.fields.push(FieldChange { key, before: before[key].clone(), after: after[key].clone() }),
			}
		}
	}
}

/// The spaces are scanned at most this often.
const SCAN_MS: i64 = 60_000;

/// The minute's scan: detects spaces with check reasons locally (zero AI tokens) unless scanned
/// less than `SCAN_MS` ago.
pub fn check_spaces(app: &Arc<App>, now: i64) {
	if app.spaces.checks.scanned_at.lock().is_some_and(|at| now - at < SCAN_MS) {
		return;
	}
	check_spaces_now(app, now);
}

/// Scans every open space locally for check reasons (zero AI tokens) and publishes them as waiting
/// proposals instead of auto-running AI. The first call after an upgrade writes `since`, so older
/// files are never proposed.
pub fn check_spaces_now(app: &Arc<App>, now: i64) {
	*app.spaces.checks.scanned_at.lock() = Some(now);
	let detected = detect_pending(app, now);
	let mut pending = app.spaces.checks.pending.lock();
	if *pending != detected {
		*pending = detected;
		drop(pending);
		app.events.emit(EventKind::ProposalsChanged, json!({}));
	}
}

/// Computes every open space's local check reasons right now (zero AI tokens).
fn detect_pending(app: &Arc<App>, now: i64) -> HashMap<String, Vec<Reason>> {
	detect_pending_in(app, &app.stores.spaces.list_space_records(), now)
}

/// `detect_pending` over space records already loaded by the caller.
pub(crate) fn detect_pending_in(app: &Arc<App>, spaces: &[Json], now: i64) -> HashMap<String, Vec<Reason>> {
	let mut record = read_record(app);
	if record.since.is_none() {
		change_record(app, |r| {
			r.since.get_or_insert_with(|| time::iso(now));
		});
		record = read_record(app);
	}
	let mut skip = asked(app, &record);
	let busy: HashSet<String> = {
		let running = app.spaces.requests.running.lock();
		skip.extend(running.deadlines.keys().cloned());
		let checking = running.checking.iter().map(|(id, _)| id);
		running.deadlines.values().map(|request| &request.space_id).chain(checking).cloned().collect()
	};
	let cooling = app.spaces.checks.cooling.lock().clone();
	let mut found = HashMap::new();
	for space in spaces {
		let id = space["id"].str_or_empty();
		if busy.contains(id) || cooling.get(id).is_some_and(|until| now < *until) {
			continue;
		}
		let path = match path_for(app, id) {
			Ok(path) => path,
			Err(err) => {
				eprintln!("[space-check] reading the path of {id} failed: {err}");
				None
			}
		};
		let reasons = space_reasons(space, path.as_ref(), now, &record, &skip);
		if !reasons.is_empty() {
			found.insert(id.to_owned(), reasons);
		}
	}
	found
}

/// Current pending space checks, computed fresh locally (zero AI tokens) over space records
/// already loaded by the caller (one space scan total).
pub(crate) fn pending_checks_in(app: &Arc<App>, spaces: &[Json]) -> Vec<(Json, Vec<Reason>)> {
	let detected = detect_pending_in(app, spaces, clock::now_ms());
	*app.spaces.checks.pending.lock() = detected.clone();
	let mut out = Vec::new();
	for space in spaces {
		let id = space["id"].str_or_empty();
		if let Some(reasons) = detected.get(id) {
			out.push((space.clone(), reasons.clone()));
		}
	}
	out
}

const BUSY_SPACE: &str = "Another check or request is already running on this space.";

/// Runs a pending space check after the learner approves it.
pub fn run_approved_check(app: &Arc<App>, space_id: &str) -> Outcome<()> {
	let Some(space) = app.stores.spaces.get_space(space_id) else {
		return refuse("Unknown space");
	};
	{
		let running = app.spaces.requests.running.lock();
		if running.checking.is_some() {
			return refuse("Another space check is already running.");
		}
		// `detect_pending` leaves a busy space out, which reads as nothing to check.
		if running.deadlines.values().any(|request| request.space_id == space_id) {
			return refuse(BUSY_SPACE);
		}
	}
	let detected = detect_pending(app, clock::now_ms());
	let Some(reasons) = detected.get(space_id).cloned() else {
		return refuse("Nothing to check for this space.");
	};
	if !start_check(app, &space, reasons) {
		return refuse(BUSY_SPACE);
	}
	app.spaces.checks.pending.lock().remove(space_id);
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	Ok(())
}

/// Marks a pending space check's reasons as asked, so the check is not proposed again until
/// something new comes up. When that cannot be saved, the check stays proposed.
pub fn skip_check(app: &Arc<App>, space_id: &str) -> Outcome<()> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return refuse("Unknown space");
	}
	let detected = detect_pending(app, clock::now_ms());
	if let Some(reasons) = detected.get(space_id) {
		app.stores.asked.update(|r| r.mark(reasons))?;
	}
	app.spaces.checks.pending.lock().remove(space_id);
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	Ok(())
}

fn start_check(app: &Arc<App>, space: &Json, reasons: Vec<Reason>) -> bool {
	let space_id = space["id"].str_or_empty().to_owned();
	let abort = Abort::new();
	{
		let mut running = app.spaces.requests.running.lock();
		// Two approvals that arrive together both get here.
		if running.checking.is_some() || running.deadlines.values().any(|request| request.space_id == space_id) {
			return false;
		}
		// Read under the lock: a delete before it found no check to stop, and a later one finds this.
		if app.stores.spaces.get_space(&space_id).is_none() {
			return false;
		}
		running.checking = Some((space_id.clone(), abort.clone()));
	}
	let label = format!("Check: {}", space["name"].str_or_empty());
	app.spaces.requests.rows.lock().push(json!({ "id": space_id, "title": label, "startedAt": clock::now_ms() }));
	app.events.emit(EventKind::ActivityChanged, json!({}));

	let writes = Arc::new(RunWrites { check: Some(CheckWrites::new(&space_id)), ..RunWrites::default() });
	let path = reasons.iter().any(|r| matches!(r, Reason::Path { .. }));
	let actions = writing_actions(app, writes.clone(), Mark::Background);
	let tools = space_check_tools(&actions, path);
	let agent = teacher_name(app);
	let request = DeadlineRequest {
		label,
		prompt: check_text(space, &reasons),
		tools: tools.into_iter().map(FnTool::into_arc).collect(),
		abort,
	};
	let end = CheckEnd { app: app.clone(), space_id };
	detach("space-check", async move {
		let outcome = run_deadline_request(job_agent(&end.app).as_ref(), request).await;
		check_ended(&end, &reasons, outcome, &writes, &agent);
	});
	true
}

fn check_ended(end: &CheckEnd, reasons: &[Reason], outcome: Result<String, RunError>, writes: &RunWrites, agent: &str) {
	// The space was deleted while the check ran: nothing is left to undo, tell or check again.
	if end.app.stores.spaces.get_space(&end.space_id).is_none() {
		return;
	}
	let finished = outcome.is_ok();
	let said = match outcome {
		Ok(text) => {
			change_record(&end.app, |r| r.mark(reasons));
			last_line(&text).map(str::to_owned)
		}
		Err(err) => {
			eprintln!("[space-check] the check of {} stopped: {err}", end.space_id);
			end.app.spaces.checks.cooling.lock().insert(end.space_id.clone(), clock::now_ms() + COOL_MS);
			// The learner asked for this check, so the app says it did not finish.
			if matches!(err, RunError::Failed(_)) {
				end.app.events.emit(EventKind::SpaceChecked, json!({ "spaceId": end.space_id, "failed": true }));
			}
			None
		}
	};
	if let Some(check) = &writes.check {
		let kept = keep_run(&end.app, &end.space_id, std::mem::take(&mut *check.copies.lock()), agent, said.clone());
		// The learner asked for this check, so one that found nothing to change says so too.
		if finished && !kept {
			end.app.events.emit(EventKind::SpaceChecked, json!({ "spaceId": end.space_id, "agent": agent, "said": said }));
		}
	}
}

/// A run that changed something is kept for Undo and announced with its lines. Answers whether it
/// did.
fn keep_run(app: &App, space_id: &str, mut copies: Copies, agent: &str, said: Option<String>) -> bool {
	copies.deadlines.retain(|(_, c)| c.before.as_ref() != Some(&c.after));
	copies.fields.retain(|f| f.before != f.after);
	if copies.is_empty() {
		return false;
	}
	let record = app.stores.spaces.get_space(space_id).unwrap_or_default();
	let names: HashMap<String, String> = record["files"].items().iter().map(|f| (f["id"].str_or_empty().to_owned(), f["name"].str_or_empty().to_owned())).collect();
	let changes: Vec<DeadlineChange> = copies.deadlines.iter().map(|(_, c)| c.clone()).collect();
	let lines = change_lines(&changes, &copies.fields, &names);
	let id = ids::uuid_hex("chk", 12);
	app.spaces.checks.keep(CheckRun { id: id.clone(), space_id: space_id.to_owned(), copies, put_back: Vec::new() });
	app.events.emit(EventKind::SpaceChecked, json!({ "run": id, "spaceId": space_id, "agent": agent, "lines": lines, "said": said }));
	true
}

/// Whether undoing `change` would take work from the learner. Removing an added deadline deletes
/// its mocks and leaves its homework lesson without problems. Taking a sheet off another deadline
/// does the same to its homework lesson when the problems are on that sheet and the deadline had
/// none before. Its own list goes back with it, unless the learner posted it since a check took a
/// sheet off (`hides_new_list`).
fn has_work(app: &App, space_id: &str, deadline_id: &str, change: &DeadlineChange) -> Result<bool, String> {
	let Some(before) = &change.before else {
		let mocks = app.stores.mocks.list_mocks(space_id)?;
		return Ok(mocks.iter().any(|m| m["deadlineId"].as_str() == Some(deadline_id)) || has_homework_lesson(app, space_id, deadline_id));
	};
	let Some(space) = app.stores.spaces.get_space(space_id) else { return Ok(false) };
	let left = |d: &&Json| d["id"].as_str() == Some(deadline_id) && is_as_left(d, &change.after, Some(before));
	let Some(now) = space["deadlines"].items().iter().find(left) else { return Ok(false) };
	let files = space["files"].items();
	if hides_new_list(files, space["deadlines"].items(), before, &change.after, now) {
		return Ok(true);
	}
	let loses_list = !problem_list(&space, now).is_empty() && problem_list(&space, before).is_empty() && own_list(files, now).is_empty();
	Ok(loses_list && has_homework_lesson(app, space_id, deadline_id))
}

/// Undoes a check's changes that are still as it left them: a deadline it added is removed, any
/// other goes back to its copy from before. `{ undone, changedSince, inUse }`: how many went
/// back, the names of deadlines (or keys of fields) the learner changed since or between two of the
/// check's writes, and the names of deadlines kept for the learner's work on them (`has_work`), with
/// "path" when a lesson already teaches a topic the check added, which would lose its place. A
/// run is undone once, and the activity log lists it as the learner's. One whose saves failed can be
/// undone again, which goes on where it stopped.
pub fn undo_check(app: &Arc<App>, space_id: &str, run_id: &str) -> Outcome<Json> {
	// Held to the end, so no lesson or mock starts on a deadline between the look for one and the
	// deadline's removal.
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let run = {
		let mut runs = app.spaces.checks.runs.lock();
		let at = runs.iter().position(|r| r.id == run_id && r.space_id == space_id);
		at.and_then(|at| runs.remove(at))
	};
	let Some(mut run) = run else { return refuse(GONE) };
	let answer = undo_run(app, &mut run);
	if answer.is_err() {
		app.spaces.checks.keep(run);
	}
	answer
}

/// The ids of the topics `after`'s path has and `before`'s lacks.
fn new_topics<'a>(before: &Json, after: &'a Json) -> Vec<&'a str> {
	let had = |id: &str| before["topics"].items().iter().any(|t| t["id"].as_str() == Some(id));
	after["topics"].items().iter().filter_map(|t| t["id"].as_str()).filter(|id| !had(id)).collect()
}

/// `undo_check` for a run taken out of the list, under its space's lock.
fn undo_run(app: &Arc<App>, run: &mut CheckRun) -> Outcome<Json> {
	let space_id = run.space_id.as_str();
	let (mut changed_since, mut in_use) = (Vec::new(), Vec::new());
	// From the last change to the first, so each problem list finds its file as it left it.
	for ((id, change), edited) in newest(&run.copies.deadlines, |(id, _)| id.as_str()).into_iter().rev() {
		if run.put_back.contains(id) {
			continue;
		}
		let name = change.after["name"].str_or_empty().to_owned();
		if edited {
			changed_since.push(name);
			continue;
		}
		if has_work(app, space_id, id, change)? {
			in_use.push(name);
			continue;
		}
		if app.stores.spaces.restore_deadline(space_id, id, &change.after, change.before.as_ref(), change.waiting.as_ref())? {
			run.put_back.push(id.clone());
			if change.before.is_none() {
				cancel_deadline_request(app, id);
			}
		} else {
			changed_since.push(name);
		}
	}
	changed_since.reverse();
	in_use.reverse();
	for (FieldChange { key, before, after }, edited) in newest(&run.copies.fields, |f| f.key) {
		if run.put_back.iter().any(|done| done == key) {
			continue;
		}
		let now = app.stores.spaces.get_space(space_id).map(|s| s[*key].clone());
		if edited || now.as_ref() != Some(after) {
			changed_since.push((*key).to_owned());
			continue;
		}
		let added = if *key == "path" { new_topics(before, after) } else { Vec::new() };
		if !added.is_empty() && !path_lessons(app, space_id, &added).is_empty() {
			in_use.push((*key).to_owned());
			continue;
		}
		let mut patch = Obj::new();
		patch.insert(*key, before.clone());
		update_space(app, space_id, &Json::Obj(patch)).map_err(|f| Stop::Throw(f.error))?;
		run.put_back.push((*key).to_owned());
	}
	let name = app.stores.spaces.get_space(space_id).map(|s| s["name"].str_or_empty().to_owned()).unwrap_or_default();
	record_check_undo(app, space_id, &name);
	Ok(json!({ "undone": run.put_back.len(), "changedSince": changed_since, "inUse": in_use }))
}

/// Ends a check however its task ends: it is forgotten and the change announced. `checkEnded` tells
/// it apart from every other change to what is proposed.
struct CheckEnd {
	app: Arc<App>,
	space_id: String,
}

impl Drop for CheckEnd {
	fn drop(&mut self) {
		let state = &self.app.spaces.requests;
		state.running.lock().checking = None;
		state.rows.lock().retain(|row| row["id"].as_str() != Some(&self.space_id));
		self.app.events.emit(EventKind::ActivityChanged, json!({}));
		self.app.events.emit(EventKind::ProposalsChanged, json!({ "checkEnded": true }));
	}
}

#[cfg(test)]
mod tests {
	use gs_base::events::Event;
	use gs_base::fsx;
	use gs_core::spaces::deadline_requests::{RequestKind, requested_deadline};
	use gs_core::spaces::problem_list::{ListOwner, problems_of};
	use gs_core::spaces::space_tools::ToolOutcome;
	use gs_runtime::Usage;
	use gs_runtime::fake::{FakeAgent, FakeStep};
	use tokio::sync::mpsc::UnboundedReceiver;

	use super::super::deadline_requests::{PageRequest, deadline_request_rows, deadline_request_view, request_deadline};
	use super::*;
	use crate::app::agent_actions::recent_agent_actions;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::{delete_space, remove_space_deadline};
	use crate::turns::homework::create_homework;
	use crate::turns::lesson_problems::problems_view;

	/// A space with a ready study file and an open exam with nothing linked: its id and the exam's.
	fn space_with_exam(app: &Arc<App>) -> (String, String) {
		let id = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		let exam = app.stores.spaces.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap()["id"].str_or_empty().to_owned();
		(id, exam)
	}

	#[tokio::test]
	async fn the_first_check_writes_since_proposes_locally_and_runs_one_at_a_time_when_approved() {
		let root = scratch_dir("space-checks-start");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let other = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		fsx::write_json_atomic(&app.paths.data.join("deadline-requests.json"), &json!({ "version": 1, "asked": [] })).unwrap();
		check_spaces(&app, clock::now_ms());
		assert!(read_record(&app).since.is_some());
		assert!(app.spaces.requests.running.lock().checking.is_none(), "scan does not auto-run AI");
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id), "proposed locally for approval");
		run_approved_check(&app, &space_id).unwrap();
		assert_eq!(app.spaces.requests.running.lock().checking.as_ref().map(|(id, _)| id.as_str()), Some(space_id.as_str()));
		let rows = deadline_request_rows(&app);
		assert_eq!((rows.len(), rows[0]["id"].as_str(), rows[0]["title"].as_str()), (1, Some(space_id.as_str()), Some("Check: Wave Optics")));
		app.stores.spaces.save_files(&other, vec![json!({ "id": "f2", "origin": "copied", "name": "Algebra.md", "path": "f2/Algebra.md", "kind": "study", "contentFp": "y", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		app.stores.spaces.add_deadline(&other, &json!({ "kind": "exam", "name": "Quiz", "date": "2099-03-02" })).unwrap();
		check_spaces_now(&app, clock::now_ms());
		assert!(run_approved_check(&app, &other).is_err(), "one check at a time");
		assert_eq!(app.spaces.requests.running.lock().checking.as_ref().map(|(id, _)| id.as_str()), Some(space_id.as_str()));
	}

	#[tokio::test]
	async fn waits_scan_at_most_once_a_minute_and_a_new_deadline_scans_at_once() {
		let root = scratch_dir("space-checks-throttle");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		let t = clock::now_ms();
		check_spaces(&app, t);
		assert_eq!(*app.spaces.checks.scanned_at.lock(), Some(t), "nothing to check yet");
		app.stores.spaces.save_files(&space_id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap();
		check_spaces(&app, t + SCAN_MS - 1);
		assert!(app.spaces.checks.pending.lock().is_empty(), "a wait within the minute scans nothing");
		check_spaces(&app, t + SCAN_MS);
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id));
		app.spaces.checks.pending.lock().clear();
		*app.spaces.checks.scanned_at.lock() = Some(t + SCAN_MS);
		check_spaces_now(&app, t + SCAN_MS + 1);
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id), "a new deadline scans at once");
	}

	#[test]
	fn a_space_with_a_page_request_or_a_failed_check_waits() {
		let root = scratch_dir("space-checks-wait");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		runtime.block_on(async {
			let request = PageRequest { kind: RequestKind::Coverage, space_id: space_id.clone(), file_name: None, abort: Abort::new() };
			app.spaces.requests.running.lock().deadlines.insert("ddl_other".to_owned(), request);
			check_spaces(&app, clock::now_ms());
			assert!(app.spaces.checks.pending.lock().is_empty(), "a page request runs on the space");
			assert_eq!(run_approved_check(&app, &space_id), Err(crate::outcome::Stop::Refuse(BUSY_SPACE.to_owned())));
			app.spaces.requests.running.lock().deadlines.clear();
		});
		drop(runtime);

		let space = app.stores.spaces.get_space(&space_id).unwrap();
		let reasons = vec![Reason::Unlinked(requested_deadline(&space, &space["deadlines"][0]))];
		let writes = RunWrites::default();
		let end = CheckEnd { app: app.clone(), space_id: space_id.clone() };
		let mut events = app.events.subscribe();
		check_ended(&end, &reasons, Err(RunError::Failed("the agent went away".to_owned())), &writes, "Claude Code");
		assert!(read_record(&app).asked.is_empty(), "a failed run marks nothing");
		assert_eq!(events.try_recv().unwrap().payload, json!({ "spaceId": space_id, "failed": true }), "a failed run is announced");
		let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
		runtime.block_on(async {
			check_spaces_now(&app, clock::now_ms());
			assert!(app.spaces.checks.pending.lock().is_empty(), "the space cools for an hour");
			check_spaces(&app, clock::now_ms() + COOL_MS);
			assert!(app.spaces.checks.pending.lock().contains_key(&space_id), "and is proposed again after it");
		});
		drop(runtime);
		check_ended(&end, &reasons, Ok("Linked nothing.".to_owned()), &writes, "Claude Code");
		assert_eq!(read_record(&app).asked.into_iter().collect::<Vec<_>>(), [exam], "a run that ended well marks its reasons");
	}

	#[test]
	fn a_check_that_changed_nothing_is_announced_once_with_what_the_teacher_said() {
		let root = scratch_dir("space-checks-nothing");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let announced = |outcome: Result<String, RunError>| -> Vec<Json> {
			let writes = RunWrites { check: Some(CheckWrites::new(&space_id)), ..RunWrites::default() };
			let mut events = app.events.subscribe();
			check_ended(&CheckEnd { app: app.clone(), space_id: space_id.clone() }, &[], outcome, &writes, "Quigley");
			std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::SpaceChecked).map(|e| e.payload).collect()
		};
		let said = announced(Ok("I read the new file.\nMidterm 2 looks cancelled.\n".to_owned()));
		assert_eq!(said, [json!({ "spaceId": space_id, "agent": "Quigley", "said": "Midterm 2 looks cancelled." })]);
		assert_eq!(announced(Ok(String::new())), [json!({ "spaceId": space_id, "agent": "Quigley", "said": null })]);
		assert_eq!(announced(Err(RunError::Failed("the agent went away".to_owned()))), [json!({ "spaceId": space_id, "failed": true })], "a failure is told once, as a failure");
		assert!(announced(Err(RunError::Aborted)).is_empty(), "a stopped check says nothing");
	}

	fn check_run(app: &Arc<App>, space_id: &str) -> (Arc<RunWrites>, gs_agent::tools::space_actions::SpaceActions) {
		let writes = Arc::new(RunWrites { check: Some(CheckWrites::new(space_id)), ..RunWrites::default() });
		let actions = writing_actions(app, writes.clone(), Mark::Background);
		(writes, actions)
	}

	/// Keeps what the run changed for Undo, and gives its id.
	fn kept_run(app: &App, space_id: &str, writes: &RunWrites) -> String {
		keep_run(app, space_id, std::mem::take(&mut *writes.check.as_ref().unwrap().copies.lock()), "Claude Code", None);
		app.spaces.checks.runs.lock().back().unwrap().id.clone()
	}

	fn refusal(outcome: ToolOutcome) -> String {
		match outcome {
			ToolOutcome::Err(error) => error,
			ToolOutcome::Ok { .. } => panic!("it went through"),
		}
	}

	#[tokio::test]
	async fn a_check_writes_only_its_space_with_its_arguments_and_its_changes_are_marked_background() {
		let root = scratch_dir("space-checks-limits");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let (other, _) = space_with_exam(&app);
		let (writes, actions) = check_run(&app, &space_id);
		let done = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, "done": true })).await;
		assert_eq!(refusal(done), "done is not for this check.");
		let elsewhere = actions("add_space_deadline", json!({ "space_id": other, "deadlines": [{ "kind": "quiz", "name": "Quiz", "date": "2099-01-01" }] })).await;
		assert_eq!(refusal(elsewhere), format!("This check changes only space {space_id}."));
		assert!(!writes.wrote.load(std::sync::atomic::Ordering::SeqCst));
		let read = actions("read_space", json!({ "space_id": other })).await;
		assert!(matches!(read, ToolOutcome::Ok { .. }), "reading is not limited");
		let moved = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, "date": "2099-03-04" })).await;
		assert!(matches!(moved, ToolOutcome::Ok { .. }));
		let action = recent_agent_actions(&app).into_iter().find(|a| a["label"].as_str() == Some("Moving Final")).unwrap();
		assert_eq!(action["background"], json!(true));
	}

	#[tokio::test]
	async fn a_late_deadline_the_check_moves_to_a_coming_day_is_open_again() {
		let root = scratch_dir("space-checks-moved");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap()["id"].str_or_empty().to_owned();
		let late = app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2001-03-02", "done": true })).unwrap()["id"].str_or_empty().to_owned();
		assert!(crate::spaces::deadlines::list_open_deadlines(&app).is_empty());
		let (_writes, actions) = check_run(&app, &space_id);
		let moved = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": late, "date": "2099-03-04" })).await;
		assert!(matches!(moved, ToolOutcome::Ok { .. }));
		let open = crate::spaces::deadlines::list_open_deadlines(&app);
		assert_eq!((open.len(), open[0]["id"].as_str(), open[0]["done"].as_bool()), (1, Some(late.as_str()), Some(false)));
	}

	#[tokio::test]
	async fn undo_puts_back_what_is_still_as_the_check_left_it() {
		let root = scratch_dir("space-checks-undo");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let quiz = app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "quiz", "name": "Quiz 1", "date": "2099-01-10" })).unwrap();
		let quiz_id = quiz["id"].str_or_empty().to_owned();
		let before = app.stores.spaces.get_space(&space_id).unwrap();
		let mut events = app.events.subscribe();
		let (writes, actions) = check_run(&app, &space_id);
		let add = |name: &str, date: &str| json!({ "space_id": space_id, "deadlines": [{ "kind": "homework", "name": name, "date": date, "time": "23:59" }] });
		let added = |outcome: ToolOutcome| match outcome {
			ToolOutcome::Ok { value, .. } => value["deadlines"][0]["id"].str_or_empty().to_owned(),
			ToolOutcome::Err(error) => panic!("{error}"),
		};
		let hw5 = added(actions("add_space_deadline", add("HW 5", "2099-01-20")).await);
		let hw6 = added(actions("add_space_deadline", add("HW 6", "2099-01-27")).await);
		actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, "file_ids": ["f1"] })).await;
		actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, "date": "2099-03-05" })).await;
		actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": quiz_id, "name": "Quiz one" })).await;
		let end = CheckEnd { app: app.clone(), space_id: space_id.clone() };
		check_ended(&end, &[], Ok("Added HW 5 and HW 6.".to_owned()), &writes, "Claude Code");
		drop(end);
		let checked = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e.kind == EventKind::SpaceChecked).expect("announced");
		let run = checked.payload["run"].str_or_empty().to_owned();
		assert_eq!(checked.payload["lines"], json!(["Added HW 5, due Tue Jan 20 11:59 PM", "Added HW 6, due Tue Jan 27 11:59 PM", "Moved Final to Thu Mar 5", "Linked Notes.md to Final", "Renamed Quiz 1 to Quiz one"]));
		assert_eq!((checked.payload["agent"].as_str(), checked.payload["said"].as_str(), checked.payload["spaceId"].as_str()), (Some("Claude Code"), Some("Added HW 5 and HW 6."), Some(space_id.as_str())));

		// Since the check: the learner renamed the quiz again, and HW 6 got a mock.
		app.stores.spaces.update_deadline(&space_id, &quiz_id, &json!({ "name": "Quiz 1b" })).unwrap();
		app.stores.mocks.write_mock(&space_id, &gs_core::mocks::mock::new_mock("mock_00000001", Some(&hw6), 1.0, &json!({ "questions": 1 }), "t")).unwrap();
		assert_eq!(undo_check(&app, &space_id, "chk_nope"), Err(Stop::Refuse(GONE.to_owned())));
		let undone = undo_check(&app, &space_id, &run).unwrap();
		assert_eq!(undone, json!({ "undone": 2, "changedSince": ["Quiz one"], "inUse": ["HW 6"] }));
		let after = app.stores.spaces.get_space(&space_id).unwrap();
		let find = |id: &str| after["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(id)).cloned();
		assert_eq!(find(&exam), before["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(&exam)).cloned(), "the exam is as it was");
		assert!(find(&hw5).is_none() && find(&hw6).is_some());
		assert_eq!(find(&quiz_id).unwrap()["name"], json!("Quiz 1b"));
		assert_eq!(undo_check(&app, &space_id, &run), Err(Stop::Refuse(GONE.to_owned())), "a run is undone once");
	}

	/// HW 1 has a pasted list and no sheet, HW 2 one on the sheet the learner picked. The check gives
	/// HW 1 the wrong sheet and then another, the exam that wrong one too, and HW 2 another sheet.
	#[tokio::test]
	async fn undo_gives_a_deadline_its_problem_list_back_with_what_was_solved_since() {
		let root = scratch_dir("space-checks-undo-problems");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let spaces = &app.stores.spaces;
		let sheet = spaces.get_space(&space_id).unwrap()["files"][0].clone();
		let files = ["f1", "f2", "f3", "f4"].map(|id| {
			let mut file = sheet.clone();
			file.try_set("id", id).unwrap();
			file
		});
		spaces.save_files(&space_id, files.to_vec(), &[]).unwrap();
		let list = |text: &str, done: bool| json!([{ "number": "1", "title": "1", "text": text, "done": done }]);
		let [hw1, hw2] = ["HW 1", "HW 2"].map(|name| {
			let id = spaces.add_deadline(&space_id, &json!({ "kind": "homework", "name": name, "date": "2099-01-10" })).unwrap()["id"].str_or_empty().to_owned();
			spaces.save_problems(&space_id, ListOwner::Deadline(&id), &list(name, false)).unwrap();
			id
		});
		spaces.update_deadline(&space_id, &hw2, &json!({ "assignmentFileId": "f3" })).unwrap();

		let (writes, actions) = check_run(&app, &space_id);
		for (deadline, file) in [(&hw1, "f1"), (&exam, "f1"), (&hw1, "f2"), (&hw2, "f4")] {
			let set = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": deadline, "assignment_file_id": file })).await;
			assert!(matches!(set, ToolOutcome::Ok { .. }));
		}
		for (id, name) in [(&hw1, "HW 1"), (&hw2, "HW 2")] {
			create_homework(&app, &space_id, id).unwrap().unwrap();
			spaces.save_problems(&space_id, ListOwner::Deadline(id), &list(name, true)).unwrap();
		}
		let run = kept_run(&app, &space_id, &writes);
		assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": 3, "changedSince": [], "inUse": [] }));

		let record = spaces.get_space(&space_id).unwrap();
		let problems = |owner: ListOwner| Json::Arr(problems_of(&record, owner).to_vec());
		assert_eq!((problems(ListOwner::Deadline(&hw1)), problems(ListOwner::Deadline(&hw2))), (list("HW 1", true), list("HW 2", true)));
		assert_eq!(problems(ListOwner::File("f3")), list("HW 2", true), "on the sheet it was on before");
		for left in ["f1", "f2", "f4"] {
			assert_eq!(problems(ListOwner::File(left)), json!([]), "{left}: each list is kept once");
		}
		assert_eq!(problems(ListOwner::Deadline(&exam)), json!([]));
	}

	/// HW 1 and HW 2 are on one sheet, which holds HW 1's list, while HW 2 keeps its own unused. HW 3
	/// and HW 4 have a pasted list and no sheet. The check moves HW 1 to another sheet, so HW 2's
	/// list goes on the first one, and then HW 2 or not. HW 3 and HW 4 both get a third one.
	#[tokio::test]
	async fn undo_puts_each_list_back_where_it_was_when_a_sheet_had_two_deadlines() {
		for moves_both in [false, true] {
			let root = scratch_dir("space-checks-undo-shared");
			let app = test_app(&root);
			let (space_id, _) = space_with_exam(&app);
			let spaces = &app.stores.spaces;
			let sheet = spaces.get_space(&space_id).unwrap()["files"][0].clone();
			let files = ["f1", "f2", "f3", "f4"].map(|id| {
				let mut file = sheet.clone();
				file.try_set("id", id).unwrap();
				file
			});
			spaces.save_files(&space_id, files.to_vec(), &[]).unwrap();
			let list = |text: &str| json!([{ "number": "1", "title": "1", "text": text, "done": false }]);
			let ids = ["HW 1", "HW 2", "HW 3", "HW 4"].map(|name| {
				let id = spaces.add_deadline(&space_id, &json!({ "kind": "homework", "name": name, "date": "2099-01-10" })).unwrap()["id"].str_or_empty().to_owned();
				spaces.save_problems(&space_id, ListOwner::Deadline(&id), &list(name)).unwrap();
				id
			});
			for id in &ids[..2] {
				spaces.update_deadline(&space_id, id, &json!({ "assignmentFileId": "f1" })).unwrap();
			}
			let before = spaces.get_space(&space_id).unwrap();

			let (writes, actions) = check_run(&app, &space_id);
			let moves = [(&ids[0], "f2"), (&ids[2], "f3"), (&ids[3], "f3"), (&ids[1], "f4")];
			let count = if moves_both { 4 } else { 3 };
			for (deadline, file) in &moves[..count] {
				let set = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": deadline, "assignment_file_id": file })).await;
				assert!(matches!(set, ToolOutcome::Ok { .. }));
			}
			let run = kept_run(&app, &space_id, &writes);
			assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": count, "changedSince": [], "inUse": [] }));
			let after = spaces.get_space(&space_id).unwrap();
			assert_eq!((&after["deadlines"], &after["files"]), (&before["deadlines"], &before["files"]));
		}
	}

	/// The check adds HW 7 with a sheet, puts one on HW 8, which had none, and swaps HW 9's for
	/// another. The learner then works on all three.
	#[tokio::test]
	async fn undo_leaves_a_deadline_whose_homework_lesson_would_lose_its_problems() {
		let root = scratch_dir("space-checks-undo-homework");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let spaces = &app.stores.spaces;
		let sheet = spaces.get_space(&space_id).unwrap()["files"][0].clone();
		let files = ["f1", "f2", "f3", "f4"].map(|id| {
			let mut file = sheet.clone();
			file.try_set("id", id).unwrap();
			file
		});
		spaces.save_files(&space_id, files.to_vec(), &[]).unwrap();
		let list = |text: &str| json!([{ "number": "1", "title": "1", "text": text, "done": true }]);
		spaces.save_problems(&space_id, ListOwner::File("f3"), &list("The first sheet's")).unwrap();
		let homework = |name: &str| json!({ "kind": "homework", "name": name, "date": "2099-01-10" });
		let hw8 = spaces.add_deadline(&space_id, &homework("HW 8")).unwrap()["id"].str_or_empty().to_owned();
		let mut with_sheet = homework("HW 9");
		with_sheet.try_set("assignmentFileId", "f3").unwrap();
		let hw9 = spaces.add_deadline(&space_id, &with_sheet).unwrap()["id"].str_or_empty().to_owned();

		let (writes, actions) = check_run(&app, &space_id);
		let mut hw7 = homework("HW 7");
		hw7.try_set("assignment_file_id", "f1").unwrap();
		let ToolOutcome::Ok { value, .. } = actions("add_space_deadline", json!({ "space_id": space_id, "deadlines": [hw7] })).await else { panic!("not added") };
		let hw7 = value["deadlines"][0]["id"].str_or_empty().to_owned();
		for (deadline, file) in [(&hw8, "f2"), (&hw9, "f4")] {
			let set = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": deadline, "assignment_file_id": file })).await;
			assert!(matches!(set, ToolOutcome::Ok { .. }));
		}
		let run = kept_run(&app, &space_id, &writes);

		let lessons = [&hw7, &hw8, &hw9].map(|id| create_homework(&app, &space_id, id).unwrap().unwrap().chat);
		for id in [&hw7, &hw8, &hw9] {
			spaces.save_problems(&space_id, ListOwner::Deadline(id), &list("Solved since")).unwrap();
		}
		assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": 1, "changedSince": [], "inUse": ["HW 7", "HW 8"] }));
		let shown = lessons.map(|lesson| problems_view(&app, &lesson).unwrap()["problems"].clone());
		assert_eq!(shown, [list("Solved since"), list("Solved since"), list("The first sheet's")], "HW 9 has its own sheet's problems again");
	}

	/// The check takes the sheet with the problems off a homework. The learner then posts a list for
	/// it, also in place of one it kept unused behind the sheet's.
	#[tokio::test]
	async fn undo_leaves_a_list_posted_after_the_check_took_the_sheet_away() {
		for had_own in [false, true] {
			let root = scratch_dir("space-checks-undo-posted");
			let app = test_app(&root);
			let (space_id, _) = space_with_exam(&app);
			let spaces = &app.stores.spaces;
			let sheet = spaces.get_space(&space_id).unwrap()["files"][0]["id"].str_or_empty().to_owned();
			let list = |text: &str| json!([{ "number": "1", "title": "1", "text": text, "done": true }]);
			spaces.save_problems(&space_id, ListOwner::File(&sheet), &list("The sheet's")).unwrap();
			let homework = spaces.add_deadline(&space_id, &json!({ "kind": "homework", "name": "HW 1", "date": "2099-01-10" })).unwrap()["id"].str_or_empty().to_owned();
			if had_own {
				spaces.save_problems(&space_id, ListOwner::Deadline(&homework), &list("My first")).unwrap();
			}
			spaces.update_deadline(&space_id, &homework, &json!({ "assignmentFileId": sheet })).unwrap();
			let shown = || {
				let space = spaces.get_space(&space_id).unwrap();
				let deadline = space["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(homework.as_str())).unwrap();
				Json::from(problem_list(&space, deadline).to_vec())
			};
			assert_eq!(shown(), list("The sheet's"));
			let (writes, actions) = check_run(&app, &space_id);
			let set = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": homework, "assignment_file_id": null })).await;
			assert!(matches!(set, ToolOutcome::Ok { .. }));
			let run = kept_run(&app, &space_id, &writes);
			assert_eq!(shown(), if had_own { list("My first") } else { json!([]) });

			spaces.save_problems(&space_id, ListOwner::Deadline(&homework), &list("My own")).unwrap();
			assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": 0, "changedSince": [], "inUse": ["HW 1"] }));
			assert_eq!(shown(), list("My own"), "the learner's list still shows");
		}
	}

	/// With the mocks folder's read permission taken away, the added deadline cannot be removed
	/// safely, after the exam was already put back.
	#[cfg(unix)]
	#[tokio::test]
	async fn an_undo_that_failed_half_way_can_be_done_again() {
		use std::os::unix::fs::PermissionsExt;
		let root = scratch_dir("space-checks-undo-again");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		app.stores.mocks.write_mock(&space_id, &gs_core::mocks::mock::new_mock("mock_00000001", Some(&exam), 1.0, &json!({ "questions": 1 }), "t")).unwrap();
		let before = app.stores.spaces.get_space(&space_id).unwrap();
		let (writes, actions) = check_run(&app, &space_id);
		actions("add_space_deadline", json!({ "space_id": space_id, "deadlines": [{ "kind": "homework", "name": "HW 5", "date": "2099-01-20" }] })).await;
		actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, "date": "2099-03-05" })).await;
		let run = kept_run(&app, &space_id, &writes);

		let dir = app.paths.spaces.join(&space_id).join("mocks");
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
		let failed = undo_check(&app, &space_id, &run);
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert!(matches!(failed, Err(Stop::Throw(_))), "{failed:?}");
		assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": 2, "changedSince": [], "inUse": [] }), "the exam put back the first time counts");
		assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["deadlines"], before["deadlines"]);
		assert_eq!(undo_check(&app, &space_id, &run), Err(Stop::Refuse(GONE.to_owned())), "a run is undone once");
	}

	#[tokio::test]
	async fn undo_takes_back_the_files_a_check_added_and_left_out() {
		let root = scratch_dir("space-checks-undo-added");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let mut files = app.stores.spaces.get_space(&space_id).unwrap()["files"].items().to_vec();
		files.extend(["f2", "f3"].map(|id| json!({ "id": id, "origin": "copied", "name": format!("{id}.md"), "path": format!("{id}/{id}.md"), "kind": "study", "contentFp": id, "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })));
		app.stores.spaces.save_files(&space_id, files, &[]).unwrap();
		app.stores.spaces.update_deadline(&space_id, &exam, &json!({ "fileIds": ["f1"] })).unwrap();
		let before = app.stores.spaces.get_space(&space_id).unwrap()["deadlines"].clone();
		let (writes, actions) = check_run(&app, &space_id);
		for (key, id) in [("add_file_ids", "f2"), ("add_left_out_ids", "f3")] {
			let outcome = actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": exam, key: [id] })).await;
			assert!(matches!(outcome, ToolOutcome::Ok { .. }), "{key}");
		}
		let changed = app.stores.spaces.get_space(&space_id).unwrap()["deadlines"][0].clone();
		assert_eq!((&changed["fileIds"], &changed["leftOutIds"]), (&json!(["f1", "f2"]), &json!(["f3"])));
		let run = kept_run(&app, &space_id, &writes);
		assert_eq!(undo_check(&app, &space_id, &run).unwrap(), json!({ "undone": 1, "changedSince": [], "inUse": [] }));
		assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["deadlines"], before);
	}

	#[tokio::test]
	async fn undo_leaves_what_the_learner_changed_between_two_writes() {
		let root = scratch_dir("space-checks-undo-between");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let mut events = app.events.subscribe();
		let (writes, actions) = check_run(&app, &space_id);
		let change = |id: &str, key: &str, value: Json| {
			let mut args = json!({ "space_id": space_id, "deadline_id": id });
			args.try_set(key, value).unwrap();
			actions("update_space_deadline", args)
		};
		let ToolOutcome::Ok { value, .. } = actions("add_space_deadline", json!({ "space_id": space_id, "deadlines": [{ "kind": "homework", "name": "HW 5", "date": "2099-01-20" }] })).await else { panic!("not added") };
		let hw5 = value["deadlines"][0]["id"].str_or_empty().to_owned();
		change(&exam, "file_ids", json!(["f1"])).await;
		actions("update_space", json!({ "space_id": space_id, "description": "From the check" })).await;

		// The learner edits all three while the check still runs.
		app.stores.spaces.update_deadline(&space_id, &exam, &json!({ "name": "Final exam" })).unwrap();
		app.stores.spaces.update_deadline(&space_id, &hw5, &json!({ "name": "Homework 5" })).unwrap();
		app.stores.spaces.update_space(&space_id, &json!({ "description": "From the learner" })).unwrap();
		change(&exam, "date", json!("2099-03-05")).await;
		change(&hw5, "date", json!("2099-01-21")).await;
		actions("update_space", json!({ "space_id": space_id, "description": "From the learner, and more" })).await;

		let end = CheckEnd { app: app.clone(), space_id: space_id.clone() };
		check_ended(&end, &[], Ok("Moved two.".to_owned()), &writes, "Claude Code");
		drop(end);
		let checked = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e.kind == EventKind::SpaceChecked).expect("announced");
		let left = app.stores.spaces.get_space(&space_id).unwrap();
		let undone = undo_check(&app, &space_id, checked.payload["run"].str_or_empty()).unwrap();
		assert_eq!(undone["undone"], json!(0));
		assert_eq!(undone["inUse"], json!([]));
		let mut names = undone["changedSince"].strs();
		names.sort_unstable();
		assert_eq!(names, ["Final exam", "Homework 5", "description"], "each is named once");
		let after = app.stores.spaces.get_space(&space_id).unwrap();
		assert_eq!((&after["deadlines"], &after["description"]), (&left["deadlines"], &left["description"]), "nothing of the learner's is taken back");
	}

	#[test]
	fn a_changed_space_field_goes_back_like_a_deadline_and_only_the_newest_runs_are_kept() {
		let root = scratch_dir("space-checks-fields");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		app.stores.spaces.update_space(&space_id, &json!({ "description": "Grown" })).unwrap();
		for n in 0..=RUNS_KEPT {
			let copies = Copies { fields: vec![FieldChange { key: "description", before: json!(""), after: json!(format!("Grown {n}")) }], ..Copies::default() };
			keep_run(&app, &space_id, copies, "Claude Code", None);
		}
		let runs: Vec<String> = app.spaces.checks.runs.lock().iter().map(|r| r.id.clone()).collect();
		assert_eq!(runs.len(), RUNS_KEPT);
		let copies = Copies { fields: vec![FieldChange { key: "description", before: json!(""), after: json!("Grown") }], ..Copies::default() };
		keep_run(&app, &space_id, copies, "Claude Code", None);
		let newest = app.spaces.checks.runs.lock().back().unwrap().id.clone();
		assert_eq!(undo_check(&app, &space_id, &runs[0]), Err(Stop::Refuse(GONE.to_owned())), "the oldest went");
		assert_eq!(undo_check(&app, &space_id, &runs[1]).unwrap(), json!({ "undone": 0, "changedSince": ["description"], "inUse": [] }));
		assert_eq!(undo_check(&app, &space_id, &newest).unwrap(), json!({ "undone": 1, "changedSince": [], "inUse": [] }));
		assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["description"], json!(""));
		let logged = recent_agent_actions(&app).into_iter().filter(|a| a["label"].as_str() == Some("Undid the check of Wave Optics")).collect::<Vec<_>>();
		assert_eq!(logged.len(), 1, "one entry per undo, as the learner's (repeats within minutes fold)");
		assert_eq!(logged[0]["agent"], json!("you"));
	}

	#[tokio::test]
	async fn a_path_running_low_is_proposed_grown_and_undone() {
		let root = scratch_dir("space-checks-path");
		let app = test_app(&root);
		let topic = |i: usize| json!({ "id": format!("pth_{i}"), "name": format!("Topic {i}"), "covers": "c", "after": (0..i).map(|on| format!("pth_{on}")).collect::<Vec<_>>() });
		let path = json!({ "goal": "backend developer", "topics": (0..3).map(topic).collect::<Vec<_>>() });
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Backend", "path": path })).unwrap()["id"].str_or_empty().to_owned();
		check_spaces(&app, clock::now_ms());
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id), "3 topics, none strong");

		let (writes, actions) = check_run(&app, &space_id);
		let renamed = actions("update_space", json!({ "space_id": space_id, "name": "Backend 2" })).await;
		assert_eq!(refusal(renamed), "name is not for this check.");
		let grown = json!({ "goal": "backend developer", "topics": (0..5).map(|i| json!({ "name": format!("Topic {i}"), "covers": "c" })).collect::<Vec<_>>() });
		let went = actions("update_space", json!({ "space_id": space_id, "path": grown, "description": "From roadmap.sh" })).await;
		assert!(matches!(went, ToolOutcome::Ok { .. }));
		let links = |topic: usize| app.stores.spaces.get_space(&space_id).unwrap()["path"]["topics"][topic]["after"].clone();
		assert_eq!((links(2), links(3)), (json!(["pth_0", "pth_1"]), Json::Null), "a grown path sent without after keeps the map's links");
		let mut events = app.events.subscribe();
		let end = CheckEnd { app: app.clone(), space_id: space_id.clone() };
		check_ended(&end, &[], Ok("Added 2 topics.".to_owned()), &writes, "Claude Code");
		drop(end);
		let checked = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e.kind == EventKind::SpaceChecked).expect("announced");
		assert_eq!(checked.payload["lines"], json!(["Added 2 path topics", "Updated the description"]));
		assert_eq!(undo_check(&app, &space_id, checked.payload["run"].str_or_empty()).unwrap()["undone"], json!(2));
		let back = app.stores.spaces.get_space(&space_id).unwrap();
		assert_eq!((back["path"]["topics"].items().len(), back["description"].clone()), (3, json!("")));
	}

	#[tokio::test]
	async fn undo_keeps_a_grown_path_once_a_lesson_teaches_a_topic_it_added() {
		let root = scratch_dir("space-checks-path-studied");
		let app = test_app(&root);
		let topics = |count: usize| (0..count).map(|i| json!({ "name": format!("Topic {i}"), "covers": "c" })).collect::<Vec<_>>();
		let start = json!({ "goal": "backend developer", "topics": [{ "id": "pth_0", "name": "Topic 0", "covers": "c" }] });
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Backend", "path": start })).unwrap()["id"].str_or_empty().to_owned();
		let lesson_on = |topic: &str| {
			let lesson = app.stores.chats.create_chat("Study", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			app.stores.chats.save_tree(&lesson, &json!({ "nodes": [{ "id": topic, "title": "Topic" }], "edges": [] })).unwrap();
		};
		lesson_on("pth_0");
		for (studied, answer, left) in [(false, json!({ "undone": 2, "changedSince": [], "inUse": [] }), 1), (true, json!({ "undone": 1, "changedSince": [], "inUse": ["path"] }), 3)] {
			let (writes, actions) = check_run(&app, &space_id);
			let went = actions("update_space", json!({ "space_id": space_id, "path": { "goal": "backend developer", "topics": topics(3) }, "description": "From roadmap.sh" })).await;
			assert!(matches!(went, ToolOutcome::Ok { .. }));
			let run = kept_run(&app, &space_id, &writes);
			if studied {
				lesson_on(app.stores.spaces.get_space(&space_id).unwrap()["path"]["topics"][2]["id"].str_or_empty());
			}
			assert_eq!(undo_check(&app, &space_id, &run).unwrap(), answer, "a lesson on a topic from before the check does not count");
			let space = app.stores.spaces.get_space(&space_id).unwrap();
			assert_eq!((space["path"]["topics"].items().len(), space["description"].str_or_empty()), (left, ""), "the description goes back either way");
		}
	}

	#[tokio::test]
	async fn undo_leaves_an_old_preps_interview_waiting_for_its_date_again() {
		let root = scratch_dir("space-checks-waiting");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let waiting = json!({ "id": "ddl_0a1b2c3d4e5f", "name": "Larkspur loop", "aboutFileId": "f1", "fileIds": ["f1"] });
		app.stores.spaces.rewrite_space(&space_id, |r| {
			let mut next = r.clone();
			next.try_set("waitingDeadline", waiting.clone()).unwrap();
			next
		}).unwrap();
		let before = app.stores.spaces.get_space(&space_id).unwrap();
		for edited in [false, true] {
			let (writes, actions) = check_run(&app, &space_id);
			let added = actions("add_space_deadline", json!({ "space_id": space_id, "deadlines": [{ "kind": "interview", "name": "Onsite", "date": "2099-01-20" }] })).await;
			assert!(matches!(added, ToolOutcome::Ok { .. }));
			actions("update_space_deadline", json!({ "space_id": space_id, "deadline_id": "ddl_0a1b2c3d4e5f", "time": "14:00" })).await;
			assert!(app.stores.spaces.get_space(&space_id).unwrap().get("waitingDeadline").is_none(), "the interview took its place");
			let run = kept_run(&app, &space_id, &writes);
			if edited {
				app.stores.spaces.update_deadline(&space_id, "ddl_0a1b2c3d4e5f", &json!({ "name": "Final round" })).unwrap();
			}
			let undone = undo_check(&app, &space_id, &run).unwrap();
			let after = app.stores.spaces.get_space(&space_id).unwrap();
			if edited {
				assert_eq!(undone, json!({ "undone": 0, "changedSince": ["Onsite"], "inUse": [] }));
				assert!(after.get("waitingDeadline").is_none(), "it still has its date");
			} else {
				assert_eq!(undone, json!({ "undone": 1, "changedSince": [], "inUse": [] }));
				assert_eq!((&after["waitingDeadline"], &after["deadlines"]), (&waiting, &before["deadlines"]));
			}
		}
	}

	/// What the next check to end announces.
	async fn next_checked(events: &mut UnboundedReceiver<Event>) -> Json {
		let heard = async {
			loop {
				let event = events.recv().await.expect("the app is alive");
				if event.kind == EventKind::SpaceChecked {
					return event.payload;
				}
			}
		};
		tokio::select! {
			payload = heard => payload,
			() = clock::sleep(10_000) => panic!("the check never ended"),
		}
	}

	#[tokio::test]
	async fn a_check_runs_on_the_learner_s_agent_with_its_own_tools() {
		let root = scratch_dir("space-checks-agent");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		let call = |args: Json| FakeStep::Tool { name: "update_space_deadline".to_owned(), args };
		let agent = FakeAgent::new(vec![vec![
			call(json!({ "space_id": space_id, "deadline_id": exam, "done": true })),
			call(json!({ "space_id": space_id, "deadline_id": exam, "file_ids": ["f1"] })),
			FakeStep::Text("Linked Notes.md.".to_owned()),
		]]);
		use_runtime(&app, agent.runtime());
		let mut events = app.events.subscribe();
		check_spaces(&app, clock::now_ms());
		run_approved_check(&app, &space_id).unwrap();
		let checked = next_checked(&mut events).await;
		assert_eq!(checked["lines"], json!(["Linked Notes.md to Final"]));
		assert_eq!((checked["agent"].as_str(), checked["said"].as_str()), (Some("Teacher"), Some("Linked Notes.md.")), "the work is the teacher's");
		let results: Vec<Json> = agent.sent().into_iter().filter(|m| m["type"].as_str() == Some("tool_result")).collect();
		assert_eq!((results[0]["isError"].clone(), results[0]["content"][0]["text"].clone()), (json!(true), json!("done is not for this check.")));
		assert_eq!(recent_agent_actions(&app)[0]["background"], json!(true));
	}

	/// An agent that says nothing to its next two jobs until they are stopped.
	fn silent_agent(app: &Arc<App>) -> FakeAgent {
		let agent = FakeAgent::new(vec![vec![FakeStep::Silence], vec![FakeStep::Silence]]);
		use_runtime(app, agent.runtime());
		agent
	}

	async fn until(what: &str, done: impl Fn() -> bool) {
		for _ in 0..2000 {
			if done() {
				return;
			}
			clock::sleep(5).await;
		}
		panic!("{what}");
	}

	async fn agent_is_asked(agent: &FakeAgent) {
		until("the agent was never asked", || agent.sent().iter().any(|m| m["type"].as_str() == Some("send"))).await;
	}

	#[tokio::test]
	async fn deleting_a_space_stops_its_check_and_another_space_can_be_checked() {
		let root = scratch_dir("space-checks-deleted");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let (other, _) = space_with_exam(&app);
		let agent = silent_agent(&app);
		let mut events = app.events.subscribe();
		let space = app.stores.spaces.get_space(&space_id).unwrap();
		run_approved_check(&app, &space_id).unwrap();
		agent_is_asked(&agent).await;
		assert!(run_approved_check(&app, &other).is_err(), "one check at a time");

		delete_space(&app, &space_id).await.unwrap();
		until("the check goes on for a deleted space", || deadline_request_rows(&app).is_empty()).await;
		assert!(std::iter::from_fn(|| events.try_recv().ok()).all(|e| e.kind != EventKind::SpaceChecked), "nothing to tell about a deleted space");
		assert!(app.spaces.checks.cooling.lock().is_empty());
		assert!(!start_check(&app, &space, Vec::new()), "a check asked for just before the delete does not start after it");
		run_approved_check(&app, &other).unwrap();
	}

	#[tokio::test]
	async fn a_request_stops_with_its_deadline_and_with_its_space() {
		for whole_space in [false, true] {
			let root = scratch_dir("deadline-request-removed");
			let app = test_app(&root);
			let (space_id, exam) = space_with_exam(&app);
			let agent = silent_agent(&app);
			request_deadline(&app, &space_id, &exam, RequestKind::Coverage).unwrap();
			agent_is_asked(&agent).await;
			if whole_space {
				delete_space(&app, &space_id).await.unwrap();
			} else {
				remove_space_deadline(&app, &space_id, &exam).unwrap();
			}
			until("the request goes on for a removed deadline", || deadline_request_rows(&app).is_empty()).await;
			assert_eq!(deadline_request_view(&app, &space_id, &exam), json!({ "running": null, "failed": null }), "the whole space: {whole_space}");
		}
	}

	#[tokio::test]
	async fn a_check_stopped_at_its_limit_has_failed_and_marks_nothing() {
		let root = scratch_dir("space-checks-limit");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		let step = [
			FakeStep::Usage(Usage { input: 900, cached: 700, written: 0, output: 60 }),
			FakeStep::Text("Let me look at the next exam.".to_owned()),
			FakeStep::Tool { name: "read_space".to_owned(), args: json!({ "space_id": space_id }) },
		];
		let agent = FakeAgent::new(vec![step.iter().cloned().cycle().take(step.len() * 17).collect()]);
		use_runtime(&app, agent.runtime());
		let mut events = app.events.subscribe();
		check_spaces(&app, clock::now_ms());
		run_approved_check(&app, &space_id).unwrap();
		assert_eq!(next_checked(&mut events).await, json!({ "spaceId": space_id, "failed": true }));
		assert!(read_record(&app).asked.is_empty(), "its reasons are asked again later");
	}

	#[tokio::test]
	async fn skipping_a_proposed_check_marks_its_reasons_and_clears_it() {
		let root = scratch_dir("space-checks-skip");
		let app = test_app(&root);
		let (space_id, exam) = space_with_exam(&app);
		check_spaces(&app, clock::now_ms());
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id));
		skip_check(&app, &space_id).unwrap();
		assert!(app.spaces.checks.pending.lock().is_empty());
		assert_eq!(read_record(&app).asked.into_iter().collect::<Vec<_>>(), [exam]);
		assert!(pending_checks_in(&app, &app.stores.spaces.list_space_records()).is_empty(), "skipped reasons are not proposed again");
	}

	#[tokio::test]
	async fn a_skip_that_was_not_saved_is_an_error_and_keeps_the_check() {
		let root = scratch_dir("space-checks-skip-unsaved");
		let app = test_app(&root);
		let (space_id, _) = space_with_exam(&app);
		// A folder in the file's place makes every save fail.
		std::fs::create_dir_all(app.paths.data.join("deadline-requests.json")).unwrap();
		check_spaces(&app, clock::now_ms());
		assert!(matches!(skip_check(&app, &space_id), Err(crate::outcome::Stop::Throw(_))));
		assert!(app.spaces.checks.pending.lock().contains_key(&space_id));
	}
}
