//! The graph reads and node deletion (server/graph.ts): the home view, its cost pill, the
//! revision stamp, the graph search, and deleting nodes with everything that names them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gs_agent::extraction::extraction_runs::RunKind;
use gs_base::config::GraphFiles;
use gs_base::events::EventKind;
use gs_base::{fsx, locale, text};
use gs_core::graph::chains::format_chain_line;
use gs_core::graph::graph::{DerivedGraph, GraphDelta, get_graph, graph_snapshot};
use gs_core::graph::graph_deletion::{ChatDeleteMode, ChatDeletionStats, delete_chat_traces, delete_node_traces};
use gs_core::study::progress::{fact_from, fact_mark};
use gs_json::{Json, json};
use gs_store::graph::Ledger;

use super::extraction_runs::runs;
use super::progress::progress_for;
use crate::App;

/// A fact's `asked` in the graph search when no answer from the learner counts for it.
const NEVER_ASKED: &str = "never";

/// One scope's derived graph: None is "No space", a space id its own graph.
pub(crate) fn graph_of(app: &App, scope: Option<&str>) -> Result<DerivedGraph, String> {
	let nodes = app.stores.graphs.read(scope, Ledger::Nodes)?;
	let chains = app.stores.graphs.read(scope, Ledger::Chains)?;
	Ok(get_graph(&nodes, &chains))
}

/// A lesson's facts and bookkeeping leave the scope's graph in one locked delta apply.
pub(crate) fn delete_chat_from_graph(app: &App, scope: Option<&str>, chat_id: &str, mode: ChatDeleteMode) -> Result<ChatDeletionStats, String> {
	app.stores.graphs.apply(scope, |ledgers| Ok(delete_chat_traces(ledgers, chat_id, mode)))
}

/// Everything the graph view shows for one scope. A pure read: only extraction writes graphs.
pub fn graph_view(app: &App, scope: Option<&str>) -> Result<Json, String> {
	let nodes = app.stores.graphs.read(scope, Ledger::Nodes)?;
	let chains = app.stores.graphs.read(scope, Ledger::Chains)?;
	let sources = app.stores.graphs.read_sources(scope)?;
	let chats = app.stores.chats.list_chats();
	Ok(graph_snapshot(&nodes, &chains, &sources, &chats))
}

/// One scope's facts for `query` (newest first without one), at most `limit`, each with where it
/// comes from and the learner's latest answer on it, and the chains whose conclusion or a premise
/// is among them, at most `limit` too.
pub(crate) async fn search_graph(app: &App, scope: Option<&str>, query: Option<&str>, limit: usize) -> Result<Json, String> {
	let graph = graph_of(app, scope)?;
	let found: Vec<&Json> = match query.filter(|q| !text::trim(q).is_empty()) {
		Some(query) => {
			let by_id: HashMap<&str, &Json> = graph.nodes.iter().map(|n| (n["id"].str_or_empty(), n)).collect();
			let ids = app.search.search_facts(scope, &graph.nodes, query, limit).await?;
			ids.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect()
		}
		None => {
			let mut newest: Vec<&Json> = graph.nodes.iter().collect();
			newest.sort_by(|a, b| locale::compare(b["createdAt"].str_or_empty(), a["createdAt"].str_or_empty()));
			newest.truncate(limit);
			newest
		}
	};
	let picked: HashSet<&str> = found.iter().filter_map(|n| n["id"].as_str()).collect();
	let names: HashMap<String, String> = graph.nodes.iter().filter_map(|n| Some((n["id"].as_str()?.to_owned(), n["name"].as_str()?.to_owned()))).collect();
	let chains: Vec<String> = graph
		.chains
		.iter()
		.filter_map(|c| {
			let premises: Vec<&str> = c["premises"].items().iter().filter_map(Json::as_str).collect();
			let conclusion = c["conclusion"].str_or_empty();
			(picked.contains(conclusion) || premises.iter().any(|p| picked.contains(p))).then(|| format_chain_line(&premises, conclusion, &names))
		})
		.take(limit)
		.collect();
	// The graph holds what files and lessons say, not what the learner knows: the learner's answers say that.
	let progress = if found.is_empty() { None } else { Some(progress_for(app, scope, None)?.ok_or("No such space")?) };
	let rows: HashMap<&str, &Json> = progress.iter().flat_map(|p| p["facts"].items()).filter_map(|f| Some((f["id"].as_str()?, f))).collect();
	let facts: Vec<Json> = found
		.iter()
		.map(|n| {
			let asked = rows.get(n["id"].str_or_empty()).and_then(|row| fact_mark(row)).unwrap_or(NEVER_ASKED);
			json!({ "id": n["id"], "name": n["name"], "statement": n["statement"], "from": fact_from(n), "asked": asked })
		})
		.collect();
	Ok(json!({ "totalFacts": graph.nodes.len(), "facts": facts, "chains": chains }))
}

fn graph_dir_for(app: &App, scope: Option<&str>) -> Option<PathBuf> {
	match scope {
		None => Some(app.paths.graph.clone()),
		Some(space_id) => app.stores.spaces.graph_dir(space_id).ok(),
	}
}

/// The newest modified time (ms) of the scope's ledgers: it moves on any graph write and never on
/// a read.
pub(crate) fn graph_revision(app: &App, scope: Option<&str>) -> f64 {
	let Some(dir) = graph_dir_for(app, scope) else { return 0.0 };
	let files = GraphFiles::new(&dir);
	[&files.nodes, &files.chains, &files.sessions, &files.coverage, &files.topics]
		.into_iter()
		.filter_map(|file| std::fs::metadata(file).ok())
		.map(|meta| fsx::modified_ms(&meta))
		.fold(0.0, f64::max)
}

/// What deleting some nodes came to: the ids that are gone, and why it stopped early, if it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteNodesOutcome {
	pub deleted: Vec<String>,
	pub error: Option<String>,
}

/// Deletes each node in its own space, `(id, space)`, one at a time in order, stopping at the first
/// refusal or error. A node not there to delete went already, in an earlier try or in the
/// background, so it counts as deleted. The pages hear of the whole deletion once per space, not
/// once per node, because each event makes them read their records again.
pub fn delete_graph_nodes(app: &App, nodes: &[(String, Option<String>)]) -> DeleteNodesOutcome {
	let mut outcome = DeleteNodesOutcome { deleted: Vec::new(), error: None };
	let mut changed: Vec<Option<&str>> = Vec::new();
	for (id, scope) in nodes {
		let scope = scope.as_deref();
		match delete_graph_node(app, id, scope) {
			Ok(was_there) => {
				outcome.deleted.push(id.clone());
				if was_there && !changed.contains(&scope) {
					changed.push(scope);
				}
			}
			Err(why) => {
				outcome.error = Some(why);
				break;
			}
		}
	}
	if !changed.is_empty() {
		app.events.emit(EventKind::RecordChanged, json!({}));
	}
	for space_id in changed.into_iter().flatten() {
		app.events.emit(EventKind::GraphChanged, json!({ "spaceId": space_id }));
	}
	outcome
}

/// Deletes one node (or one `arg_` chain) and every chain naming it, in one ledger rewrite, and
/// says whether it was there. Refused while any extraction is registered: a run in flight could
/// re-add to the dying node. Topic grouping only reads facts, so it never blocks.
fn delete_graph_node(app: &App, node_id: &str, scope: Option<&str>) -> Result<bool, String> {
	if runs(app).statuses().iter().any(|run| run.kind != RunKind::Topics) {
		return Err("godspeed is still adding to your graph. Try again when the teacher's sheet lists nothing running.".to_owned());
	}
	app.stores.graphs.apply(scope, |ledgers| {
		Ok(match delete_node_traces(ledgers, node_id) {
			Some((_, delta)) => (true, delta),
			None => (false, GraphDelta::default()),
		})
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn node(id: &str, at: &str) -> Json {
		json!({ "id": id, "name": id.to_uppercase(), "statement": format!("{id} holds."), "aliases": [], "createdAt": at, "provenance": [] })
	}

	#[test]
	fn a_node_not_there_counts_as_deleted_and_changes_nothing() {
		let root = scratch_dir("delete-gone");
		let app = test_app(&root);
		let mut events = app.events.subscribe();
		let outcome = delete_graph_nodes(&app, &[("n_missing".to_owned(), None)]);
		assert_eq!(outcome, DeleteNodesOutcome { deleted: vec!["n_missing".to_owned()], error: None });
		assert!(events.try_recv().is_err(), "no page has anything to read again");
	}

	#[test]
	fn deleted_nodes_are_told_once_for_each_space() {
		let root = scratch_dir("delete-told");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let space = Some(space_id.clone());
		for (id, scope) in [("a", space.as_deref()), ("b", space.as_deref()), ("c", None)] {
			app.stores.graphs.append(scope, Ledger::Nodes, &node(id, "2026-01-01T00:00:00.000Z")).unwrap();
		}
		let mut events = app.events.subscribe();
		let outcome = delete_graph_nodes(&app, &[("a".to_owned(), space.clone()), ("b".to_owned(), space), ("c".to_owned(), None)]);
		assert_eq!(outcome, DeleteNodesOutcome { deleted: ["a", "b", "c"].map(str::to_owned).to_vec(), error: None });
		let told: Vec<(EventKind, Json)> = std::iter::from_fn(|| events.try_recv().ok()).map(|event| (event.kind, event.payload)).collect();
		assert_eq!(told, [(EventKind::RecordChanged, json!({})), (EventKind::GraphChanged, json!({ "spaceId": space_id }))]);
	}

	#[tokio::test]
	async fn search_without_a_query_gives_the_newest_facts_and_caps_the_chains() {
		let root = scratch_dir("search-graph");
		let app = test_app(&root);
		let empty = json!({ "totalFacts": 0, "facts": [], "chains": [] });
		assert_eq!(search_graph(&app, None, None, 8).await.unwrap(), empty);
		assert_eq!(search_graph(&app, None, Some("limits"), 8).await.unwrap(), empty);

		for (id, at) in [("a", "2026-01-01T00:00:00.000Z"), ("c", "2026-01-03T00:00:00.000Z"), ("b", "2026-01-02T00:00:00.000Z"), ("d", "2025-12-31T00:00:00.000Z")] {
			app.stores.graphs.append(None, Ledger::Nodes, &node(id, at)).unwrap();
		}
		// arg_3 touches neither picked fact; arg_4 does but is past the cap.
		for (id, premises, conclusion) in [("arg_1", vec!["b", "a"], "c"), ("arg_2", vec!["a"], "b"), ("arg_3", vec!["d"], "a"), ("arg_4", vec!["c"], "a")] {
			app.stores.graphs.append(None, Ledger::Chains, &json!({ "id": id, "premises": premises, "conclusion": conclusion, "createdAt": "2026-01-04T00:00:00.000Z", "provenance": [] })).unwrap();
		}
		let found = search_graph(&app, None, None, 2).await.unwrap();
		assert_eq!(found["totalFacts"], json!(4));
		let fact = |id: &str| json!({ "id": id, "name": id.to_uppercase(), "statement": format!("{id} holds."), "from": "files", "asked": "never" });
		assert_eq!(found["facts"], json!([fact("c"), fact("b")]));
		assert_eq!(found["chains"], json!(["A, B → C", "A → B"]));
		assert_eq!(search_graph(&app, None, Some("  "), 2).await.unwrap(), found);
	}

	#[tokio::test]
	async fn a_found_fact_says_where_it_comes_from_and_his_latest_answer_on_it() {
		let root = scratch_dir("search-graph-marks");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("Limits", Some("study"), None, None, &[]).unwrap();
		let chat_id = chat["id"].as_str().unwrap();
		app.stores.chats
			.save_messages(chat_id, &[
				json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "limits", "question": "Does it converge?" } }], "timestamp": 1 }),
				json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "details": { "kind": "quiz", "correct": false }, "isError": false, "timestamp": 2 }),
			])
			.unwrap();
		let mut asked = node("asked", "2026-01-02T00:00:00.000Z");
		asked.as_obj_mut().unwrap().insert("provenance", json!([{ "chatId": "src_notes", "messageId": "" }, { "chatId": chat_id, "messageId": "m1" }]));
		app.stores.graphs.append(None, Ledger::Nodes, &asked).unwrap();
		let mut read = node("read", "2026-01-01T00:00:00.000Z");
		read.as_obj_mut().unwrap().insert("provenance", json!([{ "chatId": "src_notes", "messageId": "" }]));
		app.stores.graphs.append(None, Ledger::Nodes, &read).unwrap();
		let found = search_graph(&app, None, None, 8).await.unwrap();
		let marks: Vec<(&str, &str, &str)> = found["facts"].items().iter().map(|f| (f["id"].str_or_empty(), f["from"].str_or_empty(), f["asked"].str_or_empty())).collect();
		assert_eq!(marks, [("asked", "both", "wrong"), ("read", "files", "never")], "a fact only read in a file is not one he holds");
	}
}
