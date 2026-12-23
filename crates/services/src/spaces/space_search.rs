//! Search over one space's files for a lesson's teacher (searchSpaceFiles and readPassage in
//! search-index.ts): the space record is read at call time, so new files count.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use gs_agent::tools::space::SpaceSearch;
use gs_base::text::same_name;
use gs_json::Json;
use gs_pdf::may_hold_broken_formulas;
use gs_search::index::PassageRef;

use super::space_card::space_file_path;
use super::text_cache::list_kept_page_numbers;
use crate::App;
use crate::app::reading_pages::is_pdf;

/// The space's files, as the search reads them (none when the space is gone).
fn space_files(app: &App, space_id: &str) -> Vec<Json> {
	app.stores.spaces.get_space(space_id).and_then(|record| record["files"].as_arr().cloned()).unwrap_or_default()
}

/// The space file id that `at` refers to, when present.
fn requested_file_id(at: &PassageRef) -> Option<&str> {
	match at {
		PassageRef::Place { file_id, .. } => Some(file_id.as_str()),
		PassageRef::Passage(id) => id.split_once(':').map(|(file_id, _)| file_id),
	}
}

/// Reads one passage or place from a space's search index. When the requested `file_id` is not in
/// the space, distinguishes a mistaken file name (returning its real file id) from a file that was
/// removed from the space.
pub(crate) fn read_space_passage(app: &App, space_id: &str, files: &[Json], at: &PassageRef) -> String {
	if let Some(file_id) = requested_file_id(at)
		&& !files.iter().any(|f| f["id"].as_str() == Some(file_id))
	{
		if let Some(by_name) = files.iter().find(|f| f["name"].as_str().is_some_and(|name| same_name(name, file_id))) {
			return format!("\"{file_id}\" is a file name, not a file id. Call read_passage with file_id \"{}\" instead.", by_name["id"].str_or_empty());
		}
		return "That file was removed from the space.".to_owned();
	}
	app.search.read_passage(space_id, files, at)
}

/// A result that shows a PDF page whose formulas may read broken says so.
pub(crate) fn space_search(app: &Arc<App>, space_id: &str) -> SpaceSearch {
	let (search_app, search_space) = (app.clone(), space_id.to_owned());
	let (read_app, read_space) = (app.clone(), space_id.to_owned());
	SpaceSearch {
		search_files: Box::new(move |query, limit| {
			let (app, space_id) = (search_app.clone(), search_space.clone());
			Box::pin(async move {
				let (found, hits) = app.search.search_space_files(&space_id, &space_files(&app, &space_id), &query, limit).await?;
				Ok(with_formula_notes(&app, &space_id, found, &hits))
			})
		}),
		read_passage: Box::new(move |at| {
			let files = space_files(&read_app, &read_space);
			let in_space = requested_file_id(&at).is_none_or(|id| files.iter().any(|f| f["id"].as_str() == Some(id)));
			let text = read_space_passage(&read_app, &read_space, &files, &at);
			if in_space { with_formula_notes(&read_app, &read_space, text, &read_app.search.passages_at(&read_space, &at)) } else { text }
		}),
	}
}

/// `text`, then a line for each PDF with a page among `passages` whose formulas may read broken and
/// that has no kept copy yet: the teacher has it looked at with `pdf` first, and the reader keeps it.
/// Scans the text-cache directory at most once per call instead of once per space PDF.
fn with_formula_notes(app: &App, space_id: &str, text: String, passages: &[Json]) -> String {
	if passages.is_empty() || !passages.iter().any(|p| may_hold_broken_formulas(p["text"].str_or_empty())) {
		return text;
	}
	let Some(record) = app.stores.spaces.get_space(space_id) else { return text };
	let hit_files: HashSet<&str> = passages.iter().filter_map(|p| p["fileId"].as_str()).collect();
	let kept_by_key = list_kept_page_numbers(app, space_id);
	let mut out = text;
	for file in record["files"].items().iter().filter(|f| hit_files.contains(f["id"].str_or_empty()) && is_pdf(Path::new(f["name"].str_or_empty()))) {
		let key = format!("{}.{}", file["id"].str_or_empty(), file["contentFp"].str_or_empty());
		let kept = kept_by_key.get(&key);
		let unkept = |p: &Json| (p["from"].as_f64().unwrap_or(0.0) as u32..=p["to"].as_f64().unwrap_or(0.0) as u32).any(|page| !kept.is_some_and(|pages| pages.contains(&page)));
		let mut pages: Vec<&str> = passages
			.iter()
			.filter(|p| p["fileId"].as_str() == Some(file["id"].str_or_empty()) && unkept(p) && may_hold_broken_formulas(p["text"].str_or_empty()))
			.map(|p| p["range"].str_or_empty())
			.collect();
		pages.dedup();
		let Some(path) = space_file_path(app, &record, file).filter(|_| !pages.is_empty()) else { continue };
		out.push_str(&format!("\n\nFormulas on {} of {} may read broken here. Before you teach from them, have the page looked at with `pdf` (path: {path}).", pages.join(", "), file["name"].str_or_empty()));
	}
	out
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::text_cache::write_kept_page;

	#[test]
	fn read_passage_reports_removed_files_clearly() {
		let root = scratch_dir("space-search-removed");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let files = vec![json!({ "id": "f_live", "name": "Live.pdf" })];
		assert_eq!(read_space_passage(&app, &space_id, &files, &PassageRef::Place { file_id: "f_gone".into(), range: "p. 1".into() }), "That file was removed from the space.");
		assert_eq!(read_space_passage(&app, &space_id, &files, &PassageRef::Passage("f_gone:3".into())), "That file was removed from the space.");
		// Passing a file's name instead of its id steers to the real id rather than claiming deletion.
		assert_eq!(
			read_space_passage(&app, &space_id, &files, &PassageRef::Place { file_id: "live.pdf".into(), range: "p. 1".into() }),
			"\"live.pdf\" is a file name, not a file id. Call read_passage with file_id \"f_live\" instead."
		);
		let accented = vec![json!({ "id": "f_exercise", "name": "\u{dc}bung 3.pdf" })];
		let by_name = read_space_passage(&app, &space_id, &accented, &PassageRef::Place { file_id: "\u{fc}bung 3.pdf".into(), range: "p. 1".into() });
		assert!(by_name.contains("file_id \"f_exercise\""), "{by_name}");
		let unindexed = read_space_passage(&app, &space_id, &files, &PassageRef::Place { file_id: "f_live".into(), range: "p. 1".into() });
		assert!(unindexed.contains("it is not indexed"), "{unindexed}");
	}

	#[test]
	fn with_formula_notes_reads_kept_pages_once_and_skips_kept_pages() {
		let root = scratch_dir("space-search-formula-notes");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Math" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f_pdf", "origin": "copied", "name": "Notes.pdf", "path": "f_pdf/Notes.pdf", "kind": "study", "contentFp": "fp1", "status": "ready", "addedAt": "t" });
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		// A broken-looking formula passage (replacement char / garbled math triggers may_hold_broken_formulas).
		let broken = "Theorem: \u{fffd} + \u{fffd} = \u{fffd} for all n.";
		let passages = vec![
			json!({ "id": "f_pdf:1", "fileId": "f_pdf", "range": "p. 1", "from": 1, "to": 1, "text": broken }),
			json!({ "id": "f_pdf:2", "fileId": "f_pdf", "range": "p. 2", "from": 2, "to": 2, "text": broken }),
		];
		write_kept_page(&app, &space_id, "f_pdf", "fp1", 1, "$$a + b = c$$").unwrap();
		let noted = with_formula_notes(&app, &space_id, "body".to_owned(), &passages);
		assert!(noted.contains("Formulas on p. 2 of Notes.pdf"), "unkept page 2 should be noted: {noted}");
		assert!(!noted.contains("p. 1"), "kept page 1 should be skipped: {noted}");
	}
}
