//! The extraction pipeline (extraction.ts), the only graph writer. Each stretch of a source (a
//! lesson's uncovered teacher prose, or a notes file in chunks) goes to the extractor with THE
//! GRAPH SO FAR and RELATED IDEAS in its prompt; it submits new ideas, chains and re-taught ids in
//! one call, and the merger (gs_core) appends them to the ledgers.
//!
//! Extract and merge run under one server-wide FIFO lock, so each extractor sees every earlier
//! merge and two runs never mint duplicates. A source's stretches run in order, each as its own
//! job with its registry row; a failed job leaves its stretch for the next run while the
//! others keep their merges, and an abort ends the whole run.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_base::events::Events;
use gs_base::locks::{LockKey, Locks};
use gs_base::{hash, time};
use gs_core::graph::coverage::{CoverageSlot, batch_runs, coverage_of, message_id, message_view_lines};
use gs_core::graph::duplicates::Nearest;
use gs_core::graph::graph::{MergeSource, get_graph, merge_findings};
use gs_core::messages::native_messages::failed_output_call_ids;
use gs_core::records::settings::factory_settings;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::RunError;
use gs_json::{Json, Obj, json};
use gs_store::chats::ChatStore;
use gs_store::graph::{GraphStores, Ledger};

use super::context::{chunk_notes, graph_context, notes_view, prose_view};
use super::duplicate_check::duplicate_check;
use super::extraction_runs::{ExtractionPhase, ExtractionRuns, RunKind};
use super::findings::{
	as_session_findings, extractor_instructions, fill_notes_findings, notes_extractor_instructions, notes_findings_schema, session_findings_schema, validate_findings_chains,
	validate_session_anchors,
};
use super::submit_agent::{SubmitAgentOptions, run_submit_agent};
use crate::subagents::job_agent::JobAgent;

/// How many related ideas each stretch's prompt carries.
const RELATED_FACTS: usize = 25;

/// What the pipeline runs on: the server's stores, registry and search.
pub trait ExtractionHost: Send + Sync {
	fn chats(&self) -> &ChatStore;
	fn graphs(&self) -> &Arc<GraphStores>;
	fn events(&self) -> &Events;
	fn locks(&self) -> &Locks;
	fn state(&self) -> &ExtractionState;
	/// What the extractor runs on.
	fn job_agent(&self) -> Arc<dyn JobAgent>;
	/// A lesson's run ended, and `failed` says that something is left which nobody stopped. Told
	/// before the lesson can be claimed again.
	fn on_lesson_read(&self, chat_id: &str, failed: bool);
	/// A run that may have written `scope`'s graph ended (the topic grouper's trigger).
	fn on_graph_written(&self, scope: Option<&str>);
	/// The existing ideas of `scope` (its merged `nodes`) most related to `text`, best first.
	fn related_facts<'a>(&'a self, scope: Option<&'a str>, nodes: &'a [Json], text: &'a str, limit: usize) -> BoxFuture<'a, Result<Vec<String>, String>>;
	/// For each new proposition (`{ name, statement, .. }`), the ideas of `scope` (its merged
	/// `nodes`) nearest to it with their cosines, best first, at most `limit`.
	fn similar_facts<'a>(&'a self, scope: Option<&'a str>, nodes: &'a [Json], new: &'a [Json], limit: usize) -> BoxFuture<'a, Result<Vec<Nearest>, String>>;
}

/// The pipeline's server-wide state.
#[derive(Default)]
pub struct ExtractionState {
	pub runs: ExtractionRuns,
	/// Extract and merge run one job at a time (tokio's mutex queues first come, first served).
	graph_lock: tokio::sync::Mutex<()>,
}

#[cfg(test)]
impl ExtractionState {
	pub(super) async fn graph_lock_for_tests(&self) -> tokio::sync::MutexGuard<'_, ()> {
		self.graph_lock.lock().await
	}
}

/// Why a job ended without merging.
#[derive(Clone, Debug, PartialEq)]
enum JobError {
	/// The run's abort (the dock's button, a lesson or space being deleted).
	Aborted(String),
	Failed(String),
}

impl JobError {
	pub fn message(&self) -> &str {
		match self {
			JobError::Aborted(m) | JobError::Failed(m) => m,
		}
	}

	pub fn is_abort(&self) -> bool {
		matches!(self, JobError::Aborted(_))
	}
}

/// Why the extractor ended with no findings. Only the job's own abort says it was `stopped`: an
/// agent can also end its turn by itself, and one that was stopped can fail on the way out.
fn job_error(err: &RunError, stopped: bool) -> JobError {
	let message = err.to_string();
	if stopped { JobError::Aborted(message) } else { JobError::Failed(message) }
}

/// What `AbortSignal.throwIfAborted` throws.
fn aborted_now() -> JobError {
	JobError::Aborted("This operation was aborted".to_owned())
}

/// How a notes import that did not finish ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportOutcome {
	Failed,
	Partial,
	Aborted,
	Busy,
}

impl ImportOutcome {
	pub fn as_str(self) -> &'static str {
		match self {
			ImportOutcome::Failed => "failed",
			ImportOutcome::Partial => "partial",
			ImportOutcome::Aborted => "aborted",
			ImportOutcome::Busy => "busy",
		}
	}
}

/// A notes import did not finish. Earlier merges and logged usage stay; `partial_stats` counts
/// what did merge.
#[derive(Clone, Debug, PartialEq)]
pub struct NotesImportError {
	pub outcome: ImportOutcome,
	pub partial_stats: Json,
	pub message: String,
}

impl std::fmt::Display for NotesImportError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(&self.message)
	}
}

/// One raw notes file to import.
pub struct NotesImportInput {
	/// The source's identity (its id hashes it) and its label.
	pub file_path: String,
	/// The file's content, verbatim, any format.
	pub text: String,
	/// The graph to import into: None is "No space".
	pub scope: Option<String>,
	/// An explicit source id (space files); None is `src_` + the path's hash.
	pub source_id: Option<String>,
	/// A space file godspeed may sort by itself: the first stretch's read also says whether the
	/// file is logistics.
	pub may_be_space_info: bool,
}

/// The merger's append counts, summed over jobs. `droppedChains` only when something dropped.
#[derive(Default)]
struct Stats {
	nodes: f64,
	chains: f64,
	dropped: Option<f64>,
}

impl Stats {
	fn add(&mut self, merged: &Json) {
		self.nodes += merged["nodes"].as_f64().unwrap_or(0.0);
		self.chains += merged["chains"].as_f64().unwrap_or(0.0);
		if let Some(dropped) = merged["droppedChains"].as_f64().filter(|d| *d != 0.0) {
			self.dropped = Some(self.dropped.unwrap_or(0.0) + dropped);
		}
	}

	fn to_json(&self) -> Json {
		let mut out = Obj::new();
		out.insert("nodes", self.nodes);
		out.insert("chains", self.chains);
		if let Some(dropped) = self.dropped {
			out.insert("droppedChains", dropped);
		}
		Json::Obj(out)
	}
}

/// The batch budget: always the factory value (the Settings value is not read here).
fn chunk_tokens() -> f64 {
	factory_settings()["graph"]["extractionChunkTokens"].as_f64().unwrap_or(4096.0)
}

fn job_key(source_id: &str, part: Option<(usize, usize)>) -> String {
	part.map_or_else(|| source_id.to_owned(), |(i, _)| format!("{source_id}#{i}"))
}

/// Which submit the extractor gets.
enum Door {
	/// A lesson: anchors must be passages of this batch.
	Session(HashSet<String>),
	/// A notes file, maybe asked whether it is logistics.
	Notes(bool),
}

/// Takes a job out of the registry however its run ends.
struct Finish<'a> {
	host: &'a dyn ExtractionHost,
	key: &'a str,
}

impl Drop for Finish<'_> {
	fn drop(&mut self) {
		self.host.state().runs.finish(self.host.events(), self.key);
	}
}

/// Lets go of a lesson's or notes source's claim however its run ends, a panic or a dropped future
/// included: a claim left behind would refuse deletes, moves, or re-imports until a restart.
struct Claimed<'a> {
	host: &'a dyn ExtractionHost,
	chat_id: &'a str,
}

impl Drop for Claimed<'_> {
	fn drop(&mut self) {
		let runs = &self.host.state().runs;
		runs.release(self.chat_id);
		runs.finish(self.host.events(), self.chat_id);
	}
}

/// Tells the host how a lesson's run ended, however it ends: one that panics has failed.
struct ReadEnd<'a> {
	host: &'a dyn ExtractionHost,
	chat_id: &'a str,
	failed: bool,
}

impl Drop for ReadEnd<'_> {
	fn drop(&mut self) {
		self.host.on_lesson_read(self.chat_id, self.failed);
	}
}

/// The pipeline: every front door (lessons, notes imports, space files) shares one host.
#[derive(Clone)]
pub struct Extraction(Arc<dyn ExtractionHost>);

impl Extraction {
	pub fn new(host: Arc<dyn ExtractionHost>) -> Extraction {
		Extraction(host)
	}

	fn runs(&self) -> &ExtractionRuns {
		&self.0.state().runs
	}

	fn set_phase(&self, key: &str, phase: ExtractionPhase, kind: RunKind, label: Option<&str>, part: Option<(usize, usize)>) {
		self.runs().set_phase(self.0.events(), key, phase, kind, label, part);
	}

	fn abort_of(&self, key: &str) -> Abort {
		self.runs().get(key).map(|run| run.abort).unwrap_or_default()
	}

	/// The graph a lesson writes to: its space's, or "No space".
	fn scope_of_chat(&self, chat_id: &str) -> Option<String> {
		self.0.chats().get_chat(chat_id).and_then(|record| record["spaceId"].as_str().map(str::to_owned))
	}

	/// The job's name in the log: which lesson or file, and which part.
	fn task_label(&self, key: &str) -> String {
		let run = self.runs().get(key);
		let name = run.as_ref().and_then(|r| r.label.clone()).or_else(|| {
			let chat_id = run.as_ref().map_or(key, |r| r.chat_id.as_str());
			self.0.chats().get_chat(chat_id).and_then(|record| record["title"].as_str().map(str::to_owned))
		});
		let part = run.and_then(|r| r.part).map(|(i, n)| format!(" (part {i} of {n})")).unwrap_or_default();
		format!("Graph extraction: {}{part}", name.unwrap_or_else(|| key.to_owned()))
	}

	/// Holds the graph lock around `critical`; a job aborted while it waits leaves the queue.
	async fn with_graph_lock<F>(&self, key: &str, kind: RunKind, label: Option<&str>, part: Option<(usize, usize)>, critical: F) -> Result<Json, JobError>
	where
		F: Future<Output = Result<Json, JobError>>,
	{
		self.set_phase(key, ExtractionPhase::Waiting, kind, label, part);
		let abort = self.abort_of(key);
		let _held = tokio::select! {
			biased;
			held = self.0.state().graph_lock.lock() => held,
			() = abort.aborted() => return Err(JobError::Aborted("extraction aborted while waiting for the graph lock".to_owned())),
		};
		if abort.is_aborted() {
			return Err(aborted_now());
		}
		critical.await
	}

	/// One extractor call over a stretch: the prompt's graph context, then the submit, which may
	/// get one duplicate notice before it is final. Gives the findings and the ideas it was shown.
	async fn extract(&self, key: &str, source_id: &str, scope: Option<&str>, view: &str, stretch: &str, door: Door) -> Result<(Json, Arc<Vec<Json>>), JobError> {
		let abort = self.abort_of(key);
		if abort.is_aborted() {
			return Err(aborted_now());
		}
		let nodes = self.0.graphs().read(scope, Ledger::Nodes).map_err(JobError::Failed)?;
		let chains = self.0.graphs().read(scope, Ledger::Chains).map_err(JobError::Failed)?;
		let graph = get_graph(&nodes, &chains);
		let related = self.0.related_facts(scope, &graph.nodes, stretch, RELATED_FACTS).await.map_err(JobError::Failed)?;
		let context = graph_context(&graph, source_id, &related);
		let prompt = if context.is_empty() { view.to_owned() } else { format!("{context}\n\n{view}") };
		let existing: HashSet<String> = graph.nodes.iter().filter_map(|n| n["id"].as_str().map(str::to_owned)).collect();
		let never = "the extractor never submitted findings";
		let mut opts = match door {
			Door::Session(batch_ids) => {
				let mut opts = SubmitAgentOptions::new("submit_findings", "Submit the session findings.", session_findings_schema(), extractor_instructions(), prompt, never);
				opts.validate = Some(Box::new(move |value| {
					let problem = validate_session_anchors(value, &batch_ids, &existing).or_else(|| validate_findings_chains(value, &existing));
					Box::pin(async move { problem })
				}));
				opts
			}
			Door::Notes(may_be_space_info) => {
				let mut opts = SubmitAgentOptions::new("submit_findings", "Submit the notes findings.", notes_findings_schema(may_be_space_info), notes_extractor_instructions(may_be_space_info), prompt, never);
				opts.fill = Some(Box::new(fill_notes_findings));
				opts.validate = Some(Box::new(move |value| {
					let problem = validate_findings_chains(value, &existing);
					Box::pin(async move { problem })
				}));
				opts
			}
		};
		let shown = Arc::new(graph.nodes);
		opts.notice = Some(duplicate_check(self.0.clone(), scope.map(str::to_owned), shown.clone()));
		opts.run.abort_signal = Some(abort.clone());
		opts.run.label = self.task_label(key);
		let findings = run_submit_agent(self.0.job_agent().as_ref(), opts).await.map_err(|err| job_error(&err, abort.is_aborted()))?;
		Ok((findings, shown))
	}

	/// Merges one job's findings under one graph lock: the stats the run keeps, and the credit
	/// lines written, which only the log reports.
	fn merge(&self, source_id: &str, scope: Option<&str>, findings: &Json, shown: &[Json], source: &MergeSource) -> Result<(Json, Json), JobError> {
		let mut stats = self.0.graphs().apply(scope, |ledgers| Ok(merge_findings(source_id, findings, shown, ledgers, source))).map_err(JobError::Failed)?;
		let credits = stats.as_obj_mut().and_then(|o| o.remove("credits")).unwrap_or(Json::from(0));
		Ok((stats, credits))
	}

	/// One job's lifecycle: its body, and its registry row removed on any exit.
	async fn run_job<F>(&self, key: &str, body: F) -> Result<Json, JobError>
	where
		F: Future<Output = Result<Json, JobError>>,
	{
		let _finish = Finish { host: self.0.as_ref(), key };
		body.await
	}

	/// Extracts and merges what one lesson's coverage does not hold yet. Single-flight per
	/// lesson; Err only before any job ran (no lesson, an unreadable graph).
	pub async fn run_extraction(&self, chat_id: &str) -> Result<Json, String> {
		if !self.runs().claim(chat_id) {
			return Ok(Stats::default().to_json());
		}
		let claimed = Claimed { host: self.0.as_ref(), chat_id };
		let mut end = ReadEnd { host: self.0.as_ref(), chat_id, failed: true };
		let result = self.extract_chat(chat_id).await;
		match &result {
			Ok(jobs) => end.failed = failed_unstopped(jobs),
			Err(err) => eprintln!("[extraction {chat_id}] pipeline failed: {err}"),
		}
		drop(end);
		drop(claimed);
		let jobs = result?;
		// A run that merged nothing asks for no topic grouping: it would cost a model call for the
		// facts the last one saw.
		if jobs.iter().any(Result::is_ok) {
			self.0.on_graph_written(self.scope_of_chat(chat_id).as_deref());
		}
		Ok(aggregate_jobs(chat_id, &jobs))
	}

	/// The lesson's jobs, each with what it merged or why it did not.
	async fn extract_chat(&self, chat_id: &str) -> Result<Vec<Result<Json, JobError>>, String> {
		// Read under the lesson's lock: a move or delete holds it from its last check that no run
		// claimed the lesson through the change, so this run reads the space it ends up in.
		let record = {
			let _held = self.0.locks().lock(LockKey::Chat(chat_id));
			self.0.chats().get_chat(chat_id)
		};
		let record = record.ok_or_else(|| format!("Chat not found: {chat_id}"))?;
		// The lesson's graph, fixed for the whole run (a space move is refused while it runs).
		let scope = record["spaceId"].as_str().map(str::to_owned);
		let messages = record["messages"].items();
		let entries = self.0.graphs().read(scope.as_deref(), Ledger::Coverage)?;
		let covered = coverage_of(messages, &entries, chat_id);
		if covered.uncovered.is_empty() {
			return Ok(Vec::new());
		}
		let failed = failed_output_call_ids(messages);
		let title = record["title"].as_str();
		// A tool call and its results always share a batch.
		let batches = batch_runs(&covered.slots, &covered.uncovered, chunk_tokens());
		let mut settled = Vec::new();
		for (i, batch) in batches.iter().enumerate() {
			let part = (batches.len() > 1).then_some((i + 1, batches.len()));
			let key = job_key(chat_id, part);
			let result = self.run_job(&key, self.chat_batch(&key, chat_id, scope.as_deref(), title, batch, part, &failed)).await;
			let aborted = result.as_ref().is_err_and(JobError::is_abort);
			settled.push(result);
			// An abort ends the whole run; a failed batch leaves the rest going.
			if aborted {
				break;
			}
		}
		Ok(settled)
	}

	#[expect(clippy::too_many_arguments, reason = "the one caller holds each of these apart, and a struct made only to carry them would be a type with one use")]
	async fn chat_batch(&self, key: &str, chat_id: &str, scope: Option<&str>, title: Option<&str>, batch: &[CoverageSlot<'_>], part: Option<(usize, usize)>, failed: &HashSet<String>) -> Result<Json, JobError> {
		let messages: Vec<&Json> = batch.iter().map(|slot| slot.message).collect();
		let view = prose_view(&messages, title, failed);
		// The only anchors this job's submit may name.
		let batch_ids: HashSet<String> = messages.iter().filter(|m| !message_view_lines(m, message_id(m), Some(failed)).is_empty()).map(|m| message_id(m).to_owned()).collect();
		self.with_graph_lock(key, RunKind::Chat, None, part, async {
			self.set_phase(key, ExtractionPhase::Extracting, RunKind::Chat, None, part);
			let (raw, shown) = self.extract(key, chat_id, scope, &view, &view, Door::Session(batch_ids)).await?;
			let findings = as_session_findings(&raw);
			self.set_phase(key, ExtractionPhase::Merging, RunKind::Chat, None, part);
			// A lesson deleted mid-run never merges: this ends the job like an abort.
			if self.0.chats().get_chat(chat_id).is_none() {
				return Err(JobError::Aborted(format!("chat deleted mid-run: {chat_id}")));
			}
			let folded_at = time::iso_now();
			let coverage: Vec<Json> = batch.iter().filter(|slot| slot.tokens > 0).map(|slot| json!({ "chatId": chat_id, "fp": slot.fp, "tokens": slot.tokens, "foldedAt": folded_at })).collect();
			let (stats, credits) = self.merge(chat_id, scope, &findings, &shown, &MergeSource { folded_at: folded_at.clone(), coverage: Some(coverage) })?;
			eprintln!("[extraction {key}] merged: {} new facts, {} new chains, {} credits", gs_json::stringify(&stats["nodes"]), gs_json::stringify(&stats["chains"]), gs_json::stringify(&credits));
			Ok(stats)
		})
		.await
	}

	/// Runs the pipeline over one raw notes file. Re-importing a file runs it again under the
	/// same source id.
	pub async fn import_notes(&self, input: NotesImportInput) -> Result<Json, NotesImportError> {
		let id = input.source_id.clone().unwrap_or_else(|| format!("src_{}", &hash::sha256_text(&input.file_path)[..12]));
		// Claimed before the source record is touched, so overlapping imports change nothing.
		if !self.runs().claim(&id) {
			return Err(NotesImportError { outcome: ImportOutcome::Busy, partial_stats: Stats::default().to_json(), message: "This file is already being imported. Try again when it finishes.".to_owned() });
		}
		let claimed = Claimed { host: self.0.as_ref(), chat_id: &id };
		let scope = input.scope.as_deref();
		let imported_at = time::iso_now();
		let upserted = self.0.graphs().upsert_source(scope, &json!({ "id": id, "filePath": input.file_path, "importedAt": imported_at }));
		let result = match upserted {
			Ok(()) => self.notes_jobs(&id, &input, &imported_at).await,
			Err(message) => Err(NotesImportError { outcome: ImportOutcome::Failed, partial_stats: Stats::default().to_json(), message }),
		};
		if let Err(err) = &result {
			eprintln!("[extraction {id}] notes pipeline failed: {}", err.message);
		}
		drop(claimed);
		self.0.on_graph_written(scope);
		result
	}

	async fn notes_jobs(&self, id: &str, input: &NotesImportInput, imported_at: &str) -> Result<Json, NotesImportError> {
		let scope = input.scope.as_deref();
		let label = input.file_path.as_str();
		let chunks = chunk_notes(&input.text, chunk_tokens());
		let mut merged = Stats::default();
		let mut settled = Vec::new();
		for (i, chunk) in chunks.iter().enumerate() {
			let part = (chunks.len() > 1).then_some((i + 1, chunks.len()));
			let key = job_key(id, part);
			// Only the first stretch decides space info; then nothing is extracted.
			let may_be_space_info = input.may_be_space_info && i == 0;
			let mut space_info = false;
			let job = self.with_graph_lock(&key, RunKind::Notes, Some(label), part, async {
				self.set_phase(&key, ExtractionPhase::Extracting, RunKind::Notes, Some(label), part);
				let view = notes_view(label, chunk, part);
				let (raw, shown) = self.extract(&key, id, scope, &view, chunk, Door::Notes(may_be_space_info)).await?;
				if may_be_space_info && raw["spaceInfo"] == Json::Bool(true) {
					space_info = true;
					return Ok(Stats::default().to_json());
				}
				self.set_phase(&key, ExtractionPhase::Merging, RunKind::Notes, Some(label), part);
				let (stats, _) = self.merge(id, scope, &as_session_findings(&raw), &shown, &MergeSource { folded_at: imported_at.to_owned(), coverage: None })?;
				merged.add(&stats);
				Ok(stats)
			});
			let result = self.run_job(&key, job).await;
			let aborted = result.as_ref().is_err_and(JobError::is_abort);
			settled.push(result);
			if aborted {
				break;
			}
			if space_info {
				eprintln!("[extraction {id}] space info, nothing extracted ({label})");
				return Ok(json!({ "nodes": 0, "chains": 0, "spaceInfo": true }));
			}
		}
		let stats = aggregate_jobs(id, &settled);
		// Completion is every chunk done; zero findings (or an empty file) is a valid result.
		let rejected: Vec<&JobError> = settled.iter().filter_map(|r| r.as_ref().err()).collect();
		if !rejected.is_empty() || settled.len() != chunks.len() {
			let outcome = if rejected.iter().any(|e| e.is_abort()) {
				ImportOutcome::Aborted
			} else if settled.iter().any(Result::is_ok) {
				ImportOutcome::Partial
			} else {
				ImportOutcome::Failed
			};
			// Parts often fail for the same reason, such as being signed out: each reason is named once.
			let mut details: Vec<&str> = Vec::new();
			for reason in rejected.iter().map(|e| e.message()) {
				if !details.contains(&reason) {
					details.push(reason);
				}
			}
			let message = if details.is_empty() { "Notes import did not complete".to_owned() } else { details.join("; ") };
			return Err(NotesImportError { outcome, partial_stats: merged.to_json(), message });
		}
		Ok(stats)
	}
}

/// Whether a job failed in a run nobody stopped.
fn failed_unstopped(jobs: &[Result<Json, JobError>]) -> bool {
	let stopped = jobs.iter().any(|job| job.as_ref().is_err_and(JobError::is_abort));
	!stopped && jobs.iter().any(Result::is_err)
}

/// What the source's jobs merged: failures and aborts are logged and counted as nothing.
fn aggregate_jobs(source_id: &str, settled: &[Result<Json, JobError>]) -> Json {
	let mut stats = Stats::default();
	let (mut aborted, mut failed) = (false, 0);
	for result in settled {
		match result {
			Ok(merged) => stats.add(merged),
			Err(err) if err.is_abort() => aborted = true,
			Err(err) => {
				failed += 1;
				eprintln!("[extraction {source_id}] job failed (isolated): {}", err.message());
			}
		}
	}
	if aborted {
		eprintln!("[extraction {source_id}] aborted: merged chunks keep their coverage, the rest stay uncovered for the next run");
	}
	if failed > 0 {
		eprintln!("[extraction {source_id}] {failed} job(s) failed; successful jobs still merged");
	}
	stats.to_json()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stats_sum_and_drop_counts_only_when_some_dropped() {
		let mut stats = Stats::default();
		stats.add(&json!({ "nodes": 2, "chains": 1 }));
		assert_eq!(gs_json::stringify(&stats.to_json()), r#"{"nodes":2,"chains":1}"#);
		stats.add(&json!({ "nodes": 1, "chains": 0, "droppedChains": 1 }));
		assert_eq!(gs_json::stringify(&stats.to_json()), r#"{"nodes":3,"chains":1,"droppedChains":1}"#);
		let settled = vec![Ok(json!({ "nodes": 1, "chains": 2 })), Err(JobError::Failed("x".into())), Err(JobError::Aborted("aborted".into()))];
		assert_eq!(aggregate_jobs("s", &settled), json!({ "nodes": 1, "chains": 2 }));
	}

	#[test]
	fn a_run_failed_only_when_a_job_did_and_nobody_stopped_it() {
		let (merged, failed, stopped) = (|| Ok(json!({})), || Err(job_error(&RunError::Failed("x".into()), false)), || Err(job_error(&RunError::Aborted, true)));
		assert!(!failed_unstopped(&[]) && !failed_unstopped(&[merged()]));
		assert!(failed_unstopped(&[merged(), failed(), merged()]));
		assert!(!failed_unstopped(&[failed(), stopped()]), "the learner stopped the rest");
		// The agent ended its turn by itself, and a stopped agent that failed on the way out.
		assert_eq!(job_error(&RunError::Aborted, false), JobError::Failed("aborted".to_owned()));
		assert_eq!(job_error(&RunError::Failed("the agent stopped".into()), true), JobError::Aborted("the agent stopped".to_owned()));
	}

	#[test]
	fn usage_steps_fill_the_optional_counts() {
		assert_eq!(job_key("chat_1", None), "chat_1");
		assert_eq!(job_key("src_1", Some((2, 3))), "src_1#2");
	}
}
