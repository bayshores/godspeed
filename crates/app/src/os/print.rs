//! Printing a PDF from the window with the system's own print dialog: the PDFKit sheet on the Mac,
//! the print dialog on Windows (pages drawn by pdfium), and the desktop's print portal on Linux.
//! Off the Mac, when the dialog cannot open, the PDF opens in the default viewer instead.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod win;

use std::path::Path;

use gpui_kit::{App, Task, Window};

/// Prints the PDF at `pdf_path` from `window`. The task ends when the dialog closes (at once on
/// the Mac, whose sheet keeps itself) with the error to show, if any.
pub(crate) fn print_pdf(window: &Window, app: &gs_services::App, pdf_path: &Path, cx: &mut App) -> Task<Result<(), String>> {
	if !pdf_path.is_absolute() || std::fs::metadata(pdf_path).is_err() {
		return Task::ready(Err("This file is no longer on this computer.".to_owned()));
	}
	#[cfg(target_os = "macos")]
	{
		let _ = (app, cx);
		Task::ready(super::mac::print::print_window_pdf(window, pdf_path))
	}
	#[cfg(target_os = "windows")]
	{
		let printed = win::print(window, app.pdf.clone(), pdf_path.to_owned());
		let file = pdf_path.to_owned();
		cx.background_spawn(async move { settle(printed.await, &file) })
	}
	#[cfg(target_os = "linux")]
	{
		let _ = app;
		let printed = linux::print(window, pdf_path.to_owned());
		let file = pdf_path.to_owned();
		cx.spawn(async move |_| settle(printed.await, &file))
	}
}

/// Why printing off the Mac stopped.
#[cfg(not(target_os = "macos"))]
enum Stopped {
	/// The system's dialog could not open; the default viewer opens the PDF instead.
	NoDialog(String),
	/// The learner chose to print and it failed.
	Failed(String),
}

#[cfg(not(target_os = "macos"))]
fn settle(printed: Result<(), Stopped>, file: &Path) -> Result<(), String> {
	match printed {
		Ok(()) => Ok(()),
		Err(Stopped::Failed(why)) => Err(why),
		Err(Stopped::NoDialog(why)) => {
			eprintln!("[print] the print dialog could not open, so the PDF opens in the default viewer: {why}");
			super::open::open_path(&file.to_string_lossy())
		}
	}
}

/// Where a page of `points` (width, height) goes on a printer of `dpi` (across, down) whose
/// printable area is `room` device pixels: its own size, scaled down only to fit, centered.
/// Returns (left, top, width, height) in device pixels.
#[cfg(any(test, target_os = "windows"))]
fn place_page(points: (f64, f64), dpi: (f64, f64), room: (i32, i32)) -> (i32, i32, i32, i32) {
	let natural = (points.0 * dpi.0 / 72.0, points.1 * dpi.1 / 72.0);
	let fit = (f64::from(room.0) / natural.0).min(f64::from(room.1) / natural.1).min(1.0);
	let (width, height) = ((natural.0 * fit).round() as i32, (natural.1 * fit).round() as i32);
	((room.0 - width) / 2, (room.1 - height) / 2, width, height)
}

/// The pages counted from 1 that the dialog's `ranges` (first, last) name in a document of
/// `count` pages, in order, each once, without pages the document lacks.
#[cfg(any(test, target_os = "windows"))]
fn chosen_pages(ranges: &[(u32, u32)], count: u32) -> Vec<u32> {
	let mut pages = Vec::new();
	for &(first, last) in ranges {
		for page in first.max(1)..=last.min(count) {
			if !pages.contains(&page) {
				pages.push(page);
			}
		}
	}
	pages
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_page_that_fits_prints_at_its_own_size_centered() {
		// Letter at 300 dpi is 2550 by 3300; the printable area is a little larger.
		assert_eq!(place_page((612.0, 792.0), (300.0, 300.0), (2600, 3400)), (25, 50, 2550, 3300));
	}

	#[test]
	fn a_page_larger_than_the_paper_scales_down_keeping_its_shape() {
		// A4 on letter's printable area at 600 dpi: the height decides.
		let (left, top, width, height) = place_page((595.0, 842.0), (600.0, 600.0), (4900, 6400));
		assert_eq!((top, height), (0, 6400));
		assert!((f64::from(width) / f64::from(height) - 595.0 / 842.0).abs() < 0.001);
		assert_eq!(left, (4900 - width) / 2);
	}

	#[test]
	fn printer_dots_need_not_be_square() {
		assert_eq!(place_page((72.0, 72.0), (600.0, 300.0), (1000, 1000)), (200, 350, 600, 300));
	}

	#[test]
	fn chosen_pages_keep_order_drop_repeats_and_pages_past_the_end() {
		assert_eq!(chosen_pages(&[(3, 4), (1, 1), (4, 9)], 5), [3, 4, 1, 5]);
		assert_eq!(chosen_pages(&[(0, 2)], 5), [1, 2]);
		assert!(chosen_pages(&[(7, 9)], 5).is_empty());
	}
}
