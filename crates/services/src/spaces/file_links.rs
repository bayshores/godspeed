//! Cached zero-token file-to-topic and file-to-file semantic links for a space.
//!
//! Uses already-stored passage and fact vectors from `app.search` (0 AI tokens, 0 ONNX calls) and
//! caches the resulting `SpaceFileLinks` in `app.spaces.file_links` keyed by the tables' and
//! topics' fingerprints.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::hash::sha256_text;
use gs_core::graph::graph::get_graph;
use gs_core::graph::topics::resolve_topics;
use gs_core::spaces::file_groups::companion_identity;
pub use gs_search::links::{RelatedFile, SpaceFileLinks, TopicFileLink, TopicLink};
use gs_search::links::{LinkInputs, TopicRef};

use super::files::source_id_for;
use crate::App;
use crate::graph::graph::graph_store_for;

pub(crate) struct CachedSpaceLinks {
	pub key: String,
	pub links: Arc<SpaceFileLinks>,
}

/// Computes (or returns cached) zero-token semantic links for `space_id`.
/// Returns an empty `SpaceFileLinks` if the space does not exist or has no indexed passages.
pub fn space_file_links(app: &App, space_id: &str) -> Arc<SpaceFileLinks> {
	let Some(record) = app.stores.spaces.get_space(space_id) else {
		return Arc::new(SpaceFileLinks::default());
	};
	let files = record["files"].items();
	let table_fp = app.search.links_table_fingerprint(space_id);

	// Read resolved topics and provenance; log store/parse errors explicitly before falling back to file-to-file links.
	let (topics, extracted_topics, topics_fp) = match (get_graph(graph_store_for(app, Some(space_id)).as_ref()), app.stores.graphs.read_topics(Some(space_id))) {
		(Ok(graph), Ok(snapshot)) => {
			let fact_ids: Vec<String> = graph.nodes.iter().filter_map(|n| n["id"].as_str().map(str::to_owned)).collect();
			let resolved = resolve_topics(snapshot.as_ref(), &fact_ids);
			let mut topics = Vec::with_capacity(resolved.len());
			let mut fact_to_topic: HashMap<String, String> = HashMap::new();
			let mut topic_sig = Vec::with_capacity(resolved.len());
			for t in &resolved {
				if t["ungrouped"].truthy() {
					continue;
				}
				let tid = t["id"].str_or_empty().to_owned();
				let tname = t["name"].str_or_empty().to_owned();
				if tid.is_empty() || tname.is_empty() {
					continue;
				}
				let members: Vec<String> = t["members"].items().iter().filter_map(|m| m.as_str().map(str::to_owned)).collect();
				for m in &members {
					fact_to_topic.insert(m.clone(), tid.clone());
				}
				topic_sig.push(format!("{tid}:{tname}:{}", members.join(",")));
				topics.push(TopicRef { id: tid, name: tname, fact_ids: members });
			}
			// Map source_id ("file:<space>:<file>") -> file_id for known files.
			let source_to_file: HashMap<String, String> = files
				.iter()
				.filter_map(|f| {
					let fid = f["id"].as_str()?;
					Some((source_id_for(space_id, fid), fid.to_owned()))
				})
				.collect();
			let mut extracted: HashMap<String, HashSet<String>> = HashMap::new();
			for node in &graph.nodes {
				let Some(nid) = node["id"].as_str() else { continue };
				let Some(tid) = fact_to_topic.get(nid) else { continue };
				for prov in node["provenance"].items() {
					let Some(cid) = prov["chatId"].as_str() else { continue };
					if let Some(fid) = source_to_file.get(cid) {
						extracted.entry(fid.clone()).or_default().insert(tid.clone());
					}
				}
			}
			let mut prov_sig: Vec<String> = extracted
				.iter()
				.flat_map(|(fid, tids)| tids.iter().map(move |tid| format!("{fid}->{tid}")))
				.collect();
			prov_sig.sort();
			topic_sig.extend(prov_sig);
			(topics, extracted, sha256_text(&topic_sig.join("|"))[..12].to_owned())
		}
		(Err(err), _) => {
			eprintln!("[file-links] couldn't read graph for {space_id}: {err}");
			(Vec::new(), HashMap::new(), "err-graph".to_owned())
		}
		(Ok(_), Err(err)) => {
			eprintln!("[file-links] couldn't read topics for {space_id}: {err}");
			(Vec::new(), HashMap::new(), "err-topics".to_owned())
		}
	};

	let files_sig: String = files
		.iter()
		.map(|f| format!("{}:{}", f["id"].str_or_empty(), f["name"].str_or_empty()))
		.collect::<Vec<_>>()
		.join("|");
	let cache_key = format!("{table_fp}:{topics_fp}:{}", &sha256_text(&files_sig)[..12]);
	if let Some(hit) = app.spaces.file_links.lock().get(space_id).filter(|c| c.key == cache_key) {
		return hit.links.clone();
	}

	let companion_keys: HashMap<String, String> = files
		.iter()
		.filter_map(|f| {
			let id = f["id"].as_str()?;
			let name = f["name"].as_str()?;
			Some((id.to_owned(), companion_identity(name)))
		})
		.collect();

	let links = Arc::new(app.search.compute_space_links(
		space_id,
		&LinkInputs { companion_keys: &companion_keys, extracted_topics: &extracted_topics, topics: &topics },
	));
	app.spaces
		.file_links
		.lock()
		.insert(space_id.to_owned(), CachedSpaceLinks { key: cache_key, links: links.clone() });
	links
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use gs_base::clock;
	use gs_core::spaces::file_state::FileKind;
	use gs_json::json;
	use gs_runtime::fake::FakeAgent;

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, search_resources};
	use crate::spaces::proposals::decide_files;
	use crate::spaces::{add_copied_file, write_agent_file};

	#[tokio::test]
	async fn keep_searchable_file_links_to_matching_files_with_zero_ai_calls() {
		let root = scratch_dir("file-links-zero-tokens");
		let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
		let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), search_resources(&root, repo)), None);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();

		let f1 = add_copied_file(
			&app,
			&space_id,
			"2026-11-30 Graph Search (annotated lecture).md",
			b"Breadth-first search and depth-first search traverse graphs and find shortest paths between vertices and edges.",
		)
		.unwrap()["id"]
			.str_or_empty()
			.to_owned();
		let f2 = write_agent_file(
			&app,
			&space_id,
			"10_Graphs.md",
			b"A graph consists of vertices and edges. Breadth-first search finds shortest paths in unweighted graphs.",
			FileKind::Info,
		)
		.unwrap()
		.0["id"]
			.str_or_empty()
			.to_owned();
		let f3 = write_agent_file(
			&app,
			&space_id,
			"02_Probability.md",
			b"Conditional probability and Bayes theorem describe independent random variables and expectation.",
			FileKind::Info,
		)
		.unwrap()
		.0["id"]
			.str_or_empty()
			.to_owned();

		// Wait until all 3 files finish local search indexing.
		for _ in 0..400 {
			let rec = app.stores.spaces.get_space(&space_id).unwrap();
			let indexed = [&f1, &f2, &f3].iter().all(|fid| {
				rec["files"]
					.items()
					.iter()
					.find(|f| f["id"].as_str() == Some(fid.as_str()))
					.and_then(|f| f["contentFp"].as_str())
					.is_some_and(|fp| !fp.is_empty() && app.search.is_file_indexed(&space_id, fid, fp))
			});
			if indexed {
				break;
			}
			clock::sleep(25).await;
		}
		decide_files(&app, &space_id, &[], std::slice::from_ref(&f1)).unwrap();
		assert!(agent.sent().is_empty(), "zero AI calls for keep-searchable + local linking");

		let links = space_file_links(&app, &space_id);
		let related: Vec<&str> = links.related_files.get(&f1).map(|v| v.iter().map(|r| r.file_id.as_str()).collect()).unwrap_or_default();
		assert_eq!(related.first().copied(), Some(f2.as_str()), "graph lecture should link first to 10_Graphs.md, got {related:?}");
		assert!(!related.contains(&f3.as_str()), "unrelated probability file should not link to graph lecture");
	}
}
