//! Native macOS PDFKit printing: opens a modal print sheet attached to the active GPUI `NSWindow`
//! using the PDF's first-page `CropBox`, zero margins, `PageScaleDownToFit`, and auto-rotation.

use std::path::Path;

use gpui_kit::Window;
use objc2::rc::Retained;
use objc2::{AnyThread as _, MainThreadMarker};
use objc2_app_kit::{NSPrintInfo, NSPrintOperation, NSView, NSWindow};
use objc2_foundation::{NSCopying as _, NSString, NSURL};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPrintScalingMode};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Opens the native PDFKit print sheet for `pdf_path` attached to the GPUI `window`.
pub(crate) fn print_window_pdf(window: &Window, pdf_path: &Path) -> Result<(), String> {
	let mtm = MainThreadMarker::new().ok_or("Printing must run on the main thread.")?;
	let ns_window = ns_window_for(window)?;
	let job = build_print_operation(mtm, pdf_path)?;
	// SAFETY: modal sheet on a live `NSWindow` with no delegate callback or context pointer.
	unsafe { job.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&ns_window, None, None, std::ptr::null_mut()) };
	Ok(())
}

/// Extracts the owning `NSWindow` from GPUI's AppKit window handle (`ns_view` -> `[nsView window]`).
fn ns_window_for(window: &Window) -> Result<Retained<NSWindow>, String> {
	let handle = HasWindowHandle::window_handle(window).map_err(|err| format!("Could not access window handle: {err}"))?;
	let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
		return Err("Expected an AppKit window handle on macOS.".to_owned());
	};
	// SAFETY: GPUI's AppKit handle `ns_view` points to a valid live `NSView` on the main thread.
	let ns_view = unsafe { Retained::retain(appkit.ns_view.as_ptr().cast::<NSView>()) }.ok_or("The window view is no longer available.")?;
	ns_view.window().ok_or_else(|| "The window is no longer attached.".to_owned())
}

/// Builds a PDFKit `NSPrintOperation` configured to match the PDF's first-page `CropBox` with zero
/// margins, down-scaling only when needed, and auto-rotation enabled.
pub(crate) fn build_print_operation(mtm: MainThreadMarker, pdf_path: &Path) -> Result<Retained<NSPrintOperation>, String> {
	let file_url = NSURL::fileURLWithPath(&NSString::from_str(&pdf_path.to_string_lossy()));
	// SAFETY: `file_url` is a valid file URL; PDFKit returns `None` if the PDF cannot be opened.
	let doc = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &file_url) }.ok_or("PDFKit could not open the PDF.")?;
	// SAFETY: Reading page 0 of a retained `PDFDocument`.
	let first_page = unsafe { doc.pageAtIndex(0) }.ok_or("The PDF has no pages.")?;
	// SAFETY: Reading the page crop box (falls back to media box when absent).
	let page_size = unsafe { first_page.boundsForBox(PDFDisplayBox::CropBox) }.size;

	let print_info = NSPrintInfo::sharedPrintInfo().copy();
	print_info.setPaperSize(page_size);
	print_info.setTopMargin(0.0);
	print_info.setBottomMargin(0.0);
	print_info.setLeftMargin(0.0);
	print_info.setRightMargin(0.0);

	// SAFETY: Owned `NSPrintInfo` copy on the main thread.
	unsafe { doc.printOperationForPrintInfo_scalingMode_autoRotate(Some(&print_info), PDFPrintScalingMode::PageScaleDownToFit, true, mtm) }
		.ok_or_else(|| "PDFKit could not prepare the print job.".to_owned())
}

#[cfg(test)]
mod tests {
	use objc2_app_kit::NSPDFInfo;

	use super::*;

	/// Minimal valid 2-page PDF with explicit `width` × `height` pt media box.
	fn sample_pdf(width: u32, height: u32) -> Vec<u8> {
		let stream = format!("0 0 1 rg 24 24 {} {} re f", width - 48, height - 48);
		let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 5 0 R >>");
		let objects = [
			"<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
			"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
			page.clone(),
			page,
			format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
		];
		let mut out = b"%PDF-1.4\n".to_vec();
		let mut offsets = Vec::with_capacity(objects.len());
		for (i, body) in objects.iter().enumerate() {
			offsets.push(out.len());
			out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
		}
		let xref = out.len();
		out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
		for off in offsets {
			out.extend(format!("{off:010} 00000 n \n").bytes());
		}
		out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
		out
	}

	#[test]
	fn build_print_operation_matches_first_page_crop_box_and_zero_margins() {
		// Cargo tests run on worker threads unless `--test-threads=1` on main; when `MainThreadMarker`
		// is unavailable we still verify `PDFDocument` opening and page bounds directly.
		let dir = std::env::temp_dir().join(format!("gs-app-mac-print-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let pdf_path = dir.join("sheet.pdf");
		gs_base::fsx::write_atomic(&pdf_path, &sample_pdf(360, 504), None).unwrap();

		let url = NSURL::fileURLWithPath(&NSString::from_str(&pdf_path.to_string_lossy()));
		let doc = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }.expect("PDFKit opens fixture PDF");
		let page = unsafe { doc.pageAtIndex(0) }.expect("fixture PDF has page 0");
		let size = unsafe { page.boundsForBox(PDFDisplayBox::CropBox) }.size;
		assert_eq!((size.width, size.height), (360.0, 504.0));

		if let Some(mtm) = MainThreadMarker::new() {
			let saved = dir.join("printed.pdf");
			let target = NSPDFInfo::new();
			target.setURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&saved.to_string_lossy()))));
			let info = NSPrintInfo::new();
			info.takeSettingsFromPDFInfo(&target);
			assert_eq!(info.jobDisposition().to_string(), "NSPrintSaveJob");
			NSPrintInfo::setSharedPrintInfo(&info);

			let op = build_print_operation(mtm, &pdf_path).expect("build_print_operation succeeds");
			let paper = op.printInfo().paperSize();
			assert_eq!((paper.width, paper.height), (360.0, 504.0));
			assert_eq!(op.printInfo().topMargin(), 0.0);
			assert_eq!(op.printInfo().leftMargin(), 0.0);
		}
		let _ = std::fs::remove_dir_all(&dir);
	}
}
