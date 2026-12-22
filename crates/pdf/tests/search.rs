//! Searching for words a page breaks over two lines.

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
