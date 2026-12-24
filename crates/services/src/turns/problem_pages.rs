//! What the agent's problem tools ask of a space's PDFs: the piece of a page where a printed
//! problem is, and its words. The piece is the shape `gs_core::spaces::page_piece` keeps.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_agent::tools::ports::ProblemPages;
use gs_core::messages::quote_find::{find_end, find_starts};
use gs_core::spaces::page_piece::{MAX_LABELS, check_piece};
use gs_json::{Json, json};
use gs_pdf::piece::MAX_PAGES;
use gs_pdf::{FindWords, Found, Piece};

use super::homework::deadline_of;
use crate::App;
use crate::app::reading_pages::is_pdf;
use crate::spaces::citations::{pdf_changed, pdf_version};
use crate::spaces::space_card::space_file_path;

/// The lesson's own space (none outside a space) and, in homework, its deadline, whose assignment
/// file is the default source.
pub(super) fn problem_pages(app: &Arc<App>, space_id: Option<&str>, deadline_id: Option<&str>) -> Arc<dyn ProblemPages> {
	Arc::new(SpacePages { app: app.clone(), space_id: space_id.map(str::to_owned), deadline_id: deadline_id.map(str::to_owned) })
}

struct SpacePages {
	app: Arc<App>,
	space_id: Option<String>,
	deadline_id: Option<String>,
}

impl ProblemPages for SpacePages {
	fn find<'a>(&'a self, source: &'a Json, typed: Option<&'a str>) -> BoxFuture<'a, Result<Json, String>> {
		Box::pin(self.cut(source, typed))
	}

	fn changed<'a>(&'a self, piece: &'a Json) -> BoxFuture<'a, Option<String>> {
		Box::pin(async move {
			// A piece kept without its version can't be compared, so it opens as it is.
			let (file_id, cut_from) = (piece["fileId"].as_str()?, piece["contentFp"].as_str()?);
			pdf_changed(&self.app, file_id, cut_from)
				.await
				.then(|| "the PDF changed since its problems were posted, so this one may be in another place now. Read the PDF again, post all its problems again with post_problems, then open this one.".to_owned())
		})
	}
}

/// A piece in the shape the browser draws, checked the way a stored one is; `version` is that of
/// the file it was cut from.
fn piece_json(file_id: &str, version: Option<&str>, piece: &Piece) -> Result<Json, String> {
	let parts: Vec<Json> = piece.parts.iter().map(|p| json!({ "page": p.page, "crop": [p.crop.left, p.crop.top, p.crop.right, p.crop.bottom], "aspect": p.aspect })).collect();
	// A longer run is a list inside the problem, not its parts.
	let parts_named = if piece.labels.len() > MAX_LABELS { &[] } else { &piece.labels[..] };
	let labels: Vec<Json> = parts_named.iter().map(|l| json!({ "label": l.label, "page": l.page, "y": l.y })).collect();
	let mark = piece.mark.map_or(Json::Null, |m| json!({ "page": piece.parts[0].page, "x": m.x, "y": m.y, "width": m.w, "height": m.h }));
	check_piece(&json!({ "fileId": file_id, "contentFp": version, "parts": parts, "labels": labels, "mark": mark }))
}

/// Why a piece that nothing ends is refused, when its file goes on after it: the problem would lose
/// what is on the next page without a sign, and that page may also hold the answers.
fn cut_short(ends: Option<&str>, piece: &Piece) -> Option<String> {
	let last = piece.parts.last().filter(|_| !piece.goes_on.is_empty())?.page;
	let lost = ends.map(|ends| format!("\"{ends}\" was not found after the problem's start. ")).unwrap_or_default();
	Some(format!(
		"{lost}The problem would be cut at the end of page {last}, and page {} goes on with:\n{}\nGive ends as the pages print it, or endPage with the page the problem ends on ({last} when it ends there).",
		last + 1,
		piece.goes_on.join("\n")
	))
}

/// A page number the teacher wrote.
fn page_number(value: &Json) -> Option<u32> {
	value.as_f64().filter(|n| n.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(n)).map(|n| n as u32)
}

impl SpacePages {
	/// The file the problem is printed in and where it is on disk: the source's own, else the
	/// deadline's assignment file. Why not, in words for the teacher.
	async fn pdf_of(&self, source: &Json) -> Result<(String, String), String> {
		let space = self.space_id.as_deref().and_then(|id| self.app.stores.spaces.get_space(id)).ok_or("This lesson is not in a space, so there is no file to show a page of; type the problem instead.")?;
		let named = source["fileId"].as_str().filter(|id| !id.is_empty());
		let assignment = || {
			let deadline = self.deadline_id.as_deref().and_then(|id| deadline_of(&space, id));
			deadline.and_then(|d| d["assignmentFileId"].as_str()).filter(|id| !id.is_empty())
		};
		let file_id = named.or_else(assignment).ok_or("No file is named and this deadline has no assignment file; give the problem's fileId, or type the problem.")?;
		let file = space["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id)).ok_or_else(|| format!("{file_id} is not a file of this lesson's space; use a fileId from the space card, or type the problem."))?;
		let name = file["name"].str_or_empty();
		if !is_pdf(Path::new(name)) {
			return Err(format!("{name} is not a PDF; type the problem instead."));
		}
		let path = space_file_path(&self.app, &space, file).filter(|path| Path::new(path).is_file()).ok_or_else(|| format!("{name} cannot be read from disk; type the problem instead."))?;
		Ok((file_id.to_owned(), path))
	}

	async fn cut(&self, source: &Json, typed: Option<&str>) -> Result<Json, String> {
		let (file_id, path) = self.pdf_of(source).await?;
		let page = page_number(&source["page"]).ok_or("page must be a whole number from 1")?;
		let last = page.saturating_add(MAX_PAGES - 1);
		let end_page = match &source["endPage"] {
			Json::Null => None,
			named => Some(page_number(named).filter(|end| (page..=last).contains(end)).ok_or_else(|| format!("endPage must be a page from {page} to {last}: a problem is shown over at most {MAX_PAGES} pages"))?),
		};
		let starts = source["starts"].as_str().map(str::trim).filter(|words| !words.is_empty()).ok_or("starts must hold the problem's first words")?;
		let ends = source["ends"].as_str().map(str::trim).filter(|words| !words.is_empty());
		// Taken before the pages are read: a file that changes in between then counts as changed,
		// and its new version is never taken for the one the piece was cut from.
		let version = pdf_version(Path::new(&path)).await;
		// Who is a page off on the first page is off as much on the last.
		let end_from = |number: u32| end_page.map(|end| number + (end - page));
		let look = |number: u32| self.app.pdf.find_piece(Path::new(&path), number, starts.to_owned(), ends.map(str::to_owned), end_from(number), FindWords { starts: find_starts, end: find_end });
		let found = look(page).await.map_err(|why| format!("Page {page} could not be read: {why}"))?;
		let found = match found {
			// A page off by one is a common slip, so words that are nowhere on this page are looked for
			// on the page before and the page after. Words in more than one place, here or there, may
			// start another problem than the one meant, so they are refused.
			Found::Missing { lines, absent } => {
				let beside = if absent { [page.checked_sub(1).filter(|n| *n >= 1), page.checked_add(1)] } else { [None, None] };
				let mut near = Vec::new();
				for number in beside.into_iter().flatten() {
					if let Ok(found @ (Found::Piece(_) | Found::Missing { absent: false, .. })) = look(number).await {
						near.push(found);
					}
				}
				match near.pop() {
					Some(piece @ Found::Piece(_)) if near.is_empty() => piece,
					_ => return Err(format!("\"{starts}\" is not on page {page}, or is on it more than once. Copy the problem's first words exactly as the page prints them. The page's lines:\n{}", lines.join("\n"))),
				}
			}
			found => found,
		};
		let piece = match found {
			Found::Piece(piece) => match cut_short(ends, &piece) {
				Some(why) => return Err(why),
				None => piece,
			},
			// A scan has no words of its own, so the ones the teacher typed stand for them.
			Found::Scan { parts } => Piece { parts, text: typed.unwrap_or_default().to_owned(), labels: Vec::new(), mark: None, goes_on: Vec::new() },
			Found::Missing { .. } => unreachable!("a missing problem was refused above"),
		};
		Ok(json!({ "piece": piece_json(&file_id, version.as_deref(), &piece)?, "text": piece.text }))
	}
}

#[cfg(test)]
mod tests {
	use gs_pdf::PageCrop;
	use gs_pdf::piece::{PieceLabel, PiecePart};

	use super::*;
	use crate::app::test_support::{pdfium_app, scratch_dir};
	use crate::turns::lesson_problems::lesson_problem_list;

	const WORKSHEET: &str = "f_aaaaaaaaaaaa";
	const SCAN: &str = "f_bbbbbbbbbbbb";
	const NOTES: &str = "f_cccccccccccc";
	const OTHER: &str = "f_dddddddddddd";
	const REPEATS: &str = "f_eeeeeeeeeeee";

	/// A space with a worksheet, a solved sheet whose words repeat, a scan and a text file, and a
	/// homework deadline on the worksheet.
	/// None when there is no pdfium to read the PDFs with.
	fn world(label: &str) -> Option<(crate::app::test_support::Scratch, Arc<App>, String, String)> {
		let root = scratch_dir(label);
		let app = pdfium_app(&root)?;
		let space = app.stores.spaces.create_space(&json!({ "name": "Made-up Space" })).unwrap();
		let id = space["id"].str_or_empty().to_owned();
		let dir = app.stores.spaces.files_dir(&id).unwrap();
		std::fs::create_dir_all(&dir).unwrap();
		for (from, to) in [("worksheet.pdf", "worksheet.pdf"), ("repeats.pdf", "repeats.pdf"), ("image-only.pdf", "scan.pdf")] {
			std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../pdf/tests/fixtures").join(from), dir.join(to)).unwrap();
		}
		crate::app::disk::write_file_atomic(&dir.join("notes.txt"), "line one\n").unwrap();
		let file = |id: &str, name: &str| json!({ "id": id, "origin": "copied", "name": name, "path": name, "kind": "study", "contentFp": "0", "status": "ready", "addedAt": "2026-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file(WORKSHEET, "worksheet.pdf"), file(REPEATS, "repeats.pdf"), file(SCAN, "scan.pdf"), file(NOTES, "notes.txt")], &[]).unwrap();
		let deadline = crate::spaces::add_space_deadline(&app, &id, &json!({ "kind": "homework", "name": "Sheet 1", "date": "2026-11-20", "assignmentFileId": WORKSHEET })).unwrap();
		let deadline_id = deadline["id"].str_or_empty().to_owned();
		Some((root, app, id, deadline_id))
	}

	async fn cut(pages: &Arc<dyn ProblemPages>, source: Json, typed: Option<&str>) -> Result<Json, String> {
		pages.find(&source, typed).await
	}

	#[tokio::test]
	async fn a_problem_is_cut_from_a_file_of_the_space() {
		let Some((_root, app, space, _)) = world("pages-cut") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let source = json!({ "fileId": WORKSHEET, "page": 1, "starts": "1. First problem", "ends": "2. Second problem" });
		let shown = cut(&pages, source, None).await.unwrap();
		assert_eq!(shown["piece"]["fileId"].as_str(), Some(WORKSHEET));
		assert_eq!(shown["piece"]["parts"][0]["page"].as_f64(), Some(1.0));
		assert_eq!(shown["piece"]["labels"].items().len(), 2);
		assert_eq!(check_piece(&shown["piece"]).unwrap(), shown["piece"], "what is handed out already holds");
		assert!(shown["text"].str_or_empty().starts_with("1. First problem"));
		// Page 2 is off by one for a problem on page 1: the page before is tried.
		let off = cut(&pages, json!({ "fileId": WORKSHEET, "page": 2, "starts": "1. First problem", "ends": "2. Second problem" }), None).await.unwrap();
		assert_eq!(off["piece"]["parts"][0]["page"].as_f64(), Some(1.0));
		// One asked for a page too early and one a page too late, each ending on the page it starts on.
		for (starts, named, stands) in [("3. Third problem", 1, 2.0), ("2. Second problem", 2, 1.0)] {
			let shown = cut(&pages, json!({ "fileId": WORKSHEET, "page": named, "starts": starts, "endPage": named }), None).await.unwrap();
			assert_eq!((shown["piece"]["parts"].items().len(), shown["piece"]["parts"][0]["page"].as_f64()), (1, Some(stands)), "{starts}");
		}
	}

	#[test]
	fn more_labels_than_a_piece_holds_are_no_parts_and_refuse_nothing() {
		let shown_labels = |count: usize| {
			let labels = (1..=count).map(|n| PieceLabel { label: n.to_string(), page: 1, y: 0.5 }).collect();
			let crop = PageCrop { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
			let piece = Piece { parts: vec![PiecePart { page: 1, crop, aspect: 1.0 }], labels, mark: None, text: String::new(), goes_on: Vec::new() };
			piece_json(WORKSHEET, None, &piece).unwrap()["labels"].items().len()
		};
		assert_eq!((shown_labels(MAX_LABELS), shown_labels(MAX_LABELS + 1)), (MAX_LABELS, 0));
	}

	#[tokio::test]
	async fn words_that_are_not_there_refuse_with_the_pages_lines() {
		let Some((_root, app, space, _)) = world("pages-missing") else { return };
		let why = cut(&problem_pages(&app, Some(&space), None), json!({ "fileId": WORKSHEET, "page": 1, "starts": "4. Fourth problem" }), None).await.unwrap_err();
		assert!(why.starts_with("\"4. Fourth problem\" is not on page 1"), "{why}");
		assert!(why.contains("1. First problem"), "the page's lines follow: {why}");
		let beyond = cut(&problem_pages(&app, Some(&space), None), json!({ "fileId": WORKSHEET, "page": 9, "starts": "1. First problem" }), None).await.unwrap_err();
		assert!(beyond.starts_with("Page 9 could not be read"), "{beyond}");
	}

	#[tokio::test]
	async fn words_in_more_than_one_place_are_refused_and_no_other_problem_is_shown() {
		let Some((_root, app, space, _)) = world("pages-twice") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let source = |page: u32, starts: &str| json!({ "fileId": REPEATS, "page": page, "starts": starts, "ends": "Solution" });
		// Twice on page 1, and once on page 2.
		let twice = cut(&pages, source(1, "Find the area"), None).await.unwrap_err();
		assert!(twice.contains("is on it more than once") && twice.contains("Find the area of a circle"), "{twice}");
		for page in [2, 3] {
			let shown = cut(&pages, source(page, "Find the area"), None).await.unwrap();
			assert_eq!(shown["piece"]["parts"][0]["page"].as_f64(), Some(2.0), "named page {page}");
		}
		// Not on page 2, and once on each page beside it.
		assert!(cut(&pages, source(2, "Show your work"), None).await.unwrap_err().starts_with("\"Show your work\" is not on page 2"));
	}

	#[tokio::test]
	async fn a_problem_ends_at_the_first_of_the_solutions_below_it() {
		let Some((_root, app, space, _)) = world("pages-solution") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let shown = cut(&pages, json!({ "fileId": REPEATS, "page": 1, "starts": "Find the area of a square", "ends": "Solution" }), None).await.unwrap();
		assert_eq!(shown["text"].as_str(), Some("Find the area of a square with sides of 4 cm."));
		assert_eq!(shown["piece"]["parts"].items().len(), 1);
		// The first solution stands 112 points under the top of a page 792 points tall.
		let bottom = shown["piece"]["parts"][0]["crop"][3].as_f64().unwrap();
		assert!(bottom < 112.0 / 792.0, "{bottom}");
		// The end is on the next page, twice.
		let onto_next = cut(&pages, json!({ "fileId": REPEATS, "page": 1, "starts": "Find the area of a circle", "ends": "Checked answer" }), None).await.unwrap();
		assert!(onto_next["text"].str_or_empty().ends_with("Solution: the area is 6."), "{onto_next:?}");
	}

	#[tokio::test]
	async fn a_problem_that_may_go_on_over_the_next_page_is_not_cut_without_a_word() {
		let Some((_root, app, space, _)) = world("pages-go-on") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let source = |fields: Json| {
			let mut source = json!({ "fileId": WORKSHEET, "page": 1, "starts": "2. Second problem" });
			source.as_obj_mut().unwrap().extend(fields.as_obj().unwrap().clone());
			source
		};
		let why = cut(&pages, source(json!({})), None).await.unwrap_err();
		assert!(why.starts_with("The problem would be cut at the end of page 1, and page 2 goes on with:\n(a) Show that every list is sorted."), "{why}");
		let lost = cut(&pages, source(json!({ "ends": "9. No such problem" })), None).await.unwrap_err();
		assert_eq!(lost, format!("\"9. No such problem\" was not found after the problem's start. {why}"));

		let parts = async |end_page: u32| cut(&pages, source(json!({ "endPage": end_page })), None).await.map(|shown| shown["piece"]["parts"].items().len());
		assert_eq!((parts(2).await, parts(1).await), (Ok(2), Ok(1)));
		for wrong in [0, 5] {
			assert_eq!(parts(wrong).await, Err("endPage must be a page from 1 to 4: a problem is shown over at most 4 pages".to_owned()));
		}
		let last = cut(&pages, json!({ "fileId": WORKSHEET, "page": 2, "starts": "3. Third problem" }), None).await.unwrap();
		assert_eq!(last["piece"]["parts"].items().len(), 1, "nothing comes after the file's last page");
	}

	#[tokio::test]
	async fn a_scan_is_shown_whole_with_the_words_the_teacher_typed() {
		let Some((_root, app, space, _)) = world("pages-scan") else { return };
		let shown = cut(&problem_pages(&app, Some(&space), None), json!({ "fileId": SCAN, "page": 1, "starts": "anything" }), Some("Typed words")).await.unwrap();
		assert_eq!(shown["piece"]["parts"][0]["crop"], json!([0, 0, 1, 1]));
		assert_eq!(shown["text"].as_str(), Some("Typed words"));
		let bare = cut(&problem_pages(&app, Some(&space), None), json!({ "fileId": SCAN, "page": 1, "starts": "anything" }), None).await.unwrap();
		assert_eq!(bare["text"].as_str(), Some(""));
	}

	#[tokio::test]
	async fn a_problem_that_goes_on_over_the_next_page_of_a_scan_shows_both_pages() {
		let Some((_root, app, space, _)) = world("pages-scan-on") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let shown = async |end_page: Json| {
			let shown = cut(&pages, json!({ "fileId": SCAN, "page": 1, "starts": "anything", "endPage": end_page }), Some("Typed words")).await.unwrap();
			assert_eq!(shown["text"].as_str(), Some("Typed words"));
			shown["piece"]["parts"].items().iter().map(|part| (part["page"].clone(), part["crop"].clone())).collect::<Vec<_>>()
		};
		let whole = |page: u32| (json!(page), json!([0, 0, 1, 1]));
		assert_eq!(shown(json!(2)).await, [whole(1), whole(2)]);
		assert_eq!(shown(Json::Null).await, [whole(1)], "nothing says that it goes on");
	}

	#[tokio::test]
	async fn a_file_that_is_not_a_pdf_of_the_lessons_space_is_refused_in_words() {
		let Some((_root, app, space, deadline)) = world("pages-refuse") else { return };
		let source = |file: Json| json!({ "fileId": file, "page": 1, "starts": "1. First problem", "ends": "2. Second problem" });
		let in_space = problem_pages(&app, Some(&space), None);
		assert!(cut(&in_space, source(json!(NOTES)), None).await.unwrap_err().contains("is not a PDF"));
		assert!(cut(&in_space, source(json!(OTHER)), None).await.unwrap_err().contains("is not a file of this lesson's space"));
		assert!(cut(&in_space, source(Json::Null), None).await.unwrap_err().contains("this deadline has no assignment file"));
		assert!(cut(&problem_pages(&app, None, None), source(json!(WORKSHEET)), None).await.unwrap_err().contains("not in a space"));
		// A homework session with no fileId reads the deadline's assignment file.
		let homework = problem_pages(&app, Some(&space), Some(&deadline));
		assert_eq!(cut(&homework, source(Json::Null), None).await.unwrap()["piece"]["fileId"].as_str(), Some(WORKSHEET));
	}

	#[tokio::test]
	async fn a_posted_piece_is_kept_with_its_deadline() {
		let Some((_root, app, space, deadline)) = world("pages-kept") else { return };
		let shown = cut(&problem_pages(&app, Some(&space), Some(&deadline)), json!({ "page": 1, "starts": "1. First problem", "ends": "2. Second problem" }), None).await.unwrap();
		let homework = lesson_problem_list(&app, &json!({ "kind": "homework", "spaceId": space, "deadlineId": deadline })).unwrap();
		assert_eq!(homework.post(&[json!({ "number": "1", "title": "First", "text": shown["text"], "piece": shown["piece"] })]), None);
		let kept = homework.problems();
		assert_eq!((kept[0]["piece"].clone(), kept[0].get("page")), (shown["piece"].clone(), None));
		let record = app.stores.spaces.get_space(&space).unwrap();
		let sheet = record["files"].items().iter().find(|f| f["id"].as_str() == Some(WORKSHEET)).unwrap();
		assert_eq!(sheet["problems"][0]["piece"], shown["piece"], "kept on the assignment file");
	}

	#[tokio::test]
	async fn a_piece_of_a_pdf_that_changed_is_not_shown_at_its_old_place() {
		let Some((_root, app, space, _)) = world("pages-changed") else { return };
		let pages = problem_pages(&app, Some(&space), None);
		let shown = cut(&pages, json!({ "fileId": WORKSHEET, "page": 1, "starts": "1. First problem", "ends": "2. Second problem" }), None).await.unwrap();
		let scan = cut(&pages, json!({ "fileId": SCAN, "page": 1, "starts": "anything" }), Some("Typed words")).await.unwrap();
		assert_eq!((pages.changed(&shown["piece"]).await, pages.changed(&scan["piece"]).await), (None, None));
		let dir = app.stores.spaces.files_dir(&space).unwrap();
		for name in ["worksheet.pdf", "scan.pdf"] {
			std::fs::copy(dir.join("repeats.pdf"), dir.join(name)).unwrap();
		}
		for piece in [&shown["piece"], &scan["piece"]] {
			let why = pages.changed(piece).await.expect("another version is on disk");
			assert!(why.contains("post_problems"), "{why}");
		}
		let mut unversioned = shown["piece"].clone();
		unversioned.as_obj_mut().unwrap().remove("contentFp");
		assert_eq!(pages.changed(&unversioned).await, None, "a piece kept without its version still opens");
	}
}
