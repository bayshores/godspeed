//! Printing a PDF from the window with the system's own print dialog: the PDFKit sheet on the Mac,
//! the print dialog on Windows (pages drawn by pdfium), and the desktop's print portal on Linux.
//! Off the Mac, when the dialog cannot open, the PDF opens in the default viewer instead.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod win;

use std::path::{Path, PathBuf};

use gpui_kit::{App, Task, Window};

/// A PDF that may be printed: a `.pdf` file inside the folder where cheat sheets' PDFs are, which
/// the services name, by its real path. Only `printable` makes one.
pub(crate) struct Printable(PathBuf);

/// Checks `file` against the folder that may be printed from. Reads files, so it runs off the
/// window's thread.
pub(crate) fn printable(app: &gs_services::App, file: &Path) -> Result<Printable, String> {
	printable_in(file, &gs_services::app::agent_folder::cheat_sheets_dir(app))
}

fn printable_in(file: &Path, folder: &Path) -> Result<Printable, String> {
	let real = |path: &Path| std::fs::canonicalize(path).map(gs_base::fsx::without_long_prefix);
	let file = real(file).map_err(|_| "This file is no longer on this computer.".to_owned())?;
	let inside = real(folder).is_ok_and(|folder| file.starts_with(folder));
	let is_pdf = file.is_file() && file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
	if inside && is_pdf { Ok(Printable(file)) } else { Err(REFUSED.to_owned()) }
}

const REFUSED: &str = "Only a cheat sheet's PDF in the godspeed folder can be printed.";

/// Prints `pdf` from `window`. The task ends when the dialog closes (at once on the Mac, whose
/// sheet keeps itself) with the error to show, if any.
pub(crate) fn print_pdf(window: &Window, app: &gs_services::App, pdf: &Printable, cx: &mut App) -> Task<Result<(), String>> {
	let pdf_path = pdf.0.as_path();
	#[cfg(target_os = "macos")]
	{
		let _ = (app, cx);
		Task::ready(super::mac::print::print_window_pdf(window, pdf_path))
	}
	#[cfg(target_os = "windows")]
	{
		use gpui_kit::AppContext as _;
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

	/// A fresh folder holding `cheat-sheets/`, `data/` and `elsewhere/`, each with a PDF and a
	/// text file.
	fn folders(name: &str) -> PathBuf {
		let root = std::env::temp_dir().join(format!("gs-app-printable-{name}-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&root);
		for folder in ["cheat-sheets", "data", "elsewhere"] {
			std::fs::create_dir_all(root.join(folder)).unwrap();
			gs_base::fsx::write_atomic(&root.join(folder).join("sheet.PDF"), b"%PDF-1.7", None).unwrap();
			gs_base::fsx::write_atomic(&root.join(folder).join("notes.txt"), b"notes", None).unwrap();
		}
		root
	}

	fn check(root: &Path, file: &str) -> Result<PathBuf, String> {
		printable_in(&root.join(file), &root.join("cheat-sheets")).map(|pdf| pdf.0)
	}

	#[test]
	fn a_pdf_in_the_cheat_sheets_folder_prints_by_its_real_path() {
		let root = folders("inside");
		let real = gs_base::fsx::without_long_prefix(std::fs::canonicalize(&root).unwrap());
		assert_eq!(check(&root, "cheat-sheets/sheet.PDF"), Ok(real.join("cheat-sheets/sheet.PDF")));
		assert_eq!(check(&root, "data/../cheat-sheets/sheet.PDF"), Ok(real.join("cheat-sheets/sheet.PDF")));
		let _ = std::fs::remove_dir_all(root);
	}

	#[test]
	fn anything_else_is_refused() {
		let root = folders("outside");
		let refused = Err(REFUSED.to_owned());
		assert_eq!(check(&root, "elsewhere/sheet.PDF"), refused);
		assert_eq!(check(&root, "data/sheet.PDF"), refused);
		assert_eq!(check(&root, "cheat-sheets/../elsewhere/sheet.PDF"), refused);
		assert_eq!(check(&root, "cheat-sheets/notes.txt"), refused);
		assert_eq!(check(&root, "cheat-sheets"), refused);
		assert_eq!(check(&root, "cheat-sheets/gone.pdf"), Err("This file is no longer on this computer.".to_owned()));
		let _ = std::fs::remove_dir_all(root);
	}

	#[cfg(unix)]
	#[test]
	fn a_link_inside_to_a_pdf_outside_is_refused() {
		let root = folders("link");
		std::os::unix::fs::symlink(root.join("elsewhere/sheet.PDF"), root.join("cheat-sheets/linked.pdf")).unwrap();
		assert!(check(&root, "cheat-sheets/linked.pdf").is_err());
		let _ = std::fs::remove_dir_all(root);
	}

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
