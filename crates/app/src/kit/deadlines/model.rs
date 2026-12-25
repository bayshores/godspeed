//! Pure models for the Space Deadlines tab, Edit deadline dialog, deadline requests, and mocks.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::text::searched;
use gs_base::time::parse_date;
use gs_core::contracts::space::is_calendar_date;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::file_series::date_in_name;
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::today_note::{clock_label, day_label, local_day};
use gs_json::{Json, Obj, json};

use crate::derive::progress::due_passed;
use crate::derive::search::typed_words;
use crate::derive::time_left;
use crate::kit::date::parse_time;
use crate::records::deadlines_page::{DeadlineRequestView, LostWithDeadline, MockSummaryRecord, SpaceDeadlineRecord};
use crate::records::files::SpaceFile;

pub(crate) const DETAIL_PAGE: &str = "deadline";

/// The kind picker's choices, in today's order.
pub(crate) const KIND_OPTIONS: &[(&str, &str)] = &[
	("exam", "Exam"),
	("homework", "Homework"),
	("quiz", "Quiz"),
	("project", "Project"),
	("interview", "Interview"),
];

/// Show a filter field inside the deadline dialog's file list from this many files.
pub(crate) const FILE_FILTER_FROM: usize = 8;

/// Stepper bounds for MockBox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StepRange {
	pub(crate) min: i64,
	pub(crate) max: i64,
	pub(crate) step: i64,
	pub(crate) start: i64,
}

pub(crate) const QUESTIONS_RANGE: StepRange = StepRange { min: 1, max: 10, step: 1, start: 5 };
pub(crate) const MINUTES_RANGE: StepRange = StepRange { min: 5, max: 240, step: 5, start: 45 };

pub(crate) fn clamp_step(range: StepRange, value: i64) -> i64 {
	value.clamp(range.min, range.max)
}

/// Editable copy of a deadline held inside the Edit deadline dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineDraft {
	pub(crate) kind: SharedString,
	pub(crate) name: String,
	pub(crate) date: String,
	pub(crate) time: String,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) done: bool,
}

impl DeadlineDraft {
	/// The draft as `parse_space_deadline` reads it back.
	pub(crate) fn to_record(&self) -> Json {
		let file_ids: Vec<&str> = self.file_ids.iter().map(SharedString::as_ref).collect();
		json!({ "kind": self.kind.as_ref(), "name": self.name, "date": self.date, "time": self.time, "fileIds": file_ids, "done": self.done })
	}
}

pub(crate) fn draft_from(d: &SpaceDeadlineRecord) -> DeadlineDraft {
	DeadlineDraft {
		kind: d.kind.clone(),
		name: d.name.to_string(),
		date: d.date.clone(),
		time: d.time.clone().unwrap_or_default(),
		file_ids: d.file_ids.clone(),
		done: d.done,
	}
}

pub(crate) fn kind_label(kind: &str) -> &str {
	KIND_OPTIONS.iter().find_map(|(k, label)| (*k == kind).then_some(*label)).unwrap_or(kind)
}

pub(crate) fn name_placeholder(kind: &str) -> &'static str {
	if kind == "interview" { "Onsite interview" } else { "Homework 5" }
}

/// Validates a draft before Save, returning plain learner words if anything is missing.
pub(crate) fn draft_problem(d: &DeadlineDraft) -> Option<&'static str> {
	if d.name.trim().is_empty() {
		return Some("A deadline needs a name.");
	}
	if !is_calendar_date(&Json::from(d.date.as_str())) {
		return Some("A deadline needs a date.");
	}
	if !d.time.is_empty() && parse_time(&d.time).is_none() {
		return Some("The time needs to look like 23:59, or be left empty.");
	}
	None
}

/// Minimal diff JSON payload for `update_space_deadline` (empty object when unchanged).
pub(crate) fn update_body_json(saved: &SpaceDeadlineRecord, d: &DeadlineDraft) -> Json {
	let mut obj = Obj::new();
	let name = d.name.trim();
	if d.kind != saved.kind {
		obj.insert("kind", d.kind.as_ref());
	}
	if name != saved.name.as_ref() {
		obj.insert("name", name);
	}
	if d.date != saved.date {
		obj.insert("date", d.date.as_str());
	}
	let saved_time = saved.time.as_deref().unwrap_or("");
	if d.time != saved_time {
		if d.time.is_empty() {
			obj.insert("time", Json::Null);
		} else {
			obj.insert("time", d.time.as_str());
		}
	}
	// Only the ticks the learner changed: the teacher may have linked files since the dialog opened.
	for (key, ids, others) in [("addFileIds", &d.file_ids, &saved.file_ids), ("removeFileIds", &saved.file_ids, &d.file_ids)] {
		let changed: Vec<&str> = ids.iter().filter(|id| !others.contains(id)).map(SharedString::as_ref).collect();
		if !changed.is_empty() {
			obj.insert(key, changed);
		}
	}
	if d.done != saved.done {
		obj.insert("done", d.done);
	}
	Json::Obj(obj)
}

pub(crate) fn draft_changed(saved: &SpaceDeadlineRecord, d: &DeadlineDraft) -> bool {
	update_body_json(saved, d).as_obj().is_some_and(|o| !o.is_empty())
}

/// Toggles `file_id` in `current` while keeping the space's file order.
pub(crate) fn toggle_file_id(current: &[SharedString], file_id: &SharedString, space_order: &[SharedString]) -> Vec<SharedString> {
	let mut set: HashSet<&str> = current.iter().map(SharedString::as_ref).collect();
	if !set.remove(file_id.as_ref()) {
		set.insert(file_id.as_ref());
	}
	let mut out: Vec<SharedString> = space_order.iter().filter(|id| set.contains(id.as_ref())).cloned().collect();
	for id in current {
		if set.contains(id.as_ref()) && !space_order.contains(id) {
			out.push(id.clone());
		}
	}
	out
}

/// The files the Edit dialog lists: the space's study files, and any other file the saved deadline
/// holds. The draft's own ticks are left out of it, so a file keeps its row when it is unticked.
pub(crate) fn dialog_files<'a>(files: &'a [SpaceFile], saved_ids: &[SharedString]) -> Vec<&'a SpaceFile> {
	files.iter().filter(|f| f.kind == FileKind::Study || saved_ids.contains(&f.id)).collect()
}

/// Filters dialog files by space-separated words (case-insensitive).
pub(crate) fn filter_dialog_files<'a>(files: &'a [&'a SpaceFile], query: &str) -> Vec<&'a SpaceFile> {
	let words = typed_words(query);
	if words.is_empty() {
		return files.to_vec();
	}
	files
		.iter()
		.copied()
		.filter(|f| {
			let name = searched(&f.name);
			words.iter().all(|w| name.contains(w.as_str()))
		})
		.collect()
}

/// "2026-10-27" -> "Oct 27"; empty string for invalid or undated names.
pub(crate) fn month_day(date: &str) -> String {
	let label = day_label(date);
	label.split_once(' ').map_or(label.clone(), |(_, rest)| rest.to_owned())
}

/// "2026-10-29" -> "Thursday Oct 29".
pub(crate) fn long_day(date: &str) -> String {
	let label = day_label(date);
	let Some((short, rest)) = label.split_once(' ') else { return label };
	let full = match short {
		"Sun" => "Sunday",
		"Mon" => "Monday",
		"Tue" => "Tuesday",
		"Wed" => "Wednesday",
		"Thu" => "Thursday",
		"Fri" => "Friday",
		"Sat" => "Saturday",
		_ => short,
	};
	format!("{full} {rest}")
}

/// A file's date extracted from its name ("Oct 27"), or `None`.
pub(crate) fn file_day_label(name: &str) -> Option<String> {
	date_in_name(name).map(|d| month_day(&d))
}

pub(crate) fn is_overdue(d: &SpaceDeadlineRecord, now_ms: i64) -> bool {
	due_passed(d.due_ms, now_ms)
}

/// Head date line on Deadline detail: "Exam, Tuesday Dec 8, 11:59 PM".
pub(crate) fn when_line(d: &SpaceDeadlineRecord) -> String {
	let mut parts = vec![kind_label(&d.kind).to_owned(), long_day(&d.date)];
	if let Some(time) = d.time.as_deref().filter(|t| parse_time(t).is_some()) {
		parts.push(clock_label(time));
	}
	parts.join(", ")
}

/// Timing status line for the Deadline detail head: "Done", "In 3 days", "In 12 min", "6 days late", or "Soon".
pub(crate) fn status_line(d: &SpaceDeadlineRecord, now_ms: i64) -> String {
	if d.done {
		return "Done".to_owned();
	}
	if let Some(due_ms) = d.due_ms {
		let raw = time_left::long(due_ms, now_ms);
		let mut chars = raw.chars();
		return match chars.next() {
			Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
			None => raw,
		};
	}
	"Soon".to_owned()
}

/// Note shown under "Remove {deadline}?" when something goes with the deadline.
pub(crate) fn lost_with_deadline_line(lost: LostWithDeadline) -> Option<String> {
	let mocks = match lost.mocks {
		_ if lost.mocks_failed => Some("Its mocks couldn't be checked.".to_owned()),
		0 => None,
		1 => Some("Its mock is removed too.".to_owned()),
		n => Some(format!("Its {n} mocks are removed too.")),
	};
	let homework = lost.homework_lesson.then(|| "Its homework lesson can open no more problems.".to_owned());
	let lines: Vec<String> = mocks.into_iter().chain(homework).collect();
	(!lines.is_empty()).then(|| lines.join(" "))
}

/// What the live request banner says while the teacher runs a deadline request.
pub(crate) fn request_doing(kind: RequestKind) -> &'static str {
	match kind {
		RequestKind::Coverage => "working out what's on it",
		RequestKind::Guide => "writing a study guide",
		RequestKind::About => "rewriting what it's like",
	}
}

/// Feedback line beside an Ask button after a request failed or changed nothing.
pub(crate) fn request_failed_line(state: &DeadlineRequestView, ask_error: Option<(RequestKind, &str)>, kind: RequestKind, teacher: &str) -> Option<String> {
	if let Some((err_kind, msg)) = ask_error
		&& err_kind == kind
	{
		return Some(msg.to_owned());
	}
	if state.running.is_some() {
		return None;
	}
	let failed = state.failed.as_ref()?;
	if failed.kind != kind {
		return None;
	}
	if let Some(said) = &failed.said {
		Some(format!("{teacher}: {said}"))
	} else {
		Some(format!("{teacher} couldn't finish: {}", failed.error.as_deref().unwrap_or("it changed nothing")))
	}
}

/// Short status text on a mock row in the path.
pub(crate) fn mock_row_line(mock: &MockSummaryRecord) -> String {
	match mock.state {
		MockState::Writing => if mock.error.is_some() { "Couldn't write".to_owned() } else { "Writing…".to_owned() },
		MockState::Ready if mock.questions == 1 => "1 question".to_owned(),
		MockState::Ready => format!("{} questions", mock.questions),
		MockState::Running => "In progress".to_owned(),
		MockState::Paused => "Paused".to_owned(),
		MockState::Grading => if mock.error.is_some() { "Couldn't grade".to_owned() } else { "Grading…".to_owned() },
		MockState::Graded => format!("{} of {}", mock.solved.unwrap_or(0), mock.questions),
	}
}

/// Formats a mock timestamp ("YYYY-MM-DD..." ISO string) as "Nov 12".
pub(crate) fn mock_day_label(iso: &str) -> String {
	parse_date(iso).map(|ms| month_day(&local_day(ms))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::deadlines_page::parse_space_deadline;
	use crate::records::files::parse_space_file;

	fn sample_deadline(id: &str, kind: &str, date: &str, done: bool) -> SpaceDeadlineRecord {
		let due_ms = parse_date(&format!("{date}T23:59:59.999"));
		SpaceDeadlineRecord {
			id: id.to_owned().into(),
			kind: kind.to_owned().into(),
			name: format!("Item {id}").into(),
			date: date.to_owned(),
			time: None,
			due_ms,
			file_ids: vec!["f1".into()],
			left_out_ids: Vec::new(),
			source: None,
			assignment_file_id: None,
			about_file_id: None,
			done,
			problems: Vec::new(),
		}
	}

	#[test]
	fn draft_validation_diff_and_lists_match_rules() {
		let mut draft = DeadlineDraft { kind: "homework".into(), name: String::new(), date: String::new(), time: String::new(), file_ids: Vec::new(), done: false };
		assert_eq!(draft_problem(&draft), Some("A deadline needs a name."));
		draft.name = "Midterm 1".to_owned();
		assert_eq!(draft_problem(&draft), Some("A deadline needs a date."));
		draft.date = "2026-12-08".to_owned();
		assert_eq!(draft_problem(&draft), None);
		draft.time = "99:00".to_owned();
		assert!(draft_problem(&draft).is_some());
		draft.time = "19:30".to_owned();
		assert_eq!(draft_problem(&draft), None);

		let saved = sample_deadline("d1", "exam", "2026-12-08", false);
		let mut edit = draft_from(&saved);
		assert!(!draft_changed(&saved, &edit));
		edit.name = "Midterm 1 Revised".to_owned();
		edit.done = true;
		let patch = update_body_json(&saved, &edit);
		assert_eq!(patch["name"].as_str(), Some("Midterm 1 Revised"));
		assert_eq!(patch["done"].as_bool(), Some(true));
		assert!(patch.get("date").is_none());
		assert!(patch.get("addFileIds").is_none() && patch.get("removeFileIds").is_none());

		let mut edit = draft_from(&saved);
		edit.file_ids = vec!["f2".into()];
		assert_eq!(gs_json::stringify(&update_body_json(&saved, &edit)), r#"{"addFileIds":["f2"],"removeFileIds":["f1"]}"#);
		edit.done = true;
		for time in ["19:30", ""] {
			edit.time = time.to_owned();
			assert_eq!(draft_from(&parse_space_deadline(&edit.to_record())), edit, "an edit kept unsaved came back different");
		}
	}

	#[test]
	fn the_dialog_lists_study_files_and_the_info_files_the_saved_deadline_holds() {
		let mut files: Vec<SpaceFile> = (1..=7).map(|n| parse_space_file(&json!({ "id": format!("f{n}"), "name": format!("Notes {n}.pdf"), "kind": "study" }))).collect();
		files.push(parse_space_file(&json!({ "id": "syllabus", "name": "Syllabus.pdf", "kind": "info" })));
		assert_eq!(dialog_files(&files, &["syllabus".into()]).len(), FILE_FILTER_FROM);
		assert_eq!(dialog_files(&files, &[]).len(), 7);
	}

	#[test]
	fn a_file_name_with_separate_accents_is_found_by_the_typed_word() {
		let files = ["Re\u{301}sume\u{301}.pdf", "Notes.pdf"].map(|name| parse_space_file(&json!({ "id": name, "name": name })));
		let listed: Vec<&SpaceFile> = files.iter().collect();
		assert_eq!(filter_dialog_files(&listed, "r\u{e9}sum\u{e9}"), [&files[0]]);
		assert_eq!(filter_dialog_files(&listed, "re\u{301}sume\u{301} pdf"), [&files[0]]);
	}

	#[test]
	fn a_ready_mock_says_how_many_questions_it_has() {
		let ready = |questions| MockSummaryRecord {
			id: "mock_1".into(),
			deadline_id: "d1".into(),
			n: 1,
			state: MockState::Ready,
			questions,
			minutes: None,
			created_at: String::new(),
			ended_at: None,
			solved: None,
			working: false,
			error: None,
		};
		assert_eq!(mock_row_line(&ready(1)), "1 question");
		assert_eq!(mock_row_line(&ready(5)), "5 questions");
	}

	#[test]
	fn request_failed_and_lost_with_deadline_wording() {
		let line = |mocks: usize, homework_lesson: bool| lost_with_deadline_line(LostWithDeadline { mocks, mocks_failed: false, homework_lesson });
		assert_eq!(line(0, false), None);
		assert_eq!(line(1, false).as_deref(), Some("Its mock is removed too."));
		assert_eq!(line(3, false).as_deref(), Some("Its 3 mocks are removed too."));
		assert_eq!(line(0, true).as_deref(), Some("Its homework lesson can open no more problems."));
		assert_eq!(line(1, true).as_deref(), Some("Its mock is removed too. Its homework lesson can open no more problems."));
		let unlisted = LostWithDeadline { mocks: 0, mocks_failed: true, homework_lesson: false };
		assert_eq!(lost_with_deadline_line(unlisted).as_deref(), Some("Its mocks couldn't be checked."));

		let state = DeadlineRequestView {
			running: None,
			failed: Some(crate::records::deadlines_page::DeadlineRequestFailed {
				kind: RequestKind::Coverage,
				said: Some("Couldn't find a syllabus.".into()),
				error: None,
			}),
		};
		assert_eq!(request_failed_line(&state, None, RequestKind::Coverage, "Quigley").as_deref(), Some("Quigley: Couldn't find a syllabus."));
		assert_eq!(request_failed_line(&state, None, RequestKind::Guide, "Quigley"), None);
		assert_eq!(when_line(&sample_deadline("d1", "exam", "2026-12-08", false)), "Exam, Tuesday Dec 8");
		let done_dl = sample_deadline("d1", "exam", "2026-12-08", true);
		assert_eq!(status_line(&done_dl, 0), "Done");
		let open_dl = sample_deadline("d2", "exam", "2026-12-08", false);
		let due = open_dl.due_ms.unwrap();
		assert_eq!(status_line(&open_dl, due - 3 * gs_base::time::DAY_MS), "In 3 days");
		assert_eq!(status_line(&open_dl, due + 2 * gs_base::time::DAY_MS), "2 days late");
	}
}
