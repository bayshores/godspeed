//! Focus-aware system notifications for deadline reminders (`ToShell::Notify`).
//! macOS uses `UNUserNotificationCenter` (guarded to `.app` bundles in `os::mac::notify`);
//! Linux and Windows use `notify-rust` on a background thread.

/// Delivers a system notification off the UI thread and invokes `done(shown)` with whether the OS
/// accepted it. Callers check window focus beforehand so foreground reminders are suppressed.
pub(crate) fn show(title: String, body: String, done: impl FnOnce(bool) + Send + 'static) {
	#[cfg(target_os = "macos")]
	{
		super::mac::notify::show(title, body, done);
	}
	#[cfg(not(target_os = "macos"))]
	{
		std::thread::spawn(move || {
			let shown = match notify_rust::Notification::new().appname("godspeed").summary(&title).body(&body).show() {
				Ok(_) => true,
				Err(err) => {
					eprintln!("[notify] failed to show notification: {err}");
					false
				}
			};
			done(shown);
		});
	}
}
