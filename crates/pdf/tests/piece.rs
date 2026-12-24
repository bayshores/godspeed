//! Finding one printed problem on its page and drawing that piece, on a two-page worksheet: a
//! title, three problems (the second runs onto page 2) and a page number at each foot. A second
//! file has a one-line part at a page's foot, pages in two columns and a page's head on its own. A
//! third labels its problems with a word, with points beside the number or with a part's letter.

mod common;

use common::{fixture, pdf};
use gs_base::fsx::{WorkFolder, write_atomic};
use gs_pdf::piece::PiecePart;
use gs_pdf::test_support::pdf_of;
use gs_pdf::{FindWords, Found, PageCrop, Pdf, Piece};

/// Plain search. The fixtures are ASCII, so bytes are UTF-16 units.
const FIND: FindWords = FindWords {
	starts: |text, words| text.match_indices(words).map(|(at, _)| (at, at + words.len())).collect(),
	end: |text, words, after| text[after..].find(words).map(|at| (after + at, after + at + words.len())),
};

async fn piece(starts: &str, ends: Option<&str>) -> Option<Piece> {
	piece_in("worksheet.pdf", 1, starts, ends).await
}

async fn piece_in(file: &str, page: u32, starts: &str, ends: Option<&str>) -> Option<Piece> {
	piece_to(file, page, starts, ends, None).await
}

async fn piece_to(file: &str, page: u32, starts: &str, ends: Option<&str>, end_page: Option<u32>) -> Option<Piece> {
	let pdf = pdf()?;
	match pdf.find_piece(&fixture(file), page, starts.to_owned(), ends.map(str::to_owned), end_page, FIND).await.unwrap() {
		Found::Piece(piece) => Some(piece),
		other => panic!("{other:?}"),
	}
}

#[tokio::test]
async fn a_problem_is_cut_from_its_first_words_to_the_next_problem() {
	let Some(first) = piece("1. First problem", Some("2. Second problem")).await else { return };
	let Some(second) = piece("2. Second problem", Some("3. Third problem")).await else { return };
	assert_eq!(first.parts.len(), 1);
	let crop = first.parts[0].crop;
	assert!(crop.top > 0.1 && crop.top < 0.15, "under the title: {crop:?}");
	assert!(crop.bottom > 0.19 && crop.bottom <= second.parts[0].crop.top + 0.03, "{crop:?} then {:?}", second.parts[0].crop);
	assert!(crop.left > 0.05 && crop.left < 0.12 && crop.right > 0.5 && crop.right < 0.9, "the page's print, with a little air: {crop:?}");
	assert_eq!(first.text, "1. First problem: a fair coin is flipped three times.\n(a) How many outcomes are there?\n(b) What is the chance of f(b) heads exactly twice?");
	assert_eq!(first.labels.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["a", "b"]);
	assert!(first.labels[0].y > crop.top && first.labels[1].y > first.labels[0].y && first.labels[1].y < crop.bottom);
	assert_eq!((first.mark, first.parts[0].aspect), (None, 612.0 / 792.0));
}

#[tokio::test]
async fn a_problem_runs_onto_the_next_page_without_page_numbers_or_running_heads() {
	let Some(second) = piece("2. Second problem", Some("3. Third problem")).await else { return };
	assert_eq!(second.parts.iter().map(|p| p.page).collect::<Vec<_>>(), [1, 2]);
	assert!(second.parts[0].crop.bottom < 0.5, "the page number at the foot is left out: {:?}", second.parts[0].crop);
	assert!(second.parts[1].crop.top > 0.06, "the running head is left out: {:?}", second.parts[1].crop);
	assert!(second.parts[1].crop.bottom < 0.2, "it ends before problem 3: {:?}", second.parts[1].crop);
	assert!(second.text.ends_with("(b) Show that the loop ends."), "{}", second.text);
	assert_eq!(second.labels.iter().map(|l| (l.label.as_str(), l.page)).collect::<Vec<_>>(), [("a", 2), ("b", 2)]);
}

/// The pages of a piece, with whether each is shown whole.
fn pages(piece: &Piece) -> Vec<(u32, bool)> {
	piece.parts.iter().map(|part| (part.page, part.crop == PageCrop::WHOLE)).collect()
}

#[tokio::test]
async fn a_one_line_part_at_a_page_end_is_not_a_page_number_or_a_running_head() {
	let Some(first) = piece_in("columns.pdf", 1, "1. First problem", Some("2. Second problem")).await else { return };
	assert_eq!(pages(&first), [(1, false), (2, false)]);
	assert!(first.parts[0].crop.bottom > 0.9, "part (b) at the foot is kept: {:?}", first.parts[0].crop);
	assert!(first.parts[1].crop.top < 0.06, "part (c) at the top is kept: {:?}", first.parts[1].crop);
	assert_eq!(first.labels.iter().map(|l| (l.label.as_str(), l.page)).collect::<Vec<_>>(), [("a", 1), ("b", 1), ("c", 2)]);
}

#[tokio::test]
async fn a_problem_that_goes_on_in_the_other_column_is_shown_as_its_whole_page() {
	let Some(third) = piece_in("columns.pdf", 3, "3. Third problem", Some("4. Fourth problem")).await else { return };
	assert_eq!(pages(&third), [(3, true)], "the next problem starts lower, in the other column");
	let mark = third.mark.expect("the whole page has a mark");
	assert!(mark.x < 0.2 && mark.y > 0.4 && mark.y < 0.5 && mark.w < 0.4, "the mark is on its first line: {mark:?}");
	assert!(third.text.ends_with("Find that count."), "{}", third.text);

	let Some(last) = piece_in("columns.pdf", 3, "3. Third problem", None).await else { return };
	assert_eq!((pages(&last), last.mark), (vec![(3, true)], Some(mark)), "nothing ends it on its page");

	let Some(fourth) = piece_in("columns.pdf", 3, "4. Fourth problem", Some("5. Fifth problem")).await else { return };
	assert_eq!((pages(&fourth), fourth.mark), (vec![(3, false), (4, true)], None), "it goes on below the next problem's start");
	assert!(fourth.text.ends_with("Count the branches."), "{}", fourth.text);
}

#[tokio::test]
async fn a_page_with_only_a_running_head_before_the_next_problem_adds_nothing() {
	let Some(fifth) = piece_in("columns.pdf", 4, "5. Fifth problem", Some("6. Sixth problem")).await else { return };
	assert_eq!(pages(&fifth), [(4, false)]);
	assert_eq!(fifth.text, "5. Fifth problem: sort\nthe list.", "no page number and no running head");
}

#[tokio::test]
async fn the_next_problems_number_is_not_the_problems_own_last_line() {
	let Some(with) = piece("1. First problem", Some("2. Second problem")).await else { return };
	let Some(without) = piece("1. First problem", Some("Second problem")).await else { return };
	assert_eq!(without, with);
}

#[tokio::test]
async fn a_label_of_more_than_a_number_is_not_the_problems_own_last_line() {
	let labels = [
		(1, "Problem 1.", "Problem 2.", "Prove that"),
		(1, "Problem 2.", "3. (10 points)", "Count the steps"),
		(1, "3. (10 points)", "Problem 4.", "Show that"),
		(3, "1(a)", "1(b)", "State the limit"),
		(3, "1(b)", "(c)", "Draw the graph"),
		(3, "(c)", "Exercise 4b", "Compare the two"),
		(3, "Exercise 4b", "Problem 5a.", "Write the sum"),
	];
	for (page, starts, label, words) in labels {
		let Some(with) = piece_in("labels.pdf", page, starts, Some(label)).await else { return };
		let Some(without) = piece_in("labels.pdf", page, starts, Some(words)).await else { return };
		assert_eq!((pages(&without), without.mark), (vec![(page, false)], None), "{starts} ends before {label}");
		assert_eq!(without, with, "{starts}");
	}
}

#[tokio::test]
async fn without_an_end_a_problem_ends_with_its_page() {
	let Some(first) = piece("1. First problem", None).await else { return };
	let Some(lost) = piece("1. First problem", Some("9. No such problem")).await else { return };
	assert_eq!(first, lost);
	assert_eq!(first.parts.len(), 1);
	assert!(first.parts[0].crop.bottom > 0.25 && first.parts[0].crop.bottom < 0.5, "{:?}", first.parts[0].crop);
}

#[tokio::test]
async fn a_problem_with_nothing_printed_after_it_ends_with_the_named_page() {
	let Some(cut) = piece("2. Second problem", None).await else { return };
	assert_eq!((pages(&cut), cut.labels.len()), (vec![(1, false)], 0));
	assert_eq!(cut.goes_on, ["(a) Show that every list is sorted.", "(b) Show that the loop ends.", "3. Third problem: count the handshakes."], "without the running head");
	let Some(lost) = piece("2. Second problem", Some("9. No such problem")).await else { return };
	assert_eq!(lost, cut);

	for ends in [None, Some("9. No such problem")] {
		let Some(whole) = piece_to("worksheet.pdf", 1, "2. Second problem", ends, Some(2)).await else { return };
		assert_eq!(pages(&whole), [(1, false), (2, false)]);
		assert_eq!(whole.labels.iter().map(|l| (l.label.as_str(), l.page)).collect::<Vec<_>>(), [("a", 2), ("b", 2)]);
		assert!(whole.text.ends_with("3. Third problem: count the handshakes.") && whole.goes_on.is_empty(), "{whole:?}");
	}

	let Some(short) = piece_to("worksheet.pdf", 1, "2. Second problem", None, Some(1)).await else { return };
	assert_eq!(short, Piece { goes_on: Vec::new(), ..cut });
	let Some(ended) = piece_to("worksheet.pdf", 1, "2. Second problem", Some("3. Third problem"), Some(2)).await else { return };
	assert!(ended.text.ends_with("(b) Show that the loop ends.") && ended.goes_on.is_empty(), "the words that follow it end it first: {ended:?}");
}

/// A letter page shown whole.
fn whole_page(page: u32) -> PiecePart {
	PiecePart { page, crop: PageCrop::WHOLE, aspect: 612.0 / 792.0 }
}

#[tokio::test]
async fn a_scan_is_its_pages_up_to_the_named_one_each_whole() {
	let Some(pdf) = pdf() else { return };
	// The file has two pages, so the last named page is past its end.
	for (end_page, shown) in [(1, vec![1]), (2, vec![1, 2]), (4, vec![1, 2])] {
		let found = pdf.find_piece(&fixture("image-only.pdf"), 1, "anything".to_owned(), Some("the next".to_owned()), Some(end_page), FIND).await;
		assert_eq!(found, Ok(Found::Scan { parts: shown.into_iter().map(whole_page).collect() }), "pages 1 to {end_page}");
	}
}

#[tokio::test]
async fn words_that_are_not_on_the_page_give_its_lines_and_a_scan_says_so() {
	let Some(pdf) = pdf() else { return };
	let missing = pdf.find_piece(&fixture("worksheet.pdf"), 1, "4. Fourth".to_owned(), None, None, FIND).await.unwrap();
	let Found::Missing { lines, absent: true } = missing else { panic!("{missing:?}") };
	assert_eq!(lines[1], "1. First problem: a fair coin is flipped three times.");
	assert_eq!(pdf.find_piece(&fixture("image-only.pdf"), 1, "anything".to_owned(), None, None, FIND).await, Ok(Found::Scan { parts: vec![whole_page(1)] }));
	assert_eq!(pdf.find_piece(&fixture("worksheet.pdf"), 9, "1. First".to_owned(), None, None, FIND).await, Err("Invalid page request.".to_owned()));
}

#[tokio::test]
async fn a_piece_is_drawn_at_the_asked_width_and_recolored_with_an_ink() {
	let Some(first) = piece("1. First problem", Some("2. Second problem")).await else { return };
	let Some(pdf) = pdf() else { return };
	let crop = first.parts[0].crop;
	let printed = image::load_from_memory(&pdf.render_page_piece(&fixture("worksheet.pdf"), 1, crop, 600, None).await.unwrap()).unwrap().to_rgba8();
	assert!((598..=604).contains(&printed.width()), "{}", printed.width());
	assert!(printed.pixels().all(|p| p[3] == 255) && printed.get_pixel(0, 0).0 == [255; 4]);
	let themed = image::load_from_memory(&pdf.render_page_piece(&fixture("worksheet.pdf"), 1, crop, 600, Some([230, 228, 220])).await.unwrap()).unwrap().to_rgba8();
	assert_eq!(themed.dimensions(), printed.dimensions());
	assert_eq!(themed.get_pixel(0, 0)[3], 0, "the paper is see-through");
	let inked = themed.pixels().filter(|p| p[3] > 200).count();
	assert!(inked > 200 && themed.pixels().filter(|p| p[3] > 200).all(|p| p[0] > 200), "{inked} pixels of light ink");
	for bad in [PageCrop { left: f64::NAN, ..crop }, PageCrop { right: crop.left, ..crop }, PageCrop { bottom: 1.5, ..crop }] {
		assert_eq!(pdf.render_page_piece(&fixture("worksheet.pdf"), 1, bad, 600, None).await, Err("Page 1 has no such piece.".to_owned()));
	}
}

/// The size of the picture of `crop`, asked for 960 pixels wide, on an empty page of `width` by
/// `height` points.
async fn drawn_size(pdf: &Pdf, width: u32, height: u32, crop: PageCrop) -> (u32, u32) {
	let objects = ["<< /Type /Catalog /Pages 2 0 R >>".to_owned(), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(), format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] >>")];
	let folder = WorkFolder::create(&std::env::temp_dir(), "gs-pdf-piece-").unwrap();
	let file = folder.path().join("long.pdf");
	write_atomic(&file, &pdf_of(&objects), None).unwrap();
	image::load_from_memory(&pdf.render_page_piece(&file, 1, crop, 960, None).await.unwrap()).unwrap().to_rgba8().dimensions()
}

#[tokio::test]
async fn a_piece_of_a_long_page_is_as_wide_as_asked() {
	let Some(pdf) = pdf() else { return };
	let (width, height) = drawn_size(&pdf, 612, 6000, PageCrop { top: 0.10, bottom: 0.15, ..PageCrop::WHOLE }).await;
	assert!((958..=964).contains(&width) && (468..=476).contains(&height), "{width} by {height}");
	let (width, height) = drawn_size(&pdf, 200, 14_400, PageCrop::WHOLE).await;
	assert!(width > 200 && (15_900..=16_384).contains(&height), "a graphics card can take it: {width} by {height}");
}
