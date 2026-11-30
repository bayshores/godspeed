//! macOS system notifications via `UNUserNotificationCenter`. Skips cleanly when running outside a
//! packaged `.app` bundle (e.g. `cargo run` from `target/`) so AppKit never aborts on a missing
//! bundle proxy.

use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter};

use super::current_app_bundle;

/// Delivers a system notification on macOS and invokes `done(shown)` once handed off (or failed).
pub(crate) fn show(title: String, body: String, done: impl FnOnce(bool) + Send + 'static) {
	if current_app_bundle().is_none() {
		eprintln!("[notify] skipped notification outside a .app bundle");
		done(false);
		return;
	}
	let done_slot = Arc::new(Mutex::new(Some(done)));
	let finish = {
		let done_slot = done_slot.clone();
		move |shown: bool| {
			if let Ok(mut guard) = done_slot.lock()
				&& let Some(cb) = guard.take()
			{
				cb(shown);
			}
		}
	};

	let center = UNUserNotificationCenter::currentNotificationCenter();
	let auth_block = RcBlock::new(move |granted: Bool, err: *mut NSError| {
		if !err.is_null() {
			// SAFETY: UserNotifications passes a valid `NSError` when non-null.
			let msg = unsafe { &*err }.localizedDescription().to_string();
			eprintln!("[notify] authorization failed: {msg}");
			finish(false);
			return;
		}
		if !granted.as_bool() {
			eprintln!("[notify] notification permission not granted");
			finish(false);
			return;
		}
		let content = UNMutableNotificationContent::new();
		content.setTitle(&NSString::from_str(&title));
		content.setBody(&NSString::from_str(&body));
		let req_id = NSString::from_str(&gs_base::ids::uuid());
		let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&req_id, &content, None);
		let deliver_finish = finish.clone();
		let add_block = RcBlock::new(move |add_err: *mut NSError| {
			if !add_err.is_null() {
				// SAFETY: UserNotifications passes a valid `NSError` when non-null.
				let msg = unsafe { &*add_err }.localizedDescription().to_string();
				eprintln!("[notify] failed to deliver notification: {msg}");
				deliver_finish(false);
			} else {
				deliver_finish(true);
			}
		});
		UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, Some(&add_block));
	});

	center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &auth_block);
}
