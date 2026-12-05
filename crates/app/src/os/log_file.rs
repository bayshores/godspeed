//! The installed app's log: `logs/main.log` beside the data folder. An app opened from Finder, the
//! Dock or the Start menu has its stderr thrown away, so its stderr goes to this file instead:
//! every `eprintln`, a panic with its backtrace (`gs_base::crash`), and the C++ runtime's last line
//! before an abort. The redirect is at the file-descriptor level, so code outside Rust writes there
//! too. A start that finds the file over 5 MiB moves it to `main.old.log` first.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use gs_base::config::VERSION;

const CAP_BYTES: u64 = 5 * 1024 * 1024;

/// `logs` beside the data folder: on the Mac `~/Library/Application Support/godspeed/logs`.
fn folder(data: &Path) -> Option<PathBuf> {
	data.parent().map(|parent| parent.join("logs"))
}

/// On Windows release builds (`windows_subsystem = "windows"`), attaches to the parent terminal
/// console when invoked with `--self-test` or `--measure` so stdout/stderr remain visible.
pub(crate) fn attach_parent_console_if_available() {
	#[cfg(windows)]
	{
		use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

		#[expect(unsafe_code, reason = "AttachConsole is a Win32 FFI call with no safe wrapper")]
		unsafe {
			let _ = AttachConsole(ATTACH_PARENT_PROCESS);
		}
	}
}

/// Sends this process's stderr to `main.log` in the log folder beside `data`. When that fails,
/// stderr stays as it was and the reason is written there, where an app opened from Finder or the
/// Start menu has no reader, so it is lost.
pub(crate) fn send_stderr_to_file(data: &Path) {
	let Some(folder) = folder(data) else {
		eprintln!("[log] {} has no parent folder for logs, so stderr stays as it is", data.display());
		return;
	};
	let file = folder.join("main.log");
	let sent = open(&folder).and_then(redirect);
	match sent {
		Ok(()) => gs_base::crash::log_panics(write_line),
		Err(err) => eprintln!("[log] cannot send stderr to {}, so it stays as it is: {err}", file.display()),
	}
}

/// Opens `main.log` for appending, after moving a file over the cap to `main.old.log`, and writes
/// the start line.
fn open(folder: &Path) -> io::Result<File> {
	std::fs::create_dir_all(folder)?;
	let path = folder.join("main.log");
	if std::fs::metadata(&path).is_ok_and(|meta| over_cap(meta.len())) {
		// Replaces an older `main.old.log` on every OS.
		std::fs::rename(&path, folder.join("main.old.log"))?;
	}
	let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
	file.write_all(start_line(&gs_base::time::iso_now(), std::process::id()).as_bytes())?;
	Ok(file)
}

fn over_cap(len: u64) -> bool {
	len > CAP_BYTES
}

fn start_line(now: &str, pid: u32) -> String {
	let build = if cfg!(debug_assertions) { "debug" } else { "release" };
	format!("[{now}] godspeed-app {VERSION} started ({build} build, {}-{}, pid {pid})\n", std::env::consts::OS, std::env::consts::ARCH)
}

/// `[<ISO time>] <text>` on stderr, as the shell's log writes its lines.
fn write_line(text: &str) {
	// A failed write must not panic inside the panic hook.
	let _ = writeln!(io::stderr(), "[{}] {text}", gs_base::time::iso_now());
}

#[cfg(unix)]
fn redirect(file: File) -> io::Result<()> {
	rustix::stdio::dup2_stderr(&file)?;
	Ok(())
}

/// Rust's stderr asks Windows for the standard error handle on every write, and C code writes to
/// the C runtime's descriptor 2, so both are pointed at the file, the C runtime first: a failure
/// there returns before stderr has changed. Both keep the handle for the rest of the run.
#[cfg(windows)]
#[expect(unsafe_code, reason = "setting the standard error handle and the C runtime's descriptor 2 are unsafe calls")]
fn redirect(file: File) -> io::Result<()> {
	use std::os::windows::io::{AsRawHandle as _, IntoRawHandle as _};

	use windows::Win32::Foundation::HANDLE;
	use windows::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};

	unsafe extern "C" {
		fn _open_osfhandle(handle: isize, flags: i32) -> i32;
		fn _dup2(from: i32, to: i32) -> i32;
		fn _close(fd: i32) -> i32;
	}
	const O_WRONLY: i32 = 0x0001;
	const O_APPEND: i32 = 0x0008;
	const O_BINARY: i32 = 0x8000;

	// SAFETY: the handle is open; on success the new descriptor owns it, on failure `file` still does.
	let fd = unsafe { _open_osfhandle(file.as_raw_handle() as isize, O_WRONLY | O_APPEND | O_BINARY) };
	if fd < 0 {
		return Err(io::Error::other("the C runtime cannot open a descriptor for the file"));
	}
	let raw = file.into_raw_handle();
	// SAFETY: `fd` is the descriptor just opened; closing it on failure closes the handle once.
	if unsafe { _dup2(fd, 2) } != 0 {
		unsafe { _close(fd) };
		return Err(io::Error::other("the C runtime's descriptor 2 cannot be pointed at the file"));
	}
	// SAFETY: `raw` stays open for the rest of the run, owned by `fd`, which is never closed. Setting
	// a standard handle of this process does not fail in practice.
	unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(raw)) }.map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
	use std::process::Command;

	use gs_base::ids;

	use super::*;

	const CHILD_FOLDER: &str = "GS_LOG_FILE_TEST_DATA";

	fn scratch() -> PathBuf {
		std::env::temp_dir().join(format!("gs-log-file-{}", ids::uuid()))
	}

	#[test]
	fn the_logs_sit_beside_the_data_folder() {
		let data = Path::new("/Users/ada/Library/Application Support/godspeed/data");
		assert_eq!(folder(data), Some(PathBuf::from("/Users/ada/Library/Application Support/godspeed/logs")));
		assert_eq!(folder(Path::new("/")), None);
	}

	#[test]
	fn only_a_file_over_five_mebibytes_is_moved_aside() {
		assert!(!over_cap(0));
		assert!(!over_cap(5 * 1024 * 1024));
		assert!(over_cap(5 * 1024 * 1024 + 1));
	}

	#[test]
	fn the_start_line_says_when_which_version_and_which_process() {
		let line = start_line("2026-12-02T20:55:12.000Z", 4242);
		assert!(line.starts_with("[2026-12-02T20:55:12.000Z] godspeed-app "), "{line}");
		assert!(line.contains(VERSION) && line.contains("pid 4242") && line.ends_with(")\n"), "{line}");
	}

	#[test]
	fn a_start_appends_and_a_full_file_replaces_the_older_one() {
		let root = scratch();
		let logs = root.join("logs");
		drop(open(&logs).unwrap());
		drop(open(&logs).unwrap());
		let text = std::fs::read_to_string(logs.join("main.log")).unwrap();
		assert_eq!(text.matches(" started (").count(), 2, "{text}");

		gs_base::fsx::write_text_atomic(&logs.join("main.old.log"), "older").unwrap();
		gs_base::fsx::write_atomic(&logs.join("main.log"), &vec![b'x'; 5 * 1024 * 1024 + 1], None).unwrap();
		drop(open(&logs).unwrap());
		assert_eq!(std::fs::metadata(logs.join("main.old.log")).unwrap().len(), 5 * 1024 * 1024 + 1);
		assert!(std::fs::read_to_string(logs.join("main.log")).unwrap().starts_with('['));
		std::fs::remove_dir_all(&root).unwrap();
	}

	/// Runs `stderr_child` in a child process, whose eprintln and panic must land in the file.
	#[test]
	fn stderr_and_a_panic_land_in_the_file() {
		let root = scratch();
		let data = root.join("data");
		let output = Command::new(std::env::current_exe().unwrap())
			.args(["os::log_file::tests::stderr_child", "--exact", "--nocapture", "--test-threads=1"])
			.env(CHILD_FOLDER, &data)
			.output()
			.unwrap();
		assert!(!output.status.success(), "the child panics on purpose");
		let text = std::fs::read_to_string(root.join("logs/main.log")).unwrap();
		assert!(text.contains(" started ("), "{text}");
		assert!(text.contains("eprintln reached the file"), "{text}");
		assert!(text.contains("] uncaught: panicked at") && text.contains("a panic reached the file") && text.contains("log_file.rs"), "{text}");
		assert!(text.contains("\nload address 0x"), "{text}");
		std::fs::remove_dir_all(&root).unwrap();
	}

	/// Does nothing unless `stderr_and_a_panic_land_in_the_file` started it.
	#[test]
	fn stderr_child() {
		let Some(data) = std::env::var_os(CHILD_FOLDER) else {
			return;
		};
		send_stderr_to_file(Path::new(&data));
		eprintln!("eprintln reached the file");
		panic!("a panic reached the file");
	}
}
