//! The pdfium library for tests that read real PDFs, shared by the crates that have them.

use std::path::{Path, PathBuf};

use crate::Pdf;

/// What `node scripts/fetch-pdfium.mjs` downloads, for machines that have not set `LH_PDFIUM_PATH`.
const STAGED_COPY: &str = if cfg!(windows) { "pdfium.dll" } else if cfg!(target_os = "macos") { "libpdfium.dylib" } else { "libpdfium.so" };

/// The folder holding the library at `LH_PDFIUM_PATH`, else the one in the repo's `.stage/`. None,
/// with a printed line, when there is no library, so the test skips.
pub fn pdfium_dir() -> Option<PathBuf> {
	let library = std::env::var_os("LH_PDFIUM_PATH").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.stage").join(STAGED_COPY), PathBuf::from);
	if library.is_file() {
		return library.parent().map(Path::to_path_buf);
	}
	assert!(std::env::var_os("CI").is_none(), "pdfium was not found at {} in CI (run node scripts/fetch-pdfium.mjs first)", library.display());
	eprintln!("skipped: pdfium was not found at {} (set LH_PDFIUM_PATH to the library file)", library.display());
	None
}

/// A `Pdf` on the library from `pdfium_dir`, or None when there is none.
pub fn shared_pdf() -> Option<Pdf> {
	pdfium_dir().map(|dir| Pdf::new(&dir))
}

/// A page with `printed` in Helvetica and, written on it, a form's answers ("Paris" typed, "agree"
/// ticked, "Lyon" picked, "Blue" typed as formatted text), a text box, a note and a highlight with
/// a comment. A box left empty, a field left empty, a hidden note, a link and the note's pop-up
/// window are there too.
pub fn written_pdf(printed: &str) -> Vec<u8> {
	let content = format!("BT /F1 11 Tf 72 740 Td ({printed}) Tj ET");
	let field = |kind: &str, at: u32, rest: &str| format!("<< /Type /Annot /Subtype /Widget /F 4 /P 3 0 R /DA (/F1 11 Tf 0 g) /FT /{kind} /Rect [72 {at} 200 {}] {rest} >>", at + 16);
	let note = |kind: &str, at: u32, rest: &str| format!("<< /Type /Annot /Subtype /{kind} /P 3 0 R /Rect [300 {at} 400 {}] {rest} >>", at + 16);
	let form = "<< /Fields [7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R] /DA (/F1 11 Tf 0 g) /DR << /Font << /F1 5 0 R >> >> >>";
	let marks = (7..=18).map(|at| format!("{at} 0 R")).collect::<Vec<_>>().join(" ");
	let objects = [
		format!("<< /Type /Catalog /Pages 2 0 R /AcroForm {form} >>"),
		"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
		format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [{marks}] >>"),
		format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
		"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
		"<< /Type /XObject /Subtype /Form /BBox [0 0 128 16] /Length 0 >>\nstream\n\nendstream".to_owned(),
		field("Tx", 700, "/T (capital) /V (Paris) /AP << /N 6 0 R >>"),
		field("Btn", 680, "/T (agree) /V /On /AS /On /AP << /N << /On 6 0 R /Off 6 0 R >> >>"),
		field("Btn", 660, "/T (disagree) /V /Off /AS /Off /AP << /N << /On 6 0 R /Off 6 0 R >> >>"),
		field("Ch", 640, "/T (city) /Ff 131072 /Opt [(Rome) (Lyon)] /V (Lyon) /AP << /N 6 0 R >>"),
		field("Tx", 620, "/T (color) /Ff 33554432 /V (Blue) /RV (<body><p>Blue</p></body>) /AP << /N 6 0 R >>"),
		field("Tx", 600, "/T (empty) /V () /AP << /N 6 0 R >>"),
		note("FreeText", 700, "/F 4 /DA (/F1 11 Tf 0 g) /Contents (see p. 3)"),
		note("Text", 680, "/F 4 /Contents (Is this right?)"),
		note("Text", 660, "/F 2 /Contents (A hidden note)"),
		note("Link", 640, "/F 4 /Contents (A link)"),
		note("Popup", 620, "/Parent 14 0 R /Contents (Is this right?)"),
		note("Highlight", 600, "/F 4 /QuadPoints [300 616 400 616 300 600 400 600] /Contents (Which year?)"),
	];
	pdf_of(&objects)
}

/// A PDF file of these objects, numbered from 1. The first one is its catalog.
pub fn pdf_of(objects: &[String]) -> Vec<u8> {
	let mut pdf = "%PDF-1.7\n".to_owned();
	let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
	for (at, object) in objects.iter().enumerate() {
		table += &format!("{:010} 00000 n \n", pdf.len());
		pdf += &format!("{} 0 obj\n{object}\nendobj\n", at + 1);
	}
	let start = pdf.len();
	pdf += &format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1);
	pdf.into_bytes()
}
