//! Typed views and `gs_services` actions for Mock Exam (`/space/mock/:spaceId/:mockId`).
//! Reuses `gs_core::mocks::mock` state/scoring functions so server and UI share one truth.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::tasks;
use gs_base::time;
use gs_core::mocks::mock::{MockLanguage, MockState, minutes_used, mock_state, question_result, solved_count};
use gs_json::Json;
use gs_services::mocks::mocks::{MockAction, change_mock, delete_mock, mock_view, run_mock_examples};
use gs_services::outcome::Stop;

use crate::derive::mock::{CodeFn, MockExample, ResultVerdict, SavedAnswer};

/// One question in a mock exam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MockQuestion {
	pub(crate) id: String,
	pub(crate) title: String,
	pub(crate) statement: String,
	pub(crate) body: QuestionBody,
}

impl MockQuestion {
	pub(crate) fn code_fn(&self) -> Option<&CodeFn> {
		match &self.body {
			QuestionBody::Code { fn_spec, .. } => Some(fn_spec),
			QuestionBody::Text => None,
		}
	}
}

/// Whether a mock question is answered in prose/math or runnable code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuestionBody {
	Text,
	Code { fn_spec: CodeFn, examples: Vec<MockExample> },
}

/// One graded question's verdict and teacher feedback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MockGrade {
	pub(crate) verdict: ResultVerdict,
	pub(crate) feedback: String,
}

/// One mock exam record as displayed across Waiting, Running, Paused, Grading, and Results.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MockRecord {
	pub(crate) id: SharedString,
	pub(crate) deadline_id: SharedString,
	pub(crate) n: u32,
	pub(crate) format_questions: usize,
	pub(crate) format_minutes: Option<u64>,
	pub(crate) from_about: bool,
	pub(crate) state: MockState,
	pub(crate) questions: Vec<MockQuestion>,
	pub(crate) answers: HashMap<String, SavedAnswer>,
	pub(crate) started_at_ms: Option<i64>,
	pub(crate) ends_at_ms: Option<i64>,
	pub(crate) paused_left: Option<u64>,
	pub(crate) pause_count: usize,
	pub(crate) paused_ms: f64,
	pub(crate) ended_at_ms: Option<i64>,
	pub(crate) ended_day_label: Option<SharedString>,
	pub(crate) minutes_used: Option<u64>,
	pub(crate) solved_count: usize,
	pub(crate) grades: Option<HashMap<String, MockGrade>>,
}

impl MockRecord {
	/// Whole seconds left on a timed mock at `now_ms`, or `None` when untimed.
	pub(crate) fn seconds_left(&self, now_ms: i64) -> Option<u64> {
		let minutes = self.format_minutes?;
		Some(match self.state {
			MockState::Writing | MockState::Ready => minutes.saturating_mul(60),
			MockState::Paused => self.paused_left.unwrap_or(0),
			MockState::Running | MockState::Grading | MockState::Graded => match self.ends_at_ms {
				Some(ends_at) if ends_at > now_ms => ((ends_at - now_ms) as f64 / 1000.0).ceil().max(0.0) as u64,
				_ => 0,
			},
		})
	}

	/// Total closed pause duration rounded to whole seconds.
	pub(crate) fn pause_seconds(&self) -> u64 {
		(self.paused_ms / 1000.0).round().max(0.0) as u64
	}

	/// Verdict for question `id`, or `ResultVerdict::Blank` when graded with no answer.
	pub(crate) fn verdict_of(&self, id: &str) -> ResultVerdict {
		self.grades.as_ref().and_then(|g| g.get(id)).map_or(ResultVerdict::Blank, |g| g.verdict)
	}
}

/// Full view returned by `gs_services::mocks::mocks::mock_view`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MockViewRecord {
	pub(crate) space_id: SharedString,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) deadline_name: Option<SharedString>,
	pub(crate) mock: MockRecord,
	pub(crate) working: bool,
	pub(crate) error: Option<SharedString>,
}

/// Outcome of running one example in `run_mock_examples`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExampleRunRecord {
	pub(crate) returned: Option<String>,
	pub(crate) error: Option<String>,
	pub(crate) passed: bool,
}

/// Full result of `run_mock_examples`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunOutcomeRecord {
	pub(crate) examples: Vec<ExampleRunRecord>,
	pub(crate) error: Option<String>,
	pub(crate) printed: Option<String>,
}

/// Parses `MockView::to_json()` into a typed `MockViewRecord`.
pub(crate) fn parse_mock_view(raw: &Json) -> MockViewRecord {
	let mock_json = &raw["mock"];
	let space_id: SharedString = raw["spaceId"].str_or_empty().to_owned().into();
	let deadline_id = raw["deadlineId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let deadline_name = raw["deadlineName"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let working = raw["working"] == Json::Bool(true);
	let error = raw["error"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let mock = parse_mock_record(mock_json);
	MockViewRecord { space_id, deadline_id, deadline_name, mock, working, error }
}

fn parse_mock_record(raw: &Json) -> MockRecord {
	let state = mock_state(raw);
	let questions: Vec<MockQuestion> = raw["questions"].items().iter().filter_map(parse_question).collect();
	let mut answers = HashMap::new();
	for (id, entry) in raw["answers"].as_obj().into_iter().flatten() {
		let js_code = entry["code"]["javascript"].as_str().map(str::to_owned);
		let py_code = entry["code"]["python"].as_str().map(str::to_owned);
		answers.insert(
			id.clone(),
			SavedAnswer {
				text: entry["text"].str_or_empty().to_owned(),
				language: MockLanguage::parse(&entry["language"]),
				js_code,
				py_code,
				seconds: entry["seconds"].as_f64().filter(|s| s.is_finite() && *s >= 0.0).unwrap_or(0.0),
				submitted: entry["submitted"] == Json::Bool(true),
			},
		);
	}
	let (pause_count, paused_ms) = parse_pauses(&raw["pauses"]);
	let started_at_ms = raw["startedAt"].as_str().and_then(time::parse_date);
	let ends_at_ms = raw["endsAt"].as_str().and_then(time::parse_date);
	let ended_at_ms = raw["endedAt"].as_str().and_then(time::parse_date);
	let ended_day_label = ended_at_ms.map(|ms| SharedString::from(time::local(ms).strftime("%B %-d, %Y").to_string()));
	let paused_left = raw["paused"]["left"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.round() as u64);
	let grades = raw["grades"].as_obj().map(|obj| {
		let mut map = HashMap::new();
		for q in &questions {
			if let Some(verdict_str) = question_result(raw, &q.id) {
				let feedback = obj.get(&q.id).and_then(|g| g["feedback"].as_str()).unwrap_or_default().to_owned();
				map.insert(q.id.clone(), MockGrade { verdict: ResultVerdict::from_str(verdict_str), feedback });
			}
		}
		map
	});
	MockRecord {
		id: raw["id"].str_or_empty().to_owned().into(),
		deadline_id: raw["deadlineId"].str_or_empty().to_owned().into(),
		n: raw["n"].as_f64().filter(|n| n.is_finite() && *n >= 1.0).map_or(1, |n| n.round() as u32),
		format_questions: raw["format"]["questions"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).map_or(questions.len(), |n| n.round() as usize),
		format_minutes: raw["format"]["minutes"].as_f64().filter(|n| n.is_finite() && *n > 0.0).map(|n| n.round() as u64),
		from_about: raw["fromAbout"] == Json::Bool(true),
		state,
		questions,
		answers,
		started_at_ms,
		ends_at_ms,
		paused_left,
		pause_count,
		paused_ms,
		ended_at_ms,
		ended_day_label,
		minutes_used: minutes_used(raw).filter(|m| m.is_finite() && *m >= 0.0).map(|m| m.round() as u64),
		solved_count: solved_count(raw),
		grades,
	}
}

fn parse_question(raw: &Json) -> Option<MockQuestion> {
	let id = raw["id"].as_str()?.to_owned();
	let title = raw["title"].str_or_empty().to_owned();
	let statement = raw["statement"].str_or_empty().to_owned();
	let body = if raw["kind"].as_str() == Some("code") {
		let name = raw["fn"]["name"].str_or_empty().to_owned();
		let params = raw["fn"]["params"].items().iter().filter_map(|p| p.as_str().map(str::to_owned)).collect();
		let examples = raw["examples"]
			.items()
			.iter()
			.map(|e| MockExample { args: e["args"].str_or_empty().to_owned(), expected: e["expected"].str_or_empty().to_owned() })
			.collect();
		QuestionBody::Code { fn_spec: CodeFn { name, params }, examples }
	} else {
		QuestionBody::Text
	};
	Some(MockQuestion { id, title, statement, body })
}

fn parse_pauses(raw: &Json) -> (usize, f64) {
	let items = raw.items();
	let ms: f64 = items
		.iter()
		.filter_map(|p| {
			let from = p["from"].as_str().and_then(time::parse_date)?;
			let to = p["to"].as_str().and_then(time::parse_date)?;
			let span = (to - from) as f64;
			(span > 0.0).then_some(span)
		})
		.sum();
	(items.len(), ms)
}

pub(crate) fn parse_run_outcome(raw: &Json) -> RunOutcomeRecord {
	let examples = raw["examples"]
		.items()
		.iter()
		.map(|e| ExampleRunRecord {
			returned: e["returned"].as_str().map(str::to_owned),
			error: e["error"].as_str().map(str::to_owned),
			passed: e["passed"] == Json::Bool(true),
		})
		.collect();
	let error = raw["error"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
	let printed = raw["printed"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
	RunOutcomeRecord { examples, error, printed }
}

pub(crate) fn stop_text(stop: Stop) -> String {
	let raw = match stop {
		Stop::Refuse(_, msg) | Stop::Throw(msg) => msg,
	};
	if raw.trim().is_empty() { "Something went wrong.".to_owned() } else { raw }
}

/// Reads the mock view from `gs_services` off the UI thread.
pub(crate) async fn read_mock_view(app: Arc<gs_services::App>, space_id: String, mock_id: String) -> Result<MockViewRecord, String> {
	let outcome = tasks::spawn_blocking("read mock view", move || mock_view(&app, &space_id, &mock_id))
		.await
		.map_err(|err| err.to_string())?;
	outcome.map(|json| parse_mock_view(&json)).map_err(stop_text)
}

/// Applies one `MockAction` (`Start`, `Answer`, `Pause`, `Resume`, `End`, `Retry`) off the UI thread.
pub(crate) async fn change_mock_now(app: Arc<gs_services::App>, space_id: String, mock_id: String, action: MockAction) -> Result<(), String> {
	let outcome = tasks::spawn_blocking("change mock", move || change_mock(&app, &space_id, &mock_id, action))
		.await
		.map_err(|err| err.to_string())?;
	outcome.map_err(stop_text)
}

/// Deletes a mock exam off the UI thread.
pub(crate) async fn delete_mock_now(app: Arc<gs_services::App>, space_id: String, mock_id: String) -> Result<(), String> {
	let outcome = tasks::spawn_blocking("delete mock", move || delete_mock(&app, &space_id, &mock_id))
		.await
		.map_err(|err| err.to_string())?;
	outcome.map_err(stop_text)
}

/// Runs a code question's examples locally on Node or Python.
pub(crate) async fn run_mock_examples_now(
	app: Arc<gs_services::App>,
	space_id: String,
	mock_id: String,
	question_id: String,
	code: String,
	language: MockLanguage,
) -> Result<RunOutcomeRecord, String> {
	let lang_json = Json::from(language.as_str());
	run_mock_examples(&app, &space_id, &mock_id, &question_id, &code, &lang_json)
		.await
		.map(|json| parse_run_outcome(&json))
		.map_err(stop_text)
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;
	use std::sync::LazyLock;

	use gs_base::config::Paths;
	use gs_base::ids;
	use gs_json::json;

	use super::*;
	use crate::records::feed::tests::RUNTIME;

	struct Scratch(PathBuf);

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	fn scratch_app() -> (Scratch, Arc<gs_services::App>) {
		LazyLock::force(&RUNTIME);
		let root = Scratch(std::env::temp_dir().join(format!("gs-mock-rec-{}", ids::uuid())));
		let [data, home, tmp, res] = ["data", "home", "tmp", "res"].map(|name| root.0.join(name));
		for dir in [&data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		let app = gs_services::App::new(Paths::new(data, home, tmp, res), None);
		(root, app)
	}

	#[test]
	fn mock_lifecycle_runs_end_to_end_against_services() {
		let (_scratch, app) = scratch_app();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app
			.stores
			.spaces
			.add_deadline(&space_id, &json!({ "name": "Technical screen", "kind": "interview", "date": "2099-06-10" }))
			.unwrap()["id"]
			.str_or_empty()
			.to_owned();
		let mock_id = "mock_11223344".to_owned();
		let mock_record = json!({
			"version": 2,
			"id": mock_id,
			"deadlineId": deadline_id,
			"n": 1,
			"format": { "questions": 2, "minutes": 30 },
			"createdAt": "2026-04-10T10:00:00.000Z",
			"questions": [
				{
					"id": "q1",
					"title": "Two sum",
					"statement": "Return indices of two numbers adding to target.",
					"kind": "code",
					"fn": { "name": "twoSum", "params": ["nums", "target"] },
					"examples": [
						{ "args": "[[2,7,11],9]", "expected": "[0,1]" },
						{ "args": "[[3,2,4],6]", "expected": "[1,2]" }
					]
				},
				{
					"id": "q2",
					"title": "Loop invariant",
					"statement": "State the invariant for binary search.",
					"kind": "text"
				}
			],
			"answers": {},
			"pauses": []
		});
		app.stores.mocks.write_mock(&space_id, &mock_record).unwrap();

		let ready = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(ready.mock.state, MockState::Ready);
		assert_eq!(ready.deadline_name.as_deref(), Some("Technical screen"));
		assert_eq!(ready.mock.questions.len(), 2);

		RUNTIME.block_on(change_mock_now(app.clone(), space_id.clone(), mock_id.clone(), MockAction::Start)).unwrap();
		let running = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(running.mock.state, MockState::Running);
		assert!(running.mock.seconds_left(gs_base::clock::now_ms()).is_some_and(|s| s > 0));

		RUNTIME
			.block_on(change_mock_now(
				app.clone(),
				space_id.clone(),
				mock_id.clone(),
				MockAction::Answer {
					question_id: "q2".to_owned(),
					answer: json!({ "text": "Target lies in [lo, hi].", "seconds": 42, "submitted": true }),
				},
			))
			.unwrap();
		let answered = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(answered.mock.answers.get("q2").map(|a| a.submitted), Some(true));

		RUNTIME.block_on(change_mock_now(app.clone(), space_id.clone(), mock_id.clone(), MockAction::Pause)).unwrap();
		let paused = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(paused.mock.state, MockState::Paused);

		RUNTIME.block_on(change_mock_now(app.clone(), space_id.clone(), mock_id.clone(), MockAction::Resume)).unwrap();
		let resumed = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(resumed.mock.state, MockState::Running);
		assert_eq!(resumed.mock.pause_count, 1);

		RUNTIME.block_on(change_mock_now(app.clone(), space_id.clone(), mock_id.clone(), MockAction::End)).unwrap();
		let grading = RUNTIME.block_on(read_mock_view(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		assert_eq!(grading.mock.state, MockState::Grading);

		RUNTIME.block_on(delete_mock_now(app.clone(), space_id.clone(), mock_id.clone())).unwrap();
		let gone = RUNTIME.block_on(read_mock_view(app, space_id, mock_id));
		assert!(gone.is_err());
	}
}
