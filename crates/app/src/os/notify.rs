//! Focus-aware system notifications for deadline reminders (`ToShell::Notify`).
//! macOS uses `UNUserNotificationCenter` (guarded to `.app` bundles in `os::mac::notify`);
//! Linux and Windows use `notify-rust` on a background thread.

use tokio::sync::oneshot;

/// The name Windows knows the app by, which the installer registers (`BUNDLE_ID` in
/// scripts/gpui-package-common.mjs). Without one the reminder comes from "Windows PowerShell".
#[cfg(windows)]
const APP_ID: &str = "com.bayshores.godspeed";

/// Delivers a system notification off the UI thread and answers `reply` with whether the OS
/// accepted it. Callers check window focus beforehand so foreground reminders are suppressed.
pub(crate) fn show(title: String, body: String, reply: oneshot::Sender<bool>) {
	#[cfg(target_os = "macos")]
	{
		super::mac::notify::show(title, body, reply);
	}
	#[cfg(not(target_os = "macos"))]
	{
		std::thread::spawn(move || {
			let mut notification = notify_rust::Notification::new();
			notification.appname("godspeed").summary(&title).body(&body);
			#[cfg(windows)]
			notification.app_id(APP_ID);
			let shown = match notification.show() {
				Ok(_) => true,
				Err(err) => {
					eprintln!("[notify] failed to show notification: {err}");
					false
				}
			};
			let _ = reply.send(shown);
		});
	}
}
