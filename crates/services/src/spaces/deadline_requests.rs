//! Deadline requests: the deadline page's asks, each one background run of the learner's agent
//! on one deadline. One request at a time per deadline, and none on a space godspeed checks
//! (`space_checks`); each start and end goes out as "deadline-request-changed". What godspeed
//! asked its agent about is kept in `data/deadline-requests.json` (`stores.asked`), with what the
//! old Talk chat asked.
//! A running request is background work: the activity feed lists it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gs_agent::subagents::deadline_request::{DeadlineRequest, run_deadline_request};
use gs_agent::tools::fn_tool::FnTool;
use gs_agent::tools::space_actions::{SpaceActions, deadline_request_tools};
use gs_base::events::EventKind;
use gs_base::tasks::detach;
use gs_base::text::composed;
use gs_base::clock;
use gs_core::contracts::chat::TALK_CHAT_ID;
use gs_core::spaces::deadline_requests::{AskedRecord, RequestKind, RequestedDeadline, asked_deadline_ids, request_text, requested_deadline};
use gs_core::spaces::space_shortcuts::unique_name;
use gs_core::spaces::space_tools::ToolOutcome;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::RunError;
use gs_json::{Json, json, stringify};
use parking_lot::Mutex;

use super::files::{deadlines_linking, is_teachers_copy, is_unseen};
use super::old_sheets::name_part;
use super::space_actions::{Mark, space_actions};
use super::space_checks::CheckWrites;
use crate::App;
use crate::app::settings_record::teacher_name;
use crate::jobs::job_agent::job_agent;
use crate::outcome::{Outcome, refuse};

/// Why a request changed nothing: the agent's own last line, or why its run stopped.
#[derive(Clone)]
enum Why {
	Said(String),
	Stopped(String),
}

struct Failed {
	kind: RequestKind,
	why: Why,
	links: String,
}

pub(crate) const BUSY: &str = "The teacher is still working on this deadline.";

/// A page request that runs now.
pub(super) struct PageRequest {
	pub kind: RequestKind,
	pub space_id: String,
	/// The file it writes: until it is there, no other request takes its name.
	pub file_name: Option<String>,
	/// Stops it.
	pub abort: Abort,
}

/// What runs now.
#[derive(Default)]
pub(super) struct Running {
	/// Page requests by deadline id.
	pub deadlines: HashMap<String, PageRequest>,
	/// The space godspeed checks, and what stops that check; one check at a time.
	pub checking: Option<(String, Abort)>,
}

/// The live requests, kept in memory only: a request does not outlive the server.
#[derive(Default)]
pub(crate) struct DeadlineRequestsState {
	pub(super) running: Mutex<Running>,
	/// Each running request's row in the activity feed, by its deadline's id (a check's by its
	/// space's).
	pub(super) rows: Mutex<Vec<Json>>,
	/// The last request from the page that changed nothing, why, and the deadline's links then.
	failed: Mutex<HashMap<String, Failed>>,
}

/// The deadline page asks for `kind` on one deadline.
pub fn request_deadline(app: &Arc<App>, space_id: &str, deadline_id: &str, kind: RequestKind) -> Outcome<()> {
	let Some(space) = app.stores.spaces.get_space(space_id) else { return refuse("Unknown space") };
	let Some(deadline) = space["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)) else { return refuse("Unknown deadline") };
	if !start(app, kind, requested_deadline(&space, deadline)) {
		return refuse(BUSY);
	}
	Ok(())
}

/// The deadline as it is saved now; None once it or its space is gone.
fn saved_deadline(app: &App, space_id: &str, deadline_id: &str) -> Option<Json> {
	let space = app.stores.spaces.get_space(space_id)?;
	space["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)).cloned()
}

/// The deadline's files and what it covers, to tell when the learner changed them.
fn links(app: &App, space_id: &str, deadline_id: &str) -> String {
	let deadline = saved_deadline(app, space_id, deadline_id).unwrap_or(Json::Null);
	stringify(&json!({ "fileIds": deadline["fileIds"], "leftOutIds": deadline["leftOutIds"], "source": deadline["source"], "aboutFileId": deadline["aboutFileId"] }))
}

/// What the deadline page shows: the request running on it (its kind), and the last one that
/// changed nothing, with what the agent said or why it stopped, until the deadline's files or
/// what it covers change.
pub fn deadline_request_view(app: &App, space_id: &str, deadline_id: &str) -> Json {
	let state = &app.spaces.requests;
	let running = state.running.lock().deadlines.get(deadline_id).map(|request| request.kind.name());
	let mut failed = state.failed.lock();
	if failed.get(deadline_id).is_some_and(|f| f.links != links(app, space_id, deadline_id)) {
		failed.remove(deadline_id);
	}
	let failed = failed.get(deadline_id).map(|f| match &f.why {
		Why::Said(said) => json!({ "kind": f.kind.name(), "said": said }),
		Why::Stopped(error) => json!({ "kind": f.kind.name(), "error": error }),
	});
	json!({ "running": running, "failed": failed })
}

/// What godspeed asked its agent about, as saved.
pub(super) fn read_record(app: &App) -> AskedRecord {
	app.stores.asked.read()
}

/// Changes the record for a note of what godspeed itself asked. A failed save is only logged: such a
/// note just stops the same ask from coming twice. An answer the learner gives is saved with
/// `stores.asked` directly, so a failed save reaches the screen.
pub(super) fn change_record(app: &App, change: impl FnOnce(&mut AskedRecord)) {
	if let Err(err) = app.stores.asked.update(change) {
		eprintln!("[spaces] could not save what was asked: {err}");
	}
}

/// The deadline ids asked about: the record's and the old Talk chat's (read only, never written).
pub(super) fn asked(app: &App, record: &AskedRecord) -> HashSet<String> {
	let mut ids: HashSet<String> = record.asked.iter().cloned().collect();
	if let Some(talk) = app.stores.chats.get_chat(TALK_CHAT_ID) {
		ids.extend(asked_deadline_ids(talk["messages"].items()));
	}
	ids
}

/// The overdue deadlines the learner said Not yet to (the overdue notice asks about each once).
pub fn overdue_asked(app: &App) -> Vec<String> {
	read_record(app).overdue_asked.into_iter().collect()
}

/// The learner said Not yet to an overdue deadline: the overdue notice never asks about it again.
pub fn not_yet(app: &App, space_id: &str, deadline_id: &str) -> Outcome<()> {
	let Some(space) = app.stores.spaces.get_space(space_id) else { return refuse("Unknown space") };
	if !space["deadlines"].items().iter().any(|d| d["id"].as_str() == Some(deadline_id)) {
		return refuse("Unknown deadline");
	}
	app.stores.asked.update(|r| {
		r.overdue_asked.insert(deadline_id.to_owned());
	})?;
	Ok(())
}

/// The running requests and check as activity feed rows, `{ id, title, startedAt }`, oldest first.
pub fn deadline_request_rows(app: &App) -> Vec<Json> {
	app.spaces.requests.rows.lock().clone()
}

fn changed(app: &App, deadline: &RequestedDeadline) {
	app.events.emit(EventKind::DeadlineRequestChanged, json!({ "spaceId": deadline.space_id, "deadlineId": deadline.id }));
	app.events.emit(EventKind::ActivityChanged, json!({}));
}

/// The file a request writes for a deadline: `usual`, or that name with the deadline's before it.
/// A write by the name of a file the teacher wrote replaces it, so a name is free only while no
/// file has it but this deadline's own, and no running request (`promised`) is about to write it.
fn free_file_name<'a>(usual: &str, space: &'a Json, deadline: &RequestedDeadline, promised: impl Iterator<Item = &'a str>) -> String {
	let own = |file: &Json| {
		let linked = deadlines_linking(space, file["id"].str_or_empty());
		is_teachers_copy(file) && !linked.is_empty() && linked.iter().all(|d| d["id"].as_str() == Some(deadline.id.as_str()))
	};
	let others = space["files"].items().iter().filter(|file| !own(file)).map(|file| file["name"].str_or_empty());
	let mut taken: HashSet<String> = others.chain(promised).map(|name| composed(name).to_lowercase()).collect();
	if !taken.contains(&usual.to_lowercase()) {
		return usual.to_owned();
	}
	let name = composed(&deadline.name.replace(is_unseen, ""));
	unique_name(&format!("{} {}", name_part(&name), usual.to_lowercase()), &mut taken)
}

/// Stops the request on a deadline that was removed. Its entry and row go when its task ends.
pub(super) fn cancel_deadline_request(app: &App, deadline_id: &str) {
	let abort = app.spaces.requests.running.lock().deadlines.get(deadline_id).map(|request| request.abort.clone());
	if let Some(abort) = abort {
		abort.abort();
	}
}

/// Stops the requests and the check of a space that was deleted. Their entries and rows go when
/// their tasks end.
pub(super) fn cancel_space_requests(app: &App, space_id: &str) {
	let aborts: Vec<Abort> = {
		let running = app.spaces.requests.running.lock();
		let requests = running.deadlines.values().filter(|request| request.space_id == space_id).map(|request| &request.abort);
		let check = running.checking.iter().filter(|(id, _)| id == space_id).map(|(_, abort)| abort);
		requests.chain(check).cloned().collect()
	};
	for abort in aborts {
		abort.abort();
	}
}

/// Starts the run unless one already runs on the deadline, godspeed checks its space, or the
/// deadline is gone.
fn start(app: &Arc<App>, kind: RequestKind, deadline: RequestedDeadline) -> bool {
	let abort = Abort::new();
	let file_name = {
		let mut running = app.spaces.requests.running.lock();
		if running.deadlines.contains_key(&deadline.id) || running.checking.as_ref().is_some_and(|(id, _)| *id == deadline.space_id) {
			return false;
		}
		// Read under the lock: a removal before it found no request to stop, and a later one finds this.
		if saved_deadline(app, &deadline.space_id, &deadline.id).is_none() {
			return false;
		}
		let file_name = kind.file_name().map(|usual| {
			// Read under the lock: a file that was written just now is in it, or still promised.
			let space = app.stores.spaces.get_space(&deadline.space_id).unwrap_or_default();
			let others = running.deadlines.values().filter(|other| other.space_id == deadline.space_id);
			free_file_name(usual, &space, &deadline, others.filter_map(|other| other.file_name.as_deref()))
		});
		running.deadlines.insert(deadline.id.clone(), PageRequest { kind, space_id: deadline.space_id.clone(), file_name: file_name.clone(), abort: abort.clone() });
		file_name
	};
	app.spaces.requests.failed.lock().remove(&deadline.id);
	let label = format!("Deadline: {} {}", deadline.space_name, deadline.name);
	app.spaces.requests.rows.lock().push(json!({ "id": deadline.id, "title": label, "startedAt": clock::now_ms() }));
	changed(app, &deadline);

	let writes = Arc::new(RunWrites::default());
	let tools = deadline_request_tools(&writing_actions(app, writes.clone(), Mark::Asked), kind != RequestKind::Coverage);
	let request = DeadlineRequest { label, prompt: request_text(kind, std::slice::from_ref(&deadline), file_name.as_deref()), tools: tools.into_iter().map(FnTool::into_arc).collect(), abort };
	let end = RequestEnd { app: app.clone(), deadline };
	detach("deadline-request", async move {
		let outcome = run_deadline_request(job_agent(&end.app).as_ref(), request).await;
		ended(&end, kind, outcome, writes.wrote.load(Ordering::SeqCst));
	});
	true
}

/// A coverage run that ended counts its deadline as asked. One that changed nothing says why on
/// the page. A deadline removed while the run worked on it has no page to say it on.
fn ended(end: &RequestEnd, kind: RequestKind, outcome: Result<String, RunError>, wrote: bool) {
	let d = &end.deadline;
	if saved_deadline(&end.app, &d.space_id, &d.id).is_none() {
		return;
	}
	if outcome.is_ok() && kind == RequestKind::Coverage {
		change_record(&end.app, |r| {
			r.asked.insert(d.id.clone());
		});
	}
	let why = match outcome {
		Ok(_) if wrote => return,
		Ok(text) => last_line(&text).map_or_else(|| Why::Stopped("it changed nothing".to_owned()), |line| Why::Said(line.to_owned())),
		Err(err) => Why::Stopped(err.to_string()),
	};
	end.app.spaces.requests.failed.lock().insert(d.id.clone(), Failed { kind, why, links: links(&end.app, &d.space_id, &d.id) });
}

/// What one run wrote. A check also limits what it writes and keeps copies for Undo.
#[derive(Default)]
pub(super) struct RunWrites {
	pub wrote: AtomicBool,
	pub check: Option<CheckWrites>,
}

/// The space tools, as the learner's agent; `writes` learns of each change that goes through.
pub(super) fn writing_actions(app: &Arc<App>, writes: Arc<RunWrites>, mark: Mark) -> SpaceActions {
	let actions = Arc::new(space_actions(app, Some(&teacher_name(app)), mark));
	let app = app.clone();
	Arc::new(move |name: &str, args: Json| {
		let (app, actions, name, writes) = (app.clone(), actions.clone(), name.to_owned(), writes.clone());
		Box::pin(async move {
			let before = match writes.check.as_ref().map(|check| check.before(&app, &name, &args)) {
				Some(Err(refusal)) => return ToolOutcome::Err(refusal),
				Some(Ok(before)) => before,
				None => None,
			};
			let outcome = actions.run(&name, &args).await.unwrap_or_else(|| ToolOutcome::Err(format!("{name} is not a space tool.")));
			if matches!(&outcome, ToolOutcome::Ok { changes, .. } if !changes.is_empty()) {
				writes.wrote.store(true, Ordering::SeqCst);
				if let (Some(check), Some(before)) = (&writes.check, before) {
					check.after(&app, &before);
				}
			}
			outcome
		})
	})
}

pub(super) fn last_line(text: &str) -> Option<&str> {
	text.lines().map(str::trim).rfind(|line| !line.is_empty())
}

/// Ends a request however its task ends: it is forgotten and the change announced.
struct RequestEnd {
	app: Arc<App>,
	deadline: RequestedDeadline,
}

impl Drop for RequestEnd {
	fn drop(&mut self) {
		let state = &self.app.spaces.requests;
		state.running.lock().deadlines.remove(&self.deadline.id);
		state.rows.lock().retain(|row| row["id"].as_str() != Some(&self.deadline.id));
		changed(&self.app, &self.deadline);
	}
}

#[cfg(test)]
mod tests {
	use gs_base::fsx;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	/// A space with one open exam and a ready study file: the app and the exam's id.
	fn one_exam(name: &str) -> (Arc<App>, String) {
		let app = test_app(&scratch_dir(name));
		let space = app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap();
		let id = space["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		let exam = app.stores.spaces.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2099-03-02" })).unwrap()["id"].str_or_empty().to_owned();
		(app, exam)
	}

	#[test]
	fn the_line_about_a_run_that_changed_nothing_goes_once_the_learner_links_files() {
		let (app, exam) = one_exam("deadline-requests-linked");
		let space = app.stores.spaces.list_space_records().remove(0);
		let space_id = space["id"].str_or_empty().to_owned();
		let end = RequestEnd { app: app.clone(), deadline: requested_deadline(&space, &space["deadlines"][0]) };
		ended(&end, RequestKind::Coverage, Ok("The files don't say.".to_owned()), false);
		drop(end);
		let said = r#"{"running":null,"failed":{"kind":"coverage","said":"The files don't say."}}"#;
		assert_eq!(stringify(&deadline_request_view(&app, &space_id, &exam)), said);
		assert_eq!(stringify(&deadline_request_view(&app, &space_id, &exam)), said, "it stays while nothing changes");
		assert!(read_record(&app).asked.contains(&exam), "a coverage run that ended counts as asked");
		app.stores.spaces.update_deadline(&space_id, &exam, &json!({ "fileIds": ["f1"] })).unwrap();
		assert_eq!(stringify(&deadline_request_view(&app, &space_id, &exam)), r#"{"running":null,"failed":null}"#);
	}

	#[test]
	fn a_page_request_waits_while_godspeed_checks_its_space() {
		let (app, exam) = one_exam("deadline-requests-checking");
		let space_id = app.stores.spaces.list_space_records()[0]["id"].str_or_empty().to_owned();
		app.spaces.requests.running.lock().checking = Some((space_id.clone(), Abort::new()));
		assert_eq!(request_deadline(&app, &space_id, &exam, RequestKind::Coverage), Err(crate::outcome::Stop::Refuse(BUSY.to_owned())));
	}

	#[tokio::test]
	async fn a_request_does_not_start_on_a_deadline_that_was_just_removed() {
		let (app, exam) = one_exam("deadline-requests-removed");
		let space = app.stores.spaces.list_space_records().remove(0);
		let asked = requested_deadline(&space, &space["deadlines"][0]);
		app.stores.spaces.remove_deadline(space["id"].str_or_empty(), &exam).unwrap();
		assert!(!start(&app, RequestKind::Coverage, asked));
		assert!(app.spaces.requests.running.lock().deadlines.is_empty());
	}

	#[test]
	fn not_yet_is_remembered_once_per_deadline() {
		let (app, exam) = one_exam("deadline-requests-not-yet");
		let space_id = app.stores.spaces.list_space_records()[0]["id"].str_or_empty().to_owned();
		fsx::write_json_atomic(&app.paths.data.join("deadline-requests.json"), &json!({ "version": 1, "asked": ["d_old"] })).unwrap();
		not_yet(&app, &space_id, &exam).unwrap();
		not_yet(&app, &space_id, &exam).unwrap();
		assert_eq!(overdue_asked(&app), [exam]);
		assert!(read_record(&app).asked.contains("d_old"), "a version 1 record keeps what it asked");
		assert_eq!(not_yet(&app, &space_id, "ddl_nope"), Err(crate::outcome::Stop::Refuse("Unknown deadline".to_owned())));
	}

	#[test]
	fn a_not_yet_that_was_not_saved_is_an_error() {
		let (app, exam) = one_exam("deadline-requests-not-yet-unsaved");
		let space_id = app.stores.spaces.list_space_records()[0]["id"].str_or_empty().to_owned();
		// A folder in the file's place makes every save fail.
		std::fs::create_dir_all(app.paths.data.join("deadline-requests.json")).unwrap();
		assert!(matches!(not_yet(&app, &space_id, &exam), Err(crate::outcome::Stop::Throw(_))));
	}
}
