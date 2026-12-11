//! The file and place a lesson's step reads: `{name, path, kind, from, to, page}`, with `fileId`
//! when the file belongs to the lesson's space.

use std::path::Path;

use gs_agent::fs_tools::fs_shared::resolve_source_path;
use gs_core::contracts::space::base_name;
use gs_core::session::lesson_steps::{StepFile, desk_kind, step_file};
use gs_json::{Json, json};
use gs_search::index::PassageRef;

use crate::App;
use crate::spaces::space_card::{readable_path, space_file_for_path};

/// Resolves `resolved_path` to its space file id in `space_id`.
fn space_file_id_for_path(app: &App, space_id: Option<&str>, resolved_path: &str) -> Option<String> {
	let space_id = space_id.filter(|id| !id.is_empty())?;
	if resolved_path.is_empty() {
		return None;
	}
	space_file_for_path(app, space_id, Path::new(resolved_path)).map(|matched| matched.id).filter(|id| !id.is_empty())
}

/// The file and place a call of `tool` reads, when the desk can show it. `space_id` is the lesson's
/// space used to tag space files with `fileId` and to look up `read_passage` targets.
pub(super) fn step_reading(app: &App, tool: &str, args: &Json, space_id: Option<&str>) -> Option<Json> {
	match step_file(tool, args)? {
		StepFile::Path { path, from, to } => path_reading_in_space(app, space_id, &path, from, to, None),
		StepFile::Passage => {
			let target_space = args["space_id"].as_str().map(gs_base::text::trim).filter(|id| !id.is_empty()).or(space_id)?;
			passage_reading(app, target_space, args)
		}
	}
}

/// A file the teacher named by path, at these lines or this PDF page.
fn path_reading(home: &Path, path: &str, from: Option<u64>, to: Option<u64>, page: Option<u64>) -> Option<Json> {
	let kind = desk_kind(path)?;
	let at = resolve_source_path(home, Some(path)).to_string_lossy().into_owned();
	let (from, to, page) = match kind {
		"text" => (from, to, None),
		"pdf" => (None, None, page),
		_ => (None, None, None),
	};
	Some(json!({ "name": base_name(path), "path": at, "kind": kind, "from": from, "to": to, "page": page }))
}

/// A file named by path, enriched with `fileId` when it belongs to `space_id`.
pub(super) fn path_reading_in_space(app: &App, space_id: Option<&str>, path: &str, from: Option<u64>, to: Option<u64>, page: Option<u64>) -> Option<Json> {
	let mut reading = path_reading(&app.paths.home, path, from, to, page)?;
	if let Some(file_id) = space_file_id_for_path(app, space_id, reading["path"].str_or_empty())
		&& let Some(obj) = reading.as_obj_mut()
	{
		obj.insert("fileId", file_id);
	}
	Some(reading)
}

/// The space file a read_passage call opens, at the passage's lines or PDF page, read from the
/// space's passage table.
fn passage_reading(app: &App, space_id: &str, args: &Json) -> Option<Json> {
	let space = app.stores.spaces.get_space(space_id)?;
	let rows = app.search.passages_at(space_id, &PassageRef::of_args(args)?);
	let (first, last) = (rows.first()?, rows.last()?);
	let file = space["files"].items().iter().find(|f| f["id"] == first["fileId"])?;
	let path = readable_path(app, &space, file)?;
	let kind = desk_kind(&path)?;
	let lines = kind == "text" && first["range"].str_or_empty().starts_with("lines ");
	let place = |row: &Json, key: &str| row[key].as_f64().filter(|_| lines);
	let page = first["from"].as_f64().filter(|_| kind == "pdf");
	Some(json!({ "name": file["name"], "path": path, "kind": kind, "from": place(first, "from"), "to": place(last, "to"), "page": page, "fileId": file["id"] }))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn a_read_is_its_file_at_its_lines_and_a_pdf_at_its_page() {
		let root = scratch_dir("desk-reading");
		let app = test_app(&root);
		let home = app.paths.home.to_string_lossy().into_owned();
		let step = |tool: &str, args: Json| step_reading(&app, tool, &args, None);
		let read = step("read", json!({ "path": "notes/Week 7.md", "offset": 3, "limit": 10 }));
		assert_eq!(read, Some(json!({ "name": "Week 7.md", "path": format!("{home}/notes/Week 7.md"), "kind": "text", "from": 3, "to": 12, "page": null })));
		assert_eq!(step("pdf", json!({ "path": "/a/HW7.pdf", "question": "q" })), Some(json!({ "name": "HW7.pdf", "path": "/a/HW7.pdf", "kind": "pdf", "from": null, "to": null, "page": null })));
		assert_eq!(path_reading(&app.paths.home, "/a/HW7.pdf", None, None, Some(4)).map(|r| r["page"].clone()), Some(json!(4)));
		assert_eq!(step("read", json!({ "path": "/a/board.png" })), None, "the desk shows no picture");
		assert_eq!(step("grep", json!({ "pattern": "x" })), None);
	}

	#[test]
	fn space_file_reads_include_file_id_while_outside_paths_omit_it() {
		let root = scratch_dir("desk-space-file-id");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let added = crate::spaces::add_copied_file(&app, &space_id, "Lecture 4.pdf", b"%PDF-1.4").unwrap();
		let file_id = added["id"].str_or_empty().to_owned();
		let space = app.stores.spaces.get_space(&space_id).unwrap();
		let abs = readable_path(&app, &space, &added).unwrap();

		let pdf_read = step_reading(&app, "pdf", &json!({ "path": abs, "question": "q" }), Some(&space_id)).unwrap();
		assert_eq!(pdf_read["fileId"], json!(file_id));

		let outside = step_reading(&app, "pdf", &json!({ "path": "/tmp/unrelated.pdf", "question": "q" }), Some(&space_id)).unwrap();
		assert!(outside.get("fileId").is_none());
	}
}
