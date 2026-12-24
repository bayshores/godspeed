//! Pure space-record creation and mutations ("stores persist, core decides").

use gs_json::{Json, Obj};

use super::problem_list::{ListOwner, is_as_left, move_own_list, put_back_own_list, take_back_lists, with_problem_list};
use super::space_deadlines::{changed_deadline, checked_problems, file_ids_of, new_deadline};
use super::space_record::clean_name;
use super::space_work::{work_after_deadline, work_after_files};
use crate::contracts::space::{Replies, SpaceDeadlineError, clean_space_tint, compare_deadlines, nearest_space_color};
use crate::records::teaching_areas::{RULES_MAX, sanitize_rules};

/// What a space is called until it is named.
const NEW_SPACE_NAME: &str = "New space";

/// Builds a new space record from `init` (`name`, optional `description`, `signature`, `icon`,
/// `path`) with its assigned `id`, `color`, and timestamp `now`. An `init` of `unnamed` makes the
/// space the "+" key makes: called `NEW_SPACE_NAME` and marked `unnamed` until a patch names it.
pub fn new_space_record(id: &str, init: &Json, color: i64, now: &str) -> Json {
	let mut record = Obj::new();
	record.insert("id", id);
	if init["unnamed"].as_bool() == Some(true) {
		record.insert("name", NEW_SPACE_NAME);
		record.insert("unnamed", true);
	} else {
		record.insert("name", clean_name(init["name"].str_or_empty()));
	}
	record.insert("description", gs_base::text::trim(init["description"].str_or_empty()));
	record.insert("createdAt", now);
	record.insert("updatedAt", now);
	record.insert("closed", false);
	record.insert("files", Json::Arr(Vec::new()));
	for key in ["signature", "icon", "path"] {
		if init[key].truthy() {
			record.insert(key, init[key].clone());
		}
	}
	record.insert("color", color);
	Json::Obj(record)
}

/// The saved rules without the patch's `removeRules` and with its `addRules` after them, so a rule
/// saved since the sender read the list stays. None when the patch has neither.
fn merged_rules(saved: Option<&Json>, patch: &Json) -> Result<Option<Vec<String>>, String> {
	if patch.get("addRules").is_none() && patch.get("removeRules").is_none() {
		return Ok(None);
	}
	let removed = patch["removeRules"].strs();
	let mut rules: Vec<String> = saved.map(sanitize_rules).unwrap_or_default();
	rules.retain(|rule| !removed.contains(&rule.as_str()));
	for rule in sanitize_rules(&patch["addRules"]) {
		if !rules.contains(&rule) {
			rules.push(rule);
		}
	}
	if rules.len() > RULES_MAX {
		return Err(format!("This would make {} rules, and a space holds at most {RULES_MAX}. Remove one, then save again.", rules.len()));
	}
	Ok(Some(rules))
}

/// Applies a space patch (`name`, `description`, `closed`, `rules`, `addRules`, `removeRules`,
/// `replies`, `linkedFolder`, `signature`, `icon`, `color`, `tint`, `note`, `path`, reminder prefs)
/// and bumps `updatedAt` when the patch changes any list-ordering field. `rules` is the whole list;
/// `addRules` and `removeRules` change the saved one. Err for an invalid `tint` or `replies`, or
/// for more than `RULES_MAX` rules.
pub fn apply_space_patch(record: &mut Json, patch: &Json, now: &str) -> Result<(), String> {
	let obj = record.as_obj_mut().ok_or_else(|| "Space record must be a JSON object".to_owned())?;
	if let Some(name) = patch["name"].as_str() {
		obj.insert("name", clean_name(name));
		obj.remove("unnamed");
	}
	if let Some(description) = patch["description"].as_str() {
		obj.insert("description", gs_base::text::trim(description));
	}
	if let Some(closed) = patch["closed"].as_bool() {
		obj.insert("closed", closed);
	}
	let rules = match patch.get("rules") {
		Some(raw) => Some(sanitize_rules(raw)),
		None => merged_rules(obj.get("rules"), patch)?,
	};
	if let Some(rules) = rules {
		if rules.is_empty() {
			obj.remove("rules");
		} else {
			obj.insert("rules", rules);
		}
	}
	if let Some(raw) = patch.get("replies") {
		match Replies::parse(raw).ok_or("A space's replies are \"short\" or \"longer\"")? {
			Replies::Short => {
				obj.remove("replies");
			}
			Replies::Longer => {
				obj.insert("replies", Replies::Longer.as_str());
			}
		}
	}
	for key in ["linkedFolder", "signature", "fileCheckSnoozedUntil", "fits"] {
		match patch.get(key) {
			Some(Json::Null) => {
				obj.remove(key);
			}
			Some(value) => {
				obj.insert(key, value.clone());
			}
			None => {}
		}
	}
	if let Some(muted) = patch["fileRemindersMuted"].as_bool() {
		if muted {
			obj.insert("fileRemindersMuted", true);
		} else {
			obj.remove("fileRemindersMuted");
		}
	}
	for key in ["icon", "color", "note", "path"] {
		obj.insert_present(key, patch.get(key));
	}
	// A free color wears the nearest of the eight as `color`, for tags and older builds; a pick of
	// one of the eight takes the free color away.
	match patch.get("tint") {
		Some(Json::Null) => {
			obj.remove("tint");
		}
		Some(raw) => {
			let tint = clean_space_tint(raw).ok_or("A space's color needs a hue, a chroma from 0 to 0.37 and a lightness from 0 to 1")?;
			obj.insert("color", nearest_space_color(tint["hue"].as_f64().unwrap_or_default()));
			obj.insert("tint", tint);
		}
		None if patch.get("color").is_some() => {
			obj.remove("tint");
		}
		None => {}
	}
	// A new note or reminder preference alone doesn't count as an edit: the space list is
	// ordered by updatedAt and shouldn't reshuffle after every lesson or snooze.
	if patch.as_obj().is_some_and(|p| p.keys().any(|k| !matches!(k.as_str(), "note" | "fileRemindersMuted" | "fileCheckSnoozedUntil"))) {
		obj.insert("updatedAt", now);
	}
	Ok(())
}

/// Replaces `files`, appends `removed` to `removedFiles`, remembers any `movedSheets`, advances
/// `lastWork` and gives back the lists of files that leave, without bumping `updatedAt`.
pub fn apply_save_files(record: &mut Json, files: Vec<Json>, removed: &[Json], now: &str) -> Result<(), String> {
	let before = record["files"].as_arr().cloned().unwrap_or_default();
	let work = work_after_files(record.get("lastWork"), &before, &files, now);
	if let Some(deadlines) = record.get_mut("deadlines").and_then(Json::as_arr_mut) {
		take_back_lists(deadlines, &before, &files);
	}
	let obj = record.as_obj_mut().ok_or_else(|| "Space record must be a JSON object".to_owned())?;
	obj.set_or_remove("lastWork", work);
	// A file moved from an older godspeed's cheat sheet is remembered in the same write, so
	// removing the file never lets the mover bring the sheet back.
	let mut moved = obj.get("movedSheets").map(|keys| keys.items().to_vec()).unwrap_or_default();
	for key in files.iter().filter_map(|file| file["fromSheet"].as_str()) {
		if !moved.iter().any(|known| known.as_str() == Some(key)) {
			moved.push(Json::from(key));
		}
	}
	if !moved.is_empty() {
		obj.insert("movedSheets", Json::Arr(moved));
	}
	obj.insert("files", Json::Arr(files));
	if !removed.is_empty() {
		let mut all = obj.get("removedFiles").and_then(Json::as_arr).cloned().unwrap_or_default();
		all.extend_from_slice(removed);
		obj.insert("removedFiles", Json::Arr(all));
	}
	Ok(())
}

/// Clears `lastWork` once its round has ended. Returns false when no ended round is present.
pub fn apply_close_work(record: &mut Json) -> bool {
	if !record["lastWork"]["endedAt"].truthy() {
		return false;
	}
	if let Some(obj) = record.as_obj_mut() {
		obj.remove("lastWork");
	}
	true
}

fn set_deadlines(record: &mut Json, mut deadlines: Vec<Json>, now: &str) {
	deadlines.sort_by(compare_deadlines);
	if let Some(obj) = record.as_obj_mut() {
		obj.insert("deadlines", Json::Arr(deadlines));
		obj.insert("updatedAt", now);
	}
}

/// Adds a deadline (promoting `waitingDeadline` when `init["id"]` matches it) and returns the new
/// deadline.
pub fn apply_add_deadline(record: &mut Json, init: &Json, fresh_id: String, now: &str) -> Result<Json, SpaceDeadlineError> {
	let waiting = record.get("waitingDeadline").filter(|w| init["id"].as_str().is_some_and(|i| w["id"].as_str() == Some(i))).cloned();
	let (init, deadline_id) = match &waiting {
		Some(waiting) => {
			let mut filled = init.as_obj().cloned().unwrap_or_default();
			for key in ["fileIds", "aboutFileId"] {
				if filled.get(key).is_none()
					&& let Some(value) = waiting.get(key)
				{
					filled.insert(key, value.clone());
				}
			}
			(Json::Obj(filled), waiting["id"].str_or_empty().to_owned())
		}
		None => (init.clone(), fresh_id),
	};
	let deadline = new_deadline(&file_ids_of(record), &init, deadline_id)?;
	let work = work_after_deadline(record.get("lastWork"), deadline["id"].str_or_empty());
	if let Some(obj) = record.as_obj_mut() {
		obj.set_or_remove("lastWork", work);
		if waiting.is_some() {
			obj.remove("waitingDeadline");
		}
	}
	let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
	deadlines.push(deadline.clone());
	set_deadlines(record, deadlines, now);
	Ok(deadline)
}

/// Patches one deadline. Its own problem list goes with it to a newly picked assignment file, or
/// back onto the deadline when none is picked (`move_own_list`).
pub fn apply_update_deadline(record: &mut Json, deadline_id: &str, patch: &Json, now: &str) -> Result<Json, SpaceDeadlineError> {
	let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
	let Some(at) = deadlines.iter().position(|d| d["id"].as_str() == Some(deadline_id)) else {
		return Err(SpaceDeadlineError { code: "deadline_not_found", message: format!("No deadline \"{deadline_id}\" in this space") });
	};
	let next = changed_deadline(&file_ids_of(record), &deadlines[at], patch, now)?;
	let prev = std::mem::replace(&mut deadlines[at], next);
	if let Some(files) = record.get_mut("files").and_then(Json::as_arr_mut) {
		move_own_list(files, &mut deadlines, at, &prev);
	}
	let next = deadlines[at].clone();
	set_deadlines(record, deadlines, now);
	Ok(next)
}

/// Validates and stores a problem list on `owner`. Returns `Ok(false)` when `owner` is not in
/// `record`, and `Err(SpaceDeadlineError)` when `problems` fails validation.
pub fn apply_save_problems(record: &mut Json, owner: ListOwner<'_>, problems: &Json, now: &str) -> Result<bool, SpaceDeadlineError> {
	let list = checked_problems(Some(problems))?;
	let Some(mut updated) = with_problem_list(record, owner, list) else {
		return Ok(false);
	};
	let deadlines = updated["deadlines"].as_arr().cloned().unwrap_or_default();
	set_deadlines(&mut updated, deadlines, now);
	*record = updated;
	Ok(true)
}

/// Removes one deadline by id. Returns false when no deadline had that id.
pub fn apply_remove_deadline(record: &mut Json, deadline_id: &str, now: &str) -> bool {
	let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
	let before = deadlines.len();
	deadlines.retain(|d| d["id"].as_str() != Some(deadline_id));
	if deadlines.len() == before {
		return false;
	}
	set_deadlines(record, deadlines, now);
	true
}

/// Restores (or removes, when `back` is None) a deadline only while it is still as `expected`
/// (`is_as_left`). Its own problem list comes along as it is now, with the problems done since
/// `back`. Undoing several changes goes from the newest to the oldest, so each list finds its place.
/// `waiting` is the `waitingDeadline` a removed deadline came from, which waits for a date again.
pub fn apply_restore_deadline(record: &mut Json, deadline_id: &str, expected: &Json, back: Option<&Json>, waiting: Option<&Json>, now: &str) -> bool {
	let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
	let Some(at) = deadlines.iter().position(|d| d["id"].as_str() == Some(deadline_id) && is_as_left(d, expected, back)) else {
		return false;
	};
	match back {
		Some(back) => {
			let now = std::mem::replace(&mut deadlines[at], back.clone());
			if let Some(files) = record.get_mut("files").and_then(Json::as_arr_mut) {
				put_back_own_list(files, &mut deadlines, at, expected, &now);
			}
		}
		None => {
			deadlines.remove(at);
			if let (Some(waiting), Some(obj)) = (waiting, record.as_obj_mut()) {
				obj.insert("waitingDeadline", waiting.clone());
			}
		}
	}
	set_deadlines(record, deadlines, now);
	true
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::super::problem_list::{hides_new_list, problems_of};
	use super::super::space_record::{is_bare, is_unnamed, is_untouched};
	use super::*;

	#[test]
	fn space_patch_handles_tint_color_coupling_and_updated_at_exclusions() {
		let mut record = new_space_record("spc_1", &json!({ "name": "  Math  101 " }), 2, "2026-01-01T00:00:00.000Z");
		assert_eq!(record["name"], json!("Math 101"));
		apply_space_patch(&mut record, &json!({ "note": { "text": "Review", "at": "t1" } }), "2026-01-02T00:00:00.000Z").unwrap();
		assert_eq!(record["updatedAt"], json!("2026-01-01T00:00:00.000Z"), "note alone does not bump updatedAt");

		apply_space_patch(&mut record, &json!({ "tint": { "hue": 264.04, "chroma": 0.2, "lightness": 0.5 } }), "2026-01-03T00:00:00.000Z").unwrap();
		assert_eq!(record["color"], json!(1));
		assert!(record.get("tint").is_some());
		assert_eq!(record["updatedAt"], json!("2026-01-03T00:00:00.000Z"));

		apply_space_patch(&mut record, &json!({ "color": 5 }), "2026-01-04T00:00:00.000Z").unwrap();
		assert_eq!(record["color"], json!(5));
		assert!(record.get("tint").is_none());
		assert!(apply_space_patch(&mut record, &json!({ "tint": { "hue": 10, "chroma": 0.9, "lightness": 0.5 } }), "t").is_err());
	}

	#[test]
	fn a_space_made_unnamed_is_unnamed_until_a_patch_names_it() {
		let named = new_space_record("spc_1", &json!({ "name": "Spanish" }), 1, "t0");
		assert!(!is_unnamed(&named) && !is_untouched(&named), "a name given at the start is a name");
		assert!(!is_unnamed(&new_space_record("spc_1", &json!({}), 1, "t0")), "a forgotten name does not make a space the window may remove");

		let mut closed = new_space_record("spc_3", &json!({ "unnamed": true }), 1, "t0");
		apply_space_patch(&mut closed, &json!({ "closed": true }), "t1").unwrap();
		assert!(is_unnamed(&closed) && !is_untouched(&closed), "a closed space is kept to reopen");

		let mut record = new_space_record("spc_2", &json!({ "unnamed": true }), 1, "t0");
		assert_eq!(record["name"], json!(NEW_SPACE_NAME));
		assert!(is_unnamed(&record) && is_untouched(&record));
		apply_space_patch(&mut record, &json!({ "color": 3 }), "t1").unwrap();
		assert!(is_untouched(&record), "a color alone leaves it as made");
		let path = json!({ "goal": "discrete math", "topics": [{ "id": "pth_1", "name": "Base case", "covers": "The first step." }] });
		let mut mapped = record.clone();
		apply_space_patch(&mut mapped, &json!({ "path": path.clone() }), "t2").unwrap();
		assert!(is_unnamed(&mapped) && !is_untouched(&mapped), "a path made in it is kept");
		apply_space_patch(&mut record, &json!({ "description": "For my exam" }), "t2").unwrap();
		assert!(is_unnamed(&record) && !is_untouched(&record), "words typed in it are kept");
		apply_space_patch(&mut record, &json!({ "name": "CSE 21 final" }), "t3").unwrap();
		assert!(!is_unnamed(&record));
		assert_eq!(record["name"], json!("CSE 21 final"));

		// Named, described and given an icon and a path by the teacher, it still holds nothing of its own.
		apply_space_patch(&mut record, &json!({ "icon": "sigma", "path": path, "fits": "spc_1" }), "t4").unwrap();
		assert!(is_bare(&record) && record["fits"] == json!("spc_1"));
		apply_space_patch(&mut record, &json!({ "fits": null }), "t5").unwrap();
		assert!(record.get("fits").is_none(), "a null takes the fit away");
		apply_space_patch(&mut record, &json!({ "replies": "longer" }), "t6").unwrap();
		assert!(!is_bare(&record), "a pick made in it is kept");
	}

	#[test]
	fn added_and_removed_rules_merge_into_the_saved_list() {
		let mut record = new_space_record("spc_1", &json!({ "name": "Spanish" }), 1, "t0");
		// "B" was saved by the teacher after the learner's dialog read ["A"].
		apply_space_patch(&mut record, &json!({ "rules": ["A", "B"] }), "t1").unwrap();
		apply_space_patch(&mut record, &json!({ "addRules": ["C", "B"] }), "t2").unwrap();
		assert_eq!(record["rules"], json!(["A", "B", "C"]), "a rule saved meanwhile stays, and none is doubled");
		apply_space_patch(&mut record, &json!({ "removeRules": ["A", "gone"] }), "t3").unwrap();
		assert_eq!(record["rules"], json!(["B", "C"]));

		let many: Vec<String> = (0..RULES_MAX - 1).map(|n| format!("Rule {n}")).collect();
		let refused = apply_space_patch(&mut record, &json!({ "addRules": many.clone() }), "t4").unwrap_err();
		assert_eq!(refused, "This would make 21 rules, and a space holds at most 20. Remove one, then save again.");
		assert_eq!(record["rules"], json!(["B", "C"]), "a refused save leaves the list as it was");
		apply_space_patch(&mut record, &json!({ "addRules": many, "removeRules": ["B"] }), "t5").unwrap();
		assert_eq!(record["rules"].items().len(), RULES_MAX);

		apply_space_patch(&mut record, &json!({ "rules": ["C"] }), "t6").unwrap();
		apply_space_patch(&mut record, &json!({ "removeRules": ["C"] }), "t7").unwrap();
		assert!(record.get("rules").is_none(), "an empty list leaves no field");
	}

	#[test]
	fn replies_are_saved_only_when_longer() {
		let mut record = new_space_record("spc_1", &json!({ "name": "Spanish" }), 1, "t0");
		apply_space_patch(&mut record, &json!({ "replies": "longer" }), "t1").unwrap();
		assert_eq!((record["replies"].as_str(), record["name"].as_str()), (Some("longer"), Some("Spanish")), "only the field changes");
		apply_space_patch(&mut record, &json!({ "replies": "short" }), "t2").unwrap();
		assert!(record.get("replies").is_none(), "Short is the default, so the field goes");
		assert!(apply_space_patch(&mut record, &json!({ "replies": "long" }), "t3").is_err());
	}

	#[test]
	fn a_restored_deadline_keeps_the_problems_done_since() {
		let mut record = new_space_record("spc_1", &json!({ "name": "Calc" }), 1, "t0");
		record.try_set("files", json!([{ "id": "f1" }])).unwrap();
		apply_add_deadline(&mut record, &json!({ "kind": "homework", "name": "HW 1", "date": "2026-12-01" }), "ddl_1".into(), "t1").unwrap();
		let owner = ListOwner::Deadline("ddl_1");
		let list = |done: bool| json!([{ "number": "1", "title": "1", "text": "x", "done": done }, { "number": "2", "title": "2", "text": "y", "done": false }]);
		apply_save_problems(&mut record, owner, &list(false), "t2").unwrap();
		let before = record["deadlines"][0].clone();
		let after = apply_update_deadline(&mut record, "ddl_1", &json!({ "assignmentFileId": "f1" }), "t3").unwrap();
		apply_save_problems(&mut record, owner, &list(true), "t4").unwrap();
		assert!(apply_restore_deadline(&mut record, "ddl_1", &after, Some(&before), None, "t5"));
		assert!(record["deadlines"][0].get("assignmentFileId").is_none());
		assert_eq!(Json::Arr(problems_of(&record, owner).to_vec()), list(true));
		assert!(record["files"][0].get("problems").is_none());
	}

	/// A list posted on a deadline the change had added keeps that deadline. One the learner emptied
	/// since the change stays empty when the deadline goes back.
	#[test]
	fn a_restore_follows_the_learners_own_list() {
		let mut record = new_space_record("spc_1", &json!({ "name": "Calc" }), 1, "t0");
		let owner = ListOwner::Deadline("ddl_1");
		let added = apply_add_deadline(&mut record, &json!({ "kind": "homework", "name": "HW 1", "date": "2026-12-01" }), "ddl_1".into(), "t1").unwrap();
		let list = json!([{ "number": "1", "title": "1", "text": "x", "done": false }]);
		apply_save_problems(&mut record, owner, &list, "t2").unwrap();
		assert!(!apply_restore_deadline(&mut record, "ddl_1", &added, None, None, "t3"), "a list on an added deadline is the learner's work");
		let before = record["deadlines"][0].clone();
		let after = apply_update_deadline(&mut record, "ddl_1", &json!({ "name": "Set 1" }), "t4").unwrap();
		apply_save_problems(&mut record, owner, &json!([]), "t5").unwrap();
		assert!(apply_restore_deadline(&mut record, "ddl_1", &after, Some(&before), None, "t6"));
		assert_eq!((&record["deadlines"][0]["name"], problems_of(&record, owner).len()), (&json!("HW 1"), 0), "the emptied list stays away");

		apply_save_problems(&mut record, owner, &list, "t7").unwrap();
		record.as_obj_mut().unwrap().insert("files", json!([{ "id": "f1", "name": "hw1.pdf" }]));
		let before = record["deadlines"][0].clone();
		let after = apply_update_deadline(&mut record, "ddl_1", &json!({ "assignmentFileId": "f1" }), "t8").unwrap();
		assert_eq!(record["files"][0]["problems"].items().len(), 1, "the list went to the sheet");
		apply_save_problems(&mut record, owner, &json!([]), "t9").unwrap();
		assert!(apply_restore_deadline(&mut record, "ddl_1", &after, Some(&before), None, "t10"));
		assert_eq!(problems_of(&record, owner).len(), 0, "a list emptied on the sheet stays away too");
	}

	/// HW 1 and HW 2 are on one sheet, which holds the list of the one put on it first. A change takes
	/// the sheet off HW 1, which then gets a new list. Only when HW 2's list came to the sheet with
	/// that change does it go back to HW 2 and leave the sheet to the new one.
	#[test]
	fn a_new_list_is_hidden_only_by_a_list_that_stays_on_the_sheet() {
		for (first, has_own_list, hides) in [("ddl_1", true, false), ("ddl_2", true, true), ("ddl_2", false, true)] {
			let mut record = new_space_record("spc_1", &json!({ "name": "Calc" }), 1, "t0");
			record.try_set("files", json!([{ "id": "f1", "name": "hw1.pdf" }])).unwrap();
			let (hw1, hw2) = (ListOwner::Deadline("ddl_1"), ListOwner::Deadline("ddl_2"));
			let list = |text: &str| json!([{ "number": "1", "title": "1", "text": text, "done": false }]);
			for id in ["ddl_1", "ddl_2"] {
				apply_add_deadline(&mut record, &json!({ "kind": "homework", "name": id, "date": "2026-12-01" }), id.into(), "t1").unwrap();
			}
			if has_own_list {
				apply_save_problems(&mut record, hw1, &list("HW 1's"), "t2").unwrap();
			}
			apply_save_problems(&mut record, hw2, &list("HW 2's"), "t2").unwrap();
			let second = if first == "ddl_1" { "ddl_2" } else { "ddl_1" };
			for id in [first, second] {
				apply_update_deadline(&mut record, id, &json!({ "assignmentFileId": "f1" }), "t3").unwrap();
			}
			let before = record["deadlines"][0].clone();
			let left = apply_update_deadline(&mut record, "ddl_1", &json!({ "assignmentFileId": null }), "t4").unwrap();
			apply_save_problems(&mut record, hw1, &list("New"), "t5").unwrap();
			let now = &record["deadlines"][0];
			assert_eq!(hides_new_list(record["files"].items(), record["deadlines"].items(), &before, &left, now), hides, "first on the sheet: {first}");
			assert!(apply_restore_deadline(&mut record, "ddl_1", &left, Some(&before), None, "t6"));
			assert_eq!(problems_of(&record, hw1), (if hides { list("HW 2's") } else { list("New") }).items());
			assert_eq!(record["deadlines"][1]["problems"], if hides { Json::Null } else { list("HW 2's") }, "HW 2's list stands on the sheet or is its own again");
		}
	}

	#[test]
	fn deadline_and_work_mutations_update_record_purely() {
		let mut record = new_space_record("spc_1", &json!({ "name": "Calc" }), 1, "2026-01-01T00:00:00.000Z");
		let added = apply_add_deadline(&mut record, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" }), "ddl_1".into(), "2026-01-02T00:00:00.000Z").unwrap();
		assert_eq!(added["id"], json!("ddl_1"));
		let updated = apply_update_deadline(&mut record, "ddl_1", &json!({ "date": "2026-12-05" }), "2026-01-03T00:00:00.000Z").unwrap();
		assert_eq!(updated["date"], json!("2026-12-05"));
		assert!(!apply_restore_deadline(&mut record, "ddl_1", &added, Some(&added), None, "t"));
		assert!(apply_restore_deadline(&mut record, "ddl_1", &updated, Some(&added), None, "t"));
		assert!(apply_remove_deadline(&mut record, "ddl_1", "t"));
		assert!(!apply_remove_deadline(&mut record, "ddl_1", "t"));

		assert!(!apply_close_work(&mut record));
		record.as_obj_mut().unwrap().insert("lastWork", json!({ "startedAt": "s", "endedAt": "e", "fileIds": [], "deadlineIds": [] }));
		assert!(apply_close_work(&mut record));
		assert!(record.get("lastWork").is_none());
	}
}
