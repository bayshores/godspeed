//! macOS app icon switcher: applies the icon chosen in Settings (`appearance.appIcon`) to the
//! Dock immediately and persists it on the enclosing `.app` bundle via `NSWorkspace` so Finder,
//! Spotlight, and subsequent launches keep it without invalidating the code signature.

use std::path::Path;

use gs_base::fsx;
use objc2::rc::Retained;
use objc2::{AnyThread as _, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
use objc2_foundation::{NSData, NSString};

use super::current_app_bundle;

const PAPER_ICON: &[u8] = include_bytes!("../../../../shell/icons/choices/paper.png");
const CLASSIC_ICON: &[u8] = include_bytes!("../../../../shell/icons/choices/classic.png");

/// Returns the embedded PNG bytes for a named choice matching `APP_ICONS` in `gs-core`, or
/// `None` for the default icon or any unknown value.
pub(crate) fn icon_bytes(name: &str) -> Option<&'static [u8]> {
	match name {
		"paper" => Some(PAPER_ICON),
		"classic" => Some(CLASSIC_ICON),
		_ => None,
	}
}

/// Reads `appearance.appIcon` from `settings_file` and returns its PNG bytes, or `None` when the
/// default icon is selected or the file is absent/unreadable.
pub(crate) fn picked(settings_file: &Path) -> Option<&'static [u8]> {
	let json = fsx::read_json(settings_file)?;
	let choice = json["appearance"]["appIcon"].as_str()?;
	icon_bytes(choice)
}

fn decode_ns_image(bytes: &[u8]) -> Result<Retained<NSImage>, String> {
	let data = NSData::with_bytes(bytes);
	NSImage::initWithData(NSImage::alloc(), &data).ok_or_else(|| "The icon's picture could not be read.".to_owned())
}

fn write_bundle_icon(bundle_dir: &Path, image: Option<&NSImage>) -> Result<(), String> {
	let path = NSString::from_str(&bundle_dir.to_string_lossy());
	if NSWorkspace::sharedWorkspace().setIcon_forFile_options(image, &path, NSWorkspaceIconCreationOptions::empty()) {
		return Ok(());
	}
	Err(format!(
		"The icon could not be saved on the app at {}, so it lasts only until godspeed quits.",
		bundle_dir.display()
	))
}

/// Applies the icon currently saved in `settings_file` to the Dock and enclosing `.app` bundle.
#[cfg_attr(not(test), expect(dead_code, reason = "wired to Settings Appearance icon picker"))]
pub(crate) fn apply(settings_file: &Path) -> Result<(), String> {
	let mtm = MainThreadMarker::new().ok_or("The icon can only change on the main thread.")?;
	let img = picked(settings_file).map(decode_ns_image).transpose()?;
	// SAFETY: Passing `None` (nil) resets the Dock tile to the app's bundled icon.
	unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(img.as_deref()) };
	match current_app_bundle() {
		Some(bundle) => write_bundle_icon(&bundle, img.as_deref()),
		None => Ok(()),
	}
}

/// Restores a custom icon at startup (including re-stamping the bundle if an update replaced it).
/// Leaves Finder's custom icon untouched when the app's own default icon is selected.
pub(crate) fn restore(settings_file: &Path) -> Result<(), String> {
	let Some(bytes) = picked(settings_file) else { return Ok(()) };
	let mtm = MainThreadMarker::new().ok_or("The icon can only change on the main thread.")?;
	let img = decode_ns_image(bytes)?;
	// SAFETY: Setting the Dock icon image on the main thread.
	unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&img)) };
	if let Some(bundle) = current_app_bundle()
		&& !bundle.join("Icon\r").exists()
	{
		return write_bundle_icon(&bundle, Some(&img));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn write_settings(label: &str, body: Option<&str>) -> std::path::PathBuf {
		let path = std::env::temp_dir().join(format!("gs-app-icon-{label}-{}.json", gs_base::ids::uuid()));
		if let Some(text) = body {
			fsx::write_text_atomic(&path, text).unwrap();
		}
		path
	}

	#[test]
	fn picks_embedded_png_for_paper_and_classic_and_none_for_default_or_invalid() {
		for name in ["paper", "classic"] {
			let file = write_settings(name, Some(&format!(r#"{{"appearance":{{"appIcon":"{name}"}}}}"#)));
			let got = picked(&file);
			let _ = std::fs::remove_file(&file);
			let bytes = got.expect("expected icon bytes");
			assert!(bytes.starts_with(b"\x89PNG"), "{name} icon should be PNG");
		}
		for (label, body) in [
			("missing", None),
			("null", Some(r#"{"appearance":{"appIcon":null}}"#)),
			("default", Some(r#"{"appearance":{"appIcon":"graphite"}}"#)),
			("corrupt", Some("{")),
			("unknown", Some(r#"{"appearance":{"appIcon":"neon"}}"#)),
		] {
			let file = write_settings(label, body);
			assert_eq!(picked(&file), None, "{label}");
			let _ = std::fs::remove_file(&file);
		}
		// Calling `apply` off the main thread refuses cleanly instead of touching AppKit.
		let missing = write_settings("apply-missing", None);
		if MainThreadMarker::new().is_none() {
			assert!(apply(&missing).is_err());
		} else {
			assert_eq!(apply(&missing), Ok(()));
		}
	}
}
