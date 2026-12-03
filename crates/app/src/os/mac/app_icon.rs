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

// Mac icon files, each holding the drawing at every size. Handed one big picture to save on the
// app, the Mac logs a fault for each size and saves none of the small sharp-screen ones.
const PAPER_ICON: &[u8] = include_bytes!("../../../../shell/icons/choices/paper.icns");
const CLASSIC_ICON: &[u8] = include_bytes!("../../../../shell/icons/choices/classic.icns");

/// Returns the embedded icon file for a named choice matching `APP_ICONS` in `gs-core`, or
/// `None` for the default icon or any unknown value.
pub(crate) fn icon_bytes(name: &str) -> Option<&'static [u8]> {
	match name {
		"paper" => Some(PAPER_ICON),
		"classic" => Some(CLASSIC_ICON),
		_ => None,
	}
}

/// Reads `appearance.appIcon` from `settings_file` and returns its icon file, or `None` when the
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

	/// What the Mac is handed for each choice: 16 to 512 points, each plain and for a sharp screen.
	#[test]
	fn each_picked_icon_holds_every_size_a_mac_icon_has() {
		for name in ["paper", "classic"] {
			let image = decode_ns_image(icon_bytes(name).unwrap()).unwrap();
			let mut sizes: Vec<(isize, f64)> = image.representations().iter().map(|rep| (rep.pixelsWide(), rep.size().width)).collect();
			sizes.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
			let all = [(16, 16.0), (32, 16.0), (32, 32.0), (64, 32.0), (128, 128.0), (256, 128.0), (256, 256.0), (512, 256.0), (512, 512.0), (1024, 512.0)];
			assert_eq!(sizes, all, "{name}");
		}
	}

	fn write_settings(label: &str, body: Option<&str>) -> std::path::PathBuf {
		let path = std::env::temp_dir().join(format!("gs-app-icon-{label}-{}.json", gs_base::ids::uuid()));
		if let Some(text) = body {
			fsx::write_text_atomic(&path, text).unwrap();
		}
		path
	}

	#[test]
	fn picks_embedded_icon_file_for_paper_and_classic_and_none_for_default_or_invalid() {
		for name in ["paper", "classic"] {
			let file = write_settings(name, Some(&format!(r#"{{"appearance":{{"appIcon":"{name}"}}}}"#)));
			let got = picked(&file);
			let _ = std::fs::remove_file(&file);
			let bytes = got.expect("expected icon bytes");
			assert!(bytes.starts_with(b"icns"), "{name} icon should be a Mac icon file");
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
