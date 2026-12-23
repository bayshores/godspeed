//! A space's deadlines, added by the learner (Edit space) or the teacher from the syllabus
//! (add_space_deadline). The store validates; these map its refusals.

use std::io::Read as _;
use std::sync::Arc;

use gs_base::encoding::decode_text;
use gs_base::locks::LockKey;
use gs_base::{locale, time};
use gs_core::contracts::space::compare_deadlines;
use gs_core::spaces::problem_list::with_problem_lists;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_files::text::looks_like_text;
use gs_json::{Json, json};
use gs_store::spaces::SpaceError;

use super::deadline_requests::cancel_deadline_request;
use super::files::file_in;
use super::space_card::space_file_path;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::mocks::mocks::{deadline_mocks, remove_deadline_mocks};

fn deadline_failure(err: SpaceError) -> SpaceFailure {
	match err {
		SpaceError::Deadline(e) => SpaceFailure { code: e.code.to_owned(), error: e.message },
		SpaceError::Other(message) => SpaceFailure::thrown(message),
	}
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

/// Removes a deadline and its mocks, and stops the request running on it; how many mocks went with
/// it. Its mocks are read first, under the space's lock: when they cannot be read nothing is
/// removed, so no mock outlives its deadline.
pub fn remove_space_deadline(app: &App, space_id: &str, deadline_id: &str) -> SpaceOutcome<usize> {
	let _guard = app.locks.lock(LockKey::Space(space_id));
	if app.stores.spaces.get_space(space_id).is_none() {
		return no_space();
	}
	let mocks = deadline_mocks(app, space_id, deadline_id).map_err(SpaceFailure::thrown)?;
	match app.stores.spaces.remove_deadline(space_id, deadline_id) {
		Ok(true) => cancel_deadline_request(app, deadline_id),
		Ok(false) => return fail("deadline_not_found", format!("No deadline \"{deadline_id}\" in this space")),
		Err(err) => return Err(SpaceFailure::thrown(err)),
	}
	remove_deadline_mocks(app, space_id, &mocks).map_err(SpaceFailure::thrown)
}

/// What a deadline's "What it's like" file says: `{fileId, name, text}`, or None when it has no
/// such file or the file does not read as text (`about_file`). A mock can be written from it only
/// then, and only then does the window show it.
pub fn deadline_about(app: &App, space_id: &str, deadline_id: &str) -> Option<Json> {
	let record = app.stores.spaces.get_space(space_id)?;
	let deadline = record["deadlines"].as_arr()?.iter().find(|d| d["id"].as_str() == Some(deadline_id))?;
	let (file, path) = about_file(app, &record, deadline)?;
	let text = decode_text(&std::fs::read(path).ok()?);
	Some(json!({ "fileId": file["id"], "name": file["name"], "text": text }))
}

/// How much of a file is read to tell whether it is text.
const TEXT_PROBE: u64 = 8 * 1024;

/// The "What it's like" file of `deadline` in the space `record`, and its path, when the file reads
/// as text with words in it. Only its first `TEXT_PROBE` bytes are read to tell: a PDF or a picture
/// fails within them, and a long text file is not read whole to learn one yes or no.
pub(crate) fn about_file<'a>(app: &App, record: &'a Json, deadline: &Json) -> Option<(&'a Json, String)> {
	let file = file_in(record, deadline["aboutFileId"].as_str()?)?;
	let path = space_file_path(app, record, file)?;
	reads_as_text(&path).then_some((file, path))
}

/// Whether the first `TEXT_PROBE` bytes at `path` are text with words in them. A character cut at
/// the probe's end still counts as text.
fn reads_as_text(path: &str) -> bool {
	let mut head = Vec::new();
	let read = std::fs::File::open(path).and_then(|file| file.take(TEXT_PROBE).read_to_end(&mut head));
	read.is_ok() && looks_like_text(&head) && !decode_text(&head).trim().is_empty()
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

/// Every deadline not yet done.
pub(crate) fn list_open_deadlines(app: &App) -> Vec<Json> {
	deadlines_in(&app.stores.spaces.list_space_records(), |d| !d["done"].truthy())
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
	fn a_file_reads_as_text_by_its_first_part() {
		let root = scratch_dir("deadlines-reads-as-text");
		let file = |name: &str, bytes: &[u8]| {
			let path = root.join(name);
			gs_base::fsx::write_atomic(&path, bytes, None).unwrap();
			path.to_string_lossy().into_owned()
		};
		assert!(reads_as_text(&file("notes.md", "Two coding rounds, an hour each.".as_bytes())));
		assert!(!reads_as_text(&file("blank.md", b"  \n\t ")), "only spaces is no text");
		assert!(reads_as_text(&file("windows.txt", b"\xff\xfeT\0w\0o\0")), "UTF-16 with its mark is text");
		assert!(!reads_as_text(&file("blank.txt", b"\xff\xfe \0\n\0")), "only spaces is no text in UTF-16");
		assert!(!reads_as_text(&file("data.txt", b"T\0w\0o\0")), "zero bytes with no byte order mark are no text");
		assert!(!reads_as_text(&file("about.pdf", b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj")), "a PDF is no text");
		// A long file whose probe ends inside a character, with bytes past the probe never read.
		let mut long = "a".repeat(TEXT_PROBE as usize - 1).into_bytes();
		long.extend("é".as_bytes());
		long.extend([0xff, 0xfe]);
		assert!(reads_as_text(&file("long.md", &long)));
		assert!(!reads_as_text(&root.join("gone.md").to_string_lossy()), "a file that is not there is no text");
	}

	#[test]
	fn a_utf16_file_says_what_a_deadline_is_like() {
		let root = scratch_dir("deadlines-about-utf16");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap();
		let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain("Two coding rounds.".encode_utf16().flat_map(u16::to_le_bytes)).collect();
		let file = crate::spaces::add_copied_file(&app, id, "about.txt", &bytes).unwrap();
		let deadline = add_space_deadline(&app, id, &json!({ "kind": "interview", "name": "Onsite", "date": "2026-11-20", "aboutFileId": file["id"] })).unwrap();
		let about = deadline_about(&app, id, deadline["id"].as_str().unwrap()).unwrap();
		assert_eq!(about["text"].as_str(), Some("Two coding rounds."));
	}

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
		let snap = deadlines_snapshot(&app, now);
		assert_eq!(names(snap.open), [open["name"].as_str().unwrap()]);
		assert_eq!(snap.done_today[0]["spaceName"].as_str(), Some("Algebra"));
		assert_eq!(names(snap.done_today), ["Quiz 2"]);
		let gap_keys = |gaps: &[Gap]| gaps.iter().map(|g| g.key.clone()).collect::<Vec<_>>();
		let expected_gaps = crate::spaces::gaps::open_gaps(&app, now);
		assert_eq!(gap_keys(&snap.gaps), gap_keys(&expected_gaps));
		app.stores.spaces.update_space(id, &json!({ "closed": true })).unwrap();
		let closed = deadlines_snapshot(&app, now);
		assert!(closed.done_today.is_empty() && closed.open.is_empty());
	}
}
