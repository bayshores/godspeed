//! The learner's own background picture: one file, chosen from the computer, softened once and
//! kept as that copy only. The learner's file is never changed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::fsx;
use gs_core::messages::attachments::MB;
use gs_core::records::settings_look::backdrop_picture;
use gs_json::{Json, json};
use gs_media::backdrop::{MAX_PIXELS, backdrop_decodes, soften_backdrop};

use super::settings_put::patch_settings_section;
use crate::App;
use crate::outcome::{Outcome, Stop, refuse};

/// What Appearance says while the window draws the fog in place of the learner's picture.
const PICTURE_MISSING: &str = "Your picture is missing.";
/// The kinds of picture taken. HEIC is read only on the Mac.
#[cfg(target_os = "macos")]
const PICTURE_KINDS: &str = "PNG, JPEG, HEIC or WebP";
#[cfg(not(target_os = "macos"))]
const PICTURE_KINDS: &str = "PNG, JPEG or WebP";
/// The largest file taken.
const MAX_PICTURE_BYTES: u64 = 40 * MB;

/// The one sentence for a file that cannot be the background: all it takes to be one.
fn picture_refused() -> String {
	format!("Pick a {PICTURE_KINDS} picture of up to {} MB and {} megapixels.", MAX_PICTURE_BYTES / MB, MAX_PIXELS / 1_000_000)
}

/// Makes the picture at `source` the window's background: its softened copy is made on the
/// blocking pool and saved, then `look.backdrop` names it, then the copy it replaces goes. The
/// saved settings record.
pub async fn choose_background_picture(app: &Arc<App>, source: PathBuf) -> Outcome<Json> {
	let app = app.clone();
	gs_base::tasks::spawn_blocking("background picture", move || choose_now(&app, &source)).await.map_err(|err| Stop::Throw(format!("[background picture] {err}")))?
}

fn choose_now(app: &Arc<App>, source: &Path) -> Outcome<Json> {
	let size = std::fs::metadata(source).map_err(|err| Stop::Throw(fsx::node_error_message(&err, "stat", source)))?.len();
	if size > MAX_PICTURE_BYTES {
		return refuse(picture_refused());
	}
	let bytes = std::fs::read(source).map_err(|err| Stop::Throw(fsx::node_error_message(&err, "open", source)))?;
	let Some(soft) = soften_backdrop(&bytes).or_else(|| soften_backdrop(&converted(app, source)?)) else { return refuse(picture_refused()) };
	let name = app.stores.backgrounds.save(&soft)?;
	let why = match patch_settings_section(app, "look", &json!({ "backdrop": { "kind": "picture", "picture": name } })) {
		Ok(saved) => return Ok(saved),
		Err(Stop::Refuse(why) | Stop::Throw(why)) => Stop::Throw(format!("[background picture] the background was not saved: {why}")),
	};
	// The new copy goes unless the settings name it after all; unreadable settings name nothing.
	let saved = app.stores.settings.read_settings().ok().flatten();
	if saved.as_ref().and_then(|s| backdrop_picture(&s["look"])) != Some(name.as_str()) {
		app.stores.backgrounds.remove(&name);
	}
	Err(why)
}

/// A HEIC picture (the iPhone's and the Mac's own), which the image library cannot read, as the
/// Mac's `sips` turns it into PNG. None for any other file, off the Mac, or when sips fails.
#[cfg(target_os = "macos")]
fn converted(app: &App, source: &Path) -> Option<Vec<u8>> {
	if ![".heic", ".heif"].contains(&gs_core::contracts::space::extension_of(&source.to_string_lossy()).as_str()) {
		return None;
	}
	let png = app.paths.tmp.join(format!("godspeed-picture-{}.png", gs_base::ids::uuid()));
	let made = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "png"]).arg(source).arg("--out").arg(&png).output();
	let bytes = match made {
		Ok(out) if out.status.success() => std::fs::read(&png).ok(),
		Ok(out) => {
			eprintln!("[background picture] sips could not read {}: {}", source.display(), String::from_utf8_lossy(&out.stderr).trim());
			None
		}
		Err(err) => {
			eprintln!("[background picture] sips did not run: {err}");
			None
		}
	};
	fsx::remove_leftover(&png);
	bytes
}

#[cfg(not(target_os = "macos"))]
fn converted(_app: &App, _source: &Path) -> Option<Vec<u8>> {
	None
}

/// Where the background picture `name` is, to draw it. Err is the sentence Appearance shows while
/// the window draws the fog: the file is gone, or it no longer decodes (then it is kept aside so
/// no save replaces it). Reads and decodes the file, so it is called off the window's thread.
pub fn background_picture_path(app: &App, name: &str) -> Result<PathBuf, &'static str> {
	let store = &app.stores.backgrounds;
	let bytes = match store.read(name) {
		Ok(Some(bytes)) => bytes,
		Ok(None) => return Err(PICTURE_MISSING),
		Err(err) => {
			eprintln!("[background picture] {err}");
			return Err(PICTURE_MISSING);
		}
	};
	if !backdrop_decodes(&bytes) {
		store.set_aside(name);
		return Err(PICTURE_MISSING);
	}
	store.path_of(name).ok_or(PICTURE_MISSING)
}

#[cfg(test)]
mod tests {
	use std::io::Cursor;

	use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn picture_file(root: &Path, name: &str, format: ImageFormat, shade: u8) -> PathBuf {
		let mut bytes = Vec::new();
		DynamicImage::ImageRgb8(RgbImage::from_pixel(40, 30, Rgb([shade, 20, 30]))).write_to(&mut Cursor::new(&mut bytes), format).unwrap();
		let file = root.join(name);
		fsx::write_atomic(&file, &bytes, None).unwrap();
		file
	}

	fn refusal(outcome: Outcome<Json>) -> String {
		match outcome {
			Err(Stop::Refuse(text)) => text,
			other => panic!("not refused: {other:?}"),
		}
	}

	#[tokio::test]
	async fn a_chosen_picture_is_softened_saved_named_and_replaces_the_last_one() {
		let root = scratch_dir("background-picture");
		let app = test_app(&root);
		let first = picture_file(&root, "first.png", ImageFormat::Png, 40);
		let settings = choose_background_picture(&app, first.clone()).await.unwrap();
		let name = backdrop_picture(&settings["look"]).unwrap().to_owned();
		assert_eq!(background_picture_path(&app, &name).unwrap(), root.join("data").join("backgrounds").join(&name));
		assert!(first.exists(), "the learner's file stays");
		let second = picture_file(&root, "second.jpg", ImageFormat::Jpeg, 90);
		let settings = choose_background_picture(&app, second).await.unwrap();
		let newer = backdrop_picture(&settings["look"]).unwrap().to_owned();
		assert_ne!(newer, name);
		assert_eq!(background_picture_path(&app, &name), Err(PICTURE_MISSING), "the replaced copy is gone");
		assert!(background_picture_path(&app, &newer).is_ok());
	}

	/// When the settings cannot be saved, the new copy goes too, so no file is left that nothing names.
	#[tokio::test]
	async fn a_copy_is_removed_when_the_settings_save_fails() {
		let root = scratch_dir("background-picture-unsaved");
		let app = test_app(&root);
		std::fs::create_dir_all(root.join("data").join("settings.json")).unwrap();
		assert!(choose_background_picture(&app, picture_file(&root, "mine.png", ImageFormat::Png, 40)).await.is_err());
		let left = std::fs::read_dir(root.join("data").join("backgrounds")).map(|dir| dir.count()).unwrap_or(0);
		assert_eq!(left, 0, "the copy stayed in backgrounds");
	}

	#[tokio::test]
	async fn a_file_that_cannot_be_the_background_is_refused_with_one_sentence() {
		let root = scratch_dir("background-picture-refused");
		let app = test_app(&root);
		let gif = picture_file(&root, "moving.gif", ImageFormat::Gif, 40);
		assert_eq!(refusal(choose_background_picture(&app, gif).await), picture_refused());
		let big = root.join("big.png");
		std::fs::File::create(&big).unwrap().set_len(MAX_PICTURE_BYTES + 1).unwrap();
		assert_eq!(refusal(choose_background_picture(&app, big).await), picture_refused());
		assert!(picture_refused().ends_with(" picture of up to 40 MB and 100 megapixels."), "a limit is left out: {}", picture_refused());
		let gone = choose_background_picture(&app, root.join("gone.png")).await;
		assert!(matches!(gone, Err(Stop::Throw(_))), "the learner would read a system error: {gone:?}");
		assert!(app.stores.settings.read_settings().unwrap().is_none(), "nothing saved");
	}

	#[tokio::test]
	async fn a_missing_or_damaged_copy_is_drawn_as_the_fog_and_a_damaged_one_kept_aside() {
		let root = scratch_dir("background-picture-damaged");
		let app = test_app(&root);
		let settings = choose_background_picture(&app, picture_file(&root, "mine.png", ImageFormat::Png, 40)).await.unwrap();
		let name = backdrop_picture(&settings["look"]).unwrap().to_owned();
		let file = app.stores.backgrounds.path_of(&name).unwrap();
		fsx::write_atomic(&file, b"no longer a picture", None).unwrap();
		assert_eq!(background_picture_path(&app, &name), Err(PICTURE_MISSING));
		assert!(!file.exists());
		let kept: Vec<String> = std::fs::read_dir(file.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
		assert!(kept.len() == 1 && kept[0].starts_with(&format!("{name}.corrupt-")), "{kept:?}");
		assert_eq!(background_picture_path(&app, &name), Err(PICTURE_MISSING), "missing now");
		assert_eq!(app.stores.settings.read_settings().unwrap().unwrap()["look"]["backdrop"]["picture"], Json::from(name), "the setting stays");
	}
}
