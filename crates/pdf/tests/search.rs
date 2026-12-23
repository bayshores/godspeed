//! Searching for words a page breaks over two lines, or holds in look-alike characters.

mod common;

use common::{fixture, pdf};

/// The page and line of each hit for the plain words `query`.
async fn places(pdf: &gs_pdf::Pdf, name: &str, query: &str) -> Vec<(u32, u32)> {
	let hits = pdf.pdf_search(&fixture(name), query, None, true).await.unwrap();
	hits.iter().map(|hit| (hit.page, hit.line)).collect()
}

#[tokio::test]
async fn words_over_a_line_end_are_one_hit_on_the_first_line() {
	let Some(pdf) = pdf() else { return };
	assert_eq!(places(&pdf, "hyphen.pdf", "representation of the graph").await, [(1, 1)], "a word split at the line end");
	assert_eq!(places(&pdf, "two-lines.pdf", "page second line").await, [(1, 1)], "a phrase over the line end");
	assert_eq!(places(&pdf, "two-lines.pdf", "second line").await, [(1, 2)], "a line that matches alone");
}

#[tokio::test]
async fn words_a_page_holds_as_radicals_are_found_as_ordinary_characters() {
	let Some(pdf) = pdf() else { return };
	// The page's character table names U+2F47, U+672C, U+2F08 and U+2EC4.
	assert_eq!(pdf.pdf_extract(&fixture("radicals.pdf"), "all").await.unwrap(), "--- Page 1 ---\n日本人西");
	assert_eq!(places(&pdf, "radicals.pdf", "日本").await, [(1, 1)]);
}
