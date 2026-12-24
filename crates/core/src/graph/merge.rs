//! The graph's merger (`merge_findings`): the deterministic last stage of extraction. The model
//! supplies the judgment calls; ids, timestamps and provenance are rebuilt here, and the result is
//! returned as a pure `GraphDelta` for `GraphStores::apply` to persist under one lock.

use std::collections::{HashMap, HashSet};

use gs_base::{ids, time};
use gs_json::{Json, Obj, json};

use super::graph::{GraphDelta, GraphLedgers};
use super::ledger_lines::{chain_key, chain_key_of, members_of, touches};
use super::simplify::simplify_chains;

/// What one merge run merges from: the batch's coverage entries (a chat), or none (a notes
/// import), where the whole-file checkpoint stamps `folded_at` instead.
pub struct MergeSource {
	pub folded_at: String,
	pub coverage: Option<Vec<Json>>,
}

/// The run's provenance point list: chat-level unless a message id is given.
fn point_of(chat_id: &str, message_id: Option<&str>) -> Json {
	json!([{ "chatId": chat_id, "messageId": message_id.unwrap_or("") }])
}

/// A new line for an idea that already has a node: its first line's name and statement, no
/// phrasings, so reads add nothing new.
fn credit_line(id: &str, node: &Json, now: &str, provenance: Json) -> Json {
	json!({ "id": id, "name": node["name"], "statement": node["statement"], "aliases": [], "createdAt": now, "provenance": provenance })
}

/// The items of an array of strings, repeats dropped, in first-seen order.
fn unique<'a>(items: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
	let mut seen = HashSet::new();
	items.filter(|item| seen.insert(*item)).collect()
}

/// Builds this job's new chain lines, each endpoint resolved through the job's propositions or
/// passed through as an existing node id. A known argument re-stated by another chat appends under
/// the same arg_ id; provenance unions at read time.
fn collect_chains(chat_id: &str, findings: &Json, existing_chains: &[Json], mapping: &HashMap<String, String>, existing_ids: &HashSet<String>, now: &str) -> Vec<Json> {
	let mut new_chains = Vec::new();
	let mut asserted_by_chat: HashSet<String> = HashSet::new();
	let mut id_of_key: HashMap<String, String> = HashMap::new();
	for line in existing_chains {
		let key = chain_key_of(line);
		if let Some(id) = line["id"].as_str() {
			id_of_key.entry(key.clone()).or_insert_with(|| id.to_owned());
		}
		if touches(line, chat_id) {
			asserted_by_chat.insert(key);
		}
	}
	let resolve = |endpoint: &str| -> Option<String> { mapping.get(endpoint).cloned().or_else(|| existing_ids.contains(endpoint).then(|| endpoint.to_owned())) };
	for chain in findings["chains"].items().iter() {
		let Some(conclusion) = chain["conclusion"].as_str().and_then(resolve) else { continue };
		// Two phrasings of one premise collapse; a premise equal to the conclusion is dropped.
		let mut premises: Vec<String> = Vec::new();
		for p in chain["premises"].strs().into_iter().filter_map(resolve) {
			if p != conclusion && !premises.contains(&p) {
				premises.push(p);
			}
		}
		if premises.is_empty() {
			continue; // a chain is an argument: bare propositions ride the node ledger alone
		}
		let key = chain_key(&premises.iter().map(String::as_str).collect::<Vec<_>>(), &conclusion);
		if asserted_by_chat.contains(&key) {
			continue;
		}
		let id = id_of_key.get(&key).cloned().unwrap_or_else(|| ids::bytes_hex("arg", 6));
		new_chains.push(json!({ "id": id, "premises": premises, "conclusion": conclusion, "createdAt": now, "provenance": point_of(chat_id, None) }));
		id_of_key.insert(key.clone(), id);
		asserted_by_chat.insert(key);
	}
	new_chains
}

/// The new chains without each one that names a removed idea that nothing else brings back: the job
/// does not teach it, and no new chain that a read shows names it. Every read would hide such a
/// chain, so the idea would come back with nothing that shows why.
fn without_hidden_on_removed(ledger: &[Json], new_chains: Vec<Json>, is_there: impl Fn(&str) -> bool) -> Vec<Json> {
	if new_chains.iter().flat_map(members_of).all(&is_there) {
		return new_chains;
	}
	let all: Vec<Json> = ledger.iter().chain(&new_chains).cloned().collect();
	let shown: HashSet<String> = simplify_chains(&all).iter().map(chain_key_of).collect();
	let back: HashSet<String> = new_chains.iter().filter(|chain| shown.contains(&chain_key_of(chain))).flat_map(members_of).map(str::to_owned).collect();
	new_chains.into_iter().filter(|chain| members_of(chain).into_iter().all(|id| is_there(id) || back.contains(id))).collect()
}

/// The ideas of `known` with no line in the ledger any more that the job credits or tests
/// (`taught`), or argues with in a chain that is saved.
fn removed_but_named<'a>(known: &'a [Json], first_line: &HashMap<&str, &Json>, taught: &HashSet<&str>, saved_chains: &[Json]) -> Vec<&'a Json> {
	let argued: HashSet<&str> = saved_chains.iter().flat_map(members_of).collect();
	known.iter().filter(|node| node["id"].as_str().is_some_and(|id| (taught.contains(id) || argued.contains(id)) && !first_line.contains_key(id))).collect()
}

/// Computes the pure `GraphDelta` and stats `{ nodes, chains, credits }` for merging one job's
/// findings into `ledgers`. `chat_id` is the job's source key: a chat, or a notes source
/// ("src_..."). `known` is the graph the extractor was shown: an idea of it that was
/// removed since and that this job names comes back under its id, as if the merge had come first.
///
/// New propositions always create nodes; `reteaches` ids naming an existing node append a
/// provenance line for this source once; each question's tested ideas get a point at the
/// question's message; chains resolve their endpoints through this job's propositions or pass
/// existing node ids through, and an argument this chat already asserted is skipped.
pub fn merge_findings(chat_id: &str, findings: &Json, known: &[Json], ledgers: &GraphLedgers<'_>, source: &MergeSource) -> (Json, GraphDelta) {
	let (mut node_count, mut credit_count) = (0, 0);
	let mut append_nodes = Vec::new();

	// 1. Resolution: this job's propositions -> new graph node ids.
	let mut existing_ids: HashSet<String> = ledgers.nodes.iter().chain(known).filter_map(|n| n["id"].as_str().map(str::to_owned)).collect();
	let mut mapping: HashMap<String, String> = HashMap::new();
	let mut created: HashMap<String, Json> = HashMap::new();
	let now = time::iso_now();

	for p in findings["propositions"].items().iter() {
		let local = p["id"].str_or_empty();
		if mapping.contains_key(local) {
			continue; // duplicate id within this submit: the first resolution stands
		}
		let id = ids::bytes_hex("n", 6);
		let node = json!({
			"id": id,
			"name": p["name"],
			"statement": p["statement"],
			"aliases": p["aliases"],
			"createdAt": now,
			"provenance": point_of(chat_id, p["messageId"].as_str()),
		});
		append_nodes.push(node.clone());
		created.insert(id.clone(), node);
		node_count += 1;
		existing_ids.insert(id.clone());
		mapping.insert(local.to_owned(), id);
	}

	let mut first_line: HashMap<&str, &Json> = HashMap::new();
	let mut credited: HashSet<&str> = HashSet::new();
	for line in ledgers.nodes {
		let Some(id) = line["id"].as_str() else { continue };
		first_line.entry(id).or_insert(line);
		if touches(line, chat_id) {
			credited.insert(id);
		}
	}

	// 2. Chains. One that others already derive is saved too: reads hide it, and it shows again
	//    when the chains that made it redundant are deleted.
	let tested = findings["tests"].items().iter().flat_map(|test| test["ids"].strs());
	let taught: HashSet<&str> = findings["reteaches"].strs().into_iter().chain(tested).collect();
	let new_chains = collect_chains(chat_id, findings, ledgers.chains, &mapping, &existing_ids, &now);
	let append_chains = without_hidden_on_removed(ledgers.chains, new_chains, |id| first_line.contains_key(id) || created.contains_key(id) || taught.contains(id));
	let chain_count = append_chains.len();

	// 3. Ideas removed since the extractor saw them, back as the deletion law leaves an idea that
	//    another source still needs: its name and statement, none of the removed source's traces.
	for node in removed_but_named(known, &first_line, &taught, &append_chains) {
		let id = node["id"].str_or_empty();
		append_nodes.push(credit_line(id, node, node["createdAt"].str_or_empty(), json!([])));
		first_line.insert(id, node);
	}

	// 4a. Re-taught ideas: credit this source on the existing node once.
	for id in unique(findings["reteaches"].strs().into_iter()) {
		let Some(node) = first_line.get(id) else { continue };
		if credited.contains(id) {
			continue;
		}
		append_nodes.push(credit_line(id, node, &now, point_of(chat_id, None)));
		credit_count += 1;
	}

	// 4b. What each question tests: a point at the question's message on each idea, so the
	//     learner's answer counts for it.
	let mut anchored: HashSet<String> = HashSet::new();
	for line in ledgers.nodes.iter().chain(created.values()) {
		for pt in line["provenance"].items().iter().filter(|pt| pt["chatId"].as_str() == Some(chat_id)) {
			anchored.insert(format!("{} {}", line["id"].as_str().unwrap_or("undefined"), pt["messageId"].as_str().unwrap_or("undefined")));
		}
	}
	for test in findings["tests"].items().iter() {
		let message_id = test["messageId"].as_str();
		for local in unique(test["ids"].strs().into_iter()) {
			let id = mapping.get(local).map(String::as_str).or_else(|| existing_ids.contains(local).then_some(local));
			let node = id.and_then(|id| first_line.get(id).copied().or_else(|| created.get(id)));
			let (Some(id), Some(node)) = (id.filter(|id| !id.is_empty()), node) else { continue };
			let anchor = format!("{id} {}", message_id.unwrap_or("undefined"));
			if !anchored.insert(anchor) {
				continue;
			}
			append_nodes.push(credit_line(id, node, &now, point_of(chat_id, message_id)));
			credit_count += 1;
		}
	}

	// 5. Checkpoint / coverage.
	let (append_coverage, append_checkpoints) = match &source.coverage {
		Some(entries) => (entries.clone(), Vec::new()),
		None => (Vec::new(), vec![json!({ "chatId": chat_id, "foldedAt": source.folded_at })]),
	};

	let delta = GraphDelta {
		append_nodes,
		append_chains,
		append_coverage,
		append_checkpoints,
		..GraphDelta::default()
	};
	let mut stats = Obj::new();
	stats.insert("nodes", node_count);
	stats.insert("chains", chain_count);
	stats.insert("credits", credit_count);
	(Json::from(stats), delta)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::graph::graph::get_graph;
	use crate::graph::graph::test_helpers::{chain, node};
	use crate::graph::graph_deletion::{delete_node_traces, delete_source_traces};

	fn at() -> String {
		"2026-02-01T00:00:00.000Z".to_owned()
	}

	fn findings() -> Json {
		json!({
			"propositions": [
				{ "id": "p1", "name": "Pi", "statement": "Pi holds.", "aliases": ["Pi again"], "messageId": "m1" },
				{ "id": "p1", "name": "Twin", "statement": "ignored", "aliases": [] },
				{ "id": "p2", "name": "Rho", "statement": "Rho holds.", "aliases": [] },
			],
			"reteaches": ["n_a", "n_a", "n_zz", "n_b"],
			"tests": [{ "messageId": "m2", "ids": ["p1", "n_b", "p1", "nope"] }],
			"chains": [
				{ "premises": ["p1", "n_a"], "conclusion": "p2" },
				{ "premises": ["p2"], "conclusion": "p2" },
				{ "premises": ["zz"], "conclusion": "p1" },
			],
		})
	}

	#[test]
	fn a_lesson_batch_adds_nodes_credits_and_one_chain() {
		let existing = [node("n_a", "Alpha", &["old"]), node("n_b", "Beta", &["new"])];
		let ledgers = GraphLedgers { nodes: &existing, ..GraphLedgers::default() };
		let entry = json!({ "chatId": "new", "fp": "f", "tokens": 3, "foldedAt": at() });
		let source = MergeSource { folded_at: at(), coverage: Some(vec![entry.clone()]) };
		let (stats, delta) = merge_findings("new", &findings(), &[], &ledgers, &source);
		assert_eq!(stats, json!({ "nodes": 2, "chains": 1, "credits": 3 }));

		// 2 new nodes, n_a credited once (n_b already was), p1 and n_b pointed at m2.
		assert_eq!(delta.append_nodes.len(), 5);
		let p1 = &delta.append_nodes[0];
		assert!(p1["id"].as_str().unwrap().starts_with("n_") && p1["id"].as_str().unwrap().len() == 14);
		assert_eq!((p1["name"].as_str(), p1["provenance"][0]["messageId"].as_str()), (Some("Pi"), Some("m1")));
		assert_eq!(delta.append_nodes[2]["id"], Json::from("n_a"));
		assert_eq!(delta.append_nodes[4]["provenance"], json!([{ "chatId": "new", "messageId": "m2" }]));
		assert_eq!(delta.append_chains.len(), 1);
		assert!(delta.append_chains[0]["id"].as_str().unwrap().starts_with("arg_"));
		assert_eq!(delta.append_chains[0]["premises"][1], Json::from("n_a"));
		assert!(delta.rewrite_chains.is_none());
		assert_eq!(delta.append_coverage, [entry]);
		assert!(delta.append_checkpoints.is_empty());
	}

	#[test]
	fn a_notes_import_stamps_a_checkpoint_and_restating_a_chain_is_skipped() {
		let nodes = [node("n_a", "A", &["x"]), node("n_b", "B", &["x"]), node("n_c", "C", &["x"])];
		let findings = json!({ "propositions": [], "reteaches": [], "chains": [{ "premises": ["n_a", "n_b"], "conclusion": "n_c" }] });
		let source = MergeSource { folded_at: at(), coverage: None };
		let (stats1, delta1) = merge_findings("src_1", &findings, &[], &GraphLedgers { nodes: &nodes, ..GraphLedgers::default() }, &source);
		assert_eq!(stats1, json!({ "nodes": 0, "chains": 1, "credits": 0 }));
		assert_eq!(delta1.append_checkpoints, [json!({ "chatId": "src_1", "foldedAt": at() })]);

		let (stats2, delta2) = merge_findings("src_1", &findings, &[], &GraphLedgers { nodes: &nodes, chains: &delta1.append_chains, ..GraphLedgers::default() }, &source);
		assert_eq!(stats2, json!({ "nodes": 0, "chains": 0, "credits": 0 }));
		assert!(delta2.append_chains.is_empty());
		assert_eq!(delta2.append_checkpoints, [json!({ "chatId": "src_1", "foldedAt": at() })]);
	}

	#[test]
	fn a_known_argument_keeps_its_id_and_a_redundant_one_is_saved_but_not_shown() {
		let nodes = [node("n_a", "A", &["x"]), node("n_b", "B", &["x"]), node("n_c", "C", &["x"])];
		let chains = [chain("arg_old", &["n_a", "n_b"], "n_c", &["x"])];
		let findings = json!({ "propositions": [], "reteaches": [], "chains": [{ "premises": ["n_b", "n_a"], "conclusion": "n_c" }, { "premises": ["n_a"], "conclusion": "n_c" }] });
		let (stats, delta) = merge_findings("y", &findings, &[], &GraphLedgers { nodes: &nodes, chains: &chains, ..GraphLedgers::default() }, &MergeSource { folded_at: at(), coverage: Some(vec![]) });
		assert_eq!(stats, json!({ "nodes": 0, "chains": 2, "credits": 0 }));
		assert!(delta.rewrite_chains.is_none());
		assert_eq!(delta.append_chains[0]["id"], Json::from("arg_old"));
		// The two-premise argument is derivable from the single one, so a read shows only that one.
		let shown = get_graph(&nodes, &[chains.to_vec(), delta.append_chains].concat()).chains;
		assert_eq!(shown.len(), 1);
		assert_eq!(shown[0]["premises"], json!(["n_a"]));
	}

	/// A graph on disk that files are read into and removed from.
	struct Saved {
		nodes: Vec<Json>,
		chains: Vec<Json>,
	}

	impl Saved {
		/// `src_a` teaches P, Q and "P, so Q". `src_b` then teaches the longer way round, by R.
		fn with_a_longer_way_round() -> Saved {
			let mut saved = Saved { nodes: vec![node("n_p", "P", &["src_a"]), node("n_q", "Q", &["src_a"])], chains: vec![short_way()] };
			saved.read(
				"src_b",
				&json!({
					"propositions": [{ "id": "r", "name": "R", "statement": "R holds.", "aliases": [] }],
					"reteaches": ["n_p", "n_q"],
					"chains": [{ "premises": ["n_p"], "conclusion": "r" }, { "premises": ["r"], "conclusion": "n_q" }],
				}),
			);
			saved
		}

		fn ledgers(&self) -> GraphLedgers<'_> {
			GraphLedgers { nodes: &self.nodes, chains: &self.chains, ..GraphLedgers::default() }
		}

		fn read(&mut self, source_id: &str, findings: &Json) -> Json {
			let (stats, delta) = merge_findings(source_id, findings, &[], &self.ledgers(), &MergeSource { folded_at: at(), coverage: None });
			self.write(delta);
			stats
		}

		fn write(&mut self, delta: GraphDelta) {
			match delta.rewrite_nodes {
				Some(nodes) => self.nodes = nodes,
				None => self.nodes.extend(delta.append_nodes),
			}
			match delta.rewrite_chains {
				Some(chains) => self.chains = chains,
				None => self.chains.extend(delta.append_chains),
			}
		}

		fn shown(&self) -> Vec<Json> {
			get_graph(&self.nodes, &self.chains).chains
		}
	}

	fn short_way() -> Json {
		chain("arg_pq", &["n_p"], "n_q", &["src_a"])
	}

	#[test]
	fn a_link_shows_again_when_the_fact_on_the_longer_way_round_is_deleted() {
		let mut saved = Saved::with_a_longer_way_round();
		let shown = saved.shown();
		assert_eq!(shown.len(), 2, "only the longer way round shows");
		let r = shown[0]["conclusion"].str_or_empty();
		let (_, delta) = delete_node_traces(&saved.ledgers(), r).unwrap();
		saved.write(delta);
		assert_eq!(saved.shown(), [short_way()]);
	}

	#[test]
	fn a_link_shows_again_when_the_file_with_the_longer_way_round_is_removed() {
		let mut saved = Saved::with_a_longer_way_round();
		let (_, delta) = delete_source_traces(&saved.ledgers(), "src_b").unwrap();
		saved.write(delta);
		assert_eq!(saved.shown(), [short_way()]);
	}

	#[test]
	fn a_fact_that_only_a_hidden_chain_names_outlives_the_file_that_taught_it() {
		let mut saved = Saved {
			nodes: vec![node("n_p", "P", &["src_b"]), node("n_r", "R", &["src_b"]), node("n_q", "Q", &["src_b"])],
			chains: vec![chain("arg_pr", &["n_p"], "n_r", &["src_b"]), chain("arg_rq", &["n_r"], "n_q", &["src_b"])],
		};
		saved.read("src_a", &json!({ "propositions": [], "reteaches": [], "chains": [{ "premises": ["n_p"], "conclusion": "n_q" }] }));
		assert_eq!(saved.shown().len(), 2, "only the longer way round shows");
		let (_, delta) = delete_source_traces(&saved.ledgers(), "src_b").unwrap();
		saved.write(delta);
		assert_eq!(saved.nodes.iter().map(|n| n["id"].str_or_empty()).collect::<Vec<_>>(), ["n_p", "n_q"]);
		assert_eq!(saved.shown().len(), 1);
	}

	#[test]
	fn a_fact_that_only_a_chain_hidden_after_the_removal_names_goes_with_its_file() {
		// Without `src_b`, "P, so Q" still hides "P and S, so Q", which alone names S.
		let mut saved = Saved {
			nodes: vec![node("n_p", "P", &["src_a"]), node("n_q", "Q", &["src_a"]), node("n_s", "S", &["src_b"])],
			chains: vec![short_way(), chain("arg_psq", &["n_p", "n_s"], "n_q", &["src_a"])],
		};
		let (stats, delta) = delete_source_traces(&saved.ledgers(), "src_b").unwrap();
		saved.write(delta);
		assert_eq!(saved.nodes.iter().map(|n| n["id"].str_or_empty()).collect::<Vec<_>>(), ["n_p", "n_q"]);
		assert_eq!((stats.nodes_removed, saved.chains.as_slice()), (1, &[short_way()][..]));
	}

	#[test]
	fn a_file_read_again_adds_no_second_line_of_a_hidden_chain() {
		let mut saved = Saved::with_a_longer_way_round();
		let lines = saved.chains.len();
		let stats = saved.read("src_a", &json!({ "propositions": [], "reteaches": [], "chains": [{ "premises": ["n_p"], "conclusion": "n_q" }] }));
		assert_eq!(stats, json!({ "nodes": 0, "chains": 0, "credits": 0 }));
		assert_eq!(saved.chains.len(), lines);
	}

	#[test]
	fn an_idea_removed_since_the_extractor_saw_it_comes_back_with_only_this_jobs_credit() {
		let mut known = [node("n_a", "Alpha", &["src_1"]), node("n_b", "Beta", &["src_1"]), node("n_c", "Gamma", &["src_1"])];
		known[0].as_obj_mut().unwrap().insert("aliases", json!(["Alpha of the file."]));
		let findings = json!({
			"propositions": [{ "id": "p1", "name": "Pi", "statement": "Pi holds.", "aliases": [], "messageId": "m1" }],
			"reteaches": ["n_a", "n_zz"],
			"tests": [{ "messageId": "m2", "ids": ["n_a", "n_zz"] }],
			"chains": [{ "premises": ["n_a", "n_b"], "conclusion": "p1" }],
		});
		let (stats, delta) = merge_findings("new", &findings, &known, &GraphLedgers::default(), &MergeSource { folded_at: at(), coverage: Some(vec![]) });
		assert_eq!(stats, json!({ "nodes": 1, "chains": 1, "credits": 2 }));

		// n_c is not named and n_zz was never shown, so neither is written.
		let graph = get_graph(&delta.append_nodes, &delta.append_chains);
		assert_eq!(graph.nodes.len(), 3);
		let mut alpha = node("n_a", "Alpha", &[]);
		alpha.as_obj_mut().unwrap().insert("provenance", json!([{ "chatId": "new", "messageId": "" }, { "chatId": "new", "messageId": "m2" }]));
		assert_eq!(graph.nodes[1..], [alpha, node("n_b", "Beta", &[])], "only a chain names n_b, so it has no point");
		assert_eq!(graph.chains[0]["premises"], json!(["n_a", "n_b"]));
	}

	#[test]
	fn a_removed_idea_stays_away_when_only_a_hidden_chain_names_it() {
		let known = [node("n_a", "A", &["x"]), node("n_b", "B", &["src_1"]), node("n_c", "C", &["x"])];
		let nodes = [known[0].clone(), known[2].clone()];
		let chains = [chain("arg_old", &["n_a"], "n_c", &["x"])];
		let merge = |reteaches: Json| {
			let findings = json!({ "propositions": [], "reteaches": reteaches, "chains": [{ "premises": ["n_a", "n_b"], "conclusion": "n_c" }] });
			merge_findings("y", &findings, &known, &GraphLedgers { nodes: &nodes, chains: &chains, ..GraphLedgers::default() }, &MergeSource { folded_at: at(), coverage: Some(vec![]) })
		};
		let (stats, delta) = merge(json!([]));
		assert_eq!(stats, json!({ "nodes": 0, "chains": 0, "credits": 0 }));
		assert!(delta.append_chains.is_empty() && delta.append_nodes.is_empty());
		// An idea that the source also teaches comes back anyway, so its chain is saved with it.
		assert_eq!(merge(json!(["n_b"])).1.append_chains.len(), 1);
	}

	#[test]
	fn a_hidden_chain_is_saved_when_a_chain_that_shows_brings_its_removed_idea_back() {
		let known = [node("n_a", "A", &["x"]), node("n_b", "B", &["src_1"]), node("n_c", "C", &["x"]), node("n_d", "D", &["x"])];
		let nodes = [known[0].clone(), known[2].clone(), known[3].clone()];
		let chains = [chain("arg_old", &["n_a"], "n_c", &["x"])];
		let findings = json!({
			"propositions": [],
			"reteaches": [],
			"chains": [{ "premises": ["n_a", "n_b"], "conclusion": "n_c" }, { "premises": ["n_b"], "conclusion": "n_d" }],
		});
		let ledgers = GraphLedgers { nodes: &nodes, chains: &chains, ..GraphLedgers::default() };
		let (_, delta) = merge_findings("y", &findings, &known, &ledgers, &MergeSource { folded_at: at(), coverage: Some(vec![]) });
		assert_eq!(delta.append_chains.len(), 2);
	}
}
