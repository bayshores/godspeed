//! Where a problem list lives. A document's numbered problems and their done marks belong to the
//! file they are printed in, so a deadline with an assignment file reads and writes that file's
//! list; a deadline without one keeps its own (problems the learner pasted). A list of its own that
//! it handed to its file stays the deadline's (`listFrom` on the file) until one is posted for the
//! file itself. A lesson works on one list (`lesson_list_owner`).

use gs_json::Json;

/// Where the deadline's assignment file sits in `files`, when the space has it.
fn assignment_at(files: &[Json], deadline: &Json) -> Option<usize> {
	let file_id = deadline["assignmentFileId"].as_str()?;
	files.iter().position(|f| f["id"].as_str() == Some(file_id))
}

/// Sets `problems` on a file or deadline, or removes it for an empty list. Other problems than the
/// ones there are the holder's own, so the note of the deadline that handed those on goes.
fn put(holder: &mut Json, list: Vec<Json>) {
	let same = same_problems(holder["problems"].items(), &list);
	if let Some(obj) = holder.as_obj_mut() {
		if !same {
			obj.remove("listFrom");
		}
		obj.set_or_remove("problems", (!list.is_empty()).then_some(Json::Arr(list)));
	}
}

/// Whether two lists hold the same problems, whatever is marked done.
fn same_problems(a: &[Json], b: &[Json]) -> bool {
	let unmarked = |list: &[Json]| {
		let mut list = list.to_vec();
		for problem in list.iter_mut().filter_map(Json::as_obj_mut) {
			problem.remove("done");
		}
		list
	};
	unmarked(a) == unmarked(b)
}

/// The deadline's problem list: its assignment file's when it has one, else its own.
pub fn problem_list<'a>(record: &'a Json, deadline: &'a Json) -> &'a [Json] {
	let files = record["files"].items();
	match assignment_at(files, deadline) {
		Some(at) => files[at]["problems"].items(),
		None => deadline["problems"].items(),
	}
}

/// Whose problem list: a deadline's (its assignment file's, else its own) or a file's, as a
/// lesson on files keeps its first file's.
#[derive(Clone, Copy, Debug)]
pub enum ListOwner<'a> {
	Deadline(&'a str),
	File(&'a str),
}

/// Whose list a lesson works on: a homework lesson its deadline's, a lesson on files its first
/// file's. None for any other lesson.
pub fn lesson_list_owner(lesson: &Json) -> Option<ListOwner<'_>> {
	match lesson["kind"].as_str() {
		Some("homework") => lesson["deadlineId"].as_str().filter(|id| !id.is_empty()).map(ListOwner::Deadline),
		Some("study") => lesson["fileIds"][0].as_str().map(ListOwner::File),
		_ => None,
	}
}

fn position(list: &[Json], id: &str) -> Option<usize> {
	list.iter().position(|item| item["id"].as_str() == Some(id))
}

/// The owner's problem list; empty when the record has no such deadline or file.
pub fn problems_of<'a>(record: &'a Json, owner: ListOwner) -> &'a [Json] {
	match owner {
		ListOwner::Deadline(id) => position(record["deadlines"].items(), id).map_or(&[], |at| problem_list(record, &record["deadlines"][at])),
		ListOwner::File(id) => position(record["files"].items(), id).map_or(&[], |at| record["files"][at]["problems"].items()),
	}
}

/// The record with `list` as the owner's problem list, written where `problems_of` reads it.
/// None when the record has no such deadline or file.
pub(crate) fn with_problem_list(record: &Json, owner: ListOwner, list: Vec<Json>) -> Option<Json> {
	let (key, index) = match owner {
		ListOwner::Deadline(id) => {
			let at = position(record["deadlines"].items(), id)?;
			match assignment_at(record["files"].items(), &record["deadlines"][at]) {
				Some(f) => ("files", f),
				None => ("deadlines", at),
			}
		}
		ListOwner::File(id) => ("files", position(record["files"].items(), id)?),
	};
	let mut next = record.clone();
	put(next.get_mut(key)?.as_arr_mut()?.get_mut(index)?, list);
	Some(next)
}

/// The record as it leaves the store for readers: each deadline carries its list as `problems`
/// (left out when empty) and the files carry none, so the list is sent once and no reader picks
/// the place.
pub fn with_problem_lists(record: &Json) -> Json {
	let lists: Vec<Vec<Json>> = record["deadlines"].items().iter().map(|d| problem_list(record, d).to_vec()).collect();
	let mut next = record.clone();
	if let Some(deadlines) = next.get_mut("deadlines").and_then(Json::as_arr_mut) {
		for (deadline, list) in deadlines.iter_mut().zip(lists) {
			put(deadline, list);
		}
	}
	for file in next.get_mut("files").and_then(Json::as_arr_mut).into_iter().flatten() {
		put(file, Vec::new());
	}
	next
}

/// How much of a list is worked: its done marks, then its length.
fn worked(list: &Json) -> (usize, usize) {
	(list.items().iter().filter(|p| p["done"].as_bool() == Some(true)).count(), list.items().len())
}

/// The v13 upgrade: each deadline's own list moves onto its assignment file. A deadline whose
/// file is not in the space keeps its own. When two deadlines name one file, the list with more
/// done marks stays on it (then the longer one, then the first), since the other is the less
/// worked copy of the same sheet.
pub(crate) fn move_lists_to_files(files: &mut [Json], deadlines: &mut [Json]) {
	for deadline in deadlines.iter_mut() {
		let Some(f) = assignment_at(files, deadline) else { continue };
		let Some(list) = deadline.as_obj_mut().and_then(|d| d.remove("problems")) else { continue };
		if worked(&list) > worked(&files[f]["problems"]) {
			put(&mut files[f], list.items().to_vec());
		}
	}
}

/// The file that holds the deadline's own list since `hand_list_to_file`. None once a list was
/// posted for the file itself, or while the deadline holds a list again.
fn handed_at(files: &[Json], deadline: &Json) -> Option<usize> {
	let id = deadline["id"].as_str()?;
	assignment_at(files, deadline).filter(|&f| files[f]["listFrom"].as_str() == Some(id) && deadline["problems"].items().is_empty())
}

/// The list that goes where the deadline goes: the one it holds, else the one it handed to its
/// assignment file, as it is now.
pub fn own_list<'a>(files: &'a [Json], deadline: &'a Json) -> &'a [Json] {
	handed_at(files, deadline).map_or(&deadline["problems"], |f| &files[f]["problems"]).items()
}

/// A deadline that holds a list and has an assignment file with none hands its list to that file,
/// which notes the deadline in `listFrom`. When the file has a list of its own, the deadline keeps
/// its list unused, so the learner's done marks come back if the file is unpicked or leaves.
fn hand_list_to_file(files: &mut [Json], deadline: &mut Json) {
	let Some(f) = assignment_at(files, deadline) else { return };
	if !files[f]["problems"].items().is_empty() {
		return;
	}
	let id = deadline["id"].clone();
	if let Some(list) = deadline.as_obj_mut().and_then(|d| d.remove("problems"))
		&& let Some(file) = files[f].as_obj_mut()
	{
		file.insert("problems", list);
		file.insert("listFrom", id);
	}
}

/// After the deadline at `at` changed from `before`: its own list goes with it, to its assignment
/// file now or back onto the deadline. No copy stays on the file it leaves, also when another
/// deadline names that file, since nobody posted the list for the file itself.
pub(crate) fn move_own_list(files: &mut [Json], deadlines: &mut [Json], at: usize, before: &Json) {
	let list = own_list(files, before).to_vec();
	if !list.is_empty() {
		if let Some(f) = handed_at(files, before) {
			put(&mut files[f], Vec::new());
		}
		put(&mut deadlines[at], list);
	}
	hand_list_to_file(files, &mut deadlines[at]);
	// The file it left may be the one of a deadline that kept its own list unused till now.
	for deadline in deadlines {
		hand_list_to_file(files, deadline);
	}
}

/// Whether the deadline as it is `now` has a list posted since a change left it (`left`) that would
/// stand unused behind its sheet's list if the deadline went back to its copy from `before`. A list
/// that would leave the sheet then (`gives_back`) hides nothing.
pub fn hides_new_list(files: &[Json], deadlines: &[Json], before: &Json, left: &Json, now: &Json) -> bool {
	let sheet_has_list = assignment_at(files, before).is_some_and(|f| !files[f]["problems"].items().is_empty()) && gives_back(files, deadlines, before, left).is_none();
	let own = now["problems"].items();
	sheet_has_list && !own.is_empty() && !same_problems(own, left["problems"].items())
}

/// Whether a deadline is still as a change left it (`left`). `before` is its copy from before the
/// change, None when the change added it. A list of its own can go to its file or come back when
/// another deadline changes, so it does not count, but one on an added deadline is the learner's.
pub fn is_as_left(deadline: &Json, left: &Json, before: Option<&Json>) -> bool {
	let without_list = |deadline: &Json| {
		let mut deadline = deadline.clone();
		put(&mut deadline, Vec::new());
		deadline
	};
	deadline == left || (before.is_some() && without_list(deadline) == without_list(left))
}

/// The file of a deadline that goes from `left` back to its copy from `before`, and which other
/// deadline gets the list on it back: the one that handed it there since this one's own list, which
/// stood on the file, left with it.
fn gives_back(files: &[Json], deadlines: &[Json], before: &Json, left: &Json) -> Option<(usize, usize)> {
	let stood_on_file = before["problems"].items().is_empty() && !own_list(files, left).is_empty();
	let f = assignment_at(files, before).filter(|_| stood_on_file)?;
	let other = deadlines.iter().position(|other| other["id"] != before["id"] && handed_at(files, other) == Some(f))?;
	Some((f, other))
}

/// After the deadline at `at`, which a change left as `left`, went from `now` back to its copy
/// from before: its own list goes with it, as it is now, and another deadline's goes back to that
/// one (`gives_back`).
pub(crate) fn put_back_own_list(files: &mut [Json], deadlines: &mut [Json], at: usize, left: &Json, now: &Json) {
	let given_back = gives_back(files, deadlines, &deadlines[at], left);
	let is_emptied = assignment_at(files, left).is_some_and(|f| files[f]["problems"].items().is_empty());
	if is_emptied || !left["problems"].items().is_empty() {
		// The old copy: the learner may have emptied the list since.
		put(&mut deadlines[at], Vec::new());
	}
	if let Some((f, other)) = given_back {
		let list = files[f]["problems"].items().to_vec();
		put(&mut files[f], Vec::new());
		put(&mut deadlines[other], list);
	}
	move_own_list(files, deadlines, at, now);
}

/// Before `files` take the place of `before`: a list that a deadline handed to a file that leaves
/// goes back to the deadline.
pub(crate) fn take_back_lists(deadlines: &mut [Json], before: &[Json], files: &[Json]) {
	for deadline in deadlines {
		if assignment_at(files, deadline).is_none()
			&& let Some(f) = handed_at(before, deadline)
		{
			put(deadline, before[f]["problems"].items().to_vec());
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	fn problem(number: &str, done: bool) -> Json {
		json!({ "number": number, "title": number, "text": "x", "done": done })
	}

	fn record(files: Json, deadlines: Json) -> Json {
		json!({ "id": "spc_a", "files": files, "deadlines": deadlines })
	}

	#[test]
	fn a_deadline_reads_its_assignment_files_list_else_its_own() {
		let r = record(
			json!([{ "id": "f1", "problems": [problem("1", true)] }, { "id": "f2" }]),
			json!([
				{ "id": "d1", "assignmentFileId": "f1", "problems": [problem("9", false)] },
				{ "id": "d2", "problems": [problem("2", false)] },
				{ "id": "d3", "assignmentFileId": "f2" },
				{ "id": "d4", "assignmentFileId": "gone", "problems": [problem("4", false)] },
			]),
		);
		let numbers = |at: usize| problem_list(&r, &r["deadlines"][at]).iter().map(|p| p["number"].str_or_empty().to_owned()).collect::<Vec<_>>();
		assert_eq!(numbers(0), ["1"], "the file's list, never the deadline's");
		assert_eq!(numbers(1), ["2"]);
		assert!(numbers(2).is_empty(), "a file with no list yet");
		assert_eq!(numbers(3), ["4"], "a file not in the space leaves the deadline's own");
	}

	#[test]
	fn a_list_is_written_where_it_is_read() {
		let r = record(json!([{ "id": "f1" }]), json!([{ "id": "d1", "assignmentFileId": "f1" }, { "id": "d2" }]));
		let on_file = with_problem_list(&r, ListOwner::Deadline("d1"), vec![problem("1", false)]).unwrap();
		assert_eq!(stringify(&on_file["files"][0]["problems"]), r#"[{"number":"1","title":"1","text":"x","done":false}]"#);
		assert!(on_file["deadlines"][0].get("problems").is_none());
		let own = with_problem_list(&r, ListOwner::Deadline("d2"), vec![problem("2", true)]).unwrap();
		assert_eq!(own["deadlines"][1]["problems"][0]["number"], json!("2"));
		assert!(own["files"][0].get("problems").is_none());
		assert!(with_problem_list(&on_file, ListOwner::Deadline("d1"), Vec::new()).unwrap()["files"][0].get("problems").is_none(), "an empty list removes the field");
		assert!(with_problem_list(&r, ListOwner::Deadline("nope"), Vec::new()).is_none());
		let by_file = with_problem_list(&r, ListOwner::File("f1"), vec![problem("3", true)]).unwrap();
		assert_eq!(problems_of(&by_file, ListOwner::File("f1")), problems_of(&by_file, ListOwner::Deadline("d1")), "a file's list is its deadline's");
		assert!(problems_of(&by_file, ListOwner::File("gone")).is_empty() && with_problem_list(&r, ListOwner::File("gone"), Vec::new()).is_none());
	}

	#[test]
	fn readers_get_each_deadlines_list_once() {
		let r = record(
			json!([{ "id": "f1", "problems": [problem("1", true)] }]),
			json!([{ "id": "d1", "assignmentFileId": "f1" }, { "id": "d2", "problems": [problem("2", false)] }, { "id": "d3" }]),
		);
		let shown = with_problem_lists(&r);
		assert_eq!(shown["deadlines"][0]["problems"], json!([problem("1", true)]));
		assert_eq!(shown["deadlines"][1]["problems"], json!([problem("2", false)]));
		assert!(shown["deadlines"][2].get("problems").is_none());
		assert!(shown["files"][0].get("problems").is_none());
		assert!(with_problem_lists(&json!({ "id": "spc_a", "files": [] })).get("deadlines").is_none(), "a space with no deadlines stays without");
	}

	#[test]
	fn the_upgrade_moves_each_list_onto_its_file_and_keeps_the_more_worked_copy() {
		let mut files = vec![json!({ "id": "f1" }), json!({ "id": "f2" })];
		let mut deadlines = vec![
			json!({ "id": "d1", "assignmentFileId": "f1", "problems": [problem("1", false), problem("2", false), problem("3", false)] }),
			json!({ "id": "d2", "assignmentFileId": "f1", "problems": [problem("1", true)] }),
			json!({ "id": "d3", "assignmentFileId": "f2", "problems": [problem("1", false)] }),
			json!({ "id": "d4", "assignmentFileId": "f2", "problems": [problem("1", false), problem("2", false)] }),
			json!({ "id": "d5", "problems": [problem("5", true)] }),
		];
		move_lists_to_files(&mut files, &mut deadlines);
		assert_eq!(files[0]["problems"], json!([problem("1", true)]), "more done marks win");
		assert_eq!(files[1]["problems"].items().len(), 2, "same done marks: the longer one");
		assert!(deadlines[..4].iter().all(|d| d.get("problems").is_none()));
		assert_eq!(deadlines[4]["problems"], json!([problem("5", true)]), "no assignment file: kept on the deadline");
	}

	#[test]
	fn a_first_assignment_file_takes_the_deadlines_list_unless_it_has_one() {
		let mut files = vec![json!({ "id": "f1" }), json!({ "id": "f2", "problems": [problem("7", true)] })];
		let mut to_empty = json!({ "id": "d1", "assignmentFileId": "f1", "problems": [problem("1", true)] });
		hand_list_to_file(&mut files, &mut to_empty);
		assert_eq!((&files[0]["problems"], &files[0]["listFrom"]), (&json!([problem("1", true)]), &json!("d1")));
		assert!(to_empty.get("problems").is_none());
		let mut to_full = json!({ "id": "d2", "assignmentFileId": "f2", "problems": [problem("1", false)] });
		hand_list_to_file(&mut files, &mut to_full);
		assert_eq!((&files[1]["problems"], files[1].get("listFrom")), (&json!([problem("7", true)]), None), "the file's own list wins");
		assert_eq!(to_full["problems"], json!([problem("1", false)]), "and the deadline keeps its own, unused");
		let mut no_file = json!({ "id": "d3", "problems": [problem("3", false)] });
		hand_list_to_file(&mut files, &mut no_file);
		assert_eq!(no_file["problems"], json!([problem("3", false)]));
	}

	#[test]
	fn a_deadlines_own_list_is_the_one_it_holds_or_handed_on() {
		let files = [json!({ "id": "f1", "listFrom": "d1", "problems": [problem("1", true)] }), json!({ "id": "f2", "problems": [problem("2", false)] })];
		let own = |deadline: Json| Json::Arr(own_list(&files, &deadline).to_vec());
		assert_eq!(own(json!({ "id": "d1", "assignmentFileId": "f1" })), json!([problem("1", true)]));
		assert_eq!(own(json!({ "id": "d2", "assignmentFileId": "f1" })), json!([]), "another deadline handed it on");
		assert_eq!(own(json!({ "id": "d1", "assignmentFileId": "f2" })), json!([]), "a list with no note is the file's");
		assert_eq!(own(json!({ "id": "d1", "assignmentFileId": "f1", "problems": [problem("3", true)] })), json!([problem("3", true)]), "the one it holds comes first");
	}

	#[test]
	fn a_list_posted_for_the_file_is_no_longer_the_deadlines() {
		let handed = record(json!([{ "id": "f1", "listFrom": "d1", "problems": [problem("1", false), problem("2", false)] }]), json!([{ "id": "d1", "assignmentFileId": "f1" }]));
		let from = |list: Vec<Json>| with_problem_list(&handed, ListOwner::Deadline("d1"), list).unwrap()["files"][0]["listFrom"].clone();
		assert_eq!(from(vec![problem("1", true), problem("2", false)]), json!("d1"), "a done mark alone keeps the note");
		assert_eq!(from(vec![problem("1", true), problem("3", false)]), Json::Null);
		assert_eq!(from(vec![problem("1", true)]), Json::Null);
		assert_eq!(from(Vec::new()), Json::Null);
		assert!(with_problem_lists(&handed)["files"][0].get("listFrom").is_none(), "readers get the list on the deadline alone");
	}

	#[test]
	fn a_file_that_is_left_takes_the_list_another_deadline_kept_unused() {
		let mut files = vec![json!({ "id": "f1", "listFrom": "d1", "problems": [problem("1", true)] }), json!({ "id": "f2" })];
		let before = json!({ "id": "d1", "assignmentFileId": "f1" });
		let mut deadlines = vec![json!({ "id": "d2", "assignmentFileId": "f1", "problems": [problem("2", true)] }), before.clone()];
		move_own_list(&mut files, &mut deadlines, 1, &before);
		assert_eq!(files[0]["listFrom"], json!("d1"), "a change of another field leaves the list where it is");
		deadlines[1] = json!({ "id": "d1", "assignmentFileId": "f2" });
		move_own_list(&mut files, &mut deadlines, 1, &before);
		assert_eq!((&files[1]["listFrom"], &files[1]["problems"]), (&json!("d1"), &json!([problem("1", true)])));
		assert_eq!((&files[0]["listFrom"], &files[0]["problems"]), (&json!("d2"), &json!([problem("2", true)])));
	}
}
