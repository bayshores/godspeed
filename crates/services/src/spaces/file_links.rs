//! Cached zero-token file-to-topic and file-to-file semantic links for a space.
//!
//! Uses already-stored passage and fact vectors from `app.search` (0 AI tokens, 0 ONNX calls) and
//! caches the resulting `SpaceFileLinks` in `app.spaces.file_links` keyed by the tables' and
//! topics' fingerprints.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::hash::sha256_text;
use gs_base::text::composed;
use gs_core::contracts::space::name_of;
use gs_core::graph::topics::resolve_topics;
use gs_core::spaces::file_groups::companion_identity;
use gs_json::Json;
pub use gs_search::links::{RelatedFile, SpaceFileLinks, TopicFileLink, TopicLink};
use gs_search::links::{LinkInputs, TopicRef};

use super::files::source_id_for;
use crate::App;
use crate::graph::graph::graph_of;

pub(crate) struct CachedSpaceLinks {
	pub key: String,
	pub links: Arc<SpaceFileLinks>,
}

/// Each file's key, under which the links count the versions of one lecture once, whether they lie in
/// one folder or in two. Two files of one whole name and other contents, as `slides.pdf` in `Week 3`
/// and in `Week 4`, are two lectures, so their folder is part of the key. The same document in two
/// folders is one, once both were read: until then nothing says they are the same.
fn companion_keys(files: &[Json]) -> HashMap<String, String> {
	let mut contents = HashMap::new();
	let mut repeated = HashSet::new();
	for file in files {
		let (name, content) = (composed(name_of(file)), file["contentFp"].str_or_empty());
		if contents.insert(name.to_lowercase(), content).is_some_and(|other| other != content || content.is_empty()) {
			repeated.insert(companion_identity(&name));
		}
	}
	files
		.iter()
		.filter_map(|file| {
			let identity = companion_identity(&composed(name_of(file)));
			let folder = file["path"].str_or_empty().rsplit_once('/').map_or("", |(folder, _)| folder);
			let key = if repeated.contains(&identity) { format!("{folder}/{identity}") } else { identity };
			Some((file["id"].as_str()?.to_owned(), key))
		})
		.collect()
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
	let (topics, extracted_topics, topics_fp) = match (graph_of(app, Some(space_id)), app.stores.graphs.read_topics(Some(space_id))) {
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
		.map(|f| format!("{}:{}:{}:{}", f["id"].str_or_empty(), name_of(f), f["path"].str_or_empty(), f["contentFp"].str_or_empty()))
		.collect::<Vec<_>>()
		.join("|");
	let cache_key = format!("{table_fp}:{topics_fp}:{}", &sha256_text(&files_sig)[..12]);
	if let Some(hit) = app.spaces.file_links.lock().get(space_id).filter(|c| c.key == cache_key) {
		return hit.links.clone();
	}

	let links = Arc::new(app.search.compute_space_links(
		space_id,
		&LinkInputs { companion_keys: &companion_keys(files), extracted_topics: &extracted_topics, topics: &topics },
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
	use gs_json::{json, stringify};
	use gs_runtime::fake::FakeAgent;
	use gs_store::graph::Ledger;

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::disk::write_file_atomic;
	use crate::app::test_support::{give_fact, scratch_dir, search_resources, test_app};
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
			let indexed = app.search.file_extents(&space_id);
			if [&f1, &f2, &f3].iter().all(|id| indexed.get(id.as_str()).is_some()) {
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

	/// The files listed under the one topic of a space with a linked file at each of `paths`, all of
	/// them about that topic, once each is read and holds what `content` says of its path.
	fn files_on_the_topic(scratch: &str, paths: &[&str], content: fn(&str) -> &str) -> Vec<String> {
		let root = scratch_dir(scratch);
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let file = |path: &str, content: &str| json!({ "id": path, "origin": "linked", "name": path.rsplit('/').next(), "path": path, "kind": "study", "contentFp": content, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&space_id, paths.iter().map(|path| file(path, "")).collect(), &[]).unwrap();
		give_fact(&app, &space_id, "f_book");
		app.stores.graphs.append(Some(&space_id), Ledger::Topics, &json!({ "at": "t", "topics": [{ "id": "tpc_sets", "name": "Sets", "members": ["n_f_book"] }] })).unwrap();
		// One vector for the fact and every passage: each file matches the topic as well as it can.
		let vector: Vec<u8> = (0..384).flat_map(|at| f32::from(u8::from(at == 0)).to_le_bytes()).collect();
		let search = app.paths.spaces.join(&space_id).join("search");
		let save = |table: &str, rows: Vec<Json>| {
			gs_base::fsx::write_atomic(&search.join(format!("{table}.f32")), &vector.repeat(rows.len()), None).unwrap();
			write_file_atomic(&search.join(format!("{table}.json")), &stringify(&json!({ "format": 1, "model": "Snowflake/snowflake-arctic-embed-xs", "rows": rows }))).unwrap();
		};
		std::fs::create_dir_all(&search).unwrap();
		save("passages", paths.iter().map(|path| json!({ "id": format!("{path}:1"), "fileId": path, "text": "Sets", "hash": "h" })).collect());
		save("facts", vec![json!({ "id": "n_f_book", "hash": "h" })]);
		let listed = || space_file_links(&app, &space_id).topic_files["tpc_sets"].iter().map(|link| link.file_id.clone()).collect::<Vec<_>>();
		listed();
		app.stores.spaces.save_files(&space_id, paths.iter().map(|path| file(path, content(path))).collect(), &[]).unwrap();
		listed()
	}

	#[test]
	fn a_topic_lists_files_of_one_name_in_two_folders_and_versions_of_one_lecture_once() {
		let weeks = ["Week 3/slides.pdf", "Week 4/slides.pdf"];
		assert_eq!(files_on_the_topic("links-one-name", &weeks, |path| path), weeks, "two lectures' slides");
		assert_eq!(files_on_the_topic("links-one-document", &weeks, |_| "x"), weeks[..1], "one document in two folders");
		assert_eq!(files_on_the_topic("links-unread", &weeks, |_| ""), weeks, "two files not read yet");
		let accents = ["Week 3/r\u{e9}sum\u{e9}.pdf", "Week 4/re\u{301}sume\u{301}.pdf"];
		assert_eq!(files_on_the_topic("links-accents", &accents, |path| path), accents, "one name written in two ways");
		let beside = ["Day 26 (annotated).pdf", "Day 26 (slides).pdf"];
		assert_eq!(files_on_the_topic("links-versions-beside", &beside, |path| path), beside[..1], "two versions in one folder");
		let apart = ["Annotated/Day 26 (annotated).pdf", "Slides/Day 26 (slides).pdf"];
		assert_eq!(files_on_the_topic("links-versions-apart", &apart, |path| path), apart[..1], "two versions in sibling folders");
	}
}
