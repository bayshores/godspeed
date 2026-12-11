//! What a program godspeed starts runs under: the app's own variables it must not inherit, the
//! login shell that reads the learner's profile, finding programs on PATH, hiding Windows console
//! windows, and the start itself. The agent runtime, mock runner and transcriber use them.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::{Child, Command};

/// Apps opened from the Dock don't inherit the shell's PATH, so the Homebrew prefixes are
/// searched explicitly.
pub const HOMEBREW_BIN_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// What an AppImage sets for itself; a program started from it must not inherit them.
const APPIMAGE_VARIABLES: [&str; 12] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "LD_LIBRARY_PATH", "LD_PRELOAD", "GDK_PIXBUF_MODULE_FILE", "GIO_EXTRA_MODULES", "GSETTINGS_SCHEMA_DIR", "GTK_PATH", "GTK_EXE_PREFIX", "GTK_DATA_PREFIX"];

/// Whether `key` is one of the app's own variables, which no program godspeed starts inherits:
/// the server's (`LH_`), Tauri's, and on Linux what an AppImage sets.
pub fn app_variable(key: &str, os: &str) -> bool {
	let upper = key.to_ascii_uppercase();
	upper.starts_with("LH_") || upper.starts_with("TAURI_") || (os == "linux" && APPIMAGE_VARIABLES.contains(&key))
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

	#[test]
	fn the_apps_own_variables_are_known_and_appimage_ones_only_on_linux() {
		assert!(app_variable("LH_DATA_DIR", "macos"));
		assert!(app_variable("tauri_env_debug", "windows"));
		assert!(app_variable("APPIMAGE", "linux"));
		assert!(!app_variable("APPIMAGE", "macos"));
		assert!(!app_variable("PATH", "linux"));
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
