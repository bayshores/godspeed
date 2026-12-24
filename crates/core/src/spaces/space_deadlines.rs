//! How a space's deadlines are checked, built and
//! changed. The store adds the space record, the lock and the write.

use std::collections::HashSet;

use gs_base::re::collapse_spaces;
use gs_base::text;
use gs_base::time::parse_date;
use gs_json::{Json, Obj, stringify};

use super::page_piece::check_piece;
use super::today_note::local_day;
use crate::contracts::space::{SpaceDeadlineError, MAX_FILE_PROBLEMS, is_calendar_date, is_clock_time, is_deadline_kind};
use crate::study::progress::days_between;

/// A deadline an agent adds more than this many days after it was due is saved done: it keeps
/// the space's history, and the learner has nothing to tick.
pub const PAST_ADD_DAYS: i64 = 7;

/// Whether an agent's new deadline due on `date` is saved done on `today` (both YYYY-MM-DD).
pub fn saved_done(date: &str, today: &str) -> bool {
	days_between(date, today) > PAST_ADD_DAYS
}

fn refuse(code: &'static str, message: String) -> SpaceDeadlineError {
	SpaceDeadlineError { code, message }
}

/// `JSON.stringify(value)` as it prints in a message: a missing value is `undefined`.
fn shown(value: Option<&Json>) -> String {
	value.map_or_else(|| "undefined".to_owned(), stringify)
}

/// Trimmed, whitespace runs one space, cut to at most `max` UTF-16 units.
pub(super) fn squash(raw: &str, max: usize) -> String {
	text::cut16(&collapse_spaces(text::trim(raw)), max)
}

/// A list whose entries are all strings.
pub(super) fn id_list(v: &Json) -> Option<Vec<String>> {
	v.as_arr()?.iter().map(|s| s.as_str().map(str::to_owned)).collect()
}

fn deadline_name(name: Option<&Json>) -> Result<String, SpaceDeadlineError> {
	let clean = name.and_then(Json::as_str).map_or_else(String::new, |n| squash(n, 120));
	if clean.is_empty() {
		return Err(refuse("bad_name", "A deadline needs a name".to_owned()));
	}
	Ok(clean)
}

fn deadline_kind(kind: Option<&Json>) -> Result<String, SpaceDeadlineError> {
	match kind {
		Some(k) if is_deadline_kind(k) => Ok(k.str_or_empty().to_owned()),
		_ => Err(refuse("bad_kind", format!("The kind must be exam, homework, quiz, project or interview (got {})", shown(kind)))),
	}
}

fn deadline_date(date: Option<&Json>) -> Result<String, SpaceDeadlineError> {
	match date {
		Some(d) if is_calendar_date(d) => Ok(d.str_or_empty().to_owned()),
		_ => Err(refuse("bad_date", format!("The date must be a calendar date written YYYY-MM-DD (got {})", shown(date)))),
	}
}

fn deadline_time(time: Option<&Json>) -> Result<String, SpaceDeadlineError> {
	match time {
		Some(t) if is_clock_time(t) => Ok(t.str_or_empty().to_owned()),
		_ => Err(refuse("bad_time", format!("The time must be a 24-hour time written HH:MM (got {})", shown(time)))),
	}
}

/// The ids, each once, when every one is a file of the space.
fn deadline_files(known: &HashSet<String>, ids: Option<&Json>) -> Result<Vec<String>, SpaceDeadlineError> {
	let Some(ids) = ids.and_then(id_list) else { return Err(refuse("unknown_file", "file ids must be a list of space file ids".to_owned())) };
	let unknown: Vec<&str> = ids.iter().filter(|f| !known.contains(*f)).map(String::as_str).collect();
	if !unknown.is_empty() {
		return Err(refuse("unknown_file", format!("Not files of this space: {}", unknown.join(", "))));
	}
	let mut seen = HashSet::new();
	Ok(ids.into_iter().filter(|f| seen.insert(f.clone())).collect())
}

/// `ids` with the files `added` names after them, each once.
fn with_added(known: &HashSet<String>, mut ids: Vec<String>, added: Option<&Json>) -> Result<Vec<String>, SpaceDeadlineError> {
	if added.is_some() {
		for id in deadline_files(known, added)? {
			if !ids.contains(&id) {
				ids.push(id);
			}
		}
	}
	Ok(ids)
}

/// The source note, or None when it is empty.
fn deadline_source(source: Option<&Json>) -> Result<Option<String>, SpaceDeadlineError> {
	let Some(source) = source.and_then(Json::as_str) else { return Err(refuse("bad_source", "The source must be text".to_owned())) };
	Ok(Some(squash(source, 300)).filter(|s| !s.is_empty()))
}

/// An assignment or about file: one of the space's files.
fn deadline_file(known: &HashSet<String>, file_id: Option<&Json>) -> Result<String, SpaceDeadlineError> {
	match file_id.and_then(Json::as_str) {
		Some(id) if known.contains(id) => Ok(id.to_owned()),
		_ => Err(refuse("unknown_file", format!("Not a file of this space: {}", shown(file_id)))),
	}
}

/// The number of a problem as the store keeps it, which a list posted again is matched by.
pub(crate) fn problem_number(problem: &Json) -> String {
	let typed = text::trim(problem["number"].as_str().unwrap_or_default());
	text::trim(&text::slice16(typed, 0, Some(20))).to_owned()
}

/// A problem list as the store keeps it: numbers unique, text trimmed.
pub(crate) fn checked_problems(problems: Option<&Json>) -> Result<Vec<Json>, SpaceDeadlineError> {
	let list = problems.and_then(Json::as_arr).filter(|p| p.len() <= MAX_FILE_PROBLEMS);
	let Some(list) = list else { return Err(refuse("bad_problems", format!("The problems must be a list of at most {MAX_FILE_PROBLEMS}"))) };
	let mut seen = HashSet::new();
	let mut out = Vec::new();
	for (i, p) in list.iter().enumerate() {
		if !matches!(p, Json::Obj(_) | Json::Arr(_)) {
			return Err(refuse("bad_problems", format!("Problem {} is not an object", i + 1)));
		}
		let number = problem_number(p);
		let title = p["title"].as_str().map_or_else(String::new, |t| squash(t, 120));
		let body = p["text"].as_str().map_or_else(String::new, |t| text::slice16(text::trim(t), 0, Some(8000)));
		if number.is_empty() || body.is_empty() {
			return Err(refuse("bad_problems", format!("Problem {} needs a number and its text", i + 1)));
		}
		if !seen.insert(number.clone()) {
			return Err(refuse("bad_problems", format!("Two problems are numbered {number}")));
		}
		let mut problem = Obj::new();
		problem.insert("number", number.clone());
		problem.insert("title", if title.is_empty() { number } else { title });
		problem.insert("text", body);
		// A piece knows its pages, so a problem with one keeps no page of its own.
		match p.get("piece").filter(|piece| !piece.is_null()) {
			Some(piece) => {
				let checked = check_piece(piece).map_err(|why| refuse("bad_problems", format!("Problem {} has a piece that does not hold: {why}", i + 1)))?;
				problem.insert("piece", checked);
			}
			None => {
				if let Some(page) = p["page"].as_f64().filter(|n| n.fract() == 0.0 && *n > 0.0) {
					problem.insert("page", page);
				}
			}
		}
		problem.insert("done", p["done"].as_bool() == Some(true));
		out.push(Json::Obj(problem));
	}
	Ok(out)
}

/// The deadline with these covered and left-out files; a file is never both (`left_out_wins`
/// says which list was just set).
pub(super) fn with_files(mut d: Json, file_ids: Vec<String>, left_out: Option<Vec<String>>, left_out_wins: bool) -> Json {
	let left_out = left_out.unwrap_or_default();
	let covered: Vec<String> = if left_out_wins { file_ids.into_iter().filter(|f| !left_out.contains(f)).collect() } else { file_ids };
	let left: Vec<String> = left_out.into_iter().filter(|f| left_out_wins || !covered.contains(f)).collect();
	if let Some(obj) = d.as_obj_mut() {
		obj.remove("leftOutIds");
		obj.insert("fileIds", covered);
		if !left.is_empty() {
			obj.insert("leftOutIds", left);
		}
	}
	d
}

/// The ids of a space record's files.
pub(crate) fn file_ids_of(record: &Json) -> HashSet<String> {
	record["files"].items().iter().filter_map(|f| f["id"].as_str().map(str::to_owned)).collect()
}

/// A new deadline from `init`: `id` is its new id, `known` the space's file ids.
pub(crate) fn new_deadline(known: &HashSet<String>, init: &Json, id: String) -> Result<Json, SpaceDeadlineError> {
	let time = init.get("time").map(|t| deadline_time(Some(t))).transpose()?;
	let source = init.get("source").map(|s| deadline_source(Some(s))).transpose()?.flatten();
	let assignment = init.get("assignmentFileId").map(|f| deadline_file(known, Some(f))).transpose()?;
	let about = init.get("aboutFileId").map(|f| deadline_file(known, Some(f))).transpose()?;
	let mut base = Obj::new();
	base.insert("id", id);
	base.insert("kind", deadline_kind(init.get("kind"))?);
	base.insert("name", deadline_name(init.get("name"))?);
	base.insert("date", deadline_date(init.get("date"))?);
	if let Some(time) = time {
		base.insert("time", time);
	}
	base.insert("fileIds", Json::Arr(Vec::new()));
	if let Some(source) = source {
		base.insert("source", source);
	}
	if let Some(assignment) = assignment {
		base.insert("assignmentFileId", assignment);
	}
	if let Some(about) = about {
		base.insert("aboutFileId", about);
	}
	// Only an agent's late add comes in done (`saved_done`); it was never ticked, so no `doneAt`.
	base.insert("done", init["done"].as_bool() == Some(true));
	let file_ids = match init.get("fileIds") {
		None | Some(Json::Null) => Vec::new(),
		ids => deadline_files(known, ids)?,
	};
	let left_out = init.get("leftOutIds").map(|l| deadline_files(known, Some(l))).transpose()?;
	Ok(with_files(Json::Obj(base), file_ids, left_out, false))
}

/// Whether a done deadline stays done when `patch` moves it. One saved done as a late add was
/// never ticked and has no `doneAt`, so its new date decides again. An unreadable `now` keeps it.
fn stays_done(prev: &Json, patch: &Json, now: &str) -> bool {
	let moved_to = patch["date"].as_str().filter(|date| prev["date"].as_str() != Some(*date));
	match (moved_to, parse_date(now)) {
		(Some(date), Some(now_ms)) if prev.get("doneAt").is_none() => saved_done(date, &local_day(now_ms)),
		_ => true,
	}
}

/// The deadline `prev` with `patch` applied. `now` stamps a newly ticked deadline. `fileIds` is the
/// whole list of covered files and `leftOutIds` of those left out; `addFileIds`, `removeFileIds`
/// and `addLeftOutIds` change only the files they name.
pub(crate) fn changed_deadline(known: &HashSet<String>, prev: &Json, patch: &Json, now: &str) -> Result<Json, SpaceDeadlineError> {
	// A cleared field is `null` in the patch; a missing one keeps what the deadline had.
	let time = match patch.get("time") {
		None => prev.get("time").cloned(),
		Some(Json::Null) => None,
		Some(t) => Some(Json::from(deadline_time(Some(t))?)),
	};
	let source = match patch.get("source") {
		None => prev.get("source").cloned(),
		Some(Json::Null) => None,
		Some(s) => deadline_source(Some(s))?.map(Json::from),
	};
	let file_field = |key: &str| -> Result<Option<Json>, SpaceDeadlineError> {
		Ok(match patch.get(key) {
			None => prev.get(key).cloned(),
			Some(Json::Null) => None,
			Some(f) => Some(Json::from(deadline_file(known, Some(f))?)),
		})
	};
	let assignment = file_field("assignmentFileId")?;
	let about = file_field("aboutFileId")?;
	let prev_done = prev["done"].as_bool() == Some(true);
	let done = patch["done"].as_bool().unwrap_or_else(|| prev_done && stays_done(prev, patch, now));
	// Ticking stamps the time; unticking clears it; leaving it alone keeps it.
	let done_at = if !done {
		None
	} else if patch["done"].as_bool() == Some(true) && !prev_done {
		Some(Json::from(now))
	} else {
		prev.get("doneAt").cloned()
	};

	let mut base = Obj::new();
	base.insert("id", prev["id"].clone());
	base.insert("kind", patch.get("kind").map_or_else(|| Ok(prev["kind"].clone()), |k| deadline_kind(Some(k)).map(Json::from))?);
	base.insert("name", patch.get("name").map_or_else(|| Ok(prev["name"].clone()), |n| deadline_name(Some(n)).map(Json::from))?);
	base.insert("date", patch.get("date").map_or_else(|| Ok(prev["date"].clone()), |d| deadline_date(Some(d)).map(Json::from))?);
	if let Some(time) = time {
		base.insert("time", time);
	}
	base.insert("fileIds", Json::Arr(Vec::new()));
	if let Some(source) = source {
		base.insert("source", source);
	}
	if let Some(assignment) = assignment {
		base.insert("assignmentFileId", assignment);
	}
	if let Some(about) = about {
		base.insert("aboutFileId", about);
	}
	// The list is written through `with_problem_list`, never by a patch.
	base.insert_present("problems", prev.get("problems").filter(|p| !p.items().is_empty()));
	base.insert("done", done);
	if let Some(done_at) = done_at {
		base.insert("doneAt", done_at);
	}
	let file_ids = match patch.get("fileIds") {
		Some(ids) => deadline_files(known, Some(ids))?,
		None => {
			let mut ids = id_list(&prev["fileIds"]).unwrap_or_default();
			// A file named here may have left the space meanwhile, which is no reason to refuse.
			let removed = patch["removeFileIds"].strs();
			ids.retain(|id| !removed.contains(&id.as_str()));
			with_added(known, ids, patch.get("addFileIds"))?
		}
	};
	let left_out = match patch.get("leftOutIds") {
		Some(ids) => Some(deadline_files(known, Some(ids))?),
		None => {
			// A file added as covered is no longer left out, also when the patch leaves out others.
			let mut ids = id_list(&prev["leftOutIds"]).unwrap_or_default();
			let added = patch["addFileIds"].strs();
			ids.retain(|id| !added.contains(&id.as_str()));
			Some(with_added(known, ids, patch.get("addLeftOutIds"))?)
		}
	};
	let left_out_wins = (patch.get("leftOutIds").is_some() || patch.get("addLeftOutIds").is_some()) && patch.get("fileIds").is_none();
	Ok(with_files(Json::Obj(base), file_ids, left_out, left_out_wins))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn known() -> HashSet<String> {
		["f1", "f2", "f3"].iter().map(|s| (*s).to_owned()).collect()
	}

	fn code(r: Result<Json, SpaceDeadlineError>) -> (&'static str, String) {
		let e = r.unwrap_err();
		(e.code, e.message)
	}

	#[test]
	fn a_new_deadline_is_checked_in_order_and_built_in_a_fixed_shape() {
		let init = json!({ "kind": "quiz", "name": "  Quiz   1 ", "date": "2026-11-03", "time": "09:30", "fileIds": ["f1", "f1", "f2"], "leftOutIds": ["f2", "f3"], "source": " syllabus ", "assignmentFileId": "f3" });
		let d = new_deadline(&known(), &init, "ddl_x".into()).unwrap();
		assert_eq!(
			stringify(&d),
			r#"{"id":"ddl_x","kind":"quiz","name":"Quiz 1","date":"2026-11-03","time":"09:30","fileIds":["f1","f2"],"source":"syllabus","assignmentFileId":"f3","done":false,"leftOutIds":["f3"]}"#
		);
		let long = new_deadline(&known(), &json!({ "kind": "quiz", "name": format!("{}\u{1f4d0}", "a".repeat(119)), "date": "2026-11-03" }), "i".into()).unwrap();
		assert_eq!(long["name"].str_or_empty(), "a".repeat(119), "a long name was cut inside an emoji");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "x", "name": "", "date": "no", "time": "25:00" }), "i".into())), ("bad_time", "The time must be a 24-hour time written HH:MM (got \"25:00\")".to_owned()));
		assert_eq!(code(new_deadline(&known(), &json!({ "name": "n", "date": "2026-11-03" }), "i".into())).1, "The kind must be exam, homework, quiz, project or interview (got undefined)");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": " ", "date": "2026-11-03" }), "i".into())), ("bad_name", "A deadline needs a name".to_owned()));
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": "n", "date": "2026-02-30" }), "i".into())).0, "bad_date");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": "n", "date": "2026-11-03", "fileIds": ["zz", "yy"] }), "i".into())).1, "Not files of this space: zz, yy");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": "n", "date": "2026-11-03", "fileIds": "f1" }), "i".into())).1, "file ids must be a list of space file ids");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": "n", "date": "2026-11-03", "source": 3 }), "i".into())), ("bad_source", "The source must be text".to_owned()));
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "exam", "name": "n", "date": "2026-11-03", "assignmentFileId": "zz" }), "i".into())).1, "Not a file of this space: \"zz\"");
		assert_eq!(code(new_deadline(&known(), &json!({ "kind": "interview", "name": "n", "date": "2026-11-03", "aboutFileId": "zz" }), "i".into())).1, "Not a file of this space: \"zz\"");
	}

	#[test]
	fn a_late_add_is_saved_done_without_a_done_time() {
		assert!(saved_done("2026-11-14", "2026-11-22") && !saved_done("2026-11-15", "2026-11-22"));
		let d = new_deadline(&known(), &json!({ "kind": "homework", "name": "HW1", "date": "2026-10-05", "done": true }), "ddl_x".into()).unwrap();
		assert_eq!(stringify(&d), r#"{"id":"ddl_x","kind":"homework","name":"HW1","date":"2026-10-05","fileIds":[],"done":true}"#);
	}

	#[test]
	fn an_interview_points_at_the_file_on_what_it_is_like_until_that_is_cleared() {
		let d = new_deadline(&known(), &json!({ "kind": "interview", "name": "Larkspur onsite", "date": "2026-11-24", "time": "14:00", "fileIds": ["f2"], "aboutFileId": "f1" }), "ddl_x".into()).unwrap();
		assert_eq!(stringify(&d), r#"{"id":"ddl_x","kind":"interview","name":"Larkspur onsite","date":"2026-11-24","time":"14:00","fileIds":["f2"],"aboutFileId":"f1","done":false}"#);
		assert_eq!(changed_deadline(&known(), &d, &json!({ "name": "Onsite" }), "T").unwrap()["aboutFileId"], json!("f1"), "kept when not named");
		assert_eq!(changed_deadline(&known(), &d, &json!({ "aboutFileId": "f3" }), "T").unwrap()["aboutFileId"], json!("f3"));
		assert!(changed_deadline(&known(), &d, &json!({ "aboutFileId": null }), "T").unwrap().get("aboutFileId").is_none());
		assert_eq!(code(changed_deadline(&known(), &d, &json!({ "aboutFileId": "zz" }), "T")).0, "unknown_file");
	}

	#[test]
	fn a_change_keeps_what_it_does_not_name_and_stamps_a_ticked_deadline() {
		let prev = json!({ "id": "d", "kind": "exam", "name": "Mid", "date": "2026-11-02", "time": "10:00", "fileIds": ["f1"], "leftOutIds": ["f2"], "source": "s", "done": false });
		let ticked = changed_deadline(&known(), &prev, &json!({ "done": true }), "NOW").unwrap();
		assert_eq!(stringify(&ticked), r#"{"id":"d","kind":"exam","name":"Mid","date":"2026-11-02","time":"10:00","fileIds":["f1"],"source":"s","done":true,"doneAt":"NOW","leftOutIds":["f2"]}"#);
		let again = changed_deadline(&known(), &ticked, &json!({ "done": true }), "LATER").unwrap();
		assert_eq!(again["doneAt"], Json::from("NOW"));
		let unticked = changed_deadline(&known(), &ticked, &json!({ "done": false, "time": null, "source": null }), "T").unwrap();
		assert_eq!(stringify(&unticked), r#"{"id":"d","kind":"exam","name":"Mid","date":"2026-11-02","fileIds":["f1"],"done":false,"leftOutIds":["f2"]}"#);
	}

	#[test]
	fn a_late_add_that_moves_is_open_again_and_a_ticked_deadline_stays_done() {
		let now = "2026-11-22T12:00:00.000Z";
		let late = json!({ "id": "d", "kind": "exam", "name": "Mid", "date": "2026-10-13", "fileIds": [], "done": true });
		let after = |prev: &Json, patch: Json, now: &str| changed_deadline(&known(), prev, &patch, now).unwrap()["done"].clone();
		assert_eq!(after(&late, json!({ "date": "2026-12-22" }), now), json!(false), "its new date is still to come");
		assert_eq!(after(&late, json!({ "date": "2026-10-20" }), now), json!(true), "its new date is long past too");
		assert_eq!(after(&late, json!({ "date": "2026-10-13", "name": "Midterm" }), now), json!(true), "it did not move");
		assert_eq!(after(&late, json!({ "date": "2026-12-22", "done": true }), now), json!(true), "the change says it is done");
		assert_eq!(after(&late, json!({ "date": "2026-12-22" }), "T"), json!(true), "an unreadable time decides nothing");
		let mut ticked = late.clone();
		ticked.as_obj_mut().unwrap().insert("doneAt", "2026-10-12T09:00:00.000Z");
		let moved = changed_deadline(&known(), &ticked, &json!({ "date": "2026-12-22" }), now).unwrap();
		assert_eq!((moved["done"].clone(), moved["doneAt"].clone()), (json!(true), ticked["doneAt"].clone()));
	}

	#[test]
	fn naming_a_file_left_out_takes_it_off_the_covered_list() {
		let prev = json!({ "id": "d", "kind": "exam", "name": "Mid", "date": "2026-11-02", "fileIds": ["f1", "f2"], "done": false });
		let out = changed_deadline(&known(), &prev, &json!({ "leftOutIds": ["f2", "f3"] }), "T").unwrap();
		assert_eq!(stringify(&out["fileIds"]), r#"["f1"]"#);
		assert_eq!(stringify(&out["leftOutIds"]), r#"["f2","f3"]"#);
		let both = changed_deadline(&known(), &prev, &json!({ "leftOutIds": ["f2"], "fileIds": ["f2", "f3"] }), "T").unwrap();
		assert_eq!(stringify(&both["fileIds"]), r#"["f2","f3"]"#);
		assert!(both.get("leftOutIds").is_none());
	}

	#[test]
	fn a_file_ticked_or_unticked_changes_no_other_file() {
		let prev = json!({ "id": "d", "kind": "exam", "name": "Mid", "date": "2026-11-02", "fileIds": ["f1", "f3"], "leftOutIds": ["f2"], "done": false });
		let files = |patch: Json| changed_deadline(&known(), &prev, &patch, "T").map(|d| stringify(&d["fileIds"]));
		assert_eq!(files(json!({ "addFileIds": ["f2", "f3"] })).unwrap(), r#"["f1","f3","f2"]"#);
		assert_eq!(files(json!({ "removeFileIds": ["f1", "gone"] })).unwrap(), r#"["f3"]"#);
		assert_eq!(files(json!({ "addFileIds": ["f2"], "removeFileIds": ["f1"] })).unwrap(), r#"["f3","f2"]"#);
		assert_eq!(files(json!({ "addFileIds": ["zz"] })).unwrap_err().code, "unknown_file");
		let ticked = changed_deadline(&known(), &prev, &json!({ "addFileIds": ["f2"] }), "T").unwrap();
		assert!(ticked.get("leftOutIds").is_none(), "a ticked file is no longer left out");
		let both = changed_deadline(&known(), &prev, &json!({ "addFileIds": ["f2"], "addLeftOutIds": ["f1"] }), "T").unwrap();
		assert_eq!((&both["fileIds"], &both["leftOutIds"]), (&json!(["f3", "f2"]), &json!(["f1"])), "also when the same change leaves out another");
	}

	#[test]
	fn a_file_left_out_changes_no_other_file() {
		let prev = json!({ "id": "d", "kind": "exam", "name": "Mid", "date": "2026-11-02", "fileIds": ["f1", "f3"], "done": false });
		let leave_out = |prev: &Json, id: &str| changed_deadline(&known(), prev, &json!({ "addLeftOutIds": [id] }), "T");
		let first = leave_out(&prev, "f2").unwrap();
		assert_eq!((stringify(&first["fileIds"]), stringify(&first["leftOutIds"])), (r#"["f1","f3"]"#.to_owned(), r#"["f2"]"#.to_owned()));
		let second = leave_out(&first, "f1").unwrap();
		assert_eq!((stringify(&second["fileIds"]), stringify(&second["leftOutIds"])), (r#"["f3"]"#.to_owned(), r#"["f2","f1"]"#.to_owned()), "a covered file leaves the covered list");
		assert_eq!(stringify(&leave_out(&second, "f2").unwrap()["leftOutIds"]), r#"["f2","f1"]"#, "a file is left out once");
		assert_eq!(code(leave_out(&prev, "zz")).0, "unknown_file");
	}

	#[test]
	fn problems_are_cleaned_and_refused_when_wrong() {
		let list = json!([{ "number": " 1 ", "text": " Show it. ", "page": 3, "done": true }, { "number": "2", "title": "  Two  parts ", "text": "x", "page": 1.5 }]);
		assert_eq!(
			stringify(&Json::Arr(checked_problems(Some(&list)).unwrap())),
			r#"[{"number":"1","title":"1","text":"Show it.","page":3,"done":true},{"number":"2","title":"Two parts","text":"x","done":false}]"#
		);
		let bad = |p: Json| checked_problems(Some(&p)).unwrap_err().message;
		assert_eq!(bad(json!("x")), "The problems must be a list of at most 60");
		assert_eq!(bad(json!([1])), "Problem 1 is not an object");
		assert_eq!(bad(json!([{ "number": "1" }])), "Problem 1 needs a number and its text");
		assert_eq!(bad(json!([{ "number": "1", "text": "a" }, { "number": "1", "text": "b" }])), "Two problems are numbered 1");
	}

	#[test]
	fn a_problem_with_a_piece_keeps_the_checked_piece_and_no_page() {
		let piece = json!({ "fileId": "f1", "parts": [{ "page": 2, "crop": [0.12554, 0.2, 0.9, 0.5], "aspect": 0.77, "extra": 1 }], "stray": true });
		let out = checked_problems(Some(&json!([{ "number": "1", "text": "Show it.", "page": 3, "piece": piece }]))).unwrap();
		assert_eq!(stringify(&Json::Arr(out)), r#"[{"number":"1","title":"1","text":"Show it.","piece":{"fileId":"f1","parts":[{"page":2,"crop":[0.1255,0.2,0.9,0.5],"aspect":0.77}]},"done":false}]"#);
		let bad = json!({ "number": "2", "text": "x", "piece": { "fileId": "f1", "parts": [] } });
		assert_eq!(checked_problems(Some(&json!([bad]))).unwrap_err().message, "Problem 1 has a piece that does not hold: a piece has 1 to 4 parts");
	}

	#[test]
	fn a_patch_never_writes_problems_and_keeps_the_deadlines_own() {
		let prev = json!({ "id": "d", "kind": "homework", "name": "HW", "date": "2026-11-02", "fileIds": [], "problems": [{ "number": "1", "title": "1", "text": "x", "done": true }], "done": false });
		let out = changed_deadline(&known(), &prev, &json!({ "problems": [], "name": "HW 1" }), "T").unwrap();
		assert_eq!(out["problems"], prev["problems"]);
	}
}
