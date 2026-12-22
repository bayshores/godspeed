//! The stored search index. Each graph scope keeps its tables
//! next to its graph, in `search/`: `passages` (every space file cut into passages) and `facts`
//! (the graph's facts), see table.rs. A row's hash is of its text, so a changed file or fact
//! re-embeds only what changed. Search fuses the embedding ranking with BM25 keyword ranking;
//! brute-force cosine is fine for tens of thousands of rows.
//!
//! Callers pass what the TS read from the stores: a space's files (`[{ id, name, .. }]`) and a
//! graph's merged nodes. A space id must name a space the caller found.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::hash::sha256_text;
use gs_json::Json;
use parking_lot::Mutex;

use crate::embed::{DIMS, Embedder};
use crate::fusion::{KEYWORD_WEIGHT, VECTOR_WEIGHT, fuse_rankings, vector_ranking};
use crate::keyword::{KeywordIndex, keyword_index, keyword_ranking, without_marks};
use crate::table::{self, Table};

/// The model's instruction for queries (documents get none).
const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
/// One text per model run: a run's memory grows with its rows times its longest row squared, so
/// eight passages at a time peaked near 560 MB, and one at a time stays near 150 MB and is faster.
const EMBED_BATCH: usize = 1;
/// How deep each ranking goes before fusion.
pub(crate) const CANDIDATES: usize = 50;

/// Which passage(s) read_passage opens: one by id, or every passage of a file at a place
/// ("p. 12", "12:30", "lines 40"), e.g. a whole page.
pub enum PassageRef {
	Passage(String),
	Place { file_id: String, range: String },
}

impl PassageRef {
	/// What the teacher is told when `of_args` finds no passage named.
	pub const REFUSAL: &str = "Give passage_id, or file_id with range.";

	/// What read_passage's arguments name: `passage_id`, else `file_id` with `range`.
	pub fn of_args(args: &Json) -> Option<PassageRef> {
		let text = |key: &str| args[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
		match (text("passage_id"), text("file_id"), text("range")) {
			(Some(passage_id), ..) => Some(PassageRef::Passage(passage_id)),
			(None, Some(file_id), Some(range)) => Some(PassageRef::Place { file_id, range }),
			_ => None,
		}
	}
}

/// Maximum estimated memory held by cached search tables across all spaces.
const TABLE_CACHE_MAX_BYTES: usize = 96 * 1024 * 1024;

struct CachedTable {
	base: PathBuf,
	bytes: usize,
	table: Arc<Table>,
}

/// Bounded LRU cache of loaded search tables, keeping at least the most recently inserted table.
pub(crate) struct TableCache {
	entries: Vec<CachedTable>,
	bytes: usize,
	max_bytes: usize,
}

impl TableCache {
	fn with_limit(max_bytes: usize) -> TableCache {
		TableCache { entries: Vec::new(), bytes: 0, max_bytes }
	}

	fn peek(&self, base: &Path) -> Option<&Arc<Table>> {
		self.entries.iter().find(|entry| entry.base == base).map(|entry| &entry.table)
	}

	fn get(&mut self, base: &Path) -> Option<Arc<Table>> {
		let pos = self.entries.iter().position(|entry| entry.base == base)?;
		let entry = self.entries.remove(pos);
		let table = entry.table.clone();
		self.entries.push(entry);
		Some(table)
	}

	fn insert(&mut self, base: PathBuf, table: Arc<Table>) {
		self.remove(&base);
		let bytes = table.estimated_bytes();
		self.bytes = self.bytes.saturating_add(bytes);
		self.entries.push(CachedTable { base, bytes, table });
		while self.bytes > self.max_bytes && self.entries.len() > 1 {
			let evicted = self.entries.remove(0);
			self.bytes = self.bytes.saturating_sub(evicted.bytes);
		}
	}

	/// Returns an already-cached table (touching LRU order) without overwriting a newer writer's
	/// entry; otherwise inserts `table`.
	fn get_or_insert(&mut self, base: PathBuf, table: Arc<Table>) -> Arc<Table> {
		if let Some(existing) = self.get(&base) {
			return existing;
		}
		self.insert(base, table.clone());
		table
	}

	fn remove(&mut self, base: &Path) -> Option<Arc<Table>> {
		let pos = self.entries.iter().position(|entry| entry.base == base)?;
		let entry = self.entries.remove(pos);
		self.bytes = self.bytes.saturating_sub(entry.bytes);
		Some(entry.table)
	}
}

type LoadingMap = HashMap<PathBuf, Arc<Mutex<()>>>;

/// Flush a batched passages table to disk after this many file updates so long imports stay
/// durable without rewriting the whole multi-MB table on every single file.
const BATCH_FLUSH_EVERY: usize = 8;

#[derive(Default)]
struct BatchState {
	depth: usize,
	pending: usize,
	dirty: Option<Arc<Table>>,
}

/// Shared table cache, per-path load deduplication, writer locks, and batching state.
struct TableStore {
	/// Tables read from disk or last written, by base path (LRU bounded).
	tables: Mutex<TableCache>,
	/// Per-path lock so concurrent cold misses load and parse a table only once.
	loading: Mutex<LoadingMap>,
	/// One writer per table at a time.
	writers: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
	/// Per-path blocking I/O lock so even a cancelled borrowed-lock writer cannot race `table::save`.
	saving: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
	/// Per-table batching state that coalesces disk saves during multi-file imports.
	batches: Mutex<HashMap<PathBuf, BatchState>>,
}

enum BatchWrite {
	Deferred,
	WriteNow { flushed_dirty: Option<Arc<Table>> },
}

impl TableStore {
	fn new() -> TableStore {
		TableStore {
			tables: Mutex::new(TableCache::with_limit(TABLE_CACHE_MAX_BYTES)),
			loading: Mutex::default(),
			writers: Mutex::default(),
			saving: Mutex::default(),
			batches: Mutex::default(),
		}
	}

	/// The newest table that is not in the cache: a batch's unsaved one, or the one on disk. The
	/// cache may drop a batch's table when other spaces' tables come in, and the disk does not have
	/// that batch's files yet.
	fn newest_uncached(&self, base: &Path) -> Arc<Table> {
		let unsaved = || self.batches.lock().get(base).and_then(|state| state.dirty.clone());
		unsaved().unwrap_or_else(|| {
			let saved = Arc::new(table::load(base));
			// A batch may have written during the load, and its table is newer than the files.
			unsaved().unwrap_or(saved)
		})
	}

	/// The table of `base`, loaded once per concurrent cold miss and cached.
	fn read(&self, base: &Path) -> Arc<Table> {
		if let Some(table) = self.tables.lock().get(base) {
			return table;
		}
		let slot = self.loading.lock().entry(base.to_owned()).or_default().clone();
		let table = {
			let _held = slot.lock();
			let cached = self.tables.lock().get(base);
			cached.unwrap_or_else(|| {
				let table = self.newest_uncached(base);
				self.tables.lock().get_or_insert(base.to_owned(), table)
			})
		};
		drop(slot);
		let mut map = self.loading.lock();
		if map.get(base).is_some_and(|entry| Arc::strong_count(entry) == 1) {
			map.remove(base);
		}
		table
	}

	fn writer(&self, base: &Path) -> Arc<tokio::sync::Mutex<()>> {
		self.writers.lock().entry(base.to_owned()).or_default().clone()
	}

	/// Forget a cached table (its files stay). Preserves any active batch depth so a failed save
	/// mid-batch never leaks or drops the outer batch state.
	fn drop_cached(&self, base: &Path) {
		self.tables.lock().remove(base);
		let mut map = self.batches.lock();
		if let Some(state) = map.get_mut(base) {
			if state.depth > 0 {
				state.pending = 0;
				state.dirty = None;
			} else {
				map.remove(base);
			}
		}
	}

	/// Forget `base` only when cache/batch still point at `expected`, so a failed abandoned save
	/// cannot evict a newer writer's cached table.
	fn drop_cached_if_same(&self, base: &Path, expected: &Arc<Table>) {
		let mut tables = self.tables.lock();
		if tables.peek(base).is_some_and(|cached| Arc::ptr_eq(cached, expected)) {
			tables.remove(base);
		}
		drop(tables);
		let mut map = self.batches.lock();
		if let Some(state) = map.get_mut(base) {
			if state.dirty.as_ref().is_some_and(|dirty| Arc::ptr_eq(dirty, expected)) {
				state.pending = 0;
				state.dirty = None;
			}
			if state.depth == 0 && state.dirty.is_none() {
				map.remove(base);
			}
		}
	}

	fn defer_batch_write(&self, base: &Path, table: &Arc<Table>) -> BatchWrite {
		let mut map = self.batches.lock();
		let Some(state) = map.get_mut(base) else {
			return BatchWrite::WriteNow { flushed_dirty: None };
		};
		if state.depth == 0 {
			// A newer serialized write supersedes any dropped batch waiting to flush.
			let flushed_dirty = state.dirty.take();
			map.remove(base);
			return BatchWrite::WriteNow { flushed_dirty };
		}
		state.pending += 1;
		if state.pending < BATCH_FLUSH_EVERY {
			state.dirty = Some(table.clone());
			return BatchWrite::Deferred;
		}
		state.pending = 0;
		let flushed_dirty = state.dirty.take();
		BatchWrite::WriteNow { flushed_dirty }
	}

	/// Ends a dropped batch guard and reports whether dirty state still needs a locked disk flush.
	fn end_dropped_batch(&self, base: &Path) -> bool {
		let mut map = self.batches.lock();
		let Some(state) = map.get_mut(base) else { return false };
		state.depth = state.depth.saturating_sub(1);
		if state.depth > 0 {
			return false;
		}
		if state.dirty.is_some() {
			true
		} else {
			map.remove(base);
			false
		}
	}

	/// A writer's kept rows and vectors. The cached table is taken apart in place when no search
	/// holds it: a rebuild writes its table once per file, and a freed copy of the vectors each
	/// time added up to hundreds of MB that macOS took minutes to reclaim. A read before the new
	/// table is cached gets the batch's unsaved table or the old files, which are still whole then.
	fn take_rows_in_place(&self, base: &Path, keep: impl Fn(&Json) -> bool) -> (Vec<Arc<Json>>, Vec<f32>) {
		let cached = self.tables.lock().remove(base);
		let table = cached.unwrap_or_else(|| self.newest_uncached(base));
		match Arc::try_unwrap(table) {
			Ok(table) => table.into_kept_rows(keep),
			Err(shared) => shared.keep_rows(keep),
		}
	}

	/// Persists `table` on disk on a blocking thread (serialized per path by `saving`), then inserts
	/// it into `self.tables` while still holding the per-path I/O lock, so a cancelled writer can
	/// never overwrite a newer writer's cached table.
	/// On failure, drops `table` (and any superseded `flushed_dirty` entry) from cache so the next
	/// read reloads the untouched files on disk. This is the sole production caller of
	/// `table::save` in `crates/search/src/`.
	fn save_table(&self, base: &Path, table: &Arc<Table>, flushed_dirty: Option<&Arc<Table>>) -> Result<(), String> {
		let slot = self.saving.lock().entry(base.to_owned()).or_default().clone();
		let saved = {
			let _io = slot.lock();
			match table::save(base, table) {
				Ok(()) => {
					self.tables.lock().insert(base.to_owned(), table.clone());
					Ok(())
				}
				Err(err) => {
					self.drop_cached_if_same(base, table);
					if let Some(stale) = flushed_dirty {
						self.drop_cached_if_same(base, stale);
					}
					Err(err.to_string())
				}
			}
		};
		drop(slot);
		let mut map = self.saving.lock();
		if map.get(base).is_some_and(|entry| Arc::strong_count(entry) == 1) {
			map.remove(base);
		}
		saved
	}

	/// Acquires `writer(base)` as an owned guard and persists any dirty batched table on a
	/// blocking thread. Moving the owned guard into `spawn_blocking` keeps `writer(base)` held
	/// until `save_table` finishes even if the awaiting future is cancelled.
	async fn flush_batch_at(self: &Arc<Self>, base: &Path, active: Option<&mut bool>) -> Result<(), String> {
		let turn = self.writer(base).lock_owned().await;
		let dirty = {
			let mut map = self.batches.lock();
			let Some(state) = map.get_mut(base) else {
				if let Some(active) = active {
					*active = false;
				}
				return Ok(());
			};
			if let Some(active) = active {
				*active = false;
				state.depth = state.depth.saturating_sub(1);
			}
			if state.depth > 0 {
				return Ok(());
			}
			let dirty = state.dirty.take();
			map.remove(base);
			dirty
		};
		let Some(table) = dirty else { return Ok(()) };
		let (store, base_owned, saving) = (self.clone(), base.to_owned(), table.clone());
		let live = Arc::new(());
		let caller = Arc::downgrade(&live);
		let result = gs_base::tasks::spawn_blocking("search", move || {
			let _turn = turn;
			let saved = store.save_table(&base_owned, &saving, None);
			if let Err(err) = &saved
				&& caller.strong_count() == 0
			{
				eprintln!("[search] could not save passage batch after flush was cancelled: {err}");
			}
			saved
		})
		.await
		.map_err(|err| {
			self.drop_cached_if_same(base, &table);
			err.to_string()
		})?;
		drop(live);
		result
	}
}

/// The search model and the per-scope index tables. Keep this constructor's signature. The space
/// files' methods are in passages.rs, the facts' in facts.rs.
pub struct Search {
	data: PathBuf,
	spaces: PathBuf,
	embedder: Embedder,
	store: Arc<TableStore>,
}

/// RAII guard for a passage indexing batch. If dropped before `flush()`, decrements the batch depth
/// and dispatches a locked async flush so future single-file updates never stay deferred and disk
/// saves never race concurrent writers or block Tokio workers.
pub struct PassageBatchGuard {
	store: Arc<TableStore>,
	base: PathBuf,
	active: bool,
}

impl PassageBatchGuard {
	/// Ends the batch and persists any coalesced table updates to disk.
	pub async fn flush(mut self) -> Result<(), String> {
		self.store.flush_batch_at(&self.base, Some(&mut self.active)).await
	}
}

impl Drop for PassageBatchGuard {
	fn drop(&mut self) {
		if !self.active {
			return;
		}
		self.active = false;
		if !self.store.end_dropped_batch(&self.base) {
			return;
		}
		let (store, base) = (self.store.clone(), self.base.clone());
		gs_base::tasks::detach("search", async move {
			if let Err(err) = store.flush_batch_at(&base, None).await {
				eprintln!("[search] could not flush dropped passage batch: {err}");
			}
		});
	}
}

impl Search {
	pub fn new(paths: &Paths) -> Search {
		Search {
			data: paths.data.clone(),
			spaces: paths.spaces.clone(),
			embedder: Embedder::new(paths.resources.join("models")),
			store: Arc::new(TableStore::new()),
		}
	}

	/// Defers per-file disk rewrites for `space_id`'s passage table until `BATCH_FLUSH_EVERY` files
	/// accumulate or the returned guard is flushed (or dropped). In-memory searches still see every
	/// update at once.
	pub fn begin_passage_batch(&self, space_id: &str) -> PassageBatchGuard {
		let base = self.passages_file(space_id);
		self.store.batches.lock().entry(base.clone()).or_default().depth += 1;
		PassageBatchGuard { store: self.store.clone(), base, active: true }
	}

	/// `search/` beside the scope's graph: data/search for "No space", else the space folder's.
	fn search_dir(&self, scope: Option<&str>) -> PathBuf {
		scope.map_or_else(|| self.data.join("search"), |id| self.spaces.join(id).join("search"))
	}

	pub(crate) fn passages_file(&self, space_id: &str) -> PathBuf {
		self.search_dir(Some(space_id)).join("passages")
	}

	pub(crate) fn facts_file(&self, scope: Option<&str>) -> PathBuf {
		self.search_dir(scope).join("facts")
	}

	/// A table from disk, cached and deduplicated across concurrent cold misses.
	pub(crate) fn read_table(&self, base: &Path) -> Arc<Table> {
		self.store.read(base)
	}

	/// Async table read: returns cached tables immediately and offloads cold disk loads to a
	/// blocking thread so Tokio workers never parse multi-MB tables inline.
	pub(crate) async fn read_table_async(&self, base: &Path) -> Result<Arc<Table>, String> {
		if let Some(table) = self.store.tables.lock().get(base) {
			return Ok(table);
		}
		let (store, base) = (self.store.clone(), base.to_owned());
		gs_base::tasks::spawn_blocking("search", move || store.read(&base)).await.map_err(|e| e.to_string())
	}

	/// Forget a cached table (its files stay). Preserves any active batch depth so a failed save
	/// mid-batch never leaks or drops the outer batch state.
	pub(crate) fn drop_cached(&self, base: &Path) {
		self.store.drop_cached(base);
	}

	/// Filters kept rows, builds the replacement table, and persists it (unless deferred by an
	/// active batch) in one blocking task while holding both `turn` and any `!Send` guard returned
	/// by `still_listed`. Unbatched writes publish into `tables` only after `save_table` succeeds
	/// so readers never observe `is_file_indexed` before `passages.json` reaches disk. Moving
	/// `turn` into `spawn_blocking` keeps `writer(base)` locked until `save_table` finishes even
	/// if the awaiting future is cancelled.
	pub(crate) async fn rewrite_table_owned<G>(
		&self,
		base: PathBuf,
		turn: tokio::sync::OwnedMutexGuard<()>,
		still_listed: impl FnOnce() -> Option<G> + Send + 'static,
		keep: impl Fn(&Json) -> bool + Send + 'static,
		finish: impl FnOnce(&mut Vec<Arc<Json>>, &mut Vec<f32>) -> gs_json::Obj + Send + 'static,
	) -> Result<(), String> {
		let store = self.store.clone();
		let live = Arc::new(());
		let caller = Arc::downgrade(&live);
		let result = gs_base::tasks::spawn_blocking("search", move || {
			let _turn = turn;
			let Some(_listed) = still_listed() else { return Ok(()) };
			let (mut rows, mut vectors) = store.take_rows_in_place(&base, keep);
			let files = finish(&mut rows, &mut vectors);
			let table = Arc::new(Table::new(rows, vectors, files));
			let flushed_dirty = match store.defer_batch_write(&base, &table) {
				BatchWrite::Deferred => {
					store.tables.lock().insert(base, table);
					return Ok(());
				}
				BatchWrite::WriteNow { flushed_dirty } => flushed_dirty,
			};
			let saved = store.save_table(&base, &table, flushed_dirty.as_ref());
			if let Err(err) = &saved
				&& caller.strong_count() == 0
			{
				eprintln!("[search] could not save search table after write was cancelled: {err}");
			}
			saved
		})
		.await
		.map_err(|err| err.to_string())?;
		drop(live);
		result
	}

	/// Offloads saving the new table to a blocking thread, honoring any active batch deferral on
	/// `base`. Batched writes update the cache immediately so in-memory searches see them;
	/// unbatched writes publish into the cache only after `save_table` completes on disk.
	pub(crate) async fn write_table_async(&self, base: &Path, table: Table) -> Result<Arc<Table>, String> {
		let table = Arc::new(table);
		let flushed_dirty = match self.store.defer_batch_write(base, &table) {
			BatchWrite::Deferred => {
				self.store.tables.lock().insert(base.to_owned(), table.clone());
				return Ok(table);
			}
			BatchWrite::WriteNow { flushed_dirty } => flushed_dirty,
		};
		let (store, base_owned, saving, flushed_on_join_err) = (self.store.clone(), base.to_owned(), table.clone(), flushed_dirty.clone());
		let live = Arc::new(());
		let caller = Arc::downgrade(&live);
		let result = gs_base::tasks::spawn_blocking("search", move || {
			let saved = store.save_table(&base_owned, &saving, flushed_dirty.as_ref());
			if let Err(err) = &saved
				&& caller.strong_count() == 0
			{
				eprintln!("[search] could not save search table after write was cancelled: {err}");
			}
			saved
		})
		.await
		.map_err(|err| {
			if let Some(stale) = &flushed_on_join_err {
				self.store.drop_cached_if_same(base, stale);
			}
			err.to_string()
		})?;
		drop(live);
		result?;
		Ok(table)
	}

	pub(crate) fn writer(&self, base: &Path) -> Arc<tokio::sync::Mutex<()>> {
		self.store.writer(base)
	}

	/// Normalized vectors, row after row. One batch in flight per call, so a search waits behind at
	/// most one batch of an indexing run.
	pub(crate) async fn embed(&self, texts: &[String], as_query: bool) -> Result<Vec<f32>, String> {
		let mut out = Vec::with_capacity(texts.len() * DIMS);
		for batch in texts.chunks(EMBED_BATCH) {
			let batch = batch.iter().map(|t| if as_query { format!("{QUERY_PREFIX}{t}") } else { t.clone() }).collect();
			out.extend(self.embedder.embed_batch(batch).await?);
		}
		Ok(out)
	}

	/// New rows' vectors: reused by hash from `old`, the rest embedded.
	pub(crate) async fn with_vectors(&self, old: &Table, hashes: &[String], texts: &[String]) -> Result<Vec<f32>, String> {
		let known: HashMap<&str, usize> = old.rows.iter().enumerate().filter_map(|(i, r)| Some((r["hash"].as_str()?, i))).collect();
		let missing: Vec<usize> = (0..hashes.len()).filter(|&i| !known.contains_key(hashes[i].as_str())).collect();
		let fresh = self.embed(&missing.iter().map(|&i| texts[i].clone()).collect::<Vec<_>>(), false).await?;
		let mut vectors = vec![0f32; hashes.len() * DIMS];
		for (k, &row) in missing.iter().enumerate() {
			vectors[row * DIMS..(row + 1) * DIMS].copy_from_slice(&fresh[k * DIMS..(k + 1) * DIMS]);
		}
		for (i, hash) in hashes.iter().enumerate() {
			if let Some(&at) = known.get(hash.as_str()) {
				vectors[i * DIMS..(i + 1) * DIMS].copy_from_slice(old.vector(at));
			}
		}
		Ok(vectors)
	}
}

/// The first 16 hex digits of the text's SHA-256.
pub(crate) fn hash_of(text: &str) -> String {
	sha256_text(text)[..16].to_owned()
}

/// A row's string field (`row.id`, `row.text`); "" when it is not a string.
pub(crate) fn field<'a>(row: &'a Json, key: &str) -> &'a str {
	row[key].as_str().unwrap_or_default()
}

/// A table's keyword index, built once from (id, text) pairs.
pub(crate) fn keywords_of(table: &Table, docs: impl FnOnce() -> Vec<(String, String)>) -> Result<Arc<KeywordIndex>, String> {
	table
		.keywords
		.get_or_init(|| {
			let docs: Vec<(String, String)> = docs().into_iter().map(|(id, text)| (id, without_marks(&text))).collect();
			keyword_index(docs.iter().map(|(id, text)| (id.as_str(), text.as_str()))).map(Arc::new)
		})
		.clone()
}

/// A table's best `limit` row ids for queries (vectors) and keyword text.
pub(crate) fn rank(table: &Table, queries: &[&[f32]], keyword_query: &str, keywords: &KeywordIndex, limit: usize) -> Vec<String> {
	let depth = CANDIDATES.max(limit);
	let by_vector: Vec<String> = vector_ranking(queries, &table.vectors, DIMS, depth).into_iter().map(|i| field(&table.rows[i], "id").to_owned()).collect();
	let by_keyword = keyword_ranking(keywords, keyword_query, depth);
	let mut fused = fuse_rankings(&[(&by_vector, VECTOR_WEIGHT), (&by_keyword, KEYWORD_WEIGHT)]);
	fused.truncate(limit);
	fused
}

#[cfg(test)]
mod tests {
	use super::*;

	fn spawnable<T: Send>(_: &T) {}

	/// Routes and jobs run these on spawned tasks.
	#[test]
	fn searches_can_be_spawned() {
		let s = Search::new(&Paths::new("/d".into(), "/h".into(), "/t".into(), "/r".into()));
		// The space lock's guard is not Send; it is created and held on the blocking writer thread.
		spawnable(&s.index_space_file("c", "f", "n.txt", "fp", "text", || Some(std::rc::Rc::new(()))));
		spawnable(&s.drop_space_file("c", "f"));
		spawnable(&s.search_space_files("c", &[], "q", 3));
		spawnable(&s.search_facts(None, &[], "q", 3));
		spawnable(&s.related_facts(None, &[], "text", 3));
		spawnable(&s.similar_facts(None, &[], &[], 3));
		assert_eq!(s.passages_file("cls_x"), Path::new("/d/spaces/cls_x/search/passages"));
		assert_eq!(s.facts_file(None), Path::new("/d/search/facts"));
		assert_eq!(hash_of("a"), "ca978112ca1bbdca");
	}

	#[test]
	fn table_cache_evicts_least_recently_used_entries_past_its_byte_cap() {
		let table_of = |text: &str| {
			let row = Arc::new(gs_json::json!({ "id": "p1", "text": text }));
			Arc::new(Table::new(vec![row], vec![0.0; DIMS], gs_json::Obj::new()))
		};
		let one = table_of("alpha");
		let size = one.estimated_bytes();
		let mut cache = TableCache::with_limit(size * 2);
		cache.insert(PathBuf::from("a"), one);
		cache.insert(PathBuf::from("b"), table_of("beta!"));
		// Touch a so b becomes least recently used.
		assert!(cache.get(Path::new("a")).is_some());
		cache.insert(PathBuf::from("c"), table_of("gamma"));
		assert!(cache.get(Path::new("a")).is_some());
		assert!(cache.get(Path::new("c")).is_some());
		assert!(cache.get(Path::new("b")).is_none(), "b was evicted");
		// get_or_insert keeps an existing newer entry rather than overwriting it with a stale load.
		let existing = cache.get(Path::new("c")).unwrap();
		let kept = cache.get_or_insert(PathBuf::from("c"), table_of("stale"));
		assert!(Arc::ptr_eq(&existing, &kept));
	}

	#[test]
	fn concurrent_cold_reads_share_the_same_loaded_table() {
		let dir = std::env::temp_dir().join(format!("gs-search-dedup-{}", gs_base::ids::uuid()));
		let base = dir.join("search").join("facts");
		let row = Arc::new(gs_json::json!({ "id": "n1", "hash": "abc" }));
		table::save(&base, &Table::new(vec![row], vec![0.25; DIMS], gs_json::Obj::new())).unwrap();
		let store = Arc::new(TableStore::new());
		let barrier = Arc::new(std::sync::Barrier::new(4));
		let handles: Vec<_> = (0..4)
			.map(|_| {
				let (store, base, barrier) = (store.clone(), base.clone(), barrier.clone());
				std::thread::spawn(move || {
					barrier.wait();
					store.read(&base)
				})
			})
			.collect();
		let results: Vec<Arc<Table>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
		for other in &results[1..] {
			assert!(Arc::ptr_eq(&results[0], other), "all threads share the single loaded Arc");
		}
		assert!(store.loading.lock().is_empty(), "per-path load slot is cleaned up");
		let _ = std::fs::remove_dir_all(&dir);
	}

	async fn wait_for_table_file(base: &Path) {
		let json = base.with_extension("json");
		// A busy test machine's disk can take seconds.
		for _ in 0..3000 {
			if json.exists() {
				return;
			}
			gs_base::clock::sleep(10).await;
		}
		panic!("timed out waiting for {}", json.display());
	}

	#[tokio::test]
	async fn passage_batch_coalesces_writes_until_flush_and_cleans_up_on_drop() {
		let dir = std::env::temp_dir().join(format!("gs-search-batch-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		let base = s.passages_file("spc_1");
		let batch = s.begin_passage_batch("spc_1");
		for i in 0..3 {
			let row = Arc::new(gs_json::json!({ "id": format!("p{i}"), "text": "hello" }));
			s.write_table_async(&base, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).await.unwrap();
		}
		// Deferred in memory while inside the batch (< BATCH_FLUSH_EVERY writes).
		assert!(!base.with_extension("json").exists(), "disk write deferred during batch");
		assert_eq!(s.read_table(&base).rows.len(), 1);
		batch.flush().await.unwrap();
		assert!(base.with_extension("json").exists(), "flush persists coalesced table");

		// Dropping a batch without flushing decrements depth and flushes asynchronously.
		let base2 = s.passages_file("spc_2");
		{
			let _dropped = s.begin_passage_batch("spc_2");
			let row = Arc::new(gs_json::json!({ "id": "p0", "text": "hello" }));
			s.write_table_async(&base2, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).await.unwrap();
			assert!(!base2.with_extension("json").exists());
		}
		wait_for_table_file(&base2).await;
		let writer2 = s.writer(&base2);
		let _settled = writer2.lock().await;
		assert_eq!(field(&table::load(&base2).rows[0], "id"), "p0");
		let _ = std::fs::remove_file(base2.with_extension("json"));
		let row = Arc::new(gs_json::json!({ "id": "p1", "text": "after" }));
		s.write_table_async(&base2, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).await.unwrap();
		assert!(base2.with_extension("json").exists(), "writes after dropped batch are not stuck deferred");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn a_batch_keeps_its_unsaved_files_when_the_cache_drops_the_table() {
		let dir = std::env::temp_dir().join(format!("gs-search-evicted-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		*s.store.tables.lock() = TableCache::with_limit(1);
		let base = s.passages_file("spc_1");
		let text = "Force is F = ma.";
		// The seeded row has the vector of the same text, so no model runs.
		let row = Arc::new(gs_json::json!({ "id": "f_seed:1", "fileId": "f_seed", "text": text, "hash": hash_of(text) }));
		table::save(&base, &Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).unwrap();
		let other_space = |store: &TableStore| store.tables.lock().insert(PathBuf::from("other"), Arc::new(Table::new(Vec::new(), Vec::new(), gs_json::Obj::new())));

		let batch = s.begin_passage_batch("spc_1");
		s.index_space_file("spc_1", "f_a", "a.txt", "v1", text, || Some(())).await.unwrap();
		other_space(&s.store);
		assert!(s.is_file_indexed("spc_1", "f_a", "v1"), "a read finds the unsaved file");
		let store = s.store.clone();
		s.index_space_file("spc_1", "f_b", "b.txt", "v1", text, move || {
			other_space(&store);
			Some(())
		})
		.await
		.unwrap();
		batch.flush().await.unwrap();

		let saved = table::load(&base);
		let files: Vec<&str> = saved.rows.iter().map(|row| field(row, "fileId")).collect();
		assert_eq!(files, ["f_seed", "f_a", "f_b"]);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn dropped_passage_batch_waits_for_active_writer_lock_before_flushing() {
		let dir = std::env::temp_dir().join(format!("gs-search-drop-lock-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		let base = s.passages_file("spc_lock");
		let writer = s.writer(&base);

		let batch = s.begin_passage_batch("spc_lock");
		{
			let _turn = writer.lock().await;
			let row = Arc::new(gs_json::json!({ "id": "p0", "text": "batched" }));
			s.write_table_async(&base, Table::new(vec![row], vec![0.25; DIMS], gs_json::Obj::new())).await.unwrap();
		}
		assert!(!base.with_extension("json").exists(), "write stayed deferred inside batch");

		// Hold the writer lock across drop to simulate an active concurrent writer.
		let active_writer = writer.lock().await;
		drop(batch);
		for _ in 0..5 {
			tokio::task::yield_now().await;
		}
		gs_base::clock::sleep(25).await;
		assert!(!base.with_extension("json").exists(), "dropped batch must wait for active writer lock before saving");

		// Releasing the writer lock lets the detached flush persist the batched table cleanly.
		drop(active_writer);
		wait_for_table_file(&base).await;
		let _done = writer.lock().await;
		let loaded = table::load(&base);
		assert_eq!(loaded.rows.len(), 1);
		assert_eq!(field(&loaded.rows[0], "id"), "p0");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn dropped_batch_flush_never_overwrites_a_newer_writer() {
		let dir = std::env::temp_dir().join(format!("gs-search-drop-newer-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		let base = s.passages_file("spc_newer");
		let writer = s.writer(&base);

		let batch = s.begin_passage_batch("spc_newer");
		{
			let _turn = writer.lock().await;
			let row = Arc::new(gs_json::json!({ "id": "p_old", "text": "older batched" }));
			s.write_table_async(&base, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).await.unwrap();
		}

		// Another writer holds the lock when the batch drops, then persists a newer table.
		let active_writer = writer.lock().await;
		drop(batch);
		tokio::task::yield_now().await;
		let newer_row = Arc::new(gs_json::json!({ "id": "p_new", "text": "newer write" }));
		s.write_table_async(&base, Table::new(vec![newer_row], vec![0.9; DIMS], gs_json::Obj::new())).await.unwrap();
		drop(active_writer);

		gs_base::clock::sleep(25).await;
		let _settled = writer.lock().await;
		let loaded = table::load(&base);
		assert_eq!(loaded.rows.len(), 1);
		assert_eq!(field(&loaded.rows[0], "id"), "p_new");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn dropping_passage_batch_outside_tokio_runtime_does_not_panic() {
		let dir = std::env::temp_dir().join(format!("gs-search-drop-sync-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		let base = s.passages_file("spc_sync");

		// Clean guard dropped with no Tokio runtime cleans up without detaching.
		let clean = s.begin_passage_batch("spc_sync");
		drop(clean);
		assert!(s.store.batches.lock().is_empty());

		// Dirty guard dropped outside any Tokio runtime logs via tasks::detach and does not panic.
		let dirty = s.begin_passage_batch("spc_sync");
		let row = Arc::new(gs_json::json!({ "id": "p0", "text": "orphan" }));
		let table = Arc::new(Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new()));
		assert!(matches!(s.store.defer_batch_write(&base, &table), BatchWrite::Deferred));
		drop(dirty);
		assert!(s.store.batches.lock().get(&base).is_none_or(|b| b.depth == 0));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn unbatched_index_does_not_publish_cache_before_disk_save_completes() {
		let dir = std::env::temp_dir().join(format!("gs-search-cache-after-save-{}", gs_base::ids::uuid()));
		let s = Arc::new(Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone())));
		let base = s.passages_file("spc_sync_disk");
		let text = "Force is F = ma.";
		let row = Arc::new(gs_json::json!({ "id": "f_a:1", "fileId": "f_a", "range": "lines 1–1", "from": 1, "to": 1, "text": text, "hash": hash_of(text) }));
		let mut files = gs_json::Obj::new();
		files.insert("f_a", gs_json::json!({ "fp": "v1", "extent": "1 line" }));
		table::save(&base, &Table::new(vec![row], vec![0.1; DIMS], files)).unwrap();
		assert!(s.is_file_indexed("spc_sync_disk", "f_a", "v1"));

		// Hold the per-path blocking save lock on a dedicated thread so v2 blocks right before `table::save`.
		let io_slot = s.store.saving.lock().entry(base.clone()).or_default().clone();
		let (locked_tx, locked_rx) = std::sync::mpsc::channel();
		let (release_tx, release_rx) = std::sync::mpsc::channel();
		let holder = std::thread::spawn(move || {
			let _io_held = io_slot.lock();
			locked_tx.send(()).unwrap();
			let _ = release_rx.recv();
		});
		locked_rx.recv().unwrap();
		let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
		let s_task = s.clone();
		let task = gs_base::tasks::spawn("search", async move {
			s_task
				.index_space_file("spc_sync_disk", "f_a", "a.txt", "v2", text, move || {
					let _ = entered_tx.send(());
					Some(())
				})
				.await
		});
		entered_rx.await.unwrap();
		// Give the blocking thread time to reach `save_table` and block on `_io_held`.
		gs_base::clock::sleep(20).await;
		assert!(!s.is_file_indexed("spc_sync_disk", "f_a", "v2"), "cache must not report v2 indexed before disk save completes");
		assert_eq!(table::load(&base).files.get("f_a").and_then(|f| f["fp"].as_str()), Some("v1"));

		release_tx.send(()).unwrap();
		holder.join().unwrap();
		task.await.unwrap().unwrap();
		assert!(s.is_file_indexed("spc_sync_disk", "f_a", "v2"));
		assert_eq!(table::load(&base).files.get("f_a").and_then(|f| f["fp"].as_str()), Some("v2"));
		let _ = std::fs::remove_dir_all(&dir);
	}
}
