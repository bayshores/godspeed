//! How a space looks to an agent: summary, file counts, topics, deadlines and lessons.

use gs_base::clock;
use gs_core::contracts::space::Replies;
use gs_core::messages::native_messages::format_space_files;
use gs_core::spaces::file_state::FileStatus;
use gs_engine::turn::tool_execute::TextSize;
use gs_json::{Json, Obj, json};

use crate::App;
use crate::spaces::files::file_in;
use crate::spaces::gaps::open_gap_of;
use crate::spaces::space_card::{space_file_path, space_topics};
use super::{SpaceActions, given, local_now};

/// A path as `read_space` shows it: each topic's name, standing and the topics it builds on by
/// name, and what the next one covers.
pub(super) fn path_view(path: &Json) -> Json {
	let topics = path["topics"].items();
	let name_of = |id: &Json| topics.iter().find(|t| t["id"] == *id).map(|t| t["name"].clone());
	let names: Vec<Json> = topics
		.iter()
		.map(|t| {
			let mut o = Obj::new();
			o.insert("name", t["name"].clone());
			o.insert("status", t["status"].clone());
			let after: Vec<Json> = t["after"].items().iter().filter_map(name_of).collect();
			if !after.is_empty() {
				o.insert("after", after);
			}
			Json::Obj(o)
		})
		.collect();
	let next = topics.iter().find(|t| t["id"] == path["nextId"]).map_or(Json::Null, |t| json!({ "name": t["name"], "covers": t["covers"] }));
	json!({ "goal": path["goal"], "topics": names, "next": next })
}

/// The file's `keys`, and its error when it has one.
fn file_fields(f: &Json, keys: &[&str]) -> Obj {
	let mut entry = Obj::new();
	for key in keys {
		entry.insert(*key, f[*key].clone());
	}
	if f["error"].truthy() {
		entry.insert("error", f["error"].clone());
	}
	entry
}

/// One file of the full list.
fn file_entry(app: &App, record: &Json, sizes: &Obj, f: &Json) -> Json {
	let mut entry = file_fields(f, &["id", "name", "kind", "status"]);
	// A .tex names the PDF built from it, so the teacher finds the source to edit.
	entry.insert_present("pdfId", f.get("pdfId"));
	// Where the agent built the file, and the lesson it was for.
	entry.insert_present("madeFrom", f.get("madeFrom"));
	entry.insert_present("lessonId", f.get("lessonId"));
	if let Some(size) = sizes.get(f["id"].str_or_empty()).filter(|s| s.truthy()) {
		entry.insert("size", size.clone());
	}
	entry.insert("path", space_file_path(app, record, f).map_or(Json::Null, Json::from));
	Json::Obj(entry)
}

/// The space's deadlines: open deadlines carry their covered files and assignment sheet by id and
/// name, while done deadlines keep only id, name, date, done, and counts for their file lists so
/// old exams do not bloat `read_space`.
fn deadline_entries(record: &Json) -> Vec<Json> {
	let named = |ids: &Json| -> Vec<Json> {
		ids.as_arr()
			.into_iter()
			.flatten()
			.map(|id| {
				let name = id.as_str().and_then(|i| file_in(record, i)).map(|f| &f["name"]).filter(|n| !n.is_null()).unwrap_or(id);
				json!({ "id": id, "name": name })
			})
			.collect()
	};
	record["deadlines"]
		.as_arr()
		.into_iter()
		.flatten()
		.map(|d| {
			if d["done"].truthy() {
				let mut entry = Obj::new();
				for key in ["id", "name", "date"] {
					entry.insert(key, d[key].clone());
				}
				entry.insert("done", Json::Bool(true));
				entry.insert("files", d["fileIds"].items().len());
				let left_out = d["leftOutIds"].items().len();
				if left_out > 0 {
					entry.insert("leftOut", left_out);
				}
				return Json::Obj(entry);
			}
			let mut entry = Obj::new();
			for key in ["id", "kind", "name", "date"] {
				entry.insert(key, d[key].clone());
			}
			if given(d, "time") {
				entry.insert("time", d["time"].clone());
			}
			entry.insert("done", d["done"].clone());
			entry.insert("files", named(&d["fileIds"]));
			if d["leftOutIds"].truthy() {
				entry.insert("leftOut", named(&d["leftOutIds"]));
			}
			if d["source"].truthy() {
				entry.insert("source", d["source"].clone());
			}
			if d["aboutFileId"].truthy() {
				entry.insert("about", named(&json!([d["aboutFileId"]]))[0].clone());
			}
			if d["assignmentFileId"].truthy() {
				entry.insert("assignment", named(&json!([d["assignmentFileId"]]))[0].clone());
			}
			Json::Obj(entry)
		})
		.collect()
}

impl SpaceActions {
	/// A space as agents see it: summary, file counts by status (and the files that could not be
	/// read, or the compact shared file list with `with_files` / `name_filter`), the graph's
	/// topics, deadlines and lessons. Err when the space's graph cannot be read.
	pub(super) fn space_view(&self, space_id: &str, with_files: bool, name_filter: Option<&str>) -> Result<Option<Json>, String> {
		let app = &self.app;
		let Some(record) = app.stores.spaces.get_space(space_id) else { return Ok(None) };
		let files = record["files"].items();
		let sizes = if with_files { app.search.file_extents(space_id) } else { Obj::new() };
		let mut counts = Obj::new();
		for f in files {
			let status = f["status"].str_or_empty();
			let n = counts.get(status).and_then(Json::as_f64).unwrap_or(0.0);
			counts.insert(status, n + 1.0);
		}
		let or_null = |key: &str| if record[key].is_null() { Json::Null } else { record[key].clone() };
		let mut view = Obj::new();
		view.insert("id", record["id"].clone());
		view.insert("name", record["name"].clone());
		view.insert("description", record["description"].clone());
		view.insert("signature", or_null("signature"));
		view.insert("icon", or_null("icon"));
		view.insert("closed", record["closed"].clone());
		view.insert("replies", Replies::of(&record).as_str());
		view.insert("linkedFolder", or_null("linkedFolder"));
		view.insert("fileCounts", counts);
		if let Some(name) = record["waitingDeadline"]["name"].as_str() {
			view.insert("waitingDeadline", format!("{name}: an interview with no date yet. The next interview you add becomes it."));
		}
		if let Some(gap) = open_gap_of(app, &record, clock::now_ms()) {
			view.insert("outOfDate", gap.agent_line);
		}
		if !with_files {
			let failed = files.iter().filter(|f| matches!(FileStatus::of(f), Some(FileStatus::Failed | FileStatus::NeedsWhisper)));
			view.insert("failedFiles", failed.map(|f| Json::Obj(file_fields(f, &["id", "name", "status"]))).collect::<Vec<Json>>());
		}
		view.insert("topics", space_topics(app, space_id)?);
		view.insert("today", local_now());
		view.insert("deadlines", deadline_entries(&record));
		let lessons: Vec<Json> = app
			.stores
			.chats
			.list_space_chats(space_id)
			.iter()
			.map(|c| {
				let mut entry = Obj::new();
				for key in ["id", "title", "kind", "updatedAt"] {
					entry.insert_present(key, c.get(key));
				}
				Json::Obj(entry)
			})
			.collect();
		view.insert("lessons", lessons);
		if with_files {
			let listed: Vec<Json> = files.iter().map(|f| file_entry(app, &record, &sizes, f)).collect();
			view.insert("files", format_space_files(&listed, record["linkedFolder"].as_str(), name_filter));
		}
		Ok(Some(Json::Obj(view)))
	}
}

/// Keeps `view`'s serialized JSON within one tool answer by trimming only trailing lines of
/// `view["files"]` when present, so `topics`, `today`, `deadlines`, `lessons`, and `path`
/// stay intact and the returned JSON remains valid.
pub(super) fn fit_files_in_view(view: &mut Json) {
	let size = |value: &Json| TextSize::of(&gs_json::stringify(value));
	if size(view).fits(TextSize::ANSWER) {
		return;
	}
	let Some(files) = view["files"].as_str().map(str::to_owned) else { return };
	let Some(obj) = view.as_obj_mut() else { return };
	obj.insert("files", "");
	let base = size(&Json::Obj(obj.clone()));
	let inside = |text: &str| size(&Json::from(text)).less(TextSize::of("\"\""));
	let lines: Vec<&str> = files.split('\n').collect();
	let total = lines.len();
	let notice = format!("\n\n[Showing part of {total} lines to fit one answer. Pass name to filter space files.]");
	let room = TextSize::ANSWER.less(base + inside(&notice));
	let mut kept: Vec<&str> = Vec::new();
	let mut used = TextSize::default();
	for line in &lines {
		used = used + inside(line) + if kept.is_empty() { TextSize::default() } else { inside("\n") };
		if !used.fits(room) {
			break;
		}
		kept.push(line);
	}
	let trimmed = if kept.is_empty() { notice.trim_start().to_owned() } else { format!("{}{notice}", kept.join("\n")) };
	obj.insert("files", trimmed);
}

#[cfg(test)]
mod tests {
	use std::path::Path;
	use std::sync::Arc;

	use gs_core::spaces::today_note::local_day;
	use gs_core::study::deadline_plan::add_days;

	use super::super::tests::{actions, value};
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::gaps::answer_gap;

	#[test]
	fn the_teacher_is_told_what_looks_missing_until_the_learner_waves_it_off() {
		let app = test_app(&scratch_dir("space-view-out-of-date"));
		let today = local_day(clock::now_ms());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		for (kind, name, days) in [("homework", "HW2", 5), ("exam", "Test 2", 2)] {
			app.stores.spaces.add_deadline(&space_id, &json!({ "kind": kind, "name": name, "date": add_days(&today, -days) })).unwrap();
		}
		let line = format!("No deadline on record after Test 2 ({}).", gs_core::spaces::today_note::day_label(&add_days(&today, -2)));
		let read = || value(actions(&app).read_space(&json!({ "space_id": space_id }))).0;
		assert_eq!(read()["outOfDate"], json!(line));
		answer_gap(&app, &space_id, &format!("{space_id}:{}:recent", read()["deadlines"][1]["id"].str_or_empty())).unwrap();
		assert!(read().get("outOfDate").is_none());
	}

	#[test]
	fn done_deadlines_drop_file_lists_to_counts_and_files_list_supports_name_filter_and_ids() {
		let root = scratch_dir("space-view-compact");
		let app = test_app(&root);
		let folder = root.join("course");
		std::fs::create_dir_all(&folder).unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let mut files: Vec<Json> = (0..249)
			.map(|i| json!({ "id": format!("f_{i}"), "origin": "linked", "name": format!("Lecture {i}.pdf"), "path": format!("Lectures/Lecture {i}.pdf"), "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" }))
			.collect();
		files.push(json!({ "id": "f_hw7", "origin": "linked", "name": "HW7_F26.pdf", "path": "Homework/HW7_F26.pdf", "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" }));
		app.stores.spaces
			.rewrite_space(&space_id, |r| {
				let mut next = r.clone();
				let obj = next.as_obj_mut().unwrap();
				obj.insert("linkedFolder", folder.to_string_lossy().into_owned());
				obj.insert("files", files.clone());
				next
			})
			.unwrap();
		let covered: Vec<String> = (0..60).map(|i| format!("f_{i}")).collect();
		let left_out: Vec<String> = (60..120).map(|i| format!("f_{i}")).collect();
		app.stores.spaces
			.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Midterm 1", "date": "2026-10-15", "time": "14:00", "done": true, "fileIds": covered, "leftOutIds": left_out, "source": "Syllabus.pdf" }))
			.unwrap();
		app.stores.spaces
			.add_deadline(&space_id, &json!({ "kind": "homework", "name": "HW 7", "date": "2099-11-20", "done": false, "fileIds": ["f_hw7"] }))
			.unwrap();

		let (view, _) = value(actions(&app).read_space(&json!({ "space_id": space_id })));
		let done = &view["deadlines"][0];
		assert_eq!(done["name"], json!("Midterm 1"));
		assert_eq!(done["date"], json!("2026-10-15"));
		assert_eq!(done["done"], json!(true));
		assert_eq!(done["files"], json!(60), "done deadline carries a count, not a file array");
		assert_eq!(done["leftOut"], json!(60), "done deadline carries a count, not a leftOut array");
		assert!(done.get("kind").is_none() && done.get("time").is_none() && done.get("source").is_none(), "done deadline drops extra fields: {done:?}");
		assert!(view["deadlines"][1]["files"].as_arr().is_some(), "open deadline keeps its file list");

		let (filtered, _) = value(actions(&app).read_space(&json!({ "space_id": space_id, "name": "hw7" })));
		let text = filtered["files"].str_or_empty();
		assert!(text.contains("f_hw7") && text.contains("HW7_F26.pdf") && text.contains("Homework/HW7_F26.pdf"), "{text}");
		assert!(!text.contains("Lecture 0.pdf"), "{text}");
		assert!(TextSize::of(&gs_json::stringify(&filtered)).fits(TextSize::ANSWER));

		// Explicit `files: false` with `name` still lists matching files because `name` implies `files: true`.
		let (explicit_false, _) = value(actions(&app).read_space(&json!({ "space_id": space_id, "files": false, "name": "hw7" })));
		assert_eq!(explicit_false["files"], filtered["files"]);
	}

	#[test]
	fn an_open_deadline_names_its_assignment_sheet() {
		let app = test_app(&scratch_dir("space-view-sheet"));
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let sheet = json!({ "id": "f_sheet", "origin": "copied", "name": "final_version2.pdf", "path": "f_sheet/final_version2.pdf", "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" });
		app.stores.spaces
			.rewrite_space(&space_id, |r| {
				let mut next = r.clone();
				next.as_obj_mut().unwrap().insert("files", json!([sheet]));
				next
			})
			.unwrap();
		for deadline in [
			json!({ "kind": "homework", "name": "HW 6", "date": "2099-11-20", "fileIds": [], "assignmentFileId": "f_sheet" }),
			json!({ "kind": "homework", "name": "HW 7", "date": "2099-11-27", "fileIds": [] }),
		] {
			app.stores.spaces.add_deadline(&space_id, &deadline).unwrap();
		}

		let (view, _) = value(actions(&app).read_space(&json!({ "space_id": space_id })));
		assert_eq!(view["deadlines"][0]["assignment"], json!({ "id": "f_sheet", "name": "final_version2.pdf" }));
		assert!(view["deadlines"][1].get("assignment").is_none(), "{:?}", view["deadlines"][1]);
	}

	/// A space with 500 files deep in its linked folder, each named after `word`.
	fn space_of_500_files(app: &Arc<App>, root: &Path, word: &str) -> String {
		let folder = root.join("course");
		std::fs::create_dir_all(&folder).unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let deep = "nested/".repeat(25);
		let files: Vec<Json> = (0..500)
			.map(|i| json!({ "id": format!("f_{i}"), "origin": "linked", "name": format!("{word}_{i:03}.pdf"), "path": format!("{deep}{word}_{i:03}.pdf"), "kind": "study", "contentFp": "", "status": "ready", "addedAt": "t" }))
			.collect();
		app.stores.spaces
			.rewrite_space(&space_id, |r| {
				let mut next = r.clone();
				let obj = next.as_obj_mut().unwrap();
				obj.insert("linkedFolder", folder.to_string_lossy().into_owned());
				obj.insert("files", files.clone());
				next
			})
			.unwrap();
		space_id
	}

	#[test]
	fn a_long_list_of_japanese_file_names_is_cut_to_what_one_answer_holds() {
		let root = scratch_dir("space-view-japanese");
		let app = test_app(&root);
		let space_id = space_of_500_files(&app, &root, &"\u{5B66}".repeat(60));
		let (view, _) = value(actions(&app).read_space(&json!({ "space_id": space_id, "files": true })));
		let size = TextSize::of(&gs_json::stringify(&view));
		assert!(size.fits(TextSize::ANSWER) && size.bytes > 38_000, "{size:?}");
		assert!(view["files"].str_or_empty().contains("Pass name to filter space files."));
	}

	#[test]
	fn oversized_files_list_and_twenty_done_deadlines_keep_valid_json_and_metadata() {
		let root = scratch_dir("space-view-500");
		let app = test_app(&root);
		let space_id = space_of_500_files(&app, &root, "Lecture");
		let covered: Vec<String> = (0..40).map(|i| format!("f_{i}")).collect();
		for i in 0..20 {
			app.stores.spaces
				.add_deadline(&space_id, &json!({ "kind": "homework", "name": format!("Old HW {i}"), "date": "2026-09-01", "done": true, "fileIds": covered }))
				.unwrap();
		}
		for i in 1..=2 {
			app.stores.spaces
				.add_deadline(&space_id, &json!({ "kind": "exam", "name": format!("Active Exam {i}"), "date": "2099-12-01", "done": false, "fileIds": ["f_0"] }))
				.unwrap();
		}

		let (view, _) = value(actions(&app).read_space(&json!({ "space_id": space_id, "files": true })));
		let raw = gs_json::stringify(&view);
		assert!(TextSize::of(&raw).fits(TextSize::ANSWER), "{:?}", TextSize::of(&raw));
		let reparsed = gs_json::parse(&raw).expect("workspace read_space must remain valid JSON");
		assert!(reparsed["today"].truthy() && reparsed["topics"].as_arr().is_some() && reparsed["lessons"].as_arr().is_some());
		let deadlines = reparsed["deadlines"].as_arr().unwrap();
		assert_eq!(deadlines.len(), 22);
		assert!(deadlines[..20].iter().all(|d| d["done"] == json!(true) && d["files"] == json!(40)));
		assert!(deadlines[20..].iter().all(|d| d["done"] == json!(false) && d["files"].as_arr().is_some()));
		assert!(reparsed["files"].str_or_empty().contains("Pass name to filter space files."));
	}
}
