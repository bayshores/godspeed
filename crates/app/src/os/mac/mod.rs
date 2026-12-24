//! macOS AppKit, PDFKit, and UserNotifications integrations called through `objc2`.
#![expect(unsafe_code, reason = "AppKit, PDFKit, and UserNotifications are called through objc2, whose calls are unsafe")]

pub(crate) mod countdown;
pub(crate) mod haptic;
pub(crate) mod notify;
pub(crate) mod print;

use std::path::{Path, PathBuf};

use crate::os::open::open_bundle;
use crate::updater::install::mac_bundle_from_exe;

/// Returns the enclosing `.app` bundle directory when running inside a packaged macOS app, or
/// `None` when running a raw binary out of `target/`.
pub(crate) fn current_app_bundle() -> Option<PathBuf> {
	mac_bundle_from_exe(&std::env::current_exe().ok()?)
}

/// The app that runs from `exe` only through a link, as the terminal command does. The Mac gives a
/// program started that way no bundle, so it could neither update itself nor send a reminder.
fn linked_bundle(exe: &Path) -> Option<PathBuf> {
	if mac_bundle_from_exe(exe).is_some() {
		return None;
	}
	mac_bundle_from_exe(&gs_base::fsx::real_path(exe)?)
}

/// Opens the app this program is a link to, as Finder would. False when it is no such link, or the
/// Mac could not open it.
pub(crate) fn opened_through_link() -> bool {
	let Some(bundle) = std::env::current_exe().ok().and_then(|exe| linked_bundle(&exe)) else { return false };
	let opened = open_bundle(&bundle, &[]);
	if !opened {
		eprintln!("[start] the Mac could not open {}, so this run gets no updates and no reminders", bundle.display());
	}
	opened
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_a_program_started_through_a_link_has_a_bundle_to_open() {
		let root = std::env::temp_dir().join(format!("gs-linked-bundle-{}", gs_base::ids::uuid()));
		let bundle = root.join("godspeed.app");
		let program = bundle.join("Contents/MacOS/godspeed");
		std::fs::create_dir_all(program.parent().unwrap()).unwrap();
		std::fs::create_dir_all(root.join("bin")).unwrap();
		gs_base::fsx::write_text_atomic(&program, "").unwrap();
		gs_base::fsx::write_text_atomic(&root.join("godspeed-app"), "").unwrap();
		let link = |name: &str, to: &Path| {
			let link = root.join("bin").join(name);
			std::os::unix::fs::symlink(to, &link).unwrap();
			link
		};
		assert_eq!(linked_bundle(&link("godspeed", &program)), gs_base::fsx::real_path(&bundle));
		assert_eq!(linked_bundle(&program), None, "opened from Finder or the Dock");
		assert_eq!(linked_bundle(&link("dev", &root.join("godspeed-app"))), None, "a build run from the repo");
		assert_eq!(linked_bundle(&link("gone", &root.join("nothing"))), None, "a link that leads nowhere");
		let _ = std::fs::remove_dir_all(&root);
	}
}
