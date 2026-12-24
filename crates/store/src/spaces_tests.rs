use gs_json::stringify;

use super::*;

fn store() -> (SpaceStore, Events, PathBuf) {
	let dir = std::env::temp_dir().join(format!("gs-store-spaces-{}", ids::uuid()));
	let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
	let events = Events::new();
	(SpaceStore::new(&paths, &events, &Locks::new()), events, paths.spaces)
}

#[test]
fn a_space_is_created_listed_changed_and_deleted() {
	let (store, events, root) = store();
	let mut rx = events.subscribe();
	let made = store.create_space(&json!({ "name": "  Math   101 ", "description": " Discrete " })).unwrap();
	let id = made["id"].as_str().unwrap().to_owned();
	assert_eq!(made["name"], Json::from("Math 101"));
	assert_eq!(made["version"], Json::from(13));
	assert!(rx.try_recv().is_ok());
	let on_disk = std::fs::read_to_string(root.join(&id).join("space.json")).unwrap();
	assert!(on_disk.starts_with("{\n\t\"id\": \"spc_") && on_disk.ends_with("\n}") && on_disk.contains("\"version\": 13"));

	let updated = store.update_space(&id, &json!({ "rules": ["Be brief"], "icon": "cpu", "linkedFolder": "/x" })).unwrap();
	assert_eq!(stringify(&updated["rules"]), r#"["Be brief"]"#);
	assert_eq!(store.list_spaces().len(), 1);
	assert_eq!(store.list_spaces()[0]["linkedFolder"], Json::from("/x"));
	let cleared = store.update_space(&id, &json!({ "linkedFolder": null, "rules": [] })).unwrap();
	assert!(cleared.get("linkedFolder").is_none() && cleared.get("rules").is_none());
	assert_eq!(store.update_space("cls_nope", &json!({})).unwrap_err(), "Space not found: cls_nope");

	assert!(store.delete_space(&id).unwrap());
	assert!(!store.delete_space(&id).unwrap());
	assert_eq!(store.delete_space("bad").unwrap_err(), "Invalid space id: bad");
	assert!(store.get_space(&id).is_none());
}

#[test]
fn a_note_alone_leaves_the_update_time() {
	let (store, _, _) = store();
	let made = store.create_space(&json!({ "name": "A" })).unwrap();
	let id = made["id"].as_str().unwrap();
	clock::advance(5000);
	let noted = store.update_space(id, &json!({ "note": { "text": "hi", "at": "t" } })).unwrap();
	assert_eq!(noted["updatedAt"], made["updatedAt"]);
	let renamed = store.update_space(id, &json!({ "name": "B" })).unwrap();
	assert_ne!(renamed["updatedAt"], made["updatedAt"]);
}

#[test]
fn a_path_is_saved_on_create_and_replaced_on_update() {
	let (store, _, _) = store();
	let path = |name: &str| json!({ "goal": "backend developer", "topics": [{ "id": "pth_1", "name": name, "covers": "c" }] });
	let id = store.create_space(&json!({ "name": "Backend", "path": path("Git") })).unwrap()["id"].as_str().unwrap().to_owned();
	assert_eq!(store.get_space(&id).unwrap()["path"], path("Git"));
	store.update_space(&id, &json!({ "path": path("SQL") })).unwrap();
	assert_eq!(store.get_space(&id).unwrap()["path"], path("SQL"));
	store.update_space(&id, &json!({ "name": "Back end" })).unwrap();
	assert_eq!(store.get_space(&id).unwrap()["path"], path("SQL"), "a patch without a path keeps it");
}

#[test]
fn deadlines_are_added_changed_sorted_and_removed() {
	let (store, _, _) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let late = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
	let early = store.add_deadline(&id, &json!({ "kind": "quiz", "name": "Quiz", "date": "2026-11-01", "time": "09:00" })).unwrap();
	let names: Vec<_> = store.get_space(&id).unwrap()["deadlines"].as_arr().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_owned()).collect();
	assert_eq!(names, ["Quiz", "Final"]);
	let ticked = store.update_deadline(&id, early["id"].as_str().unwrap(), &json!({ "done": true })).unwrap();
	assert_eq!(ticked["done"], Json::from(true));
	assert!(ticked["doneAt"].as_str().is_some());
	match store.update_deadline(&id, "ddl_nope", &json!({})).unwrap_err() {
		SpaceError::Deadline(e) => assert_eq!((e.code, e.message.as_str()), ("deadline_not_found", "No deadline \"ddl_nope\" in this space")),
		other => panic!("{other:?}"),
	}
	assert!(store.remove_deadline(&id, late["id"].as_str().unwrap()).unwrap());
	assert!(!store.remove_deadline(&id, late["id"].as_str().unwrap()).unwrap());
}

/// A space with files f1 and f2 and one homework deadline, its id.
fn homework_space(store: &SpaceStore) -> (String, String) {
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let file = |f: &str| json!({ "id": f, "origin": "copied", "name": format!("{f}.pdf"), "path": "p", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "t" });
	store.save_files(&id, vec![file("f1"), file("f2")], &[]).unwrap();
	let deadline = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW", "date": "2026-12-01" })).unwrap();
	(id, deadline["id"].as_str().unwrap().to_owned())
}

fn numbers_of(store: &SpaceStore, id: &str, deadline_id: &str) -> Vec<String> {
	let record = store.get_space(id).unwrap();
	let deadline = record["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)).unwrap();
	gs_core::spaces::problem_list::problem_list(&record, deadline).iter().map(|p| format!("{}{}", p["number"].str_or_empty(), if p["done"].truthy() { "+" } else { "" })).collect()
}

fn list(numbers: &[(&str, bool)]) -> Json {
	Json::Arr(numbers.iter().map(|(n, done)| json!({ "number": n, "text": "x", "done": done })).collect())
}

#[test]
fn problems_are_saved_on_the_assignment_file_or_else_on_the_deadline() {
	let (store, _, _) = store();
	let (id, hw) = homework_space(&store);
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
	assert!(store.get_space(&id).unwrap()["deadlines"][0]["problems"].truthy(), "no assignment file: on the deadline");
	assert_eq!(numbers_of(&store, &id, &hw), ["1+"]);

	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", false)])).unwrap();
	let record = store.get_space(&id).unwrap();
	assert_eq!(record["files"][0]["problems"].items().len(), 2);
	assert!(record["deadlines"][0].get("problems").is_none());
	assert_eq!(numbers_of(&store, &id, &hw), ["1+", "2"]);

	match store.save_problems(&id, ListOwner::Deadline("ddl_nope"), &list(&[])).unwrap_err() {
		SpaceError::Deadline(e) => assert_eq!(e.code, "deadline_not_found"),
		other => panic!("{other:?}"),
	}
	match store.save_problems(&id, ListOwner::Deadline(&hw), &json!("x")).unwrap_err() {
		SpaceError::Deadline(e) => assert_eq!(e.code, "bad_problems"),
		other => panic!("{other:?}"),
	}
}

#[test]
fn a_new_assignment_file_shows_its_own_list_and_the_old_file_keeps_its_list() {
	let (store, _, _) = store();
	let (id, hw) = homework_space(&store);
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f2" })).unwrap();
	assert!(numbers_of(&store, &id, &hw).is_empty());
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	assert_eq!(numbers_of(&store, &id, &hw), ["1+"], "the list stayed with f1");
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": null })).unwrap();
	assert!(numbers_of(&store, &id, &hw).is_empty(), "no file: the deadline's own list, which it handed on");
}

#[test]
fn a_first_assignment_file_takes_the_deadlines_list_unless_it_has_its_own() {
	let (store, _, _) = store();
	let (id, hw) = homework_space(&store);
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	let record = store.get_space(&id).unwrap();
	assert!(record["deadlines"][0].get("problems").is_none());
	assert_eq!(numbers_of(&store, &id, &hw), ["1+"], "moved onto f1");

	let other = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 2", "date": "2026-12-02", "assignmentFileId": "f2" })).unwrap();
	let other = other["id"].as_str().unwrap();
	store.save_problems(&id, ListOwner::Deadline(other), &list(&[("7", false)])).unwrap();
	let third = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 3", "date": "2026-12-03" })).unwrap();
	let third = third["id"].as_str().unwrap();
	store.save_problems(&id, ListOwner::Deadline(third), &list(&[("3", true)])).unwrap();
	store.update_deadline(&id, third, &json!({ "assignmentFileId": "f2" })).unwrap();
	assert_eq!(numbers_of(&store, &id, third), ["7"], "the file's own list wins");
	assert_eq!(numbers_of(&store, &id, other), ["7"]);
	store.update_deadline(&id, third, &json!({ "name": "HW 3b" })).unwrap();
	store.update_deadline(&id, third, &json!({ "assignmentFileId": null })).unwrap();
	assert_eq!(numbers_of(&store, &id, third), ["3+"], "back to none: its own list and done marks are back");
	assert_eq!(numbers_of(&store, &id, other), ["7"]);
}

/// A homework whose pasted list, `1` done and `2` open, went onto f1 when f1 was picked for it.
fn pasted_list_on_f1(store: &SpaceStore) -> (String, String) {
	let (id, hw) = homework_space(store);
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", false)])).unwrap();
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	assert!(store.get_space(&id).unwrap()["files"][0]["problems"].truthy());
	(id, hw)
}

#[test]
fn a_pasted_list_follows_its_homework_off_a_wrongly_picked_file() {
	let (store, _, _) = store();
	for (picked, on_file) in [(json!("f2"), true), (Json::Null, false)] {
		let (id, hw) = pasted_list_on_f1(&store);
		// The homework the wrong file really belongs to shows that list only while it is there.
		let other = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 2", "date": "2026-12-02", "assignmentFileId": "f1" })).unwrap();
		let other = other["id"].as_str().unwrap();
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", true)])).unwrap();
		store.update_deadline(&id, &hw, &json!({ "name": "HW 1" })).unwrap();
		assert_eq!(numbers_of(&store, &id, other), ["1+", "2+"], "another change moves nothing");

		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": picked })).unwrap();
		assert_eq!(numbers_of(&store, &id, &hw), ["1+", "2+"], "with the problem solved while f1 was picked");
		assert!(numbers_of(&store, &id, other).is_empty());
		let record = store.get_space(&id).unwrap();
		assert_eq!((record["files"][0].get("problems"), record["files"][0].get("listFrom")), (None, None));
		assert_eq!((record["files"][1]["problems"].truthy(), record["deadlines"][0]["problems"].truthy()), (on_file, !on_file));
	}
}

#[test]
fn a_list_posted_for_the_file_or_saved_without_a_note_stays_with_the_file() {
	let (store, _, root) = store();
	let (id, hw) = pasted_list_on_f1(&store);
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", false), ("3", false)])).unwrap();
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": null })).unwrap();
	assert!(numbers_of(&store, &id, &hw).is_empty());
	assert_eq!(store.get_space(&id).unwrap()["files"][0]["problems"].items().len(), 3);

	// A list an older godspeed handed on has no note.
	let (id, hw) = pasted_list_on_f1(&store);
	let file = root.join(&id).join("space.json");
	let saved = std::fs::read_to_string(&file).unwrap();
	let note = format!(",\n\t\t\t\"listFrom\": \"{hw}\"");
	assert!(saved.contains(&note), "{saved}");
	gs_base::fsx::write_atomic(&file, saved.replace(&note, "").as_bytes(), None).unwrap();
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": null })).unwrap();
	assert!(numbers_of(&store, &id, &hw).is_empty());
	assert_eq!(store.get_space(&id).unwrap()["files"][0]["problems"].items().len(), 2);
}

#[test]
fn a_removed_assignment_file_leaves_its_deadline_with_no_problems() {
	let (store, _, _) = store();
	let (id, hw) = homework_space(&store);
	store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", false)])).unwrap();
	let other = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 2", "date": "2026-12-02" })).unwrap();
	let other = other["id"].as_str().unwrap();
	store.save_problems(&id, ListOwner::Deadline(other), &list(&[("2", true)])).unwrap();
	store.update_deadline(&id, other, &json!({ "assignmentFileId": "f1" })).unwrap();
	assert_eq!(numbers_of(&store, &id, other), ["1"]);
	let kept = store.get_space(&id).unwrap()["files"][1].clone();
	store.save_files(&id, vec![kept], &[]).unwrap();
	assert!(numbers_of(&store, &id, &hw).is_empty());
	assert!(store.get_space(&id).unwrap()["deadlines"][0].get("assignmentFileId").is_none());
	assert_eq!(numbers_of(&store, &id, other), ["2+"], "its own list shows again once the file leaves");
}

#[test]
fn a_pasted_list_comes_back_to_its_homework_when_the_file_leaves() {
	let (store, _, _) = store();
	let (id, hw) = pasted_list_on_f1(&store);
	store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", true)])).unwrap();
	let files = store.get_space(&id).unwrap()["files"].items().to_vec();
	store.save_files(&id, files.clone(), &[]).unwrap();
	assert!(store.get_space(&id).unwrap()["deadlines"][0].get("problems").is_none(), "the file is still there, so it keeps the list");
	store.save_files(&id, files[1..].to_vec(), &[]).unwrap();
	assert_eq!(numbers_of(&store, &id, &hw), ["1+", "2+"], "with the problem solved while the file was there");
}

#[test]
fn a_deadline_goes_back_only_while_it_is_as_it_was_left() {
	let (store, _, _) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let before = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
	let final_id = before["id"].as_str().unwrap().to_owned();
	let after = store.update_deadline(&id, &final_id, &json!({ "date": "2026-12-03" })).unwrap();
	assert!(!store.restore_deadline(&id, &final_id, &before, Some(&before), None).unwrap(), "it is not as the check left it");
	assert!(store.restore_deadline(&id, &final_id, &after, Some(&before), None).unwrap());
	assert_eq!(store.get_space(&id).unwrap()["deadlines"][0], before);
	assert!(store.restore_deadline(&id, &final_id, &before, None, None).unwrap());
	assert!(store.get_space(&id).unwrap()["deadlines"].items().is_empty());
	assert!(!store.restore_deadline(&id, &final_id, &before, None, None).unwrap(), "gone");
}

#[test]
fn saving_files_is_quiet_and_removed_files_pile_up() {
	let (store, events, _) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let mut rx = events.subscribe();
	let file = json!({ "id": "f1", "origin": "copied", "name": "a.pdf", "path": "p", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "t" });
	let gone = json!({ "id": "f0", "name": "old.pdf", "at": time::iso_now() });
	let saved = store.save_files(&id, vec![file], &[gone]).unwrap();
	assert!(rx.try_recv().is_err());
	assert_eq!(store.get_space(&id).unwrap()["files"], saved["files"]);
	assert_eq!(store.get_space(&id).unwrap()["removedFiles"].as_arr().unwrap().len(), 1);
	assert_eq!(store.files_dir(&id).unwrap().file_name().unwrap(), "files");
}

#[test]
fn a_file_moved_from_a_sheet_stays_remembered_when_it_goes() {
	let (store, _, _) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let moved = json!({ "id": "f1", "origin": "copied", "name": "Midterm cheat sheet.pdf", "path": "f1/Midterm cheat sheet.pdf", "kind": "info", "contentFp": "", "status": "pending", "addedAt": "t", "fromSheet": format!("{id}/ddl_mid") });
	store.save_files(&id, vec![moved.clone()], &[]).unwrap();
	store.save_files(&id, vec![moved], &[]).unwrap();
	store.save_files(&id, vec![], &[]).unwrap();
	assert_eq!(store.get_space(&id).unwrap()["movedSheets"], json!([format!("{id}/ddl_mid")]), "once, and kept after the file goes");
}

#[test]
fn a_newer_or_broken_record_reads_as_absent() {
	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let file = root.join(&id).join("space.json");
	let text = std::fs::read_to_string(&file).unwrap();
	fsx::write_text_atomic(&file, &text.replace("\"version\": 13", "\"version\": 14")).unwrap();
	assert!(store.get_space(&id).is_none());
	fsx::write_text_atomic(&file, "{ nope").unwrap();
	assert!(store.get_space(&id).is_none() && store.list_spaces().is_empty());
}

#[test]
fn new_spaces_take_the_least_worn_color_and_a_color_can_change() {
	let (store, _, _) = store();
	let colors: Vec<Json> = (0..3).map(|i| store.create_space(&json!({ "name": format!("S{i}") })).unwrap()["color"].clone()).collect();
	assert_eq!(colors, [Json::from(1), Json::from(2), Json::from(3)]);
	let first = store.list_space_records().into_iter().find(|r| r["color"] == Json::from(1)).unwrap();
	let id = first["id"].as_str().unwrap();
	assert_eq!(store.update_space(id, &json!({ "color": 3 })).unwrap()["color"], Json::from(3));
	assert_eq!(store.create_space(&json!({ "name": "S3" })).unwrap()["color"], Json::from(1));
}

#[test]
fn a_free_color_wears_the_nearest_of_the_eight_and_a_pick_of_the_eight_removes_it() {
	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "Free" })).unwrap()["id"].as_str().unwrap().to_owned();
	// A blue hue (264) sits nearest Blue, the first color.
	let set = store.update_space(&id, &json!({ "color": 5, "tint": { "hue": 264.04, "chroma": 0.2, "lightness": 0.5 } })).unwrap();
	assert_eq!((set["color"].clone(), gs_json::stringify(&set["tint"])), (Json::from(1), r#"{"hue":264,"chroma":0.2,"lightness":0.5}"#.to_owned()));
	assert_eq!(gs_json::stringify(&store.list_spaces()[0]["tint"]), r#"{"hue":264,"chroma":0.2,"lightness":0.5}"#);
	let saved = std::fs::read_to_string(root.join(&id).join("space.json")).unwrap();
	assert!(saved.contains("\"version\": 13") && saved.contains("\"tint\": {"), "no version bump: {saved}");
	// A bad free color is refused and nothing is written.
	assert!(store.update_space(&id, &json!({ "tint": { "hue": 10, "chroma": 0.5, "lightness": 0.5 } })).is_err());
	assert_eq!(std::fs::read_to_string(root.join(&id).join("space.json")).unwrap(), saved);
	// Another field leaves it; a pick of the eight takes it away; so does null.
	assert!(store.update_space(&id, &json!({ "name": "Free 2" })).unwrap().get("tint").is_some());
	let picked = store.update_space(&id, &json!({ "color": 6 })).unwrap();
	assert!(picked.get("tint").is_none() && picked["color"] == Json::from(6));
	store.update_space(&id, &json!({ "tint": { "hue": 30, "chroma": 0.1, "lightness": 0.7 } })).unwrap();
	let cleared = store.update_space(&id, &json!({ "tint": null })).unwrap();
	assert!(cleared.get("tint").is_none() && cleared["color"] == Json::from(4));
}

#[test]
fn an_old_prep_survives_every_write_until_the_upgrade_drops_it() {
	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].as_str().unwrap().to_owned();
	let file = root.join(&id).join("space.json");
	let saved = std::fs::read_to_string(&file).unwrap().replace("\t\"color\": 1,", "\t\"color\": 1,\n\t\"prep\": { \"goal\": \"Larkspur onsite\", \"date\": \"2026-11-24\" },");
	fsx::write_text_atomic(&file, &saved).unwrap();
	store.update_space(&id, &json!({ "name": "Larkspur" })).unwrap();
	store.add_deadline(&id, &json!({ "kind": "exam", "name": "Quiz", "date": "2026-11-20" })).unwrap();
	assert_eq!(store.get_space(&id).unwrap()["prep"], json!({ "goal": "Larkspur onsite", "date": "2026-11-24" }));
	assert!(store.list_spaces()[0].get("prep").is_none(), "the list never shows it");
	let done = store
		.rewrite_space(&id, |r| {
			let mut next = r.clone();
			next.as_obj_mut().unwrap().remove("prep");
			next
		})
		.unwrap();
	assert!(done.get("prep").is_none() && store.get_space(&id).unwrap().get("prep").is_none());
}

#[test]
fn the_waiting_deadline_of_an_old_prep_becomes_the_deadline_added_with_its_id() {
	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].as_str().unwrap().to_owned();
	let f = json!({ "id": "f_guide", "origin": "copied", "name": "Study guide.md", "path": "f_guide/Study guide.md", "kind": "study", "contentFp": "", "status": "pending", "addedAt": "t" });
	store
		.rewrite_space(&id, |r| {
			let mut next = r.clone();
			next.as_obj_mut().unwrap().insert("files", json!([f]));
			next.as_obj_mut().unwrap().insert("waitingDeadline", json!({ "id": "ddl_waiting", "name": "Larkspur onsite", "fileIds": ["f_guide"] }));
			next
		})
		.unwrap();
	assert!(std::fs::read_to_string(root.join(&id).join("space.json")).unwrap().contains("\"waitingDeadline\": {"));
	let other = store.add_deadline(&id, &json!({ "id": "ddl_other", "kind": "quiz", "name": "Quiz", "date": "2026-11-20" })).unwrap();
	assert_ne!(other["id"], json!("ddl_other"), "only the waiting deadline's id is taken");
	assert!(store.get_space(&id).unwrap()["waitingDeadline"].truthy());
	let added = store.add_deadline(&id, &json!({ "id": "ddl_waiting", "kind": "interview", "name": "Larkspur onsite", "date": "2026-11-24", "time": "14:00" })).unwrap();
	assert_eq!(stringify(&added), r#"{"id":"ddl_waiting","kind":"interview","name":"Larkspur onsite","date":"2026-11-24","time":"14:00","fileIds":["f_guide"],"done":false}"#);
	assert!(store.get_space(&id).unwrap().get("waitingDeadline").is_none(), "cleared in the same write");
}

#[test]
fn a_record_without_a_color_is_given_one_and_saved_at_once() {
	let (store, events, root) = store();
	let mut rx = events.subscribe();
	let colored = old_record("cls_e1");
	fsx::write_text_atomic(&root.join("cls_e1").join("space.json"), &colored).unwrap();
	fsx::write_text_atomic(&root.join("cls_e2").join("class.json"), &old_record("cls_e2").replace("\t\"color\": 1,\n", "")).unwrap();
	let record = store.get_space("cls_e2").unwrap();
	assert_eq!((record["color"].clone(), record["version"].clone()), (Json::from(2), Json::from(13)));
	let saved = std::fs::read_to_string(root.join("cls_e2").join("space.json")).unwrap();
	assert!(saved.contains("\"closed\": true,\n\t\"files\": [],\n\t\"color\": 2,\n\t\"version\": 13\n}"));
	assert!(!root.join("cls_e2").join("class.json").exists());
	assert!(rx.try_recv().is_err(), "a read is quiet");
	// The colored one is only read.
	assert_eq!(std::fs::read_to_string(root.join("cls_e1").join("space.json")).unwrap(), colored);
}

#[test]
fn a_color_is_saved_only_when_the_spaces_lock_is_free_and_two_picks_never_meet() {
	let dir = std::env::temp_dir().join(format!("gs-store-colors-{}", ids::uuid()));
	let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
	let locks = Locks::new();
	let store = std::sync::Arc::new(SpaceStore::new(&paths, &Events::new(), &locks));
	let uncolored = |id: &str| fsx::write_text_atomic(&paths.spaces.join(id).join("space.json"), &old_record(id).replace("\t\"color\": 1,\n", "")).unwrap();
	uncolored("cls_a");
	// A space delete holds the space's lock and waits for a lesson's, which this reader may hold.
	let held = locks.clone();
	let (taken, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
	let holder = std::thread::spawn(move || {
		let _guard = held.lock(LockKey::Space("cls_a"));
		taken.0.send(()).unwrap();
		release.1.recv().unwrap();
	});
	taken.1.recv().unwrap();
	assert_eq!(store.get_space("cls_a").unwrap()["color"], Json::from(1), "read without waiting");
	assert!(!std::fs::read_to_string(paths.spaces.join("cls_a").join("space.json")).unwrap().contains("color"));
	release.0.send(()).unwrap();
	holder.join().unwrap();
	store.get_space("cls_a").unwrap();
	assert!(std::fs::read_to_string(paths.spaces.join("cls_a").join("space.json")).unwrap().contains("\"color\": 1"));

	let ids: Vec<String> = (0..7).map(|i| format!("cls_b{i}")).collect();
	for id in &ids {
		uncolored(id);
	}
	let start = std::sync::Arc::new(std::sync::Barrier::new(ids.len()));
	let readers: Vec<_> = ids
		.iter()
		.map(|id| {
			let (store, start, id) = (store.clone(), start.clone(), id.clone());
			std::thread::spawn(move || {
				start.wait();
				store.get_space(&id).unwrap()["color"].as_f64().unwrap() as i64
			})
		})
		.collect();
	let mut colors: Vec<i64> = readers.into_iter().map(|r| r.join().unwrap()).collect();
	colors.sort_unstable();
	assert_eq!(colors, [2, 3, 4, 5, 6, 7, 8], "spaces colored at the same time each take their own");
}

fn study(id: &str, status: &str) -> Json {
	json!({ "id": id, "origin": "copied", "name": id, "path": id, "kind": "study", "contentFp": "x", "status": status, "addedAt": "t" })
}

#[test]
fn file_saves_and_new_deadlines_keep_the_round_of_work_and_close_forgets_an_ended_one() {
	let (store, events, _) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	store.save_files(&id, vec![study("f1", "pending")], &[]).unwrap();
	let deadline = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
	let open = store.get_space(&id).unwrap()["lastWork"].clone();
	assert_eq!(open["deadlineIds"], json!([deadline["id"].clone()]));
	let mut rx = events.subscribe();
	assert!(!store.close_work(&id).unwrap(), "a round still going stays");
	let ended = store.save_files(&id, vec![study("f1", "ready")], &[]).unwrap();
	assert_eq!(ended["lastWork"]["fileIds"], json!(["f1"]));
	assert!(ended["lastWork"]["endedAt"].as_str().is_some());
	assert!(rx.try_recv().is_err());
	assert!(store.close_work(&id).unwrap());
	assert!(rx.try_recv().is_ok());
	assert!(store.get_space(&id).unwrap().get("lastWork").is_none());
	assert!(!store.close_work(&id).unwrap() && !store.close_work("cls_nope").unwrap());
}

#[test]
fn a_delete_waits_for_a_graph_write_and_leaves_no_folder() {
	let (store, _events, root) = store();
	let made = store.create_space(&json!({ "name": "Algebra" })).unwrap();
	let id = made["id"].as_str().unwrap().to_owned();
	let graph = store.graph_dir(&id).unwrap();
	let (locks, space_id) = (store.locks.clone(), id.clone());
	let (started, wait) = std::sync::mpsc::channel();
	let writer = std::thread::spawn(move || {
		let _held = locks.lock(LockKey::Graph(Some(&space_id)));
		started.send(()).unwrap();
		std::thread::sleep(std::time::Duration::from_millis(100));
		std::fs::create_dir_all(&graph).unwrap();
		gs_base::fsx::write_text_atomic(&graph.join("sources.json"), "{}").unwrap();
	});
	wait.recv().unwrap();
	assert_eq!(store.delete_space(&id), Ok(true));
	writer.join().unwrap();
	assert!(!root.join(&id).exists());
}

#[cfg(unix)]
#[test]
fn a_space_whose_delete_fails_keeps_all_its_files() {
	use std::os::unix::fs::PermissionsExt;

	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	let copy = store.files_dir(&id).unwrap().join("f_1").join("week1.md");
	fsx::write_text_atomic(&copy, "# Week 1").unwrap();

	std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
	let failed = store.delete_space(&id);
	std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
	assert!(failed.is_err());
	assert!(copy.is_file(), "a delete that failed removed the learner's copy");
	assert!(store.get_space(&id).is_some());

	assert_eq!(store.delete_space(&id), Ok(true));
	assert!(std::fs::read_dir(&root).unwrap().next().is_none(), "a deleted space left something behind");
}

#[test]
fn a_space_set_aside_is_an_unfinished_delete_until_its_folder_goes() {
	let (store, _, root) = store();
	let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
	std::fs::create_dir_all(root.join("deleted-notes")).unwrap();
	assert!(store.unfinished_deletes().is_empty(), "a folder that is no deleted space reads as one");

	assert_eq!(store.set_space_aside(&id), Ok(true));
	assert!(store.get_space(&id).is_none() && store.list_spaces().is_empty());
	assert_eq!(store.unfinished_deletes(), std::slice::from_ref(&id));
	store.remove_set_aside(&id);
	assert!(store.unfinished_deletes().is_empty());
	assert_eq!(names(&root), ["deleted-notes"]);
}

/// A record in the shape it had before the renames (class.json, `archived`), with a color so reading
/// it writes nothing.
fn old_record(id: &str) -> String {
	format!("{{\n\t\"id\": \"{id}\",\n\t\"name\": \"Old\",\n\t\"description\": \"\",\n\t\"createdAt\": \"2026-01-01T00:00:00.000Z\",\n\t\"updatedAt\": \"2026-01-01T00:00:00.000Z\",\n\t\"archived\": true,\n\t\"files\": [],\n\t\"color\": 1,\n\t\"version\": 7\n}}")
}

fn lab(name: &str) -> (PathBuf, SpaceStore) {
	let dir = std::env::temp_dir().join(format!("gs-store-{name}-{}", ids::uuid()));
	let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
	let store = SpaceStore::new(&paths, &Events::new(), &Locks::new());
	(dir, store)
}

fn names(dir: &Path) -> Vec<String> {
	let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
	names.sort();
	names
}

#[test]
fn an_old_data_folder_moves_whole_on_first_use() {
	let (data, store) = lab("old-folder");
	let old = data.join("classes");
	fsx::write_text_atomic(&old.join("cls_a1").join("class.json"), &old_record("cls_a1")).unwrap();
	fsx::write_text_atomic(&old.join("cls_a1").join("files").join("notes.md"), "x").unwrap();
	assert!(old.exists(), "nothing moves before the store is used");
	let space = store.get_space("cls_a1").unwrap();
	assert_eq!(space["name"], Json::from("Old"));
	assert!(!old.exists());
	assert_eq!(names(&data.join("spaces").join("cls_a1")), ["class.json", "files"]);
}

#[test]
fn the_old_record_file_is_read_until_the_next_write() {
	let (data, store) = lab("old-record");
	let dir = data.join("spaces").join("cls_b1");
	fsx::write_text_atomic(&dir.join("class.json"), &old_record("cls_b1")).unwrap();
	assert_eq!(store.list_spaces().len(), 1);
	assert_eq!(names(&dir), ["class.json"]);
	store.update_space("cls_b1", &json!({ "name": "New" })).unwrap();
	assert_eq!(names(&dir), ["space.json"]);
	let saved = std::fs::read_to_string(dir.join("space.json")).unwrap();
	assert!(saved.contains("\"name\": \"New\"") && saved.ends_with("\"version\": 13\n}"));
	// space.json wins over a class.json left beside it.
	fsx::write_text_atomic(&dir.join("class.json"), &old_record("cls_b1")).unwrap();
	assert_eq!(store.get_space("cls_b1").unwrap()["name"], Json::from("New"));
}

#[test]
fn a_half_moved_folder_moves_entry_by_entry_and_keeps_both_names() {
	let (data, store) = lab("half-moved");
	let (old, new) = (data.join("classes"), data.join("spaces"));
	fsx::write_text_atomic(&old.join("cls_c1").join("class.json"), &old_record("cls_c1")).unwrap();
	fsx::write_text_atomic(&old.join("cls_c2").join("class.json"), &old_record("cls_c2")).unwrap();
	fsx::write_text_atomic(&new.join("cls_c2").join("space.json"), &old_record("cls_c2").replace("Old", "Kept")).unwrap();
	fsx::write_text_atomic(&old.join(".DS_Store"), "finder").unwrap();
	fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
	assert_eq!(store.list_spaces().len(), 2);
	// The same-named entry stays in data/classes, so the folder does too; Finder's file goes.
	assert_eq!(names(&old), ["cls_c2"]);
	assert_eq!(names(&new), [".DS_Store", "cls_c1", "cls_c2"]);
	assert_eq!(store.get_space("cls_c2").unwrap()["name"], Json::from("Kept"));
}

#[test]
fn a_half_moved_folder_goes_once_everything_moved() {
	let (data, store) = lab("half-moved-empty");
	let (old, new) = (data.join("classes"), data.join("spaces"));
	fsx::write_text_atomic(&old.join("cls_d1").join("class.json"), &old_record("cls_d1")).unwrap();
	fsx::write_text_atomic(&old.join(".DS_Store"), "finder").unwrap();
	fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
	std::fs::create_dir_all(new.join("spc_made_first")).unwrap();
	assert_eq!(store.get_space("cls_d1").unwrap()["id"], Json::from("cls_d1"));
	assert!(!old.exists());
	assert_eq!(names(&new), [".DS_Store", "cls_d1", "spc_made_first"]);
}

#[test]
fn a_finder_folder_on_both_sides_stays_as_an_entry() {
	let (data, store) = lab("finder-dir");
	let (old, new) = (data.join("classes"), data.join("spaces"));
	std::fs::create_dir_all(old.join(".DS_Store")).unwrap();
	fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
	assert!(store.list_spaces().is_empty());
	assert_eq!(names(&old), [".DS_Store"]);
}

#[test]
fn space_cache_invalidates_on_same_size_write_and_prunes_expired_removed_files() {
	let (store, _, _) = store();
	let id = store.create_space(&json!({ "name": "Alpha" })).unwrap()["id"].as_str().unwrap().to_owned();
	let now_iso = time::iso_now();
	store.save_files(&id, vec![], &[json!({ "id": "f1", "name": "Old.pdf", "at": now_iso })]).unwrap();
	// Prime cache and verify removedFiles is present.
	let cached = store.get_space(&id).unwrap();
	assert_eq!(cached["removedFiles"].items().len(), 1);
	// Same-length rename invalidates cache immediately.
	store.update_space(&id, &json!({ "name": "Brava" })).unwrap();
	assert_eq!(store.get_space(&id).unwrap()["name"], Json::from("Brava"));
	// Past the 14-day window, cache hits prune removedFiles without shifting the global clock.
	let pruned = prune_removed_files(&cached, clock::now_ms() + 15 * 86_400_000);
	assert!(pruned.get("removedFiles").is_none());
}

#[test]
fn the_list_says_where_a_new_space_fits_only_while_the_offer_stands() {
	let (store, _, _) = store();
	let target = store.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].as_str().unwrap().to_owned();
	let new = store.create_space(&json!({ "name": "Induction proofs" })).unwrap()["id"].as_str().unwrap().to_owned();
	let listed = |store: &SpaceStore| store.list_spaces().into_iter().find(|line| line["id"].as_str() == Some(&new)).unwrap().get("fits").cloned();
	assert_eq!(listed(&store), None);
	store.update_space(&new, &json!({ "fits": target })).unwrap();
	assert_eq!(listed(&store), Some(Json::from(target.as_str())));
	store.update_space(&target, &json!({ "closed": true })).unwrap();
	assert_eq!(listed(&store), None, "a closed space is still offered");
	store.update_space(&target, &json!({ "closed": false })).unwrap();
	assert_eq!(listed(&store), Some(Json::from(target.as_str())));
	assert!(store.delete_space(&target).unwrap());
	assert_eq!(listed(&store), None, "a deleted space is still offered");
}
