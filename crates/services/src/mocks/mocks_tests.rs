//! Mocks end to end against a stand-in agent: a mock belongs to its deadline and is
//! written from what it is like, taken with no agent (answers saved, examples run), paused and
//! resumed, ended by End mock or by its time, graded, and removed; a paused mock is never ended
//! by its old end time.

use gs_base::events::EventKind;
use gs_base::{clock, fsx};
use gs_core::mocks::mock::parse_mock_code;
use gs_runtime::fake::{FakeAgent, FakeStep};

use super::*;
use crate::app::agents::use_runtime;
use crate::app::test_support::{scratch_dir, test_app};

const CODE: &str = "function countVowels(s) {\n\treturn [...s].filter((c) => 'aeiou'.includes(c)).length;\n}\n";

/// A space with an info file on what the interview is like, the interview pointing at it, and a
/// homework deadline. Its id and the two deadlines' ids.
fn interview_space(app: &App) -> (String, String, String) {
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].str_or_empty().to_owned();
	let file = json!({ "id": "f_about", "origin": "copied", "name": "What it's like.md", "path": "f_about/What it's like.md", "kind": "info", "contentFp": "", "status": "ready", "addedAt": "t" });
	fsx::write_text_atomic(&app.stores.spaces.files_dir(&space_id).unwrap().join("f_about/What it's like.md"), "Two coding rounds.").unwrap();
	app.stores.spaces.rewrite_space(&space_id, |r| {
		let mut next = r.clone();
		next.as_obj_mut().unwrap().insert("files", json!([file]));
		next
	}).unwrap();
	let add = |init: Json| app.stores.spaces.add_deadline(&space_id, &init).unwrap()["id"].str_or_empty().to_owned();
	let onsite = add(json!({ "kind": "interview", "name": "Onsite", "date": "2026-11-24", "time": "14:00", "aboutFileId": "f_about" }));
	let homework = add(json!({ "kind": "homework", "name": "Take-home", "date": "2026-11-20" }));
	(space_id, onsite, homework)
}

fn questions() -> Json {
	json!({
		"questions": [
			{
				"title": "Count the vowels",
				"statement": "Return how many vowels `s` has.",
				"kind": "code",
				"function_name": "countVowels",
				"params": ["s"],
				"examples": [{ "args": "[\"hello\"]", "expected": "2" }, { "args": "[\"xyz\"]", "expected": "0" }],
			},
			{ "title": "Explain closures", "statement": "What is a closure?", "kind": "text" },
		],
	})
}

/// The learner's agent; each job plays the next turn pushed.
fn stand_in(app: &Arc<App>) -> FakeAgent {
	let agent = FakeAgent::default();
	use_runtime(app, agent.runtime());
	agent
}

/// The agent's next job answers with one tool call (or words).
fn will(agent: &FakeAgent, call: Option<(&str, Json)>) {
	agent.push(vec![match call {
		Some((name, args)) => FakeStep::Tool { name: name.to_owned(), args },
		None => FakeStep::Text("I can't.".to_owned()),
	}]);
}

/// What each job asked the agent, in order.
fn asked(agent: &FakeAgent) -> Vec<String> {
	agent.sent().iter().filter(|m| m["type"].as_str() == Some("send")).map(|m| m["content"][0]["text"].str_or_empty().to_owned()).collect()
}

fn last_asked(agent: &FakeAgent) -> String {
	asked(agent).pop().expect("a job asked the agent")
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

fn view(app: &Arc<App>, space_id: &str, mock_id: &str) -> Json {
	mock_view(app, space_id, mock_id).unwrap()
}

async fn settled(app: &Arc<App>, space_id: &str, mock_id: &str) {
	until("the mock's request ended", || !view(app, space_id, mock_id)["working"].truthy()).await;
}

fn state(app: &Arc<App>, space_id: &str, mock_id: &str) -> String {
	view(app, space_id, mock_id)["mock"].get("questions").map_or(String::new(), |_| mock_state(&view(app, space_id, mock_id)["mock"]).as_str().to_owned())
}

fn two(minutes: Option<i64>) -> (Json, Option<Json>) {
	(json!(2), minutes.map(Json::from))
}

async fn ready_mock(app: &Arc<App>, agent: &FakeAgent, space_id: &str, deadline_id: &str, minutes: Option<i64>) -> String {
	let (questions, minutes) = two(minutes);
	will(agent, Some(("write_mock_questions", self::questions())));
	let mock_id = create_mock(app, space_id, Some(deadline_id), &questions, minutes.as_ref()).unwrap();
	settled(app, space_id, &mock_id).await;
	mock_id
}

fn answer(text: &str, code: Json, seconds: f64) -> MockAction {
	let mut answer = json!({ "text": text, "language": "javascript", "seconds": seconds });
	answer.as_obj_mut().unwrap().insert("code", parse_mock_code(&code));
	MockAction::Answer { question_id: "q1".to_owned(), answer }
}

/// Sets fields of a saved mock, as if time had passed.
fn edited(app: &App, space_id: &str, mock_id: &str, fields: Json) {
	let mut mock = app.stores.mocks.read_mock(space_id, mock_id).unwrap().unwrap();
	for (key, value) in fields.as_obj().unwrap() {
		mock.as_obj_mut().unwrap().insert(key.as_str(), value.clone());
	}
	app.stores.mocks.write_mock(space_id, &mock).unwrap();
}

fn ago(ms: i64) -> Json {
	Json::from(time::iso(clock::now_ms() - ms))
}

fn refusal<T: std::fmt::Debug>(outcome: Outcome<T>) -> String {
	match outcome {
		Err(Stop::Refuse(error)) => error,
		other => panic!("not a refusal: {other:?}"),
	}
}

#[test]
fn a_spaces_mocks_are_listed_newest_first_across_its_deadlines() {
	let app = test_app(&scratch_dir("mocks-newest-first"));
	let (space_id, onsite, homework) = interview_space(&app);
	for (id, deadline, n, at) in [
		("mock_00000001", &onsite, 1, "2026-11-01T10:00:00.000Z"),
		("mock_00000002", &onsite, 2, "2026-11-02T10:00:00.000Z"),
		("mock_00000003", &homework, 1, "2026-12-01T10:00:00.000Z"),
	] {
		app.stores.mocks.write_mock(&space_id, &json!({ "id": id, "deadlineId": deadline.as_str(), "n": n, "createdAt": at, "format": { "questions": 5 } })).unwrap();
	}
	let listed = list_mocks(&app, &space_id, None).unwrap();
	let ids: Vec<&str> = listed.iter().map(|m| m["id"].str_or_empty()).collect();
	assert_eq!(ids, ["mock_00000003", "mock_00000002", "mock_00000001"]);
}

#[tokio::test]
async fn a_mock_is_written_from_its_deadline_taken_with_no_agent_and_graded() {
	let root = scratch_dir("mocks-life");
	let app = test_app(&root);
	let (space_id, onsite, homework) = interview_space(&app);
	let agent = stand_in(&app);
	let (questions, minutes) = two(Some(30));
	assert_eq!(refusal(create_mock(&app, &space_id, Some(&homework), &questions, None)), "Mocks are for exams, quizzes and interviews.");
	assert!(!refusal(create_mock(&app, &space_id, Some(&onsite), &json!(11), None)).is_empty());
	assert_eq!(refusal(create_mock(&app, &space_id, Some("ddl_gone"), &questions, None)), "No such deadline");
	app.stores.spaces.update_deadline(&space_id, &onsite, &json!({ "done": true })).unwrap();
	assert_eq!(refusal(create_mock(&app, &space_id, Some(&onsite), &questions, None)), "This deadline is done.");
	app.stores.spaces.update_deadline(&space_id, &onsite, &json!({ "done": false })).unwrap();
	will(&agent, Some(("write_mock_questions", self::questions())));
	let mock_id = create_mock(&app, &space_id, Some(&onsite), &questions, minutes.as_ref()).unwrap();
	assert_eq!(refusal(create_mock(&app, &space_id, Some(&onsite), &questions, None)), "Finish Mock 1 first.");
	settled(&app, &space_id, &mock_id).await;
	let asked = last_asked(&agent);
	assert!(asked.starts_with("They are preparing for: Onsite (interview).\n\nWhat it is like:\nTwo coding rounds.\n\nWrite a mock of exactly 2 questions for 30 minutes."), "{asked}");
	assert!(asked.contains("It has no study facts yet"));

	let ready = view(&app, &space_id, &mock_id);
	assert_eq!((ready["deadlineId"].clone(), ready["deadlineName"].clone()), (json!(onsite), json!("Onsite")));
	assert_eq!(ready["mock"]["fromAbout"], json!(true), "written from what it is like alone");
	assert_eq!(state(&app, &space_id, &mock_id), "ready");
	let both = json!({ "javascript": CODE, "python": "def countVowels(s):\n    return 0\n" });
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, answer(CODE, both.clone(), 61.4))), "This mock isn't running.");

	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, MockAction::Start)), "This mock can't be started.");
	change_mock(&app, &space_id, &mock_id, answer(CODE, both.clone(), 61.4)).unwrap();
	assert_eq!(view(&app, &space_id, &mock_id)["mock"]["answers"]["q1"], json!({ "text": CODE, "language": "javascript", "code": both, "seconds": 61 }));
	let ran = run_mock_examples(&app, &space_id, &mock_id, "q1", CODE, &Json::from("javascript")).await.unwrap();
	assert_eq!(ran["examples"], json!([{ "returned": "2", "passed": true }, { "returned": "0", "passed": true }]));
	assert_eq!(refusal(run_mock_examples(&app, &space_id, &mock_id, "q2", CODE, &Json::from("javascript")).await), "No such code question");

	will(&agent, Some(("grade_mock", json!({ "grades": [{ "question": "q1", "verdict": "right", "feedback": "Correct." }] }))));
	change_mock(&app, &space_id, &mock_id, MockAction::End).unwrap();
	assert_eq!(state(&app, &space_id, &mock_id), "grading");
	assert!(is_running(&app, &mock_run_key(&space_id, &mock_id)), "the grading request is out");
	settled(&app, &space_id, &mock_id).await;
	let graded_prompt = last_asked(&agent);
	assert!(graded_prompt.starts_with("They are preparing for: Onsite (interview).\nMock 1: 2 questions for 30 minutes. They used 1 of them."), "{graded_prompt}");
	assert_eq!(state(&app, &space_id, &mock_id), "graded");

	will(&agent, Some(("write_mock_questions", json!({ "questions": [questions_one()] }))));
	let next = create_mock(&app, &space_id, Some(&onsite), &json!(1), None).unwrap();
	settled(&app, &space_id, &next).await;
	let asked = last_asked(&agent);
	assert!(asked.contains("exactly 1 question, with no time limit.") && asked.contains("Earlier mocks asked these. Don't ask them again:\n- Count the vowels\n- Explain closures"));
	let rows: Vec<Json> = list_mocks(&app, &space_id, Some(&onsite)).unwrap().iter().map(|m| json!([m["n"], m["state"], m["solved"]])).collect();
	assert_eq!(rows, [json!([2, "ready", null]), json!([1, "graded", 1])], "newest first, numbered per deadline");
	assert!(list_mocks(&app, &space_id, Some(&homework)).unwrap().is_empty());
	delete_mock(&app, &space_id, &next).unwrap();
	assert_eq!(refusal(mock_view(&app, &space_id, &next)), "No such mock");
}

fn questions_one() -> Json {
	questions()["questions"][1].clone()
}

#[tokio::test]
async fn a_paused_mock_refuses_saves_and_runs_stays_paused_past_its_old_end_and_resumes_with_its_time() {
	let root = scratch_dir("mocks-paused");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	let mock_id = ready_mock(&app, &agent, &space_id, &onsite, Some(5)).await;
	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	change_mock(&app, &space_id, &mock_id, MockAction::Pause).unwrap();
	assert_eq!(state(&app, &space_id, &mock_id), "paused");
	// Paused two hours ago with 4 minutes left: long past when it would have ended.
	edited(&app, &space_id, &mock_id, json!({ "startedAt": ago(7_260_000), "paused": { "at": ago(7_200_000), "left": 240 } }));
	let still = view(&app, &space_id, &mock_id);
	assert_eq!((mock_state(&still["mock"]).as_str(), still["mock"]["paused"]["left"].clone()), ("paused", json!(240)), "never ended by the clock");
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, answer(CODE, json!({ "javascript": CODE }), 5.0))), "This mock is paused.");
	assert_eq!(refusal(run_mock_examples(&app, &space_id, &mock_id, "q1", CODE, &Json::from("javascript")).await), "This mock is paused.");
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, MockAction::Pause)), "This mock is paused.");

	let before = clock::now_ms();
	change_mock(&app, &space_id, &mock_id, MockAction::Resume).unwrap();
	let resumed = view(&app, &space_id, &mock_id)["mock"].clone();
	let ends = time::parse_date(resumed["endsAt"].str_or_empty()).unwrap();
	assert!(ends >= before + 240_000 && ends <= clock::now_ms() + 240_000, "it runs for the time it had left");
	assert_eq!(resumed["pauses"].as_arr().unwrap().len(), 1);
	change_mock(&app, &space_id, &mock_id, answer(CODE, json!({ "javascript": CODE }), 5.0)).unwrap();

	// Its time runs out: the next read ends it at its end time and asks for the grades.
	let end = ago(11_000);
	will(&agent, Some(("grade_mock", json!({ "grades": [{ "question": "q1", "verdict": "right", "feedback": "Yes." }] }))));
	edited(&app, &space_id, &mock_id, json!({ "endsAt": end }));
	assert_eq!(view(&app, &space_id, &mock_id)["mock"]["endedAt"], end, "ended by itself, at its time");
	settled(&app, &space_id, &mock_id).await;
	let graded_prompt = last_asked(&agent);
	assert!(graded_prompt.contains(" Paused 1 time, 120 minutes in total."), "{graded_prompt}");
}

/// Lets the waiting tasks run, with this thread's clock held at `at`.
async fn wake_at(at: i64) {
	let _held = clock::hold_on_this_thread(at);
	// A jump of nothing has every sleep read the held time.
	clock::advance(0);
	for _ in 0..1000 {
		tokio::task::yield_now().await;
	}
}

#[tokio::test]
async fn a_timed_mock_ends_when_its_time_runs_out_with_nobody_reading_it() {
	let root = scratch_dir("mocks-unseen-end");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	let mock_id = ready_mock(&app, &agent, &space_id, &onsite, Some(5)).await;
	let saved = |app: &App| app.stores.mocks.read_mock(&space_id, &mock_id).unwrap().unwrap();
	let ends = |app: &App| time::parse_date(saved(app)["endsAt"].str_or_empty()).unwrap();
	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	let first_end = ends(&app);
	wake_at(first_end + 9_999).await;
	assert_eq!(mock_state(&saved(&app)), MockState::Running, "the last save still has its grace");

	// Paused a minute in and resumed at its old end, so it ends 4 minutes after that.
	{
		let _held = clock::hold_on_this_thread(first_end - 240_000);
		change_mock(&app, &space_id, &mock_id, MockAction::Pause).unwrap();
	}
	{
		let _held = clock::hold_on_this_thread(first_end);
		change_mock(&app, &space_id, &mock_id, MockAction::Resume).unwrap();
	}
	let end = ends(&app);
	assert_eq!(end, first_end + 240_000);
	wake_at(first_end + 10_000).await;
	assert_eq!(mock_state(&saved(&app)), MockState::Running, "its first wait ends nothing after a pause");

	let mut events = app.events.subscribe();
	wake_at(end + 10_000).await;
	assert_eq!(saved(&app)["endedAt"], Json::from(time::iso(end)), "ended by itself, at its time");
	let told = std::iter::from_fn(|| events.try_recv().ok()).any(|e| e.kind == EventKind::MocksChanged && e.payload["spaceId"].as_str() == Some(space_id.as_str()));
	assert!(told, "the open pages read it again");
}

#[tokio::test]
async fn a_mock_still_running_at_the_next_start_ends_when_its_time_runs_out() {
	let root = scratch_dir("mocks-restart-running");
	let before = test_app(&root);
	let (space_id, onsite, _) = interview_space(&before);
	let agent = stand_in(&before);
	let mock_id = ready_mock(&before, &agent, &space_id, &onsite, Some(5)).await;
	// Written straight to its file, so the app before the restart waits for nothing.
	let end = clock::now_ms() + 300_000;
	edited(&before, &space_id, &mock_id, json!({ "startedAt": ago(0), "endsAt": time::iso(end) }));

	let app = test_app(&root);
	ask_waiting_mocks(&app);
	wake_at(end + 10_000).await;
	assert_eq!(app.stores.mocks.read_mock(&space_id, &mock_id).unwrap().unwrap()["endedAt"], Json::from(time::iso(end)));
}

#[tokio::test]
async fn a_mock_with_no_time_limit_runs_until_it_is_ended_and_cannot_be_paused() {
	let root = scratch_dir("mocks-untimed");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	let mock_id = ready_mock(&app, &agent, &space_id, &onsite, None).await;
	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	edited(&app, &space_id, &mock_id, json!({ "startedAt": ago(86_400_000) }));
	assert_eq!(state(&app, &space_id, &mock_id), "running", "still running a day later");
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, MockAction::Pause)), "This mock has no time limit.");
	change_mock(&app, &space_id, &mock_id, answer(CODE, json!({ "javascript": CODE }), 5.0)).unwrap();
}

#[tokio::test]
async fn a_mock_past_its_time_refuses_answers_and_runs_and_ends_then() {
	let root = scratch_dir("mocks-late");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	let mock_id = ready_mock(&app, &agent, &space_id, &onsite, Some(30)).await;
	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	edited(&app, &space_id, &mock_id, json!({ "endsAt": ago(60_000) }));
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, answer(CODE, json!({ "javascript": CODE }), 5.0))), "Time is up.");
	let ended = app.stores.mocks.read_mock(&space_id, &mock_id).unwrap().unwrap();
	assert_eq!(ended["answers"], json!({}), "the late answer isn't kept");
	assert_eq!(mock_state(&ended).as_str(), "graded", "nothing answered, nothing to grade");
	assert_eq!(asked(&agent).len(), 1, "only the questions were asked for");
}

#[tokio::test]
async fn a_failed_write_says_why_and_retry_asks_again() {
	let root = scratch_dir("mocks-retry");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	will(&agent, None);
	let mock_id = create_mock(&app, &space_id, Some(&onsite), &json!(2), None).unwrap();
	settled(&app, &space_id, &mock_id).await;
	assert_eq!(view(&app, &space_id, &mock_id)["error"], Json::from("the agent never sent the questions"));
	assert_eq!(list_mocks(&app, &space_id, None).unwrap()[0]["error"], Json::from("the agent never sent the questions"));
	will(&agent, Some(("write_mock_questions", questions())));
	change_mock(&app, &space_id, &mock_id, MockAction::Retry).unwrap();
	settled(&app, &space_id, &mock_id).await;
	assert_eq!(state(&app, &space_id, &mock_id), "ready");
	assert_eq!(refusal(change_mock(&app, &space_id, &mock_id, MockAction::Retry)), "There is nothing to try again.");
}

#[tokio::test]
async fn a_deadline_with_nothing_to_write_from_takes_no_mock_and_a_removed_one_takes_its_mocks() {
	let root = scratch_dir("mocks-deadline");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let bare = app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-10" })).unwrap()["id"].str_or_empty().to_owned();
	assert_eq!(refusal(create_mock(&app, &space_id, Some(&bare), &json!(3), None)), "This deadline has no study facts and no \"What it's like\" yet.");
	stand_in(&app).push(vec![FakeStep::Silence]);
	let mock_id = create_mock(&app, &space_id, Some(&onsite), &json!(2), None).unwrap();
	let key = mock_run_key(&space_id, &mock_id);
	until("the questions request is out", || is_running(&app, &key)).await;
	assert_eq!(crate::spaces::remove_space_deadline(&app, &space_id, &onsite).unwrap(), 1);
	assert!(!is_running(&app, &key), "its request stops");
	assert!(app.stores.mocks.list_mocks(&space_id).unwrap().is_empty());
}

/// With the mocks folder's read permission taken away (its write kept), the list is an error,
/// not no mocks; no new mock is made beside the unfinished one in it, and its deadline is not
/// removed while the mock would stay.
#[cfg(unix)]
#[tokio::test]
async fn mocks_that_cannot_be_read_are_an_error_and_nothing_is_made_or_removed_beside_them() {
	use std::os::unix::fs::PermissionsExt;
	let root = scratch_dir("mocks-unreadable");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	stand_in(&app).push(vec![FakeStep::Silence]);
	let waiting = create_mock(&app, &space_id, Some(&onsite), &json!(2), None).unwrap();
	let dir = app.paths.spaces.join(&space_id).join("mocks");
	let saved = std::fs::read_to_string(dir.join(format!("{waiting}.json"))).unwrap();
	let space = app.stores.spaces.get_space(&space_id);
	std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
	let listed = list_mocks(&app, &space_id, Some(&onsite));
	let made = create_mock(&app, &space_id, Some(&onsite), &json!(2), None);
	let removed = crate::spaces::remove_space_deadline(&app, &space_id, &onsite);
	std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
	assert!(matches!(listed, Err(Stop::Throw(_))), "the list: {listed:?}");
	assert!(matches!(made, Err(Stop::Throw(_))), "a new mock: {made:?}");
	assert!(removed.is_err(), "the deadline's removal: {removed:?}");
	assert_eq!(app.stores.spaces.get_space(&space_id), space, "the space changed: its deadline went while its mock stays");
	let ids: Vec<String> = app.stores.mocks.list_mocks(&space_id).unwrap().iter().map(|m| m["id"].str_or_empty().to_owned()).collect();
	assert_eq!(ids, std::slice::from_ref(&waiting), "a mock was made beside the unfinished one");
	assert_eq!(std::fs::read_to_string(dir.join(format!("{waiting}.json"))).unwrap(), saved, "the unfinished mock was rewritten");
}

#[tokio::test]
async fn a_copy_read_before_its_mock_was_removed_or_ended_is_never_written_back() {
	let root = scratch_dir("mocks-stale");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let agent = stand_in(&app);
	let removed = ready_mock(&app, &agent, &space_id, &onsite, Some(30)).await;
	change_mock(&app, &space_id, &removed, MockAction::Start).unwrap();
	edited(&app, &space_id, &removed, json!({ "endsAt": ago(60_000) }));
	let stale = app.stores.mocks.read_mock(&space_id, &removed).unwrap().unwrap();
	delete_mock(&app, &space_id, &removed).unwrap();
	assert_eq!(finish(&app, &space_id, &stale).unwrap(), None);
	assert_eq!(app.stores.mocks.read_mock(&space_id, &removed).unwrap(), None, "a removed mock stays removed");

	let graded = ready_mock(&app, &agent, &space_id, &onsite, Some(30)).await;
	change_mock(&app, &space_id, &graded, MockAction::Start).unwrap();
	edited(&app, &space_id, &graded, json!({ "endsAt": ago(60_000) }));
	let stale = app.stores.mocks.read_mock(&space_id, &graded).unwrap().unwrap();
	change_mock(&app, &space_id, &graded, MockAction::End).unwrap();
	let grades = json!({ "q1": { "verdict": "right", "feedback": "Yes." } });
	edited(&app, &space_id, &graded, json!({ "grades": grades }));
	assert_eq!(finish(&app, &space_id, &stale).unwrap().unwrap()["grades"], grades);
	assert_eq!(app.stores.mocks.read_mock(&space_id, &graded).unwrap().unwrap()["grades"], grades, "its grades are kept");
	assert_eq!(asked(&agent).len(), 2, "no grading: nothing was answered");
}

#[test]
fn a_what_its_like_that_is_empty_or_not_text_is_nothing_to_write_from() {
	let root = scratch_dir("mocks-about");
	let app = test_app(&root);
	let (space_id, onsite, _) = interview_space(&app);
	let file = app.stores.spaces.files_dir(&space_id).unwrap().join("f_about/What it's like.md");
	let nothing = "This deadline has no study facts and no \"What it's like\" yet.";
	// The space's progress says the same, which the deadline page and Ideas read.
	assert!(can_take(&app, &space_id, &onsite), "a What it's like that reads as text is something to write from");
	for bytes in [&b" \n"[..], &b"%PDF-1.7\n\xff\xfe\x00"[..]] {
		fsx::write_atomic(&file, bytes, None).unwrap();
		assert_eq!(crate::spaces::deadline_about(&app, &space_id, &onsite), None, "the window shows no What it's like");
		assert_eq!(refusal(create_mock(&app, &space_id, Some(&onsite), &json!(2), None)), nothing);
		assert!(!can_take(&app, &space_id, &onsite), "the space's progress offers a mock with nothing to write it from");
	}
}

/// Whether the space's progress lets `deadline` take a mock, as the deadline page's mock key and
/// Ideas' "Take a mock…" read it.
fn can_take(app: &Arc<App>, space_id: &str, deadline: &str) -> bool {
	let progress = crate::graph::progress::progress_for(app, Some(space_id), None).unwrap().unwrap();
	progress["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline)).unwrap()["canTakeMock"].as_bool() == Some(true)
}

#[tokio::test]
async fn a_deadline_takes_a_mock_with_an_unfinished_one_or_something_to_write_from_and_not_with_neither() {
	let root = scratch_dir("mocks-can-take");
	let app = test_app(&root);
	let (space_id, onsite, homework) = interview_space(&app);
	let agent = stand_in(&app);
	assert!(can_take(&app, &space_id, &onsite), "something to write from only: its What it's like");
	assert!(!can_take(&app, &space_id, &homework), "homework takes no mocks");
	let mock_id = ready_mock(&app, &agent, &space_id, &onsite, None).await;
	let about = app.stores.spaces.files_dir(&space_id).unwrap().join("f_about/What it's like.md");
	fsx::write_atomic(&about, b" \n", None).unwrap();
	assert!(can_take(&app, &space_id, &onsite), "an unfinished mock only: it goes on with nothing to write a new one from");
	delete_mock(&app, &space_id, &mock_id).unwrap();
	assert!(!can_take(&app, &space_id, &onsite), "neither an unfinished mock nor anything to write from");
}

#[tokio::test]
async fn a_mock_left_waiting_for_grades_by_a_restart_asks_for_them_once_at_the_next_start() {
	let root = scratch_dir("mocks-restart");
	let before = test_app(&root);
	let text = || MockAction::Answer { question_id: "q2".to_owned(), answer: json!({ "text": "A function with the scope it was made in.", "seconds": 30 }) };
	let first = stand_in(&before);
	let (ended_space, onsite, _) = interview_space(&before);
	let ended = ready_mock(&before, &first, &ended_space, &onsite, Some(30)).await;
	let (late_space, onsite, _) = interview_space(&before);
	let late = ready_mock(&before, &first, &late_space, &onsite, Some(30)).await;
	for (space_id, mock_id) in [(&ended_space, &ended), (&late_space, &late)] {
		change_mock(&before, space_id, mock_id, MockAction::Start).unwrap();
		change_mock(&before, space_id, mock_id, text()).unwrap();
	}
	// One ended by End mock, its request gone with the server; the other's time runs out while
	// the server is off.
	first.push(vec![FakeStep::Silence]);
	change_mock(&before, &ended_space, &ended, MockAction::End).unwrap();
	edited(&before, &late_space, &late, json!({ "endsAt": ago(60_000) }));

	let app = test_app(&root);
	assert!(!view(&app, &ended_space, &ended)["working"].truthy(), "no request after the restart");
	let agent = stand_in(&app);
	for _ in 0..2 {
		will(&agent, Some(("grade_mock", json!({ "grades": [{ "question": "q2", "verdict": "right", "feedback": "Yes." }] }))));
	}
	ask_waiting_mocks(&app);
	ask_waiting_mocks(&app);
	for (space_id, mock_id) in [(&ended_space, &ended), (&late_space, &late)] {
		let waiting = view(&app, space_id, mock_id);
		assert_eq!((mock_state(&waiting["mock"]).as_str(), waiting["working"].clone()), ("grading", json!(true)), "{mock_id} waits for a grader");
	}
	for (space_id, mock_id) in [(&ended_space, &ended), (&late_space, &late)] {
		settled(&app, space_id, mock_id).await;
		assert_eq!(state(&app, space_id, mock_id), "graded");
	}
	ask_waiting_mocks(&app);
	assert_eq!(asked(&agent).len(), 2, "a graded mock is never asked again");
}

#[tokio::test]
async fn a_mock_left_waiting_for_its_questions_by_a_restart_asks_for_them_once_at_the_next_start() {
	let root = scratch_dir("mocks-restart-writing");
	let before = test_app(&root);
	let (space_id, onsite, _) = interview_space(&before);
	let mock_id = create_mock(&before, &space_id, Some(&onsite), &json!(2), None).unwrap();

	let app = test_app(&root);
	let stopped = view(&app, &space_id, &mock_id);
	assert_eq!((state(&app, &space_id, &mock_id).as_str(), stopped["working"].clone()), ("writing", json!(false)), "the request went with the old server");
	let agent = stand_in(&app);
	will(&agent, Some(("write_mock_questions", questions())));
	ask_waiting_mocks(&app);
	ask_waiting_mocks(&app);
	assert_eq!(view(&app, &space_id, &mock_id)["working"], json!(true), "asked again");
	settled(&app, &space_id, &mock_id).await;
	assert_eq!(state(&app, &space_id, &mock_id), "ready");
	ask_waiting_mocks(&app);
	assert_eq!(asked(&agent).len(), 1, "asked once, and a written mock is never asked again");
}

#[tokio::test]
async fn a_mock_that_cannot_be_asked_for_again_at_the_next_start_says_why() {
	let root = scratch_dir("mocks-restart-unreadable");
	let before = test_app(&root);
	let (space_id, onsite, _) = interview_space(&before);
	let mock_id = create_mock(&before, &space_id, Some(&onsite), &json!(2), None).unwrap();

	let app = test_app(&root);
	// A folder where the file of the space's facts belongs cannot be read.
	std::fs::create_dir_all(app.paths.spaces.join(&space_id).join("graph/nodes.jsonl")).unwrap();
	ask_waiting_mocks(&app);
	settled(&app, &space_id, &mock_id).await;
	assert!(view(&app, &space_id, &mock_id)["error"].truthy(), "its page and row offer Try again");
}

#[tokio::test]
async fn a_mock_asks_the_facts_its_deadlines_files_teach_before_a_topics_others() {
	use gs_store::graph::Ledger;
	let root = scratch_dir("mocks-own-facts-first");
	let app = test_app(&root);
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Data Structures" })).unwrap()["id"].str_or_empty().to_owned();
	let scope = Some(space_id.as_str());
	let file = |id: &str| json!({ "id": id, "origin": "copied", "name": id, "path": id, "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" });
	app.stores.spaces.rewrite_space(&space_id, |r| {
		let mut next = r.clone();
		next.as_obj_mut().unwrap().insert("files", json!([file("f_lec3"), file("f_lec7")]));
		next
	}).unwrap();
	let mut members = Vec::new();
	for (file_id, lecture, facts) in [("f_lec3", 3, 5), ("f_lec7", 7, 2)] {
		let source = crate::spaces::source_id_for(&space_id, file_id);
		for n in 1..=facts {
			let id = format!("n_{lecture}_{n}");
			let statement = format!("Lecture {lecture} says {n}.");
			app.stores.graphs.append(scope, Ledger::Nodes, &json!({ "id": id, "name": id, "statement": statement, "aliases": [], "createdAt": "t", "provenance": [{ "chatId": source, "messageId": "" }] })).unwrap();
			members.push(id);
		}
	}
	app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": "t", "topics": [{ "id": "tpc_trees", "name": "Trees", "members": members }] })).unwrap();
	let midterm = app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Midterm 2", "date": "2026-11-24", "fileIds": ["f_lec7"] })).unwrap()["id"].str_or_empty().to_owned();
	let agent = stand_in(&app);
	ready_mock(&app, &agent, &space_id, &midterm, None).await;
	let prompt = last_asked(&agent);
	let given: Vec<&str> = prompt.lines().filter_map(|line| line.split_once(": Lecture ").map(|(_, fact)| fact)).collect();
	assert_eq!(given, ["7 says 1.", "7 says 2.", "3 says 1.", "3 says 2.", "3 says 3."], "{prompt}");
}

#[tokio::test]
async fn a_space_level_mock_runs_without_any_deadline_from_path_topics() {
	let root = scratch_dir("mocks-space-level");
	let app = test_app(&root);
	let empty_space = app.stores.spaces.create_space(&json!({ "name": "Empty" })).unwrap()["id"].str_or_empty().to_owned();
	assert_eq!(refusal(create_mock(&app, &empty_space, None, &json!(2), None)), "Study a topic or build a path before taking a mock.");

	let space_id = app
		.stores
		.spaces
		.create_space(&json!({
			"name": "System Design",
			"path": {
				"goal": "staff engineer",
				"topics": [{ "id": "pth_cache", "name": "Caching", "covers": "LRU, write-through, cache invalidation." }]
			}
		}))
		.unwrap()["id"]
		.str_or_empty()
		.to_owned();
	let agent = stand_in(&app);
	will(&agent, Some(("write_mock_questions", questions())));
	let mock_id = create_mock(&app, &space_id, None, &json!(2), None).unwrap();
	settled(&app, &space_id, &mock_id).await;
	let prompt = last_asked(&agent);
	assert!(prompt.starts_with("They are practicing: System Design."), "{prompt}");
	assert!(prompt.contains("## Caching (not tested yet)"), "{prompt}");
	assert!(prompt.contains("Covers: LRU, write-through, cache invalidation."), "{prompt}");

	let ready = view(&app, &space_id, &mock_id);
	assert!(ready["deadlineId"].is_null());
	assert!(ready["deadlineName"].is_null());
	assert!(ready["mock"]["fromAbout"].is_null(), "a mock of a space has no deadline to be written from");
	assert_eq!(state(&app, &space_id, &mock_id), "ready");

	change_mock(&app, &space_id, &mock_id, MockAction::Start).unwrap();
	change_mock(&app, &space_id, &mock_id, MockAction::Answer { question_id: "q2".to_owned(), answer: json!({ "text": "Closures capture scope.", "seconds": 25 }) }).unwrap();
	will(&agent, Some(("grade_mock", json!({ "grades": [{ "question": "q2", "verdict": "right", "feedback": "Clear." }] }))));
	change_mock(&app, &space_id, &mock_id, MockAction::End).unwrap();
	settled(&app, &space_id, &mock_id).await;
	assert_eq!(state(&app, &space_id, &mock_id), "graded");
}
