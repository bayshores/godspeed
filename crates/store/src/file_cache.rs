//! Parsed file contents kept while the file's modified time and size are unchanged, so a read
//! does not parse a whole file again.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::convert::Infallible;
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
	/// which is then kept. None when `parse` gives none, as for a missing file (not kept).
	pub(crate) fn load<Q>(&self, key: &Q, file: &Path, parse: impl FnOnce() -> Option<T>) -> Option<T>
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ToOwned<Owned = K> + ?Sized,
	{
		self.try_load(key, file, || Ok::<_, Infallible>(parse())).unwrap_or_default()
	}

	/// `load` for a `parse` that can fail. A failure is not kept, so the next load reads again.
	pub(crate) fn try_load<Q, E>(&self, key: &Q, file: &Path, parse: impl FnOnce() -> Result<Option<T>, E>) -> Result<Option<T>, E>
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ToOwned<Owned = K> + ?Sized,
	{
		let stamp = match self.lookup(key, file) {
			CacheLookup::Hit(value) => return Ok(Some(value)),
			CacheLookup::Miss(stamp) => Some(stamp),
			CacheLookup::Missing => None,
		};
		let value = parse()?;
		if let (Some(stamp), Some(value)) = (stamp, &value) {
			self.put_stamp(key.to_owned(), stamp, value.clone());
		}
		Ok(value)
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

	/// Runs a disk write or delete and invalidates `key` afterward so no concurrent reader can
	/// stamp old bytes with the post-invalidation epoch.
	pub(crate) fn invalidate_after<Q, R>(&self, key: &Q, write: impl FnOnce() -> R) -> R
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ?Sized,
	{
		let result = write();
		self.remove(key);
		result
	}

	/// Runs a multi-file disk write and invalidates every touched key afterward in one lock turn.
	pub(crate) fn invalidate_many_after<'a, Q, R>(&self, keys: impl IntoIterator<Item = &'a Q>, write: impl FnOnce() -> R) -> R
	where
		K: Borrow<Q>,
		Q: Hash + Eq + ?Sized + 'a,
	{
		let result = write();
		let mut state = self.state.lock();
		let mut any = false;
		for key in keys {
			state.entries.remove(key);
			any = true;
		}
		if any {
			state.epoch = state.epoch.wrapping_add(1);
		}
		result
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

	#[test]
	fn invalidate_after_and_many_evict_after_disk_write_and_bump_epoch() {
		let dir = std::env::temp_dir().join(format!("gs-file-cache-after-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let (a, b) = (dir.join("a.json"), dir.join("b.json"));
		gs_base::fsx::write_text_atomic(&a, "v1").unwrap();
		gs_base::fsx::write_text_atomic(&b, "b1").unwrap();
		let cache: FileCache<String, String> = FileCache::new();
		assert_eq!(cache.load("a", &a, || Some("v1".to_owned())).as_deref(), Some("v1"));
		assert_eq!(cache.load("b", &b, || Some("b1".to_owned())).as_deref(), Some("b1"));

		// A reader racing mid-write sees the pre-invalidation epoch and cannot pin stale bytes.
		let mut mid_stamp = None;
		cache.invalidate_after("a", || {
			if let CacheLookup::Miss(s) = cache.lookup("a", &a) {
				mid_stamp = Some(s);
			}
			// Even if the entry was still cached during the write, a concurrent miss sees the old epoch.
			cache.state.lock().entries.remove("a");
			if let CacheLookup::Miss(s) = cache.lookup("a", &a) {
				mid_stamp = Some(s);
			}
			gs_base::fsx::write_text_atomic(&a, "v2").unwrap();
		});
		cache.put_stamp("a".to_owned(), mid_stamp.unwrap(), "v1".to_owned());
		assert_eq!(cache.load("a", &a, || Some("v2".to_owned())).as_deref(), Some("v2"));

		// invalidate_many_after evicts all listed keys after the write closure returns.
		cache.invalidate_many_after(["a", "b"], || {
			assert!(matches!(cache.lookup("a", &a), CacheLookup::Hit(_)), "cache stays untouched until write completes");
			gs_base::fsx::write_text_atomic(&a, "a3").unwrap();
			gs_base::fsx::write_text_atomic(&b, "b3").unwrap();
		});
		assert!(matches!(cache.lookup("a", &a), CacheLookup::Miss(_)));
		assert!(matches!(cache.lookup("b", &b), CacheLookup::Miss(_)));
		let _ = std::fs::remove_dir_all(&dir);
	}
}
