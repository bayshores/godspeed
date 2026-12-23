//! Topic grouping (server/topics.ts): when an extraction writes a space graph, or a space's file
//! queue drains, a grouping run is asked for. Requests are debounced (20 s on the app clock) and
//! single-flight per space (a request during a run queues exactly one more). A run is skipped with
//! fewer than 4 facts, the graph off, files still waiting or being read, or the same fact set as
//! the last snapshot. The first grouping and the one after a file import group every fact. Any
//! other run keeps the topics: each new fact joins its chain neighbors' topic with no model call,
//! and only facts with no grouped neighbor go to the grouper, alone. A model run shows in the
//! activity dock (kind "topics") and runs on the learner's agent. Every run appends one full
//! snapshot to the graph's topics.jsonl. A run that fails is asked for again after a wait.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_agent::extraction::topic_grouper::{TopicGrouperInput, group_topics};
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::{clock, time};
use gs_core::spaces::file_state::FileStatus;
use gs_core::graph::topics::{MIN_FACTS_FOR_TOPICS, place_new_facts, resolve_topics, same_fact_set};
use gs_json::{Json, json};
use gs_store::graph::Ledger;
use parking_lot::Mutex;
use tokio::task::JoinHandle;

use super::extraction_runs::runs;
use super::graph::graph_of;
use crate::App;
use crate::jobs::job_agent::job_agent;

/// How long the scheduler waits for more graph writes before running.
const TOPIC_GROUPING_DEBOUNCE_MS: i64 = 20_000;
/// How long after a failed run the space is asked for again. Each failure in a row doubles the
/// wait, up to the most: a run can send every fact, and one that always fails would use up the
/// learner's plan.
const FIRST_RETRY_MS: i64 = 10 * 60_000;
const MOST_RETRY_MS: i64 = 4 * 60 * 60_000;

#[derive(Default)]
struct Inner {
	timers: HashMap<String, JoinHandle<()>>,
	running: HashSet<String>,
	/// Spaces asked for again while running: one more run follows.
	again: HashSet<String>,
	/// Spaces whose next run groups every fact: a file import changed what the graph holds.
	whole: HashSet<String>,
	/// Spaces whose last run failed.
	failed: HashMap<String, Retry>,
}

/// When a space whose grouping failed is asked for again.
struct Retry {
	due: i64,
	/// How long the wait is in all.
	wait: i64,
}

#[derive(Default)]
pub(crate) struct TopicGrouping(Mutex<Inner>);

/// The dock and abort key of a space's grouping run.
fn topic_run_key(space_id: &str) -> String {
	format!("topics:{space_id}")
}

/// True while a grouping run for the space is going.
pub(crate) fn topic_grouping_running(app: &App, space_id: &str) -> bool {
	app.graph.topics.0.lock().running.contains(space_id)
}

/// True while a grouping run for the space waits to start or is going.
pub(crate) fn topic_grouping_pending(app: &App, space_id: &str) -> bool {
	let inner = app.graph.topics.0.lock();
	inner.timers.contains_key(space_id) || inner.running.contains(space_id)
}

/// Asks for a grouping run 20 s from now; a later request starts the wait over.
pub fn schedule_topic_grouping(app: &Arc<App>, space_id: &str) {
	let timer = gs_base::tasks::spawn("topics", {
		let (app, space_id) = (app.clone(), space_id.to_owned());
		async move {
			clock::sleep(TOPIC_GROUPING_DEBOUNCE_MS).await;
			{
				let mut inner = app.graph.topics.0.lock();
				if inner.timers.get(&space_id).is_some_and(|timer| timer.id() == tokio::task::id()) {
					inner.timers.remove(&space_id);
				}
			}
			run_single_flight(&app, &space_id);
		}
	});
	if let Some(prev) = app.graph.topics.0.lock().timers.insert(space_id.to_owned(), timer) {
		prev.abort();
	}
}

/// Asks for a run that groups every fact, after a file import.
pub(crate) fn schedule_whole_topic_grouping(app: &Arc<App>, space_id: &str) {
	app.graph.topics.0.lock().whole.insert(space_id.to_owned());
	schedule_topic_grouping(app, space_id);
}

/// Asks again for the groupings that failed and whose wait is over at `now_ms`. A closed space's
/// waits until it is open. The wait is kept out of `timers`, so it holds back none of the space's
/// notes (`topic_grouping_pending`).
pub(crate) fn retry_failed_groupings(app: &Arc<App>, now_ms: i64) {
	let due: Vec<String> = {
		let inner = app.graph.topics.0.lock();
		let is_due = |space_id: &str, retry: &Retry| now_ms >= retry.due && !inner.timers.contains_key(space_id) && !inner.running.contains(space_id);
		inner.failed.iter().filter(|(space_id, retry)| is_due(space_id, retry)).map(|(space_id, _)| space_id.clone()).collect()
	};
	for space_id in due {
		if app.stores.spaces.get_space(&space_id).is_none_or(|space| !space["closed"].truthy()) {
			schedule_topic_grouping(app, &space_id);
		}
	}
}

/// Drops a pending run and stops a running one (the space is being deleted).
pub(crate) fn cancel_topic_grouping(app: &App, space_id: &str) {
	{
		let mut inner = app.graph.topics.0.lock();
		if let Some(timer) = inner.timers.remove(space_id) {
			timer.abort();
		}
		inner.again.remove(space_id);
		inner.whole.remove(space_id);
		inner.failed.remove(space_id);
	}
	runs(app).abort_extraction(&topic_run_key(space_id));
}

fn run_single_flight(app: &Arc<App>, space_id: &str) {
	{
		let mut inner = app.graph.topics.0.lock();
		if inner.running.contains(space_id) {
			inner.again.insert(space_id.to_owned());
			return;
		}
		inner.running.insert(space_id.to_owned());
	}
	let (app, space_id) = (app.clone(), space_id.to_owned());
	detach("topics", async move {
		let result = group_once(&app, &space_id).await;
		let again = {
			let mut inner = app.graph.topics.0.lock();
			inner.running.remove(&space_id);
			let last = inner.failed.remove(&space_id);
			if let Err(err) = result {
				eprintln!("[topics {space_id}] grouping failed: {err}");
				let wait = last.map_or(FIRST_RETRY_MS, |last| (last.wait * 2).min(MOST_RETRY_MS));
				inner.failed.insert(space_id.clone(), Retry { due: clock::now_ms() + wait, wait });
			}
			inner.again.remove(&space_id)
		};
		if again {
			run_single_flight(&app, &space_id);
		} else {
			// A notes block this run did not carry goes on its own now.
			crate::vault::send_waiting(&app);
		}
	});
}

async fn group_once(app: &Arc<App>, space_id: &str) -> Result<(), String> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return Ok(()) };
	let Some(space_name) = record["name"].as_str() else { return Ok(()) };
	if !app.stores.settings.effective_settings()?["graph"]["enabled"].truthy() {
		return Ok(());
	}
	// Grouping reads the whole graph, so a space importing many files groups once, at the end.
	if record["files"].items().iter().any(|f| FileStatus::of(f).is_some_and(FileStatus::is_waiting)) {
		return Ok(());
	}
	let scope = Some(space_id);
	let graph = graph_of(app, scope)?;
	if graph.nodes.len() < MIN_FACTS_FOR_TOPICS {
		return Ok(());
	}
	let fact_ids: Vec<String> = graph.nodes.iter().map(|f| f["id"].str_or_empty().to_owned()).collect();
	let last = app.stores.graphs.read_topics(scope)?;
	if same_fact_set(last.as_ref(), &fact_ids) {
		app.graph.topics.0.lock().whole.remove(space_id);
		return Ok(());
	}

	let current: Vec<Json> = resolve_topics(last.as_ref(), &fact_ids).into_iter().filter(|t| !t["ungrouped"].truthy()).collect();
	// This run takes the ask, so an import that ends while the model works asks again.
	let asked_whole = app.graph.topics.0.lock().whole.remove(space_id);
	let whole = current.is_empty() || asked_whole;
	let (current, loose) = if whole {
		(current, None)
	} else {
		let (placed, loose) = place_new_facts(&current, &fact_ids, &graph.chains);
		if loose.is_empty() {
			let _guard = app.locks.lock(LockKey::Space(space_id));
			return write_topics(app, space_id, placed);
		}
		(placed, Some(loose))
	};

	let run_key = topic_run_key(space_id);
	let abort = runs(app).start_background_graph_run(&app.events, &run_key, &format!("Topic grouping: {space_name}"));
	let taken = crate::vault::take_block(app, space_id).await;
	let input = TopicGrouperInput {
		space_name: space_name.to_owned(),
		facts: graph.nodes.iter().map(|f| json!({ "id": f["id"], "name": f["name"], "statement": f["statement"] })).collect(),
		chains: graph.chains,
		current,
		loose,
		abort: Some(abort.clone()),
		notes: taken.as_ref().map(|t| t.riding()),
	};
	let grouped = group_topics(job_agent(app).as_ref(), input).await;
	let answered = grouped.is_ok();
	if let Some(taken) = taken {
		taken.done(app, answered);
	}
	// The space lock: a space delete that stopped this run finishes before the run ends.
	let _guard = app.locks.lock(LockKey::Space(space_id));
	let result = match grouped {
		// Stopped while waiting or mid-run: nothing to write. A run the agent ended by itself failed.
		Err(_) if abort.is_aborted() => Ok(()),
		Err(err) => Err(err.to_string()),
		Ok(topics) => write_topics(app, space_id, topics),
	};
	// Nothing was written, so the next run still has to group every fact. A deleted space has none.
	let written = answered && result.is_ok();
	if asked_whole && !written && app.stores.spaces.get_space(space_id).is_some() {
		app.graph.topics.0.lock().whole.insert(space_id.to_owned());
	}
	runs(app).finish_background_graph_run(&app.events, &run_key);
	result
}

/// Appends a grouping as the space's newest snapshot; the caller holds the space lock. A space
/// deleted meanwhile is left alone: its folder is never recreated. The pages that show topics read
/// them again on the event, so it goes out only once the snapshot is saved.
fn write_topics(app: &App, space_id: &str, topics: Vec<Json>) -> Result<(), String> {
	if app.stores.spaces.get_space(space_id).is_none() {
		return Ok(());
	}
	app.stores.graphs.append(Some(space_id), Ledger::Topics, &json!({ "at": time::iso_now(), "topics": topics }))?;
	app.events.emit(EventKind::GraphChanged, json!({ "spaceId": space_id }));
	Ok(())
}

#[cfg(test)]
mod tests {
	use gs_agent::subagents::bg_llm_semaphore::acquire_bg_llm_slot;
	use gs_agent::subagents::job_agent::Priority;
	use gs_base::events::Event;
	use gs_runtime::fake::{FakeAgent, FakeStep};
	use gs_store::graph::Ledger;
	use tokio::sync::mpsc::UnboundedReceiver;

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};

	fn fact(id: &str) -> Json {
		json!({ "id": id, "name": id, "statement": format!("{id} holds."), "aliases": [], "createdAt": "t", "provenance": [{ "chatId": "c", "messageId": "" }] })
	}

	/// A space whose graph holds four facts and no topics yet.
	fn space_with_facts(app: &App) -> String {
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		for id in ["n_a", "n_b", "n_c", "n_d"] {
			app.stores.graphs.append(Some(&space_id), Ledger::Nodes, &fact(id)).unwrap();
		}
		space_id
	}

	fn asked_whole(app: &App, space_id: &str) -> bool {
		app.graph.topics.0.lock().whole.contains(space_id)
	}

	/// The spaces the queued events say have a changed graph, in order.
	fn graphs_changed(events: &mut UnboundedReceiver<Event>) -> Vec<String> {
		std::iter::from_fn(|| events.try_recv().ok())
			.filter(|event| event.kind == EventKind::GraphChanged)
			.map(|event| event.payload["spaceId"].str_or_empty().to_owned())
			.collect()
	}

	/// The grouper's turn that puts every fact it is given in one topic.
	fn submits(members: &[&str]) -> Vec<FakeStep> {
		vec![FakeStep::Tool { name: "submit_topics".to_owned(), args: json!({ "topics": [{ "name": "Lines", "members": members.to_vec() }] }) }]
	}

	#[tokio::test]
	async fn an_import_that_ends_during_a_run_still_gets_its_whole_grouping() {
		let root = scratch_dir("topics-whole-asked");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let agent = FakeAgent::new(vec![submits(&["n_a", "n_b", "n_c", "n_d"]), submits(&["n_a", "n_b", "n_c", "n_d", "n_e"])]);
		use_runtime(&app, agent.runtime());

		// With every job slot taken, the first run has read the graph and waits for the model.
		let mut slots = Vec::new();
		for _ in 0..3 {
			slots.push(acquire_bg_llm_slot(&app.jobs.pool, Priority::Own, None).await.unwrap());
		}
		let first = gs_base::tasks::spawn("test", {
			let (app, space_id) = (app.clone(), space_id.clone());
			async move { group_once(&app, &space_id).await }
		});
		while runs(&app).statuses().is_empty() {
			tokio::task::yield_now().await;
		}
		app.stores.graphs.append(Some(&space_id), Ledger::Nodes, &fact("n_e")).unwrap();
		schedule_whole_topic_grouping(&app, &space_id);
		drop(slots);
		first.await.unwrap().unwrap();
		assert!(asked_whole(&app, &space_id), "the run that was already going did not see the import");

		group_once(&app, &space_id).await.unwrap();
		let sent = agent.sent();
		let last = sent.iter().rev().find(|m| m["type"].as_str() == Some("send")).unwrap();
		let prompt = last["content"][0]["text"].str_or_empty();
		assert!(prompt.contains("\n\nFacts (5)"), "every fact is grouped, not only the new one: {prompt}");
		assert!(!asked_whole(&app, &space_id));
	}

	#[tokio::test]
	async fn topics_the_grouper_wrote_are_told_to_the_pages_once() {
		let root = scratch_dir("topics-told");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let agent = FakeAgent::new(vec![submits(&["n_a", "n_b", "n_c", "n_d"])]);
		use_runtime(&app, agent.runtime());
		let mut events = app.events.subscribe();
		group_once(&app, &space_id).await.unwrap();
		assert!(app.stores.graphs.read_topics(Some(&space_id)).unwrap().is_some());
		assert_eq!(graphs_changed(&mut events), [space_id]);
	}

	#[tokio::test]
	async fn a_whole_grouping_that_fails_is_asked_for_again() {
		let root = scratch_dir("topics-whole-fails");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let agent = FakeAgent::new(vec![vec![FakeStep::Fail("The model is down.".to_owned())]]);
		use_runtime(&app, agent.runtime());
		schedule_whole_topic_grouping(&app, &space_id);
		assert!(group_once(&app, &space_id).await.is_err());
		assert!(asked_whole(&app, &space_id));
	}

	/// Starts the grouping the space is asked for without its 20 s wait.
	fn start_now(app: &Arc<App>, space_id: &str) {
		if let Some(timer) = app.graph.topics.0.lock().timers.remove(space_id) {
			timer.abort();
		}
		run_single_flight(app, space_id);
	}

	async fn ended(app: &App, space_id: &str) {
		while topic_grouping_running(app, space_id) {
			tokio::task::yield_now().await;
		}
	}

	#[tokio::test]
	async fn a_failed_grouping_is_asked_for_again_after_a_wait_that_doubles() {
		let root = scratch_dir("topics-retry");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let fails = || vec![FakeStep::Fail("The model is down.".to_owned())];
		let agent = FakeAgent::new(vec![fails(), fails(), submits(&["n_a", "n_b", "n_c", "n_d"])]);
		use_runtime(&app, agent.runtime());
		schedule_topic_grouping(&app, &space_id);
		for wait in [FIRST_RETRY_MS, 2 * FIRST_RETRY_MS] {
			let before = clock::now_ms();
			start_now(&app, &space_id);
			ended(&app, &space_id).await;
			retry_failed_groupings(&app, before + wait - 1);
			assert!(!topic_grouping_pending(&app, &space_id), "the wait is not over, and the space's notes need not wait for it");
			retry_failed_groupings(&app, clock::now_ms() + wait);
			assert!(topic_grouping_pending(&app, &space_id), "nothing asked for the grouping that failed");
		}
		start_now(&app, &space_id);
		ended(&app, &space_id).await;
		assert!(app.stores.graphs.read_topics(Some(&space_id)).unwrap().is_some());
		retry_failed_groupings(&app, clock::now_ms() + MOST_RETRY_MS);
		assert!(!topic_grouping_pending(&app, &space_id), "a grouping that worked is not asked for again");
	}

	#[tokio::test]
	async fn a_failed_grouping_of_a_closed_space_waits_until_it_is_open() {
		let root = scratch_dir("topics-retry-closed");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let agent = FakeAgent::new(vec![vec![FakeStep::Fail("The model is down.".to_owned())]]);
		use_runtime(&app, agent.runtime());
		start_now(&app, &space_id);
		ended(&app, &space_id).await;
		for (closed, asked) in [(true, false), (false, true)] {
			app.stores.spaces.update_space(&space_id, &json!({ "closed": closed })).unwrap();
			retry_failed_groupings(&app, clock::now_ms() + FIRST_RETRY_MS);
			assert_eq!(topic_grouping_pending(&app, &space_id), asked);
		}
	}

	#[tokio::test]
	async fn a_grouping_that_was_stopped_is_not_asked_for_again() {
		let root = scratch_dir("topics-stopped");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let agent = FakeAgent::new(vec![vec![FakeStep::Silence]]);
		use_runtime(&app, agent.runtime());
		start_now(&app, &space_id);
		while !runs(&app).abort_extraction(&topic_run_key(&space_id)) {
			tokio::task::yield_now().await;
		}
		ended(&app, &space_id).await;
		retry_failed_groupings(&app, clock::now_ms() + MOST_RETRY_MS);
		assert!(!topic_grouping_pending(&app, &space_id));
	}

	#[tokio::test]
	async fn a_new_fact_with_a_grouped_neighbor_joins_its_topic_with_no_job() {
		let root = scratch_dir("topics");
		let app = test_app(&root);
		let space_id = space_with_facts(&app);
		let scope = Some(space_id.as_str());
		let topics = json!([{ "id": "tpc_1", "name": "Lines", "members": ["n_a", "n_b"], "material": "concept" }, { "id": "tpc_2", "name": "Slopes", "members": ["n_c", "n_d"] }]);
		app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": "t", "topics": topics })).unwrap();
		app.stores.graphs.append(scope, Ledger::Nodes, &fact("n_new")).unwrap();
		app.stores.graphs.append(scope, Ledger::Chains, &json!({ "id": "ch_1", "premises": ["n_c"], "conclusion": "n_new", "createdAt": "t", "provenance": [{ "chatId": "c", "messageId": "" }] })).unwrap();

		let mut events = app.events.subscribe();
		// A job for the grouper would wait for an agent that never comes.
		tokio::select! {
			done = group_once(&app, &space_id) => done.unwrap(),
			() = clock::sleep(5_000) => panic!("a model was asked"),
		}

		let written = app.stores.graphs.read_topics(scope).unwrap().unwrap();
		assert_eq!(written["topics"], json!([{ "id": "tpc_1", "name": "Lines", "members": ["n_a", "n_b"], "material": "concept" }, { "id": "tpc_2", "name": "Slopes", "members": ["n_c", "n_d", "n_new"] }]));
		assert_eq!(graphs_changed(&mut events), [space_id], "the pages read the new topics");
	}
}
