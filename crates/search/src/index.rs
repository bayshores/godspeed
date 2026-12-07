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
use crate::keyword::{KeywordIndex, keyword_index, keyword_ranking};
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

/// Loads `base` once per concurrent cold miss, updating `tables`.
fn load_table_dedup(tables: &Mutex<TableCache>, loading: &Mutex<LoadingMap>, base: &Path) -> Arc<Table> {
	if let Some(table) = tables.lock().get(base) {
		return table;
	}
	let slot = loading.lock().entry(base.to_owned()).or_default().clone();
	let table = {
		let _held = slot.lock();
		if let Some(table) = tables.lock().get(base) {
			table
		} else {
			let table = Arc::new(table::load(base));
			tables.lock().get_or_insert(base.to_owned(), table)
		}
	};
	drop(slot);
	let mut map = loading.lock();
	if map.get(base).is_some_and(|entry| Arc::strong_count(entry) == 1) {
		map.remove(base);
	}
	table
}

/// Flush a batched passages table to disk after this many file updates so long imports stay
/// durable without rewriting the whole multi-MB table on every single file.
const BATCH_FLUSH_EVERY: usize = 8;

#[derive(Default)]
struct BatchState {
	depth: usize,
	pending: usize,
	dirty: Option<Arc<Table>>,
}

/// The search model and the per-scope index tables. Keep this constructor's signature. The space
/// files' methods are in passages.rs, the facts' in facts.rs.
pub struct Search {
	data: PathBuf,
	spaces: PathBuf,
	embedder: Embedder,
	/// Tables read from disk or last written, by base path (LRU bounded).
	tables: Arc<Mutex<TableCache>>,
	/// Per-path lock so concurrent cold misses load and parse a table only once.
	loading: Arc<Mutex<LoadingMap>>,
	/// One writer per table at a time.
	writers: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
	/// Per-table batching state that coalesces disk saves during multi-file imports.
	batches: Mutex<HashMap<PathBuf, BatchState>>,
}

/// RAII guard for a passage indexing batch. Decrements the batch depth on drop if the caller is
/// cancelled or panics before calling `flush()`, so future single-file updates never stay deferred.
pub struct PassageBatchGuard<'a> {
	search: &'a Search,
	base: PathBuf,
	active: bool,
}

impl PassageBatchGuard<'_> {
	/// Ends the batch and persists any coalesced table updates to disk.
	pub async fn flush(mut self) -> Result<(), String> {
		self.active = false;
		self.search.flush_batch_at(&self.base).await
	}
}

impl Drop for PassageBatchGuard<'_> {
	fn drop(&mut self) {
		if !self.active {
			return;
		}
		let dirty = {
			let mut map = self.search.batches.lock();
			let Some(state) = map.get_mut(&self.base) else { return };
			state.depth = state.depth.saturating_sub(1);
			if state.depth > 0 {
				return;
			}
			let dirty = state.dirty.take();
			map.remove(&self.base);
			dirty
		};
		if let Some(table) = dirty
			&& let Err(err) = table::save(&self.base, &table)
		{
			eprintln!("[search] could not flush dropped passage batch: {err}");
			self.search.drop_cached(&self.base);
		}
	}
}

impl Search {
	pub fn new(paths: &Paths) -> Search {
		Search {
			data: paths.data.clone(),
			spaces: paths.spaces.clone(),
			embedder: Embedder::new(paths.resources.join("models")),
			tables: Arc::new(Mutex::new(TableCache::with_limit(TABLE_CACHE_MAX_BYTES))),
			loading: Arc::new(Mutex::default()),
			writers: Mutex::default(),
			batches: Mutex::default(),
		}
	}

	/// Defers per-file disk rewrites for `space_id`'s passage table until `BATCH_FLUSH_EVERY` files
	/// accumulate or the returned guard is flushed (or dropped). In-memory searches still see every
	/// update at once.
	pub fn begin_passage_batch(&self, space_id: &str) -> PassageBatchGuard<'_> {
		let base = self.passages_file(space_id);
		self.batches.lock().entry(base.clone()).or_default().depth += 1;
		PassageBatchGuard { search: self, base, active: true }
	}

	async fn flush_batch_at(&self, base: &Path) -> Result<(), String> {
		let writer = self.writer(base);
		let _turn = writer.lock().await;
		let dirty = {
			let mut map = self.batches.lock();
			let Some(state) = map.get_mut(base) else { return Ok(()) };
			state.depth = state.depth.saturating_sub(1);
			if state.depth > 0 {
				return Ok(());
			}
			let dirty = state.dirty.take();
			map.remove(base);
			dirty
		};
		let Some(table) = dirty else { return Ok(()) };
		let base_owned = base.to_path_buf();
		let saved = gs_base::tasks::spawn_blocking("search", move || table::save(&base_owned, &table)).await.map_err(|e| {
			self.drop_cached(base);
			e.to_string()
		})?;
		saved.map_err(|e| {
			self.drop_cached(base);
			e.to_string()
		})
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
		load_table_dedup(&self.tables, &self.loading, base)
	}

	/// Async table read: returns cached tables immediately and offloads cold disk loads to a
	/// blocking thread so Tokio workers never parse multi-MB tables inline.
	pub(crate) async fn read_table_async(&self, base: &Path) -> Result<Arc<Table>, String> {
		if let Some(table) = self.tables.lock().get(base) {
			return Ok(table);
		}
		let (tables, loading, base) = (self.tables.clone(), self.loading.clone(), base.to_owned());
		gs_base::tasks::spawn_blocking("search", move || load_table_dedup(&tables, &loading, &base)).await.map_err(|e| e.to_string())
	}

	/// Forget a cached table (its files stay). Preserves any active batch depth so a failed save
	/// mid-batch never leaks or drops the outer batch state.
	pub(crate) fn drop_cached(&self, base: &Path) {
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

	/// A writer's kept rows and vectors. The cached table is taken apart in place when no search
	/// holds it: a rebuild writes its table once per file, and a freed copy of the vectors each
	/// time added up to hundreds of MB that macOS took minutes to reclaim. A read before
	/// `write_table` caches the new table loads the old files, which are still whole then.
	pub(crate) fn take_rows(&self, base: &Path, keep: impl Fn(&Json) -> bool) -> (Vec<Arc<Json>>, Vec<f32>) {
		let table = self.tables.lock().remove(base).unwrap_or_else(|| Arc::new(table::load(base)));
		match Arc::try_unwrap(table) {
			Ok(table) => table.into_kept_rows(keep),
			Err(shared) => shared.keep_rows(keep),
		}
	}

	/// Blocking-thread variant of `take_rows` for async writers that hold no `!Send` guard.
	pub(crate) async fn take_rows_async(&self, base: &Path, keep: impl Fn(&Json) -> bool + Send + 'static) -> Result<(Vec<Arc<Json>>, Vec<f32>), String> {
		let (tables, base) = (self.tables.clone(), base.to_owned());
		gs_base::tasks::spawn_blocking("search", move || {
			let table = tables.lock().remove(&base).unwrap_or_else(|| Arc::new(table::load(&base)));
			match Arc::try_unwrap(table) {
				Ok(table) => table.into_kept_rows(keep),
				Err(shared) => shared.keep_rows(keep),
			}
		})
		.await
		.map_err(|e| e.to_string())
	}

	fn defer_batch_write(&self, base: &Path, table: &Arc<Table>) -> bool {
		let mut map = self.batches.lock();
		if let Some(state) = map.get_mut(base)
			&& state.depth > 0
		{
			state.pending += 1;
			if state.pending < BATCH_FLUSH_EVERY {
				state.dirty = Some(table.clone());
				return true;
			}
			state.pending = 0;
			state.dirty = None;
		}
		false
	}

	/// Caches the new table before its files are swapped, so no read loads them halfway. Inside an
	/// active batch, defers the disk write until `BATCH_FLUSH_EVERY` files accumulate or the batch
	/// flushes. A failed save forgets it again: the next read loads the old files, which the failed
	/// save left whole.
	pub(crate) fn write_table(&self, base: &Path, table: Table) -> Result<Arc<Table>, String> {
		let table = Arc::new(table);
		self.tables.lock().insert(base.to_owned(), table.clone());
		if self.defer_batch_write(base, &table) {
			return Ok(table);
		}
		table::save(base, &table).map_err(|e| {
			self.drop_cached(base);
			e.to_string()
		})?;
		Ok(table)
	}

	/// Offloads `table::save` (serialization + `sync_all`) to a blocking thread, honoring any
	/// active batch deferral on `base`.
	pub(crate) async fn write_table_async(&self, base: &Path, table: Table) -> Result<Arc<Table>, String> {
		let table = Arc::new(table);
		self.tables.lock().insert(base.to_owned(), table.clone());
		if self.defer_batch_write(base, &table) {
			return Ok(table);
		}
		let (base_owned, saving) = (base.to_owned(), table.clone());
		let saved = gs_base::tasks::spawn_blocking("search", move || table::save(&base_owned, &saving)).await.map_err(|e| {
			self.drop_cached(base);
			e.to_string()
		})?;
		saved.map_err(|e| {
			self.drop_cached(base);
			e.to_string()
		})?;
		Ok(table)
	}

	pub(crate) fn writer(&self, base: &Path) -> Arc<tokio::sync::Mutex<()>> {
		self.writers.lock().entry(base.to_owned()).or_default().clone()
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
			let docs = docs();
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
		// The space lock's guard is not Send; it is held only over the write, after the last await.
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
		let tables = Arc::new(Mutex::new(TableCache::with_limit(TABLE_CACHE_MAX_BYTES)));
		let loading = Arc::new(Mutex::new(LoadingMap::new()));
		let barrier = Arc::new(std::sync::Barrier::new(4));
		let handles: Vec<_> = (0..4)
			.map(|_| {
				let (tables, loading, base, barrier) = (tables.clone(), loading.clone(), base.clone(), barrier.clone());
				std::thread::spawn(move || {
					barrier.wait();
					load_table_dedup(&tables, &loading, &base)
				})
			})
			.collect();
		let results: Vec<Arc<Table>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
		for other in &results[1..] {
			assert!(Arc::ptr_eq(&results[0], other), "all threads share the single loaded Arc");
		}
		assert!(loading.lock().is_empty(), "per-path load slot is cleaned up");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn passage_batch_coalesces_writes_until_flush_and_cleans_up_on_drop() {
		let dir = std::env::temp_dir().join(format!("gs-search-batch-{}", gs_base::ids::uuid()));
		let s = Search::new(&Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone()));
		let base = s.passages_file("spc_1");
		let batch = s.begin_passage_batch("spc_1");
		for i in 0..3 {
			let row = Arc::new(gs_json::json!({ "id": format!("p{i}"), "text": "hello" }));
			s.write_table(&base, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).unwrap();
		}
		// Deferred in memory while inside the batch (< BATCH_FLUSH_EVERY writes).
		assert!(!base.with_extension("json").exists(), "disk write deferred during batch");
		assert_eq!(s.read_table(&base).rows.len(), 1);
		batch.flush().await.unwrap();
		assert!(base.with_extension("json").exists(), "flush persists coalesced table");

		// Dropping a batch without flushing decrements depth so future single writes persist immediately.
		let base2 = s.passages_file("spc_2");
		{
			let _dropped = s.begin_passage_batch("spc_2");
			let row = Arc::new(gs_json::json!({ "id": "p0", "text": "hello" }));
			s.write_table(&base2, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).unwrap();
			assert!(!base2.with_extension("json").exists());
		}
		assert!(base2.with_extension("json").exists(), "drop persists dirty batch");
		let _ = std::fs::remove_file(base2.with_extension("json"));
		let row = Arc::new(gs_json::json!({ "id": "p1", "text": "after" }));
		s.write_table(&base2, Table::new(vec![row], vec![0.1; DIMS], gs_json::Obj::new())).unwrap();
		assert!(base2.with_extension("json").exists(), "writes after dropped batch are not stuck deferred");
		let _ = std::fs::remove_dir_all(&dir);
	}
}
