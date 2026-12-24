//! Typed records, JSON parsers, and direct `gs_services` reads/writes for the Space Deadlines tab,
//! Edit deadline dialog, and Deadline detail page.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::clock;
use gs_core::contracts::space::due_at;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};
use gs_services::app::agent_actions::record_deadline_change;
use gs_services::app::graph_is_on;
use gs_services::graph::progress::progress_for;
use gs_services::mocks::mocks::{create_mock, delete_mock, list_mocks};
use gs_services::spaces::deadline_requests::{deadline_request_view, request_deadline};
use gs_services::spaces::{SpaceFailure, deadline_about, deadline_with_space, remove_space_deadline, update_space_deadline};
use gs_services::turns::homework::has_homework_lesson;

use super::JsonExt as _;
use super::files::{FileCoverage, SpaceFile, parse_progress_files, parse_space_file};
use super::files_ops::stop_text;
use super::progress::{DeadlineProgress, LessonRow, SpaceProgress};

/// One problem row attached to a homework or project deadline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileProblemRecord {
	pub(crate) number: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
}

/// A saved deadline on a space record, parsed from `get_space` + `with_problem_lists`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceDeadlineRecord {
	pub(crate) id: SharedString,
	pub(crate) kind: SharedString,
	pub(crate) name: SharedString,
	pub(crate) date: String,
	pub(crate) time: Option<String>,
	pub(crate) due_ms: Option<i64>,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) left_out_ids: Vec<SharedString>,
	pub(crate) source: Option<SharedString>,
	pub(crate) assignment_file_id: Option<SharedString>,
	pub(crate) about_file_id: Option<SharedString>,
	pub(crate) done: bool,
	pub(crate) problems: Vec<FileProblemRecord>,
}

/// Why a deadline page request changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineRequestFailed {
	pub(crate) kind: RequestKind,
	pub(crate) said: Option<SharedString>,
	pub(crate) error: Option<SharedString>,
}

/// Live request status for one deadline (`deadline_request_view`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeadlineRequestView {
	pub(crate) running: Option<RequestKind>,
	pub(crate) failed: Option<DeadlineRequestFailed>,
}

/// Contents of a deadline's "What it's like" Markdown file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineAboutData {
	pub(crate) file_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) text: String,
}

/// Per-topic tally for tooltips and Path ramp rows; `partial` is the part of `hinted` that was
/// graded partly right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TopicTallyRecord {
	pub(crate) right: u32,
	pub(crate) hinted: u32,
	pub(crate) partial: u32,
	pub(crate) answered: u32,
}

/// One mock exam summary row for a deadline (`list_mocks`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MockSummaryRecord {
	pub(crate) id: SharedString,
	pub(crate) deadline_id: SharedString,
	pub(crate) n: u32,
	pub(crate) state: MockState,
	pub(crate) questions: u32,
	pub(crate) minutes: Option<u32>,
	pub(crate) created_at: String,
	pub(crate) ended_at: Option<String>,
	pub(crate) solved: Option<u32>,
	pub(crate) working: bool,
	pub(crate) error: Option<SharedString>,
}

/// Snapshot owned by `DeadlineDetailPage` for one deadline.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeadlineDetailData {
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) deadline: SpaceDeadlineRecord,
	pub(crate) all_deadlines: Vec<SpaceDeadlineRecord>,
	pub(crate) files: Vec<SpaceFile>,
	pub(crate) progress: DeadlineProgress,
	pub(crate) today: String,
	pub(crate) topic_tallies: HashMap<SharedString, TopicTallyRecord>,
	pub(crate) coverage: HashMap<SharedString, FileCoverage>,
	/// How many facts the whole space has while none is in a topic yet, `None` once it has topics.
	pub(crate) space_facts: Option<usize>,
	pub(crate) graph_off: bool,
	pub(crate) lessons: Vec<LessonRow>,
	pub(crate) about: Option<DeadlineAboutData>,
	pub(crate) request: DeadlineRequestView,
	pub(crate) mocks: Vec<MockSummaryRecord>,
	/// The space's progress could not be read: the page says so where it would show, and offers
	/// no mock, which the progress decides.
	pub(crate) progress_failed: bool,
	/// The deadline's mocks could not be read: the page says so where they would show.
	pub(crate) mocks_failed: bool,
}

/// Error returned when a deadline write fails, preserving `code` for `deadline_not_found`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineWriteError {
	pub(crate) code: String,
	pub(crate) message: String,
}

impl DeadlineWriteError {
	pub(crate) fn is_not_found(&self) -> bool {
		self.code == "deadline_not_found"
	}
}

pub(crate) fn parse_space_deadline(raw: &Json) -> SpaceDeadlineRecord {
	let str_list = |key: &str| raw[key].items().iter().filter_map(|v| v.as_str().map(|s| SharedString::from(s.to_owned()))).collect();
	let problems = raw["problems"]
		.items()
		.iter()
		.map(|p| FileProblemRecord { number: p["number"].shared(), title: p["title"].shared(), done: p["done"].truthy() })
		.collect();
	SpaceDeadlineRecord {
		id: raw["id"].shared(),
		kind: raw["kind"].shared(),
		name: raw["name"].shared(),
		date: raw["date"].str_or_empty().to_owned(),
		time: raw["time"].non_empty().map(str::to_owned),
		due_ms: due_at(raw),
		file_ids: str_list("fileIds"),
		left_out_ids: str_list("leftOutIds"),
		source: raw["source"].opt_shared(),
		assignment_file_id: raw["assignmentFileId"].opt_shared(),
		about_file_id: raw["aboutFileId"].opt_shared(),
		done: raw["done"].truthy(),
		problems,
	}
}

fn parse_request_kind(raw: &str) -> Option<RequestKind> {
	match raw {
		"coverage" => Some(RequestKind::Coverage),
		"guide" => Some(RequestKind::Guide),
		"about" => Some(RequestKind::About),
		_ => None,
	}
}

pub(crate) fn parse_request_view(raw: &Json) -> DeadlineRequestView {
	let running = raw["running"].as_str().and_then(parse_request_kind);
	let failed = raw["failed"].as_obj().and_then(|_| {
		let kind = raw["failed"]["kind"].as_str().and_then(parse_request_kind)?;
		Some(DeadlineRequestFailed { kind, said: raw["failed"]["said"].opt_shared(), error: raw["failed"]["error"].opt_shared() })
	});
	DeadlineRequestView { running, failed }
}

pub(crate) fn parse_mock_summary(raw: &Json) -> MockSummaryRecord {
	let state = MockState::parse(raw["state"].str_or_empty()).unwrap_or(MockState::Writing);
	MockSummaryRecord {
		id: raw["id"].shared(),
		deadline_id: raw["deadlineId"].shared(),
		n: raw["n"].as_f64().unwrap_or(1.0).max(1.0) as u32,
		state,
		questions: raw["format"]["questions"].as_f64().unwrap_or(5.0).max(1.0) as u32,
		minutes: raw["format"]["minutes"].as_f64().map(|m| m.max(1.0) as u32),
		created_at: raw["createdAt"].str_or_empty().to_owned(),
		ended_at: raw["endedAt"].non_empty().map(str::to_owned),
		solved: raw["solved"].as_f64().map(|s| s.max(0.0) as u32),
		working: raw["working"].truthy(),
		error: raw["error"].opt_shared(),
	}
}

fn parse_topic_tallies(progress_json: &Json) -> HashMap<SharedString, TopicTallyRecord> {
	progress_json["topics"]
		.items()
		.iter()
		.filter_map(|t| {
			let id = t["id"].opt_shared()?;
			Some((
				id,
				TopicTallyRecord {
					right: t["right"].as_f64().unwrap_or(0.0) as u32,
					hinted: t["hinted"].as_f64().unwrap_or(0.0) as u32,
					partial: t["partial"].as_f64().unwrap_or(0.0) as u32,
					answered: t["answered"].as_f64().unwrap_or(0.0) as u32,
				},
			))
		})
		.collect()
}

/// Reads the full Deadline-detail snapshot for `deadline_id`, returning `Ok(None)` when removed.
pub(crate) fn read_deadline_detail(app: &Arc<gs_services::App>, deadline_id: &str) -> Result<Option<DeadlineDetailData>, String> {
	let Some(found) = deadline_with_space(app, deadline_id) else { return Ok(None) };
	let space_id = found["spaceId"].str_or_empty().to_owned();
	let Some(raw_record) = app.stores.spaces.get_space(&space_id) else { return Ok(None) };
	let record = with_problem_lists(&raw_record);
	let deadline = parse_space_deadline(&found["deadline"]);
	let all_deadlines = record["deadlines"].items().iter().map(parse_space_deadline).collect();
	let files = record["files"].items().iter().map(parse_space_file).collect();

	let (payload, progress_failed) = match progress_for(app, Some(space_id.as_str()), None) {
		Ok(value) => (value, false),
		Err(err) => {
			eprintln!("[deadlines] couldn't read space progress for {space_id}: {err}");
			(None, true)
		}
	};
	let today = payload.as_ref().and_then(|p| p["today"].as_str()).map(str::to_owned).unwrap_or_else(|| local_day(clock::now_ms()));
	let space_progress = payload.as_ref().map(SpaceProgress::from_payload).unwrap_or_default();
	let about = deadline_about(app, &space_id, deadline_id).map(|a| DeadlineAboutData {
		file_id: a["fileId"].shared(),
		name: a["name"].shared(),
		text: a["text"].str_or_empty().to_owned(),
	});
	let progress = space_progress.deadlines.into_iter().find(|d| d.id.as_ref() == deadline_id).unwrap_or_else(|| DeadlineProgress {
		id: deadline.id.clone(),
		date: deadline.date.clone(),
		days_until: gs_core::study::progress::days_between(&today, &deadline.date),
		done: deadline.done,
		has_files: !deadline.file_ids.is_empty(),
		file_facts: 0,
		// Without the space's progress, which decides it, no mock is offered.
		can_take_mock: false,
		topics: Vec::new(),
		ready: None,
		problems: (!deadline.problems.is_empty()).then(|| super::progress::Count {
			done: deadline.problems.iter().filter(|p| p.done).count() as u32,
			total: deadline.problems.len() as u32,
		}),
		continue_study: None,
		continue_study_chat_id: None,
		continue_homework: None,
		continue_next: None,
		continue_in: None,
		study_ended_today: false,
		work_on_next: Vec::new(),
	});
	let topic_tallies = payload.as_ref().map(parse_topic_tallies).unwrap_or_default();
	let (coverage, _) = payload.as_ref().map(parse_progress_files).unwrap_or_default();
	let space_facts = payload.as_ref().and_then(facts_before_topics);
	let graph_off = !graph_is_on(app).unwrap_or_else(|err| {
		eprintln!("[deadlines] couldn't read whether the Graph is on: {err}");
		true
	});
	let lessons = space_progress.lessons.into_iter().filter(|l| l.deadline_id.as_deref() == Some(deadline_id)).collect();

	let request = parse_request_view(&deadline_request_view(app, &space_id, deadline_id));
	let (mocks, mocks_failed) = match list_mocks(app, &space_id, Some(deadline_id)) {
		Ok(list) => (list.iter().map(parse_mock_summary).collect(), false),
		Err(err) => {
			eprintln!("[deadlines] couldn't read mocks for {deadline_id}: {}", stop_text(err));
			(Vec::new(), true)
		}
	};

	Ok(Some(DeadlineDetailData {
		space_id: space_id.into(),
		space_name: record["name"].shared(),
		deadline,
		all_deadlines,
		files,
		progress,
		today,
		topic_tallies,
		coverage,
		space_facts,
		graph_off,
		lessons,
		about,
		request,
		mocks,
		progress_failed,
		mocks_failed,
	}))
}


/// Updates a deadline with a minimal diff `patch` and records the learner change.
pub(crate) fn update_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, patch: &Json) -> Result<SpaceDeadlineRecord, DeadlineWriteError> {
	let updated = update_space_deadline(app, space_id, deadline_id, patch).map_err(write_error)?;
	record_deadline_change(app, space_id, &updated, patch);
	Ok(parse_space_deadline(&updated))
}

/// Removes a deadline and its mocks.
pub(crate) fn remove_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str) -> Result<usize, DeadlineWriteError> {
	remove_space_deadline(app, space_id, deadline_id).map_err(write_error)
}

/// The facts of a space whose progress `payload` has none in a topic yet, or `None` once it has topics.
fn facts_before_topics(payload: &Json) -> Option<usize> {
	payload["topics"].items().iter().all(|t| t["ungrouped"].truthy()).then(|| payload["facts"].items().len())
}

/// What the learner loses with a deadline, for the note under the question that asks to remove it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LostWithDeadline {
	pub(crate) mocks: usize,
	/// The mocks could not be listed, so how many go is not known.
	pub(crate) mocks_failed: bool,
	/// A homework lesson works on the deadline's problems. It stays, and can open none of them.
	pub(crate) homework_lesson: bool,
}

/// Reads what goes with the deadline `deadline_id`. A deadline changed to a kind that takes no mocks
/// still has the ones made before.
pub(crate) fn lost_with_deadline(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str) -> LostWithDeadline {
	let (mocks, mocks_failed) = match list_mocks(app, space_id, Some(deadline_id)) {
		Ok(list) => (list.len(), false),
		Err(err) => {
			eprintln!("[deadlines] couldn't list the mocks that go with {deadline_id}: {}", stop_text(err));
			(0, true)
		}
	};
	LostWithDeadline {
		mocks,
		mocks_failed,
		homework_lesson: has_homework_lesson(app, space_id, deadline_id),
	}
}

/// Asks the teacher to run a deadline request (`coverage`, `guide`, or `about`).
pub(crate) fn request_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, kind: RequestKind) -> Result<(), String> {
	request_deadline(app, space_id, deadline_id, kind).map_err(stop_text)
}

/// Creates a new mock exam on `deadline_id`, returning its id.
pub(crate) fn create_mock_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, questions: i64, minutes: Option<i64>) -> Result<String, String> {
	let q = json!(questions);
	let m = minutes.map(|v| json!(v));
	create_mock(app, space_id, Some(deadline_id), &q, m.as_ref()).map_err(stop_text)
}

/// Creates a space-level mock exam with no deadline, returning its id.
pub(crate) fn create_space_mock_now(app: &Arc<gs_services::App>, space_id: &str, questions: i64, minutes: Option<i64>) -> Result<String, String> {
	let q = json!(questions);
	let m = minutes.map(|v| json!(v));
	create_mock(app, space_id, None, &q, m.as_ref()).map_err(stop_text)
}

/// Finds the first unfinished mock (one that isn't Graded yet).
pub(crate) fn open_mock(mocks: &[MockSummaryRecord]) -> Option<&MockSummaryRecord> {
	mocks.iter().find(|m| m.state != MockState::Graded)
}

/// The id of the unfinished mock of `deadline` (`open_mock`), or with None of the whole space (a
/// mock with no deadline), if any.
pub(crate) fn open_mock_id(app: &Arc<gs_services::App>, space_id: &str, deadline: Option<&str>) -> Result<Option<String>, String> {
	let list = list_mocks(app, space_id, deadline).map_err(stop_text)?;
	let mocks: Vec<MockSummaryRecord> = list.iter().map(parse_mock_summary).filter(|m| deadline.is_some() || m.deadline_id.is_empty()).collect();
	Ok(open_mock(&mocks).map(|m| m.id.to_string()))
}

/// Removes one mock exam from `space_id`.
pub(crate) fn delete_mock_now(app: &Arc<gs_services::App>, space_id: &str, mock_id: &str) -> Result<(), String> {
	delete_mock(app, space_id, mock_id).map_err(stop_text)
}

fn write_error(failure: SpaceFailure) -> DeadlineWriteError {
	DeadlineWriteError { code: failure.code, message: failure.error }
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use gs_base::config::Paths;
	use gs_base::fsx::write_text_atomic;
	use gs_services::app::put_settings_section;
	use gs_services::spaces::add_space_deadline;

	use super::*;
	use crate::kit::deadlines::model::{draft_from, update_body_json};

	fn scratch_dir(label: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-deadlines-ops-{label}-{}-{}", std::process::id(), clock::now_ms()));
		std::fs::create_dir_all(&dir).unwrap();
		dir
	}

	#[test]
	fn service_round_trips_deadlines_detail_about_and_remove() {
		let root = scratch_dir("roundtrip");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let created = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap();
		let space_id = created["id"].str_or_empty().to_owned();

		let about_path = root.join("about.md");
		write_text_atomic(&about_path, "## Format\n\nTwo coding rounds.\n").unwrap();
		let added_file = gs_services::spaces::add_copied_file(&app, &space_id, "about.md", b"## Format\n\nTwo coding rounds.\n").unwrap();
		let file_id = added_file["id"].str_or_empty().to_owned();

		let added = parse_space_deadline(
			&add_space_deadline(
				&app,
				&space_id,
				&json!({ "kind": "interview", "name": "Onsite interview", "date": "2026-12-20", "time": "14:30", "fileIds": [file_id], "aboutFileId": file_id }),
			)
			.unwrap(),
		);
		assert_eq!(added.name.as_ref(), "Onsite interview");
		assert_eq!(added.time.as_deref(), Some("14:30"));

		let updated = update_deadline_now(&app, &space_id, &added.id, &json!({ "name": "Final onsite", "time": null, "done": true })).unwrap();
		assert_eq!(updated.name.as_ref(), "Final onsite");
		assert_eq!(updated.time, None);
		assert!(updated.done);

		let detail = read_deadline_detail(&app, &added.id).unwrap().expect("detail present");
		assert_eq!(detail.deadline.name.as_ref(), "Final onsite");
		assert!(detail.about.as_ref().is_some_and(|a| a.text.contains("Two coding rounds")));
		assert_eq!(detail.request.running, None);
		assert!(detail.mocks.is_empty());

		let lost = || lost_with_deadline(&app, &space_id, &added.id);
		app.stores.chats.create_chat("Prepare", Some("study"), Some(&space_id), Some(added.id.as_ref()), &[]).unwrap();
		assert_eq!(lost(), LostWithDeadline::default(), "only a homework lesson works on the deadline's problems");
		app.stores.chats.create_chat("Work on it", Some("homework"), Some(&space_id), Some(added.id.as_ref()), &[]).unwrap();
		assert_eq!(lost(), LostWithDeadline { homework_lesson: true, ..LostWithDeadline::default() });

		let removed_mocks = remove_deadline_now(&app, &space_id, &added.id).unwrap();
		assert_eq!(removed_mocks, 0);
		assert!(read_deadline_detail(&app, &added.id).unwrap().is_none());

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn a_deadline_is_read_with_whether_the_graph_is_off() {
		let root = scratch_dir("graph-off");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let exam = parse_space_deadline(&add_space_deadline(&app, &space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2026-12-20" })).unwrap());
		let graph_off = || read_deadline_detail(&app, &exam.id).unwrap().unwrap().graph_off;
		assert!(!graph_off());
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		assert!(graph_off());

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn the_mocks_of_a_deadline_changed_to_homework_are_still_told_of() {
		let root = scratch_dir("mocks-kind");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let exam = parse_space_deadline(&add_space_deadline(&app, &space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2026-12-20" })).unwrap());
		let mock = json!({ "id": "mock_00000001", "deadlineId": exam.id.as_ref(), "n": 1, "createdAt": "2026-11-01T10:00:00.000Z", "format": { "questions": 5 } });
		app.stores.mocks.write_mock(&space_id, &mock).unwrap();

		update_deadline_now(&app, &space_id, &exam.id, &json!({ "kind": "homework" })).unwrap();
		assert_eq!(lost_with_deadline(&app, &space_id, &exam.id).mocks, 1);
		assert_eq!(remove_deadline_now(&app, &space_id, &exam.id).unwrap(), 1, "the removal takes the mock along");

		let _ = std::fs::remove_dir_all(&root);
	}

	/// With the mocks folder's read permission taken away, the question must not read as if the
	/// deadline had no mocks.
	#[cfg(unix)]
	#[test]
	fn mocks_that_cannot_be_listed_are_told_of_before_a_removal() {
		use std::os::unix::fs::PermissionsExt;
		let root = scratch_dir("mocks-unlisted");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let exam = parse_space_deadline(&add_space_deadline(&app, &space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2026-12-20" })).unwrap());
		let mock = json!({ "id": "mock_00000001", "deadlineId": exam.id.as_ref(), "n": 1, "createdAt": "2026-11-01T10:00:00.000Z", "format": { "questions": 5 } });
		app.stores.mocks.write_mock(&space_id, &mock).unwrap();

		let dir = app.paths.spaces.join(&space_id).join("mocks");
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
		let lost = lost_with_deadline(&app, &space_id, &exam.id);
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert_eq!(lost, LostWithDeadline { mocks_failed: true, ..LostWithDeadline::default() });

		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn the_spaces_facts_are_counted_only_while_none_is_in_a_topic() {
		let facts = json!([{ "id": "a" }, { "id": "b" }]);
		let loose = json!({ "id": "ungrouped", "ungrouped": true });
		assert_eq!(facts_before_topics(&json!({ "facts": facts, "topics": [loose] })), Some(2));
		assert_eq!(facts_before_topics(&json!({ "facts": facts, "topics": [{ "id": "t1" }, loose] })), None);
	}

	#[test]
	fn saving_the_edit_dialog_keeps_the_files_linked_while_it_was_open() {
		let root = scratch_dir("dialog-files");
		let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let ids: Vec<String> = ["a.md", "b.md", "c.md", "d.md"]
			.iter()
			.map(|name| gs_services::spaces::add_copied_file(&app, &space_id, name, format!("# Notes {name}\n").as_bytes()).unwrap()["id"].str_or_empty().to_owned())
			.collect();
		let saved = parse_space_deadline(&add_space_deadline(&app, &space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2026-12-20", "fileIds": [ids[0].as_str(), ids[1].as_str()] })).unwrap());

		// The learner unticks the first file and ticks the third; the teacher links the fourth meanwhile.
		let mut draft = draft_from(&saved);
		draft.file_ids = vec![ids[1].clone().into(), ids[2].clone().into()];
		update_deadline_now(&app, &space_id, &saved.id, &json!({ "fileIds": [ids[0].as_str(), ids[1].as_str(), ids[3].as_str()] })).unwrap();

		let after = update_deadline_now(&app, &space_id, &saved.id, &update_body_json(&saved, &draft)).unwrap();
		let held: Vec<&str> = after.file_ids.iter().map(SharedString::as_ref).collect();
		assert_eq!(held, [ids[1].as_str(), ids[3].as_str(), ids[2].as_str()]);

		let _ = std::fs::remove_dir_all(&root);
	}
}
