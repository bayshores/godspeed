//! What a `space.json` reads as (checked field by
//! field, anything odd left out) and the space list's summary lines.

use std::collections::HashSet;

use gs_json::{Json, Obj};

use super::file_state::FileKind;
use super::new_files::is_recent_change;
use super::page_piece::check_piece;
use super::problem_list::move_lists_to_files;
use super::space_path::read_path;
use super::space_deadlines::{id_list, squash, with_files};
use super::space_work::is_waiting_file;
use crate::contracts::space::{CURRENT_SPACE_VERSION, Replies, clean_signature, clean_space_tint, compare_deadlines, due_at, is_deadline_kind, is_space_color, is_space_icon};
use crate::study::homework::has_problems;
use gs_base::text::cmp16;
use gs_base::time;
use crate::records::teaching_areas::sanitize_rules;

fn is_str(v: &Json) -> bool {
	v.as_str().is_some()
}

fn is_space_file(v: &Json) -> bool {
	is_str(&v["id"])
		&& matches!(v["origin"].as_str(), Some("copied" | "linked"))
		&& is_str(&v["name"])
		&& is_str(&v["path"])
		&& FileKind::of(v).is_some()
		&& is_str(&v["contentFp"])
		&& is_str(&v["status"])
		&& is_str(&v["addedAt"])
}

fn is_space_deadline(v: &Json) -> bool {
	is_str(&v["id"])
		&& is_deadline_kind(&v["kind"])
		&& is_str(&v["name"])
		&& is_str(&v["date"])
		&& v.get("time").is_none_or(is_str)
		&& id_list(&v["fileIds"]).is_some()
		&& v["done"].as_bool().is_some()
}

fn is_file_problem(v: &Json) -> bool {
	is_str(&v["number"]) && is_str(&v["title"]) && is_str(&v["text"]) && v.get("page").is_none_or(|p| matches!(p, Json::Num(_))) && v["done"].as_bool().is_some()
}

fn clean_problem(p: &Json) -> Json {
	let mut out = Obj::new();
	for key in ["number", "title", "text"] {
		out.insert(key, p[key].clone());
	}
	out.insert_present("page", p.get("page"));
	// A piece that no longer holds is left off: the problem still reads from its text.
	if let Some(piece) = p.get("piece").and_then(|piece| check_piece(piece).ok()) {
		out.insert("piece", piece);
	}
	out.insert("done", p["done"].clone());
	Json::Obj(out)
}

/// A saved problem list, each problem checked and cleaned; None when no problem holds.
fn read_problems(v: &Json) -> Option<Json> {
	let problems = v.as_arr().filter(|p| p.iter().any(is_file_problem))?;
	Some(Json::Arr(problems.iter().filter(|p| is_file_problem(p)).map(clean_problem).collect()))
}

/// A file as saved, its problem list cleaned like a deadline's.
fn read_file(f: &Json) -> Json {
	let mut out = f.clone();
	if let Some(obj) = out.as_obj_mut() {
		obj.set_or_remove("problems", read_problems(&f["problems"]));
	}
	out
}

/// A v3 deadline as saved.
fn read_deadline(d: &Json) -> Json {
	let mut out = Obj::new();
	for key in ["id", "kind", "name", "date"] {
		out.insert(key, d[key].clone());
	}
	out.insert_present("time", d.get("time"));
	out.insert("fileIds", d["fileIds"].clone());
	if id_list(&d["leftOutIds"]).is_some_and(|l| !l.is_empty()) {
		out.insert("leftOutIds", d["leftOutIds"].clone());
	}
	if d["source"].as_str().is_some_and(|s| !s.is_empty()) {
		out.insert("source", d["source"].clone());
	}
	for key in ["assignmentFileId", "aboutFileId"] {
		if is_str(&d[key]) {
			out.insert(key, d[key].clone());
		}
	}
	if let Some(problems) = read_problems(&d["problems"]) {
		out.insert("problems", problems);
	}
	out.insert("done", d["done"].clone());
	if d["done"].as_bool() == Some(true) && is_str(&d["doneAt"]) {
		out.insert("doneAt", d["doneAt"].clone());
	}
	Json::Obj(out)
}

/// The record's deadlines: v3 `deadlines`, or an older record's `exams` upgraded (kind "exam",
/// not done, same id). None when it has neither.
fn read_deadlines(parsed: &Json) -> Option<Vec<Json>> {
	if let Some(list) = parsed["deadlines"].as_arr() {
		return Some(list.iter().filter(|d| is_space_deadline(d)).map(read_deadline).collect());
	}
	let exams = parsed["exams"].as_arr()?;
	let is_exam = |e: &&Json| is_str(&e["id"]) && is_str(&e["name"]) && is_str(&e["date"]) && id_list(&e["fileIds"]).is_some();
	Some(
		exams
			.iter()
			.filter(is_exam)
			.map(|e| {
				let mut out = Obj::new();
				out.insert("id", e["id"].clone());
				out.insert("kind", "exam");
				out.insert("name", e["name"].clone());
				out.insert("date", e["date"].clone());
				out.insert("fileIds", e["fileIds"].clone());
				out.insert("done", false);
				Json::Obj(out)
			})
			.collect(),
	)
}

/// Removed files still in the Recent changes window (older ones drop out here; the next write
/// persists that).
fn recent_removed(list: &Json, now: i64) -> Vec<Json> {
	let valid = |r: &&Json| is_str(&r["id"]) && is_str(&r["name"]) && is_str(&r["at"]);
	let recent = |r: &&Json| is_recent_change(r["at"].str_or_empty(), now);
	let rebuilt = |r: &Json| {
		let mut out = Obj::new();
		for key in ["id", "name", "at"] {
			out.insert(key, r[key].clone());
		}
		Json::Obj(out)
	};
	list.items().iter().filter(valid).filter(recent).map(rebuilt).collect()
}

/// Filters `removedFiles` against the current time window on a cached record without re-parsing
/// `space.json`, reusing `recent_removed`.
pub fn prune_removed_files(record: &Json, now: i64) -> Json {
	let Some(removed) = record.get("removedFiles") else {
		return record.clone();
	};
	if removed.items().iter().all(|r| is_recent_change(r["at"].str_or_empty(), now)) {
		return record.clone();
	}
	let kept = recent_removed(removed, now);
	let mut out = record.clone();
	if let Some(obj) = out.as_obj_mut() {
		if kept.is_empty() {
			obj.remove("removedFiles");
		} else {
			obj.insert("removedFiles", Json::Arr(kept));
		}
	}
	out
}

/// A record's deadline (or waiting deadline) without its assignment or about file once that file
/// is gone.
fn known_files(mut d: Json, file_ids: &HashSet<&str>) -> Json {
	for key in ["assignmentFileId", "aboutFileId"] {
		if d[key].as_str().is_some_and(|f| !file_ids.contains(f))
			&& let Some(obj) = d.as_obj_mut()
		{
			obj.remove(key);
		}
	}
	d
}

/// An upgraded prep with no date: the interview it becomes once the learner gives its date
/// (`{id, name, aboutFileId?, fileIds}`), or None when it is not one.
fn read_waiting_deadline(v: &Json, file_ids: &HashSet<&str>) -> Option<Json> {
	let (id, name, files) = (v["id"].as_str()?, v["name"].as_str()?, id_list(&v["fileIds"])?);
	let mut out = Obj::new();
	out.insert("id", id);
	out.insert("name", name);
	if is_str(&v["aboutFileId"]) {
		out.insert("aboutFileId", v["aboutFileId"].clone());
	}
	out.insert("fileIds", files.into_iter().filter(|f| file_ids.contains(f.as_str())).collect::<Vec<_>>());
	Some(known_files(Json::Obj(out), file_ids))
}

/// A saved round of the teacher's work, field by field, or None when it is not one.
fn read_work(v: &Json) -> Option<Json> {
	if v.as_obj().is_none() || !is_str(&v["startedAt"]) || id_list(&v["fileIds"]).is_none() || id_list(&v["deadlineIds"]).is_none() {
		return None;
	}
	let mut out = Obj::new();
	out.insert("startedAt", v["startedAt"].clone());
	if is_str(&v["endedAt"]) {
		out.insert("endedAt", v["endedAt"].clone());
	}
	out.insert("fileIds", v["fileIds"].clone());
	out.insert("deadlineIds", v["deadlineIds"].clone());
	Some(Json::Obj(out))
}

/// The space record a parsed `space.json` stands for, or None when it lacks an id, name or time.
/// `now` decides which removed files are still recent; a record without a color takes
/// `fresh_color()` (the store then saves it at once).
pub fn read_space_record(parsed: &Json, now: i64, fresh_color: impl FnOnce() -> i64) -> Option<Json> {
	let (id, name) = (parsed["id"].as_str()?, parsed["name"].as_str()?);
	let (created_at, updated_at) = (parsed["createdAt"].as_str()?, parsed["updatedAt"].as_str()?);
	let mut files: Vec<Json> = parsed["files"].items().iter().filter(|f| is_space_file(f)).map(read_file).collect();
	let removed = recent_removed(&parsed["removedFiles"], now);
	// A removed file drops out of every deadline that covered it; the next write persists that.
	let known: HashSet<&str> = files.iter().filter_map(|f| f["id"].as_str()).collect();
	let keep_known = |ids: Vec<String>| ids.into_iter().filter(|f| known.contains(f.as_str())).collect::<Vec<_>>();
	let mut deadlines = read_deadlines(parsed).map(|list| {
		let mut cleaned: Vec<Json> = list
			.into_iter()
			.map(|d| {
				let file_ids = keep_known(id_list(&d["fileIds"]).unwrap_or_default());
				let left_out = id_list(&d["leftOutIds"]).map(keep_known);
				with_files(known_files(d, &known), file_ids, left_out, false)
			})
			.collect();
		cleaned.sort_by(compare_deadlines);
		cleaned
	});
	let waiting = read_waiting_deadline(&parsed["waitingDeadline"], &known);
	// v13 moved each homework's problem list onto its assignment file.
	if parsed["version"].as_f64().is_none_or(|v| v < 13.0)
		&& let Some(deadlines) = deadlines.as_mut()
	{
		move_lists_to_files(&mut files, deadlines);
	}
	let rules = sanitize_rules(&parsed["rules"]);

	let mut out = Obj::new();
	out.insert("id", id);
	out.insert("name", name);
	out.insert("description", parsed["description"].str_or_empty());
	out.insert("createdAt", created_at);
	out.insert("updatedAt", updated_at);
	// A space closed before the rename was saved as `archived`.
	out.insert("closed", parsed["closed"].as_bool() == Some(true) || parsed["archived"].as_bool() == Some(true));
	if parsed["unnamed"].as_bool() == Some(true) {
		out.insert("unnamed", true);
	}
	if is_str(&parsed["fits"]) {
		out.insert("fits", parsed["fits"].clone());
	}
	if is_str(&parsed["linkedFolder"]) {
		out.insert("linkedFolder", parsed["linkedFolder"].clone());
	}
	if parsed["fileRemindersMuted"].as_bool() == Some(true) {
		out.insert("fileRemindersMuted", true);
	}
	if is_str(&parsed["fileCheckSnoozedUntil"]) {
		out.insert("fileCheckSnoozedUntil", parsed["fileCheckSnoozedUntil"].clone());
	}
	out.insert("files", Json::Arr(files));
	if !removed.is_empty() {
		out.insert("removedFiles", Json::Arr(removed));
	}
	let moved: Vec<Json> = parsed["movedSheets"].items().iter().filter(|key| key.as_str().is_some()).cloned().collect();
	if !moved.is_empty() {
		out.insert("movedSheets", Json::Arr(moved));
	}
	if let Some(deadlines) = deadlines {
		out.insert("deadlines", Json::Arr(deadlines));
	}
	if let Some(waiting) = waiting {
		out.insert("waitingDeadline", waiting);
	}
	if let Some(signature) = clean_signature(&parsed["signature"]) {
		out.insert("signature", signature);
	}
	if is_space_icon(&parsed["icon"]) {
		out.insert("icon", parsed["icon"].clone());
	}
	out.insert("color", if is_space_color(&parsed["color"]) { parsed["color"].clone() } else { Json::from(fresh_color()) });
	if let Some(tint) = clean_space_tint(&parsed["tint"]) {
		out.insert("tint", tint);
	}
	let note = &parsed["note"];
	if is_str(&note["text"]) && is_str(&note["at"]) {
		let mut n = Obj::new();
		n.insert("text", note["text"].clone());
		n.insert("at", note["at"].clone());
		out.insert("note", Json::Obj(n));
	}
	if !rules.is_empty() {
		out.insert("rules", rules);
	}
	if Replies::of(parsed) == Replies::Longer {
		out.insert("replies", Replies::Longer.as_str());
	}
	if let Some(work) = read_work(&parsed["lastWork"]) {
		out.insert("lastWork", work);
	}
	if let Some(path) = read_path(&parsed["path"]) {
		out.insert("path", path);
	}
	// An old prep stays as saved until the one-time upgrade (`prep_upgrade`) drops it, so no
	// write before then loses it.
	if parsed["prep"].as_obj().is_some() {
		out.insert("prep", parsed["prep"].clone());
	}
	if matches!(parsed["version"], Json::Num(_)) {
		out.insert("version", parsed["version"].clone());
	}
	Some(Json::Obj(out))
}

/// Whether a record was written by a newer build than this one (it reads as absent then, so a
/// later write never rewrites what this build doesn't understand).
pub fn newer_version(parsed: &Json) -> Option<f64> {
	parsed["version"].as_f64().filter(|v| *v > CURRENT_SPACE_VERSION as f64)
}

/// The newest `addedAt` among the files `pick` says yes to.
pub(super) fn newest(files: &[Json], pick: impl Fn(&Json) -> bool) -> Option<&str> {
	files.iter().fold(None, |at: Option<&str>, f| {
		let added = f["addedAt"].str_or_empty();
		if pick(f) && at.is_none_or(|a| a.is_empty() || cmp16(added, a).is_gt()) { Some(added) } else { at }
	})
}

/// A space name as stored: one line of at most 120 characters, never empty.
pub(crate) fn clean_name(name: &str) -> String {
	let clean = squash(name, 120);
	if clean.is_empty() { "Untitled space".to_owned() } else { clean }
}

/// Whether the space's teacher note is stale: an exam, quiz or interview (a deadline with no
/// problems) ended after the note was written and at or before `now_ms`. Ended = `doneAt` when
/// ticked done earlier than its due time, else its due time.
fn note_passed(record: &Json, now_ms: i64) -> bool {
	let Some(note_at) = time::parse_date(record["note"]["at"].str_or_empty()) else {
		return false;
	};
	record["deadlines"].items().iter().any(|d| {
		if has_problems(d["kind"].str_or_empty()) {
			return false;
		}
		let Some(due) = due_at(d) else { return false };
		let done_at = d["done"].truthy().then(|| time::parse_date(d["doneAt"].str_or_empty())).flatten();
		let ended = done_at.map_or(due, |done| done.min(due));
		ended > note_at && ended <= now_ms
	})
}

/// Whether nobody has named the space yet (`new_space_record`).
pub fn is_unnamed(record: &Json) -> bool {
	record["unnamed"].as_bool() == Some(true)
}

/// Whether the record holds nothing but what naming the space gave it (its name, description, icon
/// and color, and the path the teacher sketched as it was named): no file, deadline, folder, rule
/// or other pick, and not closed (a closed space is one the learner means to reopen). Its chats are
/// not in the record; the caller counts them.
pub fn is_bare(record: &Json) -> bool {
	let unset = ["linkedFolder", "waitingDeadline", "signature", "note", "rules", "replies"];
	!record["closed"].truthy() && record["files"].items().is_empty() && record["deadlines"].items().is_empty() && unset.iter().all(|key| record.get(key).is_none())
}

/// Whether a chat of the new space `record` may be offered a move into `other`: an open space
/// with a name, and another one.
pub fn fits_into(other: &Json, record: &Json) -> bool {
	other["id"] != record["id"] && !other["closed"].truthy() && !is_unnamed(other)
}

/// Whether the record is as a new, unnamed space was made: bare, and nobody named it or gave it a path.
pub fn is_untouched(record: &Json) -> bool {
	is_unnamed(record) && is_bare(record) && record["description"].str_or_empty().is_empty() && record.get("icon").is_none() && record.get("path").is_none()
}

/// A space's line in the space list.
pub fn summarize(record: &Json, now_ms: i64) -> Json {
	let files = record["files"].items();
	let last_found = newest(files, |f| f["foundByScan"].as_bool() == Some(true)).filter(|s| !s.is_empty());
	let mut out = Obj::new();
	for key in ["id", "name", "description", "createdAt", "updatedAt", "closed"] {
		out.insert(key, record[key].clone());
	}
	if is_unnamed(record) {
		out.insert("unnamed", true);
	}
	if record["linkedFolder"].truthy() {
		out.insert("linkedFolder", record["linkedFolder"].clone());
	}
	out.insert("fileCount", files.len());
	if let Some(at) = last_found {
		out.insert("lastFoundAt", at);
	}
	for key in ["signature", "icon"] {
		if record[key].truthy() {
			out.insert(key, record[key].clone());
		}
	}
	out.insert("color", record["color"].clone());
	out.insert_present("tint", record.get("tint"));
	if record["note"].truthy() && !note_passed(record, now_ms) {
		out.insert("note", record["note"].clone());
	}
	let files_left = files.iter().filter(|f| is_waiting_file(f)).count();
	out.insert("filesLeft", files_left);
	// The open round's files finished so far, for "6 of 17 files".
	let files_read = record.get("lastWork").filter(|work| !work["endedAt"].truthy()).and_then(|work| work["fileIds"].as_arr()).map_or(0, Vec::len);
	if files_left > 0 && files_read > 0 {
		out.insert("filesRead", files_read);
	}
	Json::Obj(out)
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::super::file_state::FileStatus;
	use super::*;

	fn file(id: &str, origin: &str, added: &str) -> Json {
		json!({ "id": id, "origin": origin, "name": format!("{id}.pdf"), "path": id, "kind": "study", "contentFp": "x", "status": "ready", "addedAt": added })
	}

	#[test]
	fn a_record_keeps_longer_replies_and_drops_anything_else() {
		let read = |replies: Json| read_space_record(&json!({ "id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "version": 13, "files": [], "replies": replies }), 0, || 1).unwrap();
		assert_eq!(read(json!("longer"))["replies"].as_str(), Some("longer"));
		for other in [json!("short"), json!("huge"), json!(null)] {
			assert!(read(other.clone()).get("replies").is_none(), "{other:?}");
		}
	}

	#[test]
	fn an_unnamed_space_is_still_unnamed_when_read_back() {
		let read = |unnamed: Json| read_space_record(&json!({ "id": "spc_a", "name": "New space", "createdAt": "c", "updatedAt": "u", "version": 13, "files": [], "unnamed": unnamed }), 0, || 1).unwrap();
		let unnamed = read(json!(true));
		let named = read(json!(false));
		assert!(is_untouched(&unnamed));
		assert_eq!(summarize(&unnamed, 0)["unnamed"], json!(true));
		assert!(named.get("unnamed").is_none());
		assert!(summarize(&named, 0).get("unnamed").is_none());
	}

	#[test]
	fn the_space_a_new_one_fits_is_read_back_and_must_be_another_open_named_space() {
		let read = |fits: Json| read_space_record(&json!({ "id": "spc_a", "name": "Induction", "createdAt": "c", "updatedAt": "u", "version": 13, "files": [], "fits": fits }), 0, || 1).unwrap();
		let fitting = read(json!("spc_b"));
		assert_eq!(fitting["fits"], json!("spc_b"));
		assert!(is_bare(&fitting), "a space that fits another holds nothing of its own yet");
		assert!(read(json!(null)).get("fits").is_none());
		assert!(fits_into(&json!({ "id": "spc_b", "name": "CSE 21" }), &fitting));
		assert!(!fits_into(&json!({ "id": "spc_b", "name": "CSE 21", "closed": true }), &fitting), "a closed space is no place to move to");
		assert!(!fits_into(&json!({ "id": "spc_b", "name": "New space", "unnamed": true }), &fitting), "nor is one nobody named");
		assert!(!fits_into(&fitting, &fitting), "nor is the space itself");
	}

	#[test]
	fn a_problem_keeps_its_piece_when_it_holds_and_reads_without_it_when_it_does_not() {
		let piece = json!({ "fileId": "f1", "parts": [{ "page": 2, "crop": [0.1, 0.2, 0.9, 0.5], "aspect": 0.77 }] });
		let deadline = |problems: Json| json!({ "id": "d1", "kind": "homework", "name": "H", "date": "2026-11-20", "fileIds": [], "done": false, "problems": problems });
		let read = |problems: Json| read_deadline(&deadline(problems))["problems"].clone();
		let posed = |piece: &Json| json!([{ "number": "1", "title": "t", "text": "x", "piece": piece, "done": false }]);
		assert_eq!(read(posed(&piece))[0]["piece"], piece);
		assert!(read(posed(&json!({ "fileId": "f1", "parts": [] })))[0].get("piece").is_none());
		assert!(read(json!([{ "number": "1", "title": "t", "text": "x", "done": false }]))[0].get("piece").is_none());
	}

	#[test]
	fn a_v12_record_moves_each_homework_list_onto_its_assignment_file() {
		let problem = |number: &str, done: bool| json!({ "number": number, "title": number, "text": "x", "done": done });
		let homework = |id: &str, file: Option<&str>, problems: Json| {
			let mut d = json!({ "id": id, "kind": "homework", "name": id, "date": "2026-11-20", "fileIds": [], "problems": problems, "done": false });
			if let Some(file) = file {
				d.try_set("assignmentFileId", file).unwrap();
			}
			d
		};
		let parsed = |version: i64| {
			json!({
				"id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "version": version,
				"files": [file("f1", "copied", "t"), file("f2", "copied", "t")],
				"deadlines": [
					homework("d1", Some("f1"), json!([problem("1", false), problem("2", false)])),
					homework("d2", Some("f1"), json!([problem("1", true)])),
					homework("d3", Some("f2"), json!([problem("3", false)])),
					homework("d4", None, json!([problem("4", false)])),
					homework("d5", Some("gone"), json!([problem("5", true)])),
				],
			})
		};
		let record = read_space_record(&parsed(12), 0, || 1).unwrap();
		let deadline = |id: &str| record["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(id)).unwrap().clone();
		assert_eq!(record["files"][0]["problems"], json!([problem("1", true)]), "two deadlines on one file: the list with more done marks");
		assert_eq!(record["files"][1]["problems"], json!([problem("3", false)]));
		for id in ["d1", "d2", "d3"] {
			assert!(deadline(id).get("problems").is_none(), "{id} reads its file's list now");
		}
		assert_eq!(deadline("d4")["problems"], json!([problem("4", false)]), "no assignment file: the deadline keeps its list");
		assert_eq!(deadline("d5")["problems"], json!([problem("5", true)]), "a file not in the space: the deadline keeps its list");
		assert!(deadline("d5").get("assignmentFileId").is_none());

		let current = read_space_record(&parsed(13), 0, || 1).unwrap();
		assert!(current["files"][0].get("problems").is_none(), "a v13 record is read as saved");
	}

	#[test]
	fn a_files_problem_list_is_cleaned_like_a_deadlines() {
		let mut f = file("f1", "copied", "t");
		f.try_set("problems", json!([{ "number": "1", "title": "t", "text": "x", "done": true, "extra": 1 }, { "number": 2 }])).unwrap();
		let mut empty = file("f2", "copied", "t");
		empty.try_set("problems", json!([{ "number": 2 }])).unwrap();
		let record = read_space_record(&json!({ "id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "version": 13, "files": [f, empty] }), 0, || 1).unwrap();
		assert_eq!(stringify(&record["files"][0]["problems"]), r#"[{"number":"1","title":"t","text":"x","done":true}]"#);
		assert!(record["files"][1].get("problems").is_none());
	}

	#[test]
	fn a_record_reads_with_its_fields_in_a_fixed_order() {
		let parsed = json!({
			"version": 6, "updatedAt": "u", "createdAt": "c", "name": "CSE 21", "id": "cls_a", "icon": "cpu", "rules": [" be brief ", "be brief"],
			"files": [file("f1", "linked", "2026-10-01T00:00:00.000Z"), { "id": "bad" }],
			"deadlines": [
				{ "id": "d2", "kind": "exam", "name": "B", "date": "2026-11-02", "fileIds": ["f1", "gone"], "leftOutIds": ["gone"], "assignmentFileId": "gone", "done": false },
				{ "id": "d1", "kind": "quiz", "name": "A", "date": "2026-11-01", "time": "10:00", "fileIds": [], "done": true, "doneAt": "t" },
				{ "id": "d3", "kind": "nope", "name": "C", "date": "2026-11-01", "fileIds": [], "done": false },
			],
		});
		let record = read_space_record(&parsed, 0, || 3).unwrap();
		let keys: Vec<&String> = record.as_obj().unwrap().keys().collect();
		assert_eq!(keys, ["id", "name", "description", "createdAt", "updatedAt", "closed", "files", "deadlines", "icon", "color", "rules", "version"]);
		assert_eq!(record["color"], Json::from(3));
		assert_eq!(
			stringify(&record["deadlines"]),
			r#"[{"id":"d1","kind":"quiz","name":"A","date":"2026-11-01","time":"10:00","fileIds":[],"done":true,"doneAt":"t"},{"id":"d2","kind":"exam","name":"B","date":"2026-11-02","fileIds":["f1"],"done":false}]"#
		);
		assert_eq!(stringify(&record["rules"]), r#"["be brief"]"#);
		assert_eq!(record["files"].as_arr().unwrap().len(), 1);
	}

	#[test]
	fn a_gone_about_file_drops_out_and_a_waiting_deadline_and_an_old_prep_are_kept() {
		let parsed = json!({
			"id": "spc_a", "name": "Larkspur onsite", "createdAt": "c", "updatedAt": "u", "files": [file("f1", "copied", "t")],
			"deadlines": [{ "id": "d1", "kind": "interview", "name": "Onsite", "date": "2026-11-24", "fileIds": [], "aboutFileId": "gone", "done": false }],
			"waitingDeadline": { "id": "ddl_w", "name": "Phone screen", "aboutFileId": "f1", "fileIds": ["f1", "gone"], "extra": 1 },
			"prep": { "goal": "Larkspur onsite", "topics": [{ "id": "pt_1" }] },
		});
		let record = read_space_record(&parsed, 0, || 1).unwrap();
		assert!(record["deadlines"][0].get("aboutFileId").is_none());
		assert_eq!(stringify(&record["waitingDeadline"]), r#"{"id":"ddl_w","name":"Phone screen","aboutFileId":"f1","fileIds":["f1"]}"#);
		assert_eq!(record["prep"], parsed["prep"], "kept as saved until the upgrade");
		assert!(summarize(&record, 0).get("prep").is_none());
		assert!(read_space_record(&json!({ "id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "waitingDeadline": { "id": "x" }, "prep": "no" }), 0, || 1).unwrap().get("waitingDeadline").is_none());
	}

	#[test]
	fn a_space_saved_as_archived_reads_as_closed() {
		let read = |key: &str, value: bool| read_space_record(&json!({ "id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u", key: value }), 0, || 1).unwrap();
		let old = read("archived", true);
		assert_eq!(old["closed"], Json::from(true));
		assert!(old.get("archived").is_none(), "only `closed` is written back");
		assert_eq!(read("closed", true)["closed"], Json::from(true));
		assert_eq!(read("archived", false)["closed"], Json::from(false));
	}

	#[test]
	fn names_are_one_short_line() {
		assert_eq!(clean_name("  CSE \n 21  "), "CSE 21");
		assert_eq!(clean_name(" \t "), "Untitled space");
		assert_eq!(clean_name(&"x".repeat(130)).len(), 120);
	}

	#[test]
	fn old_exams_become_exam_deadlines() {
		let parsed = json!({ "id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u", "exams": [{ "id": "e1", "name": "Final", "date": "2026-12-01", "fileIds": [] }, { "id": 1 }] });
		let record = read_space_record(&parsed, 0, || 3).unwrap();
		assert_eq!(stringify(&record["deadlines"]), r#"[{"id":"e1","kind":"exam","name":"Final","date":"2026-12-01","fileIds":[],"done":false}]"#);
	}

	#[test]
	fn a_record_without_its_basics_does_not_read() {
		assert!(read_space_record(&json!({ "id": "cls_a", "name": "n", "createdAt": "c" }), 0, || 1).is_none());
		assert!(read_space_record(&json!([]), 0, || 1).is_none());
		assert_eq!(newer_version(&json!({ "version": 14 })), Some(14.0));
		assert_eq!(newer_version(&json!({ "version": 13 })), None);
	}

	#[test]
	fn removed_files_expire_after_two_weeks() {
		let now = gs_base::time::parse_date("2026-11-10T00:00:00Z").unwrap();
		let parsed = json!({
			"id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u",
			"removedFiles": [{ "id": "a", "name": "a", "at": "2026-11-01T00:00:00.000Z", "extra": 1 }, { "id": "b", "name": "b", "at": "2026-10-01T00:00:00.000Z" }, { "id": "c" }],
		});
		let record = read_space_record(&parsed, now, || 3).unwrap();
		assert_eq!(stringify(&record["removedFiles"]), r#"[{"id":"a","name":"a","at":"2026-11-01T00:00:00.000Z"}]"#);
	}

	#[test]
	fn the_moved_sheets_keep_only_their_keys() {
		let parsed = json!({ "id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u", "movedSheets": ["cls_a/ddl_b", 3] });
		assert_eq!(stringify(&read_space_record(&parsed, 0, || 3).unwrap()["movedSheets"]), r#"["cls_a/ddl_b"]"#);
		assert!(read_space_record(&json!({ "id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u" }), 0, || 3).unwrap().get("movedSheets").is_none());
	}

	#[test]
	fn the_summary_names_the_newest_found_file() {
		let mut found = file("f2", "linked", "2026-10-05T00:00:00.000Z");
		found.as_obj_mut().unwrap().insert("foundByScan", true);
		let record = json!({
			"id": "cls_a", "name": "n", "description": "", "createdAt": "c", "updatedAt": "u", "closed": false, "linkedFolder": "/x",
			"files": [file("f1", "copied", "2026-10-09T00:00:00.000Z"), found, file("f3", "linked", "2026-10-02T00:00:00.000Z")],
			"icon": "cpu", "color": 2,
		});
		assert_eq!(
			stringify(&summarize(&record, 0)),
			r#"{"id":"cls_a","name":"n","description":"","createdAt":"c","updatedAt":"u","closed":false,"linkedFolder":"/x","fileCount":3,"lastFoundAt":"2026-10-05T00:00:00.000Z","icon":"cpu","color":2,"filesLeft":0}"#
		);
	}

	#[test]
	fn a_good_free_color_is_carried_and_a_bad_one_dropped() {
		let read = |tint: Json| read_space_record(&json!({ "id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "color": 4, "tint": tint }), 0, || 1).unwrap();
		let record = read(json!({ "hue": 20.04, "chroma": 0.2, "lightness": 0.6 }));
		assert_eq!(stringify(&record["tint"]), r#"{"hue":20,"chroma":0.2,"lightness":0.6}"#);
		assert_eq!(stringify(&summarize(&record, 0)["tint"]), r#"{"hue":20,"chroma":0.2,"lightness":0.6}"#);
		let old = read(json!({ "hue": 20, "chroma": 0.9, "lightness": 0.6 }));
		assert!(old.get("tint").is_none() && summarize(&old, 0).get("tint").is_none());
		assert_eq!(old["color"], json!(4));
	}

	#[test]
	fn a_saved_path_is_kept() {
		let parsed = json!({ "id": "spc_a", "name": "n", "createdAt": "c", "updatedAt": "u", "path": { "goal": "backend developer", "topics": [{ "id": "pth_1", "name": "Git", "covers": "Commits." }] } });
		assert_eq!(read_space_record(&parsed, 0, || 1).unwrap()["path"], parsed["path"]);
	}

	#[test]
	fn a_saved_color_and_round_of_work_are_kept() {
		let parsed = json!({
			"id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u", "color": 6,
			"lastWork": { "deadlineIds": [], "fileIds": ["f1"], "startedAt": "s", "extra": 1 },
		});
		let record = read_space_record(&parsed, 0, || panic!("a colored record keeps its color")).unwrap();
		assert_eq!(record["color"], Json::from(6));
		assert!(record.get("path").is_none(), "an older record reads as having no path");
		assert_eq!(stringify(&record["lastWork"]), r#"{"startedAt":"s","fileIds":["f1"],"deadlineIds":[]}"#);
		let broken = json!({ "id": "cls_a", "name": "n", "createdAt": "c", "updatedAt": "u", "color": 9, "lastWork": { "startedAt": "s", "fileIds": [1], "deadlineIds": [] } });
		let record = read_space_record(&broken, 0, || 4).unwrap();
		assert_eq!(record["color"], Json::from(4));
		assert!(record.get("lastWork").is_none());
	}

	#[test]
	fn a_space_counts_the_files_left_and_those_read_this_round() {
		let mut waiting = file("f2", "copied", "t");
		waiting.as_obj_mut().unwrap().insert("status", FileStatus::Pending);
		let mut record = json!({ "id": "cls_a", "name": "n", "description": "", "createdAt": "c", "updatedAt": "u", "closed": false, "files": [waiting.clone()], "color": 1 });
		let summary = summarize(&record, 0);
		assert_eq!(summary["filesLeft"], Json::from(1));
		record.as_obj_mut().unwrap().insert("files", json!([file("f1", "copied", "t"), waiting]));
		record.as_obj_mut().unwrap().insert("lastWork", json!({ "startedAt": "s", "fileIds": [], "deadlineIds": [] }));
		assert!(summarize(&record, 0).get("filesRead").is_none());
		record.as_obj_mut().unwrap().insert("lastWork", json!({ "startedAt": "s", "fileIds": ["f1"], "deadlineIds": [] }));
		assert_eq!(summarize(&record, 0)["filesRead"], Json::from(1));
	}

	#[test]
	fn the_teacher_note_hides_once_a_later_exam_quiz_or_interview_ends() {
		let ms = |iso: &str| time::parse_date(iso).unwrap();
		let base = |deadlines: Json| {
			json!({
				"id": "spc_1", "name": "Calc", "description": "", "createdAt": "c", "updatedAt": "u", "closed": false, "files": [], "color": 1,
				"note": { "text": "Focus on series.", "at": "2026-11-10T12:00:00Z" },
				"deadlines": deadlines,
			})
		};
		// Upcoming exam keeps the note.
		let exam = json!({ "id": "d1", "kind": "exam", "name": "Midterm", "date": "2026-11-20", "fileIds": [], "done": false });
		assert!(summarize(&base(json!([exam.clone()])), ms("2026-11-15T12:00:00Z")).get("note").is_some());
		// Past exam hides the note.
		assert!(summarize(&base(json!([exam])), ms("2026-11-22T12:00:00Z")).get("note").is_none());
		// Exam ticked done early hides the note once doneAt has passed.
		let done_early = json!({ "id": "d1", "kind": "exam", "name": "Midterm", "date": "2026-11-20", "fileIds": [], "done": true, "doneAt": "2026-11-14T18:00:00Z" });
		assert!(summarize(&base(json!([done_early])), ms("2026-11-15T12:00:00Z")).get("note").is_none());
		// Homework never hides the note.
		let hw = json!({ "id": "d2", "kind": "homework", "name": "HW4", "date": "2026-11-12", "fileIds": [], "done": true, "doneAt": "2026-11-12T10:00:00Z" });
		assert!(summarize(&base(json!([hw])), ms("2026-11-15T12:00:00Z")).get("note").is_some());
		// An exam that already ended before the note was written does not hide a newer note.
		let old_exam = json!({ "id": "d3", "kind": "quiz", "name": "Quiz 1", "date": "2026-11-05", "fileIds": [], "done": false });
		assert!(summarize(&base(json!([old_exam])), ms("2026-11-15T12:00:00Z")).get("note").is_some());
	}

	#[test]
	fn file_reminder_preferences_round_trip_on_read() {
		let parsed = json!({
			"id": "spc_1", "name": "BIO 101", "createdAt": "c", "updatedAt": "u",
			"fileRemindersMuted": true,
			"fileCheckSnoozedUntil": "2026-12-12T00:00:00Z",
		});
		let record = read_space_record(&parsed, 0, || 1).unwrap();
		assert_eq!(record["fileRemindersMuted"], Json::from(true));
		assert_eq!(record["fileCheckSnoozedUntil"], Json::from("2026-12-12T00:00:00Z"));

		let false_muted = json!({
			"id": "spc_2", "name": "CSE 29", "createdAt": "c", "updatedAt": "u",
			"fileRemindersMuted": false,
			"fileCheckSnoozedUntil": 123,
		});
		let cleaned = read_space_record(&false_muted, 0, || 1).unwrap();
		assert!(cleaned.get("fileRemindersMuted").is_none());
		assert!(cleaned.get("fileCheckSnoozedUntil").is_none());
	}
}
