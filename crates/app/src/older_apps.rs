//! The older apps that used the same data folder: the Tauri app (0.6.x) and the last Electron
//! release (0.5.51). Before this app first opens a folder one of them wrote, it copies the folder
//! once to `data-backup-<version>` beside it, so going back to the older app finds the data as it
//! was. While it runs, it writes its pid to `shell.pid` beside the folder, which Electron 0.5.51
//! reads to refuse starting on the same data.

use std::io;
use std::path::Path;
use std::time::Instant;

use gs_base::config::VERSION;
use gs_base::fsx;

use crate::view_state::ViewStateStore;

const PID_FILE: &str = "shell.pid";

/// What is in the folder but is no learner data: the search model an older app downloaded, and
/// the files this app's own single-instance check makes before the backup runs.
const NOT_DATA: [&str; 3] = ["models", "app.sock", "app.instance"];

/// Backs `data` up once when no run of this app has used it: `view-state.json` is this app's own
/// file, so a folder without it was last written by an older app. A failure is logged and the app
/// opens the folder anyway, as the older apps did.
pub(crate) fn back_up_before_first_open(data: &Path) {
	match back_up(data, VERSION) {
		Ok(Some(done)) => eprintln!("[older-apps] {done}"),
		Ok(None) => {}
		Err(err) => eprintln!("[older-apps] could not back up {} before opening it: {err}", data.display()),
	}
}

fn back_up(data: &Path, version: &str) -> io::Result<Option<String>> {
	let Some(parent) = data.parent() else { return Ok(None) };
	if ViewStateStore::path_in(data).exists() || !has_learner_data(data)? {
		return Ok(None);
	}
	let backup = parent.join(format!("data-backup-{version}"));
	if backup.symlink_metadata().is_ok() {
		return Ok(None);
	}
	let partial = parent.join(format!("data-backup-{version}.partial"));
	fsx::remove_leftover(&partial);
	let started = Instant::now();
	let copied = copy_learner_data(data, &partial).and_then(|()| rename_when_free(&partial, &backup));
	if let Err(err) = copied {
		fsx::remove_leftover(&partial);
		return Err(err);
	}
	Ok(Some(format!("backed up {} to {} in {} ms", data.display(), backup.display(), started.elapsed().as_millis())))
}

/// Renames the finished copy into place. On Windows a virus scanner reads the files just written
/// and the folder cannot be renamed until it lets go, which can take longer than `rename_over` waits.
fn rename_when_free(from: &Path, to: &Path) -> io::Result<()> {
	let mut tries = 0;
	loop {
		match fsx::rename_over(from, to) {
			Err(err) if err.kind() == io::ErrorKind::PermissionDenied && tries < 20 => {
				tries += 1;
				std::thread::sleep(std::time::Duration::from_millis(100));
			}
			done => return done,
		}
	}
}

fn has_learner_data(dir: &Path) -> io::Result<bool> {
	match std::fs::read_dir(dir) {
		Ok(entries) => Ok(entries.flatten().any(|entry| !is_not_data(&entry))),
		Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
		Err(err) => Err(err),
	}
}

fn is_not_data(entry: &std::fs::DirEntry) -> bool {
	NOT_DATA.iter().any(|name| entry.file_name() == *name)
}

fn copy_learner_data(from: &Path, to: &Path) -> io::Result<()> {
	std::fs::create_dir(to)?;
	for entry in std::fs::read_dir(from)? {
		let entry = entry?;
		if is_not_data(&entry) {
			continue;
		}
		let target = to.join(entry.file_name());
		let kind = entry.file_type()?;
		if kind.is_dir() {
			fsx::copy_dir(&entry.path(), &target)?;
		} else if kind.is_file() {
			fsx::copy_synced(&entry.path(), &target)?;
		}
	}
	Ok(())
}

/// Writes this process's pid to `shell.pid` beside `data`.
pub(crate) fn write_pid(data: &Path) {
	let Some(parent) = data.parent() else { return };
	if let Err(err) = fsx::write_text_atomic(&parent.join(PID_FILE), &format!("{}\n", std::process::id())) {
		eprintln!("[older-apps] could not write {PID_FILE}, so Electron 0.5.51 could start beside this app: {err}");
	}
}

/// Removes `shell.pid` beside `data` when it still holds this process's pid.
pub(crate) fn remove_pid(data: &Path) {
	let Some(file) = data.parent().map(|parent| parent.join(PID_FILE)) else { return };
	if std::fs::read_to_string(&file).is_ok_and(|text| text.trim() == std::process::id().to_string()) {
		fsx::remove_leftover(&file);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn temp(name: &str) -> std::path::PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-older-apps-{name}-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(dir.join("data")).unwrap();
		dir
	}

	#[test]
	fn a_folder_an_older_app_wrote_is_backed_up_once_without_the_model() {
		let root = temp("backup");
		let data = root.join("data");
		fsx::write_text_atomic(&data.join("settings.json"), "{}").unwrap();
		fsx::write_text_atomic(&data.join("chats/lesson.json"), "{\"id\":1}").unwrap();
		fsx::write_text_atomic(&data.join("models/model.onnx"), "big").unwrap();

		assert!(back_up(&data, "9.9.9").unwrap().is_some());
		let backup = root.join("data-backup-9.9.9");
		assert_eq!(std::fs::read_to_string(backup.join("chats/lesson.json")).unwrap(), "{\"id\":1}");
		assert!(backup.join("settings.json").is_file());
		assert!(!backup.join("models").exists());
		assert!(!root.join("data-backup-9.9.9.partial").exists());

		fsx::write_text_atomic(&data.join("settings.json"), "{\"changed\":true}").unwrap();
		assert!(back_up(&data, "9.9.9").unwrap().is_none(), "one backup per version");
		assert_eq!(std::fs::read_to_string(backup.join("settings.json")).unwrap(), "{}");
		std::fs::remove_dir_all(root).unwrap();
	}

	#[test]
	fn a_folder_this_app_opened_or_an_empty_one_is_not_backed_up() {
		let root = temp("skip");
		let data = root.join("data");
		assert!(back_up(&data, "9.9.9").unwrap().is_none(), "empty folder");
		fsx::write_text_atomic(&data.join("app.instance"), "1").unwrap();
		fsx::write_text_atomic(&data.join("models/model.onnx"), "big").unwrap();
		assert!(back_up(&data, "9.9.9").unwrap().is_none(), "only this app's instance file and the model");
		assert!(back_up(&root.join("missing"), "9.9.9").unwrap().is_none(), "no folder");
		fsx::write_text_atomic(&data.join("settings.json"), "{}").unwrap();
		fsx::write_text_atomic(&ViewStateStore::path_in(&data), "{}").unwrap();
		assert!(back_up(&data, "9.9.9").unwrap().is_none(), "this app's own folder");
		assert!(!root.join("data-backup-9.9.9").exists());
		std::fs::remove_dir_all(root).unwrap();
	}

	#[test]
	fn the_pid_file_holds_this_process_and_only_its_own_is_removed() {
		let root = temp("pid");
		let data = root.join("data");
		write_pid(&data);
		assert_eq!(std::fs::read_to_string(root.join(PID_FILE)).unwrap(), format!("{}\n", std::process::id()));
		remove_pid(&data);
		assert!(!root.join(PID_FILE).exists());
		fsx::write_text_atomic(&root.join(PID_FILE), "1\n").unwrap();
		remove_pid(&data);
		assert!(root.join(PID_FILE).exists(), "another process's pid stays");
		std::fs::remove_dir_all(root).unwrap();
	}
}
