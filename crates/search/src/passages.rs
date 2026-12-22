//! A space's passage table: indexing and dropping files, search_space_files and read_passage
//! (the space-file half of the search index).

use std::collections::HashMap;
use std::sync::Arc;

use gs_base::text;
use gs_json::{Json, Obj};

use crate::chunks::{chunk_file, range_span};
use crate::index::{PassageRef, Search, field, hash_of};
use crate::passage_search::search_passages;
use crate::table::Table;

/// Most characters read_passage returns.
const READ_LIMIT_CHARS: usize = 6000;

/// A space file's id to its name, from the space record's `files`; a file without a name shows its
/// id, like the TS's `?? fileId`.
pub(crate) fn file_names(files: &[Json]) -> HashMap<&str, &str> {
	files.iter().filter_map(|f| Some((field(f, "id"), f["name"].as_str()?))).collect()
}

/// `row.from` / `row.to` compared like JS: null (a NaN written to JSON) reads as 0.
fn place(row: &Json, key: &str) -> f64 {
	match &row[key] {
		Json::Num(n) => *n,
		Json::Null if row.get(key).is_some() => 0.0,
		_ => f64::NAN,
	}
}

/// The rows `at` names, by index: an exact range label wins (so "12:30–13:40" opens only that
/// passage and not the next one starting at 13:40), else every row the span touches with each
/// passage's start floored to whole seconds to match its rounded label.
fn picked(rows: &[Arc<Json>], at: &PassageRef) -> Vec<usize> {
	match at {
		PassageRef::Passage(id) => (0..rows.len()).filter(|&i| field(&rows[i], "id") == id).collect(),
		PassageRef::Place { file_id, range } => {
			let in_file = |i: &usize| rows[*i]["fileId"] == Json::from(file_id.as_str());
			let exact: Vec<usize> = (0..rows.len()).filter(in_file).filter(|&i| rows[i]["range"] == Json::from(range.as_str())).collect();
			if !exact.is_empty() {
				return exact;
			}
			match range_span(range) {
				Some((from, to)) => (0..rows.len()).filter(in_file).filter(|&i| place(&rows[i], "from").floor() <= to && from <= place(&rows[i], "to")).collect(),
				None => Vec::new(),
			}
		}
	}
}

/// Where the rows at `picked` (never empty) are: "p. 2", or "p. 2 to p. 5".
fn span_label(rows: &[Arc<Json>], picked: &[usize]) -> String {
	let (first, last) = (field(&rows[picked[0]], "range"), field(&rows[picked[picked.len() - 1]], "range"));
	if first == last { first.to_owned() } else { format!("{first} to {last}") }
}

/// A file's passage ids across versions. A passage keeps its id while its place and its piece
/// number at that place stay the same, so an id the teacher holds still names the same page after a
/// page grows or shrinks; a new piece takes a number never used for the file.
struct PassageIds {
	old: HashMap<(String, usize), String>,
	pieces: HashMap<String, usize>,
	/// The highest number used so far (a table from before `idsUsed` numbered its rows 1 to n).
	used: usize,
}

impl PassageIds {
	fn of(table: &Table, file_id: &str) -> PassageIds {
		let mut ids = PassageIds { old: HashMap::new(), pieces: HashMap::new(), used: 0 };
		for row in table.rows.iter().filter(|r| r["fileId"] == Json::from(file_id)) {
			let key = ids.piece(field(row, "range"));
			ids.old.insert(key, field(row, "id").to_owned());
			ids.used += 1;
		}
		ids.pieces.clear();
		if let Some(used) = table.files.get(file_id).and_then(|f| f["idsUsed"].as_f64()) {
			ids.used = used as usize;
		}
		ids
	}

	/// The next piece at `range`: the range and its piece number there.
	fn piece(&mut self, range: &str) -> (String, usize) {
		let n = self.pieces.entry(range.to_owned()).or_default();
		*n += 1;
		(range.to_owned(), *n)
	}

	fn next(&mut self, file_id: &str, range: &str) -> String {
		let key = self.piece(range);
		self.old.remove(&key).unwrap_or_else(|| {
			self.used += 1;
			format!("{file_id}:{}", self.used)
		})
	}
}

impl Search {
	/// Drop a deleted space's tables from memory: nothing reads them again. Its writer locks stay,
	/// so an index run still in flight keeps its order.
	pub fn forget_space_search(&self, space_id: &str) {
		self.drop_cached(&self.passages_file(space_id));
		self.drop_cached(&self.facts_file(Some(space_id)));
	}

	/// True when this version of the file is in the space's index.
	pub fn is_file_indexed(&self, space_id: &str, file_id: &str, fp: &str) -> bool {
		self.read_table(&self.passages_file(space_id)).files.get(file_id).is_some_and(|f| f["fp"] == Json::from(fp))
	}

	/// True when the space's index holds the file's contents `fp`, however they were read: the version
	/// it records is the fingerprint, alone or with "+" and the reading it was made from.
	pub fn is_file_indexed_in_any_reading(&self, space_id: &str, file_id: &str, fp: &str) -> bool {
		let table = self.read_table(&self.passages_file(space_id));
		let recorded = table.files.get(file_id).and_then(|f| f["fp"].as_str());
		recorded.and_then(|recorded| recorded.strip_prefix(fp)).is_some_and(|reading| reading.is_empty() || reading.starts_with('+'))
	}

	/// Each indexed file's size ("98 pages", "52 min", "420 lines"), by file id.
	pub fn file_extents(&self, space_id: &str) -> Obj {
		self.read_table(&self.passages_file(space_id)).files.iter().map(|(id, f)| (id.clone(), f["extent"].clone())).collect()
	}

	/// Put one version of a space file in its space's index, replacing the old one. `text` is what
	/// search reads: a PDF's page-headed text, a caption file's raw cues, or plain text.
	/// `still_listed` runs after embedding on the blocking writer thread: None when the space no
	/// longer has the file (a file removed meanwhile, or its space deleted, is never put back),
	/// else a guard (the space lock) held over row replacement and any disk save so no removal or
	/// space deletion slips in between the check and the write.
	pub async fn index_space_file<G>(
		&self,
		space_id: &str,
		file_id: &str,
		name: &str,
		fp: &str,
		text: &str,
		still_listed: impl FnOnce() -> Option<G> + Send + 'static,
	) -> Result<(), String> {
		let at = self.passages_file(space_id);
		let turn = self.writer(&at).lock_owned().await;
		let old = self.read_table_async(&at).await?;
		if old.files.get(file_id).is_some_and(|f| f["fp"] == Json::from(fp)) {
			return Ok(());
		}
		let (owned_name, owned_text) = (name.to_owned(), text.to_owned());
		let (chunked, texts, hashes) = gs_base::tasks::spawn_blocking("search", move || {
			let chunked = chunk_file(&owned_name, &owned_text);
			let texts: Vec<String> = chunked.chunks.iter().map(|c| c.text.clone()).collect();
			let hashes: Vec<String> = texts.iter().map(|t| hash_of(t)).collect();
			(chunked, texts, hashes)
		})
		.await
		.map_err(|e| e.to_string())?;
		let vectors = self.with_vectors(&old, &hashes, &texts).await?;
		let mut files = old.files.clone();
		let mut ids = PassageIds::of(&old, file_id);
		let mut added_rows = Vec::with_capacity(chunked.chunks.len());
		for (chunk, hash) in chunked.chunks.into_iter().zip(hashes) {
			let mut row = Obj::new();
			row.insert("id", ids.next(file_id, &chunk.range));
			row.insert("fileId", file_id);
			row.insert("range", chunk.range);
			row.insert("from", chunk.from);
			row.insert("to", chunk.to);
			row.insert("text", chunk.text);
			row.insert("hash", hash);
			added_rows.push(Arc::new(Json::Obj(row)));
		}
		let mut entry = Obj::new();
		entry.insert("fp", fp);
		entry.insert("extent", chunked.extent);
		entry.insert("idsUsed", ids.used);
		files.insert(file_id, entry);
		drop(old);
		let kept_id = file_id.to_owned();
		self.rewrite_table_owned(
			at,
			turn,
			still_listed,
			move |r| r["fileId"] != Json::from(kept_id.as_str()),
			move |rows, all| {
				rows.extend(added_rows);
				all.extend(vectors);
				files
			},
		)
		.await
	}

	/// Take a removed file out of its space's index.
	pub async fn drop_space_file(&self, space_id: &str, file_id: &str) -> Result<(), String> {
		let at = self.passages_file(space_id);
		let turn = self.writer(&at).lock_owned().await;
		let old = self.read_table_async(&at).await?;
		if !old.files.get(file_id).is_some_and(Json::truthy) {
			return Ok(());
		}
		let mut files = old.files.clone();
		drop(old);
		files.remove(file_id);
		let dropped = file_id.to_owned();
		self.rewrite_table_owned(at, turn, || Some(()), move |r| r["fileId"] != Json::from(dropped.as_str()), move |_, _| files).await
	}

	/// The best passages for a query, as compact lines (id, file, place, snippet), and their stored
	/// rows. `files` is the space record's file list. Falls back to keyword and file-name search
	/// with a one-line note when the embedding model fails.
	pub async fn search_space_files(&self, space_id: &str, files: &[Json], query: &str, limit: usize) -> Result<(String, Vec<Json>), String> {
		let table = self.read_table_async(&self.passages_file(space_id)).await?;
		if table.rows.is_empty() {
			return Ok(("No space files are indexed for search yet (files are indexed once their text is read).".to_owned(), Vec::new()));
		}
		let query_vector = match self.embed(&[query.to_owned()], true).await {
			Ok(vector) => Some(vector),
			Err(err) => {
				eprintln!("[search] embedding query failed, falling back to keyword search: {err}");
				None
			}
		};
		let (files, query) = (files.to_vec(), query.to_owned());
		gs_base::tasks::spawn_blocking("search", move || search_passages(&table, &files, &query, query_vector.as_deref(), limit))
			.await
			.map_err(|e| e.to_string())?
	}

	/// The stored passages a reference names: the one passage of an id, or every passage of a
	/// file that covers a place. Empty when there is none.
	pub fn passages_at(&self, space_id: &str, at: &PassageRef) -> Vec<Json> {
		let table = self.read_table(&self.passages_file(space_id));
		picked(&table.rows, at).into_iter().map(|i| Json::clone(&table.rows[i])).collect()
	}

	/// A passage's text, or, opened by file and place, every passage that place or range of places
	/// covers, as many as the read limit takes; with the file, the place and the ids of the
	/// neighbours.
	pub fn read_passage(&self, space_id: &str, files: &[Json], at: &PassageRef) -> String {
		let table = self.read_table(&self.passages_file(space_id));
		let rows = &table.rows;
		let picked = picked(rows, at);
		if picked.is_empty() {
			return match at {
				PassageRef::Passage(id) => format!("No passage \"{id}\". Ids come from search_space_files."),
				PassageRef::Place { file_id, range } => {
					let all: Vec<&Arc<Json>> = rows.iter().filter(|r| r["fileId"] == Json::from(file_id.as_str())).collect();
					match (all.first(), all.last()) {
						(Some(first), Some(last)) => format!("No passage of file \"{file_id}\" at \"{range}\". Its passages run from \"{}\" to \"{}\".", field(first, "range"), field(last, "range")),
						_ => format!("No passage of file \"{file_id}\": it is not indexed. A file id is the part of a passage id before the \":\" (or from read_space with files: true)."),
					}
				}
			};
		}
		// Whole passages up to the limit, and the first one in any case.
		let mut size = 0;
		let fits = picked.iter().take_while(|&&i| {
			size += text::len16(field(&rows[i], "text")) + 1;
			size <= READ_LIMIT_CHARS
		});
		let (shown, left) = picked.split_at(fits.count().max(1));
		let head = &rows[shown[0]];
		let in_file: Vec<usize> = (0..rows.len()).filter(|&i| rows[i]["fileId"] == head["fileId"]).collect();
		let first = in_file.iter().position(|&i| i == shown[0]).unwrap_or(0);
		let last = in_file.iter().position(|&i| i == shown[shown.len() - 1]).unwrap_or(0);
		let prev = first.checked_sub(1).map(|k| field(&rows[in_file[k]], "id")).filter(|id| !id.is_empty());
		let next = in_file.get(last + 1).map(|&i| field(&rows[i], "id")).filter(|id| !id.is_empty());
		let file_id = field(head, "fileId");
		let name = file_names(files).get(file_id).copied().unwrap_or(file_id).to_owned();
		// Text from more than one place says where each part is from, so a source mark can name it.
		let places = span_label(rows, shown);
		let several = places != field(head, "range");
		let part = |&i: &usize| {
			let text = field(&rows[i], "text");
			if several { format!("[{} · {}]\n{text}", field(&rows[i], "id"), field(&rows[i], "range")) } else { text.to_owned() }
		};
		let mut body = shown.iter().map(part).collect::<Vec<_>>().join("\n");
		if shown.len() == 1 && text::len16(&body) > READ_LIMIT_CHARS {
			body = format!("{}\n[cut at {READ_LIMIT_CHARS} characters]", text::slice16(&body, 0, Some(READ_LIMIT_CHARS as i64)));
		}
		if let Some(&unread) = left.first() {
			body = format!("{body}\n[Stopped at {READ_LIMIT_CHARS} characters after {}; {} not shown. Read on: read_passage with passage_id \"{}\".]", field(&rows[shown[shown.len() - 1]], "range"), span_label(rows, left), field(&rows[unread], "id"));
		}
		let ids = if shown.len() == 1 { field(head, "id").to_owned() } else { format!("{} to {}", field(head, "id"), field(&rows[shown[shown.len() - 1]], "id")) };
		let steps = [prev.map_or("first passage of the file".to_owned(), |p| format!("previous: {p}")), next.map_or("last passage of the file".to_owned(), |n| format!("next: {n}"))].join(" · ");
		format!("{name} · {places} · {ids}\n({steps})\n\n{body}")
	}
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use gs_base::config::Paths;
	use gs_json::{json, stringify};

	use super::*;
	use crate::embed::DIMS;
	use crate::table;

	const SPACE: &str = "cls_test";

	/// A Search on a temp folder with no model: every vector these tests need is already stored.
	fn search(tag: &str) -> (Search, PathBuf) {
		let dir = std::env::temp_dir().join(format!("gs-search-passages-{tag}-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		(Search::new(&Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), PathBuf::from("/nowhere"))), dir)
	}

	fn notes() -> String {
		(1..=40).map(|i| format!("line {i} {}", "x".repeat(90))).collect::<Vec<_>>().join("\n")
	}

	/// The table indexSpaceFile would have written for `notes()` as file f_a, version "v1", with
	/// row r's vector all r.
	fn seed(s: &Search) {
		let chunked = chunk_file("a.txt", &notes());
		let rows = chunked
			.chunks
			.iter()
			.enumerate()
			.map(|(n, c)| Arc::new(json!({ "id": format!("f_a:{}", n + 1), "fileId": "f_a", "range": c.range, "from": c.from, "to": c.to, "text": c.text, "hash": hash_of(&c.text) })))
			.collect::<Vec<_>>();
		let vectors = (0..rows.len()).flat_map(|r| vec![r as f32; DIMS]).collect();
		let mut files = Obj::new();
		files.insert("f_a", json!({ "fp": "v1", "extent": chunked.extent }));
		table::save(&s.passages_file(SPACE), &Table::new(rows, vectors, files)).unwrap();
	}

	fn stored(s: &Search) -> Json {
		gs_json::parse(&std::fs::read_to_string(s.passages_file(SPACE).with_extension("json")).unwrap()).unwrap()
	}

	#[tokio::test]
	async fn a_new_version_with_the_same_text_reuses_its_vectors() {
		let (s, dir) = search("reuse");
		seed(&s);
		assert!(s.is_file_indexed(SPACE, "f_a", "v1"));
		assert_eq!(stringify(&Json::Obj(s.file_extents(SPACE))), r#"{"f_a":"40 lines"}"#);
		s.index_space_file(SPACE, "f_a", "a.txt", "v1", "ignored: this version is indexed", || -> Option<()> { panic!("not re-indexed") }).await.unwrap();
		s.index_space_file(SPACE, "f_a", "a.txt", "v2", &notes(), || Some(())).await.unwrap();
		assert!(s.is_file_indexed(SPACE, "f_a", "v2"));
		assert_eq!(stored(&s)["files"], json!({ "f_a": { "fp": "v2", "extent": "40 lines", "idsUsed": 3 } }));
		let f32 = std::fs::read(s.passages_file(SPACE).with_extension("f32")).unwrap();
		assert_eq!(f32[DIMS * 4..DIMS * 4 + 4], 1f32.to_le_bytes());
		std::fs::remove_dir_all(dir).unwrap();
	}

	fn pdf_text(page_two: &str) -> String {
		format!("--- Page 1 ---\nOne.\n--- Page 2 ---\n{page_two}\n--- Page 3 ---\nThree.")
	}

	#[tokio::test]
	async fn a_passage_keeps_its_id_when_its_page_grows_or_shrinks() {
		let (s, dir) = search("ids");
		let long = (1..=30).map(|i| format!("Line {i} of a long page {}", "y".repeat(60))).collect::<Vec<_>>().join("\n");
		let (short, grown) = (pdf_text("Two."), pdf_text(&long));
		// Every text the versions make already has a vector (another file's), so nothing is embedded.
		let texts: Vec<String> = [&short, &grown].iter().flat_map(|t| chunk_file("a.pdf", t).chunks).map(|c| c.text).collect();
		let rows: Vec<Arc<Json>> = texts.iter().enumerate().map(|(n, t)| Arc::new(json!({ "id": format!("f_z:{}", n + 1), "fileId": "f_z", "range": "p. 1", "from": 1, "to": 1, "text": t, "hash": hash_of(t) }))).collect();
		let vectors = vec![0f32; rows.len() * DIMS];
		table::save(&s.passages_file(SPACE), &Table::new(rows, vectors, Obj::new())).unwrap();
		let ids = |s: &Search| s.read_table(&s.passages_file(SPACE)).rows.iter().filter(|r| r["fileId"] == json!("f_a")).map(|r| format!("{} {}", field(r, "id"), field(r, "range"))).collect::<Vec<_>>();
		s.index_space_file(SPACE, "f_a", "a.pdf", "v1", &short, || Some(())).await.unwrap();
		assert_eq!(ids(&s), ["f_a:1 p. 1", "f_a:2 p. 2", "f_a:3 p. 3"]);
		s.index_space_file(SPACE, "f_a", "a.pdf", "v2", &grown, || Some(())).await.unwrap();
		assert_eq!(ids(&s), ["f_a:1 p. 1", "f_a:2 p. 2", "f_a:4 p. 2", "f_a:3 p. 3"]);
		s.index_space_file(SPACE, "f_a", "a.pdf", "v3", &short, || Some(())).await.unwrap();
		assert_eq!(ids(&s), ["f_a:1 p. 1", "f_a:2 p. 2", "f_a:3 p. 3"]);
		// A number once used is never given to another piece.
		s.index_space_file(SPACE, "f_a", "a.pdf", "v4", &grown, || Some(())).await.unwrap();
		assert_eq!(ids(&s), ["f_a:1 p. 1", "f_a:2 p. 2", "f_a:5 p. 2", "f_a:3 p. 3"]);
		assert_eq!(stored(&s)["files"]["f_a"]["idsUsed"], json!(5));
		// Neighbours go by place, not by number.
		assert!(s.read_passage(SPACE, &[], &PassageRef::Passage("f_a:5".into())).contains("(previous: f_a:2 · next: f_a:3)"));
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn a_table_a_search_still_holds_is_left_as_it_was() {
		let (s, dir) = search("held");
		seed(&s);
		let held = s.read_table(&s.passages_file(SPACE));
		s.drop_space_file(SPACE, "f_a").await.unwrap();
		assert_eq!((held.rows.len(), held.vectors.len()), (3, 3 * DIMS));
		assert!(s.read_table(&s.passages_file(SPACE)).rows.is_empty());
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn a_read_while_a_table_is_rewritten_sees_a_whole_table() {
		let (s, dir) = search("swap");
		let s = Arc::new(s);
		seed(&s);
		let at = s.passages_file(SPACE);
		drop(s.read_table(&at));
		let turn = s.writer(&at).lock_owned().await;
		let (reader, reader_at) = (s.clone(), at.clone());
		s.rewrite_table_owned(
			at.clone(),
			turn,
			|| Some(()),
			|r| field(r, "id") != "f_a:3",
			move |_, _| {
				let between = reader.read_table(&reader_at);
				assert_eq!((between.rows.len(), between.vectors.len(), between.vector(2)[0]), (3, 3 * DIMS, 2.0));
				Obj::new()
			},
		)
		.await
		.unwrap();
		let after = s.read_table(&at);
		assert_eq!((after.rows.len(), after.vector(1)[0]), (2, 1.0));
		let stored = table::load(&at);
		assert_eq!((stored.rows, stored.vectors), (after.rows.clone(), after.vectors.clone()));
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_failed_save_leaves_the_old_table_for_the_next_read() {
		use std::os::unix::fs::PermissionsExt;
		let (s, dir) = search("failed");
		seed(&s);
		let at = s.passages_file(SPACE);
		let folder = at.parent().unwrap().to_owned();
		std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
		let turn = s.writer(&at).lock_owned().await;
		let failed = s
			.rewrite_table_owned(
				at.clone(),
				turn,
				|| Some(()),
				|_| true,
				|rows, vectors| {
					rows.truncate(1);
					vectors.truncate(DIMS);
					Obj::new()
				},
			)
			.await;
		std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert!(failed.is_err());
		let back = s.read_table(&at);
		assert_eq!((back.rows.len(), back.vectors.len(), back.files.len()), (3, 3 * DIMS, 1));
		assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn still_listed_guard_stays_held_through_disk_save() {
		use std::rc::Rc;
		use std::sync::atomic::{AtomicBool, Ordering};
		struct CheckSavedOnDrop {
			_not_send: Rc<()>,
			path: PathBuf,
			saw_v2: Arc<AtomicBool>,
		}
		impl Drop for CheckSavedOnDrop {
			fn drop(&mut self) {
				let ok = std::fs::read_to_string(&self.path).ok().is_some_and(|text| text.contains(r#""fp":"v2""#));
				self.saw_v2.store(ok, Ordering::SeqCst);
			}
		}

		let (s, dir) = search("guard-save");
		seed(&s);
		let json_path = s.passages_file(SPACE).with_extension("json");
		let saw_v2 = Arc::new(AtomicBool::new(false));
		let saw_v2_check = saw_v2.clone();
		s.index_space_file(SPACE, "f_a", "a.txt", "v2", &notes(), move || {
			Some(CheckSavedOnDrop { _not_send: Rc::new(()), path: json_path, saw_v2: saw_v2_check })
		})
		.await
		.unwrap();
		assert!(saw_v2.load(Ordering::SeqCst), "still_listed guard must stay held until table::save writes v2 to disk");
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn cancelling_index_space_file_mid_write_keeps_writer_lock_held_until_save_finishes() {
		let (s, dir) = search("cancel-lock");
		let s = Arc::new(s);
		seed(&s);
		let at = s.passages_file(SPACE);
		let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
		let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

		let s_task = s.clone();
		let task = gs_base::tasks::spawn("search", async move {
			s_task
				.index_space_file(SPACE, "f_a", "a.txt", "v2", &notes(), move || {
					let _ = entered_tx.send(());
					let _ = release_rx.recv();
					Some(())
				})
				.await
		});

		// Wait until the blocking write closure holds `turn`, then cancel the awaiting task.
		entered_rx.await.unwrap();
		task.abort();
		assert!(task.await.unwrap_err().is_cancelled());

		// Because `turn` moved into `spawn_blocking`, writer(&at) stays locked while the save runs.
		let writer = s.writer(&at);
		assert!(writer.try_lock().is_err(), "writer lock must stay held until blocking save finishes");

		// Release the blocking save and verify it completes cleanly before another writer enters.
		release_tx.send(()).unwrap();
		let _after = writer.lock().await;
		assert!(s.is_file_indexed(SPACE, "f_a", "v2"));
		assert_eq!(stored(&s)["files"]["f_a"]["fp"], json!("v2"));
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn a_file_indexed_by_an_older_reading_still_counts_as_indexed() {
		let (s, dir) = search("readings");
		seed(&s);
		for recorded in ["fp1", "fp1+v3", "fp1+v4", "fp1+cues2"] {
			s.index_space_file(SPACE, "f_a", "a.txt", recorded, &notes(), || Some(())).await.unwrap();
			assert!(s.is_file_indexed_in_any_reading(SPACE, "f_a", "fp1"), "{recorded}");
			assert!(!s.is_file_indexed(SPACE, "f_a", "fp1+v5"), "the reading of now is still missing");
			assert!(!s.is_file_indexed_in_any_reading(SPACE, "f_a", "fp"), "{recorded} is of other contents");
			assert!(!s.is_file_indexed_in_any_reading(SPACE, "f_b", "fp1"));
		}
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn a_file_gone_while_embedding_is_not_put_back() {
		let (s, dir) = search("gone");
		seed(&s);
		s.index_space_file(SPACE, "f_a", "a.txt", "v2", &notes(), || None::<()>).await.unwrap();
		assert!(s.is_file_indexed(SPACE, "f_a", "v1"));
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn dropping_the_last_file_leaves_no_files_key() {
		let (s, dir) = search("drop");
		seed(&s);
		s.drop_space_file(SPACE, "f_missing").await.unwrap();
		s.drop_space_file(SPACE, "f_a").await.unwrap();
		assert_eq!(std::fs::read_to_string(s.passages_file(SPACE).with_extension("json")).unwrap(), r#"{"format":1,"model":"Snowflake/snowflake-arctic-embed-xs","rows":[]}"#);
		assert!(s.search_space_files(SPACE, &[], "x", 3).await.unwrap().0.starts_with("No space files are indexed"));
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[tokio::test]
	async fn read_passage_names_the_file_and_its_neighbours() {
		let (s, dir) = search("read");
		seed(&s);
		let files = [json!({ "id": "f_a", "name": "a.txt" })];
		let one = s.read_passage(SPACE, &files, &PassageRef::Passage("f_a:2".into()));
		assert!(one.starts_with("a.txt · lines 17–32 · f_a:2\n(previous: f_a:1 · next: f_a:3)\n\nline 17 "), "{one}");
		let first = s.read_passage(SPACE, &[], &PassageRef::Place { file_id: "f_a".into(), range: "lines 3".into() });
		assert!(first.starts_with("f_a · lines 1–16 · f_a:1\n(first passage of the file · next: f_a:2)"), "{first}");
		let nameless = s.read_passage(SPACE, &[json!({ "id": "f_a" })], &PassageRef::Passage("f_a:3".into()));
		assert!(nameless.starts_with("f_a · lines 33–40 · f_a:3\n(previous: f_a:2 · last passage of the file)"), "{nameless}");
		assert_eq!(s.read_passage(SPACE, &files, &PassageRef::Passage("f_a:9".into())), "No passage \"f_a:9\". Ids come from search_space_files.");
		assert_eq!(s.read_passage(SPACE, &files, &PassageRef::Place { file_id: "f_a".into(), range: "the end".into() }), "No passage of file \"f_a\" at \"the end\". Its passages run from \"lines 1–16\" to \"lines 33–40\".");
		assert!(s.read_passage(SPACE, &files, &PassageRef::Place { file_id: "f_b".into(), range: "1".into() }).ends_with("it is not indexed. A file id is the part of a passage id before the \":\" (or from read_space with files: true)."));
		s.forget_space_search(SPACE);
		assert!(s.is_file_indexed(SPACE, "f_a", "v1"));
		std::fs::remove_dir_all(dir).unwrap();
	}

	/// A PDF's passages as file f_p, one per page, each page `chars` long.
	fn pages(s: &Search, count: usize, chars: usize) {
		let rows: Vec<Arc<Json>> = (1..=count).map(|n| Arc::new(json!({ "id": format!("f_p:{n}"), "fileId": "f_p", "range": format!("p. {n}"), "from": n, "to": n, "text": format!("page {n} {}", "z".repeat(chars)), "hash": n.to_string() }))).collect();
		let vectors = vec![0f32; rows.len() * DIMS];
		table::save(&s.passages_file(SPACE), &Table::new(rows, vectors, Obj::new())).unwrap();
	}

	#[test]
	fn a_page_range_reads_every_page_it_names_and_says_where_each_is_from() {
		let (s, dir) = search("span");
		pages(&s, 5, 10);
		let read = |range: &str| s.read_passage(SPACE, &[], &PassageRef::Place { file_id: "f_p".into(), range: range.into() });
		let some = read("p. 2-4");
		assert!(some.starts_with("f_p · p. 2 to p. 4 · f_p:2 to f_p:4\n(previous: f_p:1 · next: f_p:5)\n\n[f_p:2 · p. 2]\npage 2 "), "{some}");
		assert!(some.contains("\n[f_p:4 · p. 4]\npage 4 ") && !some.contains("page 5 ") && !some.contains("Stopped"), "{some}");
		let one = read("p. 3");
		assert!(one.starts_with("f_p · p. 3 · f_p:3\n(previous: f_p:2 · next: f_p:4)\n\npage 3 "), "{one}");
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[test]
	fn a_long_range_stops_at_a_whole_page_and_says_how_to_read_on() {
		let (s, dir) = search("long");
		pages(&s, 6, 1500);
		let text = s.read_passage(SPACE, &[], &PassageRef::Place { file_id: "f_p".into(), range: "pages 1 to 6".into() });
		assert!(text.starts_with("f_p · p. 1 to p. 3 · f_p:1 to f_p:3\n(first passage of the file · next: f_p:4)"), "{text}");
		assert!(text.ends_with("z\n[Stopped at 6000 characters after p. 3; p. 4 to p. 6 not shown. Read on: read_passage with passage_id \"f_p:4\".]"), "{text}");
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[test]
	fn a_place_as_the_index_wrote_it_wins_over_its_span() {
		// A transcript label floors start seconds, so "0:00", "12:30", and "1:02:05" open passages starting at 0.4 s, 750.5 s, and 3725.9 s.
		let rows = [
			Arc::new(json!({ "id": "f_t:0", "fileId": "f_t", "range": "0:00–1:00", "from": 0.4, "to": 60 })),
			Arc::new(json!({ "id": "f_t:1", "fileId": "f_t", "range": "12:30–13:40", "from": 750.5, "to": 820 })),
			Arc::new(json!({ "id": "f_t:2", "fileId": "f_t", "range": "13:40–15:00", "from": 820, "to": 900 })),
			Arc::new(json!({ "id": "f_t:3", "fileId": "f_t", "range": "1:02:05–1:03:10", "from": 3725.9, "to": 3790 })),
		];
		let place = |range: &str| picked(&rows, &PassageRef::Place { file_id: "f_t".into(), range: range.into() });
		assert_eq!(place("0:00"), [0]);
		assert_eq!(place("12:30–13:40"), [1]);
		assert_eq!(place("13:40"), [1, 2]);
		assert_eq!(place("12:30"), [1]);
		assert_eq!(place("12:29"), Vec::<usize>::new());
		assert_eq!(place("12:00-14:00"), [1, 2]);
		assert_eq!(place("1:02:05"), [3]);
		assert_eq!(place("1:02:04"), Vec::<usize>::new());
		assert_eq!(picked(&rows, &PassageRef::Passage("f_t:2".into())), [2]);
		assert_eq!(picked(&rows, &PassageRef::Place { file_id: "f_x".into(), range: "12:30–13:40".into() }), Vec::<usize>::new());
	}

	#[tokio::test]
	async fn keyword_path_fixture_dedups_searches_filenames_anchors_snippets_and_skips_videos() {
		let (s, dir) = search("quality");
		let dup_text = "Counting recurrence trees: T(n) = 2T(n/2) + n gives O(n log n) work across all levels.";
		let medium_text = format!("Short enough to show in full for recursion review: {}", "detail ".repeat(90));
		assert!((600..=800).contains(&medium_text.chars().count()));
		let long_text = format!(
			"There are several announcements at the top of the term notes before anything about exams. {} The final covers induction, recurrences, graphs, and counting in detail. {}",
			"general lecture background ".repeat(22),
			"additional office hours info ".repeat(22),
		);
		assert!(long_text.chars().count() > 800);
		let hw7_text = "Problem 1: Prove that every tree with n vertices has n - 1 edges. Problem 2: Solve the recurrence.";
		let rows = vec![
			Arc::new(json!({ "id": "f_slides:3", "fileId": "f_slides", "range": "p. 3", "from": 3, "to": 3, "text": dup_text, "hash": hash_of(dup_text) })),
			Arc::new(json!({ "id": "f_annot:3", "fileId": "f_annot", "range": "p. 3", "from": 3, "to": 3, "text": dup_text, "hash": hash_of(dup_text) })),
			Arc::new(json!({ "id": "f_med:1", "fileId": "f_med", "range": "p. 1", "from": 1, "to": 1, "text": medium_text, "hash": hash_of(&medium_text) })),
			Arc::new(json!({ "id": "f_long:1", "fileId": "f_long", "range": "p. 1", "from": 1, "to": 1, "text": long_text, "hash": hash_of(&long_text) })),
			Arc::new(json!({ "id": "f_hw7:1", "fileId": "f_hw7", "range": "p. 1", "from": 1, "to": 1, "text": hw7_text, "hash": hash_of(hw7_text) })),
		];
		let vectors = vec![0f32; rows.len() * DIMS];
		let mut indexed = Obj::new();
		for id in ["f_slides", "f_annot", "f_med", "f_long", "f_hw7"] {
			indexed.insert(id, json!({ "fp": "v1", "extent": "1 page" }));
		}
		table::save(&s.passages_file(SPACE), &Table::new(rows, vectors, indexed)).unwrap();
		let mut files = vec![
			json!({ "id": "f_slides", "name": "Lecture 4 (lecture slides).pdf", "status": "ready", "contentFp": "v1" }),
			json!({ "id": "f_annot", "name": "Lecture 4 (annotated lecture).pdf", "status": "ready", "contentFp": "v1" }),
			json!({ "id": "f_med", "name": "Recursion Summary.pdf", "status": "ready", "contentFp": "v1" }),
			json!({ "id": "f_long", "name": "Course Review.pdf", "status": "ready", "contentFp": "v1" }),
			json!({ "id": "f_hw7", "name": "HW7_F26.pdf", "status": "ready", "contentFp": "v1" }),
			json!({ "id": "f_vid", "name": "Lecture 4.mp4", "status": "ready" }),
			json!({ "id": "f_tex", "name": "HW7_F26.tex", "origin": "copied", "path": "f_tex/HW7_F26.tex", "pdfId": "f_hw7", "status": "ready", "contentFp": "" }),
		];

		// Deduplication, embedding-fallback note, and honest count excluding the video and paired .tex.
		let (dup_out, dup_hits) = s.search_space_files(SPACE, &files, "recurrence", 5).await.unwrap();
		assert!(dup_out.starts_with("(Search model unavailable; showing keyword matches only.)\n"), "{dup_out}");
		assert!(!dup_out.contains("not indexed yet"), "video and paired tex must not trigger not-indexed warning: {dup_out}");
		let dup_count = dup_hits.iter().filter(|r| field(r, "hash") == hash_of(dup_text)).count();
		assert_eq!(dup_count, 1, "duplicate lecture slides must collapse into one hit: {dup_out}");
		assert!(dup_out.contains("also in: Lecture 4 (annotated lecture).pdf · p. 3"), "{dup_out}");

		// Searchable file name when the name is absent from body text.
		let (hw_out, hw_hits) = s.search_space_files(SPACE, &files, "HW7", 5).await.unwrap();
		assert_eq!(hw_hits[0]["fileId"], json!("f_hw7"), "filename query must find HW7_F26.pdf: {hw_out}");
		assert!(hw_out.contains("HW7_F26.pdf · p. 1"), "{hw_out}");

		// Usable snippets: whole passage up to 800 chars; 600-char whole-word anchor past char 200.
		let (med_out, _) = s.search_space_files(SPACE, &files, "recursion", 3).await.unwrap();
		let med_line = med_out.lines().find(|l| l.starts_with("  Short enough")).expect("medium snippet line");
		assert!(!med_line.contains('…'), "passage under 800 chars must not be truncated: {med_line}");

		let (final_out, _) = s.search_space_files(SPACE, &files, "what is on the final", 3).await.unwrap();
		let final_line = final_out.lines().find(|l| l.contains("The final covers")).expect("final snippet line");
		assert!(final_line.starts_with("  …") && final_line.ends_with('…'), "long passage must be windowed around 'final': {final_line}");
		assert!(!final_line.contains("There are several announcements"), "must not anchor on 'the' inside 'there': {final_line}");
		let body_len = final_line.trim().trim_matches('…').chars().count();
		assert!((550..=600).contains(&body_len), "expected ~600-char window, got {body_len}: {final_line}");

		// A genuinely unindexed indexable file still reports the honest searchable count.
		files.push(json!({ "id": "f_pending", "name": "Lecture 5.pdf", "status": "pending" }));
		let (pending_out, _) = s.search_space_files(SPACE, &files, "HW7", 3).await.unwrap();
		assert!(pending_out.contains("(Searching 5 of the space's 6 searchable files; 1 is not indexed yet.)"), "{pending_out}");

		// An unindexed space returns the empty-index message even when unindexable videos exist.
		let (empty_s, empty_dir) = search("empty");
		let (empty_out, empty_hits) = empty_s.search_space_files(SPACE, &[json!({ "id": "f_vid", "name": "Lecture 1.mp4", "status": "ready" })], "anything", 5).await.unwrap();
		assert!(empty_hits.is_empty() && empty_out.starts_with("No space files are indexed"), "{empty_out}");
		let _ = std::fs::remove_dir_all(empty_dir);
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[test]
	fn places_compare_like_javascript() {
		let row = json!({ "from": null, "to": 3 });
		assert_eq!((place(&row, "from"), place(&row, "to")), (0.0, 3.0));
		assert!(place(&row, "missing").is_nan());
	}
}
