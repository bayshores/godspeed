//! macOS app icon switcher: applies the icon chosen in Settings (`appearance.appIcon`) to the
//! Dock immediately and persists it on the enclosing `.app` bundle via `NSWorkspace` so Finder,
//! Spotlight, and subsequent launches keep it without invalidating the code signature.

use std::io::Cursor;
use std::path::Path;

use gs_base::fsx;
use image::ImageFormat;
use image::imageops::FilterType;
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

/// The ten pictures a Mac icon holds, 16 to 512 points, each once plain and once for a sharp
/// screen: every width in pixels, with the Mac's names for the pictures of that width.
const ICON_SIZES: [(u32, &[&[u8; 4]]); 7] = [
	(16, &[b"icp4"]),
	(32, &[b"icp5", b"ic11"]),
	(64, &[b"ic12"]),
	(128, &[b"ic07"]),
	(256, &[b"ic08", b"ic13"]),
	(512, &[b"ic09", b"ic14"]),
	(1024, &[b"ic10"]),
];

/// Packs `png` into a Mac icon file with every size in it. Handed the one big picture, the Mac
/// logs a fault for each size and saves none of the small sharp-screen ones.
fn icon_file(png: &[u8]) -> Result<Vec<u8>, String> {
	let unreadable = |err: image::ImageError| format!("The icon's picture could not be read: {err}");
	let picture = image::load_from_memory(png).map_err(unreadable)?;
	let mut pictures = Vec::new();
	for (px, names) in ICON_SIZES {
		let mut sized = Cursor::new(Vec::new());
		picture.resize_exact(px, px, FilterType::Lanczos3).write_to(&mut sized, ImageFormat::Png).map_err(unreadable)?;
		let sized = sized.into_inner();
		for name in names {
			pictures.extend_from_slice(*name);
			pictures.extend_from_slice(&be_len(sized.len())?);
			pictures.extend_from_slice(&sized);
		}
	}
	let mut file = b"icns".to_vec();
	file.extend_from_slice(&be_len(pictures.len())?);
	file.extend_from_slice(&pictures);
	Ok(file)
}

/// The length an icon file writes before `held` bytes: theirs plus the eight of the name and the
/// length itself.
fn be_len(held: usize) -> Result<[u8; 4], String> {
	u32::try_from(held + 8).map(u32::to_be_bytes).map_err(|_| "The icon's picture is too large.".to_owned())
}

fn write_bundle_icon(bundle_dir: &Path, png: Option<&[u8]>) -> Result<(), String> {
	let image = png.map(|png| decode_ns_image(&icon_file(png)?)).transpose()?;
	let path = NSString::from_str(&bundle_dir.to_string_lossy());
	if NSWorkspace::sharedWorkspace().setIcon_forFile_options(image.as_deref(), &path, NSWorkspaceIconCreationOptions::empty()) {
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
	let png = picked(settings_file);
	let img = png.map(decode_ns_image).transpose()?;
	// SAFETY: Passing `None` (nil) resets the Dock tile to the app's bundled icon.
	unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(img.as_deref()) };
	match current_app_bundle() {
		Some(bundle) => write_bundle_icon(&bundle, png),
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
		return write_bundle_icon(&bundle, Some(bytes));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The file the Mac is handed for the app's bundle holds all ten sizes, and the Mac reads it.
	#[test]
	fn the_bundle_icon_holds_every_size_a_mac_icon_has() {
		let file = icon_file(PAPER_ICON).unwrap();
		assert_eq!(&file[..4], b"icns");
		assert_eq!(file[4..8], be_len(file.len() - 8).unwrap());
		let (mut at, mut found) = (8, 0);
		for (px, names) in ICON_SIZES {
			for name in names {
				let held = u32::from_be_bytes([file[at + 4], file[at + 5], file[at + 6], file[at + 7]]) as usize;
				let picture = image::load_from_memory(&file[at + 8..at + held]).unwrap();
				assert_eq!((&file[at..at + 4], picture.width(), picture.height()), (&name[..], px, px));
				at += held;
				found += 1;
			}
		}
		assert_eq!((at, found), (file.len(), 10));
		assert!(decode_ns_image(&file).is_ok());
	}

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
