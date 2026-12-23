//! The one writer of a space's mocks (mocks.ts).
//!
//! A mock belongs to one exam, quiz or interview deadline and asks the teacher twice: for its
//! questions when it is made (written from the deadline's facts and what it is like), and for its
//! grades when it ends (the mock writer). In between the learner takes it with no agent: answers
//! are saved as they type, a timed one can be paused (saves and runs are refused until it
//! resumes), and a code answer's examples run on this computer (`mock_runner`). Ending one and
//! its grades are in `mock_end`. One unfinished mock per deadline. Every change goes out as
//! "mocks-changed", except a saved answer: its page already has it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_agent::subagents::mock_writer::{MockRequest, write_mock_questions};
use gs_base::locks::LockKey;
use gs_base::{clock, ids, locale, text, time};
use gs_core::mocks::mock::{MockLanguage, MockState, MockView, is_timed, mock_format, mock_state, mock_summary, new_mock, pause_mock, resume_mock, start_mock, takes_mocks, with_answer};
use gs_core::mocks::mock_requests::mock_request_text;
use gs_json::{Json, js_number, json};

use super::mock_end::{ask_grades, current_mocks, deadline_of, end_at_its_time, end_if_over, finish, is_over, mock_label, mock_target};
use super::mock_runner::{run_examples, run_vars};
use super::mock_runs::{cancel_run, changed, is_running, mock_run_key, run_error, start_run};
use crate::App;
use crate::graph::progress::progress_for;
use crate::jobs::job_agent::job_agent;
use crate::outcome::{Outcome, Stop, refuse};
use crate::spaces::deadline_about;

/// The most of "what it is like" a questions request carries.
const ABOUT_MAX: i64 = 4000;
/// Facts per topic, and in all, a questions request names.
const FACTS_PER_TOPIC: usize = 5;
const FACTS_MAX: usize = 60;

/// Why a mock that has ended takes no more answers. The mock's page knows by these that it ended.
pub const TIME_IS_UP: &str = "Time is up.";
pub const NOT_RUNNING: &str = "This mock isn't running.";
/// Why a mock that is gone cannot be read. The mock's page knows by it that no save of an answer
/// can go through anymore, which a mock that is there but could not be read may still take.
pub const NO_SUCH_MOCK: &str = "No such mock";

fn done() -> Outcome<()> {
	Ok(())
}

/// The saved mock, or the 404.
fn mock_of(app: &App, space_id: &str, mock_id: &str) -> Outcome<Json> {
	match app.stores.mocks.read_mock(space_id, mock_id)? {
		Some(mock) => Ok(mock),
		None => refuse(NO_SUCH_MOCK),
	}
}

/// Mocks in one scope (a deadline's mocks, or the space-level mocks with no deadline) by number,
/// each ended first when its time ran out.
fn scope_mocks(app: &Arc<App>, space_id: &str, deadline_id: Option<&str>) -> Result<Vec<Json>, String> {
	Ok(current_mocks(app, space_id)?.into_iter().filter(|m| m["deadlineId"].as_str() == deadline_id).collect())
}

fn summary(app: &App, space_id: &str, mock: &Json) -> Json {
	let key = mock_run_key(space_id, mock["id"].str_or_empty());
	mock_summary(mock, is_running(app, &key), run_error(app, &key).as_deref())
}

/// A space's mocks (one deadline's, when given) as rows, newest first.
pub fn list_mocks(app: &Arc<App>, space_id: &str, deadline_id: Option<&str>) -> Outcome<Vec<Json>> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return refuse("No such space");
	}
	let mut mocks = current_mocks(app, space_id)?;
	mocks.retain(|m| deadline_id.is_none_or(|d| m["deadlineId"].as_str() == Some(d)));
	mocks.reverse();
	// Each deadline numbers its own mocks, so only the time orders one deadline's among another's.
	mocks.sort_by(|a, b| b["createdAt"].str_or_empty().cmp(a["createdAt"].str_or_empty()));
	Ok(mocks.iter().map(|m| summary(app, space_id, m)).collect())
}

/// What a deadline's mock is written from: its topics, the ones that most need work first, each
/// with up to FACTS_PER_TOPIC facts, those the deadline's files teach first (`{name, status, facts:
/// [{id, statement}]}`, FACTS_MAX facts in all).
fn deadline_topics(app: &App, space_id: &str, deadline_id: &str) -> Result<Vec<Json>, String> {
	let Some(progress) = progress_for(app, space_id, None)? else { return Ok(Vec::new()) };
	let Some(deadline) = progress["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)) else { return Ok(Vec::new()) };
	let topics: HashMap<&str, &Json> = progress["topics"].items().iter().map(|t| (t["id"].str_or_empty(), t)).collect();
	let statements: HashMap<&str, &Json> = progress["facts"].items().iter().map(|f| (f["id"].str_or_empty(), &f["statement"])).collect();
	let mut left = FACTS_MAX;
	let mut out = Vec::new();
	for t in deadline["topics"].items() {
		let Some(topic) = topics.get(t["id"].str_or_empty()) else { continue };
		// The writer sees only these few, so a topic that runs over many files must not fill them
		// with facts that are not on this deadline.
		let taught = t["taughtFacts"].items();
		let others = topic["members"].items().iter().filter(|id| !taught.contains(id));
		let facts: Vec<Json> = taught
			.iter()
			.chain(others)
			.filter_map(|id| Some(json!({ "id": id, "statement": statements.get(id.as_str()?)? })))
			.take(FACTS_PER_TOPIC.min(left))
			.collect();
		if facts.is_empty() {
			continue;
		}
		left -= facts.len();
		out.push(json!({ "name": topic["name"], "status": topic["status"], "facts": facts }));
	}
	Ok(out)
}

/// What a space-level mock is written from: the space's weakest or studied Graph topics with
/// facts, plus Path topics (weakest first) when no grouped facts cover them.
fn space_topics(app: &App, space_id: &str) -> Result<Vec<Json>, String> {
	let Some(progress) = progress_for(app, space_id, None)? else { return Ok(Vec::new()) };
	let statements: HashMap<&str, &Json> = progress["facts"].items().iter().map(|f| (f["id"].str_or_empty(), &f["statement"])).collect();
	let mut grouped: Vec<&Json> = progress["topics"].items().iter().filter(|t| !t["ungrouped"].truthy()).collect();
	grouped.sort_by(|a, b| {
		a["rate"]
			.as_f64()
			.unwrap_or(0.0)
			.partial_cmp(&b["rate"].as_f64().unwrap_or(0.0))
			.unwrap_or(Ordering::Equal)
			.then_with(|| locale::compare(a["name"].str_or_empty(), b["name"].str_or_empty()))
	});
	let mut left = FACTS_MAX;
	let mut out = Vec::new();
	let mut seen_names: HashSet<String> = HashSet::new();
	for topic in grouped {
		let facts: Vec<Json> = topic["members"]
			.items()
			.iter()
			.filter_map(|id| Some(json!({ "id": id, "statement": statements.get(id.as_str()?)? })))
			.take(FACTS_PER_TOPIC.min(left))
			.collect();
		if facts.is_empty() {
			continue;
		}
		left -= facts.len();
		seen_names.insert(topic["name"].str_or_empty().trim().to_lowercase());
		out.push(json!({ "name": topic["name"], "status": topic["status"], "facts": facts }));
	}
	if out.is_empty() && left > 0 {
		let ungrouped: Vec<Json> = progress["facts"]
			.items()
			.iter()
			.filter(|f| f["inLessons"].truthy() || !f["answers"].items().is_empty())
			.take(FACTS_PER_TOPIC.min(left))
			.map(|f| json!({ "id": f["id"], "statement": f["statement"] }))
			.collect();
		if !ungrouped.is_empty() {
			out.push(json!({ "name": "Studied topics", "status": "shaky", "facts": ungrouped }));
		}
	}
	let mut path_topics: Vec<&Json> = progress["path"]["topics"]
		.items()
		.iter()
		.filter(|t| !seen_names.contains(&t["name"].str_or_empty().trim().to_lowercase()))
		.collect();
	path_topics.sort_by(|a, b| {
		a["rate"]
			.as_f64()
			.unwrap_or(0.0)
			.partial_cmp(&b["rate"].as_f64().unwrap_or(0.0))
			.unwrap_or(Ordering::Equal)
			.then_with(|| locale::compare(a["name"].str_or_empty(), b["name"].str_or_empty()))
	});
	for topic in path_topics.into_iter().take(12) {
		out.push(json!({ "name": topic["name"], "status": topic["status"], "covers": topic["covers"], "facts": [] }));
	}
	Ok(out)
}

/// Makes the next mock for a deadline (`Some(id)`) or for the whole space (`None`), with
/// `questions` 1 to 10 and `minutes` 5 to 240 or None for no time limit, and asks the teacher for
/// its questions; returns the new mock's id.
pub fn create_mock(app: &Arc<App>, space_id: &str, deadline_id: Option<&str>, questions: &Json, minutes: Option<&Json>) -> Outcome<String> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let Some(record) = app.stores.spaces.get_space(space_id) else { return refuse("No such space") };
	if let Some(dl_id) = deadline_id {
		let Some(deadline) = record["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(dl_id)) else { return refuse("No such deadline") };
		if !takes_mocks(&deadline["kind"]) {
			return refuse("Mocks are for exams, quizzes and interviews.");
		}
		// The window offers none on a deadline marked done.
		if deadline["done"].truthy() {
			return refuse("This deadline is done.");
		}
	}
	let format = match mock_format(questions, minutes) {
		Ok(format) => format,
		Err(problem) => return refuse(problem),
	};
	// Mocks that cannot be read make no new one: an unfinished one may wait among them.
	let mocks = scope_mocks(app, space_id, deadline_id)?;
	if let Some(open) = mocks.iter().find(|m| mock_state(m) != MockState::Graded) {
		return refuse(format!("Finish Mock {} first.", js_number(open["n"].as_f64().unwrap_or(f64::NAN))));
	}
	match deadline_id {
		Some(dl_id) => {
			if deadline_about(app, space_id, dl_id).is_none() && deadline_topics(app, space_id, dl_id)?.is_empty() {
				return refuse("This deadline has no study facts and no \"What it's like\" yet.");
			}
		}
		None => {
			if space_topics(app, space_id)?.is_empty() {
				return refuse("Study a topic or build a path before taking a mock.");
			}
		}
	}
	let n = mocks.iter().filter_map(|m| m["n"].as_f64()).fold(0.0, f64::max) + 1.0;
	let mock = new_mock(&ids::uuid_hex("mock", 8), deadline_id, n, &format, &time::iso_now());
	app.stores.mocks.write_mock(space_id, &mock)?;
	ask_questions(app, space_id, &mock)?;
	Ok(mock["id"].str_or_empty().to_owned())
}

fn ask_questions(app: &Arc<App>, space_id: &str, mock: &Json) -> Result<(), String> {
	let deadline_id = mock["deadlineId"].as_str();
	let Some(target) = mock_target(app, space_id, mock) else { return Ok(()) };
	let topics = match deadline_id {
		Some(dl_id) => deadline_topics(app, space_id, dl_id)?,
		None => space_topics(app, space_id)?,
	};
	let about = deadline_id.and_then(|dl_id| deadline_about(app, space_id, dl_id)).map(|a| text::slice16(a["text"].str_or_empty(), 0, Some(ABOUT_MAX)));
	let asked: Vec<String> = app
		.stores
		.mocks
		.list_mocks(space_id)?
		.iter()
		.filter(|m| m["deadlineId"].as_str() == deadline_id)
		.flat_map(|m| m["questions"].items().iter().map(|q| q["title"].str_or_empty().to_owned()).collect::<Vec<_>>())
		.collect();
	let prompt = mock_request_text(&target, about.as_deref(), &mock["format"], &topics, &asked);
	let fact_ids: HashSet<String> = topics.iter().flat_map(|t| t["facts"].items().iter().filter_map(|f| f["id"].as_str().map(str::to_owned))).collect();
	let from_about = about.is_some() && fact_ids.is_empty();
	let (task_app, id, mock) = (app.clone(), space_id.to_owned(), mock.clone());
	start_run(app, space_id, &mock_run_key(space_id, mock["id"].str_or_empty()), move |signal| async move {
		let request = MockRequest { label: mock_label(&mock), prompt, signal };
		let questions = write_mock_questions(job_agent(&task_app).as_ref(), request, &mock["format"], fact_ids).await.map_err(|e| e.to_string())?;
		// The learner may have removed the mock meanwhile.
		let _guard = task_app.locks.lock(LockKey::Space(&id));
		if let Some(now) = task_app.stores.mocks.read_mock(&id, mock["id"].str_or_empty())?
			&& mock_state(&now) == MockState::Writing
		{
			let mut written = now.as_obj().cloned().unwrap_or_default();
			if from_about {
				written.insert("fromAbout", true);
			}
			written.insert("questions", questions);
			task_app.stores.mocks.write_mock(&id, &Json::Obj(written))?;
		}
		Ok(())
	});
	Ok(())
}

/// At start (the server's, or the app's shown window), every mock still waiting for its questions or
/// its grades asks for them again, since a request goes with the process that sent it: one made or
/// ended before the stop, and one whose time ran out while godspeed was closed (ended now). With no
/// agent picked, each waits for one. A mock still running is ended when its time runs out.
pub fn ask_waiting_mocks(app: &Arc<App>) {
	for record in app.stores.spaces.list_space_records() {
		let space_id = record["id"].str_or_empty();
		let _guard = app.locks.lock(LockKey::Space(space_id));
		// A space whose mocks cannot be read is passed over, so the other spaces' still ask.
		let mocks = match current_mocks(app, space_id) {
			Ok(mocks) => mocks,
			Err(why) => {
				eprintln!("[mocks] couldn't read the mocks of space {space_id} to ask again: {why}");
				continue;
			}
		};
		for mock in mocks {
			let key = mock_run_key(space_id, mock["id"].str_or_empty());
			// One ended just now asked already.
			if is_running(app, &key) {
				continue;
			}
			let asked = match mock_state(&mock) {
				MockState::Writing => ask_questions(app, space_id, &mock),
				MockState::Grading => ask_grades(app, space_id, &mock),
				MockState::Running => {
					end_at_its_time(app, space_id, &mock);
					continue;
				}
				_ => continue,
			};
			if let Err(error) = asked {
				// Kept as a request that failed, so the mock offers Try again and does not look as if the
				// teacher works on it.
				start_run(app, space_id, &key, move |_| async move { Err(error) });
			}
		}
	}
}

/// A mock as its own page shows it (core `MockView`), ended first when its time ran out.
pub fn mock_view(app: &Arc<App>, space_id: &str, mock_id: &str) -> Outcome<Json> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let saved = mock_of(app, space_id, mock_id)?;
	let Some(mock) = end_if_over(app, space_id, saved)? else { return refuse(NO_SUCH_MOCK) };
	let key = mock_run_key(space_id, mock_id);
	let deadline_name = deadline_of(app, space_id, &mock).map_or(Json::Null, |d| d["name"].clone());
	let view = MockView { space_id: space_id.to_owned(), deadline_name, mock, working: is_running(app, &key), error: run_error(app, &key) };
	Ok(view.to_json())
}

/// What the learner does on a mock's page.
pub enum MockAction {
	Start,
	/// `answer` is `{ text, language?, code, seconds }`.
	Answer { question_id: String, answer: Json },
	Pause,
	Resume,
	End,
	/// Ask the teacher again after a failed write or grading.
	Retry,
}

/// A running mock reached past its time: it ends now, and what came is refused.
fn time_is_up<T>(app: &Arc<App>, space_id: &str, mock: &Json) -> Outcome<T> {
	finish(app, space_id, mock)?;
	refuse(TIME_IS_UP)
}

/// Answers and code runs need a running mock with time left.
fn taking(app: &Arc<App>, space_id: &str, mock: &Json) -> Outcome<()> {
	match mock_state(mock) {
		MockState::Paused => refuse("This mock is paused."),
		MockState::Running if is_over(mock) => time_is_up(app, space_id, mock),
		MockState::Running => done(),
		_ => refuse(NOT_RUNNING),
	}
}

pub fn change_mock(app: &Arc<App>, space_id: &str, mock_id: &str, change: MockAction) -> Outcome<()> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let mock = mock_of(app, space_id, mock_id)?;
	let state = mock_state(&mock);
	let now = clock::now_ms();
	match change {
		MockAction::Start => {
			if state != MockState::Ready {
				return refuse("This mock can't be started.");
			}
			let running = start_mock(&mock, now);
			app.stores.mocks.write_mock(space_id, &running)?;
			end_at_its_time(app, space_id, &running);
			changed(app, space_id);
		}
		MockAction::Answer { question_id, answer } => {
			taking(app, space_id, &mock)?;
			app.stores.mocks.write_mock(space_id, &with_answer(&mock, &question_id, &answer))?;
		}
		MockAction::Pause => {
			if !is_timed(&mock) {
				return refuse("This mock has no time limit.");
			}
			taking(app, space_id, &mock)?;
			app.stores.mocks.write_mock(space_id, &pause_mock(&mock, now))?;
			changed(app, space_id);
		}
		MockAction::Resume => {
			if state != MockState::Paused {
				return refuse("This mock isn't paused.");
			}
			let running = resume_mock(&mock, now);
			app.stores.mocks.write_mock(space_id, &running)?;
			end_at_its_time(app, space_id, &running);
			changed(app, space_id);
		}
		MockAction::End => {
			if !matches!(state, MockState::Running | MockState::Paused) {
				return refuse(NOT_RUNNING);
			}
			finish(app, space_id, &mock)?;
		}
		MockAction::Retry => {
			if is_running(app, &mock_run_key(space_id, mock_id)) {
				return refuse("The teacher is still working on this mock.");
			}
			match state {
				MockState::Writing => ask_questions(app, space_id, &mock)?,
				MockState::Grading => ask_grades(app, space_id, &mock)?,
				_ => return refuse("There is nothing to try again."),
			}
		}
	}
	done()
}

/// Removes a mock, stopping its request (and a grading's code runs).
pub fn delete_mock(app: &App, space_id: &str, mock_id: &str) -> Outcome<()> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	mock_of(app, space_id, mock_id)?;
	cancel_run(app, &mock_run_key(space_id, mock_id));
	app.stores.mocks.remove_mock(space_id, mock_id)?;
	changed(app, space_id);
	done()
}

/// A deadline's mocks, read before the deadline is removed, so mocks that cannot be read refuse
/// the removal with nothing changed. The caller holds the space's lock until the mocks are removed.
pub(crate) fn deadline_mocks(app: &App, space_id: &str, deadline_id: &str) -> Result<Vec<Json>, String> {
	Ok(app.stores.mocks.list_mocks(space_id)?.into_iter().filter(|m| m["deadlineId"].as_str() == Some(deadline_id)).collect())
}

/// Removes a removed deadline's mocks (`deadline_mocks`); how many there were.
pub(crate) fn remove_deadline_mocks(app: &App, space_id: &str, mocks: &[Json]) -> Result<usize, String> {
	for mock in mocks {
		let mock_id = mock["id"].str_or_empty();
		cancel_run(app, &mock_run_key(space_id, mock_id));
		app.stores.mocks.remove_mock(space_id, mock_id)?;
	}
	if !mocks.is_empty() {
		changed(app, space_id);
	}
	Ok(mocks.len())
}

/// Every mock of a space, as its progress reads them. Read without the space's lock: progress is
/// read under a lesson's. A failed read is logged and reads as no mocks.
pub(crate) fn space_mocks(app: &App, space_id: &str) -> Vec<Json> {
	app.stores.mocks.list_mocks_unlocked(space_id).unwrap_or_else(|why| {
		eprintln!("[progress] couldn't read the mocks of space {space_id}: {why}");
		Vec::new()
	})
}

/// Runs a code question's examples on the learner's code, while the mock runs: a run outcome.
/// Dropping the future (the request went away) stops the run.
pub async fn run_mock_examples(app: &Arc<App>, space_id: &str, mock_id: &str, question_id: &str, code: &str, language: &Json) -> Outcome<Json> {
	let (question, language) = {
		let _guard = app.locks.lock(LockKey::Space(space_id));
		let mock = mock_of(app, space_id, mock_id)?;
		taking(app, space_id, &mock)?;
		let question = mock["questions"].items().iter().find(|q| q["id"].as_str() == Some(question_id)).filter(|q| q["kind"].as_str() == Some("code")).cloned();
		let Some(question) = question else { return refuse("No such code question") };
		let Some(language) = MockLanguage::parse(language) else { return refuse("Pick JavaScript or Python.") };
		(question, language)
	};
	let vars = run_vars(app, &[language]).await;
	run_examples(&app.own_runs, &app.paths.tmp, &vars, &question, code, language, None).await.map_err(Stop::Throw)
}

#[cfg(test)]
#[path = "mocks_tests.rs"]
mod tests;
