//! Zero-token semantic file linking using already-stored passage and fact embeddings.
//!
//! Computes:
//! - `file_topics`: best matching Knowledge Graph topics for each indexed space file.
//! - `topic_files`: files linked to each Knowledge Graph topic (both extracted sources and locally
//!   matched searchable files).
//! - `related_files`: most semantically similar files in the same space (excluding companion
//!   versions that already pair together).

use std::collections::{HashMap, HashSet};

use gs_base::hash::sha256_text;

use crate::embed::DIMS;
use crate::fusion::dot;
use crate::index::{Search, field};
use crate::table::Table;

/// Maximum topics attached to a single file row.
const MAX_TOPICS_PER_FILE: usize = 3;
/// Maximum locally-matched files attached to a single Knowledge Graph topic.
const MAX_LOCAL_FILES_PER_TOPIC: usize = 6;
/// Maximum related files shown for a single file.
const MAX_RELATED_FILES: usize = 4;

/// Top-K passage/fact matches averaged for file-to-topic scoring so long multi-topic files match
/// each topic they actually cover without getting blurred by a document-wide mean.
const TOP_K_MATCHES: usize = 3;

/// Calibrated thresholds for `Snowflake/snowflake-arctic-embed-xs` (anisotropic baseline ~0.68-0.75)
/// while still working cleanly on orthogonal synthetic vectors (baseline ~0.0).
const TOPIC_MIN_FLOOR: f32 = 0.55;
const TOPIC_ANISOTROPIC_FLOOR: f32 = 0.80;
const TOPIC_ANISOTROPIC_MEDIAN: f32 = 0.60;
const TOPIC_MIN_LIFT: f32 = 0.08;
const TOPIC_MAX_DROP_FROM_BEST: f32 = 0.07;

const FILE_MIN_FLOOR: f32 = 0.65;
const FILE_ANISOTROPIC_FLOOR: f32 = 0.85;
const FILE_ANISOTROPIC_MEDIAN: f32 = 0.65;
const FILE_MIN_LIFT: f32 = 0.08;
const FILE_MAX_DROP_FROM_BEST: f32 = 0.08;

/// Minimal topic descriptor needed to match space files against Knowledge Graph topics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopicRef {
	pub id: String,
	pub name: String,
	pub fact_ids: Vec<String>,
}

/// One Knowledge Graph topic linked to a space file.
#[derive(Clone, Debug, PartialEq)]
pub struct TopicLink {
	pub topic_id: String,
	pub topic_name: String,
	pub score: f32,
	/// True when the file already contributed extracted facts to this topic.
	pub from_facts: bool,
}

/// One space file linked to a Knowledge Graph topic.
#[derive(Clone, Debug, PartialEq)]
pub struct TopicFileLink {
	pub file_id: String,
	pub score: f32,
	/// True when this file already contributed extracted facts to the topic.
	pub from_facts: bool,
}

/// One semantically related file in the same space.
#[derive(Clone, Debug, PartialEq)]
pub struct RelatedFile {
	pub file_id: String,
}

/// All zero-token semantic links for one space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceFileLinks {
	pub file_topics: HashMap<String, Vec<TopicLink>>,
	pub topic_files: HashMap<String, Vec<TopicFileLink>>,
	pub related_files: HashMap<String, Vec<RelatedFile>>,
}

/// Per-file metadata supplied by the caller so the linker skips already-paired companions and
/// recognizes files that already contributed extracted facts to a topic.
#[derive(Clone, Debug)]
pub struct LinkInputs<'a> {
	/// Known file ids -> companion identity key (from `gs_core::spaces::file_groups::companion_identity`).
	pub companion_keys: &'a HashMap<String, String>,
	/// file_id -> topic_ids where this file already has extracted graph facts.
	pub extracted_topics: &'a HashMap<String, HashSet<String>>,
	/// Active Knowledge Graph topics for the space.
	pub topics: &'a [TopicRef],
}

impl Search {
	/// Fingerprint of the space's cached passage and fact tables for link-cache invalidation.
	pub fn links_table_fingerprint(&self, space_id: &str) -> String {
		let passages = self.read_table(&self.passages_file(space_id));
		let facts = self.read_table(&self.facts_file(Some(space_id)));
		let mut parts: Vec<String> = passages
			.files
			.iter()
			.map(|(id, entry)| format!("pf:{id}:{}", entry["fp"].str_or_empty()))
			.collect();
		parts.sort();
		for row in &passages.rows {
			parts.push(format!("p:{}:{}", field(row, "id"), field(row, "hash")));
		}
		for row in &facts.rows {
			parts.push(format!("f:{}:{}", field(row, "id"), field(row, "hash")));
		}
		sha256_text(&parts.join("|"))[..16].to_owned()
	}

	/// Computes zero-token file-to-topic and file-to-file links from already-stored embedding tables.
	/// Pure vector math on cached tables (no ONNX runs, no AI calls).
	pub fn compute_space_links(&self, space_id: &str, inputs: &LinkInputs<'_>) -> SpaceFileLinks {
		let passages = self.read_table(&self.passages_file(space_id));
		let facts = self.read_table(&self.facts_file(Some(space_id)));
		compute_links_from_tables(&passages, &facts, DIMS, inputs)
	}
}

fn median_of(scores: &[f32]) -> f32 {
	if scores.is_empty() {
		return 0.0;
	}
	let mut sorted = scores.to_vec();
	sorted.sort_by(|a, b| a.total_cmp(b));
	sorted[sorted.len() / 2]
}

fn top_k_mean(values: &mut [f32], k: usize) -> f32 {
	if values.is_empty() {
		return 0.0;
	}
	values.sort_by(|a, b| b.total_cmp(a));
	let take = k.min(values.len());
	values[..take].iter().sum::<f32>() / take as f32
}

fn vec_at(table: &Table, dims: usize, row: usize) -> &[f32] {
	&table.vectors[row * dims..(row + 1) * dims]
}

struct TopicLinkMaps {
	by_file: HashMap<String, Vec<TopicLink>>,
	by_topic: HashMap<String, Vec<TopicFileLink>>,
}

/// Core pure computation over passage and fact vector tables (parameterized by `dims` for unit tests).
pub(crate) fn compute_links_from_tables(passages: &Table, facts: &Table, dims: usize, inputs: &LinkInputs<'_>) -> SpaceFileLinks {
	if dims == 0 {
		return SpaceFileLinks::default();
	}
	let (file_ids, by_file) = group_passages_by_file(passages, dims, inputs.companion_keys);
	let related_files = compute_related_files(passages, dims, &file_ids, &by_file, inputs.companion_keys);
	let mut maps = seed_provenance_links(inputs);
	add_embedding_topic_links((passages, facts, dims), (&file_ids, &by_file), inputs, &mut maps);
	finalize_topic_links(&mut maps, inputs.companion_keys);
	SpaceFileLinks { file_topics: maps.by_file, topic_files: maps.by_topic, related_files }
}

fn group_passages_by_file(passages: &Table, dims: usize, companion_keys: &HashMap<String, String>) -> (Vec<String>, HashMap<String, Vec<usize>>) {
	let filter_known = !companion_keys.is_empty();
	let mut by_file: HashMap<String, Vec<usize>> = HashMap::new();
	for (idx, row) in passages.rows.iter().enumerate() {
		let fid = field(row, "fileId");
		if fid.is_empty() || (filter_known && !companion_keys.contains_key(fid)) {
			continue;
		}
		if (idx + 1) * dims <= passages.vectors.len() {
			by_file.entry(fid.to_owned()).or_default().push(idx);
		}
	}
	let mut file_ids: Vec<String> = by_file.keys().cloned().collect();
	file_ids.sort();
	(file_ids, by_file)
}

fn file_centroids(passages: &Table, dims: usize, file_ids: &[String], by_file: &HashMap<String, Vec<usize>>) -> Vec<Vec<f32>> {
	file_ids
		.iter()
		.map(|fid| {
			let mut acc = vec![0.0f64; dims];
			for &row in &by_file[fid] {
				for (slot, &v) in acc.iter_mut().zip(vec_at(passages, dims, row)) {
					*slot += f64::from(v);
				}
			}
			let norm = acc.iter().map(|v| v * v).sum::<f64>().sqrt();
			if norm > 1e-12 { acc.into_iter().map(|v| (v / norm) as f32).collect() } else { vec![0.0; dims] }
		})
		.collect()
}

fn compute_related_files(
	passages: &Table,
	dims: usize,
	file_ids: &[String],
	by_file: &HashMap<String, Vec<usize>>,
	companion_keys: &HashMap<String, String>,
) -> HashMap<String, Vec<RelatedFile>> {
	let mut related_files: HashMap<String, Vec<RelatedFile>> = HashMap::new();
	if file_ids.len() < 2 {
		return related_files;
	}
	let centroids = file_centroids(passages, dims, file_ids, by_file);
	let mut all_scores = Vec::with_capacity(file_ids.len().saturating_sub(1));
	for i in 0..file_ids.len() {
		let self_id = &file_ids[i];
		let self_key = companion_keys.get(self_id).map(String::as_str);
		let mut candidates: Vec<(usize, f32)> = Vec::with_capacity(file_ids.len() - 1);
		all_scores.clear();
		for j in 0..file_ids.len() {
			if i == j {
				continue;
			}
			let sc = dot(&centroids[i], &centroids[j]) as f32;
			all_scores.push(sc);
			let other_key = companion_keys.get(&file_ids[j]).map(String::as_str);
			if self_key.is_some() && self_key == other_key {
				continue;
			}
			candidates.push((j, sc));
		}
		if let Some(picked) = pick_related_candidates(candidates, &all_scores, file_ids, companion_keys) {
			related_files.insert(self_id.clone(), picked);
		}
	}
	related_files
}

fn pick_related_candidates(
	mut candidates: Vec<(usize, f32)>,
	all_scores: &[f32],
	file_ids: &[String],
	companion_keys: &HashMap<String, String>,
) -> Option<Vec<RelatedFile>> {
	if candidates.is_empty() {
		return None;
	}
	candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| file_ids[a.0].cmp(&file_ids[b.0])));
	let median = if all_scores.len() >= 4 { median_of(all_scores) } else { 0.0 };
	let floor = if median >= FILE_ANISOTROPIC_MEDIAN { FILE_ANISOTROPIC_FLOOR } else { FILE_MIN_FLOOR };
	let min_score = floor.max(if all_scores.len() >= 4 { median + FILE_MIN_LIFT } else { floor });
	let best = candidates[0].1;
	if best < min_score {
		return None;
	}
	let cutoff = min_score.max(best - FILE_MAX_DROP_FROM_BEST);
	let mut seen_companions: HashSet<&str> = HashSet::new();
	let mut picked = Vec::new();
	for (j, sc) in candidates {
		if sc < cutoff {
			break;
		}
		if let Some(key) = companion_keys.get(&file_ids[j]).map(String::as_str)
			&& !seen_companions.insert(key)
		{
			continue;
		}
		picked.push(RelatedFile { file_id: file_ids[j].clone() });
		if picked.len() >= MAX_RELATED_FILES {
			break;
		}
	}
	(!picked.is_empty()).then_some(picked)
}

fn seed_provenance_links(inputs: &LinkInputs<'_>) -> TopicLinkMaps {
	let mut by_file: HashMap<String, Vec<TopicLink>> = HashMap::new();
	let mut by_topic: HashMap<String, Vec<TopicFileLink>> = HashMap::new();
	let topic_names: HashMap<&str, &str> = inputs.topics.iter().map(|t| (t.id.as_str(), t.name.as_str())).collect();
	for (fid, tids) in inputs.extracted_topics {
		for tid in tids {
			if let Some(&tname) = topic_names.get(tid.as_str()) {
				by_file.entry(fid.clone()).or_default().push(TopicLink {
					topic_id: tid.clone(),
					topic_name: tname.to_owned(),
					score: 1.0,
					from_facts: true,
				});
				by_topic.entry(tid.clone()).or_default().push(TopicFileLink {
					file_id: fid.clone(),
					score: 1.0,
					from_facts: true,
				});
			}
		}
	}
	TopicLinkMaps { by_file, by_topic }
}

fn symmetric_top_k_score(passages: &Table, facts: &Table, dims: usize, p_rows: &[usize], f_rows: &[usize], p_best: &mut Vec<f32>, f_best: &mut Vec<f32>) -> f32 {
	p_best.clear();
	p_best.resize(p_rows.len(), f32::NEG_INFINITY);
	f_best.clear();
	f_best.resize(f_rows.len(), f32::NEG_INFINITY);
	for (pi, &prow) in p_rows.iter().enumerate() {
		let pv = vec_at(passages, dims, prow);
		for (fi, &frow) in f_rows.iter().enumerate() {
			let sc = dot(pv, vec_at(facts, dims, frow)) as f32;
			p_best[pi] = p_best[pi].max(sc);
			f_best[fi] = f_best[fi].max(sc);
		}
	}
	0.5 * (top_k_mean(p_best, TOP_K_MATCHES) + top_k_mean(f_best, TOP_K_MATCHES))
}

fn add_embedding_topic_links(
	(passages, facts, dims): (&Table, &Table, usize),
	(file_ids, by_file): (&[String], &HashMap<String, Vec<usize>>),
	inputs: &LinkInputs<'_>,
	maps: &mut TopicLinkMaps,
) {
	let fact_row_by_id: HashMap<&str, usize> = facts
		.rows
		.iter()
		.enumerate()
		.filter(|&(i, _)| (i + 1) * dims <= facts.vectors.len())
		.map(|(i, row)| (field(row, "id"), i))
		.filter(|(id, _)| !id.is_empty())
		.collect();

	let topic_fact_rows: Vec<(&TopicRef, Vec<usize>)> = inputs
		.topics
		.iter()
		.filter_map(|t| {
			let rows: Vec<usize> = t.fact_ids.iter().filter_map(|fid| fact_row_by_id.get(fid.as_str()).copied()).collect();
			(!rows.is_empty()).then_some((t, rows))
		})
		.collect();
	if topic_fact_rows.is_empty() || file_ids.is_empty() {
		return;
	}

	let mut p_best = Vec::new();
	let mut f_best = Vec::new();
	for fid in file_ids {
		let p_rows = &by_file[fid];
		let extracted_set = inputs.extracted_topics.get(fid);
		let mut scored: Vec<(usize, f32)> = topic_fact_rows
			.iter()
			.enumerate()
			.map(|(ti, (_, f_rows))| (ti, symmetric_top_k_score(passages, facts, dims, p_rows, f_rows, &mut p_best, &mut f_best)))
			.collect();
		let raw_scores: Vec<f32> = scored.iter().map(|(_, s)| *s).collect();
		let median = if raw_scores.len() >= 4 { median_of(&raw_scores) } else { 0.0 };
		let floor = if median >= TOPIC_ANISOTROPIC_MEDIAN { TOPIC_ANISOTROPIC_FLOOR } else { TOPIC_MIN_FLOOR };
		let min_score = floor.max(if raw_scores.len() >= 4 { median + TOPIC_MIN_LIFT } else { floor });

		scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| topic_fact_rows[a.0].0.id.cmp(&topic_fact_rows[b.0].0.id)));
		let Some(&(_, best)) = scored.first() else { continue };
		if best < min_score {
			continue;
		}
		let cutoff = min_score.max(best - TOPIC_MAX_DROP_FROM_BEST);
		let entry = maps.by_file.entry(fid.clone()).or_default();
		for (ti, sc) in scored {
			if sc < cutoff {
				break;
			}
			let topic = topic_fact_rows[ti].0;
			if extracted_set.is_some_and(|set| set.contains(&topic.id)) {
				continue;
			}
			entry.push(TopicLink { topic_id: topic.id.clone(), topic_name: topic.name.clone(), score: sc, from_facts: false });
			maps.by_topic.entry(topic.id.clone()).or_default().push(TopicFileLink { file_id: fid.clone(), score: sc, from_facts: false });
		}
	}
}

fn finalize_topic_links(maps: &mut TopicLinkMaps, companion_keys: &HashMap<String, String>) {
	for links in maps.by_file.values_mut() {
		links.sort_by(|a, b| {
			b.from_facts
				.cmp(&a.from_facts)
				.then_with(|| b.score.total_cmp(&a.score))
				.then_with(|| a.topic_name.cmp(&b.topic_name))
		});
		links.truncate(MAX_TOPICS_PER_FILE);
	}
	for links in maps.by_topic.values_mut() {
		links.sort_by(|a, b| {
			b.from_facts
				.cmp(&a.from_facts)
				.then_with(|| b.score.total_cmp(&a.score))
				.then_with(|| a.file_id.cmp(&b.file_id))
		});
		let mut seen_files: HashSet<String> = HashSet::new();
		let mut seen_local_companions: HashSet<String> = HashSet::new();
		let mut local_count = 0usize;
		let mut out = Vec::with_capacity(links.len());
		for link in links.drain(..) {
			if !seen_files.insert(link.file_id.clone()) {
				continue;
			}
			if link.from_facts {
				if let Some(key) = companion_keys.get(&link.file_id) {
					seen_local_companions.insert(key.clone());
				}
				out.push(link);
			} else if local_count < MAX_LOCAL_FILES_PER_TOPIC
				&& companion_keys.get(&link.file_id).is_none_or(|key| seen_local_companions.insert(key.clone()))
			{
				local_count += 1;
				out.push(link);
			}
		}
		out.sort_by(|a, b| a.from_facts.cmp(&b.from_facts).then_with(|| b.score.total_cmp(&a.score)).then_with(|| a.file_id.cmp(&b.file_id)));
		*links = out;
	}
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use gs_json::{Obj, json};

	use super::*;

	fn passage_row(id: &str, file_id: &str) -> Arc<gs_json::Json> {
		Arc::new(json!({ "id": id, "fileId": file_id, "text": "" }))
	}

	fn fact_row(id: &str) -> Arc<gs_json::Json> {
		Arc::new(json!({ "id": id, "hash": "h" }))
	}

	#[test]
	fn links_files_to_matching_topics_and_related_files_skipping_companions() {
		// 4D orthogonal space: dim 0 = Graphs, dim 1 = Trees, dim 2 = Counting, dim 3 = Probability.
		let passages = Table::new(
			vec![
				passage_row("f1:1", "f1"), // Graph slides (annotated)
				passage_row("f2:1", "f2"), // Graph slides (companion)
				passage_row("f3:1", "f3"), // Textbook chapter on Graphs
				passage_row("f4:1", "f4"), // Trees lecture
				passage_row("f5:1", "f5"), // Counting lecture
				passage_row("f6:1", "f6"), // Probability lecture
			],
			vec![
				0.98, 0.19, 0.0, 0.0,
				0.98, 0.19, 0.0, 0.0,
				0.96, 0.28, 0.0, 0.0,
				0.10, 0.99, 0.0, 0.0,
				0.0, 0.0, 1.0, 0.0,
				0.0, 0.0, 0.0, 1.0,
			],
			Obj::new(),
		);
		let facts = Table::new(
			vec![fact_row("n_g"), fact_row("n_t"), fact_row("n_c"), fact_row("n_p")],
			vec![
				1.0, 0.0, 0.0, 0.0,
				0.0, 1.0, 0.0, 0.0,
				0.0, 0.0, 1.0, 0.0,
				0.0, 0.0, 0.0, 1.0,
			],
			Obj::new(),
		);
		let topics = vec![
			TopicRef { id: "t_graphs".into(), name: "Graphs".into(), fact_ids: vec!["n_g".into()] },
			TopicRef { id: "t_trees".into(), name: "Trees".into(), fact_ids: vec!["n_t".into()] },
			TopicRef { id: "t_count".into(), name: "Counting".into(), fact_ids: vec!["n_c".into()] },
			TopicRef { id: "t_prob".into(), name: "Probability".into(), fact_ids: vec!["n_p".into()] },
		];
		let mut companion_keys = HashMap::new();
		companion_keys.insert("f1".into(), "day 26 graph search".into());
		companion_keys.insert("f2".into(), "day 26 graph search".into());
		companion_keys.insert("f3".into(), "10_graphs".into());
		companion_keys.insert("f4".into(), "day 28 trees".into());
		companion_keys.insert("f5".into(), "day 2 counting".into());
		companion_keys.insert("f6".into(), "day 10 probability".into());

		let mut extracted_topics = HashMap::new();
		extracted_topics.insert("f3".into(), HashSet::from(["t_graphs".to_owned()]));

		let links = compute_links_from_tables(
			&passages,
			&facts,
			4,
			&LinkInputs { companion_keys: &companion_keys, extracted_topics: &extracted_topics, topics: &topics },
		);

		// f1 (searchable only) matches Graphs topic locally, not Counting or Probability.
		let f1_topics = &links.file_topics["f1"];
		assert_eq!(f1_topics.len(), 1);
		assert_eq!((f1_topics[0].topic_id.as_str(), f1_topics[0].from_facts), ("t_graphs", false));

		// f1's related files skip companion f2 and link to textbook chapter f3!
		let f1_rel = &links.related_files["f1"];
		assert_eq!(f1_rel.len(), 1);
		assert_eq!(f1_rel[0].file_id, "f3");

		// t_graphs lists local searchable file f1 (deduped against companion f2) and extracted f3.
		let tg_files: Vec<(&str, bool)> = links.topic_files["t_graphs"].iter().map(|l| (l.file_id.as_str(), l.from_facts)).collect();
		assert_eq!(tg_files, vec![("f1", false), ("f3", true)]);

		// Counting lecture matches only Counting, and has no false related files.
		assert_eq!(links.file_topics["f5"].len(), 1);
		assert_eq!(links.file_topics["f5"][0].topic_id, "t_count");
		assert!(!links.related_files.contains_key("f5"));
	}

	#[test]
	fn empty_graph_still_computes_file_to_file_links() {
		let passages = Table::new(
			vec![passage_row("a:1", "a"), passage_row("b:1", "b"), passage_row("c:1", "c")],
			vec![0.99, 0.14, 0.98, 0.20, 0.0, 1.0],
			Obj::new(),
		);
		let empty_keys = HashMap::new();
		let empty_extracted = HashMap::new();
		let links = compute_links_from_tables(
			&passages,
			&Table::empty(),
			2,
			&LinkInputs { companion_keys: &empty_keys, extracted_topics: &empty_extracted, topics: &[] },
		);
		assert!(links.file_topics.is_empty());
		assert_eq!(links.related_files["a"][0].file_id, "b");
		assert!(!links.related_files.contains_key("c"));
	}
}
