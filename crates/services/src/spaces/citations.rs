//! Source marks, server side: checks the marks in a teacher
//! reply before it is stored, and serves the PDF page a click on a space file source shows. The marks themselves are core `messages::citations`.

use std::cell::LazyCell;
use std::path::Path;
use std::sync::Arc;

use gs_core::messages::citations::{CheckedMarks, CiteMark, DroppedQuote, MARK_MAX, cut_unreadable_quotes, file_cite_mark, replace_cite_marks};
use gs_base::{fsx, text};
use gs_core::contracts::space::name_of;
use gs_core::messages::quote_find::{QuoteMiss, check_quote};
use gs_files::fingerprint::fingerprint_file;
use gs_json::Json;
use gs_pdf::text::QuoteBox;
use gs_search::index::PassageRef;

use super::space_card::space_file_path;
use crate::App;
use crate::app::reading_pages::{PieceQuery, ReadingError, is_pdf, parse_page, render_pdf_page, render_pdf_piece};

/// Whose file this is: the space record that holds it and the file itself.
fn find_file<'a>(records: &'a [Json], file_id: &str) -> Option<(&'a Json, &'a Json)> {
	records.iter().find_map(|record| {
		let file = record["files"].as_arr()?.iter().find(|f| f["id"].as_str() == Some(file_id))?;
		Some((record, file))
	})
}

/// Whether the file `cited_id` is still listed in some space, and `found_id`, a file of the same
/// name, is known to hold something else. A file not read yet has no fingerprint to tell by.
pub fn names_other_file(app: &App, cited_id: &str, found_id: &str) -> bool {
	let records = app.stores.spaces.list_space_records();
	let fingerprint = |id| find_file(&records, id).and_then(|(_, file)| file["contentFp"].as_str()).filter(|fp| !fp.is_empty());
	fingerprint(cited_id).zip(fingerprint(found_id)).is_some_and(|(cited, found)| cited != found)
}

/// The text of the passages at `at`, joined as a click shows them.
fn passage_text(passages: &[Json]) -> String {
	passages.iter().map(|p| p["text"].str_or_empty().to_owned()).collect::<Vec<_>>().join("\n")
}

/// Whether `range` is one page of the PDF `file`, by the page count its search index holds. A page
/// without text (a scan, a slide that is one picture) has no passage, yet a click can show it.
fn is_page_of(app: &App, record: &Json, file: &Json, range: &str) -> bool {
	let extents = app.search.file_extents(record["id"].str_or_empty());
	let pages = extents.get(file["id"].str_or_empty()).and_then(|extent| extent.as_str()?.split(' ').next()?.parse::<u32>().ok()).unwrap_or(0);
	is_pdf(Path::new(name_of(file))) && (1..=pages).any(|page| range == format!("p. {page}"))
}

/// The text with every space file mark checked. A passage id becomes the stored mark (file, place,
/// file name, and its quote with single spaces when the quoted words are found once in that
/// passage); a mark of a PDF page without text stays, and a mark that
/// points at nothing is taken out and listed once, and a quote that does not hold (or would make the
/// stored mark too long to read) is dropped and listed once. Web marks stay as written.
pub(crate) fn check_cites(app: &App, text: &str) -> CheckedMarks {
	let (text, mut dropped) = cut_unreadable_quotes(text);
	let mut removed: Vec<String> = Vec::new();
	let records = LazyCell::new(|| app.stores.spaces.list_space_records());
	let checked = replace_cite_marks(&text, |mark| {
		let (file_id, at, quote) = match mark {
			CiteMark::Web { url } => return format!("[[{url}]]"),
			CiteMark::Passage { passage_id, quote } => (passage_id[..passage_id.find(':').unwrap_or(passage_id.len())].to_owned(), PassageRef::Passage(passage_id), quote),
			CiteMark::File { file_id, range, quote, .. } => (file_id.clone(), PassageRef::Place { file_id, range }, quote),
		};
		let written = match &at {
			PassageRef::Passage(id) => id.clone(),
			PassageRef::Place { range, .. } => format!("{file_id}/{range}"),
		};
		if let Some((record, file)) = find_file(&records, &file_id) {
			let passages = app.search.passages_at(record["id"].str_or_empty(), &at);
			let range = match &at {
				PassageRef::Passage(_) => passages.first().map(|passage| passage["range"].str_or_empty().to_owned()),
				PassageRef::Place { range, .. } => (!passages.is_empty() || is_page_of(app, record, file, range)).then(|| range.clone()),
			};
			if let Some(range) = range {
				let mut note_drop = |quote: &str, miss| {
					let drop = DroppedQuote { mark: written.clone(), quote: quote.to_owned(), miss };
					if !dropped.contains(&drop) {
						dropped.push(drop);
					}
				};
				let quote = quote.filter(|quote| check_quote(&passage_text(&passages), quote).map_err(|miss| note_drop(quote, miss)).is_ok());
				let quote = quote.map(|q| q.split_whitespace().collect::<Vec<_>>().join(" "));
				let stored = file_cite_mark(&file_id, &range, name_of(file), quote.as_deref());
				// A long name plus the quote would no longer read as a mark; the plain one may.
				if let Some(quote) = &quote
					&& text::len16(&stored) > MARK_MAX + 4
				{
					note_drop(quote, QuoteMiss::Shape);
					return file_cite_mark(&file_id, &range, name_of(file), None);
				}
				return stored;
			}
		}
		if !removed.contains(&written) {
			removed.push(written);
		}
		String::new()
	});
	CheckedMarks { text: checked, removed, dropped }
}

/// What the teacher is told about the marks its text lost: removed marks, then dropped quotes.
pub(crate) fn mark_notes(checked: &CheckedMarks) -> String {
	let removed = (!checked.removed.is_empty()).then(|| format!("Removed source marks that don't point at a passage of a space file: {}. Use ids from search_space_files.", checked.removed.join(", ")));
	let dropped = checked.dropped.iter().map(|d| format!("Dropped quote \"{}\" from {}: {}", d.quote, d.mark, d.miss.reason()));
	removed.into_iter().chain(dropped).collect::<Vec<_>>().join(" ")
}

/// The place of passage `n` of a space file (its id is `<file_id>:<n>`); None when there is no
/// such passage.
pub(crate) fn passage_range(app: &App, file_id: &str, n: &str) -> Option<String> {
	if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
		return None;
	}
	let records = app.stores.spaces.list_space_records();
	let (record, _) = find_file(&records, file_id)?;
	let passages = app.search.passages_at(record["id"].str_or_empty(), &PassageRef::Passage(format!("{file_id}:{n}")));
	passages.first().map(|p| p["range"].str_or_empty().to_owned()).filter(|range| !range.is_empty())
}

/// Where a space's PDF is on disk; None when no space has the file, or it is no PDF.
fn pdf_on_disk(app: &App, file_id: &str) -> Option<String> {
	let records = app.stores.spaces.list_space_records();
	let (record, file) = find_file(&records, file_id).filter(|(_, file)| is_pdf(Path::new(name_of(file))))?;
	space_file_path(app, record, file)
}

/// The version of the PDF at `path`, which a problem cut out of it keeps: a hash of its bytes.
/// None when it can't be read now, which reading its pages reports; a file that is still in the
/// cloud is not downloaded for this.
pub(crate) async fn pdf_version(path: &Path) -> Option<String> {
	if fsx::is_dataless_file(path) {
		return None;
	}
	fingerprint_file(path).await.ok()
}

/// Whether the PDF on disk is another version than `cut_from`, so a place cut out of that one may
/// hold other words now. False when it can't be read: then no page of it is drawn either.
pub async fn pdf_changed(app: &App, file_id: &str, cut_from: &str) -> bool {
	let Some(path) = pdf_on_disk(app, file_id) else { return false };
	pdf_version(Path::new(&path)).await.is_some_and(|now| now != cut_from)
}

/// One page of a cited space PDF as a PNG, or the piece of it `piece` asks for; `page` is the
/// address's text, read like `Number`.
pub async fn cited_page(app: &App, file_id: &str, page: &str, piece: PieceQuery<'_>) -> Result<Arc<Vec<u8>>, ReadingError> {
	let Some(page) = parse_page(page) else { return Err(ReadingError::Refused("page must be a whole number from 1")) };
	let view = piece.view()?;
	let Some(on_disk) = pdf_on_disk(app, file_id) else { return Err(ReadingError::Refused("No PDF for that file")) };
	let meta = tokio::fs::metadata(&on_disk).await.ok().filter(std::fs::Metadata::is_file).ok_or(ReadingError::Refused("No PDF for that file"))?;
	let (path, modified) = (Path::new(&on_disk), fsx::modified_ms(&meta));
	match view {
		Some(view) => render_pdf_piece(app, path, modified, page, &view).await,
		None => render_pdf_page(app, path, modified, page).await,
	}
}

/// Where the words a mark quotes stand on `page` of a cited space PDF, a box for each line they run
/// over; none for another kind of file, or when the page does not hold them.
pub async fn quote_boxes(app: &App, file_id: &str, page: u32, quote: &str) -> Result<Vec<QuoteBox>, String> {
	let Some(path) = pdf_on_disk(app, file_id) else { return Ok(Vec::new()) };
	let quote = quote.to_owned();
	app.pdf.quote_boxes(Path::new(&path), page, move |text| check_quote(text, &quote).ok()).await
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;
	use crate::app::test_support::{pdfium_app, scratch_dir, test_app};

	#[test]
	fn the_note_names_removed_marks_then_each_dropped_quote() {
		let drop = |quote: &str, miss| DroppedQuote { mark: "f_1a2b3c4d5e6f:7".to_owned(), quote: quote.to_owned(), miss };
		let checked = CheckedMarks {
			text: String::new(),
			removed: vec!["f_000000000000:9".to_owned()],
			dropped: vec![drop("degree 12", QuoteMiss::Absent), drop("p + 1", QuoteMiss::Twice), drop("a[i]", QuoteMiss::Unsafe), drop("degree", QuoteMiss::Shape)],
		};
		assert_eq!(
			mark_notes(&checked),
			[
				"Removed source marks that don't point at a passage of a space file: f_000000000000:9. Use ids from search_space_files.",
				"Dropped quote \"degree 12\" from f_1a2b3c4d5e6f:7: not in that passage. Copy the words exactly.",
				"Dropped quote \"p + 1\" from f_1a2b3c4d5e6f:7: found twice in that passage; quote a few more words.",
				"Dropped quote \"a[i]\" from f_1a2b3c4d5e6f:7: no [ ] backtick or $ in a quote; quote nearby plain words.",
				"Dropped quote \"degree\" from f_1a2b3c4d5e6f:7: a quote is 2 or more words (4 or more characters in a language with no space between words, such as Chinese or Thai), or one code expression, at most 80 characters.",
			]
			.join(" ")
		);
		assert_eq!(mark_notes(&CheckedMarks::default()), "");
	}

	#[test]
	fn a_file_of_the_same_name_is_another_file_only_when_the_cited_one_is_listed_with_other_contents() {
		let root = scratch_dir("cites-same-name");
		let app = test_app(&root);
		let list = |space: &str, files: &[(&str, &str)]| {
			let record = app.stores.spaces.create_space(&json!({ "name": space })).unwrap();
			let files = files.iter().map(|(id, fp)| json!({ "id": id, "origin": "copied", "name": "Syllabus.pdf", "path": format!("{id}/Syllabus.pdf"), "kind": "study", "contentFp": fp, "status": "ready", "addedAt": "2026-01-01T00:00:00.000Z" })).collect();
			app.stores.spaces.save_files(record["id"].as_str().unwrap(), files, &[]).unwrap();
		};
		list("Algebra", &[("f_cited", "one"), ("f_unread", "")]);
		list("Biology", &[("f_other", "two"), ("f_copy", "one")]);
		assert!(names_other_file(&app, "f_cited", "f_other"), "the other class's syllabus passed for the cited one");
		assert!(!names_other_file(&app, "f_cited", "f_copy"), "a copy of the cited file was refused");
		assert!(!names_other_file(&app, "f_removed", "f_other"), "a file removed and added again was refused");
		assert!(!names_other_file(&app, "f_unread", "f_other"), "a file not read yet was taken to differ");
	}

	const NOTES: &str = "f_aaaaaaaaaaaa";
	const SLIDES: &str = "f_bbbbbbbbbbbb";
	const GONE: &str = "f_cccccccccccc";
	const TALK: &str = "f_dddddddddddd";
	const CODE: &str = "f_eeeeeeeeeeee";
	const DOC: &str = "f_ffffffffffff";

	/// A made-up lab file, 22 lines; line 15 prints a pointer and the one after it.
	const ARRAYS_C: &str = "// Lab 3: arrays\n// made-up example\n\n\n\n\n\n\n\n#include <stdio.h>\n\nint main(void) {\n\tint scores[4] = {90, 72, 85, 64};\n\tint *p = scores;\n\tprintf(\"%p %p\\n\", (void *)p, (void *)(p + 1));\n\tprintf(\"%d %d\\n\", *p, *(p + 1));\n\tfor (int i = 0; i < 4; i++) {\n\t\tprintf(\"%d\\n\", *(p + i));\n\t}\n\treturn 0;\n}\n// end\n";

	/// A space with a text file, a PDF, a transcript, a C file and a Word file, and a search table
	/// of their passages written by hand (made-up text; the index is never built under test).
	fn make_space(app: &App) {
		let record = app.stores.spaces.create_space(&json!({ "name": "Made-up Space" })).unwrap();
		let id = record["id"].as_str().unwrap();
		let dir = app.stores.spaces.files_dir(id).unwrap();
		std::fs::create_dir_all(&dir).unwrap();
		std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sample-3page.pdf"), dir.join("slides.pdf")).unwrap();
		crate::app::disk::write_file_atomic(&dir.join("notes.txt"), "line one\nline two\n").unwrap();
		crate::app::disk::write_file_atomic(&dir.join("arrays.c"), ARRAYS_C).unwrap();
		let file = |id: &str, name: &str| json!({ "id": id, "origin": "copied", "name": name, "path": name, "kind": "study", "contentFp": "0", "status": "ready", "addedAt": "2026-01-01T00:00:00.000Z" });
		let files = vec![file(NOTES, "notes.txt"), file(SLIDES, "slides.pdf"), file(TALK, "lecture.srt"), file(CODE, "arrays.c"), file(DOC, "heaps.docx")];
		app.stores.spaces.save_files(id, files, &[]).unwrap();
		let rows = json!([
			{ "id": format!("{NOTES}:1"), "fileId": NOTES, "range": "lines 1–2", "from": 1, "to": 2, "text": "line one line two", "hash": "h1" },
			{ "id": format!("{SLIDES}:1"), "fileId": SLIDES, "range": "p. 2", "from": 2, "to": 2, "text": "Physics page: force equals mass times acceleration", "hash": "h2" },
			// A transcript's place is rounded down, so its number is before the passage starts.
			{ "id": format!("{TALK}:1"), "fileId": TALK, "range": "12:30–13:40", "from": 750.5, "to": 820, "text": "So a heap is a tree.", "hash": "h3" },
			{ "id": format!("{CODE}:1"), "fileId": CODE, "range": "lines 1–22", "from": 1, "to": 22, "text": gs_base::text::trim(ARRAYS_C), "hash": "h4" },
			{ "id": format!("{DOC}:1"), "fileId": DOC, "range": "lines 1–2", "from": 1, "to": 2, "text": "A heap keeps the smallest key on top.\nSo a heap is a tree, and a heap is quick.", "hash": "h5" },
		]);
		let table = json!({ "format": 1, "model": "Snowflake/snowflake-arctic-embed-xs", "rows": rows, "files": { NOTES: { "fp": "0", "extent": "2 lines" }, SLIDES: { "fp": "0", "extent": "3 pages" } } });
		let search = app.paths.data.join("spaces").join(id).join("search");
		crate::app::disk::write_file_atomic(&search.join("passages.json"), &stringify(&table)).unwrap();
		gs_base::fsx::write_atomic(&search.join("passages.f32"), &[0u8; 5 * 384 * 4], None).unwrap();
	}

	#[test]
	fn marks_are_checked_against_the_space_passages() {
		let root = scratch_dir("cites-check");
		let app = test_app(&root);
		make_space(&app);
		let check = |text: &str| {
			let checked = check_cites(&app, text);
			assert_eq!(checked.dropped, [], "{text}");
			(checked.text, checked.removed)
		};
		assert_eq!(check(&format!("Force. [[{SLIDES}:1]]")), (format!("Force. [[{SLIDES}/p. 2/slides.pdf]]"), vec![]));
		let stored = format!("Heaps. [[{TALK}/12:30–13:40/lecture.srt]]");
		assert_eq!(check(&format!("Heaps. [[{TALK}:1]]")), (stored.clone(), vec![]));
		assert_eq!(check(&stored), (stored, vec![]));
		assert_eq!(check(&format!("A. [[{NOTES}:9]] B. [[{NOTES}:9]] C. [[{GONE}:1]]")), ("A.  B.  C. ".to_owned(), vec![format!("{NOTES}:9"), format!("{GONE}:1")]));
		assert_eq!(check(&format!("Yes. [[{SLIDES}/p. 2/old name.pdf]]")), (format!("Yes. [[{SLIDES}/p. 2/slides.pdf]]"), vec![]));
		// Page 3 of the 3 has no text, so no passage: the page itself is still there to show.
		let no_text = format!("Yes. [[{SLIDES}/p. 3/slides.pdf]]");
		assert_eq!(check(&no_text), (no_text.clone(), vec![]));
		for nowhere in [format!("{SLIDES}/p. 4"), format!("{SLIDES}/p. 0"), format!("{SLIDES}/lines 3"), format!("{NOTES}/p. 3"), format!("{GONE}/p. 1")] {
			assert_eq!(check(&format!("Yes. [[{nowhere}/slides.pdf]]")), ("Yes. ".to_owned(), vec![nowhere]));
		}
		for text in ["See this. [[https://example.com/page]]", "Nothing here, only [brackets] and a list a[[0]] in code `[[x]]`."] {
			assert_eq!(check(text), (text.to_owned(), vec![]));
		}
	}

	#[test]
	fn a_quote_is_kept_when_found_once_and_dropped_with_its_reason_otherwise() {
		let root = scratch_dir("cites-quotes");
		let app = test_app(&root);
		make_space(&app);
		let kept = format!("[[{SLIDES}/p. 2/slides.pdf|force equals mass]]");
		assert_eq!(check_cites(&app, &format!("F. [[{SLIDES}:1 \" force  equals mass\"]]")), CheckedMarks { text: format!("F. {kept}"), ..CheckedMarks::default() });
		assert_eq!(check_cites(&app, &kept), CheckedMarks { text: kept.clone(), ..CheckedMarks::default() });

		// A page without text has no words to quote, so its mark stays without the quote.
		let no_text = format!("[[{SLIDES}/p. 3/slides.pdf|force equals mass]]");
		assert_eq!(
			check_cites(&app, &no_text),
			CheckedMarks {
				text: format!("[[{SLIDES}/p. 3/slides.pdf]]"),
				removed: vec![],
				dropped: vec![DroppedQuote { mark: format!("{SLIDES}/p. 3"), quote: "force equals mass".to_owned(), miss: QuoteMiss::Absent }],
			}
		);

		let plain = format!("[[{DOC}/lines 1–2/heaps.docx]]");
		let text = format!(
			"A [[{DOC}:1 \"a heap\"]] B [[{DOC}:1 \"a stack\"]] C [[{DOC}:1 \"heap\"]] D [[{DOC}:1 \"a[0] heap\"]] E [[{DOC}:1 \"costs $5 each\"]] F [[{DOC}:1 \"a stack\"]] G [[{GONE}:1 \"a heap\"]]"
		);
		let drop = |quote: &str, miss| DroppedQuote { mark: format!("{DOC}:1"), quote: quote.to_owned(), miss };
		assert_eq!(
			check_cites(&app, &text),
			CheckedMarks {
				text: format!("A {plain} B {plain} C {plain} D {plain} E {plain} F {plain} G "),
				removed: vec![format!("{GONE}:1")],
				// A quote that keeps its mark from being read is cut first.
				dropped: vec![drop("a[0] heap", QuoteMiss::Unsafe), drop("costs $5 each", QuoteMiss::Unsafe), drop("a heap", QuoteMiss::Twice), drop("a stack", QuoteMiss::Absent), drop("heap", QuoteMiss::Shape)],
			}
		);
	}

	#[test]
	fn a_quote_that_would_make_the_stored_mark_too_long_is_dropped() {
		let root = scratch_dir("cites-long-name");
		let app = test_app(&root);
		make_space(&app);
		let record = app.stores.spaces.list_space_records().remove(0);
		// A linked folder's path as the name: its plain mark fits, with the quote it would not.
		let long = format!("{}heaps.docx", "deep folder name/".repeat(21));
		let mut files = record["files"].as_arr().unwrap().to_vec();
		for file in &mut files {
			if file["id"].as_str() == Some(DOC)
				&& let Some(file) = file.as_obj_mut()
			{
				file.insert("name", long.as_str());
			}
		}
		app.stores.spaces.save_files(record["id"].as_str().unwrap(), files, &[]).unwrap();
		let plain = file_cite_mark(DOC, "lines 1–2", &long, None);
		assert_eq!(
			check_cites(&app, &format!("Heaps. [[{DOC}:1 \"smallest key\"]]")),
			CheckedMarks { text: format!("Heaps. {plain}"), removed: vec![], dropped: vec![DroppedQuote { mark: format!("{DOC}:1"), quote: "smallest key".into(), miss: QuoteMiss::Shape }] }
		);
		let mut read = 0;
		replace_cite_marks(&plain, |_| {
			read += 1;
			String::new()
		});
		assert_eq!(read, 1);
	}

	#[test]
	fn a_passage_id_gives_its_place() {
		let root = scratch_dir("cites-passage-id");
		let app = test_app(&root);
		make_space(&app);
		assert_eq!(passage_range(&app, SLIDES, "1").as_deref(), Some("p. 2"));
		assert_eq!(passage_range(&app, NOTES, "1").as_deref(), Some("lines 1–2"));
		for (file, n) in [(NOTES, "2"), (NOTES, "1 "), (NOTES, ""), (GONE, "1")] {
			assert_eq!(passage_range(&app, file, n), None, "{file}:{n}");
		}
	}

	#[tokio::test]
	async fn a_page_needs_a_whole_number_and_a_pdf_on_disk() {
		let root = scratch_dir("cites-page");
		let app = test_app(&root);
		make_space(&app);
		let page = |file_id: &'static str, n: &'static str| {
			let app = app.clone();
			async move { cited_page(&app, file_id, n, PieceQuery::default()).await.map(|_| ()) }
		};
		assert_eq!(page(SLIDES, "0").await, Err(ReadingError::Refused("page must be a whole number from 1")));
		assert_eq!(page(SLIDES, "1.5").await, Err(ReadingError::Refused("page must be a whole number from 1")));
		assert_eq!(page(NOTES, "1").await, Err(ReadingError::Refused("No PDF for that file")));
		assert_eq!(page(GONE, "1").await, Err(ReadingError::Refused("No PDF for that file")));
	}

	#[tokio::test]
	async fn quoted_words_are_found_on_the_page_of_their_mark() {
		let root = scratch_dir("cites-quote-boxes");
		let Some(app) = pdfium_app(&root) else { return };
		make_space(&app);
		let on = |page: u32, quote: &'static str| {
			let app = app.clone();
			async move { quote_boxes(&app, SLIDES, page, quote).await.unwrap() }
		};
		let found = on(2, "force equals mass").await;
		let [at] = found.as_slice() else { panic!("one line of words has one box: {found:?}") };
		assert!(at.x >= 0. && at.y >= 0. && at.w > 0. && at.h > 0. && at.x + at.w <= 1. && at.y + at.h <= 1., "the box leaves its page: {at:?}");
		assert_eq!(on(2, "force equals weight").await, [], "words that are not on the page are marked");
		assert_eq!(on(1, "force equals mass").await, [], "words of another page are marked");
		assert_eq!(quote_boxes(&app, NOTES, 1, "line one").await, Ok(vec![]), "only a PDF has pages to mark");
	}

	#[tokio::test]
	async fn a_pdf_with_other_bytes_is_another_version() {
		let root = scratch_dir("cites-version");
		let app = test_app(&root);
		make_space(&app);
		let id = app.stores.spaces.list_space_records()[0]["id"].as_str().unwrap().to_owned();
		let slides = app.stores.spaces.files_dir(&id).unwrap().join("slides.pdf");
		let first = pdf_version(&slides).await.unwrap();
		assert!(!pdf_changed(&app, SLIDES, &first).await);
		std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../pdf/tests/fixtures/worksheet.pdf"), &slides).unwrap();
		assert!(pdf_changed(&app, SLIDES, &first).await);
		std::fs::remove_file(&slides).unwrap();
		assert!(!pdf_changed(&app, SLIDES, &first).await, "a file that is gone draws no page, so nothing is said of its version");
		assert!(!pdf_changed(&app, GONE, &first).await);
	}

	#[tokio::test]
	async fn a_piece_of_a_page_is_drawn_to_the_width_asked_and_kept_for_the_next_ask() {
		let root = scratch_dir("cites-piece");
		let Some(app) = pdfium_app(&root) else { return };
		make_space(&app);
		let id = app.stores.spaces.list_space_records()[0]["id"].as_str().unwrap().to_owned();
		std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../pdf/tests/fixtures/worksheet.pdf"), app.stores.spaces.files_dir(&id).unwrap().join("slides.pdf")).unwrap();
		// A PNG says its size in its first chunk.
		let size = |png: &[u8]| (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
		let ask = |crop, w, ink| {
			let app = app.clone();
			async move { cited_page(&app, SLIDES, "1", PieceQuery { crop, w, ink }).await }
		};
		let piece = ask(Some("0.1,0.1,0.6,0.3"), Some("700"), None).await.unwrap();
		let (width, height) = size(&piece);
		assert!((719..=722).contains(&width), "raised to 720: {width}");
		assert!(height < width * 3 / 4, "a short piece: {height}");
		assert!(Arc::ptr_eq(&piece, &ask(Some("0.1,0.1,0.6,0.3"), Some("700"), None).await.unwrap()), "the second ask is the kept picture");
		let themed = ask(Some("0.1,0.1,0.6,0.3"), Some("700"), Some("e6e4dc")).await.unwrap();
		assert!(!Arc::ptr_eq(&piece, &themed), "another ink is another picture");
		assert_eq!(size(&ask(None, Some("960"), None).await.unwrap()).0, 960, "no crop: the whole page at the width asked");
		assert_eq!(ask(Some("0.6,0.1,0.1,0.3"), None, None).await.map(|_| ()), Err(ReadingError::Refused("crop must be left,top,right,bottom, each from 0 to 1, with left before right and top before bottom")));
		assert_eq!(ask(None, Some("x"), None).await.map(|_| ()), Err(ReadingError::Refused("w must be a whole number of pixels")));
	}
}
