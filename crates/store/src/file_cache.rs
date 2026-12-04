//! Parsed file contents kept while the file's modified time and size are unchanged, so a read
//! does not parse a whole file again.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::path::Path;
use std::time::SystemTime;

use parking_lot::Mutex;

struct Entry<T> {
	version: (Option<SystemTime>, u64),
	value: T,
}

/// File metadata and cache epoch captured before reading a file, so a concurrent write +
/// invalidation can never be overwritten by a stale read.
#[derive(Clone, Copy)]
pub(crate) struct FileStamp {
	version: (Option<SystemTime>, u64),
	epoch: u64,
}

pub(crate) enum CacheLookup<T> {
	Hit(T),
	Miss(FileStamp),
	Missing,
}

struct CacheState<K, T> {
	epoch: u64,
	entries: HashMap<K, Entry<T>>,
}

pub(crate) struct FileCache<K, T> {
	state: Mutex<CacheState<K, T>>,
}

impl<K: Hash + Eq, T: Clone> FileCache<K, T> {
	pub(crate) fn new() -> FileCache<K, T> {
		FileCache { state: Mutex::new(CacheState { epoch: 0, entries: HashMap::new() }) }
	}

	/// `file`'s parsed value for `key`: the kept one while the file is unchanged, else `parse`'s,
	/// which is then kept. None when the file is missing, or when `parse` gives none (not kept).
	pub(crate) fn load<Q>(&self, key: &Q, file: &Path, parse: impl FnOnce() -> Option<T>) -> Option<T>
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ToOwned<Owned = K> + ?Sized,
	{
		let stamp = match self.lookup(key, file) {
			CacheLookup::Hit(value) => return Some(value),
			CacheLookup::Missing => return None,
			CacheLookup::Miss(stamp) => stamp,
		};
		let value = parse()?;
		self.put_stamp(key.to_owned(), stamp, value.clone());
		Some(value)
	}

	/// Checks `file`'s modified time and size before reading: returns a cached value on hit, a
	/// `FileStamp` to pass to `put_stamp` on miss, or `Missing` (dropping any stale entry).
	pub(crate) fn lookup<Q>(&self, key: &Q, file: &Path) -> CacheLookup<T>
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ?Sized,
	{
		let Ok(meta) = std::fs::metadata(file) else {
			self.remove(key);
			return CacheLookup::Missing;
		};
		let version = (meta.modified().ok(), meta.len());
		let state = self.state.lock();
		if let Some(hit) = state.entries.get(key).filter(|hit| hit.version == version) {
			return CacheLookup::Hit(hit.value.clone());
		}
		CacheLookup::Miss(FileStamp { version, epoch: state.epoch })
	}

	/// Stores `value` under `key` with the `stamp` captured before reading, skipped if a write
	/// invalidated the cache in between.
	pub(crate) fn put_stamp(&self, key: K, stamp: FileStamp, value: T) {
		let mut state = self.state.lock();
		if state.epoch == stamp.epoch {
			state.entries.insert(key, Entry { version: stamp.version, value });
		}
	}

	pub(crate) fn remove<Q: Hash + Eq + ?Sized>(&self, key: &Q)
	where
		K: Borrow<Q>,
	{
		let mut state = self.state.lock();
		state.epoch = state.epoch.wrapping_add(1);
		state.entries.remove(key);
	}

	/// Keeps only the entries whose key `keep` says yes to.
	pub(crate) fn retain_keys(&self, mut keep: impl FnMut(&K) -> bool) {
		self.state.lock().entries.retain(|key, _| keep(key));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn put_stamp_skips_stale_insert_after_invalidation() {
		let dir = std::env::temp_dir().join(format!("gs-file-cache-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let file = dir.join("space.json");
		gs_base::fsx::write_text_atomic(&file, "v1").unwrap();
		let cache: FileCache<String, String> = FileCache::new();
		let CacheLookup::Miss(stamp) = cache.lookup("k", &file) else {
			panic!("expected miss");
		};
		// A concurrent write + invalidation arrives while the reader is parsing v1.
		gs_base::fsx::write_text_atomic(&file, "v2").unwrap();
		cache.remove("k");
		cache.put_stamp("k".to_owned(), stamp, "v1".to_owned());
		assert!(matches!(cache.lookup("k", &file), CacheLookup::Miss(_)), "stale v1 must not be cached");
		let _ = std::fs::remove_dir_all(&dir);
	}
}
