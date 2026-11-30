//! Cross-platform PDF printing: native macOS PDFKit print sheet attached to the GPUI window, and
//! default system PDF viewer handoff on Windows and Linux.

use std::path::Path;

use gpui_kit::Window;

/// Prints the PDF at `pdf_path` from `window`. On macOS this opens a modal PDFKit print sheet on
/// the window; elsewhere it opens the PDF in the system's default viewer.
pub(crate) fn print_pdf(window: &Window, pdf_path: &Path) -> Result<(), String> {
	if !pdf_path.is_absolute() || std::fs::metadata(pdf_path).is_err() {
		return Err("This file is no longer on this computer.".to_owned());
	}
	#[cfg(target_os = "macos")]
	{
		super::mac::print::print_window_pdf(window, pdf_path)
	}
	#[cfg(not(target_os = "macos"))]
	{
		let _ = window;
		super::open::open_path(&pdf_path.to_string_lossy())
	}
}
