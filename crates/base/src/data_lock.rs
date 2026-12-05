//! One godspeed per data folder:
//! - Unix: an advisory lock on the folder itself, so no lock file is made.
//! - Windows: an exclusive OS file lock (`File::try_lock`) on `<data>/.lock`.
//!
//! On every OS, the kernel drops the lock when its holder exits or crashes, so only a running or
//! still-stopping process can hold it.

use std::fs::{File, TryLockError};

use crate::clock;
use crate::config::Paths;

/// Lock file created inside `<data>` on Windows (listed in `older_apps::NOT_DATA`).
pub const LOCK_FILE: &str = ".lock";

/// Another process still holds the folder's lock.
#[derive(Debug)]
pub struct HeldElsewhere;

/// Opens the OS handle that carries the lock: the directory itself on Unix, or `<data>/.lock` on
/// Windows (since Windows cannot lock a directory handle).
fn open_lock_target(paths: &Paths) -> Option<File> {
	let _ = std::fs::create_dir_all(&paths.data);
	#[cfg(unix)]
	{
		File::open(&paths.data).ok()
	}
	#[cfg(windows)]
	{
		std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(paths.data.join(LOCK_FILE)).ok()
	}
}

/// The held lock, made on a data folder that does not exist yet so it is held from the start, or
/// None when the folder cannot be made or opened. Err when another process still holds it after
/// WAIT_MS.
pub async fn lock(paths: &Paths) -> Result<Option<File>, HeldElsewhere> {
	// A process told to stop keeps the lock until it exits, at most 2 s later, so a quick
	// relaunch waits that out instead of failing.
	const WAIT_MS: i64 = 3000;
	const RETRY_MS: i64 = 100;

	let Some(target) = open_lock_target(paths) else { return Ok(None) };
	let give_up = clock::now_ms() + WAIT_MS;
	loop {
		match target.try_lock() {
			Ok(()) => return Ok(Some(target)),
			Err(TryLockError::WouldBlock) if clock::now_ms() < give_up => clock::sleep(RETRY_MS).await,
			Err(_) => return Err(HeldElsewhere),
		}
	}
}
