//! Linux: the desktop's print portal (`org.freedesktop.portal.Print`). Its PreparePrint call shows
//! the system's print dialog over the window; its Print call then hands the portal the PDF with the
//! printer and settings the learner chose there.

use std::fs::File;
use std::os::fd::AsFd as _;
use std::path::PathBuf;

use ashpd::desktop::ResponseError;
use ashpd::desktop::print::{PreparePrintOptions, PrintOptions, PrintProxy};
use ashpd::{Error, WindowIdentifier};
use gpui_kit::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::Stopped;

/// Opens the print dialog over `window` and prints the PDF as chosen there. Ends when the dialog
/// is cancelled or the portal took the file. The future holds the window's handles, so it runs on
/// the window's thread.
pub(super) fn print(window: &Window, file: PathBuf) -> impl Future<Output = Result<(), Stopped>> + use<> {
	// Named through the trait: `Window` has its own `window_handle`, which returns gpui's handle.
	let surface = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw());
	let display = window.display_handle().map(|handle| handle.as_raw());
	async move {
		let parent = match (surface, display) {
			(Ok(surface), Ok(display)) => WindowIdentifier::from_raw_handle(&surface, Some(&display)).await,
			_ => None,
		};
		let title = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
		let pdf = File::open(&file).map_err(|e| Stopped::Failed(format!("The PDF can't be read: {e}")))?;
		let proxy = PrintProxy::new().await.map_err(|e| Stopped::NoDialog(e.to_string()))?;
		let asked = proxy.prepare_print(parent.as_ref(), &title, Default::default(), Default::default(), PreparePrintOptions::default().set_modal(true)).await;
		let chosen = match asked.and_then(|request| request.response()) {
			Ok(chosen) => chosen,
			Err(Error::Response(ResponseError::Cancelled)) => return Ok(()),
			Err(e) => return Err(Stopped::NoDialog(e.to_string())),
		};
		let sent = proxy.print(parent.as_ref(), &title, &pdf.as_fd(), PrintOptions::default().set_token(chosen.token).set_modal(true)).await;
		match sent.and_then(|request| request.response()) {
			Ok(()) | Err(Error::Response(ResponseError::Cancelled)) => Ok(()),
			Err(e) => Err(Stopped::Failed(format!("The printer did not take the PDF: {e}"))),
		}
	}
}
