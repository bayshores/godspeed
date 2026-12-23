//! A lesson's problem list: a homework lesson's is its deadline's (`problem_list`), a lesson on
//! files has its first file's. The tools read and write it through the space store, and the lesson
//! page reads it and the files its Document panel shows.

use std::path::Path;
use std::sync::Arc;

use gs_agent::tools::homework::ProblemList;
use gs_base::locks::LockKey;
use gs_core::spaces::problem_list::{ListOwner, lesson_list_owner, problems_of};
use gs_core::contracts::chat::ChatKind;
use gs_core::contracts::space::display_name;
use gs_core::study::homework::merge_problems;
use gs_json::{Json, json};

use super::homework::{deadline_of, file_of};
use crate::App;
use crate::app::reading_pages::is_pdf;
use crate::spaces::space_card::space_file_path;
use crate::spaces::stat_sig;

/// Whose list a lesson works on.
#[derive(Clone)]
enum ListOf {
	Deadline(String),
	File(String),
}

impl ListOf {
	fn owner(&self) -> ListOwner<'_> {
		match self {
			ListOf::Deadline(id) => ListOwner::Deadline(id),
			ListOf::File(id) => ListOwner::File(id),
		}
	}

	/// The file the list is printed in: a deadline's assignment file, or the lesson's first file.
	fn file<'a>(&self, space: &'a Json) -> Option<&'a Json> {
		match self {
			ListOf::Deadline(id) => file_of(space, deadline_of(space, id)?),
			ListOf::File(id) => space["files"].items().iter().find(|f| f["id"].as_str() == Some(id.as_str())),
		}
	}
}

/// The lesson's space and whose list it works on (`lesson_list_owner`).
fn list_of(record: &Json) -> Option<(String, ListOf)> {
	let space_id = record["spaceId"].as_str().filter(|id| !id.is_empty())?.to_owned();
	let of = match lesson_list_owner(record)? {
		ListOwner::Deadline(id) => ListOf::Deadline(id.to_owned()),
		ListOwner::File(id) => ListOf::File(id.to_owned()),
	};
	Some((space_id, of))
}

/// The tools' view of a lesson's problem list; None for a lesson without one. A lesson whose first
/// file is not in its space (the lesson moved, or the file was removed) has none either: nothing
/// could be saved to the list. A homework lesson always has one, since it is taught with it.
pub(super) fn lesson_problem_list(app: &Arc<App>, record: &Json) -> Option<Arc<dyn ProblemList>> {
	let (space_id, of) = list_of(record)?;
	if matches!(of, ListOf::File(_)) {
		of.file(&app.stores.spaces.get_space(&space_id)?)?;
	}
	Some(Arc::new(SpaceProblems { app: app.clone(), space_id, of }))
}

/// What the lesson page shows of the list, `{ problems }`. None for a lesson without a list, or
/// once its space or deadline is gone.
pub fn problems_view(app: &App, record: &Json) -> Option<Json> {
	let (space_id, of) = list_of(record)?;
	let space = app.stores.spaces.get_space(&space_id)?;
	if let ListOf::Deadline(id) = &of {
		deadline_of(&space, id)?;
	}
	Some(json!({ "problems": problems_of(&space, of.owner()) }))
}

/// Whether the lesson works on a deadline of its space, so it can't move to another one, where it
/// could open no problem. One whose deadline is gone from its space, or in no space, can move.
pub fn stays_with_deadline(app: &App, record: &Json) -> bool {
	ChatKind::of(record) == ChatKind::Homework && problems_view(app, record).is_some()
}

/// What a lesson's Document panel shows, `{ documents, listFileId }`. `documents` are a homework
/// lesson's assignment file, or every file of a lesson on files still in its space. Each is `{ id,
/// name, path, pdf }`, `name` as lessons show it and `path` null when its folder is gone; a PDF
/// that can be read has `version`, another one once it is written over, and one that opens also
/// `aspects`, each page's width over its height. `listFileId` is the file the problem list is
/// printed in, null once it has left the space. Empty for any other lesson.
pub async fn documents_view(app: &App, record: &Json) -> Json {
	let empty = json!({ "documents": [], "listFileId": null });
	let Some((space_id, of)) = list_of(record) else { return empty };
	let Some(space) = app.stores.spaces.get_space(&space_id) else { return empty };
	let files: Vec<&Json> = match &of {
		ListOf::Deadline(_) => of.file(&space).into_iter().collect(),
		ListOf::File(_) => record["fileIds"].items().iter().filter_map(|id| space["files"].items().iter().find(|f| f["id"].as_str().is_some_and(|f| Some(f) == id.as_str()))).collect(),
	};
	let mut documents = Vec::new();
	for file in files {
		let name = file["name"].str_or_empty();
		let pdf = is_pdf(Path::new(name));
		let path = space_file_path(app, &space, file);
		let mut document = json!({ "id": file["id"], "name": display_name(name), "path": path.clone().map_or(Json::Null, Json::from), "pdf": pdf });
		if let (Some(path), true) = (&path, pdf) {
			// Read before the pages, so a write in between shows as another version at the next read.
			// A file with no version is not there to open either, and that failure is logged below.
			let version = stat_sig(Path::new(path)).ok();
			let aspects = page_aspects(app, path, version.as_deref()).await;
			if let (Some(version), Some(o)) = (version, document.as_obj_mut()) {
				o.insert("version", version);
			}
			match aspects {
				Ok(aspects) => {
					if let Some(o) = document.as_obj_mut() {
						o.insert("aspects", Json::Arr(aspects.iter().copied().map(Json::from).collect()));
					}
				}
				// The panel says it could not load this file; the reason is kept here.
				Err(err) => eprintln!("[lesson documents] couldn't open {path}: {err}"),
			}
		}
		documents.push(document);
	}
	json!({ "documents": documents, "listFileId": of.file(&space).map_or(Json::Null, |f| f["id"].clone()) })
}

/// A PDF's page shapes and the file's `version` they were read from.
pub(super) struct PageShapes {
	version: String,
	aspects: Arc<[f64]>,
}

/// Each page's width over its height in the PDF at `path`. The lesson asks often and a long book has
/// many pages to open, so they are read again only once the file has another `version`.
async fn page_aspects(app: &App, path: &str, version: Option<&str>) -> Result<Arc<[f64]>, String> {
	let held = app.turns.page_shapes.lock().get(path).filter(|held| Some(held.version.as_str()) == version).map(|held| held.aspects.clone());
	if let Some(aspects) = held {
		return Ok(aspects);
	}
	let file = Path::new(path);
	let aspects: Arc<[f64]> = match app.pdf.pdf_page_sizes(file).await {
		Ok(sizes) if !sizes.is_empty() => sizes.iter().map(|(width, height)| width / height).collect(),
		// One page that can't be read fails them all, so every page takes the first one's shape and
		// the other pages can still be read.
		sizes => {
			let shape = app.pdf.pdf_shape(file).await?;
			if let Err(err) = sizes {
				eprintln!("[lesson documents] couldn't read every page's size in {path}: {err}");
			}
			std::iter::repeat_n(shape.aspect, shape.page_count as usize).collect()
		}
	};
	if let Some(version) = version {
		app.turns.page_shapes.lock().insert(path.to_owned(), PageShapes { version: version.to_owned(), aspects: aspects.clone() });
	}
	Ok(aspects)
}

struct SpaceProblems {
	app: Arc<App>,
	space_id: String,
	of: ListOf,
}

impl SpaceProblems {
	/// Saves the problems; the error text when they could not be saved.
	fn save(&self, next: Vec<Json>) -> Option<String> {
		self.app.stores.spaces.save_problems(&self.space_id, self.of.owner(), &Json::Arr(next)).err().map(|err| err.to_string())
	}
}

impl ProblemList for SpaceProblems {
	fn problems(&self) -> Vec<Json> {
		self.app.stores.spaces.get_space(&self.space_id).map(|space| problems_of(&space, self.of.owner()).to_vec()).unwrap_or_default()
	}

	fn post(&self, posted: &[Json]) -> Option<String> {
		// Two lessons can share one list, so it is held from the read to the save.
		let _held = self.app.locks.lock(LockKey::Space(&self.space_id));
		self.save(merge_problems(&self.problems(), posted))
	}

	fn mark_done(&self, number: &str) {
		let _held = self.app.locks.lock(LockKey::Space(&self.space_id));
		let next = self
			.problems()
			.into_iter()
			.map(|mut p| {
				if p["number"].as_str() == Some(number)
					&& let Some(o) = p.as_obj_mut()
				{
					o.insert("done", true);
				}
				p
			})
			.collect();
		if let Some(err) = self.save(next) {
			eprintln!("[problems] marking {number} done failed: {err}");
		}
	}

	fn file_id(&self) -> Option<String> {
		match &self.of {
			ListOf::File(id) => Some(id.clone()),
			ListOf::Deadline(_) => None,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{pdfium_app, scratch_dir, test_app};
	use crate::spaces::list_open_deadlines;

	fn sheet(id: &str, name: &str) -> Json {
		json!({ "id": id, "origin": "copied", "name": name, "path": "p", "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" })
	}

	#[test]
	fn a_homework_lesson_works_on_its_assignment_files_list_and_readers_see_it_on_the_deadline() {
		let root = scratch_dir("lesson-problems-homework");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![sheet("f_sheet", "HW6.pdf")], &[]).unwrap();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15", "assignmentFileId": "f_sheet" })).unwrap()["id"].str_or_empty().to_owned();
		let lesson = json!({ "kind": "homework", "spaceId": space_id, "deadlineId": deadline_id });
		let problems = lesson_problem_list(&app, &lesson).unwrap();
		assert_eq!(problems.post(&[json!({ "number": "1", "title": "Sums", "text": "Sum 1 to n." }), json!({ "number": "2", "title": "Bound", "text": "Bound it." })]), None);
		problems.mark_done("1");
		assert_eq!(problems.file_id(), None, "a homework's problems may come from any file");

		let record = app.stores.spaces.get_space(&space_id).unwrap();
		assert!(record["deadlines"][0].get("problems").is_none());
		assert_eq!(record["files"][0]["problems"][0]["done"], json!(true), "kept on the assignment file");
		assert_eq!(problems.problems().len(), 2);
		assert_eq!(problems_view(&app, &lesson).unwrap()["problems"], record["files"][0]["problems"]);
		assert_eq!(list_open_deadlines(&app)[0]["problems"], record["files"][0]["problems"]);
	}

	#[test]
	fn a_problem_with_a_long_number_stays_done_when_its_list_is_posted_again() {
		let root = scratch_dir("lesson-problems-long-number");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![sheet("f_sheet", "HW6.pdf")], &[]).unwrap();
		let problems = lesson_problem_list(&app, &json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_sheet"] })).unwrap();
		// The third one's cut falls right after a space.
		let posted: Vec<Json> = ["Exercise 5.14 (Dasgupta)", " Problem 2 ", "Programming Problem 12"].iter().map(|number| json!({ "number": *number, "text": "Show it." })).collect();
		assert_eq!(problems.post(&posted), None);
		for problem in problems.problems() {
			problems.mark_done(problem["number"].str_or_empty());
		}
		assert_eq!(problems.post(&posted), None);
		let done: Vec<_> = problems.problems().iter().map(|p| p["done"].as_bool()).collect();
		assert_eq!(done, [Some(true); 3]);
	}

	/// A lesson on a sheet and the homework it belongs to work on one list, each in a reply of its own.
	#[test]
	fn two_lessons_on_one_list_keep_each_others_done_marks() {
		let root = scratch_dir("lesson-problems-shared");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![sheet("f_sheet", "HW6.pdf")], &[]).unwrap();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15", "assignmentFileId": "f_sheet" })).unwrap()["id"].str_or_empty().to_owned();
		let study = lesson_problem_list(&app, &json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_sheet"] })).unwrap();
		let homework = lesson_problem_list(&app, &json!({ "kind": "homework", "spaceId": space_id, "deadlineId": deadline_id })).unwrap();
		assert_eq!(study.post(&[json!({ "number": "1", "title": "Sums", "text": "Sum it." }), json!({ "number": "2", "title": "Bound", "text": "Bound it." })]), None);

		let held = app.locks.lock(LockKey::Space(&space_id));
		std::thread::scope(|scope| {
			scope.spawn(|| homework.mark_done("1"));
			// Time enough for the other lesson to reach the space's lock.
			std::thread::sleep(std::time::Duration::from_millis(300));
			study.mark_done("2");
			drop(held);
		});
		let done: Vec<_> = study.problems().iter().map(|p| p["done"].as_bool()).collect();
		assert_eq!(done, [Some(true), Some(true)], "one lesson wrote over the other's mark");
	}

	/// A PDF of empty pages, each `(width, height)` in points.
	fn blank_pdf(pages: &[(u32, u32)]) -> String {
		let kids: Vec<String> = (0..pages.len()).map(|at| format!("{} 0 R", at + 3)).collect();
		let mut objects = vec!["<</Type/Catalog/Pages 2 0 R>>".to_owned(), format!("<</Type/Pages/Count {}/Kids[{}]>>", pages.len(), kids.join(" "))];
		objects.extend(pages.iter().map(|(width, height)| format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {width} {height}]>>")));
		let mut pdf = "%PDF-1.4\n".to_owned();
		let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
		for (at, object) in objects.iter().enumerate() {
			table += &format!("{:010} 00000 n \n", pdf.len());
			pdf += &format!("{} 0 obj\n{object}\nendobj\n", at + 1);
		}
		let start = pdf.len();
		pdf + &table + &format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1)
	}

	#[test]
	fn a_lesson_on_files_works_on_its_first_files_list() {
		let root = scratch_dir("lesson-problems-files");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![sheet("f_test", "Practice midterm.pdf"), sheet("f_key", "Key.pdf")], &[]).unwrap();
		let lesson = json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_test", "f_key"] });
		let problems = lesson_problem_list(&app, &lesson).unwrap();
		assert_eq!(problems.file_id().as_deref(), Some("f_test"));
		assert_eq!(problems.post(&[json!({ "number": "1", "title": "Limits", "text": "Find it." })]), None);
		problems.mark_done("1");
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		assert_eq!(record["files"][0]["problems"][0]["done"], json!(true));
		assert!(lesson_problem_list(&app, &json!({ "kind": "study", "spaceId": space_id })).is_none(), "a study lesson with no files has no list");
		let moved = json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_of_another_space", "f_test"] });
		assert!(lesson_problem_list(&app, &moved).is_none(), "a list no problem can be saved to is offered to the teacher");
		assert!(problems_view(&app, &json!({ "kind": "practice", "spaceId": space_id, "fileIds": ["f_test"] })).is_none());
	}

	#[tokio::test]
	async fn the_document_panel_lists_the_lessons_files_with_a_pdfs_pages_and_names_the_lists_file() {
		let root = scratch_dir("lesson-documents");
		// The pages come from pdfium; a run without the library checks the rest.
		let with_pdfium = pdfium_app(&root);
		let pdfium = with_pdfium.is_some();
		let app = with_pdfium.unwrap_or_else(|| test_app(&root));
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let dir = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&dir).unwrap();
		std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sample-3page.pdf"), dir.join("Midterm 2022.pdf")).unwrap();
		crate::app::disk::write_file_atomic(&dir.join("Notes.docx"), "made-up").unwrap();
		let file = |id: &str, name: &str| json!({ "id": id, "origin": "copied", "name": name, "path": name, "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" });
		let files = vec![file("f_notes", "Notes.docx"), file("f_test", "Midterm 2022.pdf"), file("f_key", "Midterm 2022 key.pdf")];
		app.stores.spaces.save_files(&space_id, files, &[]).unwrap();

		let lesson = json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_test", "f_gone", "f_key", "f_notes"] });
		let view = documents_view(&app, &lesson).await;
		assert_eq!(view["listFileId"], json!("f_test"));
		let documents = view["documents"].items();
		let shown: Vec<_> = documents.iter().map(|d| (d["id"].str_or_empty(), d["name"].str_or_empty(), d["pdf"].as_bool(), d["aspects"].as_arr().map(Vec::len))).collect();
		assert_eq!(
			shown,
			[("f_test", "Midterm 2022", Some(true), pdfium.then_some(3)), ("f_key", "Midterm 2022 key", Some(true), None), ("f_notes", "Notes", Some(false), None)],
			"a file gone from the space is left out, and a PDF that does not open has no pages"
		);
		assert!(documents[0]["path"].str_or_empty().ends_with("Midterm 2022.pdf"));

		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15", "assignmentFileId": "f_test" })).unwrap()["id"].str_or_empty().to_owned();
		let homework = documents_view(&app, &json!({ "kind": "homework", "spaceId": space_id, "deadlineId": deadline_id })).await;
		assert_eq!(homework["documents"].items().iter().map(|d| d["id"].str_or_empty()).collect::<Vec<_>>(), ["f_test"], "a homework shows its assignment file");
		assert_eq!(homework["listFileId"], json!("f_test"));
		assert_eq!(documents_view(&app, &json!({ "kind": "teach", "spaceId": space_id })).await, json!({ "documents": [], "listFileId": null }));

		let moved = documents_view(&app, &json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_gone", "f_key"] })).await;
		assert_eq!(moved["documents"].items().iter().map(|d| d["id"].str_or_empty()).collect::<Vec<_>>(), ["f_key"]);
		assert_eq!(moved["listFileId"], Json::Null, "the list's file left the space: the next file is not taken for it");
	}

	#[tokio::test]
	async fn every_page_of_a_pdf_has_its_own_shape_read_once_per_version() {
		let root = scratch_dir("lesson-document-shapes");
		let Some(app) = pdfium_app(&root) else { return };
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let dir = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&dir).unwrap();
		let mut file = sheet("f_slides", "Slides.pdf");
		file.as_obj_mut().unwrap().insert("path", "Slides.pdf");
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		let lesson = json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_slides"] });
		let write = |pages: &[(u32, u32)]| crate::app::disk::write_file_atomic(&dir.join("Slides.pdf"), &blank_pdf(pages)).unwrap();
		let shapes = async || documents_view(&app, &lesson).await["documents"][0]["aspects"].clone();

		write(&[(600, 800), (960, 480)]);
		assert_eq!(shapes().await, json!([0.75, 2.0]), "a wide page after a tall one has the tall one's shape");
		for held in app.turns.page_shapes.lock().values_mut() {
			held.aspects = [0.5].into();
		}
		assert_eq!(shapes().await, json!([0.5]), "an unchanged PDF was read again");
		write(&[(600, 800), (960, 480), (400, 400)]);
		assert_eq!(shapes().await, json!([0.75, 2.0, 1.0]), "a PDF written over kept its old pages");
	}

	#[tokio::test]
	async fn a_pdf_written_over_at_its_path_has_another_version() {
		let root = scratch_dir("lesson-document-version");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algorithms" })).unwrap()["id"].str_or_empty().to_owned();
		let dir = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&dir).unwrap();
		let mut file = sheet("f_sheet", "HW6.pdf");
		file.as_obj_mut().unwrap().insert("path", "HW6.pdf");
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		let lesson = json!({ "kind": "study", "spaceId": space_id, "fileIds": ["f_sheet"] });
		assert!(documents_view(&app, &lesson).await["documents"][0]["version"].is_null(), "a file that is not there has no version");

		let write = |words: &str| crate::app::disk::write_file_atomic(&dir.join("HW6.pdf"), words).unwrap();
		write("made-up");
		let first = documents_view(&app, &lesson).await["documents"][0]["version"].clone();
		assert!(first.as_str().is_some());
		assert_eq!(documents_view(&app, &lesson).await["documents"][0]["version"], first, "an unchanged file keeps its version");
		write("made-up, with notes on it");
		assert_ne!(documents_view(&app, &lesson).await["documents"][0]["version"], first, "a new file under the same name passes for the old one");
	}
}
