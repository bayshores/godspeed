//! Windows: the system's print dialog (`PrintDlgExW`) over the window, then each chosen page drawn
//! by pdfium at the printer's resolution (up to 300 dpi) and stretched onto the printer. The dialog
//! and the printer's device context stay on one thread of their own, which waits for each page.
#![expect(unsafe_code, reason = "the print dialog and the printer's drawing calls are Win32 calls, which are unsafe")]

use std::path::{Path, PathBuf};

use gpui_kit::Window;
use gs_pdf::worker::Pdf;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HGLOBAL, HWND, GlobalFree};
use windows::Win32::Graphics::Gdi::{
	BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetBrushOrgEx, SetStretchBltMode,
	StretchDIBits, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Controls::Dialogs::{
	PD_NOCURRENTPAGE, PD_NOSELECTION, PD_PAGENUMS, PD_RESULT_PRINT, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEXW, PRINTPAGERANGE, PrintDlgExW, START_PAGE_GENERAL,
};
use windows::core::PCWSTR;

use super::{Stopped, chosen_pages, place_page};

/// Pages are drawn at the printer's resolution up to this many dots an inch: sharp on paper, and
/// a letter page stays near 34 MB of pixels.
const MOST_DPI: f64 = 300.0;
/// The most page ranges a learner can type in the dialog.
const MOST_RANGES: usize = 16;

/// Opens the print dialog over `window` and prints the pages chosen there. Ends when the dialog
/// is cancelled or the last page went to the printer.
pub(super) fn print(window: &Window, pdf: Pdf, file: PathBuf) -> impl Future<Output = Result<(), Stopped>> + use<> {
	let owner = owner_of(window);
	let (answer, answered) = tokio::sync::oneshot::channel();
	let started = owner.and_then(|owner| {
		std::thread::Builder::new()
			.name("print".into())
			.spawn(move || {
				let _ = answer.send(print_on_this_thread(owner, &pdf, &file));
			})
			.map_err(|e| format!("could not start printing: {e}"))
	});
	async move {
		started.map_err(Stopped::NoDialog)?;
		answered.await.unwrap_or_else(|_| Err(Stopped::Failed("Printing stopped.".to_owned())))
	}
}

/// The window's handle, as a number a thread can carry.
fn owner_of(window: &Window) -> Result<isize, String> {
	let handle = HasWindowHandle::window_handle(window).map_err(|e| format!("no window handle: {e}"))?;
	match handle.as_raw() {
		RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get()),
		_ => Err("not a Win32 window".to_owned()),
	}
}

fn print_on_this_thread(owner: isize, pdf: &Pdf, file: &Path) -> Result<(), Stopped> {
	let sizes = wait(pdf.clone(), file.to_owned(), |pdf, file| async move { pdf.pdf_page_sizes(&file).await })
		.map_err(|why| Stopped::Failed(format!("The PDF can't be read: {why}")))?;
	// SAFETY: this thread is ours alone and leaves COM as it found it below.
	let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
	let printed = match ask(HWND(owner as _), sizes.len() as u32) {
		Ok(Some(job)) => job.print(pdf, file, &sizes),
		Ok(None) => Ok(()),
		Err(why) => Err(Stopped::NoDialog(why)),
	};
	if com.is_ok() {
		// SAFETY: balances the successful CoInitializeEx above on the same thread.
		unsafe { CoUninitialize() };
	}
	printed
}

/// What the learner chose in the dialog: the printer's device context and the pages.
struct Job {
	dc: HDC,
	dev_mode: HGLOBAL,
	dev_names: HGLOBAL,
	pages: Vec<u32>,
	copies: u32,
}

/// Shows the dialog. None when the learner cancelled.
fn ask(owner: HWND, count: u32) -> Result<Option<Job>, String> {
	let mut ranges = [PRINTPAGERANGE::default(); MOST_RANGES];
	let mut dialog = PRINTDLGEXW {
		lStructSize: size_of::<PRINTDLGEXW>() as u32,
		hwndOwner: owner,
		Flags: PD_RETURNDC | PD_NOSELECTION | PD_NOCURRENTPAGE | PD_USEDEVMODECOPIESANDCOLLATE,
		nMaxPageRanges: MOST_RANGES as u32,
		lpPageRanges: ranges.as_mut_ptr(),
		nMinPage: 1,
		nMaxPage: count.max(1),
		nCopies: 1,
		nStartPage: START_PAGE_GENERAL,
		..Default::default()
	};
	// SAFETY: `dialog` and the `ranges` it points to live until the call returns.
	unsafe { PrintDlgExW(&mut dialog) }.map_err(|e| e.message())?;
	let job = Job {
		dc: dialog.hDC,
		dev_mode: dialog.hDevMode,
		dev_names: dialog.hDevNames,
		pages: if dialog.Flags.contains(PD_PAGENUMS) {
			let typed: Vec<(u32, u32)> = ranges.iter().take(dialog.nPageRanges as usize).map(|range| (range.nFromPage, range.nToPage)).collect();
			chosen_pages(&typed, count)
		} else {
			(1..=count).collect()
		},
		copies: dialog.nCopies.max(1),
	};
	// Dropping a job that was not printed frees what the dialog returned.
	Ok((dialog.dwResultAction == PD_RESULT_PRINT && !job.dc.is_invalid()).then_some(job))
}

impl Job {
	fn print(&self, pdf: &Pdf, file: &Path, sizes: &[(f64, f64)]) -> Result<(), Stopped> {
		let dc = self.dc;
		// SAFETY: `dc` is the printer's live device context from the dialog.
		let (dpi, room) = unsafe {
			((f64::from(GetDeviceCaps(Some(dc), LOGPIXELSX)), f64::from(GetDeviceCaps(Some(dc), LOGPIXELSY))), (GetDeviceCaps(Some(dc), HORZRES), GetDeviceCaps(Some(dc), VERTRES)))
		};
		let title: Vec<u16> = file.file_stem().unwrap_or_default().to_string_lossy().encode_utf16().chain([0]).collect();
		let doc = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(title.as_ptr()), ..Default::default() };
		// SAFETY: `doc` and its title live through the call.
		if unsafe { StartDocW(dc, &doc) } <= 0 {
			return Err(Stopped::Failed("The printer did not start the job.".to_owned()));
		}
		let drawn = (0..self.copies).flat_map(|_| &self.pages).try_for_each(|&page| {
			let points = sizes.get(page as usize - 1).copied().unwrap_or((612.0, 792.0));
			self.page(pdf, file, page, points, dpi, room)
		});
		match drawn {
			// SAFETY: the job started above on this `dc`.
			Ok(()) if unsafe { EndDoc(dc) } > 0 => Ok(()),
			Ok(()) => Err(Stopped::Failed("The printer did not finish the job.".to_owned())),
			Err(why) => {
				// SAFETY: the job started above on this `dc`.
				unsafe { AbortDoc(dc) };
				Err(Stopped::Failed(why))
			}
		}
	}

	fn page(&self, pdf: &Pdf, file: &Path, page: u32, points: (f64, f64), dpi: (f64, f64), room: (i32, i32)) -> Result<(), String> {
		let draw_dpi = dpi.0.max(dpi.1).min(MOST_DPI);
		let png = wait(pdf.clone(), file.to_owned(), move |pdf, file| async move { pdf.render_pdf_pages(&file, &[i64::from(page)], Some(draw_dpi)).await })?
			.into_iter()
			.next()
			.ok_or_else(|| format!("Page {page} is not in the PDF."))?
			.png;
		let mut pixels = image::load_from_memory(&png).map_err(|e| format!("Page {page} could not be read back: {e}"))?.to_rgba8();
		// A device-independent bitmap of 32 bits keeps its colors as blue, green, red.
		for pixel in pixels.pixels_mut() {
			pixel.0.swap(0, 2);
		}
		let (width, height) = (pixels.width() as i32, pixels.height() as i32);
		let info = BITMAPINFO {
			bmiHeader: BITMAPINFOHEADER {
				biSize: size_of::<BITMAPINFOHEADER>() as u32,
				biWidth: width,
				// Negative: the rows run from the top down, as the image's do.
				biHeight: -height,
				biPlanes: 1,
				biBitCount: 32,
				biCompression: BI_RGB.0,
				..Default::default()
			},
			..Default::default()
		};
		let (left, top, wide, high) = place_page(points, dpi, room);
		let dc = self.dc;
		// SAFETY: `dc` is inside the started job; `pixels` holds width * height 32-bit pixels.
		unsafe {
			if StartPage(dc) <= 0 {
				return Err(format!("The printer did not take page {page}."));
			}
			SetStretchBltMode(dc, HALFTONE);
			let _ = SetBrushOrgEx(dc, 0, 0, None);
			let copied = StretchDIBits(dc, left, top, wide, high, 0, 0, width, height, Some(pixels.as_ptr().cast()), &info, DIB_RGB_COLORS, SRCCOPY);
			if EndPage(dc) <= 0 || copied == 0 {
				return Err(format!("The printer did not take page {page}."));
			}
		}
		Ok(())
	}
}

impl Drop for Job {
	fn drop(&mut self) {
		// SAFETY: the dialog handed these to the caller to free once.
		unsafe {
			if !self.dc.is_invalid() {
				let _ = DeleteDC(self.dc);
			}
			for memory in [self.dev_mode, self.dev_names] {
				if !memory.is_invalid() {
					let _ = GlobalFree(Some(memory));
				}
			}
		}
	}
}

/// Runs a PDF job on the app's runtime and waits for its answer on this thread.
fn wait<T, F>(pdf: Pdf, file: PathBuf, work: impl FnOnce(Pdf, PathBuf) -> F + Send + 'static) -> Result<T, String>
where
	T: Send + 'static,
	F: Future<Output = Result<T, String>> + Send + 'static,
{
	let (answer, answered) = std::sync::mpsc::channel();
	gs_base::tasks::detach("print", async move {
		let _ = answer.send(work(pdf, file).await);
	});
	answered.recv().map_err(|_| "The PDF reader stopped.".to_owned())?
}
