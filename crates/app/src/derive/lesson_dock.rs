//! Pure models for the lesson's docked Document panel, citation jumps and Lesson stats.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_base::text::composed;
use gs_core::contracts::space::display_name;

/// Minimum width of a docked panel beside a lesson.
pub(crate) const DOCK_MIN_W: f32 = 320.0;
/// Width a fresh Document dock opens at, so letter pages read near printed size.
pub(crate) const DOCUMENT_DEFAULT_W: f32 = 520.0;
/// Minimum room the lesson page keeps beside a docked panel.
pub(crate) const SESSION_MIN_W: f32 = 1000.0;
/// Key under which dragged lesson-dock width is stored in `view_state.rs`.
pub(crate) const DOCK_WIDTH_KEY: &str = "lesson-dock";

/// A page is counted as in view once its top passes this share of the viewport height.
const READ_LINE: f32 = 0.4;
/// Room left above a page or highlighted box when scrolling to it.
const MARGIN: f32 = 16.0;
/// Roughly 375 words per printed page so lesson sizes read in pages rather than raw tokens.
const TOKENS_PER_PAGE: f64 = 500.0;

/// Maximum width the docked panel may reach inside a window of `window_w` pt.
pub(crate) fn dock_max_width(window_w: f32) -> f32 {
	(window_w - SESSION_MIN_W).max(DOCK_MIN_W)
}

/// The width a fresh dock opens at in a window of `window_w` pt, kept within the dock's range. It is
/// also where a drag holds the edge and a double-click glides it.
pub(crate) fn dock_first_width(window_w: f32) -> f32 {
	DOCUMENT_DEFAULT_W.min(dock_max_width(window_w)).max(DOCK_MIN_W)
}

/// Clamps `wanted` into `[DOCK_MIN_W, window_w - SESSION_MIN_W]`, rounded to whole points.
pub(crate) fn dock_width(wanted: f32, window_w: f32) -> f32 {
	wanted.min(window_w - SESSION_MIN_W).max(DOCK_MIN_W).round()
}

/// One file listed for the lesson's Document panel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LessonDocument {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) path: Option<SharedString>,
	pub(crate) pdf: bool,
	pub(crate) pages: Option<usize>,
	pub(crate) aspect: Option<f32>,
	/// Another one once the PDF is written over; none while it can't be read.
	pub(crate) version: Option<SharedString>,
}

/// A box on a PDF page, as fractions `[0, 1]` of the page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageBox {
	pub(crate) page: usize,
	pub(crate) aspect: f32,
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

/// Where the open problem sits in one of the lesson's documents.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProblemPlace {
	pub(crate) file_id: SharedString,
	pub(crate) page: usize,
	pub(crate) boxes: Vec<PageBox>,
}

/// The PDF files available in the Document panel's picker, in list order.
pub(crate) fn document_choices(documents: &[LessonDocument]) -> Vec<&LessonDocument> {
	documents.iter().filter(|doc| doc.pdf).collect()
}

/// The PDF currently shown: `picked` while it is still present, else the first PDF, else `None`.
pub(crate) fn shown_document<'a>(documents: &'a [LessonDocument], picked: Option<&str>) -> Option<&'a LessonDocument> {
	let pdfs = document_choices(documents);
	picked.and_then(|id| pdfs.iter().copied().find(|doc| doc.id.as_ref() == id)).or_else(|| pdfs.first().copied())
}

/// Where the open problem sits: the file and the boxes of its printed piece when available, else its
/// page in the list file.
pub(crate) fn problem_place(piece: Option<(SharedString, Vec<PageBox>)>, page: Option<usize>, list_file_id: Option<&str>) -> Option<ProblemPlace> {
	if let Some((file_id, boxes)) = piece
		&& let Some(page) = boxes.first().map(|first| first.page)
	{
		return Some(ProblemPlace { file_id, page, boxes });
	}
	match (page, list_file_id) {
		(Some(page), Some(file_id)) => Some(ProblemPlace { file_id: SharedString::from(file_id.to_owned()), page, boxes: Vec::new() }),
		_ => None,
	}
}

/// Aspect ratio (width over height) for each page of `file_id`: pages holding a problem box use
/// their own aspect, and every other page uses `aspect`.
pub(crate) fn page_aspects(pages: usize, aspect: f32, place: Option<&ProblemPlace>, file_id: &str) -> Vec<f32> {
	let mut own = HashMap::new();
	if let Some(place) = place
		&& place.file_id.as_ref() == file_id
	{
		for box_ in &place.boxes {
			own.insert(box_.page, box_.aspect);
		}
	}
	(1..=pages).map(|page| own.get(&page).copied().unwrap_or(aspect)).collect()
}

/// The 1-based page in view: the last page whose top sits at or above the viewport reading line.
pub(crate) fn page_at(tops: &[f32], scroll_top: f32, view_h: f32) -> usize {
	if tops.is_empty() {
		return 1;
	}
	let line = scroll_top + view_h * READ_LINE;
	let mut at = 0usize;
	for (i, &top) in tops.iter().enumerate() {
		if top <= line {
			at = i;
		}
	}
	(at + 1).min(tops.len())
}

/// Scroll offset that reveals a page (or a highlighted box on it with a third of spare room above).
pub(crate) fn scroll_target(page_top: f32, page_height: f32, box_: Option<&PageBox>, view_h: f32, room: f32) -> f32 {
	let goal = match box_ {
		Some(box_) => {
			let top = page_top + box_.y * page_height;
			let height = box_.h * page_height;
			if height + 2.0 * MARGIN <= view_h {
				top - (view_h - height) / 3.0
			} else {
				top - MARGIN
			}
		}
		None => page_top - MARGIN,
	};
	goal.min(room).max(0.0).round()
}

/// The id of the file a citation names, among `files`, each an id and a name. The cited id decides:
/// two files can share a name, and a renamed file keeps its id. A file removed and added again has a
/// new id, so an unknown id falls back to the name: the whole name, else the name without its
/// extension, which is how the lesson's documents are named.
pub(crate) fn cited_file(file_id: &str, name: &str, files: &[(SharedString, SharedString)]) -> Option<SharedString> {
	let name = composed(name);
	let stem = display_name(&name);
	files
		.iter()
		.find(|(id, _)| id.as_ref() == file_id)
		.or_else(|| files.iter().find(|(_, own)| composed(own).eq_ignore_ascii_case(&name)))
		.or_else(|| {
			files.iter().find(|(_, own)| {
				let own = composed(own);
				own.eq_ignore_ascii_case(&stem) || display_name(&own).eq_ignore_ascii_case(&stem)
			})
		})
		.map(|(id, _)| id.clone())
}

fn page_count(tokens: f64) -> usize {
	((tokens / TOKENS_PER_PAGE).round().max(1.0)) as usize
}

/// `"about 80 pages"` or `"about 1 page"` for a token count.
pub(crate) fn pages_label(tokens: f64) -> String {
	let pages = page_count(tokens);
	if pages == 1 { "about 1 page".to_owned() } else { format!("about {pages} pages") }
}

/// Lesson size against where earlier turns get summarized (`"about 79 of 80 pages"` / `"about 79 pages"`).
pub(crate) fn lesson_size_label(tokens: Option<f64>, summarize_at: Option<f64>) -> Option<String> {
	let tokens = tokens?;
	match summarize_at {
		Some(limit) if limit > 0.0 => Some(format!("about {} of {} pages", page_count(tokens), page_count(limit))),
		_ => Some(pages_label(tokens)),
	}
}

/// Joins unique plan labels with `" + "`, or `"–"` when none are known.
pub(crate) fn plan_cost_label(providers: &[String]) -> String {
	let mut seen = Vec::new();
	for label in providers {
		if !label.is_empty() && !seen.contains(label) {
			seen.push(label.clone());
		}
	}
	if seen.is_empty() { "–".to_owned() } else { seen.join(" + ") }
}

#[cfg(test)]
mod tests {
	use super::*;

	fn doc(id: &str, name: &str, pdf: bool) -> LessonDocument {
		LessonDocument { id: SharedString::from(id.to_owned()), name: SharedString::from(name.to_owned()), path: None, pdf, pages: pdf.then_some(4), aspect: pdf.then_some(0.75), version: None }
	}

	#[test]
	fn a_fresh_dock_opens_at_its_default_kept_within_its_range() {
		assert_eq!(dock_first_width(1700.0), DOCUMENT_DEFAULT_W);
		assert_eq!(dock_first_width(1500.0), 500.0);
		assert_eq!(dock_first_width(1200.0), DOCK_MIN_W);
	}

	#[test]
	fn dock_width_keeps_the_lesson_its_room() {
		assert_eq!(dock_width(400.0, 1500.0), 400.0);
		assert_eq!(dock_width(600.0, 1500.0), 500.0);
		assert_eq!(dock_width(200.0, 1500.0), DOCK_MIN_W);
		assert_eq!(dock_width(400.0, 1200.0), DOCK_MIN_W);
	}

	#[test]
	fn document_choices_shown_document_place_and_aspects_match_document_model() {
		let docs = vec![doc("f_notes", "Notes", false), doc("f_hw", "HW 1", true), doc("f_key", "Key", true)];
		let pdfs = document_choices(&docs);
		assert_eq!(pdfs.len(), 2);
		assert_eq!(pdfs[0].id.as_ref(), "f_hw");
		assert_eq!(shown_document(&docs, Some("f_key")).map(|d| d.id.as_ref()), Some("f_key"));
		assert_eq!(shown_document(&docs, Some("f_gone")).map(|d| d.id.as_ref()), Some("f_hw"));
		assert_eq!(shown_document(&[doc("f_notes", "Notes", false)], None), None);

		let part = |page: usize| PageBox { page, aspect: 1.2, x: 0.1, y: 0.2, w: 0.8, h: 0.4 };
		let place = problem_place(Some((SharedString::from("f_hw"), vec![part(2), part(3)])), Some(1), Some("f_hw")).expect("piece place");
		assert_eq!((place.page, place.boxes.len()), (2, 2));
		assert_eq!(page_aspects(3, 0.75, Some(&place), "f_hw"), vec![0.75, 1.2, 1.2]);
		assert_eq!(page_aspects(3, 0.75, Some(&place), "f_key"), vec![0.75, 0.75, 0.75]);

		let fallback = problem_place(None, Some(3), Some("f_hw")).expect("list fallback");
		assert_eq!(fallback.page, 3);
		assert!(fallback.boxes.is_empty());
	}

	#[test]
	fn a_citation_finds_its_file_by_id_then_by_whole_name_then_without_the_extension() {
		let files = |list: &[(&'static str, &'static str)]| list.iter().map(|(id, name)| (SharedString::from(*id), SharedString::from(*name))).collect::<Vec<_>>();
		let found = |id: &str, name: &str, list: &[(&'static str, &'static str)]| cited_file(id, name, &files(list)).map(|id| id.to_string());

		let weeks = [("f_week1", "slides.pdf"), ("f_week2", "slides.pdf")];
		assert_eq!(found("f_week2", "slides.pdf", &weeks).as_deref(), Some("f_week2"), "two files of one name");
		assert_eq!(found("f_week2", "Old name.pdf", &weeks).as_deref(), Some("f_week2"), "a renamed file");
		let homework = [("f_tex", "Homework 3.tex"), ("f_pdf", "Homework 3.pdf")];
		assert_eq!(found("f_gone", "homework 3.PDF", &homework).as_deref(), Some("f_pdf"), "the whole name before the name without its extension");
		assert_eq!(found("f_gone", "Week 6. Trees.pdf", &[("f_doc", "Week 6. Trees")]).as_deref(), Some("f_doc"), "a document, named without its extension");
		assert_eq!(found("f_gone", "Syllabus.pdf", &homework), None);
		let accented = [("f_cv", "Re\u{301}sume\u{301}.pdf")];
		assert_eq!(found("f_gone", "r\u{e9}sum\u{e9}.pdf", &accented).as_deref(), Some("f_cv"), "a name with separate accents");
		assert_eq!(found("f_gone", "r\u{e9}sum\u{e9}", &accented).as_deref(), Some("f_cv"));
	}

	#[test]
	fn page_at_scroll_target_and_usage_labels() {
		let tops = [0.0, 600.0, 1200.0];
		assert_eq!(page_at(&tops, 0.0, 500.0), 1);
		assert_eq!(page_at(&tops, 400.0, 500.0), 2);
		assert_eq!(page_at(&tops, 1100.0, 500.0), 3);

		assert_eq!(scroll_target(600.0, 800.0, None, 500.0, 1800.0), 584.0);
		let box_ = PageBox { page: 2, aspect: 0.75, x: 0.0, y: 0.25, w: 1.0, h: 0.25 };
		// box top = 800, box height = 200; 200 + 32 <= 500 -> 800 - (500 - 200)/3 = 700
		assert_eq!(scroll_target(600.0, 800.0, Some(&box_), 500.0, 1800.0), 700.0);

		assert_eq!(pages_label(40_000.0), "about 80 pages");
		assert_eq!(pages_label(400.0), "about 1 page");
		assert_eq!(lesson_size_label(Some(39_500.0), Some(40_000.0)).as_deref(), Some("about 79 of 80 pages"));
		assert_eq!(lesson_size_label(Some(39_500.0), None).as_deref(), Some("about 79 pages"));
		assert_eq!(lesson_size_label(None, Some(40_000.0)), None);
		assert_eq!(plan_cost_label(&[]), "–");
		assert_eq!(plan_cost_label(&["Claude Pro".to_owned(), "Claude Pro".to_owned(), "Codex".to_owned()]), "Claude Pro + Codex");
	}
}
