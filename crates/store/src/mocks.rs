//! `data/spaces/<id>/mocks/<mock id>.json` is one mock of a deadline (core `mocks::mock`), stamped
//! with its format. Written only by the mocks service; a space's delete takes the folder with it.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::fsx;
use gs_base::locks::{LockKey, Locks};
use gs_core::contracts::space::is_space_id;
use gs_core::mocks::mock::{MOCK_FORMAT_VERSION, ParsedMock, is_mock_id, parse_mock};
use gs_json::{Json, Obj};

use crate::file_cache::FileCache;

/// Built once by `Stores::new`.
pub struct MockStore {
	spaces: PathBuf,
	locks: Locks,
	/// Valid parsed mocks keyed by file path while mtime+size are unchanged. Corrupt or newer-build
	/// files are never cached so a later locked read still sets them aside.
	cache: FileCache<PathBuf, Arc<Json>>,
}

impl MockStore {
	pub fn new(paths: &Paths, locks: &Locks) -> MockStore {
		MockStore { spaces: paths.spaces.clone(), locks: locks.clone(), cache: FileCache::new() }
	}

	fn mocks_dir(&self, space_id: &str) -> Result<PathBuf, String> {
		if !is_space_id(space_id) {
			return Err(format!("Invalid space id: {space_id}"));
		}
		Ok(self.spaces.join(space_id).join("mocks"))
	}

	fn mock_file(&self, space_id: &str, mock_id: &str) -> Result<PathBuf, String> {
		if !is_mock_id(mock_id) {
			return Err(format!("Invalid mock id: {mock_id}"));
		}
		Ok(self.mocks_dir(space_id)?.join(format!("{mock_id}.json")))
	}

	/// The saved mock; None when there is none or a newer build saved it. A file that is not
	/// valid JSON is set aside. One that is there but cannot be read is an error, never no mock:
	/// the learner may still be answering it.
	pub fn read_mock(&self, space_id: &str, mock_id: &str) -> Result<Option<Json>, String> {
		let file = self.mock_file(space_id, mock_id)?;
		let _guard = self.locks.lock(LockKey::Space(space_id));
		let read = || fsx::load_json(&file).map(|raw| mock_of(raw).map(Arc::new)).map_err(|err| fsx::node_error_message(&err, "open", &file));
		Ok(self.cache.try_load(&file, &file, read)?.map(|m| (*m).clone()))
	}

	fn load_mock(&self, file: &Path, read: impl Fn(&Path) -> Option<Json>) -> Option<Json> {
		self.cache.load(file, file, || mock_of(read(file)).map(Arc::new)).map(|m| (*m).clone())
	}

	/// Every mock of a space, by number.
	pub fn list_mocks(&self, space_id: &str) -> Result<Vec<Json>, String> {
		let _guard = self.locks.lock(LockKey::Space(space_id));
		self.mocks_in(space_id, fsx::read_json_or_set_aside)
	}

	/// `list_mocks` without the space's lock, for a caller that may hold a lesson's, which comes
	/// after it. Every write is a temp file and a rename, so no half-written mock is read; a broken
	/// file is left for a locked read to set aside.
	pub fn list_mocks_unlocked(&self, space_id: &str) -> Result<Vec<Json>, String> {
		self.mocks_in(space_id, fsx::read_json)
	}

	/// A mocks folder that cannot be listed is an error, never no mocks: a new mock must not be
	/// made over one that may wait.
	fn mocks_in(&self, space_id: &str, read: impl Fn(&Path) -> Option<Json>) -> Result<Vec<Json>, String> {
		let dir = self.mocks_dir(space_id)?;
		let mut names = match names_in(&dir) {
			Ok(names) => names,
			Err(err) if err.kind() == io::ErrorKind::NotFound => {
				self.cache.retain_keys(|path| !path.starts_with(&dir));
				return Ok(Vec::new());
			}
			Err(err) => return Err(fsx::node_error_message(&err, "scandir", &dir)),
		};
		names.sort();
		let mut present = HashSet::new();
		let mut mocks = Vec::new();
		for name in names {
			if name.strip_suffix(".json").is_some_and(is_mock_id) {
				let path = dir.join(&name);
				present.insert(path.clone());
				match self.load_mock(&path, &read) {
					Some(mock) => mocks.push(mock),
					None => log_if_unreadable(&path),
				}
			}
		}
		self.cache.retain_keys(|path| !path.starts_with(&dir) || present.contains(path));
		let n = |m: &Json| m["n"].as_f64().unwrap_or(f64::NAN);
		mocks.sort_by(|a, b| n(a).partial_cmp(&n(b)).unwrap_or(std::cmp::Ordering::Equal));
		Ok(mocks)
	}

	/// Whether the space's mocks folder holds anything: a mock, one set aside as damaged, or one a
	/// newer build saved. A space is removed by this answer, so a folder that cannot be listed
	/// counts as holding some. Takes no lock.
	pub fn holds_any(&self, space_id: &str) -> bool {
		match self.mocks_dir(space_id).map(|dir| names_in(&dir)) {
			Ok(Ok(names)) => !names.is_empty(),
			Ok(Err(err)) => err.kind() != io::ErrorKind::NotFound,
			Err(_) => true,
		}
	}

	pub fn write_mock(&self, space_id: &str, mock: &Json) -> Result<(), String> {
		let file = self.mock_file(space_id, mock["id"].str_or_empty())?;
		let mut record = Obj::new();
		record.insert("version", MOCK_FORMAT_VERSION);
		for (key, value) in mock.as_obj().into_iter().flatten() {
			record.insert(key.as_str(), value.clone());
		}
		let _guard = self.locks.lock(LockKey::Space(space_id));
		self.cache.invalidate_after(&file, || fsx::write_json_atomic(&file, &Json::Obj(record)))
	}

	pub fn remove_mock(&self, space_id: &str, mock_id: &str) -> Result<(), String> {
		let file = self.mock_file(space_id, mock_id)?;
		let _guard = self.locks.lock(LockKey::Space(space_id));
		self.cache.invalidate_after(&file, || {
			fsx::remove_if_present(&file, "rm")?;
			fsx::remove_leftover_temps(&file);
			Ok(())
		})
	}
}

fn names_in(dir: &Path) -> io::Result<Vec<String>> {
	std::fs::read_dir(dir)?.map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned())).collect()
}

/// In a list, a mock file that is there but cannot be read is skipped, as
/// `fsx::read_json_or_set_aside` reads it as none, and the log names it.
fn log_if_unreadable(file: &Path) {
	if let Err(err) = std::fs::File::open(file)
		&& err.kind() != io::ErrorKind::NotFound
	{
		eprintln!("[mocks] skipping a mock that cannot be read: {}", fsx::node_error_message(&err, "open", file));
	}
}

/// None for no file or one a newer build saved.
fn mock_of(raw: Option<Json>) -> Option<Json> {
	match raw.and_then(|raw| parse_mock(&raw)) {
		Some(ParsedMock::Mock(mock)) => Some(mock),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use gs_core::mocks::mock::new_mock;
	use gs_json::json;

	use super::*;

	const SPACE: &str = "cls_test_0a1b2c3d";

	fn store(tag: &str) -> (MockStore, PathBuf) {
		let root = std::env::temp_dir().join(format!("gs-mocks-{tag}-{}", gs_base::ids::uuid()));
		let paths = Paths::new(root.clone(), root.clone(), root.clone(), root);
		(MockStore::new(&paths, &Locks::new()), paths.spaces.clone())
	}

	#[test]
	fn saves_reads_lists_oldest_first_and_removes() {
		let (store, spaces) = store("list");
		let format = json!({ "questions": 4 });
		assert_eq!(store.list_mocks(SPACE).unwrap(), Vec::<Json>::new());
		assert!(!store.holds_any(SPACE), "a space with no mocks folder holds none");
		let second = new_mock("mock_00000002", Some("ddl_a"), 2.0, &format, "2026-11-12T09:00:00.000Z");
		let first = new_mock("mock_00000001", Some("ddl_a"), 1.0, &format, "2026-11-11T09:00:00.000Z");
		store.write_mock(SPACE, &second).unwrap();
		store.write_mock(SPACE, &first).unwrap();
		let text = std::fs::read_to_string(spaces.join(SPACE).join("mocks/mock_00000001.json")).unwrap();
		assert_eq!(text, "{\n\t\"version\": 2,\n\t\"id\": \"mock_00000001\",\n\t\"deadlineId\": \"ddl_a\",\n\t\"n\": 1,\n\t\"format\": {\n\t\t\"questions\": 4\n\t},\n\t\"createdAt\": \"2026-11-11T09:00:00.000Z\",\n\t\"questions\": [],\n\t\"answers\": {},\n\t\"pauses\": []\n}");
		assert_eq!(store.read_mock(SPACE, "mock_00000001").unwrap(), Some(first));
		let ns = |s: &MockStore| s.list_mocks(SPACE).unwrap().iter().map(|m| m["n"].clone()).collect::<Vec<_>>();
		assert_eq!(ns(&store), [json!(1), json!(2)]);
		store.remove_mock(SPACE, "mock_00000001").unwrap();
		store.remove_mock(SPACE, "mock_00000001").unwrap();
		assert_eq!(store.read_mock(SPACE, "mock_00000001").unwrap(), None);
		assert_eq!(ns(&store), [json!(2)]);
		let newer = json!({ "version": 3, "id": "mock_00000003" });
		fsx::write_text_atomic(&spaces.join(SPACE).join("mocks/mock_00000003.json"), &gs_json::stringify(&newer)).unwrap();
		assert_eq!(store.read_mock(SPACE, "mock_00000003").unwrap(), None, "a newer build's mock");
		store.remove_mock(SPACE, "mock_00000002").unwrap();
		assert!(ns(&store).is_empty() && store.holds_any(SPACE), "a newer build's mock is not counted");
		store.remove_mock(SPACE, "mock_00000003").unwrap();
		assert!(!store.holds_any(SPACE), "the empty folder its last mock left counts as holding one");
		std::fs::remove_dir_all(spaces.parent().unwrap()).unwrap();
	}

	#[test]
	fn sets_a_broken_file_aside_and_refuses_bad_ids() {
		let (store, spaces) = store("broken");
		let file = spaces.join(SPACE).join("mocks/mock_0000000a.json");
		fsx::write_text_atomic(&file, "{ not json").unwrap();
		assert_eq!(store.read_mock(SPACE, "mock_0000000a").unwrap(), None);
		assert!(!file.exists(), "kept aside under another name");
		assert!(store.list_mocks(SPACE).unwrap().is_empty() && store.holds_any(SPACE), "a mock kept aside is not counted");
		assert_eq!(store.read_mock(SPACE, "../space").unwrap_err(), "Invalid mock id: ../space");
		assert_eq!(store.list_mocks("../..").unwrap_err(), "Invalid space id: ../..");
		std::fs::remove_dir_all(spaces.parent().unwrap()).unwrap();
	}

	/// Its read permission taken away, the folder cannot be listed: both reads say so.
	#[cfg(unix)]
	#[test]
	fn a_mocks_folder_that_cannot_be_listed_is_an_error_not_no_mocks() {
		use std::os::unix::fs::PermissionsExt;
		let (store, spaces) = store("unlisted");
		store.write_mock(SPACE, &new_mock("mock_00000001", Some("ddl_a"), 1.0, &json!({ "questions": 2 }), "2026-11-11T09:00:00.000Z")).unwrap();
		let dir = spaces.join(SPACE).join("mocks");
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
		let (locked, unlocked, held) = (store.list_mocks(SPACE), store.list_mocks_unlocked(SPACE), store.holds_any(SPACE));
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert!(locked.as_ref().is_err_and(|why| why.starts_with("EACCES") && why.contains("scandir")), "locked read: {locked:?}");
		assert!(unlocked.is_err(), "unlocked read: {unlocked:?}");
		assert!(held, "a folder that cannot be listed counts as holding no mock");
		std::fs::remove_dir_all(spaces.parent().unwrap()).unwrap();
	}

	/// Its read permission taken away, the mock is an error, and the list leaves it out.
	#[cfg(unix)]
	#[test]
	fn a_mock_that_cannot_be_read_is_an_error_not_no_mock() {
		use std::os::unix::fs::PermissionsExt;
		let (store, spaces) = store("unreadable");
		store.write_mock(SPACE, &new_mock("mock_00000001", Some("ddl_a"), 1.0, &json!({ "questions": 2 }), "2026-11-11T09:00:00.000Z")).unwrap();
		let file = spaces.join(SPACE).join("mocks/mock_00000001.json");
		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
		let (read, listed) = (store.read_mock(SPACE, "mock_00000001"), store.list_mocks(SPACE));
		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
		assert!(read.as_ref().is_err_and(|why| why.starts_with("EACCES") && why.contains("mock_00000001.json")), "the read: {read:?}");
		assert_eq!(listed.unwrap(), Vec::<Json>::new());
		assert!(store.read_mock(SPACE, "mock_00000001").unwrap().is_some(), "the failed read was kept");
		std::fs::remove_dir_all(spaces.parent().unwrap()).unwrap();
	}

	#[test]
	fn unlocked_reads_leave_corrupt_files_for_locked_reads_and_cache_valid_ones() {
		let (store, spaces) = store("cache-unlocked");
		let mock = new_mock("mock_00000001", Some("ddl_a"), 1.0, &json!({ "questions": 2 }), "2026-11-11T09:00:00.000Z");
		store.write_mock(SPACE, &mock).unwrap();
		let broken = spaces.join(SPACE).join("mocks/mock_0000000b.json");
		fsx::write_text_atomic(&broken, "{ broken").unwrap();
		assert_eq!(store.list_mocks_unlocked(SPACE).unwrap().len(), 1);
		assert!(broken.exists(), "unlocked read must not rename corrupt mock");
		// Same-size write updates cache immediately.
		let updated = new_mock("mock_00000001", Some("ddl_b"), 1.0, &json!({ "questions": 2 }), "2026-11-11T09:00:00.000Z");
		store.write_mock(SPACE, &updated).unwrap();
		assert_eq!(store.list_mocks_unlocked(SPACE).unwrap()[0]["deadlineId"], json!("ddl_b"));
		// Locked read now sets the corrupt file aside.
		assert_eq!(store.list_mocks(SPACE).unwrap().len(), 1);
		assert!(!broken.exists());
		std::fs::remove_dir_all(spaces.parent().unwrap()).unwrap();
	}
}
