//! What gpui leaves out on Windows: the window's own Win32 handle for the print dialog, restoring a
//! maximized window (gpui's Windows zoom only maximizes), and whether Windows is shutting down.
#![expect(unsafe_code, reason = "these are Win32 calls, which are unsafe")]

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN, SW_RESTORE, ShowWindowAsync};

/// The window's handle, as a number a thread can carry.
pub(crate) fn handle(window: &Window) -> Result<isize, String> {
	let handle = HasWindowHandle::window_handle(window).map_err(|e| format!("no window handle: {e}"))?;
	match handle.as_raw() {
		RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get()),
		_ => Err("not a Win32 window".to_owned()),
	}
}

/// Restores the maximized `window` to its size before, as the system's Restore does.
pub(crate) fn restore(window: &Window) -> Result<(), String> {
	let hwnd = HWND(handle(window)? as _);
	// SAFETY: `hwnd` is gpui's live window, and the call only posts the restore to it.
	unsafe { ShowWindowAsync(hwnd, SW_RESTORE) }.ok().map_err(|e| e.message())
}

/// Whether Windows is ending the learner's session: a shutdown, a restart or a sign-out.
pub(crate) fn computer_ends() -> bool {
	// SAFETY: the call takes a number and gives one back, and touches no memory of ours.
	unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}
