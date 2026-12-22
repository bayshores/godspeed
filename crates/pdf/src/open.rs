//! Opening a PDF and its pages the way pdf-ops.ts and headless.ts do, with pdf.js's error texts,
//! except a locked file's, which says what to do.

use std::io;
use std::path::Path;

use gs_base::config::resolve;
use gs_base::fsx::{DATALESS_FILE_ERROR, is_dataless_file, node_error_message};
use pdfium_render::prelude::{PdfDocument, PdfPage, PdfPageRenderRotation, PdfPoints, Pdfium, PdfiumError, PdfiumInternalError};

pub(crate) const INVALID: &str = "Invalid PDF structure.";
/// The error of a PDF that opens only with a password.
pub const LOCKED: &str = "This file is password-protected. Save a copy without a password.";

/// Reads PDF bytes with `fs.promises.readFile` error wording, failing fast on macOS online-only files.
pub(crate) fn read_bytes(file: &Path) -> Result<Vec<u8>, String> {
	if is_dataless_file(file) {
		return Err(DATALESS_FILE_ERROR.to_owned());
	}
	std::fs::read(file).map_err(|e| {
		let syscall = if e.kind() == io::ErrorKind::IsADirectory { "read" } else { "open" };
		node_error_message(&e, syscall, file)
	})
}

/// Reads PDF bytes with `fs.readFileSync(path.resolve(file))` error wording (whose folder error
/// names no path), failing fast on macOS online-only files.
pub(crate) fn read_bytes_resolved(file: &Path) -> Result<Vec<u8>, String> {
	let file = resolve(file);
	if is_dataless_file(&file) {
		return Err(DATALESS_FILE_ERROR.to_owned());
	}
	std::fs::read(&file).map_err(|e| match e.kind() {
		io::ErrorKind::IsADirectory => "EISDIR: illegal operation on a directory, read".to_owned(),
		_ => node_error_message(&e, "open", &file),
	})
}

pub(crate) fn parse(pdfium: &Pdfium, bytes: Vec<u8>) -> Result<PdfDocument<'_>, String> {
	if bytes.is_empty() {
		return Err("The PDF file is empty, i.e. its size is zero bytes.".to_owned());
	}
	pdfium.load_pdf_from_byte_vec(bytes, None).map_err(|e| match e {
		PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => LOCKED.to_owned(),
		_ => INVALID.to_owned(),
	})
}

/// Page `number` counted from 1; the error text for one the document lacks.
pub(crate) fn page<'a>(doc: &PdfDocument<'a>, number: u32) -> Result<PdfPage<'a>, String> {
	if number == 0 || number > page_count(doc) {
		return Err("Invalid page request.".to_owned());
	}
	doc.pages().get((number - 1) as i32).map_err(|_| INVALID.to_owned())
}

pub(crate) fn page_count(doc: &PdfDocument) -> u32 {
	u32::try_from(doc.pages().len()).unwrap_or(0)
}

/// The page's width and height in points as pdf.js figures them: the page box in the numbers
/// the PDF wrote, swapped for a sideways page. pdfium keeps single precision, so each corner goes
/// through the shortest decimal that names it (595.28, not 595.2800293) before the subtraction.
pub(crate) fn page_size(page: &PdfPage) -> (f64, f64) {
	let decimal = |points: PdfPoints| points.value.to_string().parse().unwrap_or_else(|_| f64::from(points.value));
	let Ok(view) = page.boundaries().bounding() else { return (decimal(page.width()), decimal(page.height())) };
	let (width, height) = (decimal(view.bounds.right()) - decimal(view.bounds.left()), decimal(view.bounds.top()) - decimal(view.bounds.bottom()));
	match page.rotation() {
		Ok(PdfPageRenderRotation::Degrees90 | PdfPageRenderRotation::Degrees270) => (height, width),
		_ => (width, height),
	}
}
