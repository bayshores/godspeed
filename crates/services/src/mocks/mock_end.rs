//! A mock's end (mock-end.ts), by End mock or by its time limit, and the request for its grades.
//! A timed mock is ended when its time runs out, whether or not its page is open, and one whose
//! time ran out while godspeed was closed the next time it is read. So it never shows as running,
//! takes answers or holds back the next mock past its time. A paused mock is never ended that way:
//! its time is not running.

use std::collections::HashMap;
use std::sync::Arc;

use gs_agent::subagents::mock_writer::{MockRequest, grade_mock};
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::{clock, time};
use gs_core::mocks::mock::{MockLanguage, MockState, end_mock, is_answered, mock_state, seconds_left};
use gs_core::mocks::mock_requests::grade_request_text;
use gs_json::{Json, Obj, js_number, json};

use super::mock_runner::{run_examples, run_vars};
use super::mock_runs::{changed, mock_run_key, start_run};
use crate::App;
use crate::graph::progress::progress_for;
use crate::jobs::job_agent::job_agent;

/// How long past its time a running mock still takes the page's last save.
const LATE_SAVE_MS: i64 = 10_000;

pub(crate) fn mock_label(mock: &Json) -> String {
	format!("Mock {}", js_number(mock["n"].as_f64().unwrap_or(f64::NAN)))
}

/// The mock with its grades set (a field it has keeps its place).
fn with_grades_field(mock: &Json, grades: Json) -> Json {
	let mut out = mock.as_obj().cloned().unwrap_or_default();
	out.insert("grades", grades);
	Json::Obj(out)
}

/// The deadline a mock belongs to (`{name, kind}` as the requests name it); None once it is gone
/// or when the mock belongs to the whole space rather than a deadline.
pub(crate) fn deadline_of(app: &App, space_id: &str, mock: &Json) -> Option<Json> {
	let deadline_id = mock["deadlineId"].as_str()?;
	let record = app.stores.spaces.get_space(space_id)?;
	record["deadlines"].as_arr()?.iter().find(|d| d["id"].as_str() == Some(deadline_id)).cloned()
}

/// What the mock tests for prompt context: its deadline when tied to one, or the space itself
/// (`{name, kind: ""}`) for a space-level mock.
pub(crate) fn mock_target(app: &App, space_id: &str, mock: &Json) -> Option<Json> {
	if mock["deadlineId"].as_str().is_some() {
		return deadline_of(app, space_id, mock);
	}
	let record = app.stores.spaces.get_space(space_id)?;
	Some(json!({ "name": record["name"], "kind": "" }))
}

/// Every fact statement of the space's graph, by id.
fn fact_statements(app: &App, space_id: &str) -> Result<HashMap<String, String>, String> {
	let Some(progress) = progress_for(app, space_id, None)? else { return Ok(HashMap::new()) };
	Ok(progress["facts"].items().iter().filter_map(|f| Some((f["id"].as_str()?.to_owned(), f["statement"].str_or_empty().to_owned()))).collect())
}

/// Asks the teacher for an ended mock's grades. With nothing answered there is nothing to ask.
pub(crate) fn ask_grades(app: &Arc<App>, space_id: &str, mock: &Json) -> Result<(), String> {
	let Some(target) = mock_target(app, space_id, mock) else { return Ok(()) };
	let answered: Vec<Json> = mock["questions"].items().iter().filter(|q| is_answered(&mock["answers"][q["id"].str_or_empty()])).cloned().collect();
	if answered.is_empty() {
		app.stores.mocks.write_mock(space_id, &with_grades_field(mock, Json::Obj(Obj::new())))?;
		changed(app, space_id);
		return Ok(());
	}
	let facts = fact_statements(app, space_id)?;
	let (task_app, id, mock) = (app.clone(), space_id.to_owned(), mock.clone());
	start_run(app, space_id, &mock_run_key(space_id, mock["id"].str_or_empty()), move |signal| async move {
		let code_language = |q: &Json| MockLanguage::parse(&mock["answers"][q["id"].str_or_empty()]["language"]).filter(|_| q["kind"].as_str() == Some("code"));
		let languages: Vec<MockLanguage> = answered.iter().filter_map(code_language).collect();
		// Taken once for every answer, so a missing program has the login shell asked once.
		let vars = run_vars(&task_app, &languages).await;
		let mut runs = Obj::new();
		for q in &answered {
			// Removed meanwhile: the learner's programs need not run.
			if signal.is_aborted() {
				return Ok(());
			}
			if let Some(language) = code_language(q) {
				let code = mock["answers"][q["id"].str_or_empty()]["text"].str_or_empty();
				let run = run_examples(&task_app.own_runs, &task_app.paths.tmp, &vars, q, code, language, Some(&signal)).await?;
				runs.insert(q["id"].str_or_empty(), run);
			}
		}
		let prompt = grade_request_text(&target, &mock, &Json::Obj(runs), &facts);
		let request = MockRequest { label: mock_label(&mock), prompt, signal };
		let graded = grade_mock(job_agent(&task_app).as_ref(), request, &mock).await.map_err(|e| e.to_string())?;
		let _guard = task_app.locks.lock(LockKey::Space(&id));
		if task_app.stores.mocks.read_mock(&id, mock["id"].str_or_empty())?.is_some() {
			task_app.stores.mocks.write_mock(&id, &graded)?;
		}
		Ok(())
	});
	Ok(())
}

/// Ends a running or paused mock and asks for its grades: the mock as it is now, None once it is
/// removed. Read again under the lock, so a copy read before it is never written back: a mock
/// removed meanwhile stays removed, and one ended meanwhile keeps its grades.
pub(crate) fn finish(app: &Arc<App>, space_id: &str, seen: &Json) -> Result<Option<Json>, String> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let Some(mock) = app.stores.mocks.read_mock(space_id, seen["id"].str_or_empty())? else { return Ok(None) };
	if !matches!(mock_state(&mock), MockState::Running | MockState::Paused) {
		return Ok(Some(mock));
	}
	let now = clock::now_ms();
	// A running timed mock never ends later than its time ran out.
	let end = match (mock_state(&mock), mock["endsAt"].as_str().and_then(time::parse_date)) {
		(MockState::Running, Some(ends)) => now.min(ends),
		_ => now,
	};
	let ended = end_mock(&mock, end);
	app.stores.mocks.write_mock(space_id, &ended)?;
	changed(app, space_id);
	ask_grades(app, space_id, &ended)?;
	// With nothing answered it is graded already.
	Ok(Some(app.stores.mocks.read_mock(space_id, mock["id"].str_or_empty())?.unwrap_or(ended)))
}

/// A running timed mock whose time ran out, past the last save's grace. A paused one never is.
pub(crate) fn is_over(mock: &Json) -> bool {
	mock_state(mock) == MockState::Running && seconds_left(mock, (clock::now_ms() - LATE_SAVE_MS) as f64) == Some(0.0)
}

/// The mock, ended first when its time ran out; None once it is removed.
pub(crate) fn end_if_over(app: &Arc<App>, space_id: &str, mock: Json) -> Result<Option<Json>, String> {
	if is_over(&mock) { finish(app, space_id, &mock) } else { Ok(Some(mock)) }
}

/// Ends a running timed mock when its time runs out and the grace for its last save is over, from
/// whatever page the learner is on. By then a paused, ended or removed mock has nothing to end, and
/// a resumed one has its own wait.
pub(crate) fn end_at_its_time(app: &Arc<App>, space_id: &str, mock: &Json) {
	let Some(ends) = mock["endsAt"].as_str().and_then(time::parse_date) else { return };
	// The wait can last hours, so it does not keep a closed app's stores alive.
	let (app, space_id, mock_id) = (Arc::downgrade(app), space_id.to_owned(), mock["id"].str_or_empty().to_owned());
	detach("mocks", async move {
		clock::sleep_until(ends + LATE_SAVE_MS).await;
		let Some(app) = app.upgrade() else { return };
		let _guard = app.locks.lock(LockKey::Space(&space_id));
		let ended = app.stores.mocks.read_mock(&space_id, &mock_id).and_then(|mock| mock.map_or(Ok(None), |mock| end_if_over(&app, &space_id, mock)));
		if let Err(error) = ended {
			eprintln!("[mocks] couldn't end {mock_id} at its time: {error}");
		}
	});
}

/// The space's mocks by number, each ended first when its time ran out.
pub(crate) fn current_mocks(app: &Arc<App>, space_id: &str) -> Result<Vec<Json>, String> {
	let mocks = app.stores.mocks.list_mocks(space_id)?;
	Ok(mocks
		.into_iter()
		.filter_map(|mock| match end_if_over(app, space_id, mock.clone()) {
			Ok(now) => now,
			Err(error) => {
				eprintln!("[mocks] couldn't end {}: {error}", mock["id"].str_or_empty());
				Some(mock)
			}
		})
		.collect())
}
