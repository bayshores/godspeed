//! Pure models for the Space Deadlines tab, Add/Edit deadline dialog, deadline requests, and mocks.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::time::{DAY_MS, parse_date};
use gs_core::contracts::space::is_calendar_date;
use gs_core::mocks::mock::{MockState, takes_mocks};
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::file_series::date_in_name;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::{clock_label, day_label, local_day};
use gs_core::study::homework::has_problems;
use gs_json::{Json, Obj};

use crate::derive::time_left::{calendar_days, count_left};
use crate::kit::date::parse_time;
use crate::records::deadlines_page::{DeadlineRequestView, MockSummaryRecord, SpaceDeadlineRecord, WaitingDeadlineRecord};
use crate::records::files::SpaceFile;
use crate::records::progress::DeadlineProgress;

pub(crate) const PAGE: &str = "deadlines";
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

/// Editable copy of a deadline held inside Add/Edit deadline dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineDraft {
	pub(crate) kind: SharedString,
	pub(crate) name: String,
	pub(crate) date: String,
	pub(crate) time: String,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) done: bool,
}

/// Pre-filled seed when opening "Add a deadline" from a waiting interview or rhythm gap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineSeed {
	pub(crate) kind: SharedString,
	pub(crate) name: String,
	pub(crate) date: Option<String>,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) id: Option<SharedString>,
	pub(crate) about_file_id: Option<SharedString>,
}

impl Default for DeadlineDraft {
	fn default() -> Self {
		Self { kind: "homework".into(), name: String::new(), date: String::new(), time: String::new(), file_ids: Vec::new(), done: false }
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

pub(crate) fn seed_from_waiting(w: &WaitingDeadlineRecord) -> DeadlineSeed {
	DeadlineSeed {
		kind: "interview".into(),
		name: w.name.to_string(),
		date: None,
		file_ids: w.file_ids.clone(),
		id: Some(w.id.clone()),
		about_file_id: w.about_file_id.clone(),
	}
}

pub(crate) fn seed_from_gap(gap: &Gap) -> DeadlineSeed {
	DeadlineSeed {
		kind: gap.kind.clone().unwrap_or_else(|| "homework".to_owned()).into(),
		name: gap.name.clone().unwrap_or_else(|| gap.label.clone().unwrap_or_default()),
		date: gap.day.clone(),
		file_ids: Vec::new(),
		id: None,
		about_file_id: None,
	}
}

pub(crate) fn draft_from_seed(seed: &DeadlineSeed) -> DeadlineDraft {
	DeadlineDraft {
		kind: seed.kind.clone(),
		name: seed.name.clone(),
		date: seed.date.clone().unwrap_or_default(),
		time: String::new(),
		file_ids: seed.file_ids.clone(),
		done: false,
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

/// JSON payload for `add_space_deadline`.
pub(crate) fn add_body_json(d: &DeadlineDraft, seed: Option<&DeadlineSeed>) -> Json {
	let mut obj = Obj::new();
	if let Some(id) = seed.and_then(|s| s.id.as_ref()) {
		obj.insert("id", id.as_ref());
	}
	obj.insert("kind", d.kind.as_ref());
	obj.insert("name", d.name.trim());
	obj.insert("date", d.date.as_str());
	if !d.time.is_empty() {
		obj.insert("time", d.time.as_str());
	}
	obj.insert("fileIds", d.file_ids.iter().map(|id| id.as_ref()).collect::<Vec<_>>());
	if let Some(about_id) = seed.and_then(|s| s.about_file_id.as_ref()) {
		obj.insert("aboutFileId", about_id.as_ref());
	}
	Json::Obj(obj)
}

fn same_id_set(a: &[SharedString], b: &[SharedString]) -> bool {
	if a.len() != b.len() {
		return false;
	}
	let set: HashSet<&str> = a.iter().map(SharedString::as_ref).collect();
	b.iter().all(|id| set.contains(id.as_ref()))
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
	if !same_id_set(&d.file_ids, &saved.file_ids) {
		obj.insert("fileIds", d.file_ids.iter().map(|id| id.as_ref()).collect::<Vec<_>>());
	}
	if d.done != saved.done {
		obj.insert("done", d.done);
	}
	Json::Obj(obj)
}

pub(crate) fn draft_changed(saved: Option<&SpaceDeadlineRecord>, d: &DeadlineDraft, seed: &DeadlineDraft) -> bool {
	match saved {
		Some(s) => update_body_json(s, d).as_obj().is_some_and(|o| !o.is_empty()),
		None => d != seed,
	}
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

/// Filters dialog files by space-separated words (case-insensitive).
pub(crate) fn filter_dialog_files<'a>(files: &'a [&'a SpaceFile], query: &str) -> Vec<&'a SpaceFile> {
	let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
	if words.is_empty() {
		return files.to_vec();
	}
	files
		.iter()
		.copied()
		.filter(|f| {
			let lower = f.name.to_lowercase();
			words.iter().all(|w| lower.contains(w.as_str()))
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
	d.due_ms.is_some_and(|due| due <= now_ms)
}

pub(crate) fn due_this_week(d: &SpaceDeadlineRecord, now_ms: i64) -> bool {
	d.due_ms.is_some_and(|due| due > now_ms && calendar_days(now_ms, due) <= 6)
}

/// Splits deadlines into "Coming up" (soonest first) and "Done or past" (latest first).
pub(crate) fn deadline_lists(deadlines: &[SpaceDeadlineRecord], now_ms: i64) -> (Vec<&SpaceDeadlineRecord>, Vec<&SpaceDeadlineRecord>) {
	let mut coming: Vec<&SpaceDeadlineRecord> = Vec::new();
	let mut past: Vec<&SpaceDeadlineRecord> = Vec::new();
	for d in deadlines {
		if d.done || is_overdue(d, now_ms) {
			past.push(d);
		} else {
			coming.push(d);
		}
	}
	let cmp = |a: &&SpaceDeadlineRecord, b: &&SpaceDeadlineRecord| a.date.cmp(&b.date).then_with(|| a.time.as_deref().unwrap_or("24:00").cmp(b.time.as_deref().unwrap_or("24:00"))).then_with(|| a.name.cmp(&b.name));
	coming.sort_by(cmp);
	past.sort_by(|a, b| cmp(b, a));
	(coming, past)
}

/// One row of the Deadlines tab's "Coming up" list: either a deadline or a missing-deadline outline.
pub(crate) enum ComingRow<'a> {
	Deadline(&'a SpaceDeadlineRecord),
	Gap(&'a Gap),
}

pub(crate) fn gap_due_ms(gap: &Gap) -> Option<i64> {
	gap.day.as_deref().and_then(|day| parse_date(&format!("{day}T23:59:59.999")))
}

/// Merges upcoming deadlines and gap outlines by due moment.
pub(crate) fn coming_rows<'a>(coming: &[&'a SpaceDeadlineRecord], gaps: &'a [Gap]) -> Vec<ComingRow<'a>> {
	let mut tagged: Vec<(i64, u8, ComingRow<'a>)> = Vec::with_capacity(coming.len() + gaps.len());
	for g in gaps {
		tagged.push((gap_due_ms(g).unwrap_or(i64::MAX), 0, ComingRow::Gap(g)));
	}
	for &d in coming {
		tagged.push((d.due_ms.unwrap_or(i64::MAX), 1, ComingRow::Deadline(d)));
	}
	tagged.sort_by_key(|(ms, ord, _)| (*ms, *ord));
	tagged.into_iter().map(|(_, _, row)| row).collect()
}

/// Progress summary words shared between Deadlines tab rows and Deadline detail head.
pub(crate) fn progress_words(progress: &DeadlineProgress) -> Option<String> {
	if let Some(p) = progress.problems {
		return Some(format!("{} of {} problems done", p.done, p.total));
	}
	progress.ready.map(|r| format!("{}% ready", (r * 100.0).round() as u32))
}

/// Line under a deadline row's name on the Deadlines tab.
pub(crate) fn deadline_line(d: &SpaceDeadlineRecord, progress: Option<&DeadlineProgress>, now_ms: i64) -> String {
	let past = d.done || is_overdue(d, now_ms);
	let due = if !has_problems(&d.kind) { "" } else if past { "was due " } else { "due " };
	let note = if past {
		String::new()
	} else {
		progress.and_then(progress_words).map(|w| format!(". {w}")).unwrap_or_default()
	};
	format!("{}, {due}{}{note}", kind_label(&d.kind), long_day(&d.date))
}

/// Head date line on Deadline detail: "Exam, Tuesday Dec 8, 11:59 PM".
pub(crate) fn when_line(d: &SpaceDeadlineRecord) -> String {
	let mut parts = vec![kind_label(&d.kind).to_owned(), long_day(&d.date)];
	if let Some(time) = d.time.as_deref().filter(|t| parse_time(t).is_some()) {
		parts.push(clock_label(time));
	}
	parts.join(", ")
}

/// Count block text: `("3", "days")` or `("5", "hours")`.
pub(crate) fn count_block_parts(due_ms: i64, now_ms: i64) -> (String, String) {
	count_left(due_ms, now_ms)
}

/// Whether `kind` supports practice mocks (`exam`, `quiz`, `interview`).
pub(crate) fn kind_takes_mocks(kind: &str) -> bool {
	takes_mocks(&Json::from(kind))
}

/// Whether "Take a mock" shows on Deadline detail.
pub(crate) fn can_write_mock(has_facts: bool, has_about: bool) -> bool {
	has_facts || has_about
}

/// Note shown under "Remove {deadline}?" when the deadline has mocks.
pub(crate) fn mocks_removed_line(count: usize) -> Option<String> {
	match count {
		0 => None,
		1 => Some("Its mock is removed too.".to_owned()),
		n => Some(format!("Its {n} mocks are removed too.")),
	}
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

/// Finds the first unfinished mock (one that isn't Graded yet).
pub(crate) fn open_mock(mocks: &[MockSummaryRecord]) -> Option<&MockSummaryRecord> {
	mocks.iter().find(|m| m.state != MockState::Graded)
}

/// Label for the unfinished mock CTA button.
pub(crate) fn open_mock_label(mock: &MockSummaryRecord) -> String {
	match mock.state {
		MockState::Writing => format!("Mock {} is being written", mock.n),
		MockState::Ready => format!("Start Mock {}", mock.n),
		MockState::Running | MockState::Paused => format!("Continue Mock {}", mock.n),
		MockState::Grading => format!("Mock {} is being graded", mock.n),
		MockState::Graded => format!("Open Mock {}", mock.n),
	}
}

/// Short status text on a mock row in `PathMocks`.
pub(crate) fn mock_row_line(mock: &MockSummaryRecord) -> String {
	match mock.state {
		MockState::Writing => if mock.error.is_some() { "Couldn't write".to_owned() } else { "Writing...".to_owned() },
		MockState::Ready => format!("{} questions", mock.questions),
		MockState::Running => "In progress".to_owned(),
		MockState::Paused => "Paused".to_owned(),
		MockState::Grading => if mock.error.is_some() { "Couldn't grade".to_owned() } else { "Grading...".to_owned() },
		MockState::Graded => format!("{} of {}", mock.solved.unwrap_or(0), mock.questions),
	}
}

/// Formats a mock timestamp ("YYYY-MM-DD..." ISO string) as "Nov 12".
pub(crate) fn mock_day_label(iso: &str) -> String {
	parse_date(iso).map(|ms| month_day(&local_day(ms))).unwrap_or_default()
}

/// "Ask <teacher> to update" starter line for Deadlines tab.
pub(crate) fn update_deadlines_line(space_name: &str) -> String {
	format!("Check my files in {space_name} and update its deadlines.")
}

/// Helper to make `DAY_MS` used only where needed; returns whether a deadline is within 24h.
pub(crate) fn is_due_soon(due_ms: i64, now_ms: i64) -> bool {
	due_ms > now_ms && due_ms - now_ms <= DAY_MS
}

#[cfg(test)]
mod tests {
	use super::*;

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
		let mut draft = DeadlineDraft::default();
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
		assert!(!draft_changed(Some(&saved), &edit, &draft_from(&saved)));
		edit.name = "Midterm 1 Revised".to_owned();
		edit.done = true;
		let patch = update_body_json(&saved, &edit);
		assert_eq!(patch["name"].as_str(), Some("Midterm 1 Revised"));
		assert_eq!(patch["done"].as_bool(), Some(true));
		assert!(patch.get("date").is_none());

		let now = parse_date("2026-12-01T12:00:00").unwrap();
		let d_past = sample_deadline("p1", "quiz", "2026-11-28", false);
		let d_done = sample_deadline("p2", "homework", "2026-12-10", true);
		let d_soon = sample_deadline("c1", "exam", "2026-12-05", false);
		let d_later = sample_deadline("c2", "homework", "2026-12-15", false);
		let all = vec![d_later, d_done, d_soon, d_past];
		let (coming, past) = deadline_lists(&all, now);
		assert_eq!(coming.iter().map(|d| d.id.as_ref()).collect::<Vec<_>>(), vec!["c1", "c2"]);
		assert_eq!(past.iter().map(|d| d.id.as_ref()).collect::<Vec<_>>(), vec!["p2", "p1"]);
	}

	#[test]
	fn request_failed_and_mocks_removed_wording() {
		assert_eq!(mocks_removed_line(0), None);
		assert_eq!(mocks_removed_line(1).as_deref(), Some("Its mock is removed too."));
		assert_eq!(mocks_removed_line(3).as_deref(), Some("Its 3 mocks are removed too."));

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
	}
}
