//! Answers typed in a PDF's form, and text boxes and notes added to it, are read with the page.

mod common;

use std::path::{Path, PathBuf};

use common::{fixture, pdf};
use gs_pdf::test_support::written_pdf;

/// A PDF in the system's temp folder, removed on drop.
struct Made(PathBuf);

impl Made {
	fn new(bytes: &[u8]) -> Made {
		let file = std::env::temp_dir().join(format!("gs-pdf-written-{}.pdf", gs_base::ids::uuid()));
		gs_base::fsx::write_atomic(&file, bytes, None).unwrap();
		Made(file)
	}
}

impl Drop for Made {
	fn drop(&mut self) {
		let _ = std::fs::remove_file(&self.0);
	}
}

const WRITTEN: &str = "[Written on this page]\nParis\nTicked: agree (On)\nLyon\nBlue\nsee p. 3\nIs this right?\nWhich year?";

async fn written_count(pdf: &gs_pdf::Pdf, file: &Path) -> usize {
	pdf.pdf_info(file).await.unwrap().pages[0].written_count
}

#[tokio::test]
async fn answers_and_notes_are_read_after_the_pages_own_text() {
	let Some(pdf) = pdf() else { return };
	let sheet = Made::new(&written_pdf("Capital of France?"));
	assert_eq!(pdf.pdf_extract(&sheet.0, "all").await.unwrap(), format!("--- Page 1 ---\nCapital of France?\n{WRITTEN}"));
	let hits = pdf.pdf_search(&sheet.0, "paris", Some(0.0), true).await.unwrap();
	assert_eq!(hits.iter().map(|hit| hit.context.as_str()).collect::<Vec<_>>(), [">>> Paris"]);
	assert_eq!(written_count(&pdf, &sheet.0).await, 7);

	let scan = Made::new(&written_pdf(""));
	assert_eq!(pdf.pdf_extract(&scan.0, "1").await.unwrap(), format!("--- Page 1 ---\n{WRITTEN}"));
	assert_eq!(written_count(&pdf, &fixture("two-lines.pdf")).await, 0);
}

#[tokio::test]
async fn quote_marks_look_only_in_the_pages_own_text() {
	let Some(pdf) = pdf() else { return };
	let sheet = Made::new(&written_pdf("Capital of France?"));
	let boxes = pdf.quote_boxes(&sheet.0, 1, |text| (text == "Capital of France?").then_some((11, 17))).await.unwrap();
	assert_eq!(boxes.len(), 1, "{boxes:?}");
}
