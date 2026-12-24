//! Answers typed in a PDF's form, and text boxes and notes added to it, are read with the page, and
//! a drawing on it, such as handwriting, is told of.

mod common;

use std::path::{Path, PathBuf};

use common::{fixture, pdf};
use gs_pdf::test_support::{pdf_of, written_pdf};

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

const INK: &str = "/Subtype /Ink /InkList [[100 600 150 640 200 600]]";
const DRAWN: &str = "Something is drawn on this page, such as handwriting. Only its picture shows it.";

/// A page that says "Name a prime." with these marks added to it.
fn marked_pdf(marks: &[&str]) -> Made {
	let content = "BT /F1 11 Tf 72 740 Td (Name a prime.) Tj ET";
	let places = (6..6 + marks.len()).map(|at| format!("{at} 0 R")).collect::<Vec<_>>().join(" ");
	let mut objects = vec![
		"<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
		"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
		format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [{places}] >>"),
		format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
		"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
	];
	objects.extend(marks.iter().map(|mark| format!("<< /Type /Annot /P 3 0 R /Rect [100 600 200 640] {mark} >>")));
	Made::new(&pdf_of(&objects))
}

#[tokio::test]
async fn a_drawing_without_words_is_counted_and_told_of_once() {
	let Some(pdf) = pdf() else { return };
	let printed = "--- Page 1 ---\nName a prime.";
	let ink = marked_pdf(&[&format!("{INK} /F 4")]);
	assert_eq!(written_count(&pdf, &ink.0).await, 1);
	assert_eq!(pdf.pdf_extract(&ink.0, "1").await.unwrap(), format!("{printed}\n[Written on this page]\n{DRAWN}"));

	let more = marked_pdf(&[&format!("{INK} /F 4 /Contents (seven)"), "/Subtype /Stamp /F 4", "/Subtype /Circle /F 4", "/Subtype /Line /F 4 /L [100 600 200 640]", "/Subtype /Stamp /F 4 /Contents (Graded)"]);
	assert_eq!(written_count(&pdf, &more.0).await, 5, "a drawing with words counts once");
	assert_eq!(pdf.pdf_extract(&more.0, "1").await.unwrap(), format!("{printed}\n[Written on this page]\nseven\nGraded\n{DRAWN}"));

	let read = marked_pdf(&["/Subtype /Highlight /F 4 /QuadPoints [100 640 200 640 100 600 200 600]", &format!("{INK} /F 2")]);
	assert_eq!(written_count(&pdf, &read.0).await, 0, "a plain highlight and a hidden drawing are no answers");
	assert_eq!(pdf.pdf_extract(&read.0, "1").await.unwrap(), printed);
}

#[tokio::test]
async fn quote_marks_look_only_in_the_pages_own_text() {
	let Some(pdf) = pdf() else { return };
	let sheet = Made::new(&written_pdf("Capital of France?"));
	let boxes = pdf.quote_boxes(&sheet.0, 1, |text| (text == "Capital of France?").then_some((11, 17))).await.unwrap();
	assert_eq!(boxes.len(), 1, "{boxes:?}");
}
