//! Pure destructive operations on the append-only graph ledgers. Deterministic and idempotent over
//! borrowed `GraphLedgers` slices; each returns a `GraphDelta` that `GraphStores::apply` persists
//! atomically under one graph lock.
//!
//! A node lives while any surviving reference remains (a provenance point from another chat or
//! source, or a chain that another source still asserts and a read shows). The create line of a
//! surviving node keeps its identity (name, statement, createdAt) but loses the deleted session's phrasings and points.

use std::collections::HashSet;

use gs_json::{Json, json};

use super::graph::{GraphDelta, GraphLedgers};
use super::ledger_lines::{members_of, touches};
use super::simplify::simplify_chains;

/// Whether the graph keeps what a deleted chat taught.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChatDeleteMode {
	/// Only the chat's extraction bookkeeping (coverage and checkpoint rows) dies.
	PreserveGraph,
	/// Every trace of the chat leaves the ledgers, and orphaned nodes die.
	DeleteNodes,
}

/// What one deletion removed from the ledgers.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct ChatDeletionStats {
	/// Distinct nodes that died entirely (all their lines).
	pub nodes_removed: usize,
	/// Chain assertion lines removed.
	pub chains_removed: usize,
	pub coverage_removed: usize,
	pub checkpoints_removed: usize,
}

impl ChatDeletionStats {
	pub fn to_json(&self) -> Json {
		json!({
			"nodesRemoved": self.nodes_removed,
			"chainsRemoved": self.chains_removed,
			"coverageRemoved": self.coverage_removed,
			"checkpointsRemoved": self.checkpoints_removed,
		})
	}
}

/// What one single-node (or single-argument) deletion removed.
#[derive(Debug, PartialEq, Eq)]
pub struct NodeDeletionStats {
	/// Chain assertion lines removed (every chain referencing the node).
	pub chains_removed: usize,
}

/// Whether a line holds a point from some other source.
fn survives(line: &Json, chat_id: &str) -> bool {
	line["provenance"].items().iter().any(|pt| pt["chatId"].as_str() != Some(chat_id))
}

/// The line's points that are not this chat's.
fn points_without(line: &Json, chat_id: &str) -> Vec<Json> {
	line["provenance"].items().iter().filter(|pt| pt["chatId"].as_str() != Some(chat_id)).cloned().collect()
}

fn point_count(line: &Json) -> usize {
	line["provenance"].as_arr().map_or(0, Vec::len)
}

/// A copy of the line with some fields replaced in place (object spread keeps key positions).
fn with_fields(line: &Json, fields: impl IntoIterator<Item = (&'static str, Json)>) -> Json {
	let mut out = line.clone();
	if let Some(obj) = out.as_obj_mut() {
		for (key, value) in fields {
			obj.insert(key, value);
		}
	}
	out
}

/// Computes the pure `GraphDelta` that removes one chat's traces from `ledgers`. Idempotent: a
/// second run finds nothing and returns zero stats and an empty delta.
pub fn delete_chat_traces(ledgers: &GraphLedgers<'_>, chat_id: &str, mode: ChatDeleteMode) -> (ChatDeletionStats, GraphDelta) {
	// The bookkeeping rows die in both modes.
	let keep = |rows: &[Json]| -> Vec<Json> { rows.iter().filter(|row| row["chatId"].as_str() != Some(chat_id)).cloned().collect() };
	let (coverage, checkpoints) = (keep(ledgers.coverage), keep(ledgers.checkpoints));
	let mut stats = ChatDeletionStats {
		coverage_removed: ledgers.coverage.len() - coverage.len(),
		checkpoints_removed: ledgers.checkpoints.len() - checkpoints.len(),
		..ChatDeletionStats::default()
	};
	let bookkeeping_changed = stats.coverage_removed > 0 || stats.checkpoints_removed > 0;

	let (node_lines, chain_lines) = if mode == ChatDeleteMode::DeleteNodes { (ledgers.nodes, ledgers.chains) } else { (&[][..], &[][..]) };
	// A chat that never touched the graph needs no node or chain rewrite, which keeps the graph
	// revision still.
	let touched = node_lines.iter().chain(chain_lines).any(|line| touches(line, chat_id));
	if !touched {
		let delta = if bookkeeping_changed {
			GraphDelta { rewrite_coverage: Some(coverage), rewrite_checkpoints: Some(checkpoints), ..GraphDelta::default() }
		} else {
			GraphDelta::default()
		};
		return (stats, delta);
	}

	// 1. Survival. A node this deletion never touches stays.
	let node_ids: HashSet<&str> = node_lines.iter().filter_map(|line| line["id"].as_str()).collect();
	let mut touched_nodes: HashSet<&str> = HashSet::new();
	for line in node_lines {
		if touches(line, chat_id) {
			touched_nodes.extend(line["id"].as_str());
		}
	}
	for line in chain_lines.iter().filter(|line| touches(line, chat_id)) {
		touched_nodes.extend(members_of(line));
	}
	let mut live: HashSet<&str> = node_ids.iter().copied().filter(|id| !touched_nodes.contains(id)).collect();
	for line in node_lines.iter().filter(|line| survives(line, chat_id)) {
		live.extend(line["id"].as_str());
	}
	// A chain that reads hide keeps no node: the node would stand there with nothing that shows why.
	let asserted: Vec<Json> = chain_lines.iter().filter(|line| survives(line, chat_id)).cloned().collect();
	for line in simplify_chains(&asserted) {
		live.extend(members_of(&line).into_iter().filter_map(|id| node_ids.get(id)));
	}

	// 2. Node lines, one extraction run's append each.
	let mut out_nodes: Vec<Json> = Vec::new();
	let mut seen_ids: HashSet<&str> = HashSet::new();
	for line in node_lines {
		let Some(id) = line["id"].as_str().filter(|id| live.contains(id)) else { continue };
		let first = seen_ids.insert(id);
		let points = points_without(line, chat_id);
		if points.len() == point_count(line) {
			out_nodes.push(line.clone());
		} else if !points.is_empty() {
			out_nodes.push(with_fields(line, [("provenance", Json::from(points))]));
		} else if first {
			out_nodes.push(with_fields(line, [("provenance", json!([])), ("aliases", json!([]))]));
		}
		// else: the deleted chat's link line dies with its phrasings.
	}

	// 3. Chains: strip the chat's points. An assertion dies when this deletion empties its
	//    provenance or kills any member; a chain naming nodes that never existed is foreign data.
	let dead_nodes: HashSet<&str> = node_ids.iter().copied().filter(|id| !live.contains(id)).collect();
	let mut out_chains: Vec<Json> = Vec::new();
	for line in chain_lines {
		if members_of(line).iter().any(|id| dead_nodes.contains(id)) {
			continue;
		}
		let points = points_without(line, chat_id);
		if point_count(line) > 0 && points.is_empty() {
			continue;
		}
		out_chains.push(if points.len() == point_count(line) { line.clone() } else { with_fields(line, [("provenance", Json::from(points))]) });
	}

	stats.nodes_removed = dead_nodes.len();
	stats.chains_removed = chain_lines.len() - out_chains.len();
	let delta = GraphDelta {
		rewrite_nodes: Some(out_nodes),
		rewrite_chains: Some(out_chains),
		rewrite_coverage: Some(coverage),
		rewrite_checkpoints: Some(checkpoints),
		..GraphDelta::default()
	};
	(stats, delta)
}

/// Computes the pure `GraphDelta` that removes one imported-notes source's traces and its source
/// record from `sources.json`.
pub fn delete_source_traces(ledgers: &GraphLedgers<'_>, source_id: &str) -> Result<(ChatDeletionStats, GraphDelta), String> {
	if !source_id.starts_with("src_") {
		return Err(format!("Not a notes source id: {source_id}"));
	}
	let (stats, mut delta) = delete_chat_traces(ledgers, source_id, ChatDeleteMode::DeleteNodes);
	delta.remove_source_id = Some(source_id.to_owned());
	Ok((stats, delta))
}

/// Computes the pure `GraphDelta` for full death of one node by id (or one argument by its arg_
/// id): every line of the node and every chain that names it die, whatever session asserted them.
/// None when nothing matches.
pub fn delete_node_traces(ledgers: &GraphLedgers<'_>, node_id: &str) -> Option<(NodeDeletionStats, GraphDelta)> {
	// An arg_ id names a chain: its lines die and the member propositions survive.
	if node_id.starts_with("arg_") {
		let out_chains: Vec<Json> = ledgers.chains.iter().filter(|line| line["id"].as_str() != Some(node_id)).cloned().collect();
		if out_chains.len() == ledgers.chains.len() {
			return None;
		}
		let removed = ledgers.chains.len() - out_chains.len();
		return Some((NodeDeletionStats { chains_removed: removed }, GraphDelta { rewrite_chains: Some(out_chains), ..GraphDelta::default() }));
	}

	let out_nodes: Vec<Json> = ledgers.nodes.iter().filter(|line| line["id"].as_str() != Some(node_id)).cloned().collect();
	if out_nodes.len() == ledgers.nodes.len() {
		return None;
	}
	let out_chains: Vec<Json> = ledgers.chains.iter().filter(|line| !members_of(line).contains(&node_id)).cloned().collect();
	let removed = ledgers.chains.len() - out_chains.len();
	// Only the touched ledgers: the node's own file always moves, chains only when rows dropped.
	let rewrite_chains = (removed > 0).then_some(out_chains);
	Some((NodeDeletionStats { chains_removed: removed }, GraphDelta { rewrite_nodes: Some(out_nodes), rewrite_chains, ..GraphDelta::default() }))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::graph::graph::test_helpers::{chain, node};

	struct World {
		nodes: Vec<Json>,
		chains: Vec<Json>,
		coverage: Vec<Json>,
		checkpoints: Vec<Json>,
	}

	impl World {
		fn new() -> World {
			World {
				nodes: vec![node("n_a", "Alpha", &["c1"]), node("n_b", "Beta", &["c1", "c2"]), node("n_c", "Gamma", &["c2"])],
				chains: vec![chain("arg_1", &["n_a", "n_b"], "n_c", &["c1"]), chain("arg_2", &["n_b"], "n_c", &["c2"])],
				coverage: vec![json!({ "chatId": "c1", "fp": "x" }), json!({ "chatId": "c2", "fp": "y" })],
				checkpoints: vec![json!({ "chatId": "c1" })],
			}
		}

		fn ledgers(&self) -> GraphLedgers<'_> {
			GraphLedgers { nodes: &self.nodes, chains: &self.chains, coverage: &self.coverage, checkpoints: &self.checkpoints }
		}

		fn apply(&mut self, delta: GraphDelta) {
			if let Some(nodes) = delta.rewrite_nodes {
				self.nodes = nodes;
			}
			if let Some(chains) = delta.rewrite_chains {
				self.chains = chains;
			}
			if let Some(coverage) = delta.rewrite_coverage {
				self.coverage = coverage;
			}
			if let Some(checkpoints) = delta.rewrite_checkpoints {
				self.checkpoints = checkpoints;
			}
		}
	}

	fn stats(nodes: usize, chains: usize, coverage: usize, checkpoints: usize) -> ChatDeletionStats {
		ChatDeletionStats { nodes_removed: nodes, chains_removed: chains, coverage_removed: coverage, checkpoints_removed: checkpoints }
	}

	#[test]
	fn preserving_the_graph_drops_only_the_bookkeeping() {
		let world = World::new();
		let (got, delta) = delete_chat_traces(&world.ledgers(), "c1", ChatDeleteMode::PreserveGraph);
		assert_eq!(got, stats(0, 0, 1, 1));
		assert!(delta.rewrite_nodes.is_none() && delta.rewrite_chains.is_none());
		assert_eq!(delta.rewrite_coverage.unwrap().len(), 1);
		assert!(delta.rewrite_checkpoints.unwrap().is_empty());
	}

	#[test]
	fn deleting_nodes_keeps_what_another_lesson_still_holds() {
		let mut world = World::new();
		let (got, delta) = delete_chat_traces(&world.ledgers(), "c1", ChatDeleteMode::DeleteNodes);
		assert_eq!(got, stats(1, 1, 1, 1));
		world.apply(delta);
		assert_eq!(world.nodes.iter().map(|n| n["id"].as_str().unwrap()).collect::<Vec<_>>(), ["n_b", "n_c"]);
		assert_eq!(world.nodes[0]["provenance"], json!([{ "chatId": "c2", "messageId": "" }]));
		assert_eq!(world.chains.iter().map(|c| c["id"].as_str().unwrap()).collect::<Vec<_>>(), ["arg_2"]);
		// A second run finds nothing.
		let (again, delta2) = delete_chat_traces(&world.ledgers(), "c1", ChatDeleteMode::DeleteNodes);
		assert_eq!(again, stats(0, 0, 0, 0));
		assert!(delta2.is_empty());
	}

	#[test]
	fn a_notes_source_goes_with_its_record() {
		let world = World::new();
		assert!(delete_source_traces(&world.ledgers(), "c1").unwrap_err().contains("Not a notes source id: c1"));
		let (got, delta) = delete_source_traces(&world.ledgers(), "src_f").unwrap();
		assert_eq!(got, stats(0, 0, 0, 0));
		assert_eq!(delta.remove_source_id.as_deref(), Some("src_f"));
	}

	#[test]
	fn one_node_takes_every_chain_naming_it() {
		let mut world = World::new();
		assert!(delete_node_traces(&world.ledgers(), "n_zzz").is_none());
		assert!(delete_node_traces(&world.ledgers(), "arg_zzz").is_none());
		let (s1, d1) = delete_node_traces(&world.ledgers(), "arg_1").unwrap();
		assert_eq!(s1, NodeDeletionStats { chains_removed: 1 });
		assert!(d1.rewrite_nodes.is_none() && d1.rewrite_chains.is_some());
		world.apply(d1);
		let (s2, d2) = delete_node_traces(&world.ledgers(), "n_b").unwrap();
		assert_eq!(s2, NodeDeletionStats { chains_removed: 1 });
		assert!(d2.rewrite_nodes.is_some() && d2.rewrite_chains.is_some());
		world.apply(d2);
		assert!(world.chains.is_empty());
	}
}
