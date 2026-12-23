//! macOS system notifications via `UNUserNotificationCenter`. Skips cleanly when running outside a
//! packaged `.app` bundle (e.g. `cargo run` from `target/`) so AppKit never aborts on a missing
//! bundle proxy.

use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter};
use tokio::sync::oneshot;

use super::current_app_bundle;

/// Where the answer goes, until it is given.
type Reply = Mutex<Option<oneshot::Sender<bool>>>;

/// Whether the sender of the notification still waits for its answer.
fn still_awaited(reply: &Reply) -> bool {
	reply.lock().is_ok_and(|reply| reply.as_ref().is_some_and(|reply| !reply.is_closed()))
}

/// Delivers a system notification on macOS and answers `reply` once handed off (or failed).
pub(crate) fn show(title: String, body: String, reply: oneshot::Sender<bool>) {
	if current_app_bundle().is_none() {
		eprintln!("[notify] skipped notification outside a .app bundle");
		let _ = reply.send(false);
		return;
	}
	let reply: Arc<Reply> = Arc::new(Mutex::new(Some(reply)));
	let finish = {
		let reply = reply.clone();
		move |shown: bool| {
			if let Ok(mut guard) = reply.lock()
				&& let Some(reply) = guard.take()
			{
				let _ = reply.send(shown);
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
		// macOS asks the learner the first time, and the answer can come long after the sender gave
		// up. It sends the notification again, so this one would be a second copy.
		if !still_awaited(&reply) {
			eprintln!("[notify] the permission came too late for this notification, so it was not shown");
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

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_notification_is_awaited_until_its_sender_gives_up_or_is_answered() {
		let (reply, answer) = oneshot::channel();
		let slot: Reply = Mutex::new(Some(reply));
		assert!(still_awaited(&slot));
		drop(answer);
		assert!(!still_awaited(&slot), "the sender gave up");
		assert!(!still_awaited(&Mutex::new(None)), "the answer was given");
	}
}
