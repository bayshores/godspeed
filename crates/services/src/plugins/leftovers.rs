//! What an install that was cut off left beside the plugins: the folder of the old version while
//! the new one takes its place, and staging folders. Saved data in them goes back to its plugin.

use std::io;
use std::path::Path;

use gs_base::{fsx, ids};

use super::installed::{REPLACED_PREFIX, plugin_dir, plugins_root};
use super::manifest::{DATA_FOLDER, read_manifest};
use crate::App;

/// Brings `from`, a folder that holds plugin `id`, together with the plugin's own folder, and
/// removes what is left of it. A missing plugin gets the whole folder, one without saved data gets
/// the data. When both hold data, `from` is kept under another name and neither is written over.
/// The caller holds the plugin's lock, or runs before anything can open a plugin.
pub(super) fn settle(app: &App, from: &Path, id: &str) -> io::Result<()> {
	if !from.try_exists()? {
		return Ok(());
	}
	let dir = plugin_dir(app, id);
	if !dir.try_exists()? {
		return std::fs::rename(from, &dir);
	}
	let (saved, place) = (from.join(DATA_FOLDER), dir.join(DATA_FOLDER));
	if saved.try_exists()? {
		if place.try_exists()? {
			let kept = plugins_root(app).join(format!(".kept-{id}-{}", ids::uuid()));
			std::fs::rename(from, &kept)?;
			eprintln!("[plugins] {id} has newer saved data; kept the older data in {}", kept.display());
			return Ok(());
		}
		std::fs::rename(&saved, &place)?;
	}
	fsx::remove_leftover(from);
	Ok(())
}

/// Finishes or takes back the plugin updates the app was closed in the middle of. Runs at start,
/// before a plugin can be opened or installed.
pub fn finish_cut_off_updates(app: &App) {
	let root = plugins_root(app);
	let entries: Vec<_> = match std::fs::read_dir(&root) {
		Ok(entries) => entries.flatten().collect(),
		Err(err) if err.kind() == io::ErrorKind::NotFound => return,
		Err(err) => {
			eprintln!("[plugins] could not look for cut off updates in {}: {err}", root.display());
			return;
		}
	};
	for entry in entries {
		let (name, from) = (entry.file_name().to_string_lossy().into_owned(), entry.path());
		let settled = if let Some(id) = name.strip_prefix(REPLACED_PREFIX) {
			settle(app, &from, id).map_err(|e| e.to_string())
		} else if name.starts_with(".staging-") || name.starts_with(".old-") {
			// Version 0.6.89 and older moved the saved data into the staging folder during an update, and
			// the plugin itself into the old one.
			let holds_data = from.join(DATA_FOLDER).try_exists().unwrap_or(true);
			match read_manifest(&from) {
				Ok(manifest) if holds_data || name.starts_with(".old-") => settle(app, &from, manifest["id"].str_or_empty()).map_err(|e| e.to_string()),
				Err(why) if holds_data => Err(why),
				_ => {
					fsx::remove_leftover(&from);
					Ok(())
				}
			}
		} else {
			continue;
		};
		if let Err(err) = settled {
			eprintln!("[plugins] could not put {} back in its place: {err}", from.display());
		}
	}
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use gs_json::{Json, json};

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::plugins::installed::{list_plugins, remove_plugin, replaced_dir};
	use crate::plugins::storage::{storage_get, storage_set};
	use crate::plugins::test_plugin::{install_test_plugin, manifest_text};

	/// Writes the files of the test plugin's next version into `dir`.
	fn write_next_version(dir: &Path) {
		fsx::write_text_atomic(&dir.join("manifest.json"), &manifest_text(&json!({ "version": "0.2.0" }))).unwrap();
		fsx::write_text_atomic(&dir.join("index.html"), "v2").unwrap();
	}

	fn install_with_score(app: &App) -> PathBuf {
		install_test_plugin(app, &json!({}));
		storage_set(app, "memes", "score", &json!(7)).unwrap();
		plugin_dir(app, "memes")
	}

	fn page(app: &App) -> String {
		std::fs::read_to_string(plugin_dir(app, "memes").join("index.html")).unwrap()
	}

	/// The plugin loads with its saved score, and its folder is the only one left.
	fn assert_whole(app: &App) {
		let list = list_plugins(app).unwrap();
		assert_eq!((list.items().len(), list[0]["error"].clone()), (1, Json::Null));
		assert_eq!(storage_get(app, "memes", "score"), Ok(json!(7)));
		let left: Vec<_> = std::fs::read_dir(plugins_root(app)).unwrap().map(|e| e.unwrap().file_name()).collect();
		assert_eq!(left, ["memes"]);
	}

	#[test]
	fn an_update_cut_off_before_the_new_files_are_in_place_is_taken_back() {
		let root = scratch_dir("plugin-cut-off-early");
		let app = test_app(&root);
		let dir = install_with_score(&app);
		std::fs::rename(&dir, replaced_dir(&app, "memes")).unwrap();
		write_next_version(&plugins_root(&app).join(".staging-x"));
		finish_cut_off_updates(&app);
		assert_whole(&app);
		assert_eq!(page(&app), "<!doctype html>");
	}

	#[test]
	fn an_update_cut_off_before_the_data_moved_is_finished_at_start_and_by_the_next_install() {
		for at_start in [true, false] {
			let root = scratch_dir("plugin-cut-off-late");
			let app = test_app(&root);
			let dir = install_with_score(&app);
			std::fs::rename(&dir, replaced_dir(&app, "memes")).unwrap();
			write_next_version(&dir);
			if at_start {
				finish_cut_off_updates(&app);
				assert_eq!(page(&app), "v2");
			} else {
				install_test_plugin(&app, &json!({}));
			}
			assert_whole(&app);
		}
	}

	#[test]
	fn data_an_older_version_left_in_its_staging_folder_goes_back() {
		for plugin_left in [true, false] {
			let root = scratch_dir("plugin-cut-off-older");
			let app = test_app(&root);
			let dir = install_with_score(&app);
			let staged = plugins_root(&app).join(".staging-x");
			write_next_version(&staged);
			std::fs::rename(dir.join("data"), staged.join("data")).unwrap();
			if !plugin_left {
				std::fs::rename(&dir, plugins_root(&app).join(".old-y")).unwrap();
			}
			finish_cut_off_updates(&app);
			assert_whole(&app);
			if plugin_left {
				assert_eq!(page(&app), "<!doctype html>");
			}
		}
	}

	#[test]
	fn a_plugin_without_data_that_an_older_version_moved_aside_goes_back() {
		let root = scratch_dir("plugin-cut-off-no-data");
		let app = test_app(&root);
		install_test_plugin(&app, &json!({}));
		write_next_version(&plugins_root(&app).join(".staging-x"));
		std::fs::rename(plugin_dir(&app, "memes"), plugins_root(&app).join(".old-y")).unwrap();
		finish_cut_off_updates(&app);
		assert_eq!(page(&app), "<!doctype html>");
		assert_eq!(std::fs::read_dir(plugins_root(&app)).unwrap().count(), 1, "a leftover folder stayed");
	}

	#[test]
	fn data_saved_since_the_update_was_cut_off_is_not_written_over_and_the_older_data_is_kept() {
		let root = scratch_dir("plugin-cut-off-both");
		let app = test_app(&root);
		let dir = install_with_score(&app);
		std::fs::rename(&dir, replaced_dir(&app, "memes")).unwrap();
		write_next_version(&dir);
		storage_set(&app, "memes", "score", &json!(1)).unwrap();
		finish_cut_off_updates(&app);
		finish_cut_off_updates(&app);
		assert_eq!(storage_get(&app, "memes", "score"), Ok(json!(1)));
		let kept: Vec<_> = std::fs::read_dir(plugins_root(&app)).unwrap().map(|e| e.unwrap()).filter(|e| e.file_name() != "memes").collect();
		assert_eq!(kept.len(), 1);
		assert_eq!(fsx::read_json(&kept[0].path().join("data/score.json")), Some(json!(7)));
	}

	#[test]
	fn a_removed_plugin_does_not_come_back_at_the_next_start() {
		let root = scratch_dir("plugin-cut-off-removed");
		let app = test_app(&root);
		install_with_score(&app);
		// The old version's folder, left when it could not be deleted after an update.
		write_next_version(&replaced_dir(&app, "memes"));
		remove_plugin(&app, "memes").unwrap();
		finish_cut_off_updates(&app);
		assert_eq!(list_plugins(&app).unwrap(), json!([]));
	}
}
