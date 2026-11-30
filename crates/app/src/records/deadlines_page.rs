//! Typed records, JSON parsers, and direct `gs_services` reads/writes for the Space Deadlines tab,
//! Add/Edit deadline dialog, and Deadline detail page.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::clock;
use gs_core::contracts::space::due_at;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};
use gs_services::app::agent_actions::record_deadline_change;
use gs_services::cheat_sheets::space_sheets_view;
use gs_services::graph::progress::progress_for;
use gs_services::mocks::mocks::{create_mock, delete_mock, list_mocks};
use gs_services::spaces::deadline_requests::{deadline_request_view, request_deadline};
use gs_services::spaces::gaps::{answer_gap, open_gaps};
use gs_services::spaces::space_checks::check_spaces_now;
use gs_services::spaces::{SpaceFailure, add_space_deadline, deadline_about, deadline_with_space, remove_space_deadline, update_space_deadline};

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

/// An interview still waiting for its date on a space record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaitingDeadlineRecord {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) about_file_id: Option<SharedString>,
}

/// Status of a deadline's cheat sheet as shown on the Deadlines tab row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetCardRecord {
	pub(crate) deadline_id: SharedString,
	pub(crate) has_sheet: bool,
}

/// Snapshot owned by `DeadlinesPage` for one space.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpaceDeadlinesData {
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) deadlines: Vec<SpaceDeadlineRecord>,
	pub(crate) files: Vec<SpaceFile>,
	pub(crate) waiting_deadline: Option<WaitingDeadlineRecord>,
	pub(crate) sheets: HashMap<SharedString, SheetCardRecord>,
	pub(crate) gaps: Vec<Gap>,
	pub(crate) progress_by_id: HashMap<SharedString, DeadlineProgress>,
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

/// Per-topic right/hinted/answered tally for tooltips and Path ramp rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TopicTallyRecord {
	pub(crate) right: u32,
	pub(crate) hinted: u32,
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
	pub(crate) lessons: Vec<LessonRow>,
	pub(crate) about: Option<DeadlineAboutData>,
	pub(crate) request: DeadlineRequestView,
	pub(crate) mocks: Vec<MockSummaryRecord>,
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
	let opt_str = |key: &str| raw[key].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let problems = raw["problems"]
		.items()
		.iter()
		.map(|p| FileProblemRecord {
			number: SharedString::from(p["number"].str_or_empty().to_owned()),
			title: SharedString::from(p["title"].str_or_empty().to_owned()),
			done: p["done"].truthy(),
		})
		.collect();
	SpaceDeadlineRecord {
		id: SharedString::from(raw["id"].str_or_empty().to_owned()),
		kind: SharedString::from(raw["kind"].str_or_empty().to_owned()),
		name: SharedString::from(raw["name"].str_or_empty().to_owned()),
		date: raw["date"].str_or_empty().to_owned(),
		time: raw["time"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
		due_ms: due_at(raw),
		file_ids: str_list("fileIds"),
		left_out_ids: str_list("leftOutIds"),
		source: opt_str("source"),
		assignment_file_id: opt_str("assignmentFileId"),
		about_file_id: opt_str("aboutFileId"),
		done: raw["done"].truthy(),
		problems,
	}
}

fn parse_waiting_deadline(raw: &Json) -> Option<WaitingDeadlineRecord> {
	raw.as_obj()?;
	let id = raw["id"].as_str().filter(|s| !s.is_empty())?;
	let file_ids = raw["fileIds"].items().iter().filter_map(|v| v.as_str().map(|s| SharedString::from(s.to_owned()))).collect();
	let about_file_id = raw["aboutFileId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	Some(WaitingDeadlineRecord { id: id.to_owned().into(), name: raw["name"].str_or_empty().to_owned().into(), file_ids, about_file_id })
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
		let said = raw["failed"]["said"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		let error = raw["failed"]["error"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		Some(DeadlineRequestFailed { kind, said, error })
	});
	DeadlineRequestView { running, failed }
}

pub(crate) fn parse_mock_summary(raw: &Json) -> MockSummaryRecord {
	let state = match raw["state"].str_or_empty() {
		"writing" => MockState::Writing,
		"ready" => MockState::Ready,
		"running" => MockState::Running,
		"paused" => MockState::Paused,
		"grading" => MockState::Grading,
		"graded" => MockState::Graded,
		_ => MockState::Writing,
	};
	MockSummaryRecord {
		id: SharedString::from(raw["id"].str_or_empty().to_owned()),
		deadline_id: SharedString::from(raw["deadlineId"].str_or_empty().to_owned()),
		n: raw["n"].as_f64().unwrap_or(1.0).max(1.0) as u32,
		state,
		questions: raw["format"]["questions"].as_f64().unwrap_or(5.0).max(1.0) as u32,
		minutes: raw["format"]["minutes"].as_f64().map(|m| m.max(1.0) as u32),
		created_at: raw["createdAt"].str_or_empty().to_owned(),
		ended_at: raw["endedAt"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
		solved: raw["solved"].as_f64().map(|s| s.max(0.0) as u32),
		working: raw["working"].truthy(),
		error: raw["error"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned())),
	}
}

fn parse_topic_tallies(progress_json: &Json) -> HashMap<SharedString, TopicTallyRecord> {
	progress_json["topics"]
		.items()
		.iter()
		.filter_map(|t| {
			let id = t["id"].as_str().filter(|s| !s.is_empty())?;
			Some((
				SharedString::from(id.to_owned()),
				TopicTallyRecord {
					right: t["right"].as_f64().unwrap_or(0.0) as u32,
					hinted: t["hinted"].as_f64().unwrap_or(0.0) as u32,
					answered: t["answered"].as_f64().unwrap_or(0.0) as u32,
				},
			))
		})
		.collect()
}

/// Reads the full Deadlines-tab snapshot for `space_id` directly from `gs_services`.
pub(crate) fn read_space_deadlines(app: &Arc<gs_services::App>, space_id: &str) -> Result<SpaceDeadlinesData, String> {
	let Some(raw_record) = app.stores.spaces.get_space(space_id) else { return Err("No such space".to_owned()) };
	let record = with_problem_lists(&raw_record);
	let deadlines = record["deadlines"].items().iter().map(parse_space_deadline).collect();
	let files = record["files"].items().iter().map(parse_space_file).collect();
	let waiting_deadline = parse_waiting_deadline(&record["waitingDeadline"]);

	let mut sheets = HashMap::new();
	match space_sheets_view(app, space_id) {
		Ok(view) => {
			for card in view["cards"].items() {
				if let Some(id) = card["deadlineId"].as_str().filter(|s| !s.is_empty()) {
					let has_sheet = card["status"].str_or_empty() != "none";
					sheets.insert(SharedString::from(id.to_owned()), SheetCardRecord { deadline_id: id.to_owned().into(), has_sheet });
				}
			}
		}
		Err(err) => eprintln!("[deadlines] couldn't read cheat sheet cards for {space_id}: {}", stop_text(err)),
	}

	let gaps = open_gaps(app, clock::now_ms())
		.into_iter()
		.filter(|g| g.space_id == space_id && g.day.is_some() && g.label.is_some())
		.collect();

	let progress_by_id = match progress_for(app, Some(space_id), None) {
		Ok(Some(payload)) => SpaceProgress::from_payload(&payload).deadlines.into_iter().map(|d| (d.id.clone(), d)).collect(),
		Ok(None) => HashMap::new(),
		Err(err) => {
			eprintln!("[deadlines] couldn't read progress for {space_id}: {err}");
			HashMap::new()
		}
	};

	Ok(SpaceDeadlinesData {
		space_id: space_id.to_owned().into(),
		space_name: record["name"].str_or_empty().to_owned().into(),
		deadlines,
		files,
		waiting_deadline,
		sheets,
		gaps,
		progress_by_id,
	})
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

	let payload = match progress_for(app, Some(space_id.as_str()), None) {
		Ok(value) => value,
		Err(err) => {
			eprintln!("[deadlines] couldn't read space progress for {space_id}: {err}");
			None
		}
	};
	let today = payload.as_ref().and_then(|p| p["today"].as_str()).map(str::to_owned).unwrap_or_else(|| local_day(clock::now_ms()));
	let space_progress = payload.as_ref().map(SpaceProgress::from_payload).unwrap_or_default();
	let progress = space_progress.deadlines.into_iter().find(|d| d.id.as_ref() == deadline_id).unwrap_or_else(|| DeadlineProgress {
		id: deadline.id.clone(),
		date: deadline.date.clone(),
		days_until: gs_core::study::progress::days_between(&today, &deadline.date),
		done: deadline.done,
		has_files: !deadline.file_ids.is_empty(),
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
	let lessons = space_progress.lessons.into_iter().filter(|l| l.deadline_id.as_deref() == Some(deadline_id)).collect();

	let about = deadline_about(app, &space_id, deadline_id).map(|a| DeadlineAboutData {
		file_id: SharedString::from(a["fileId"].str_or_empty().to_owned()),
		name: SharedString::from(a["name"].str_or_empty().to_owned()),
		text: a["text"].str_or_empty().to_owned(),
	});
	let request = parse_request_view(&deadline_request_view(app, &space_id, deadline_id));
	let mocks = match list_mocks(app, &space_id, Some(deadline_id)) {
		Ok(list) => list.iter().map(parse_mock_summary).collect(),
		Err(err) => {
			eprintln!("[deadlines] couldn't read mocks for {deadline_id}: {}", stop_text(err));
			Vec::new()
		}
	};

	Ok(Some(DeadlineDetailData {
		space_id: space_id.into(),
		space_name: record["name"].str_or_empty().to_owned().into(),
		deadline,
		all_deadlines,
		files,
		progress,
		today,
		topic_tallies,
		coverage,
		lessons,
		about,
		request,
		mocks,
	}))
}

/// Adds a deadline to `space_id`, records the learner change, and kicks a coverage check when no
/// files are linked yet (matching the HTTP route).
pub(crate) fn add_deadline_now(app: &Arc<gs_services::App>, space_id: &str, init: &Json) -> Result<SpaceDeadlineRecord, DeadlineWriteError> {
	let added = add_space_deadline(app, space_id, init).map_err(write_error)?;
	record_deadline_change(app, space_id, &added, &Json::from("added"));
	if added["fileIds"].as_arr().is_none_or(Vec::is_empty) {
		check_spaces_now(app, clock::now_ms());
	}
	Ok(parse_space_deadline(&added))
}

/// Updates a deadline with a minimal diff `patch` and records the learner change.
pub(crate) fn update_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, patch: &Json) -> Result<SpaceDeadlineRecord, DeadlineWriteError> {
	let updated = update_space_deadline(app, space_id, deadline_id, patch).map_err(write_error)?;
	record_deadline_change(app, space_id, &updated, patch);
	Ok(parse_space_deadline(&updated))
}

/// Removes a deadline (and its cheat sheet and mocks).
pub(crate) fn remove_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str) -> Result<usize, DeadlineWriteError> {
	remove_space_deadline(app, space_id, deadline_id).map_err(write_error)
}

/// Counts mocks tied to `deadline_id` for the Remove-deadline confirmation note.
pub(crate) fn count_deadline_mocks(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str) -> usize {
	list_mocks(app, space_id, Some(deadline_id)).map(|list| list.len()).unwrap_or(0)
}

/// Waves off a rhythm-gap outline in `space_id`.
pub(crate) fn answer_gap_now(app: &Arc<gs_services::App>, space_id: &str, key: &str) -> Result<(), String> {
	answer_gap(app, space_id, key).map_err(stop_text)
}

/// Asks the teacher to run a deadline request (`coverage`, `guide`, or `about`).
pub(crate) fn request_deadline_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, kind: RequestKind) -> Result<(), String> {
	request_deadline(app, space_id, deadline_id, kind).map_err(stop_text)
}

/// Creates a new mock exam on `deadline_id`, returning its id.
pub(crate) fn create_mock_now(app: &Arc<gs_services::App>, space_id: &str, deadline_id: &str, questions: i64, minutes: Option<i64>) -> Result<String, String> {
	let q = json!(questions);
	let m = minutes.map(|v| json!(v));
	create_mock(app, space_id, deadline_id, &q, m.as_ref()).map_err(stop_text)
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

	use super::*;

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

		let added = add_deadline_now(
			&app,
			&space_id,
			&json!({ "kind": "interview", "name": "Onsite interview", "date": "2026-12-20", "time": "14:30", "fileIds": [file_id], "aboutFileId": file_id }),
		)
		.unwrap();
		assert_eq!(added.name.as_ref(), "Onsite interview");
		assert_eq!(added.time.as_deref(), Some("14:30"));

		let tab = read_space_deadlines(&app, &space_id).unwrap();
		assert_eq!(tab.deadlines.len(), 1);
		assert_eq!(tab.deadlines[0].id, added.id);

		let updated = update_deadline_now(&app, &space_id, &added.id, &json!({ "name": "Final onsite", "time": null, "done": true })).unwrap();
		assert_eq!(updated.name.as_ref(), "Final onsite");
		assert_eq!(updated.time, None);
		assert!(updated.done);

		let detail = read_deadline_detail(&app, &added.id).unwrap().expect("detail present");
		assert_eq!(detail.deadline.name.as_ref(), "Final onsite");
		assert!(detail.about.as_ref().is_some_and(|a| a.text.contains("Two coding rounds")));
		assert_eq!(detail.request.running, None);
		assert!(detail.mocks.is_empty());

		let removed_mocks = remove_deadline_now(&app, &space_id, &added.id).unwrap();
		assert_eq!(removed_mocks, 0);
		assert!(read_deadline_detail(&app, &added.id).unwrap().is_none());

		let _ = std::fs::remove_dir_all(&root);
	}
}
