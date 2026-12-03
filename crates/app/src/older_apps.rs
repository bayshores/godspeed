//! The older apps that used the same data folder: the Tauri app (0.6.x) and the last Electron
//! release (0.5.51). Before this app first opens a folder one of them wrote, it copies the folder
//! once to `data-backup-<version>` beside it, so going back to the older app finds the data as it
//! was. It does not start while Electron 0.5.51 runs on the folder, and while it runs it writes
//! its pid to `shell.pid` beside the folder, which Electron 0.5.51 reads to refuse starting on the
//! same data. Neither app's own single-instance check sees the other.

use std::io;
use std::path::Path;
use std::time::Instant;

use gs_base::config::VERSION;
use gs_base::fsx;

use crate::os::single_instance;
use crate::view_state::ViewStateStore;

pub(crate) const STILL_OPEN: &str = "The old godspeed is still open. Quit it, then open godspeed again.";

const PID_FILE: &str = "shell.pid";

/// What is in the folder but is no learner data: the search model an older app downloaded, and
/// the files this app's own single-instance check makes before the backup runs.
const NOT_DATA: [&str; 3] = ["models", single_instance::SOCKET_FILE, single_instance::MARKER_FILE];

/// Whether Electron godspeed runs on `data`: its userData is the folder that holds `data`.
pub(crate) fn electron_running(data: &Path) -> bool {
	data.parent().is_some_and(electron_holds)
}

#[cfg(unix)]
fn electron_holds(user_data: &Path) -> bool {
	// A symlink to the socket Chromium's ProcessSingleton listens on: connecting is how Chromium
	// finds a running copy, and closing without a message makes it do nothing.
	std::os::unix::net::UnixStream::connect(user_data.join("SingletonSocket")).is_ok()
}

#[cfg(windows)]
fn electron_holds(user_data: &Path) -> bool {
	const SHARING_VIOLATION: i32 = 32;
	let lockfile = user_data.join("lockfile");
	// Chromium holds it open without write sharing while it runs, and deletes it on close.
	lockfile.exists() && std::fs::OpenOptions::new().write(true).open(&lockfile).is_err_and(|err| err.raw_os_error() == Some(SHARING_VIOLATION))
}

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
	// A large folder takes seconds (3.2 GB took 16 s on Windows), before any window shows.
	eprintln!("[older-apps] backing up {} to {} before opening it", data.display(), backup.display());
	let started = Instant::now();
	let copied = copy_learner_data(data, &partial).and_then(|()| fsx::rename_over(&partial, &backup));
	if let Err(err) = copied {
		fsx::remove_leftover(&partial);
		return Err(err);
	}
	Ok(Some(format!("backed up {} to {} in {} ms", data.display(), backup.display(), started.elapsed().as_millis())))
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
		if !is_not_data(&entry) {
			fsx::copy_entry(&entry, &to.join(entry.file_name()))?;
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
	#[cfg(unix)]
	fn a_listening_singleton_socket_beside_the_data_means_electron_runs() {
		// A short folder: a Unix socket's path is capped near 104 bytes, as Electron's own is.
		let root = std::env::temp_dir().join(format!("gs-e-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&root);
		let data = root.join("data");
		std::fs::create_dir_all(&data).unwrap();
		assert!(!electron_running(&data), "no socket");
		std::os::unix::fs::symlink(root.join("gone"), root.join("SingletonSocket")).unwrap();
		assert!(!electron_running(&data), "a socket nobody listens on");
		std::fs::remove_file(root.join("SingletonSocket")).unwrap();
		let _listener = std::os::unix::net::UnixListener::bind(root.join("s")).unwrap();
		std::os::unix::fs::symlink(root.join("s"), root.join("SingletonSocket")).unwrap();
		assert!(electron_running(&data));
		std::fs::remove_dir_all(root).unwrap();
	}

	#[test]
	#[cfg(windows)]
	fn a_lockfile_held_without_write_sharing_beside_the_data_means_electron_runs() {
		use std::os::windows::fs::OpenOptionsExt;
		let root = temp("electron");
		let data = root.join("data");
		assert!(!electron_running(&data));
		let held = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(root.join("lockfile")).unwrap();
		assert!(electron_running(&data));
		drop(held);
		assert!(!electron_running(&data));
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
