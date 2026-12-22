//! What a program godspeed starts runs under: the app's own variables it must not inherit, the
//! login shell that reads the learner's profile, finding programs on PATH, hiding Windows console
//! windows, and the start itself. The agent runtime, mock runner, transcriber and the app's link
//! opener use them. Also tells the app whether it runs from an AppImage of its own.

use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::{Child, Command};

/// Apps opened from the Dock don't inherit the shell's PATH, so the Homebrew prefixes are
/// searched explicitly.
pub const HOMEBREW_BIN_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// What an AppImage sets for itself besides the paths into its own folder.
const APPIMAGE_VARIABLES: [&str; 6] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "PYTHONDONTWRITEBYTECODE"];

/// Whether `key` is one of the app's own variables: the server's (`LH_`) or Tauri's.
fn app_variable(key: &OsStr) -> bool {
	let upper = key.to_string_lossy().to_ascii_uppercase();
	upper.starts_with("LH_") || upper.starts_with("TAURI_")
}

/// The app's environment (`vars`) as a program it starts gets it: without the app's own variables
/// and, on Linux, without what an AppImage set for itself. With those, the program would load the
/// AppImage's older libraries, and Python would look for its own modules in there and stop.
pub fn program_vars(vars: impl IntoIterator<Item = (OsString, OsString)>, os: &str) -> Vec<(OsString, OsString)> {
	let vars: Vec<_> = vars.into_iter().filter(|(key, _)| !app_variable(key)).collect();
	let appdir = vars.iter().find(|(key, _)| os == "linux" && key == "APPDIR").map(|(_, value)| PathBuf::from(value));
	let Some(folders) = appdir.and_then(appimage_folders) else { return vars };
	vars.into_iter()
		.filter(|(key, _)| !APPIMAGE_VARIABLES.iter().any(|name| key == name))
		.filter_map(|(key, value)| Some((key, without_folders(value, &folders)?)))
		.collect()
}

/// The folder an AppImage runs in, from its `APPDIR`: with links resolved, as the AppImage's start
/// program writes it, and as it stands. None for an empty path or the root, which every path lies
/// inside.
fn appimage_folders(appdir: PathBuf) -> Option<[PathBuf; 2]> {
	if !appdir.has_root() || appdir.parent().is_none() {
		return None;
	}
	Some([crate::fsx::real_path(&appdir).unwrap_or_else(|| appdir.clone()), appdir])
}

fn inside(path: &Path, folders: &[PathBuf]) -> bool {
	folders.iter().any(|folder| path.starts_with(folder))
}

/// The path in `key` (`APPIMAGE`, `APPDIR` or `OWD`) when the AppImage that set it is the one `exe`,
/// the running program, runs from. Another AppImage's variables reach this app too: a code editor
/// passes its own on to its terminal. None then, and outside any AppImage.
pub fn own_appimage_path(key: &str, exe: &Path) -> Option<PathBuf> {
	own_appimage_path_in(key, exe, crate::config::env_path)
}

fn own_appimage_path_in(key: &str, exe: &Path, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
	let folders = appimage_folders(var("APPDIR")?)?;
	if inside(exe, &folders) { var(key) } else { None }
}

/// A path, or a list of them, without those inside `folders`: an AppImage puts its own in front of
/// the learner's. None when nothing is left.
fn without_folders(value: OsString, folders: &[PathBuf]) -> Option<OsString> {
	if !std::env::split_paths(&value).any(|path| inside(&path, folders)) {
		return Some(value);
	}
	// The AppImage leaves an empty path behind an unset variable, which would mean the current folder.
	let kept = std::env::split_paths(&value).filter(|path| !path.as_os_str().is_empty() && !inside(path, folders));
	// Joining fails only on a path that holds the separator, and these were just split at it.
	std::env::join_paths(kept).ok().filter(|left| !left.is_empty())
}

/// The shells that read the learner's profile the way `-l -i -c` expects; any other `$SHELL`
/// (fish, nu) is replaced by the system's own.
const KNOWN_SHELLS: [&str; 5] = ["zsh", "bash", "sh", "dash", "ksh"];

pub fn login_shell(shell: &str, os: &str) -> String {
	let known = Path::new(shell).file_name().and_then(OsStr::to_str).is_some_and(|name| KNOWN_SHELLS.contains(&name));
	if known {
		shell.to_owned()
	} else if os == "macos" {
		"/bin/zsh".to_owned()
	} else {
		"/bin/bash".to_owned()
	}
}

/// The first executable named `name` on `path_env` or in the `extra` folders (the Homebrew
/// prefixes in production; tests pass none) that `accept` takes.
pub fn find_in(name: &str, path_env: Option<&str>, extra: &[&str], accept: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
	let delimiter = if cfg!(windows) { ';' } else { ':' };
	let exe = format!("{name}.exe");
	let names: &[&str] = if cfg!(windows) { &[&exe, name] } else { &[name] };
	let dirs = path_env.unwrap_or("").split(delimiter).filter(|dir| !dir.is_empty()).chain(extra.iter().copied());
	for dir in dirs {
		for n in names {
			let candidate = join_program(dir, n);
			if is_executable_file(&candidate) && accept(&candidate) {
				return Some(candidate);
			}
		}
	}
	None
}

/// `fs.accessSync(p, X_OK)` then `statSync(p).isFile()`.
fn is_executable_file(candidate: &Path) -> bool {
	std::fs::metadata(candidate).is_ok_and(|meta| meta.is_file() && can_execute(&meta))
}

#[cfg(unix)]
fn can_execute(meta: &std::fs::Metadata) -> bool {
	std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0
}

#[cfg(not(unix))]
fn can_execute(_meta: &std::fs::Metadata) -> bool {
	true
}

#[cfg(unix)]
fn join_program(dir: &str, name: &str) -> PathBuf {
	PathBuf::from(crate::posix::join(&[dir, name]))
}

#[cfg(not(unix))]
fn join_program(dir: &str, name: &str) -> PathBuf {
	Path::new(dir).join(name)
}

/// On Windows a console program started from a window app opens a console window of its own.
#[cfg(windows)]
pub fn hide_window(command: &mut Command) {
	const CREATE_NO_WINDOW: u32 = 0x0800_0000;
	command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_window(_command: &mut Command) {}

/// Starts the program. Linux refuses to run a file that any process still holds open for
/// writing, which a just-written program is for a moment whenever another thread forks, so that
/// one refusal is tried again for up to 200 ms.
pub fn start(command: &mut Command) -> std::io::Result<Child> {
	let mut tries = 0;
	loop {
		match command.spawn() {
			Err(err) if err.kind() == ErrorKind::ExecutableFileBusy && tries < 20 => {
				tries += 1;
				std::thread::sleep(Duration::from_millis(10));
			}
			started => return started,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// What a program gets of `vars`, as `KEY=value`.
	fn given(vars: &[(&str, &str)], os: &str) -> Vec<String> {
		let vars = vars.iter().map(|(key, value)| (OsString::from(key), OsString::from(value)));
		program_vars(vars, os).into_iter().map(|(key, value)| format!("{}={}", key.to_string_lossy(), value.to_string_lossy())).collect()
	}

	#[test]
	fn no_program_gets_the_apps_own_variables() {
		for os in ["linux", "macos", "windows"] {
			assert_eq!(given(&[("LH_DATA_DIR", "/d"), ("tauri_env_debug", "1"), ("PATH", "/bin")], os), ["PATH=/bin"], "{os}");
		}
	}

	#[test]
	fn a_program_started_from_an_appimage_gets_none_of_its_settings() {
		let vars = [
			("APPDIR", "/tmp/.mount_g"),
			("APPIMAGE", "/home/me/godspeed.AppImage"),
			("ARGV0", "./godspeed.AppImage"),
			("OWD", "/home/me"),
			("PYTHONHOME", "/tmp/.mount_g/usr/"),
			("PYTHONDONTWRITEBYTECODE", "1"),
			("GTK_THEME", "Adwaita:light"),
			("GTK_PATH", "/tmp/.mount_g//usr/lib/gtk-3.0"),
			("HOME", "/home/me"),
			("DISPLAY", ":0"),
			("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
		];
		assert_eq!(given(&vars, "linux"), ["HOME=/home/me", "DISPLAY=:0", "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus"]);
		assert_eq!(given(&vars, "macos").len(), vars.len(), "only Linux runs from an AppImage");
	}

	#[test]
	fn without_an_appimage_the_learners_own_settings_stay() {
		let own = [("PYTHONHOME", "/opt/python"), ("GTK_THEME", "Mine"), ("LD_LIBRARY_PATH", "/opt/cuda")];
		assert_eq!(given(&own, "linux").len(), own.len());
		for appdir in ["", "/"] {
			assert_eq!(given(&[("APPDIR", appdir), ("PATH", "/bin")], "linux"), [format!("APPDIR={appdir}"), "PATH=/bin".to_owned()]);
		}
	}

	#[cfg(unix)]
	#[test]
	fn the_learners_own_folders_stay_in_a_list_the_appimage_added_to() {
		let vars = [
			("APPDIR", "/tmp/.mount_g"),
			("PATH", "/tmp/.mount_g/usr/bin/:/tmp/.mount_g/bin/:/usr/bin:/bin"),
			("XDG_DATA_DIRS", "/tmp/.mount_g/usr/share/:/tmp/.mount_g/usr/share:/usr/share:"),
			("LD_LIBRARY_PATH", "/tmp/.mount_g/usr/lib/:/opt/cuda"),
			("PYTHONPATH", "/tmp/.mount_g/usr/share/pyshared/:"),
			("MANPATH", "/tmp/.mount_gone::/usr/man"),
		];
		assert_eq!(given(&vars, "linux"), ["PATH=/usr/bin:/bin", "XDG_DATA_DIRS=/usr/share", "LD_LIBRARY_PATH=/opt/cuda", "MANPATH=/tmp/.mount_gone::/usr/man"]);
	}

	#[cfg(unix)]
	#[test]
	fn the_appimages_folder_is_known_by_its_real_path_too() {
		let scratch = std::env::temp_dir().join(format!("gs-base-child-env-appdir-{}", crate::ids::uuid()));
		std::fs::create_dir_all(scratch.join("mount")).unwrap();
		std::os::unix::fs::symlink(scratch.join("mount"), scratch.join("link")).unwrap();
		let (link, real) = (scratch.join("link"), crate::fsx::real_path(&scratch.join("mount")).unwrap());
		let vars = [("APPDIR", link.to_str().unwrap()), ("PYTHONHOME", real.to_str().unwrap()), ("GTK_PATH", link.to_str().unwrap())];
		let left = given(&vars, "linux");
		let _ = std::fs::remove_dir_all(&scratch);
		assert!(left.is_empty(), "{left:?}");
	}

	/// `key` as the program `exe` reads it, started under `vars`.
	fn own(key: &str, exe: &str, vars: &[(&str, &str)]) -> Option<PathBuf> {
		own_appimage_path_in(key, Path::new(exe), |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| PathBuf::from(value)))
	}

	#[test]
	fn an_appimages_variables_count_only_for_the_program_inside_it() {
		let vars = [("APPDIR", "/tmp/.mount_g"), ("APPIMAGE", "/home/me/godspeed.AppImage"), ("OWD", "/home/me/project")];
		for (key, value) in vars {
			assert_eq!(own(key, "/tmp/.mount_g/usr/bin/godspeed", &vars), Some(PathBuf::from(value)), "{key} in its own AppImage");
			// The .deb's program, started from the terminal of an editor that is an AppImage.
			assert_eq!(own(key, "/usr/bin/godspeed", &vars), None, "{key} of another AppImage");
			assert_eq!(own(key, "/tmp/.mount_godspeed/usr/bin/godspeed", &vars), None, "{key} of a folder whose name only starts the same");
		}
		assert_eq!(own("APPIMAGE", "/usr/bin/godspeed", &vars[1..]), None, "no folder says whose it is");
		assert_eq!(own("APPIMAGE", "/usr/bin/godspeed", &[("APPDIR", "/"), ("APPIMAGE", "/home/me/editor.AppImage")]), None);
	}

	#[cfg(unix)]
	#[test]
	fn a_program_inside_a_linked_appimage_folder_is_its_own() {
		let scratch = std::env::temp_dir().join(format!("gs-base-child-env-own-{}", crate::ids::uuid()));
		std::fs::create_dir_all(scratch.join("mount")).unwrap();
		std::os::unix::fs::symlink(scratch.join("mount"), scratch.join("link")).unwrap();
		let (link, real) = (scratch.join("link"), crate::fsx::real_path(&scratch.join("mount")).unwrap());
		let vars = [("APPDIR", link.to_str().unwrap()), ("APPIMAGE", "/home/me/godspeed.AppImage")];
		let found = [&link, &real].map(|folder| own("APPIMAGE", folder.join("usr/bin/godspeed").to_str().unwrap(), &vars));
		let _ = std::fs::remove_dir_all(&scratch);
		assert_eq!(found, [Some(PathBuf::from("/home/me/godspeed.AppImage")), Some(PathBuf::from("/home/me/godspeed.AppImage"))]);
	}

	#[test]
	fn an_unknown_login_shell_falls_back_to_the_systems() {
		assert_eq!(login_shell("/opt/homebrew/bin/bash", "macos"), "/opt/homebrew/bin/bash");
		assert_eq!(login_shell("/usr/local/bin/fish", "macos"), "/bin/zsh", "fish ends in sh but is not one");
		assert_eq!(login_shell("/usr/bin/nu", "linux"), "/bin/bash");
		assert_eq!(login_shell("", "linux"), "/bin/bash");
	}

	#[cfg(unix)]
	mod find_tests {
		use std::os::unix::fs::PermissionsExt;

		use super::*;

		struct Scratch(PathBuf);

		impl Scratch {
			fn new(tag: &str) -> Scratch {
				let dir = std::env::temp_dir().join(format!("gs-base-child-env-{tag}-{}", crate::ids::uuid()));
				std::fs::create_dir_all(&dir).unwrap();
				Scratch(dir)
			}

			fn subdir(&self, tag: &str) -> PathBuf {
				let dir = self.0.join(tag);
				std::fs::create_dir_all(&dir).unwrap();
				dir
			}
		}

		impl Drop for Scratch {
			fn drop(&mut self) {
				let _ = std::fs::remove_dir_all(&self.0);
			}
		}

		fn script(dir: &Path, name: &str, mode: u32) -> PathBuf {
			let file = dir.join(name);
			crate::fsx::write_text_atomic(&file, "#!/bin/sh\n").unwrap();
			std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
			file
		}

		fn as_path(dir: &Path) -> String {
			dir.to_str().unwrap().to_owned()
		}

		#[test]
		fn an_executable_file_on_path_is_found_and_the_first_dir_wins() {
			let scratch = Scratch::new("order");
			let (first, second) = (scratch.subdir("first"), scratch.subdir("second"));
			let exe = script(&first, "whisper-cli", 0o755);
			script(&second, "whisper-cli", 0o755);
			let path = format!("{}::{}", first.display(), second.display());
			assert_eq!(find_in("whisper-cli", Some(&path), &[], &|_| true), Some(exe));
			assert_eq!(find_in("definitely-not-a-program-xyz", Some(&path), &[], &|_| true), None);
		}

		#[test]
		fn a_program_accept_turns_down_is_passed_over() {
			let scratch = Scratch::new("accept");
			let (first, second) = (scratch.subdir("first"), scratch.subdir("second"));
			let stand_in = script(&first, "python3", 0o755);
			let real = script(&second, "python3", 0o755);
			let path = format!("{}:{}", first.display(), second.display());
			assert_eq!(find_in("python3", Some(&path), &[], &|file| file != stand_in), Some(real));
			assert_eq!(find_in("python3", Some(&path), &[], &|_| false), None);
		}

		#[test]
		fn files_that_cannot_run_are_skipped() {
			let scratch = Scratch::new("mode");
			let (plain, folder, good) = (scratch.subdir("plain"), scratch.subdir("folder"), scratch.subdir("good"));
			script(&plain, "ffmpeg", 0o644);
			std::fs::create_dir(folder.join("ffmpeg")).unwrap();
			let exe = script(&good, "ffmpeg", 0o700);
			let path = format!("{}:{}:{}", plain.display(), folder.display(), good.display());
			assert_eq!(find_in("ffmpeg", Some(&path), &[], &|_| true), Some(exe));
			assert_eq!(find_in("ffmpeg", Some(&format!("{}:{}", plain.display(), folder.display())), &[], &|_| true), None);
		}

		#[test]
		fn a_symlink_to_an_executable_counts_and_the_extra_dirs_come_after_path() {
			let scratch = Scratch::new("link");
			let (target, links, extra) = (scratch.subdir("target"), scratch.subdir("links"), scratch.subdir("extra"));
			let exe = script(&target, "real", 0o755);
			std::os::unix::fs::symlink(&exe, links.join("ffmpeg")).unwrap();
			script(&extra, "ffmpeg", 0o755);
			let extra_dir = as_path(&extra);
			assert_eq!(find_in("ffmpeg", Some(&as_path(&links)), &[&extra_dir], &|_| true), Some(links.join("ffmpeg")));
			assert_eq!(find_in("ffmpeg", None, &[&extra_dir], &|_| true), Some(extra.join("ffmpeg")));
			assert_eq!(find_in("ffmpeg", Some(""), &[], &|_| true), None);
		}
	}
}
