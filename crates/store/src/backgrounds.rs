//! data/backgrounds/: the learner's own background picture, as the softened copy the services
//! made. Each file is named by its content (`bg-<8 hex>.jpg`), so a new picture never takes a name
//! the window may still hold.

use std::path::PathBuf;

use gs_base::config::Paths;
use gs_base::{fsx, hash};
use gs_core::records::settings_look::is_background_picture_name;

pub struct BackgroundStore {
	dir: PathBuf,
}

impl BackgroundStore {
	pub fn new(paths: &Paths) -> BackgroundStore {
		BackgroundStore { dir: paths.data.join("backgrounds") }
	}

	/// Saves a softened copy and returns its name.
	pub fn save(&self, jpeg: &[u8]) -> Result<String, String> {
		let name = format!("bg-{}.jpg", &hash::sha256_hex(jpeg)[..8]);
		let file = self.dir.join(&name);
		std::fs::create_dir_all(&self.dir).map_err(|err| fsx::node_error_message(&err, "mkdir", &self.dir))?;
		fsx::write_atomic(&file, jpeg, None).map_err(|err| fsx::node_error_message(&err, "open", &file))?;
		Ok(name)
	}

	/// Where the picture `name` is kept, whether or not it is there. None for a name that is not a
	/// picture's.
	pub fn path_of(&self, name: &str) -> Option<PathBuf> {
		is_background_picture_name(name).then(|| self.dir.join(name))
	}

	/// The picture's bytes; None when it is not there.
	pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
		let Some(file) = self.path_of(name) else { return Ok(None) };
		match std::fs::read(&file) {
			Ok(bytes) => Ok(Some(bytes)),
			Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
			Err(err) => Err(fsx::node_error_message(&err, "open", &file)),
		}
	}

	/// Keeps a picture that does not decode aside as `<name>.corrupt-<ms>`, so no save replaces it.
	pub fn set_aside(&self, name: &str) {
		if let Some(file) = self.path_of(name) {
			fsx::set_aside_corrupt(&file);
		}
	}

	/// Removes a picture nothing names any more.
	pub fn remove(&self, name: &str) {
		if let Some(file) = self.path_of(name) {
			fsx::remove_leftover(&file);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn store() -> (BackgroundStore, PathBuf) {
		let dir = std::env::temp_dir().join(format!("gs-store-backgrounds-{}", gs_base::ids::uuid()));
		(BackgroundStore::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone())), dir.join("backgrounds"))
	}

	fn names(dir: &PathBuf) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
		names.sort();
		names
	}

	#[test]
	fn a_picture_is_saved_by_its_content_read_and_removed() {
		let (store, dir) = store();
		let name = store.save(b"one picture").unwrap();
		assert!(is_background_picture_name(&name), "{name}");
		assert_eq!(store.save(b"one picture").unwrap(), name, "the same picture keeps its name");
		assert_ne!(store.save(b"another").unwrap(), name);
		assert_eq!(store.read(&name).unwrap().as_deref(), Some(&b"one picture"[..]));
		assert_eq!(store.path_of(&name), Some(dir.join(&name)));
		store.remove(&name);
		assert_eq!(store.read(&name).unwrap(), None);
		assert_eq!(names(&dir).len(), 1);
		let _ = std::fs::remove_dir_all(dir.parent().unwrap());
	}

	#[test]
	fn a_missing_or_foreign_name_reads_as_nothing_and_a_damaged_one_is_kept_aside() {
		let (store, dir) = store();
		assert_eq!(store.read("bg-00000000.jpg").unwrap(), None);
		assert_eq!(store.read("../settings.json").unwrap(), None);
		assert_eq!(store.path_of("../settings.json"), None);
		let name = store.save(b"not a picture").unwrap();
		store.set_aside(&name);
		assert_eq!(store.read(&name).unwrap(), None);
		let kept = names(&dir);
		assert!(kept.len() == 1 && kept[0].starts_with(&format!("{name}.corrupt-")), "{kept:?}");
		assert_eq!(std::fs::read(dir.join(&kept[0])).unwrap(), b"not a picture");
		let _ = std::fs::remove_dir_all(dir.parent().unwrap());
	}
}
