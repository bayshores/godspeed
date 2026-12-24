//! The pipeline end to end on real stores in a temporary folder, on a stand-in agent.

use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_base::config::Paths;
use gs_base::events::Events;
use gs_base::locks::Locks;
use gs_base::{clock, fsx, ids};
use gs_core::graph::duplicates::Nearest;
use gs_core::graph::graph::{DerivedGraph, get_graph};
use gs_core::graph::graph_deletion::delete_source_traces;
use gs_json::{Json, json, stringify_pretty};
use gs_runtime::Usage;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_store::Stores;
use gs_store::chats::ChatStore;
use gs_store::graph::{GraphStores, Ledger};
use parking_lot::Mutex;

use super::extraction::{Extraction, ExtractionHost, ExtractionState, ImportOutcome, NotesImportInput};
use super::extraction_runs::ExtractionPhase;
use crate::subagents::job_agent::JobAgent;
use crate::subagents::test_support::{on, results};

pub(super) struct Host {
	pub stores: Stores,
	events: Events,
	locks: Locks,
	pub state: ExtractionState,
	agent: Mutex<FakeAgent>,
	written: Mutex<Vec<Option<String>>>,
	/// How each lesson run ended, and whether the lesson was still claimed when that was told.
	reads: Mutex<Vec<(bool, bool)>>,
	/// The duplicate check's search answer, the same for every proposition.
	similar: Mutex<Result<Nearest, String>>,
	pub dir: PathBuf,
}

impl ExtractionHost for Host {
	fn chats(&self) -> &ChatStore {
		&self.stores.chats
	}
	fn graphs(&self) -> &Arc<GraphStores> {
		&self.stores.graphs
	}
	fn events(&self) -> &Events {
		&self.events
	}
	fn locks(&self) -> &Locks {
		&self.locks
	}
	fn state(&self) -> &ExtractionState {
		&self.state
	}
	fn job_agent(&self) -> Arc<dyn JobAgent> {
		on(self.agent())
	}
	fn on_lesson_read(&self, chat_id: &str, failed: bool) {
		self.reads.lock().push((failed, self.state.runs.in_flight(chat_id)));
	}
	fn on_graph_written(&self, scope: Option<&str>) {
		self.written.lock().push(scope.map(str::to_owned));
	}
	/// Every existing idea, in ledger order.
	fn related_facts<'a>(&'a self, _scope: Option<&'a str>, nodes: &'a [Json], _text: &'a str, limit: usize) -> BoxFuture<'a, Result<Vec<String>, String>> {
		Box::pin(async move { Ok(nodes.iter().filter_map(|n| n["id"].as_str().map(str::to_owned)).take(limit).collect()) })
	}
	fn similar_facts<'a>(&'a self, _scope: Option<&'a str>, _nodes: &'a [Json], new: &'a [Json], _limit: usize) -> BoxFuture<'a, Result<Vec<Nearest>, String>> {
		let answer = self.similar.lock().clone();
		Box::pin(async move { answer.map(|scores| vec![scores; new.len()]) })
	}
}

impl Drop for Host {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

impl Host {
	/// The stand-in agent the jobs to come run on.
	pub fn agent(&self) -> FakeAgent {
		self.agent.lock().clone()
	}

	/// A new stand-in with no turns, so turns left over from earlier never play for later jobs.
	pub fn new_agent(&self) -> FakeAgent {
		let agent = FakeAgent::default();
		*self.agent.lock() = agent.clone();
		agent
	}
}

pub(super) fn host() -> Arc<Host> {
	let dir = std::env::temp_dir().join(ids::bytes_hex("gs-extraction-test", 6));
	let paths = Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.clone());
	let (events, locks) = (Events::new(), Locks::new());
	let stores = Stores::new(&paths, &events, &locks);
	Arc::new(Host { stores, events, locks, state: ExtractionState::default(), agent: Mutex::new(FakeAgent::default()), written: Mutex::new(Vec::new()), reads: Mutex::new(Vec::new()), similar: Mutex::new(Ok(Vec::new())), dir })
}

/// What one model call costs in these tests.
pub(super) const USED: Usage = Usage { input: 1000, cached: 600, written: 0, output: 80 };

/// One model call that submits `findings`.
pub(super) fn submit(findings: Json) -> Vec<FakeStep> {
	vec![FakeStep::Usage(USED), FakeStep::Tool { name: "submit_findings".to_owned(), args: findings }]
}

/// One model call that only writes `text`.
pub(super) fn says(text: &str) -> Vec<FakeStep> {
	vec![FakeStep::Usage(USED), FakeStep::Text(text.to_owned())]
}

/// A lesson with one long teacher reply per topic (each about 2,300 tokens).
fn write_lesson(host: &Host, id: &str, topics: usize) {
	let mut messages = Vec::new();
	for i in 0..topics {
		messages.push(json!({ "id": format!("msg_u{i}"), "role": "user", "content": "Explain.", "timestamp": 1 }));
		messages.push(json!({ "id": format!("msg_t{i}"), "role": "assistant", "content": [{ "type": "text", "text": format!("Topic {i} goes like this. ").repeat(400) }], "stopReason": "stop", "timestamp": 2 }));
	}
	let record = json!({ "id": id, "title": "Sorting", "createdAt": "2026-11-09T19:00:00.000Z", "updatedAt": "2026-11-09T19:03:00.000Z", "messages": messages, "kind": "study", "version": 1 });
	let file = host.dir.join("data").join("chats").join(format!("{id}.json"));
	std::fs::create_dir_all(file.parent().unwrap()).unwrap();
	fsx::write_text_atomic(&file, &stringify_pretty(&record, "\t")).unwrap();
}

pub(super) fn read_graph(graphs: &GraphStores, scope: Option<&str>) -> DerivedGraph {
	let nodes = graphs.read(scope, Ledger::Nodes).unwrap();
	let chains = graphs.read(scope, Ledger::Chains).unwrap();
	get_graph(&nodes, &chains)
}

#[tokio::test]
async fn a_long_lesson_goes_in_parts_and_a_failed_part_stays_uncovered() {
	let host = host();
	write_lesson(&host, "chat_parts", 3);
	let agent = host.agent();
	agent.push(submit(json!({ "propositions": [{ "id": "p1", "name": "Merge", "statement": "Merging is linear.", "messageId": "msg_t0" }], "chains": [], "reteaches": [] })));
	// Part 2: an anchor from part 1 is refused, then a good submit lands.
	let refused = submit(json!({ "propositions": [{ "id": "p1", "name": "Q", "statement": "Quick.", "messageId": "msg_t0" }], "chains": [], "reteaches": [] }));
	agent.push([refused, submit(json!({ "propositions": [{ "id": "p1", "name": "Q", "statement": "Quick.", "messageId": "msg_t1" }], "chains": [], "reteaches": [] }))].concat());
	// Part 3: text only, and nothing after the reminder, so it fails on its own.
	agent.push(says("Heaps are trees."));
	let extraction = Extraction::new(host.clone());
	let stats = extraction.run_extraction("chat_parts").await.unwrap();
	assert_eq!(stats, json!({ "nodes": 2, "chains": 0 }));

	let graph = read_graph(&host.stores.graphs, None);
	assert_eq!(graph.nodes.len(), 2);
	assert_eq!(graph.nodes[1]["provenance"], json!([{ "chatId": "chat_parts", "messageId": "msg_t1" }]));
	let coverage = host.stores.graphs.read(None, Ledger::Coverage).unwrap();
	assert_eq!(coverage.len(), 2, "the failed part stays uncovered");
	assert_eq!(results(&agent).len(), 3, "part 1 submits once, part 2 twice, part 3 never");
	assert!(host.state.runs.statuses().is_empty());
	assert!(!host.state.runs.in_flight("chat_parts"));
	assert_eq!(*host.written.lock(), vec![None]);
	assert_eq!(*host.reads.lock(), [(true, true)], "part 3 is still to be read");

	// What is left goes as one part; then nothing is left.
	host.agent().push(submit(json!({ "propositions": [{ "id": "h", "name": "Heap", "statement": "Smallest on top.", "messageId": "msg_t2" }], "chains": [], "reteaches": [] })));
	assert_eq!(extraction.run_extraction("chat_parts").await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(extraction.run_extraction("chat_parts").await.unwrap(), json!({ "nodes": 0, "chains": 0 }));
	assert_eq!(extraction.run_extraction("chat_nope").await, Err("Chat not found: chat_nope".to_owned()));
	assert_eq!(host.reads.lock()[1..], [(false, true), (false, true), (true, true)]);
	assert_eq!(*host.written.lock(), vec![None, None], "only a run that merged something changed the graph");
}

#[tokio::test]
async fn a_lesson_run_that_only_fails_or_is_stopped_asks_for_no_grouping() {
	let host = host();
	write_lesson(&host, "chat_stopped", 1);
	let extraction = Extraction::new(host.clone());
	host.agent().push(vec![FakeStep::Fail("The model is down.".to_owned())]);
	assert_eq!(extraction.run_extraction("chat_stopped").await.unwrap(), json!({ "nodes": 0, "chains": 0 }));

	let held = host.state.graph_lock_for_tests().await;
	let run = gs_base::tasks::spawn("test", {
		let extraction = extraction.clone();
		async move { extraction.run_extraction("chat_stopped").await }
	});
	let stopped = async {
		while !host.state.runs.abort_extraction("chat_stopped") {
			clock::sleep(1).await;
		}
		run.await
	};
	clock::within(4_000, stopped).await.expect("the run ends").unwrap().unwrap();
	drop(held);
	assert_eq!(*host.reads.lock(), [(true, true), (false, true)], "a stopped run has not failed");
	assert!(host.written.lock().is_empty());
}

#[tokio::test]
async fn notes_import_in_chunks_reports_partial_failures() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	let long = (0..142).map(|i| format!("Line {i:03} {}", "alpha beta gamma delta ".repeat(6))).collect::<Vec<_>>().join("\n");
	host.agent().push(submit(json!({ "propositions": [{ "id": "p1", "name": "Alpha", "statement": "Alpha first.", "messageId": "stray" }], "chains": [], "reteaches": [] })));
	host.agent().push(says("I cannot read this."));
	let input = NotesImportInput { file_path: "notes/half.md".into(), text: long, scope: None, source_id: None, may_be_space_info: false };
	let err = extraction.import_notes(input).await.unwrap_err();
	assert_eq!((err.outcome, err.message.as_str()), (ImportOutcome::Partial, "the extractor never submitted findings"));
	assert_eq!(err.partial_stats, json!({ "nodes": 1, "chains": 0 }));
	let graph = read_graph(&host.stores.graphs, None);
	let source_id = format!("src_{}", &gs_base::hash::sha256_text("notes/half.md")[..12]);
	assert_eq!(graph.nodes[0]["provenance"], json!([{ "chatId": source_id, "messageId": "" }]), "notes provenance is file-level");
	let sources = host.stores.graphs.read_sources(None).unwrap();
	assert_eq!(sources[0]["filePath"], Json::from("notes/half.md"));

	// An empty file completes with nothing to read.
	let empty = NotesImportInput { file_path: "notes/empty.md".into(), text: "  \n".into(), scope: None, source_id: None, may_be_space_info: false };
	assert_eq!(extraction.import_notes(empty).await.unwrap(), json!({ "nodes": 0, "chains": 0 }));
}

#[tokio::test]
async fn a_reason_shared_by_several_failed_parts_is_named_once() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	// Long enough for three parts.
	let input = || NotesImportInput { file_path: "notes/long.md".into(), text: vec!["alpha beta ".repeat(1200); 3].join("\n"), scope: None, source_id: None, may_be_space_info: false };
	let fail_with = |whys: [&str; 3]| {
		let agent = host.new_agent();
		for why in whys {
			agent.push(vec![FakeStep::Fail(why.to_owned())]);
		}
	};

	fail_with(["Claude Code isn't signed in."; 3]);
	let err = extraction.import_notes(input()).await.unwrap_err();
	assert_eq!((err.outcome, err.message.as_str()), (ImportOutcome::Failed, "Claude Code isn't signed in."));
	assert_eq!(host.agent().sent().iter().filter(|m| m["type"].as_str() == Some("open")).count(), 3, "every part ran");

	fail_with(["overloaded", "the connection dropped", "overloaded"]);
	let err = extraction.import_notes(input()).await.unwrap_err();
	assert_eq!((err.outcome, err.message.as_str()), (ImportOutcome::Failed, "overloaded; the connection dropped"));
}

#[tokio::test]
async fn logistics_are_not_extracted_and_a_busy_source_is_refused() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	host.agent().push(submit(json!({ "propositions": [], "chains": [], "reteaches": [], "spaceInfo": true })));
	let input = |text: &str| NotesImportInput { file_path: "syllabus.md".into(), text: text.into(), scope: None, source_id: Some("src_fixed".into()), may_be_space_info: true };
	assert_eq!(extraction.import_notes(input("Office hours moved.")).await.unwrap(), json!({ "nodes": 0, "chains": 0, "spaceInfo": true }));

	assert!(host.state.runs.claim("src_fixed"));
	let err = extraction.import_notes(input("again")).await.unwrap_err();
	assert_eq!(err.outcome, ImportOutcome::Busy);
}

#[tokio::test]
async fn an_abort_while_waiting_for_the_graph_lock_ends_the_import() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	let held = host.state.graph_lock_for_tests().await;
	let run = gs_base::tasks::spawn("test", {
		let extraction = extraction.clone();
		async move { extraction.import_notes(NotesImportInput { file_path: "a.md".into(), text: "x".into(), scope: None, source_id: Some("src_a".into()), may_be_space_info: false }).await }
	});
	while host.state.runs.get("src_a").is_none_or(|r| r.phase != ExtractionPhase::Waiting) {
		tokio::task::yield_now().await;
	}
	assert!(host.state.runs.abort_extraction("src_a"));
	let err = run.await.unwrap().unwrap_err();
	assert_eq!((err.outcome, err.message.as_str()), (ImportOutcome::Aborted, "extraction aborted while waiting for the graph lock"));
	drop(held);
	assert!(host.state.runs.statuses().is_empty());
}

#[tokio::test]
async fn a_lesson_run_that_ends_early_lets_go_of_its_claim() {
	let host = host();
	write_lesson(&host, "chat_dropped", 1);
	let extraction = Extraction::new(host.clone());
	let held = host.state.graph_lock_for_tests().await;
	let run = gs_base::tasks::spawn("test", {
		let extraction = extraction.clone();
		async move { extraction.run_extraction("chat_dropped").await }
	});
	while host.state.runs.get("chat_dropped").is_none_or(|r| r.phase != ExtractionPhase::Waiting) {
		tokio::task::yield_now().await;
	}
	// Its task goes away mid-run, as it would on a panic.
	run.abort();
	assert!(run.await.unwrap_err().is_cancelled());
	drop(held);
	assert_eq!(*host.reads.lock(), [(true, true)], "a run that panics has failed, told while the lesson is still claimed");
	assert!(!host.state.runs.in_flight("chat_dropped"));
	assert!(host.state.runs.statuses().is_empty());
}

#[tokio::test]
async fn cancelling_import_notes_releases_claim_so_a_retry_is_not_busy() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	let held = host.state.graph_lock_for_tests().await;
	let run = gs_base::tasks::spawn("test", {
		let extraction = extraction.clone();
		async move { extraction.import_notes(notes_input("src_dropped")).await }
	});
	while host.state.runs.get("src_dropped").is_none_or(|r| r.phase != ExtractionPhase::Waiting) {
		tokio::task::yield_now().await;
	}
	assert!(host.state.runs.in_flight("src_dropped"));
	// Dropping/aborting the future mid-import must release `in_flight` and clear its run status.
	run.abort();
	assert!(run.await.unwrap_err().is_cancelled());
	drop(held);
	assert!(!host.state.runs.in_flight("src_dropped"));
	assert!(host.state.runs.statuses().is_empty());

	// A follow-up import for the same source id succeeds rather than returning ImportOutcome::Busy.
	host.agent().push(submit(merging("Merging")));
	assert_eq!(extraction.import_notes(notes_input("src_dropped")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
}

fn notes_input(source_id: &str) -> NotesImportInput {
	NotesImportInput { file_path: format!("{source_id}.md"), text: "Merging two sorted lists is linear.".into(), scope: None, source_id: Some(source_id.into()), may_be_space_info: false }
}

fn merging(name: &str) -> Json {
	json!({ "propositions": [{ "id": "p1", "name": name, "statement": "Merging two sorted lists takes linear time." }], "chains": [], "reteaches": [] })
}

/// How many times the stand-in submitted since `seen` of its submits, which moves on to them all.
fn submits_since(host: &Host, seen: &mut usize) -> usize {
	let made = results(&host.agent()).len() - *seen;
	*seen += made;
	made
}

#[tokio::test]
async fn a_likely_duplicate_gets_one_notice_and_the_existing_fact_is_credited() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	host.agent().push(submit(merging("Merging")));
	assert_eq!(extraction.import_notes(notes_input("src_a")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(submits_since(&host, &mut 0), 1, "nothing to compare with: one step");
	let existing = read_graph(&host.stores.graphs, None).nodes[0]["id"].as_str().unwrap().to_owned();

	let agent = host.new_agent();
	agent.push([submit(merging(" merging ")), submit(json!({ "propositions": [], "chains": [], "reteaches": [existing] }))].concat());
	assert_eq!(extraction.import_notes(notes_input("src_b")).await.unwrap(), json!({ "nodes": 0, "chains": 0 }));
	let notice = results(&agent)[0].clone();
	assert_eq!(notice["isError"], Json::Bool(false), "a notice is not a refusal");
	assert_eq!(notice["endTurn"], Json::Bool(false), "the submit after it is final");
	let text = notice["content"][0]["text"].as_str().unwrap();
	assert!(text.starts_with("Possible duplicates: the graph may already hold these ideas.\n  p1 |  merging \n    n_"), "{text}");
	assert!(text.contains(" | Merging | Merging two sorted lists takes linear time.\n"), "{text}");
	assert_eq!(results(&agent).len(), 2);
	let graph = read_graph(&host.stores.graphs, None);
	assert_eq!(graph.nodes.len(), 1);
	assert!(graph.nodes[0]["provenance"].items().iter().any(|p| p["chatId"] == Json::from("src_b")), "{}", gs_json::stringify(&graph.nodes[0]));
}

#[tokio::test]
async fn facts_removed_while_a_lesson_is_read_keep_what_the_lesson_taught() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	host.agent().push(submit(merging("Merging")));
	extraction.import_notes(notes_input("src_a")).await.unwrap();
	let fact = read_graph(&host.stores.graphs, None).nodes[0]["id"].as_str().unwrap().to_owned();

	write_lesson(&host, "chat_reads", 1);
	let agent = host.new_agent();
	let go_on = Arc::new(tokio::sync::Notify::new());
	let findings = json!({
		"propositions": [{ "id": "p1", "name": "Halving", "statement": "Halving takes log n rounds.", "messageId": "msg_t0" }, { "id": "p2", "name": "Merge sort", "statement": "Merge sort takes n log n time.", "messageId": "msg_t0" }],
		"chains": [{ "premises": ["p1", fact], "conclusion": "p2" }],
		"reteaches": [fact],
		"tests": [{ "messageId": "msg_t0", "ids": [fact] }],
	});
	agent.push([vec![FakeStep::Hold(go_on.clone())], submit(findings)].concat());
	let run = gs_base::tasks::spawn("test", {
		let extraction = extraction.clone();
		async move { extraction.run_extraction("chat_reads").await }
	});
	let asked = async {
		while !agent.sent().iter().any(|m| m["type"].as_str() == Some("send")) {
			clock::sleep(1).await;
		}
	};
	clock::within(4_000, asked).await.expect("the lesson is read");
	host.stores.graphs.apply(None, |ledgers| delete_source_traces(ledgers, "src_a")).unwrap();
	assert!(read_graph(&host.stores.graphs, None).nodes.is_empty());
	go_on.notify_one();
	let stats = clock::within(4_000, run).await.expect("the run ends").unwrap().unwrap();
	assert_eq!(stats, json!({ "nodes": 2, "chains": 1 }));

	let graph = read_graph(&host.stores.graphs, None);
	let kept = graph.nodes.iter().find(|n| n["id"].as_str() == Some(fact.as_str())).expect("the lesson taught it too");
	assert_eq!(kept["name"], json!("Merging"));
	assert_eq!(kept["provenance"], json!([{ "chatId": "chat_reads", "messageId": "" }, { "chatId": "chat_reads", "messageId": "msg_t0" }]));
	assert_eq!(graph.chains[0]["premises"].items().len(), 2);
	assert_eq!(results(&agent).len(), 1, "the model is asked once");
	assert!(!host.stores.graphs.read(None, Ledger::Coverage).unwrap().is_empty());
}

#[tokio::test]
async fn the_submit_after_a_notice_is_final_and_a_failed_search_skips_the_check() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	host.agent().push(submit(merging("Merging")));
	extraction.import_notes(notes_input("src_a")).await.unwrap();
	let existing = read_graph(&host.stores.graphs, None).nodes[0]["id"].as_str().unwrap().to_owned();
	let mut seen = results(&host.agent()).len();

	// A near-equal embedding under another name, then the same submit again.
	*host.similar.lock() = Ok(vec![(existing.clone(), 0.95)]);
	host.agent().push([submit(merging("Linear merge")), submit(merging("Linear merge"))].concat());
	assert_eq!(extraction.import_notes(notes_input("src_b")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(submits_since(&host, &mut seen), 2);

	// Below the threshold under another name: accepted at once.
	*host.similar.lock() = Ok(vec![(existing, 0.9)]);
	host.agent().push(submit(merging("Merge cost")));
	assert_eq!(extraction.import_notes(notes_input("src_c")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(submits_since(&host, &mut seen), 1);

	// The search failed: even the same name goes through.
	*host.similar.lock() = Err("The search model is missing".to_owned());
	host.agent().push(submit(merging("Merging")));
	assert_eq!(extraction.import_notes(notes_input("src_d")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(submits_since(&host, &mut seen), 1);
	assert_eq!(read_graph(&host.stores.graphs, None).nodes.len(), 4);
}

#[tokio::test]
async fn a_notice_leaves_every_retry_for_rule_failures() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	host.agent().push(submit(merging("Merging")));
	extraction.import_notes(notes_input("src_a")).await.unwrap();
	let mut seen = results(&host.agent()).len();
	let broken = json!({ "propositions": [], "chains": [], "reteaches": ["n_missing"] });
	// A rule failure, the notice, two more rule failures, then a good submit: five calls.
	host.agent().push([submit(broken.clone()), submit(merging("Merging")), submit(broken.clone()), submit(broken), submit(merging("Merging"))].concat());
	assert_eq!(extraction.import_notes(notes_input("src_b")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	assert_eq!(submits_since(&host, &mut seen), 5);
}

#[tokio::test]
async fn extractor_disallows_builtin_shell_and_file_tools() {
	let host = host();
	let extraction = Extraction::new(host.clone());
	let agent = host.agent();
	agent.push(submit(merging("Merging")));
	assert_eq!(extraction.import_notes(notes_input("src_lockout")).await.unwrap(), json!({ "nodes": 1, "chains": 0 }));
	let open = agent.sent().into_iter().find(|m| m["type"].as_str() == Some("open")).expect("open message");
	assert_eq!(open["builtinTools"], json!([]), "extractor allows no built-in shell or file tools");
	assert!(open.get("disallowedTools").is_none(), "block-list is replaced by builtinTools allow-list");
}
