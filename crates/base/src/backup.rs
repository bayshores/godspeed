//! One-time backups of the learner's data, made before a step that changes it. Each is built in
//! `<name>.partial` and renamed whole, so a stop never leaves half a backup under its real name.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsx;

/// Whether `dir` holds a whole backup whose name starts with `prefix`, from any version.
pub fn has_backup(dir: &Path, prefix: &str) -> io::Result<bool> {
	for entry in std::fs::read_dir(dir)? {
		let name = entry?.file_name().to_string_lossy().into_owned();
		if name.starts_with(prefix) && !name.ends_with(".partial") {
			return Ok(true);
		}
	}
	Ok(false)
}

/// Makes the backup folder `target`: `fill` copies into the new, empty folder `<target>.partial`,
/// which becomes `target` only once whole. A `.partial` left by a stopped run is removed first,
/// and one whose fill failed is removed at once.
pub fn write_backup(target: &Path, fill: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
	let mut name = OsString::from(target.as_os_str());
	name.push(".partial");
	let partial = PathBuf::from(name);
	fsx::remove_leftover(&partial);
	std::fs::create_dir(&partial)?;
	let written = fill(&partial).and_then(|()| fsx::rename_over(&partial, target));
	if written.is_err() {
		fsx::remove_leftover(&partial);
	}
	written
}

#[cfg(test)]
mod tests {
	use super::*;

	struct Scratch(PathBuf);

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	fn scratch() -> Scratch {
		let dir = std::env::temp_dir().join(format!("gs-backup-{}", crate::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		Scratch(dir)
	}

	#[test]
	fn a_backup_is_renamed_whole_and_a_stopped_one_is_made_again() {
		let dir = scratch();
		let target = dir.0.join("x-backup-1.0.0");
		fsx::write_text_atomic(&dir.0.join("x-backup-1.0.0.partial/cut.txt"), "cut off").unwrap();
		assert!(!has_backup(&dir.0, "x-backup-").unwrap(), "a partial one does not count");
		write_backup(&target, |partial| fsx::write_text_atomic(&partial.join("a.txt"), "a")).unwrap();
		assert_eq!(std::fs::read_to_string(target.join("a.txt")).unwrap(), "a");
		assert!(!target.join("cut.txt").exists() && !dir.0.join("x-backup-1.0.0.partial").exists());
		assert!(has_backup(&dir.0, "x-backup-").unwrap());
		assert!(!has_backup(&dir.0, "y-backup-").unwrap());
	}

	#[test]
	fn a_failed_fill_leaves_no_folder_behind() {
		let dir = scratch();
		let target = dir.0.join("x-backup-1.0.0");
		let failed = write_backup(&target, |partial| {
			fsx::write_text_atomic(&partial.join("a.txt"), "a")?;
			Err(io::Error::other("the disk is full"))
		});
		assert_eq!(failed.unwrap_err().to_string(), "the disk is full");
		assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
	}
}
