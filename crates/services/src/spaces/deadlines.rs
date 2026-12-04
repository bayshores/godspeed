//! A space's deadlines, added by the learner (Edit space) or the teacher from the syllabus
//! (add_space_deadline). The store validates; these map its refusals.

use std::sync::Arc;

use gs_base::{locale, time};
use gs_core::contracts::space::compare_deadlines;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};
use gs_store::spaces::SpaceError;

use super::files::file_in;
use super::space_card::space_file_path;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::mocks::mocks::remove_deadline_mocks;

fn deadline_failure(err: SpaceError) -> SpaceFailure {
	match err {
		SpaceError::Deadline(e) => SpaceFailure { status: if e.code == "deadline_not_found" { 404 } else { 400 }, code: e.code.to_owned(), error: e.message },
		SpaceError::Other(message) => SpaceFailure::thrown(message),
	}
}

pub fn list_space_deadlines(app: &App, space_id: &str) -> SpaceOutcome<Json> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	let record = with_problem_lists(&record);
	Ok(if record["deadlines"].is_null() { json!([]) } else { record["deadlines"].clone() })
}

/// `init` holds `kind`, `name`, `date` and optionally `time`, `fileIds`, `leftOutIds`, `source`
/// and `assignmentFileId`.
pub fn add_space_deadline(app: &App, space_id: &str, init: &Json) -> SpaceOutcome<Json> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return no_space();
	}
	app.stores.spaces.add_deadline(space_id, init).map_err(deadline_failure)
}

pub fn update_space_deadline(app: &Arc<App>, space_id: &str, deadline_id: &str, patch: &Json) -> SpaceOutcome<Json> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return no_space();
	}
	app.stores.spaces.update_deadline(space_id, deadline_id, patch).map_err(deadline_failure)
}

/// Removes a deadline with its cheat sheet and its mocks; how many mocks went with it.
pub fn remove_space_deadline(app: &App, space_id: &str, deadline_id: &str) -> SpaceOutcome<usize> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return no_space();
	}
	match app.stores.spaces.remove_deadline(space_id, deadline_id) {
		Ok(true) => {}
		Ok(false) => return fail(404, "deadline_not_found", format!("No deadline \"{deadline_id}\" in this space")),
		Err(err) => return Err(SpaceFailure::thrown(err)),
	}
	app.stores.cheat_sheets.remove_cheat_sheet(space_id, deadline_id).map_err(SpaceFailure::thrown)?;
	remove_deadline_mocks(app, space_id, deadline_id).map_err(SpaceFailure::thrown)
}

/// What a deadline's "What it's like" file says: `{fileId, name, text}`, or None when it has no
/// such file or the file can't be read as text or is empty. A mock can be written from it only
/// then, and only then does the window show it.
pub fn deadline_about(app: &App, space_id: &str, deadline_id: &str) -> Option<Json> {
	let record = app.stores.spaces.get_space(space_id)?;
	let deadline = record["deadlines"].as_arr()?.iter().find(|d| d["id"].as_str() == Some(deadline_id))?;
	let file = file_in(&record, deadline["aboutFileId"].as_str()?)?;
	let text = std::fs::read_to_string(space_file_path(app, &record, file)?).ok().filter(|t| !t.trim().is_empty())?;
	Some(json!({ "fileId": file["id"], "name": file["name"], "text": text }))
}

/// The deadlines `keep` picks from already-loaded open space records, soonest due first, each with
/// its space id and name.
fn deadlines_in(records: &[Json], keep: impl Fn(&Json) -> bool) -> Vec<Json> {
	let mut out = Vec::new();
	for record in records {
		if record["closed"].truthy() {
			continue;
		}
		let record = with_problem_lists(record);
		for d in record["deadlines"].items().iter() {
			if !keep(d) {
				continue;
			}
			let mut open = d.clone();
			if let Some(obj) = open.as_obj_mut() {
				obj.insert("spaceId", record["id"].clone());
				obj.insert("spaceName", record["name"].clone());
			}
			out.push(open);
		}
	}
	out.sort_by(|a, b| compare_deadlines(a, b).then_with(|| locale::compare(a["spaceName"].str_or_empty(), b["spaceName"].str_or_empty())));
	out
}

/// Every deadline not yet done (Home).
pub fn list_open_deadlines(app: &App) -> Vec<Json> {
	deadlines_in(&app.stores.spaces.list_space_records(), |d| !d["done"].truthy())
}

/// The deadlines ticked done on `day` (a local day, YYYY-MM-DD): Home keeps them, stamped, until
/// the day ends.
pub fn list_deadlines_done_on(app: &App, day: &str) -> Vec<Json> {
	let done_on = |at: &Json| at.as_str().and_then(time::parse_date).is_some_and(|ms| local_day(ms) == day);
	deadlines_in(&app.stores.spaces.list_space_records(), |d| d["done"].truthy() && d["doneAt"].truthy() && done_on(&d["doneAt"]))
}

/// Open deadlines, deadlines ticked done today, and open space gaps computed from one space scan.
pub struct DeadlinesSnapshot {
	pub open: Vec<Json>,
	pub done_today: Vec<Json>,
	pub gaps: Vec<Gap>,
}

/// Reads all spaces once and returns open deadlines, deadlines done on `now`'s local day, and open
/// space gaps.
pub fn deadlines_snapshot(app: &App, now: i64) -> DeadlinesSnapshot {
	let records = app.stores.spaces.list_space_records();
	let today = local_day(now);
	let done_on = |at: &Json| at.as_str().and_then(time::parse_date).is_some_and(|ms| local_day(ms) == today);
	let open = deadlines_in(&records, |d| !d["done"].truthy());
	let done_today = deadlines_in(&records, |d| d["done"].truthy() && d["doneAt"].truthy() && done_on(&d["doneAt"]));
	let gaps = super::gaps::gaps_in(app, &records, now);
	DeadlinesSnapshot { open, done_today, gaps }
}

/// A deadline with its space (deadline ids are unique across spaces): `{ spaceId, deadline }`.
pub fn deadline_with_space(app: &App, deadline_id: &str) -> Option<Json> {
	app.stores.spaces.list_space_records().into_iter().find_map(|record| {
		let record = with_problem_lists(&record);
		let deadline = record["deadlines"].as_arr()?.iter().find(|d| d["id"].as_str() == Some(deadline_id))?;
		Some(json!({ "spaceId": record["id"], "deadline": deadline }))
	})
}

#[cfg(test)]
mod tests {
	use gs_base::clock;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn today_lists_open_deadlines_and_those_ticked_done_today() {
		let root = scratch_dir("deadlines-done-today");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap();
		let add = |name: &str| add_space_deadline(&app, id, &json!({ "kind": "quiz", "name": name, "date": "2026-11-20" })).unwrap();
		let (open, done) = (add("Quiz 1"), add("Quiz 2"));
		update_space_deadline(&app, id, done["id"].as_str().unwrap(), &json!({ "done": true })).unwrap();
		let names = |list: Vec<Json>| list.iter().map(|d| d["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
		assert_eq!(names(list_open_deadlines(&app)), [open["name"].as_str().unwrap()]);
		let now = clock::now_ms();
		let today = local_day(now);
		let done_today = list_deadlines_done_on(&app, &today);
		assert_eq!(names(done_today.clone()), ["Quiz 2"]);
		assert_eq!(done_today[0]["spaceName"].as_str(), Some("Algebra"));
		let snap = deadlines_snapshot(&app, now);
		assert_eq!(names(snap.open), [open["name"].as_str().unwrap()]);
		assert_eq!(names(snap.done_today), ["Quiz 2"]);
		let gap_keys = |gaps: &[Gap]| gaps.iter().map(|g| g.key.clone()).collect::<Vec<_>>();
		let expected_gaps = crate::spaces::gaps::open_gaps(&app, now);
		assert_eq!(gap_keys(&snap.gaps), gap_keys(&expected_gaps));
		assert!(list_deadlines_done_on(&app, "2000-01-01").is_empty());
		app.stores.spaces.update_space(id, &json!({ "closed": true })).unwrap();
		assert!(list_deadlines_done_on(&app, &today).is_empty() && list_open_deadlines(&app).is_empty());
	}
}
