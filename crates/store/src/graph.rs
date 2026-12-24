//! The append-only graph ledgers and the imported-notes records.
//!
//! One graph family per scope: None is "No space" (data/graph), a space id is that space's own
//! graph (data/spaces/<id>/graph). Each family holds
//!
//! - nodes.jsonl, chains.jsonl, sessions.jsonl (checkpoints), coverage.jsonl, topics.jsonl:
//!   one JSON record per line, appended and never edited. Reads skip lines that are not valid
//!   JSON or not the right shape, so a torn append never takes the graph down.
//! - sources.json: one JSON map of imported-notes records, read-modify-write.
//! - layout.json: optional saved custom cluster positions (`version: 1`, normalized `[nx, ny]`).
//! - format.json: the format stamp, written with the first write. A family stamped newer than
//!   this build refuses every read, because a store must never rewrite what it does not understand.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::{GraphFiles, Paths};
use gs_base::locks::{LockKey, Locks};
use gs_base::{fsx, text};
use gs_core::contracts::graph::{CURRENT_GRAPH_FORMAT_VERSION, TOPIC_MATERIALS};
use gs_core::contracts::space::is_space_id;
use gs_core::graph::graph::{GraphDelta, GraphLedgers};
use gs_core::records::entries;
use gs_json::{Json, Obj, js_number, json, parse, stringify, stringify_pretty};

use crate::file_cache::FileCache;

/// The ledgers of a graph family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ledger {
	Nodes,
	Chains,
	/// sessions.jsonl: the extraction checkpoints.
	Checkpoints,
	Coverage,
	/// Reads keep only the newest snapshot.
	Topics,
}

impl Ledger {
	fn file(self, files: &GraphFiles) -> &Path {
		match self {
			Ledger::Nodes => &files.nodes,
			Ledger::Chains => &files.chains,
			Ledger::Checkpoints => &files.sessions,
			Ledger::Coverage => &files.coverage,
			Ledger::Topics => &files.topics,
		}
	}

	fn is_valid(self, line: &Json) -> bool {
		match self {
			Ledger::Nodes => is_graph_node(line),
			Ledger::Chains => is_graph_chain(line),
			Ledger::Checkpoints => has_strings(line, &["chatId", "foldedAt"]),
			Ledger::Coverage => has_strings(line, &["chatId", "fp", "foldedAt"]) && line["tokens"].as_f64().is_some(),
			Ledger::Topics => is_topic_snapshot(line),
		}
	}
}

pub struct GraphStores {
	paths: Paths,
	locks: Locks,
	/// The valid lines of each ledger.
	cache: FileCache<PathBuf, Arc<Vec<Json>>>,
	/// Cached `format.json` version stamps keyed by path while mtime+size are unchanged.
	format_cache: FileCache<PathBuf, Option<f64>>,
}

impl GraphStores {
	pub fn new(paths: &Paths, locks: &Locks) -> GraphStores {
		purge_legacy_ledgers(&paths.graph);
		GraphStores { paths: paths.clone(), locks: locks.clone(), cache: FileCache::new(), format_cache: FileCache::new() }
	}

	/// A scope's files; Err for a space id that could be a path.
	fn files(&self, scope: Option<&str>) -> Result<GraphFiles, String> {
		let dir = match scope {
			None => self.paths.graph.clone(),
			Some(space_id) if is_space_id(space_id) => self.paths.spaces.join(space_id).join("graph"),
			Some(space_id) => return Err(format!("Invalid space id: {space_id}")),
		};
		Ok(GraphFiles::new(&dir))
	}

	/// A ledger's valid records, none for a missing file. One that is there but cannot be read is an
	/// error, because a rewrite made from no records would empty it.
	fn read_ledger_cached(&self, files: &GraphFiles, ledger: Ledger) -> Result<Arc<Vec<Json>>, String> {
		let file = ledger.file(files);
		let records = self.cache.try_load(file, file, || fsx::text_if_there(file).map(|raw| raw.map(|raw| Arc::new(parse_ledger(&raw, ledger)))))?;
		Ok(records.unwrap_or_default())
	}

	/// Appends one record to a ledger. The family's format stamp is written first.
	pub fn append(&self, scope: Option<&str>, ledger: Ledger, record: &Json) -> Result<(), String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		let file = ledger.file(&files);
		if let Some(dir) = file.parent() {
			std::fs::create_dir_all(dir).map_err(|err| fsx::node_error_message(&err, "mkdir", dir))?;
		}
		ensure_graph_format(&files.format, &self.format_cache)?;
		self.cache.invalidate_after(file, || append_lines(file, std::slice::from_ref(record)))
	}

	/// Locks `scope`'s graph once, reads its ledgers without cloning, runs `plan` to produce a
	/// pure `GraphDelta`, and applies all appends, staged atomic rewrites, and source removals
	/// under that same lock, invalidating the cache only after disk I/O completes.
	pub fn apply<T>(&self, scope: Option<&str>, plan: impl FnOnce(&GraphLedgers<'_>) -> Result<(T, GraphDelta), String>) -> Result<T, String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		self.assert_format(&files.format)?;
		let nodes = self.read_ledger_cached(&files, Ledger::Nodes)?;
		let chains = self.read_ledger_cached(&files, Ledger::Chains)?;
		let coverage = self.read_ledger_cached(&files, Ledger::Coverage)?;
		let checkpoints = self.read_ledger_cached(&files, Ledger::Checkpoints)?;
		let ledgers = GraphLedgers { nodes: &nodes, chains: &chains, coverage: &coverage, checkpoints: &checkpoints };
		let (out, delta) = plan(&ledgers)?;
		if !delta.is_empty() {
			self.write_delta(&files, &delta)?;
		}
		Ok(out)
	}

	fn write_delta(&self, files: &GraphFiles, delta: &GraphDelta) -> Result<(), String> {
		let next_sources = match &delta.remove_source_id {
			Some(source_id) => {
				let mut all = self.read_source_map(files)?;
				all.remove(source_id).map(|_| all)
			}
			None => None,
		};
		let append_nodes = delta.rewrite_nodes.is_none() && !delta.append_nodes.is_empty();
		let append_chains = delta.rewrite_chains.is_none() && !delta.append_chains.is_empty();
		let append_coverage = delta.rewrite_coverage.is_none() && !delta.append_coverage.is_empty();
		let append_checkpoints = delta.rewrite_checkpoints.is_none() && !delta.append_checkpoints.is_empty();
		let has_appends = append_nodes || append_chains || append_coverage || append_checkpoints;

		// A delete takes the bookkeeping first: a stop partway leaves a lesson counted as not read, so
		// it is read again, and never one counted as read whose facts are gone.
		let mut batch: Vec<(&Path, Vec<u8>)> = Vec::new();
		for (file, rows) in [
			(&files.coverage, &delta.rewrite_coverage),
			(&files.sessions, &delta.rewrite_checkpoints),
			(&files.nodes, &delta.rewrite_nodes),
			(&files.chains, &delta.rewrite_chains),
		] {
			if let Some(records) = rows {
				batch.push((file.as_path(), format_jsonl(records)));
			}
		}
		if let Some(map) = next_sources {
			batch.push((files.sources.as_path(), text::utf8_bytes(&stringify_pretty(&Json::Obj(map), "\t")).into_owned()));
		}
		if !has_appends && batch.is_empty() {
			return Ok(());
		}

		if has_appends || batch.iter().any(|(path, _)| *path == files.sources.as_path()) {
			if let Some(dir) = files.format.parent() {
				std::fs::create_dir_all(dir).map_err(|err| fsx::node_error_message(&err, "mkdir", dir))?;
			}
			ensure_graph_format(&files.format, &self.format_cache)?;
		}

		let mut touched: Vec<&Path> = Vec::new();
		if append_nodes || delta.rewrite_nodes.is_some() {
			touched.push(&files.nodes);
		}
		if append_chains || delta.rewrite_chains.is_some() {
			touched.push(&files.chains);
		}
		if append_coverage || delta.rewrite_coverage.is_some() {
			touched.push(&files.coverage);
		}
		if append_checkpoints || delta.rewrite_checkpoints.is_some() {
			touched.push(&files.sessions);
		}

		self.cache.invalidate_many_after(touched, || {
			if append_nodes {
				append_lines(&files.nodes, &delta.append_nodes)?;
			}
			if append_chains {
				append_lines(&files.chains, &delta.append_chains)?;
			}
			if !batch.is_empty() {
				let first = batch[0].0;
				fsx::write_atomic_batch(batch.iter().map(|(file, bytes)| (*file, bytes.as_slice()))).map_err(|err| fsx::node_error_message(&err, "open", first))?;
			}
			// New checkpoints and coverage land only after all node/chain writes succeeded.
			if append_coverage {
				append_lines(&files.coverage, &delta.append_coverage)?;
			}
			if append_checkpoints {
				append_lines(&files.sessions, &delta.append_checkpoints)?;
			}
			Ok(())
		})
	}

	/// The valid records of a ledger in append order. Err when the family is stamped newer than
	/// this build, or when the ledger cannot be read.
	pub fn read(&self, scope: Option<&str>, ledger: Ledger) -> Result<Arc<Vec<Json>>, String> {
		let files = self.files(scope)?;
		self.assert_format(&files.format)?;
		self.read_ledger_cached(&files, ledger)
	}

	/// Whether a space's graph holds a fact. A space is removed by this answer, so a ledger that
	/// cannot be read, or one of a newer build, counts as holding one. Takes no lock.
	pub fn holds_facts(&self, space_id: &str) -> bool {
		let Ok(files) = self.files(Some(space_id)) else { return true };
		if self.assert_format(&files.format).is_err() {
			return true;
		}
		// The ledger stays as an empty file once its last fact is deleted.
		match std::fs::metadata(&files.nodes) {
			Ok(ledger) => ledger.len() > 0,
			Err(err) => err.kind() != std::io::ErrorKind::NotFound,
		}
	}

	fn assert_format(&self, file: &Path) -> Result<(), String> {
		check_graph_version(stamped_version(file, &self.format_cache)?)
	}

	/// The newest topic snapshot, if any.
	pub fn read_topics(&self, scope: Option<&str>) -> Result<Option<Json>, String> {
		Ok(self.read(scope, Ledger::Topics)?.last().cloned())
	}

	/// Adds an imported-notes record. Re-importing keeps the existing record's usage log.
	pub fn upsert_source(&self, scope: Option<&str>, source: &Json) -> Result<(), String> {
		let id = source["id"].as_str().ok_or("a notes source needs an id")?;
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		let mut all = self.read_source_map(&files)?;
		let mut next = source.clone();
		if let (Some(prev), Some(record)) = (all.get(id), next.as_obj_mut()) {
			record.set_or_remove("extractions", prev.get("extractions").cloned());
		}
		all.insert(id, next);
		write_source_map(&files, all, &self.format_cache)
	}

	/// Every imported-notes record.
	pub fn read_sources(&self, scope: Option<&str>) -> Result<Vec<Json>, String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		Ok(self.read_source_map(&self.files(scope)?)?.into_iter().map(|(_, source)| source).collect())
	}

	/// sources.json as a map of id to record (caller must hold `LockKey::Graph`). A damaged file is
	/// kept aside and gives an empty map; one that cannot be read is an error, because the map is
	/// saved whole. A `__proto__` key is lost, as in JS, where assigning it sets the prototype
	/// instead of a key.
	fn read_source_map(&self, files: &GraphFiles) -> Result<Obj, String> {
		self.assert_format(&files.format)?;
		let parsed = fsx::load_json(&files.sources).map_err(|err| fsx::node_error_message(&err, "open", &files.sources))?.unwrap_or(Json::Null);
		let mut map = Obj::new();
		for (id, value) in entries(&parsed) {
			if is_notes_source(value) && id != "__proto__" {
				map.insert(id, value.clone());
			}
		}
		Ok(map)
	}

	/// Drops a deleted space's parsed ledgers: nothing reads them again.
	pub fn forget_graph_store(&self, space_id: &str) {
		let Ok(files) = self.files(Some(space_id)) else { return };
		for file in [&files.nodes, &files.chains, &files.sessions, &files.coverage, &files.topics] {
			self.cache.remove(file);
		}
		self.format_cache.remove(&files.format);
	}

	/// Reads saved custom cluster positions (`topic_id -> [nx, ny]`) for `scope`. Err when the file
	/// cannot be read, so no caller takes it for a scope with none saved.
	pub fn read_layout(&self, scope: Option<&str>) -> Result<HashMap<String, [f32; 2]>, String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		self.assert_format(&files.format)?;
		let Some(parsed) = fsx::load_json(&files.layout).map_err(|err| fsx::node_error_message(&err, "open", &files.layout))? else {
			return Ok(HashMap::new());
		};
		if parsed["version"].as_f64() != Some(1.0) {
			return Ok(HashMap::new());
		}
		let mut out = HashMap::new();
		for (id, value) in entries(&parsed["positions"]) {
			if id == "__proto__" {
				continue;
			}
			let items = value.items();
			if items.len() == 2
				&& let (Some(x), Some(y)) = (items[0].as_f64(), items[1].as_f64())
				&& x.is_finite()
				&& y.is_finite()
			{
				out.insert(id.to_owned(), [x as f32, y as f32]);
			}
		}
		Ok(out)
	}

	/// Saves custom cluster positions (`topic_id -> [nx, ny]`) for `scope` over the ones saved. A
	/// topic `positions` leaves out keeps its place, because the picture may never have read it.
	pub fn write_layout(&self, scope: Option<&str>, positions: &HashMap<String, [f32; 2]>) -> Result<(), String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		let mut all = self.read_layout(scope)?;
		all.extend(positions.iter().map(|(id, at)| (id.clone(), *at)));
		if let Some(dir) = files.layout.parent() {
			std::fs::create_dir_all(dir).map_err(|err| fsx::node_error_message(&err, "mkdir", dir))?;
		}
		ensure_graph_format(&files.format, &self.format_cache)?;
		let mut keys: Vec<&String> = all.keys().collect();
		keys.sort();
		let mut pos_obj = Obj::new();
		for id in keys {
			let [x, y] = all[id];
			if x.is_finite() && y.is_finite() {
				pos_obj.insert(id.clone(), json!([x as f64, y as f64]));
			}
		}
		let payload = json!({ "version": 1, "positions": Json::Obj(pos_obj) });
		fsx::write_json_atomic(&files.layout, &payload)
	}

	/// Clears saved custom cluster positions for `scope` by removing `layout.json`.
	pub fn clear_layout(&self, scope: Option<&str>) -> Result<(), String> {
		let _guard = self.locks.lock(LockKey::Graph(scope));
		let files = self.files(scope)?;
		fsx::remove_if_present(&files.layout, "unlink")
	}
}

/// One JSON record per line with a trailing newline (empty for an empty list).
fn format_jsonl(records: &[Json]) -> Vec<u8> {
	if records.is_empty() {
		return Vec::new();
	}
	let mut content = String::new();
	for record in records {
		content.push_str(&stringify(record));
		content.push('\n');
	}
	text::utf8_bytes(&content).into_owned()
}

/// Adds `records` at the file's end. A line that an earlier write left without its line break (a
/// full disk) gets one first, or it would take the first new record with it.
fn append_lines(file: &Path, records: &[Json]) -> Result<(), String> {
	let mut bytes = format_jsonl(records);
	std::fs::OpenOptions::new()
		.read(true)
		.create(true)
		.append(true)
		.open(file)
		.and_then(|mut f| {
			if f.metadata()?.len() > 0 {
				let mut last = [0_u8];
				f.seek(SeekFrom::End(-1))?;
				f.read_exact(&mut last)?;
				if last != *b"\n" {
					bytes.insert(0, b'\n');
				}
			}
			f.write_all(&bytes)?;
			// The file or lesson these came from is marked as read right after, and is then never read
			// again, so its facts are on the disk first.
			f.sync_all()
		})
		.map_err(|err| fsx::node_error_message(&err, "open", file))
}

/// Ledgers older builds kept and nothing reads or writes now; a stale file would only mislead.
fn purge_legacy_ledgers(graph_dir: &Path) {
	for legacy in ["edges.jsonl", "events.jsonl"] {
		let file = graph_dir.join(legacy);
		if file.exists() {
			match std::fs::remove_file(&file) {
				Ok(()) => eprintln!("[graph-store] purged legacy ledger: {}", file.display()),
				Err(err) => eprintln!("[graph-store] could not purge legacy ledger {}: {err}", file.display()),
			}
		}
	}
}

/// The valid records in a ledger's text; Topics keeps only the newest.
fn parse_ledger(raw: &str, ledger: Ledger) -> Vec<Json> {
	let mut valid: Vec<Json> = raw.split('\n').map(text::trim).filter(|line| !line.is_empty()).filter_map(|line| parse(line).ok()).filter(|record| ledger.is_valid(record)).collect();
	if ledger == Ledger::Topics {
		valid = valid.pop().into_iter().collect();
	}
	valid
}

/// A string-keyed set of fields that are all strings.
fn has_strings(value: &Json, keys: &[&str]) -> bool {
	keys.iter().all(|key| value[*key].as_str().is_some())
}

fn all_strings(value: &Json) -> bool {
	value.as_arr().is_some_and(|list| list.iter().all(|v| v.as_str().is_some()))
}

/// A (chat, message) pair: provenance is message-granular.
fn all_provenance_points(value: &Json) -> bool {
	value.as_arr().is_some_and(|list| list.iter().all(|point| has_strings(point, &["chatId", "messageId"])))
}

fn is_graph_node(line: &Json) -> bool {
	has_strings(line, &["id", "name", "statement", "createdAt"]) && all_strings(&line["aliases"]) && all_provenance_points(&line["provenance"])
}

/// A chain is an argument, so it has at least one premise; whether its endpoints exist is the
/// derivation's concern.
fn is_graph_chain(line: &Json) -> bool {
	has_strings(line, &["id", "conclusion", "createdAt"]) && all_strings(&line["premises"]) && line["premises"].as_arr().is_some_and(|p| !p.is_empty()) && all_provenance_points(&line["provenance"])
}

/// A topic whose material is not one of the four is refused, which drops its whole snapshot.
fn is_topic(t: &Json) -> bool {
	let material_ok = t.get("material").is_none_or(|m| m.as_str().is_some_and(|m| TOPIC_MATERIALS.contains(&m)));
	has_strings(t, &["id", "name"]) && all_strings(&t["members"]) && material_ok
}

fn is_topic_snapshot(line: &Json) -> bool {
	has_strings(line, &["at"]) && line["topics"].as_arr().is_some_and(|list| list.iter().all(is_topic))
}

fn is_notes_source(value: &Json) -> bool {
	has_strings(value, &["id", "filePath", "importedAt"])
}

/// The family's stamped format version; None when there is no sidecar or it is corrupt. One that
/// cannot be read is an error, because it may hold a newer build's stamp.
fn stamped_version(file: &Path, cache: &FileCache<PathBuf, Option<f64>>) -> Result<Option<f64>, String> {
	let version = |raw: String| parse(&raw).ok()?["version"].as_f64().filter(|v| v.is_finite() && v.fract() == 0.0);
	let stamp = cache.try_load(file, file, || fsx::text_if_there(file).map(|raw| raw.map(version)))?;
	Ok(stamp.flatten())
}

/// Err when the family was written by a newer build. Never writes.
fn check_graph_version(version: Option<f64>) -> Result<(), String> {
	match version {
		Some(v) if v > CURRENT_GRAPH_FORMAT_VERSION as f64 => Err(format!(
			"Graph data is stamped with format version {}, but this build understands only {CURRENT_GRAPH_FORMAT_VERSION}. This version of godspeed is older than your data. Update the app to open your graph.",
			js_number(v)
		)),
		_ => Ok(()),
	}
}

/// Writes the stamp with the family's first write; afterwards it does nothing.
fn ensure_graph_format(file: &Path, cache: &FileCache<PathBuf, Option<f64>>) -> Result<(), String> {
	if stamped_version(file, cache)?.is_some() {
		return Ok(());
	}
	let stamp = format!("{}\n", stringify_pretty(&json!({ "version": CURRENT_GRAPH_FORMAT_VERSION }), "\t"));
	cache.invalidate_after(file, || fsx::write_text_atomic(file, &stamp).map_err(|err| fsx::node_error_message(&err, "open", file)))
}

fn write_source_map(files: &GraphFiles, map: Obj, cache: &FileCache<PathBuf, Option<f64>>) -> Result<(), String> {
	ensure_graph_format(&files.format, cache)?;
	fsx::write_json_atomic(&files.sources, &Json::Obj(map))
}

#[cfg(test)]
mod tests {
	use gs_core::graph::graph_deletion::{ChatDeleteMode, delete_chat_traces};

	use super::*;

	#[test]
	fn lines_are_checked_against_their_ledger() {
		let node = parse(r#"{"id":"n","name":"a","statement":"s","aliases":["x"],"createdAt":"t","provenance":[{"chatId":"c","messageId":"m"}]}"#).unwrap();
		assert!(Ledger::Nodes.is_valid(&node));
		assert!(!Ledger::Nodes.is_valid(&parse(r#"{"id":"n","name":"a","statement":"s","aliases":[1],"createdAt":"t","provenance":[]}"#).unwrap()));
		assert!(!Ledger::Nodes.is_valid(&parse(r#"{"id":"n","name":"a","statement":"s","aliases":[],"createdAt":"t","provenance":[{"chatId":"c"}]}"#).unwrap()));
		let chain = r#"{"id":"c","premises":["a"],"conclusion":"b","provenance":[],"createdAt":"t"}"#;
		assert!(Ledger::Chains.is_valid(&parse(chain).unwrap()));
		assert!(!Ledger::Chains.is_valid(&parse(&chain.replace(r#"["a"]"#, "[]")).unwrap()));
		assert!(Ledger::Coverage.is_valid(&parse(r#"{"chatId":"c","fp":"f","tokens":0,"foldedAt":"t"}"#).unwrap()));
		assert!(!Ledger::Coverage.is_valid(&parse(r#"{"chatId":"c","fp":"f","tokens":"1","foldedAt":"t"}"#).unwrap()));
		assert!(Ledger::Topics.is_valid(&parse(r#"{"at":"t","topics":[{"id":"i","name":"n","members":[]}]}"#).unwrap()));
		assert!(!Ledger::Topics.is_valid(&parse(r#"{"at":"t","topics":[{"id":"i","name":"n"}]}"#).unwrap()));
		assert!(Ledger::Topics.is_valid(&parse(r#"{"at":"t","topics":[{"id":"i","name":"n","members":[],"material":"proof"}]}"#).unwrap()));
		for material in [r#""Proof""#, r#""essay""#, "null", "1"] {
			let line = format!(r#"{{"at":"t","topics":[{{"id":"i","name":"n","members":[],"material":{material}}}]}}"#);
			assert!(!Ledger::Topics.is_valid(&parse(&line).unwrap()), "{material}");
		}
		assert!(!Ledger::Checkpoints.is_valid(&Json::Null));
	}

	#[test]
	fn a_record_added_after_a_half_written_line_is_kept() {
		let dir = std::env::temp_dir().join(format!("gs-graph-half-line-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		let store = GraphStores::new(&paths, &Locks::new());
		let node = |id: &str| json!({ "id": id, "name": "a", "statement": "s", "aliases": [], "createdAt": "t", "provenance": [] });
		store.append(None, Ledger::Nodes, &node("n1")).unwrap();
		let file = paths.graph.join("nodes.jsonl");
		let whole = std::fs::read_to_string(&file).unwrap();
		gs_base::fsx::write_atomic(&file, format!("{whole}{}", &whole[..20]).as_bytes(), None).unwrap();
		store.append(None, Ledger::Nodes, &node("n2")).unwrap();
		store.append(None, Ledger::Nodes, &node("n3")).unwrap();
		let ids: Vec<String> = store.read(None, Ledger::Nodes).unwrap().iter().map(|n| n["id"].str_or_empty().to_owned()).collect();
		assert_eq!(ids, ["n1", "n2", "n3"]);
		assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 4, "no blank line is added");
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn a_delete_cut_short_at_the_facts_leaves_the_lesson_counted_as_not_read() {
		let dir = std::env::temp_dir().join(format!("gs-graph-cut-short-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		let store = GraphStores::new(&paths, &Locks::new());
		let from_chat = json!([{ "chatId": "c1", "messageId": "m1" }]);
		store.append(None, Ledger::Nodes, &json!({ "id": "n1", "name": "a", "statement": "s", "aliases": [], "createdAt": "t", "provenance": from_chat })).unwrap();
		store.append(None, Ledger::Coverage, &json!({ "chatId": "c1", "fp": "f", "tokens": 7, "foldedAt": "t" })).unwrap();
		store.append(None, Ledger::Checkpoints, &json!({ "chatId": "c1", "foldedAt": "t" })).unwrap();
		let nodes = paths.graph.join("nodes.jsonl");
		let failed = store.apply(None, |ledgers| {
			let plan = delete_chat_traces(ledgers, "c1", ChatDeleteMode::DeleteNodes);
			// A folder that holds something takes the ledger's place, so nothing can be renamed over it.
			std::fs::remove_file(&nodes).unwrap();
			std::fs::create_dir_all(nodes.join("held")).unwrap();
			Ok(plan)
		});
		assert!(failed.is_err(), "the facts could not be written, and nobody was told");
		assert!(store.read(None, Ledger::Coverage).unwrap().is_empty(), "the lesson still counts as read, so its facts are never read again");
		assert!(store.read(None, Ledger::Checkpoints).unwrap().is_empty());
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn a_space_holds_facts_until_its_last_one_is_deleted_and_where_they_cannot_be_read() {
		let dir = std::env::temp_dir().join(format!("gs-graph-holds-facts-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		let store = GraphStores::new(&paths, &Locks::new());
		let space = "spc_0a1b2c3d";
		assert!(!store.holds_facts(space), "a space with no graph");
		let node = json!({ "id": "n1", "name": "a", "statement": "s", "aliases": [], "createdAt": "t", "provenance": [] });
		store.append(Some(space), Ledger::Nodes, &node).unwrap();
		assert!(store.holds_facts(space));
		store.apply(Some(space), |_| Ok(((), GraphDelta { rewrite_nodes: Some(Vec::new()), ..GraphDelta::default() }))).unwrap();
		assert!(!store.holds_facts(space), "the ledger its last fact left still counts");
		let format = paths.spaces.join(space).join("graph").join("format.json");
		gs_base::fsx::write_atomic(&format, format!("{{\"version\":{}}}", CURRENT_GRAPH_FORMAT_VERSION + 1000).as_bytes(), None).unwrap();
		assert!(store.holds_facts(space), "a newer build's graph");
		assert!(store.holds_facts("../space"));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn layout_positions_round_trip_per_scope_and_clear() {
		let dir = std::env::temp_dir().join(format!("gs-graph-layout-store-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		let paths = Paths::new(dir.clone(), dir.join("godspeed"), dir.join("tmp"), dir.join("res"));
		let store = GraphStores::new(&paths, &Locks::new());

		assert!(store.read_layout(None).unwrap().is_empty());
		assert!(store.read_layout(Some("spc_a")).unwrap().is_empty());

		let mut pos_no_space = HashMap::new();
		pos_no_space.insert("t_1".to_owned(), [0.25, 0.75]);
		pos_no_space.insert("t_2".to_owned(), [0.8, 0.2]);
		store.write_layout(None, &pos_no_space).unwrap();

		let mut pos_space = HashMap::new();
		pos_space.insert("t_a".to_owned(), [0.5, 0.5]);
		store.write_layout(Some("spc_a"), &pos_space).unwrap();

		assert!(paths.graph.join("layout.json").exists());
		assert!(paths.spaces.join("spc_a").join("graph").join("layout.json").exists());

		let loaded_none = store.read_layout(None).unwrap();
		assert_eq!(loaded_none.len(), 2);
		assert!((loaded_none["t_1"][0] - 0.25).abs() < 1e-5);
		assert!((loaded_none["t_1"][1] - 0.75).abs() < 1e-5);

		let loaded_space = store.read_layout(Some("spc_a")).unwrap();
		assert_eq!(loaded_space.len(), 1);
		assert!((loaded_space["t_a"][0] - 0.5).abs() < 1e-5);

		store.clear_layout(Some("spc_a")).unwrap();
		assert!(!paths.spaces.join("spc_a").join("graph").join("layout.json").exists());
		assert!(store.read_layout(Some("spc_a")).unwrap().is_empty());
		// Clearing one scope leaves the other untouched.
		assert_eq!(store.read_layout(None).unwrap().len(), 2);

		let _ = std::fs::remove_dir_all(&dir);
	}
}
