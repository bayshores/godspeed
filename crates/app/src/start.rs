//! How godspeed-app starts: on the data folder the server would use (`LH_DATA_DIR`, else `data`
//! in the working folder), in a window the learner sees, or hidden for the self-test or the
//! measure run. Until the app takes over from today's, it refuses a data folder or a godspeed
//! folder that is, holds or lies inside the owner's own, under `$HOME` or under the account's own
//! home folder, so a made-up `HOME` cannot hide the real folders. Live lesson turns run safely on
//! copies because `gs_runtime` strips all `GODSPEED_*` variables and talks to the agent only over
//! in-band stdin/stdout pipes.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::{clock, data_lock, tasks};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::os::shell_bridge;
use crate::os::single_instance::{self, InstanceHandle};

pub(crate) const USAGE: &str = "usage: godspeed-app [--self-test | --measure]";

/// How the app runs: in a window the learner sees, or hidden for the self-test or the measure run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
	Shown,
	SelfTest,
	Measure,
}

/// How the command line asks the app to run.
pub(crate) fn args(args: impl Iterator<Item = String>) -> Result<Mode, String> {
	let mut mode = Mode::Shown;
	for arg in args {
		mode = match (arg.as_str(), mode) {
			("--self-test", Mode::Shown) => Mode::SelfTest,
			("--measure", Mode::Shown) => Mode::Measure,
			_ => return Err(USAGE.to_owned()),
		};
	}
	Ok(mode)
}

/// The services on the data folder, with the folder's lock, held for the whole run where the
/// folder can be locked.
pub(crate) struct Started {
	pub(crate) app: Arc<gs_services::App>,
	pub(crate) instance: Option<InstanceHandle>,
	pub(crate) shell_rx: Option<UnboundedReceiver<Vec<u8>>>,
	pub(crate) data_lock: Option<File>,
}

/// Outcome of `start`: either services are live, or a second `Mode::Shown` launch handed off to
/// the already-running instance and should exit 0 cleanly.
pub(crate) enum StartOutcome {
	Ready(Started),
	HandedOff,
}

/// The services' start on the data folder, once the guard has let it through.
pub(crate) async fn start(mode: Mode) -> Result<StartOutcome, String> {
	tasks::set_runtime();
	clock::init_from_env()?;
	let mut homes: Vec<PathBuf> = std::env::var_os("HOME").map(PathBuf::from).into_iter().collect();
	homes.extend(account_home()?);
	let mut paths = Paths::from_env();
	if let Ok(exe) = std::env::current_exe() {
		let appdir = std::env::var_os("APPDIR").filter(|v| !v.is_empty()).map(PathBuf::from);
		if let Some(packaged) = resolve_packaged_resources(&exe, std::env::consts::OS, appdir.as_deref()) {
			paths.resources = packaged;
		}
	}
	guard(&paths.data, "its data folder", &homes)?;
	// Fast-path read-only probe so a second launch wakes a running primary immediately without
	// waiting on `data_lock` and without ever unlinking or overwriting the primary's socket.
	if mode == Mode::Shown && single_instance::try_handoff(&paths.data) {
		return Ok(StartOutcome::HandedOff);
	}
	let lock = match data_lock::lock(&paths).await {
		Ok(Some(lock)) => Some(lock),
		Ok(None) => {
			eprintln!("[start] {} cannot be locked, so it is open without its lock", paths.data.display());
			None
		}
		Err(data_lock::HeldElsewhere) => {
			// Another launch may have been binding while our initial probe ran; retry handoff
			// read-only before reporting the folder in use.
			if mode == Mode::Shown && single_instance::try_handoff(&paths.data) {
				return Ok(StartOutcome::HandedOff);
			}
			return Err(format!("another godspeed is using {}", paths.data.display()));
		}
	};
	let instance = if mode == Mode::Shown {
		// On platforms without directory locks (Windows), check handoff once more before binding.
		if lock.is_none() && single_instance::try_handoff(&paths.data) {
			return Ok(StartOutcome::HandedOff);
		}
		Some(single_instance::bind(&paths.data)?)
	} else {
		None
	};
	gs_services::app::old_talk::back_up_talk(&paths);
	let (shell, shell_rx) = if mode == Mode::Shown {
		let (link, rx) = shell_bridge::open_shell_link();
		(Some(link), Some(rx))
	} else {
		(None, None)
	};
	let app = gs_services::App::new(paths, shell);
	let folder = gs_services::app::agent_folder::agent_folder_view(&app)["folder"].str_or_empty().to_owned();
	guard(Path::new(&folder), "its godspeed folder", &homes)?;
	if mode == Mode::Shown {
		gs_services::app::menu_bar_countdown::start_menu_bar_countdown(&app);
		gs_services::app::deadline_reminder::start_deadline_reminders(&app);
	}
	// Upgrade old prep records on start. Background startup catch-up (pending mocks, health check,
	// lesson catch-up) stays deferred until the native app replaces the desktop shell.
	let upgraded = gs_services::spaces::upgrade_old_preps(&app);
	if upgraded > 0 {
		eprintln!("[start] {upgraded} spaces saved as preps were upgraded");
	}
	Ok(StartOutcome::Ready(Started { app, instance, shell_rx, data_lock: lock }))
}

/// Resolves the bundled resource folder relative to a packaged executable, returning `None` for
/// dev checkouts so `Paths::from_env()` keeps the repo working directory.
/// - macOS `.app`: `<bundle>/Contents/MacOS/<bin>` -> `<bundle>/Contents/Resources`
/// - Windows: `<dir>/<bin>.exe` -> `<dir>` (when `models/` or `agent/claude-helper.mjs` is present)
/// - Linux: `$APPDIR/usr/lib/godspeed`, then `<prefix>/bin/<bin>` -> `<prefix>/lib/godspeed`
pub(crate) fn resolve_packaged_resources(exe: &Path, os: &str, appdir: Option<&Path>) -> Option<PathBuf> {
	let exe_dir = exe.parent()?;
	let candidates: Vec<PathBuf> = match os {
		"macos" => {
			let contents = exe_dir.parent()?;
			let in_macos_dir = exe_dir.file_name().is_some_and(|n| n == "MacOS");
			let in_contents = contents.file_name().is_some_and(|n| n == "Contents");
			let in_bundle = contents.parent().and_then(Path::extension).is_some_and(|ext| ext == "app");
			if in_macos_dir && in_contents && in_bundle {
				vec![contents.join("Resources")]
			} else {
				Vec::new()
			}
		}
		"windows" => vec![exe_dir.to_path_buf()],
		_ => {
			let mut dirs = Vec::new();
			if let Some(dir) = appdir {
				dirs.push(dir.join("usr/lib/godspeed"));
			}
			if exe_dir.file_name().is_some_and(|n| n == "bin")
				&& let Some(prefix) = exe_dir.parent()
			{
				dirs.push(prefix.join("lib/godspeed"));
			}
			dirs
		}
	};
	candidates.into_iter().find(|dir| has_bundled_resources(dir))
}

fn has_bundled_resources(dir: &Path) -> bool {
	dir.join("models").is_dir() || dir.join("agent/claude-helper.mjs").is_file()
}

/// The home folder the account itself names, whatever `HOME` says.
#[cfg(unix)]
fn account_home() -> Result<Option<PathBuf>, String> {
	let user = nix::unistd::User::from_uid(nix::unistd::getuid()).map_err(|err| format!("cannot read this account's home folder: {err}"))?;
	user.map(|user| Some(user.dir)).ok_or_else(|| "this account has no home folder".to_owned())
}

/// Only `HOME` is guarded where no account names its home folder this way.
#[cfg(not(unix))]
fn account_home() -> Result<Option<PathBuf>, String> {
	Ok(None)
}

/// Err when `folder` (the app's `what`) is, holds or lies inside
/// `<home>/Library/Application Support/godspeed` or `<home>/godspeed` of any of `homes`. Paths are
/// compared part by part after following links as far as they exist, so a name that only begins
/// with the same letters passes.
fn guard(folder: &Path, what: &str, homes: &[PathBuf]) -> Result<(), String> {
	if homes.is_empty() {
		return Err("there is no home folder to guard: HOME is not set".to_owned());
	}
	let folder = whole_where_it_exists(folder);
	for real in homes.iter().flat_map(|home| [home.join("Library/Application Support/godspeed"), home.join("godspeed")]) {
		let real = whole_where_it_exists(&real);
		if folder.starts_with(&real) || real.starts_with(&folder) {
			return Err(format!("godspeed-app will not open {}, {what}: it is, holds or lies in the owner's {}. Until it takes over from today's app, it runs on a copy (LH_DATA_DIR) with a HOME of its own.", folder.display(), real.display()));
		}
	}
	Ok(())
}

/// `path` with its links followed as far as it exists, and the rest as written: a folder that is
/// not there yet is still compared by where it would be.
fn whole_where_it_exists(path: &Path) -> PathBuf {
	let mut missing = Vec::new();
	let mut at = path;
	loop {
		if let Ok(whole) = std::fs::canonicalize(at) {
			return missing.iter().rev().fold(whole, |whole, part| whole.join(part));
		}
		let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else { return path.to_path_buf() };
		missing.push(name);
		at = parent;
	}
}

#[cfg(test)]
mod tests {
	use std::fs;

	use gs_base::ids;

	use super::*;

	/// A made-up home folder under the temp folder, removed when the test ends.
	struct FakeHome(PathBuf);

	impl Drop for FakeHome {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	fn fake_home() -> FakeHome {
		let home = FakeHome(std::env::temp_dir().join(format!("gs-start-{}", ids::uuid())));
		fs::create_dir_all(home.0.join("Library/Application Support/godspeed")).unwrap();
		fs::create_dir_all(home.0.join("godspeed")).unwrap();
		home
	}

	fn refused(folder: &Path, homes: &[PathBuf]) -> bool {
		guard(folder, "its data folder", homes).is_err()
	}

	#[test]
	fn a_folder_beside_the_real_one_with_the_same_first_letters_is_let_through() {
		let home = fake_home();
		let beside = home.0.join("Library/Application Support/godspeed-gpui-trial");
		fs::create_dir_all(&beside).unwrap();
		assert!(!refused(&beside, std::slice::from_ref(&home.0)));
		assert!(!refused(&home.0.join("copy/godspeed"), std::slice::from_ref(&home.0)), "a copy named godspeed elsewhere, not there yet");
	}

	#[test]
	fn the_real_folders_and_a_folder_inside_or_around_them_are_refused() {
		let home = fake_home();
		let homes = std::slice::from_ref(&home.0);
		assert!(refused(&home.0.join("Library/Application Support/godspeed"), homes), "the data folder itself");
		assert!(refused(&home.0.join("godspeed/trial"), homes), "a folder inside ~/godspeed, not there yet");
		assert!(refused(&home.0.join("Library"), homes), "a folder that holds the data folder");
		assert!(guard(&home.0.join("godspeed"), "its godspeed folder", homes).is_err_and(|why| why.contains("its godspeed folder")), "the godspeed folder, named");
	}

	#[cfg(unix)]
	#[test]
	fn a_link_into_a_real_folder_is_refused() {
		let home = fake_home();
		let link = home.0.join("link");
		std::os::unix::fs::symlink(home.0.join("godspeed"), &link).unwrap();
		assert!(refused(&link.join("data"), std::slice::from_ref(&home.0)));
	}

	#[cfg(unix)]
	#[test]
	fn a_real_folder_that_is_not_there_yet_is_found_through_a_link_in_the_home_path() {
		let home = fake_home();
		fs::remove_dir_all(home.0.join("Library/Application Support/godspeed")).unwrap();
		let linked = FakeHome(std::env::temp_dir().join(format!("gs-start-link-{}", ids::uuid())));
		std::os::unix::fs::symlink(&home.0, &linked.0).unwrap();
		assert!(refused(&home.0.join("Library"), std::slice::from_ref(&linked.0)), "a folder that holds where the data folder would be");
	}

	#[test]
	fn a_made_up_home_does_not_hide_the_real_folders_of_the_other() {
		let (made_up, real) = (fake_home(), fake_home());
		let folder = real.0.join("godspeed/data");
		assert!(!refused(&folder, std::slice::from_ref(&made_up.0)), "the made-up home alone lets it through");
		assert!(refused(&folder, &[made_up.0.clone(), real.0.clone()]), "the account's home refuses it");
		assert!(refused(&folder, &[]), "no home at all is refused");
	}

	#[cfg(unix)]
	#[test]
	fn the_account_names_a_home_folder() {
		assert!(account_home().is_ok_and(|home| home.is_some_and(|home| home.is_absolute())));
	}

	#[test]
	fn the_command_line_may_ask_for_the_self_test_or_the_measure_run() {
		let parse = |line: &[&str]| args(line.iter().map(|arg| (*arg).to_owned()));
		assert_eq!(parse(&[]), Ok(Mode::Shown));
		assert_eq!(parse(&["--self-test"]), Ok(Mode::SelfTest));
		assert_eq!(parse(&["--measure"]), Ok(Mode::Measure));
		for refused in [&["--self-test", "--measure"][..], &["--trial", "/t"], &["--other"]] {
			assert_eq!(parse(refused), Err(USAGE.to_owned()), "{refused:?}");
		}
	}

	#[test]
	fn packaged_resources_resolve_per_os_and_fall_back_in_dev() {
		let root = FakeHome(std::env::temp_dir().join(format!("gs-start-pkg-{}", ids::uuid())));

		// macOS .app bundle
		let mac_exe = root.0.join("godspeed.app/Contents/MacOS/godspeed");
		let mac_res = root.0.join("godspeed.app/Contents/Resources");
		fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
		fs::create_dir_all(mac_res.join("models")).unwrap();
		assert_eq!(resolve_packaged_resources(&mac_exe, "macos", None), Some(mac_res));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/debug/godspeed-app"), "macos", None), None);

		// Windows install folder
		let win_dir = root.0.join("win-app");
		fs::create_dir_all(win_dir.join("agent")).unwrap();
		gs_base::fsx::write_text_atomic(&win_dir.join("agent/claude-helper.mjs"), "export {};").unwrap();
		assert_eq!(resolve_packaged_resources(&win_dir.join("godspeed.exe"), "windows", None), Some(win_dir));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/debug/godspeed-app.exe"), "windows", None), None);

		// Linux AppDir and /usr/lib/godspeed
		let appdir = root.0.join("appdir");
		let appdir_res = appdir.join("usr/lib/godspeed");
		fs::create_dir_all(appdir_res.join("models")).unwrap();
		let linux_bin = root.0.join("usr/bin/godspeed");
		let linux_res = root.0.join("usr/lib/godspeed");
		fs::create_dir_all(linux_bin.parent().unwrap()).unwrap();
		fs::create_dir_all(linux_res.join("models")).unwrap();
		assert_eq!(resolve_packaged_resources(&linux_bin, "linux", Some(&appdir)), Some(appdir_res));
		assert_eq!(resolve_packaged_resources(&linux_bin, "linux", None), Some(linux_res));
		assert_eq!(resolve_packaged_resources(&root.0.join("target/release/godspeed-app"), "linux", None), None);
	}
}
