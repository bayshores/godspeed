//! Space passage search: hybrid or keyword-only ranking with searchable file names, duplicate
//! passage collapsing ("also in: ..."), honest indexable-file counts, and whole-word snippets.

use std::collections::{HashMap, HashSet};

use gs_core::contracts::space::{display_name, extension_of, is_recording_file, is_supported_space_file};
use gs_core::spaces::file_state::FileStatus;
use gs_core::spaces::tex_source::tex_output_for;
use gs_json::Json;

use crate::embed::DIMS;
use crate::fusion::{KEYWORD_WEIGHT, VECTOR_WEIGHT, fuse_rankings, vector_ranking};
use crate::index::{CANDIDATES, field, keywords_of};
use crate::keyword::{keyword_index, tokenize, without_marks};
use crate::passages::file_names;
use crate::snippet::{is_stop_word, snippet_of};
use crate::table::Table;

/// Slightly above `VECTOR_WEIGHT` so a direct file-name match ("HW7", "syllabus") beats an
/// unrelated vector-only hit while a strong vector + keyword content match still wins.
const FILENAME_WEIGHT: f64 = 1.1;
/// Only keep file-name matches within this share of the top file-name BM25 score, so a common
/// word like "Lecture" in "Lecture 3" does not pull in every other lecture file.
const FILENAME_SCORE_RATIO: f64 = 0.5;
/// Maximum alternate locations listed inline under "also in:".
const MAX_ALSO_IN: usize = 3;

#[derive(PartialEq, Eq, Hash)]
enum DedupKey {
	Text(String),
	Hash(String),
	Id(String),
}

fn dedup_key(row: &Json) -> DedupKey {
	let words: Vec<&str> = field(row, "text").split_whitespace().collect();
	if !words.is_empty() {
		return DedupKey::Text(words.join(" "));
	}
	let hash = field(row, "hash");
	if !hash.is_empty() { DedupKey::Hash(hash.to_owned()) } else { DedupKey::Id(field(row, "id").to_owned()) }
}

/// Whether a file not yet in `table.files` can actually be indexed into passages. Recordings
/// (unless already transcribed and indexed), `.tex` sources paired with a PDF, unsupported file
/// types, and settled `ready` files with an empty `contentFp` are skipped by the indexing pipeline. A
/// file that could not be read has no text to wait for.
fn is_indexable_file(file: &Json, files: &[Json]) -> bool {
	let name = field(file, "name");
	let ext = extension_of(name);
	if is_recording_file(name) || (!ext.is_empty() && !is_supported_space_file(name)) {
		return false;
	}
	if file["transcriptId"].truthy() || file["pdfId"].truthy() || tex_output_for(file, files).is_some() {
		return false;
	}
	if matches!(FileStatus::of(file), Some(FileStatus::NeedsWhisper | FileStatus::Failed)) {
		return false;
	}
	if FileStatus::of(file) == Some(FileStatus::Ready) && !file["contentFp"].truthy() {
		return false;
	}
	true
}

/// `(indexed, indexable)` counts across `files`. Already-indexed files always count in both so
/// `indexed <= indexable` even when a recording was transcribed and indexed.
fn index_counts(table: &Table, files: &[Json]) -> (usize, usize) {
	let mut indexed = 0;
	let mut indexable = 0;
	for file in files {
		if table.files.get(field(file, "id")).is_some_and(Json::truthy) {
			indexed += 1;
			indexable += 1;
		} else if is_indexable_file(file, files) {
			indexable += 1;
		}
	}
	(indexed, indexable)
}

/// Keeps ranked passage ids until `distinct_limit` unique passage texts have been seen, keeping
/// duplicates encountered along the way so RRF still scores every copy before final collapsing.
fn take_distinct_candidates<'a>(ids: impl IntoIterator<Item = &'a str>, by_id: &HashMap<&str, usize>, row_keys: &[DedupKey], distinct_limit: usize) -> Vec<String> {
	let mut out = Vec::new();
	let mut seen: HashSet<&DedupKey> = HashSet::new();
	for id in ids {
		let Some(&idx) = by_id.get(id) else { continue };
		let Some(key) = row_keys.get(idx) else { continue };
		if !seen.contains(key) {
			if seen.len() >= distinct_limit {
				break;
			}
			seen.insert(key);
		}
		out.push(id.to_owned());
	}
	out
}

/// Passage ids of files whose display name matches non-stop query terms, round-robined across
/// matching files with passages that already ranked in `preferred` placed ahead of document order.
fn filename_ranking(table: &Table, files: &[Json], query: &str, preferred: &[String], depth: usize) -> Result<Vec<String>, String> {
	let mut seen_terms = HashSet::new();
	let content_terms: Vec<String> = tokenize(&without_marks(query))
		.into_iter()
		.map(|t| t.to_lowercase())
		.filter(|w| !w.is_empty() && !is_stop_word(w) && seen_terms.insert(w.clone()))
		.collect();
	if content_terms.is_empty() || depth == 0 {
		return Ok(Vec::new());
	}
	let name_query = content_terms.join(" ");
	let mut rows_by_file: HashMap<&str, Vec<&str>> = HashMap::new();
	for row in &table.rows {
		let file_id = field(row, "fileId");
		let id = field(row, "id");
		if !file_id.is_empty() && !id.is_empty() {
			rows_by_file.entry(file_id).or_default().push(id);
		}
	}
	let mut seen_files = HashSet::new();
	let docs: Vec<(&str, String)> = files
		.iter()
		.filter_map(|f| {
			let id = field(f, "id");
			let name = f["name"].as_str()?;
			if id.is_empty() || name.is_empty() || !rows_by_file.contains_key(id) || !seen_files.insert(id) {
				return None;
			}
			Some((id, without_marks(&display_name(name))))
		})
		.collect();
	if docs.is_empty() {
		return Ok(Vec::new());
	}
	let index = keyword_index(docs.iter().map(|(id, name)| (*id, name.as_str())))?;
	let matched = index.search(&name_query);
	let Some(&(_, best_score)) = matched.first() else {
		return Ok(Vec::new());
	};
	let min_score = best_score * FILENAME_SCORE_RATIO;
	let pref_pos: HashMap<&str, usize> = preferred.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
	let mut queues: Vec<Vec<&str>> = matched
		.into_iter()
		.take_while(|&(_, score)| score >= min_score)
		.filter_map(|(file_id, _)| {
			let mut ids = rows_by_file.get(file_id)?.clone();
			ids.sort_by_key(|id| pref_pos.get(id).copied().unwrap_or(usize::MAX));
			Some(ids)
		})
		.collect();
	let mut out = Vec::new();
	let mut round = 0;
	while out.len() < depth {
		let mut added = false;
		for queue in &mut queues {
			if let Some(&id) = queue.get(round) {
				out.push(id.to_owned());
				added = true;
				if out.len() >= depth {
					break;
				}
			}
		}
		if !added {
			break;
		}
		round += 1;
	}
	Ok(out)
}

struct DeduplicatedHit {
	row_idx: usize,
	also_in: Vec<String>,
}

fn format_also_in(locations: &[String]) -> String {
	if locations.len() <= MAX_ALSO_IN {
		locations.join(", ")
	} else {
		format!("{}, +{} more", locations[..MAX_ALSO_IN].join(", "), locations.len() - MAX_ALSO_IN)
	}
}

fn duplicate_label(dup_file_id: &str, dup_name: &str, dup_range: &str, ambiguous: bool) -> String {
	let name = if ambiguous { format!("{dup_name} ({dup_file_id})") } else { dup_name.to_owned() };
	if dup_range.is_empty() { name } else { format!("{name} · {dup_range}") }
}

/// Collapses ranked candidates with the same passage text into at most `limit` distinct hits,
/// collecting every other copy of each kept passage across `table.rows` for `"also in:"`.
fn deduplicate_hits(table: &Table, names: &HashMap<&str, &str>, fused: &[String], by_id: &HashMap<&str, usize>, row_keys: &[DedupKey], limit: usize) -> Vec<DeduplicatedHit> {
	if limit == 0 {
		return Vec::new();
	}
	let mut chosen: Vec<usize> = Vec::new();
	let mut key_to_slot: HashMap<&DedupKey, usize> = HashMap::new();
	let mut extras: Vec<Vec<usize>> = Vec::new();
	for id in fused {
		let Some(&idx) = by_id.get(id.as_str()) else { continue };
		let Some(key) = row_keys.get(idx) else { continue };
		if let Some(&slot) = key_to_slot.get(key) {
			if idx != chosen[slot] && !extras[slot].contains(&idx) {
				extras[slot].push(idx);
			}
		} else if chosen.len() < limit {
			key_to_slot.insert(key, chosen.len());
			chosen.push(idx);
			extras.push(Vec::new());
		}
	}
	// Include any duplicate copies that fell outside the fused candidate window.
	for (idx, key) in row_keys.iter().enumerate() {
		if let Some(&slot) = key_to_slot.get(key)
			&& idx != chosen[slot]
			&& !extras[slot].contains(&idx)
		{
			extras[slot].push(idx);
		}
	}
	chosen
		.into_iter()
		.zip(extras)
		.map(|(row_idx, dup_indices)| {
			let primary = &table.rows[row_idx];
			let primary_file_id = field(primary, "fileId");
			let primary_name = names.get(primary_file_id).copied().unwrap_or(primary_file_id);
			let mut ids_by_name: HashMap<&str, HashSet<&str>> = HashMap::new();
			ids_by_name.entry(primary_name).or_default().insert(primary_file_id);
			for &dup_idx in &dup_indices {
				let dup_file_id = field(&table.rows[dup_idx], "fileId");
				let dup_name = names.get(dup_file_id).copied().unwrap_or(dup_file_id);
				ids_by_name.entry(dup_name).or_default().insert(dup_file_id);
			}
			let mut seen_places: HashSet<(&str, &str)> = HashSet::from([(primary_file_id, field(primary, "range"))]);
			let mut also_in = Vec::new();
			for dup_idx in dup_indices {
				let dup = &table.rows[dup_idx];
				let dup_file_id = field(dup, "fileId");
				let dup_range = field(dup, "range");
				if seen_places.insert((dup_file_id, dup_range)) {
					let dup_name = names.get(dup_file_id).copied().unwrap_or(dup_file_id);
					let ambiguous = ids_by_name.get(dup_name).is_some_and(|ids| ids.len() > 1);
					also_in.push(duplicate_label(dup_file_id, dup_name, dup_range, ambiguous));
				}
			}
			DeduplicatedHit { row_idx, also_in }
		})
		.collect()
}

/// Ranks, deduplicates and formats passages for `search_space_files`. When `query_vector` is None
/// (the embedding model was unavailable), runs on keywords and file names with a one-line note.
pub(crate) fn search_passages(table: &Table, files: &[Json], query: &str, query_vector: Option<&[f32]>, limit: usize) -> Result<(String, Vec<Json>), String> {
	let keywords = keywords_of(table, || table.rows.iter().map(|r| (field(r, "id").to_owned(), field(r, "text").to_owned())).collect())?;
	let by_id: HashMap<&str, usize> = table.rows.iter().enumerate().map(|(i, r)| (field(r, "id"), i)).collect();
	let row_keys: Vec<DedupKey> = table.rows.iter().map(|r| dedup_key(r)).collect();
	let depth = CANDIDATES.max(limit);
	let by_vector: Vec<String> = match query_vector {
		Some(qv) => {
			let ranked = vector_ranking(&[qv], &table.vectors, DIMS, table.rows.len());
			take_distinct_candidates(ranked.into_iter().filter_map(|i| table.rows.get(i)).map(|r| field(r, "id")), &by_id, &row_keys, depth)
		}
		None => Vec::new(),
	};
	let by_keyword = take_distinct_candidates(keywords.search(&without_marks(query)).into_iter().map(|(id, _)| id), &by_id, &row_keys, depth);
	let preferred = if query_vector.is_some() { fuse_rankings(&[(&by_vector, VECTOR_WEIGHT), (&by_keyword, KEYWORD_WEIGHT)]) } else { by_keyword.clone() };
	let by_filename = filename_ranking(table, files, query, &preferred, depth)?;
	let fused = if query_vector.is_some() {
		fuse_rankings(&[(&by_vector, VECTOR_WEIGHT), (&by_keyword, KEYWORD_WEIGHT), (&by_filename, FILENAME_WEIGHT)])
	} else {
		fuse_rankings(&[(&by_keyword, KEYWORD_WEIGHT), (&by_filename, FILENAME_WEIGHT)])
	};
	let names = file_names(files);
	let hits = deduplicate_hits(table, &names, &fused, &by_id, &row_keys, limit);
	let mut lines = Vec::new();
	if query_vector.is_none() {
		lines.push("(Search model unavailable; showing keyword matches only.)".to_owned());
	}
	let (indexed, indexable) = index_counts(table, files);
	if indexed < indexable {
		let rest = if indexable - indexed == 1 { "1 is not indexed yet." } else { "the others are not indexed yet." };
		lines.push(format!("(Searching {indexed} of the space's {indexable} searchable files; {rest})"));
	}
	if hits.is_empty() && limit > 0 {
		let message = if query_vector.is_none() {
			format!("No keyword matches among {} passages for \"{query}\". Try shorter or different exact keywords.", table.rows.len())
		} else {
			format!("No matching passages among {} passages for \"{query}\".", table.rows.len())
		};
		lines.push(message);
		return Ok((lines.join("\n"), Vec::new()));
	}
	lines.push(format!("Top {} of {} passages for \"{query}\":", hits.len(), table.rows.len()));
	let mut rows = Vec::with_capacity(hits.len());
	for hit in &hits {
		let p = &table.rows[hit.row_idx];
		let id = field(p, "id");
		let file_id = field(p, "fileId");
		let name = names.get(file_id).copied().unwrap_or(file_id);
		let base = format!("{id} · {name} · {}", field(p, "range"));
		let header = if hit.also_in.is_empty() { base } else { format!("{base} (also in: {})", format_also_in(&hit.also_in)) };
		lines.push(header);
		lines.push(format!("  {}", snippet_of(field(p, "text"), query, |w| keywords.doc_freq(w))));
		rows.push(Json::clone(p));
	}
	lines.push("Open one with read_passage.".to_owned());
	Ok((lines.join("\n"), rows))
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use gs_json::{Obj, json};

	use super::*;
	use crate::index::hash_of;

	fn row(id: &str, file_id: &str, range: &str, text: &str) -> Arc<Json> {
		Arc::new(json!({ "id": id, "fileId": file_id, "range": range, "from": 1, "to": 1, "text": text, "hash": hash_of(text) }))
	}

	fn table_of(rows: Vec<Arc<Json>>, indexed_ids: &[&str]) -> Table {
		let vectors = vec![0f32; rows.len() * DIMS];
		let mut files = Obj::new();
		for &id in indexed_ids {
			files.insert(id, json!({ "fp": "v1", "extent": "1 page" }));
		}
		Table::new(rows, vectors, files)
	}

	#[test]
	fn indexable_count_excludes_videos_paired_tex_and_unsupported_files() {
		let files = vec![
			json!({ "id": "f_pdf", "name": "Lecture 1.pdf", "origin": "linked", "path": "Lecture 1.pdf", "status": "ready", "contentFp": "a" }),
			json!({ "id": "f_tex", "name": "Lecture 1.tex", "origin": "linked", "path": "Lecture 1.tex", "status": "ready", "contentFp": "", "pdfId": "f_pdf" }),
			json!({ "id": "f_tex_auto", "name": "Notes.tex", "origin": "copied", "path": "f_tex_auto/Notes.tex", "status": "ready" }),
			json!({ "id": "f_notes_pdf", "name": "Notes.pdf", "origin": "copied", "path": "f_notes_pdf/Notes.pdf", "status": "ready", "contentFp": "b" }),
			json!({ "id": "f_mp4", "name": "Lecture 1.mp4", "status": "ready" }),
			json!({ "id": "f_mov", "name": "Recitation.mov", "status": "needs-whisper" }),
			json!({ "id": "f_png", "name": "diagram.png", "status": "ready" }),
			json!({ "id": "f_extless", "name": "Gradescope Snapshot", "status": "pending" }),
			json!({ "id": "f_standalone_tex", "name": "Standalone.tex", "origin": "copied", "path": "f_standalone_tex/Standalone.tex", "status": "pending" }),
			json!({ "id": "f_ready_no_fp", "name": "Legacy Settled.pdf", "status": "ready" }),
			json!({ "id": "f_ready_with_fp", "name": "Queued Reindex.pdf", "status": "ready", "contentFp": "d" }),
			json!({ "id": "f_transcribed_mp4", "name": "Transcribed.mp4", "status": "ready", "contentFp": "c" }),
			json!({ "id": "f_locked", "name": "Locked.pdf", "status": "failed", "contentFp": "e" }),
			json!({ "id": "f_facts_failed", "name": "Facts Failed.pdf", "status": "failed", "contentFp": "f" }),
		];
		let table = table_of(vec![row("f_pdf:1", "f_pdf", "p. 1", "hi")], &["f_pdf", "f_notes_pdf", "f_transcribed_mp4", "f_facts_failed"]);
		assert_eq!(index_counts(&table, &files), (4, 7), "a file whose text was indexed counts even when its facts failed");
		assert!(!is_indexable_file(&files[1], &files), "paired tex with pdfId");
		assert!(!is_indexable_file(&files[2], &files), "tex paired by tex_output_for");
		assert!(!is_indexable_file(&files[4], &files), "mp4 video");
		assert!(!is_indexable_file(&files[5], &files), "mov needs-whisper");
		assert!(!is_indexable_file(&files[6], &files), "unsupported png");
		assert!(is_indexable_file(&files[7], &files), "extensionless text file");
		assert!(is_indexable_file(&files[8], &files), "standalone tex");
		assert!(!is_indexable_file(&files[9], &files), "ready file missing contentFp");
		assert!(is_indexable_file(&files[10], &files), "ready file with contentFp awaits indexing");
		assert!(!is_indexable_file(&files[12], &files), "a file that could not be read");
	}

	#[test]
	fn deduplication_collapses_copies_and_caps_also_in_list() {
		let text = "Counting a pattern T(n) = T(n-1) + c gives linear work.";
		let rows = vec![
			row("f1:3", "f1", "p. 3", text),
			row("f2:3", "f2", "p. 3", "Counting a pattern\nT(n) = T(n-1) + c   gives linear work."),
			row("f3:3", "f3", "p. 3", text),
			row("f4:3", "f4", "p. 3", text),
			row("f5:3", "f5", "p. 3", text),
			row("f6:1", "f6", "p. 1", "A different passage about counting combinations."),
		];
		let files = vec![
			json!({ "id": "f1", "name": "Lec 4 (slides).pdf" }),
			json!({ "id": "f2", "name": "Lec 4 (annotated).pdf" }),
			json!({ "id": "f3", "name": "Lec 4 copy 1.pdf" }),
			json!({ "id": "f4", "name": "Lec 4 copy 2.pdf" }),
			json!({ "id": "f5", "name": "Lec 4 copy 3.pdf" }),
			json!({ "id": "f6", "name": "Lec 5.pdf" }),
		];
		let table = table_of(rows, &["f1", "f2", "f3", "f4", "f5", "f6"]);
		let (out, hits) = search_passages(&table, &files, "counting", None, 2).unwrap();
		assert_eq!(hits.len(), 2, "dedup frees the second slot for Lec 5: {out}");
		assert!(out.contains("(also in: Lec 4 (annotated).pdf · p. 3, Lec 4 copy 1.pdf · p. 3, Lec 4 copy 2.pdf · p. 3, +1 more)"), "{out}");
		assert!(out.contains("f6:1 · Lec 5.pdf · p. 1"), "{out}");

		// Two identical pieces from the same split page collapse without listing the same file and page as "also in:".
		let split_same = table_of(vec![row("f1:1", "f1", "p. 2", text), row("f1:2", "f1", "p. 2", text)], &["f1"]);
		let (split_out, split_hits) = search_passages(&split_same, &[json!({ "id": "f1", "name": "Lec 4.pdf" })], "counting", None, 5).unwrap();
		assert_eq!(split_hits.len(), 1);
		assert!(!split_out.contains("also in:"), "same file and page must not self-list: {split_out}");

		// A space where every single file is an identical copy collapses to 1 hit with all other copies listed.
		let all_dup_rows = vec![row("a:1", "a", "p. 1", text), row("b:1", "b", "p. 1", text), row("c:1", "c", "p. 1", text)];
		let all_dup_files = vec![json!({ "id": "a", "name": "Copy A.pdf" }), json!({ "id": "b", "name": "Copy B.pdf" }), json!({ "id": "c", "name": "Copy C.pdf" })];
		let all_dup_table = table_of(all_dup_rows, &["a", "b", "c"]);
		let (all_out, all_hits) = search_passages(&all_dup_table, &all_dup_files, "counting", None, 5).unwrap();
		assert_eq!(all_hits.len(), 1, "100% duplicate space collapses to one row: {all_out}");
		assert!(all_out.contains("Top 1 of 3 passages") && all_out.contains("also in: Copy B.pdf · p. 1, Copy C.pdf · p. 1"), "{all_out}");

		// Two distinct duplicate files that share a display name (different from primary) both disambiguate with file id.
		let shared_name_rows = vec![row("p1:3", "p1", "p. 3", text), row("d1:3", "d1", "p. 3", text), row("d2:3", "d2", "p. 3", text)];
		let shared_name_files = vec![
			json!({ "id": "p1", "name": "Lecture 4 (annotated).pdf" }),
			json!({ "id": "d1", "name": "Lecture 4.pdf" }),
			json!({ "id": "d2", "name": "Lecture 4.pdf" }),
		];
		let shared_table = table_of(shared_name_rows, &["p1", "d1", "d2"]);
		let (shared_out, _) = search_passages(&shared_table, &shared_name_files, "counting", None, 5).unwrap();
		assert!(shared_out.contains("(also in: Lecture 4.pdf (d1) · p. 3, Lecture 4.pdf (d2) · p. 3)"), "{shared_out}");
	}

	#[test]
	fn filename_search_finds_files_and_prefers_matching_page_for_compound_queries() {
		let rows = vec![
			row("f_hw:1", "f_hw", "p. 1", "Problem 1: Show that sets are countable."),
			row("f_hw:2", "f_hw", "p. 2", "Problem 2: Prove the bound by induction."),
			row("f_lec:1", "f_lec", "p. 1", "Today we review induction and base cases."),
			row("f_cpp:1", "f_cpp", "p. 1", "Templates and smart pointers."),
			row("f_bd:1", "f_bd", "p. 1", "Master theorem work per level."),
			row("f_n1:1", "f_n1", "p. 1", "Strong induction step from k to next."),
		];
		let files = vec![
			json!({ "id": "f_hw", "name": "HW7_F26.pdf" }),
			json!({ "id": "f_hw", "name": "HW7_F26.pdf" }),
			json!({ "id": "f_lec", "name": "Lecture 2.pdf" }),
			json!({ "id": "f_cpp", "name": "C++ Notes.pdf" }),
			json!({ "id": "f_bd", "name": "b^d_proof.pdf" }),
			json!({ "id": "f_n1", "name": "(n+1)_induction.pdf" }),
		];
		let table = table_of(rows, &["f_hw", "f_lec", "f_cpp", "f_bd", "f_n1"]);
		let (by_name, hits) = search_passages(&table, &files, "HW7", None, 5).unwrap();
		assert_eq!(hits[0]["id"], json!("f_hw:1"), "page 1 leads bare filename query: {by_name}");
		let (compound, hits) = search_passages(&table, &files, "HW7 induction", None, 5).unwrap();
		assert_eq!(hits[0]["id"], json!("f_hw:2"), "compound query prefers page matching body text: {compound}");
		for (query, want_file) in [("C++", "f_cpp"), ("b^d", "f_bd"), ("(n+1)", "f_n1")] {
			let (sym_out, sym_hits) = search_passages(&table, &files, query, None, 5).unwrap();
			assert_eq!(sym_hits[0]["fileId"], json!(want_file), "symbol filename query {query} must match: {sym_out}");
		}
	}

	#[test]
	fn a_file_name_with_separate_accents_is_found_by_the_typed_word() {
		let rows = vec![row("f1:1", "f1", "p. 1", "Templates and smart pointers."), row("f2:1", "f2", "p. 1", "Master theorem work per level.")];
		let files = vec![json!({ "id": "f1", "name": "Notes.pdf" }), json!({ "id": "f2", "name": "Re\u{301}sume\u{301}.pdf" })];
		let (out, hits) = search_passages(&table_of(rows, &["f1", "f2"]), &files, "r\u{e9}sum\u{e9}", None, 5).unwrap();
		assert_eq!(hits.first().map(|hit| &hit["id"]), Some(&json!("f2:1")), "{out}");
	}

	#[test]
	fn a_word_inside_markdown_marks_is_found_and_leads_its_snippet() {
		let long = format!("Pointers first. {} Then `malloc` with n=5 cells. {}", "background ".repeat(90), "closing ".repeat(90));
		let rows = vec![row("f1:1", "f1", "p. 1", &long), row("f2:1", "f2", "p. 1", "Pointers again.")];
		let files = vec![json!({ "id": "f1", "name": "Heap.md" }), json!({ "id": "f2", "name": "Stack.md" })];
		let table = table_of(rows, &["f1", "f2"]);
		for query in ["malloc", "`malloc`", "pointers malloc", "pointers n=5"] {
			let (out, hits) = search_passages(&table, &files, query, None, 5).unwrap();
			assert_eq!(hits[0]["id"], json!("f1:1"), "{query}: {out}");
			assert!(out.contains("`malloc` with n=5 cells"), "{query}: {out}");
		}
	}

	#[test]
	fn stop_word_only_query_works_in_keyword_fallback_and_hybrid_modes() {
		let rows = vec![row("f1:1", "f1", "p. 1", "What is on the board today for class.")];
		let files = vec![json!({ "id": "f1", "name": "What is on the syllabus.pdf" })];
		let table = table_of(rows, &["f1"]);
		let (kw_out, kw_hits) = search_passages(&table, &files, "what is on the", None, 5).unwrap();
		assert_eq!(kw_hits.len(), 1, "keyword fallback matches passage text: {kw_out}");
		let qvec = vec![0f32; DIMS];
		let (hyb_out, hyb_hits) = search_passages(&table, &files, "what is on the", Some(&qvec), 5).unwrap();
		assert_eq!(hyb_hits.len(), 1, "hybrid search handles stop-word-only query: {hyb_out}");
	}

	#[test]
	fn filename_match_still_wins_in_hybrid_search_over_60_vector_only_passages() {
		let mut rows = Vec::new();
		let mut vectors = Vec::new();
		let mut indexed = Obj::new();
		let mut files = Vec::new();
		for i in 0..60 {
			let fid = format!("f_bg_{i}");
			rows.push(row(&format!("{fid}:1"), &fid, "p. 1", &format!("Background lecture note number {i} on sorting.")));
			let mut v = vec![0f32; DIMS];
			v[0] = 1.0;
			vectors.extend(v);
			indexed.insert(&fid, json!({ "fp": "v1", "extent": "1 page" }));
			files.push(json!({ "id": fid, "name": format!("Lecture {i}.pdf") }));
		}
		// Target file's text has neither "HW7" nor a high cosine against the query vector.
		rows.push(row("f_hw7:1", "f_hw7", "p. 1", "Problem 1: Prove by induction that the sum holds."));
		let mut ortho = vec![0f32; DIMS];
		ortho[1] = 1.0;
		vectors.extend(ortho);
		indexed.insert("f_hw7", json!({ "fp": "v1", "extent": "1 page" }));
		files.push(json!({ "id": "f_hw7", "name": "HW7_F26.pdf" }));
		let table = Table::new(rows, vectors, indexed);
		let mut query_vec = vec![0f32; DIMS];
		query_vec[0] = 1.0;
		let (out, hits) = search_passages(&table, &files, "HW7", Some(&query_vec), 5).unwrap();
		assert_eq!(hits[0]["fileId"], json!("f_hw7"), "direct filename match must rank first even against 60 vector-only hits: {out}");
	}

	#[test]
	fn keyword_fallback_reports_no_matches_cleanly() {
		let table = table_of(vec![row("f1:1", "f1", "p. 1", "Alpha beta gamma.")], &["f1"]);
		let files = vec![json!({ "id": "f1", "name": "Notes.pdf" })];
		let (out, hits) = search_passages(&table, &files, "quantum", None, 5).unwrap();
		assert!(hits.is_empty());
		assert!(out.contains("Search model unavailable; showing keyword matches only."), "{out}");
		assert!(out.contains("No keyword matches among 1 passages for \"quantum\". Try shorter or different exact keywords."), "{out}");
		assert!(!out.contains("Open one with read_passage."), "{out}");

		// A hybrid search with empty hits (e.g. a truncated .f32 table) says "No matching passages", not "No keyword matches".
		let short_vectors = Table::new(vec![row("f1:1", "f1", "p. 1", "Alpha beta gamma.")], Vec::new(), Obj::new());
		let qvec = vec![0f32; DIMS];
		let (hyb_out, hyb_hits) = search_passages(&short_vectors, &files, "quantum", Some(&qvec), 5).unwrap();
		assert!(hyb_hits.is_empty());
		assert!(hyb_out.contains("No matching passages among 1 passages for \"quantum\"."), "{hyb_out}");
		assert!(!hyb_out.contains("No keyword matches"), "{hyb_out}");
	}
}
