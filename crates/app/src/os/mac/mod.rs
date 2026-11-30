//! macOS AppKit, PDFKit, and UserNotifications integrations called through `objc2`.
#![expect(unsafe_code, reason = "AppKit, PDFKit, and UserNotifications are called through objc2, whose calls are unsafe")]

pub(crate) mod app_icon;
pub(crate) mod countdown;
pub(crate) mod notify;
pub(crate) mod print;

use std::path::{Path, PathBuf};

/// Returns the enclosing `.app` bundle directory when running inside a packaged macOS app, or
/// `None` when running a raw binary out of `target/`.
pub(crate) fn current_app_bundle() -> Option<PathBuf> {
	let exe = std::env::current_exe().ok()?;
	let app_ext = std::ffi::OsStr::new("app");
	exe.ancestors().find(|dir| dir.extension() == Some(app_ext) && dir.is_dir()).map(Path::to_path_buf)
}
