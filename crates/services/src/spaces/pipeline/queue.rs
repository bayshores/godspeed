//! The per-space file queue: one file at a time is read, turned into text and facts, and handed
//! to search indexing.

use std::path::Path;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::tasks::detach;
use gs_base::fsx;
use gs_base::locks::LockKey;
use gs_core::contracts::space::{DOCUMENT_EXTENSIONS, FILE_NOT_FOUND, READ_STOPPED, extension_of, is_recording_file, is_transcript_file};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::lecture_transcript::transcript_for;
use gs_core::spaces::tex_source::tex_output_for;
use gs_core::spaces::work_weight::{count_local_pages, estimate_file_tokens};
use gs_files::fingerprint::fingerprint_file;
use gs_files::text::file_to_text;
use gs_agent::extraction::extraction::{ImportOutcome, NotesImportInput};
use gs_json::{Json, json};
use gs_transcribe::run::{TranscribeError, transcribe_recording};

use super::indexing::index_for_search;
use crate::spaces::space_card::{space_file_path, transcript_path_of};
use crate::spaces::files::{LIST_NOT_SAVED, Patch, drop_from_search, drop_source_facts, file_in, is_teachers_copy, patch_file, source_id_for};
use crate::spaces::folder::stat_sig;
use crate::spaces::text_cache::{drop_file_texts, read_cached_text, write_cached_text};
use crate::App;
use crate::app::graph_is_on;
use crate::graph::extraction::extraction;
use crate::graph::topics::schedule_whole_topic_grouping;

/// The reason shown with a file whose read ended with nothing saved of how it went.
const READ_NOT_SAVED: &str = "Reading this file stopped before anything could be saved. The disk may be full.";

/// Queues one file for processing (once while it waits).
pub(crate) fn enqueue_file(app: &Arc<App>, space_id: &str, file_id: &str) {
	{
		let mut queued = app.spaces.queued.lock();
		if !queued.insert(format!("{space_id}:{file_id}")) {
			return;
		}
		app.spaces.unsaved_reads.lock().remove(&(space_id.to_owned(), file_id.to_owned()));
	}
	let mut queues = app.spaces.queues.lock();
	let queue = queues.entry(space_id.to_owned()).or_default();
	queue.waiting.push_back(file_id.to_owned());
	if !queue.running {
		queue.running = true;
		detach("spaces", run_queue(app.clone(), space_id.to_owned()));
	}
}

/// Frees a space's queue when `run_queue` panics, so its files are not left marked as running for
/// good. A normal exit does nothing: it already took the queue out, and a new one may have started.
struct QueueGuard {
	app: Arc<App>,
	space_id: String,
}

impl Drop for QueueGuard {
	fn drop(&mut self) {
		if !std::thread::panicking() {
			return;
		}
		self.app.spaces.queues.lock().remove(&self.space_id);
		let prefix = format!("{}:", self.space_id);
		self.app.spaces.queued.lock().retain(|key| !key.starts_with(&prefix));
		self.app.spaces.settled.notify_waiters();
	}
}

/// Works through one space's queue until it is empty. Each time it drains, topics are grouped
/// once for the whole batch of files.
async fn run_queue(app: Arc<App>, space_id: String) {
	let _guard = QueueGuard { app: app.clone(), space_id: space_id.clone() };
	loop {
		let next = {
			let mut queues = app.spaces.queues.lock();
			let next = queues.get_mut(&space_id).and_then(|q| q.waiting.pop_front());
			if next.is_none() {
				queues.remove(&space_id);
			}
			next
		};
		let Some(file_id) = next else { break };
		app.spaces.queued.lock().remove(&format!("{space_id}:{file_id}"));
		if !app.spaces.cancelled.lock().contains(&space_id) {
			let run = gs_base::tasks::spawn("space-file", process_file(app.clone(), space_id.clone(), file_id.clone()));
			if let Err(err) = run.await {
				eprintln!("[spaces] processing {space_id}:{file_id} failed: {err}");
			}
			note_unsaved_read(&app, &space_id, &file_id);
		}
		let drained = app.spaces.queues.lock().get(&space_id).is_none_or(|q| q.waiting.is_empty());
		if drained && !app.spaces.cancelled.lock().contains(&space_id) {
			schedule_whole_topic_grouping(&app, &space_id);
		}
	}
	app.spaces.settled.notify_waiters();
}

/// Whether the file is saved as still to be read. One with a reason waits for the graph to be
/// turned back on.
fn still_unread(app: &App, space_id: &str, file_id: &str) -> bool {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return false };
	file_in(&record, file_id).is_some_and(|f| FileStatus::of(f).is_some_and(FileStatus::is_waiting) && !f["error"].truthy())
}

/// Notes a file whose read just ended when its entry still says it is being read and it is not
/// queued again: the save of how the read went failed.
fn note_unsaved_read(app: &App, space_id: &str, file_id: &str) {
	if !still_unread(app, space_id, file_id) {
		return;
	}
	let queued = app.spaces.queued.lock();
	if !queued.contains(&format!("{space_id}:{file_id}")) {
		app.spaces.unsaved_reads.lock().insert((space_id.to_owned(), file_id.to_owned()));
	}
}

/// Saves each noted file as failed, so it shows its reason and a Retry. Nothing is read again
/// here, as that could spend the learner's tokens. One that still cannot be saved stays noted.
pub(super) fn fail_unsaved_reads(app: &Arc<App>) {
	let noted = app.spaces.unsaved_reads.lock().clone();
	for key in noted {
		let (space_id, file_id) = (key.0.as_str(), key.1.as_str());
		let _guard = app.locks.lock(LockKey::Space(space_id));
		// Queued again meanwhile: its new read settles it.
		if !app.spaces.unsaved_reads.lock().contains(&key) {
			continue;
		}
		let settled = !still_unread(app, space_id, file_id)
			|| patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Failed.into())), ("error", Some(READ_NOT_SAVED.into()))]).is_some();
		if settled {
			app.spaces.unsaved_reads.lock().remove(&key);
		}
	}
}

pub(crate) fn still_there(app: &App, space_id: &str, file_id: &str) -> bool {
	app.stores.spaces.get_space(space_id).is_some_and(|r| file_in(&r, file_id).is_some())
}

/// Why a file has no text: whisper or ffmpeg is missing (the file says how to install them), or
/// anything else.
pub(super) enum TextError {
	WhisperMissing(String),
	Failed(String),
}

impl TextError {
	/// The status a file with no text is saved with, and the reason shown with it.
	fn status_and_reason(self) -> (FileStatus, String) {
		match self {
			TextError::WhisperMissing(message) => (FileStatus::NeedsWhisper, message),
			TextError::Failed(message) => (FileStatus::Failed, message),
		}
	}
}

/// Brings one file's facts up to date with its current content and kind:
///  - info: no facts (old ones removed); readable by the teacher
///  - a recording its lecture's transcript covers: no facts, never read
///  - a .tex whose PDF is in the space: no facts (the PDF has them)
///  - study, unchanged: nothing
///  - study, new or changed: old facts removed, the new text imported
async fn process_file(app: Arc<App>, space_id: String, file_id: String) {
	let (app, space_id, file_id) = (&app, space_id.as_str(), file_id.as_str());
	let Some(record) = app.stores.spaces.get_space(space_id) else { return };
	let Some(file) = file_in(&record, file_id).cloned() else { return };
	// First, before the file is even looked for: hashing a video on Google Drive would download
	// it, and a covered recording needs no file at all.
	if let Some(transcript) = transcript_for(&file, record["files"].items()) {
		take_facts_from(app, &record, &file, Some(transcript["id"].str_or_empty()));
		return;
	}
	if tex_output_for(&file, record["files"].items()).is_some() {
		take_facts_from(app, &record, &file, None);
		return;
	}
	let Some(abs) = space_file_path(app, &record, &file).filter(|p| Path::new(p).exists()) else {
		patch_file(app, space_id, file_id, &not_found());
		return;
	};
	// Saved on failure too, so the folder scan stops re-queuing an unreadable file until it changes.
	let mut stat: Option<String> = None;
	if let Err(err) = read_and_import(app, space_id, &file, Path::new(&abs), &mut stat).await {
		// An unreadable file (or a failed graph write) shows as failed with a Retry, not stuck in progress.
		let mut patch = vec![("status", Some(FileStatus::Failed.into())), ("error", Some(Json::from(err)))];
		if let Some(sig) = stat {
			patch.push(("statSig", Some(Json::from(sig))));
		}
		save_failed_read(app, space_id, file_id, Path::new(&abs), &patch);
	}
}

/// How a file that is not at its path is saved. With no signature, the folder scan reads it again
/// once it is back (drive re-plugged).
fn not_found() -> [(&'static str, Option<Json>); 3] {
	[("status", Some(FileStatus::Failed.into())), ("error", Some(FILE_NOT_FOUND.into())), ("statSig", None)]
}

/// Saves the `failure` of a read that opened the file at `abs`. A file renamed or moved during the
/// read did not fail: it is read again where its entry says it is now, or saved as not found until
/// a folder scan finds its new place. The scan knows it there by the fingerprint in `failure`, so
/// that is saved too.
fn save_failed_read(app: &Arc<App>, space_id: &str, file_id: &str, abs: &Path, failure: Patch) {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return };
	let Some(file) = file_in(&record, file_id) else { return };
	if space_file_path(app, &record, file).is_some_and(|now| Path::new(&now) != abs) {
		patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Pending.into())), ("error", None), ("statSig", None)]);
		enqueue_file(app, space_id, file_id);
	} else if abs.exists() {
		patch_file(app, space_id, file_id, failure);
	} else {
		patch_file(app, space_id, file_id, &[failure, &not_found()].concat());
	}
}

/// `process_file` past the checks; Err is what the TS's outer catch saw.
async fn read_and_import(app: &Arc<App>, space_id: &str, file: &Json, abs: &Path, stat: &mut Option<String>) -> Result<(), String> {
	let file_id = file["id"].str_or_empty();
	let sig = stat_sig(abs).map_err(|err| fsx::node_error_message(&err, "stat", abs))?;
	*stat = Some(sig.clone());
	let fp = fingerprint_file(abs).await?;
	let sig = Some(Json::from(sig));
	let fp_json = Some(Json::from(fp.as_str()));
	drop_replaced_recording(app, space_id, file, &fp).await;

	if FileKind::of(file) == Some(FileKind::Info) {
		return process_info_file(app, space_id, file, abs, &fp, fp_json, sig).await;
	}
	// A failed read keeps the learner's approval for a retry, but only of the contents it was given
	// for: with none noted, the file was approved before its first read.
	let approved_fp = file["contentFp"].str_or_empty();
	let still_approved = file["approvedForFacts"].truthy() && (approved_fp.is_empty() || approved_fp == fp);
	if file["approvedForFacts"].truthy() && !still_approved {
		patch_file(app, space_id, file_id, &[("approvedForFacts", None)]);
	}
	let approved = still_approved || is_teachers_copy(file);
	if file["contentFp"].str_or_empty() == fp && FileStatus::of(file) == Some(FileStatus::Ready) && (file["sourceId"].truthy() || (file["factsSkipped"].truthy() && !approved)) {
		// Touched, not changed.
		if file["statSig"] != sig.clone().unwrap_or_default() {
			patch_file(app, space_id, file_id, &[("statSig", sig)]);
		}
		return Ok(());
	}
	if !graph_is_on(app).unwrap_or(false) {
		patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Pending.into())), ("statSig", sig), ("error", Some("The Graph is turned off in Settings, Teacher".into()))]);
		index_for_search(app, space_id, file, abs, &fp, None).await;
		return Ok(());
	}

	// With no room for the status there is none for the outcome either, so no agent is asked.
	if approved
		&& patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Extracting.into())), ("statSig", sig.clone()), ("error", None)]).is_none()
		&& still_there(app, space_id, file_id)
	{
		return Err(LIST_NOT_SAVED.to_owned());
	}
	let text = match file_text(app, space_id, file, abs, &fp).await {
		Ok(text) => text,
		Err(err) => {
			let (status, reason) = err.status_and_reason();
			drop_replaced_from_search(app, space_id, file_id, &fp).await;
			// With its signature, or the folder scan would queue the same unreadable file every minute.
			save_failed_read(app, space_id, file_id, abs, &[("status", Some(status.into())), ("contentFp", fp_json), ("statSig", sig), ("error", Some(reason.into()))]);
			return Ok(());
		}
	};
	// Removed, or its space deleted, while the text was read: undo what the read wrote back.
	if !still_there(app, space_id, file_id) {
		if app.spaces.cancelled.lock().contains(space_id) {
			if let Err(err) = app.stores.spaces.delete_space(space_id) {
				eprintln!("[spaces] could not delete space {space_id} after its file was read: {err}");
			}
		} else {
			drop_file_texts(app, space_id, file_id);
		}
		return Ok(());
	}
	index_for_search(app, space_id, file, abs, &fp, Some(&text)).await;
	let local_pages = count_local_pages(&text).map(|p| Json::from(p as f64));
	let estimated_tokens = Some(Json::from(estimate_file_tokens(&text) as f64));

	// Zero-token gate: new or changed study files stay searchable locally and wait for learner
	// approval before spending AI tokens on fact extraction.
	if !approved {
		patch_file(
			app,
			space_id,
			file_id,
			&[
				("status", Some(FileStatus::WaitingApproval.into())),
				("contentFp", fp_json),
				("statSig", sig),
				("localPages", local_pages),
				("estimatedTokens", estimated_tokens),
				("factsSkipped", None),
				("error", None),
			],
		);
		app.events.emit(EventKind::ProposalsChanged, json!({}));
		return Ok(());
	}

	import_study_facts(app, space_id, file, &fp_json, text, &local_pages, &estimated_tokens).await
}

/// Drops the transcript and the search entry of the recording that `file` held before these
/// contents: neither says which recording it was made from, so both would be read as this one's.
/// A recording whose text is saved for these contents keeps them and is never transcribed again, and
/// one with no fingerprint noted, such as after a change of kind, may hold the same recording still.
/// The file waits to be read from here on, so a quit before it was leaves it to the next start.
async fn drop_replaced_recording(app: &Arc<App>, space_id: &str, file: &Json, fp: &str) {
	let (name, file_id) = (file["name"].str_or_empty(), file["id"].str_or_empty());
	let read_from = file["contentFp"].str_or_empty();
	if !is_recording_file(name) || read_from.is_empty() || read_from == fp || read_cached_text(app, space_id, file_id, name, fp).is_some() {
		return;
	}
	patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Pending.into()))]);
	drop_file_texts(app, space_id, file_id);
	drop_replaced_from_search(app, space_id, file_id, fp).await;
}

/// Takes a file with the contents `fp`, which have no text, out of search. An entry made of these
/// same contents stays. Waited for, so it never takes out an entry made after it.
pub(super) async fn drop_replaced_from_search(app: &Arc<App>, space_id: &str, file_id: &str, fp: &str) {
	if app.search.is_file_indexed_in_any_reading(space_id, file_id, fp) {
		return;
	}
	if let Err(err) = app.search.drop_space_file(space_id, file_id).await {
		eprintln!("[spaces] could not drop the contents that {file_id} held before from search: {err}");
	}
}

async fn process_info_file(
	app: &Arc<App>,
	space_id: &str,
	file: &Json,
	abs: &Path,
	fp: &str,
	fp_json: Option<Json>,
	sig: Option<Json>,
) -> Result<(), String> {
	let file_id = file["id"].str_or_empty();
	if let Some(source_id) = file["sourceId"].as_str().filter(|s| !s.is_empty()) {
		drop_source_facts(app, space_id, source_id)?;
	}
	let name = file["name"].str_or_empty();
	// Recordings are never transcribed for search or space info alone; read an existing transcript if one is present.
	let (text, status, error) = if is_recording_file(name) {
		(transcript_path_of(app, space_id, file_id).filter(|t| t.exists()).and_then(|t| fsx::read_text(&t).ok()), FileStatus::Ready, None)
	} else {
		match file_text(app, space_id, file, abs, fp).await {
			Ok(text) => (Some(text), FileStatus::Ready, None),
			Err(err) => {
				let (status, reason) = err.status_and_reason();
				(None, status, Some(reason))
			}
		}
	};
	let pages = text.as_deref().and_then(count_local_pages).map(|p| Json::from(p as f64));
	let tokens = text.as_deref().map(|t| Json::from(estimate_file_tokens(t) as f64));
	let failed = error.is_some();
	let patch = [
		("status", Some(Json::from(status))),
		("contentFp", fp_json),
		("statSig", sig),
		("sourceId", None),
		("transcriptId", None),
		("localPages", pages),
		("estimatedTokens", tokens),
		("approvedForFacts", None),
		("factsSkipped", None),
		("error", error.map(Json::from)),
	];
	if failed {
		drop_replaced_from_search(app, space_id, file_id, fp).await;
		save_failed_read(app, space_id, file_id, abs, &patch);
	} else {
		patch_file(app, space_id, file_id, &patch);
	}
	if let Some(text) = text.as_deref() {
		index_for_search(app, space_id, file, abs, fp, Some(text)).await;
	}
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	Ok(())
}

async fn import_study_facts(
	app: &Arc<App>,
	space_id: &str,
	file: &Json,
	fp_json: &Option<Json>,
	text: String,
	local_pages: &Option<Json>,
	estimated_tokens: &Option<Json>,
) -> Result<(), String> {
	let file_id = file["id"].str_or_empty();
	// REBUILD: the old version's facts go first; shared facts survive by the deletion law.
	let source_id = source_id_for(space_id, file_id);
	if !still_there(app, space_id, file_id) {
		return Ok(());
	}
	drop_source_facts(app, space_id, &source_id)?;
	let import = NotesImportInput { file_path: file["name"].str_or_empty().to_owned(), text, scope: Some(space_id.to_owned()), source_id: Some(source_id.clone()), may_be_space_info: sorts_on_read(file) };
	match extraction(app).import_notes(import).await {
		Ok(result) if result["spaceInfo"].truthy() => {
			drop_source_facts(app, space_id, &source_id)?;
			let now = app.stores.spaces.get_space(space_id).and_then(|r| file_in(&r, file_id).cloned());
			match now {
				// Logistics: space info, which the teacher reads but never quizzes.
				Some(now) if FileKind::of(&now) == Some(FileKind::Study) && !now["kindChosen"].truthy() => {
					patch_file(
						app,
						space_id,
						file_id,
						&[
							("kind", Some(FileKind::Info.into())),
							("sortedAsInfo", Some(true.into())),
							("status", Some(FileStatus::Ready.into())),
							("contentFp", fp_json.clone()),
							("sourceId", None),
							("localPages", local_pages.clone()),
							("estimatedTokens", estimated_tokens.clone()),
							("approvedForFacts", None),
							("factsSkipped", None),
							("error", None),
						],
					);
				}
				// Picked as study material by hand during the read: read it again as that.
				Some(now) if FileKind::of(&now) == Some(FileKind::Study) => {
					patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Pending.into())), ("approvedForFacts", Some(true.into())), ("error", None)]);
					enqueue_file(app, space_id, file_id);
				}
				// Switched to space info meanwhile: its own queued run settles it.
				_ => {}
			}
		}
		Ok(_) => {
			patch_file(
				app,
				space_id,
				file_id,
				&[
					("status", Some(FileStatus::Ready.into())),
					("contentFp", fp_json.clone()),
					("sourceId", Some(source_id.as_str().into())),
					("localPages", local_pages.clone()),
					("estimatedTokens", estimated_tokens.clone()),
					("approvedForFacts", None),
					("factsSkipped", None),
					("error", None),
				],
			);
		}
		Err(err) => {
			eprintln!("[spaces] making the facts of {space_id}:{file_id} ended {}: {err}", err.outcome.as_str());
			if app.stores.spaces.get_space(space_id).is_some() {
				let error = if err.outcome == ImportOutcome::Aborted { READ_STOPPED } else { err.message.as_str() };
				let mut patch = vec![
					("status", Some(FileStatus::Failed.into())),
					("contentFp", fp_json.clone()),
					("localPages", local_pages.clone()),
					("estimatedTokens", estimated_tokens.clone()),
					("error", Some(error.into())),
				];
				// The read failed or was stopped before a fact came of it, so a first read is still to
				// come: with a source id, `sorts_on_read` would take the retry for a later one.
				let has_facts = ["nodes", "chains"].iter().any(|kind| err.partial_stats[*kind].as_f64() > Some(0.0));
				if matches!(err.outcome, ImportOutcome::Failed | ImportOutcome::Aborted) && !has_facts {
					if let Err(err) = drop_source_facts(app, space_id, &source_id) {
						eprintln!("[spaces] could not drop the source of {file_id} after an import with no facts: {err}");
					}
				} else {
					patch.push(("sourceId", Some(source_id.as_str().into())));
				}
				patch_file(app, space_id, file_id, &patch);
			}
		}
	}
	app.events.emit(EventKind::ProposalsChanged, json!({}));
	// Removed while it was imported: the facts it merged go too.
	if app.stores.spaces.get_space(space_id).is_some() && !still_there(app, space_id, file_id) {
		drop_source_facts(app, space_id, &source_id)?;
	}
	Ok(())
}

/// Whether this read may sort a study file into space info: only its first extraction, never a kind
/// set on purpose (`kindChosen`), and never a lecture's transcript or recording (whose sort would
/// undo other files' work). Linked and hand-added files alike.
fn sorts_on_read(file: &Json) -> bool {
	let name = file["name"].str_or_empty();
	let first_extract = !file["sourceId"].truthy() && (!file["contentFp"].truthy() || file["approvedForFacts"].truthy());
	!file["kindChosen"].truthy() && first_extract && !is_transcript_file(name) && !is_recording_file(name)
}

/// A file whose facts come from another (a recording from its lecture's transcript, a .tex from
/// its PDF): ready with no facts of its own (any from an earlier read go, so nothing is in the
/// graph twice; while they cannot go, it stays unread). A recording's saved transcript stays in case
/// it is needed again.
fn take_facts_from(app: &Arc<App>, record: &Json, file: &Json, transcript_id: Option<&str>) {
	let space_id = record["id"].str_or_empty();
	let file_id = file["id"].str_or_empty();
	if let Some(source_id) = file["sourceId"].as_str().filter(|s| !s.is_empty())
		&& let Err(err) = drop_source_facts(app, space_id, source_id)
	{
		eprintln!("[spaces] could not drop the facts of {file_id}: {err}");
		return;
	}
	if file["contentFp"].truthy() {
		drop_from_search(app, space_id, file_id);
	}
	// Gone since the check: the scan handles it.
	let sig = space_file_path(app, record, file).and_then(|p| stat_sig(Path::new(&p)).ok());
	patch_file(app, space_id, file_id, &[("status", Some(FileStatus::Ready.into())), ("contentFp", Some("".into())), ("statSig", sig.map(Json::from)), ("sourceId", None), ("transcriptId", transcript_id.map(Json::from)), ("approvedForFacts", None), ("error", None)]);
}

/// A file's text for the notes pipeline: a recording's or document's saved (or freshly made)
/// text, the file itself otherwise.
pub(super) async fn file_text(app: &Arc<App>, space_id: &str, file: &Json, abs: &Path, fp: &str) -> Result<String, TextError> {
	let (name, file_id) = (file["name"].str_or_empty(), file["id"].str_or_empty());
	let recording = is_recording_file(name);
	let read = || async { file_to_text(&app.pdf, abs).await.map_err(|err| TextError::Failed(err.to_string())) };
	if !recording && !DOCUMENT_EXTENSIONS.contains(&extension_of(name).as_str()) {
		return read().await;
	}
	if let Some(cached) = read_cached_text(app, space_id, file_id, name, fp) {
		return Ok(cached);
	}
	let text = if recording {
		let out = transcript_path_of(app, space_id, file_id).ok_or_else(|| TextError::Failed(format!("Invalid space id: {space_id}")))?;
		transcribe_recording(&app.spaces.speech_model, &app.paths, abs, &out).await.map_err(|err| match err {
			TranscribeError::WhisperMissing(missing) => TextError::WhisperMissing(missing.to_string()),
			TranscribeError::Failed(message) => TextError::Failed(message),
		})?
	} else {
		read().await?
	};
	// Removed, or its space deleted, during the read: saving would bring its folder back.
	if still_there(app, space_id, file_id) {
		write_cached_text(app, space_id, file_id, name, fp, &text);
	}
	Ok(text)
}

#[cfg(test)]
mod tests {
	use gs_base::clock;
	use gs_core::spaces::sync_overview::{SyncItemKind, space_sync_status};
	use gs_json::json;
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::put_settings_section;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::files::retry_file;
	use crate::spaces::folder::{ScanFor, scan_linked_folder};
	use crate::spaces::space_card::readable_path;
	use crate::spaces::{add_copied_file, add_file_from_path, set_file_kind, write_agent_file};

	#[test]
	fn a_queue_that_panics_is_freed_and_one_that_ends_normally_is_left_alone() {
		let root = scratch_dir("queue-guard");
		let app = test_app(&root);
		let queue_of = |space_id: &str, file_id: &str| {
			app.spaces.queues.lock().entry(space_id.to_owned()).or_default().running = true;
			app.spaces.queued.lock().insert(format!("{space_id}:{file_id}"));
		};
		queue_of("s1", "f1");
		queue_of("s2", "f2");
		drop(QueueGuard { app: app.clone(), space_id: "s1".to_owned() });
		assert!(app.spaces.queues.lock().contains_key("s1"), "a normal end leaves the queue to its owner");
		let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			let _guard = QueueGuard { app: app.clone(), space_id: "s1".to_owned() };
			panic!("the queue broke");
		}));
		assert!(panicked.is_err());
		assert!(!app.spaces.queues.lock().contains_key("s1"));
		assert_eq!(app.spaces.queued.lock().iter().collect::<Vec<_>>(), ["s2:f2"]);
		assert!(app.spaces.queues.lock().contains_key("s2"));
	}

	/// The space's file named `name`, once no file waits in a queue.
	async fn settled_file(app: &App, space_id: &str, name: &str) -> Json {
		for _ in 0..400 {
			let record = app.stores.spaces.get_space(space_id).unwrap();
			let file = record["files"].items().iter().find(|f| f["name"].as_str() == Some(name));
			if let Some(file) = file.filter(|f| !FileStatus::of(f).is_some_and(FileStatus::is_waiting))
				&& app.spaces.queues.lock().is_empty()
			{
				return file.clone();
			}
			clock::sleep(10).await;
		}
		panic!("{name} was never read");
	}

	#[tokio::test]
	async fn space_info_that_cannot_be_read_says_why() {
		let root = scratch_dir("unreadable-info");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let id = add_copied_file(&app, &space_id, "Syllabus.docx", b"not a Word file").unwrap()["id"].as_str().unwrap().to_owned();
		let as_study = settled_file(&app, &space_id, "Syllabus.docx").await;
		assert_eq!(as_study["status"], json!("failed"));

		set_file_kind(&app, &space_id, &id, FileKind::Info).unwrap();
		let as_info = settled_file(&app, &space_id, "Syllabus.docx").await;
		assert_eq!((&as_info["kind"], &as_info["status"], &as_info["error"]), (&json!("info"), &json!("failed"), &as_study["error"]));
		let status = space_sync_status(&app.stores.spaces.get_space(&space_id).unwrap(), &Json::Null, 0);
		assert_eq!(status.items.iter().map(|item| (item.name.as_str(), item.kind, item.error.as_deref())).collect::<Vec<_>>(), [("Syllabus.docx", SyncItemKind::FailedRead, as_study["error"].as_str())]);

		// A recording with no transcript is ready as it is: it is never transcribed for space info alone.
		write_agent_file(&app, &space_id, "Lecture 1.mp3", b"sound", FileKind::Info).unwrap();
		let recording = settled_file(&app, &space_id, "Lecture 1.mp3").await;
		assert_eq!((&recording["status"], recording.get("error")), (&json!("ready"), None));
	}

	#[tokio::test]
	async fn a_transcript_stays_with_its_recording_and_goes_when_another_replaces_it() {
		let root = scratch_dir("replaced-recording");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let added = add_copied_file(&app, &space_id, "Lecture 1.mp3", b"sound").unwrap();
		let id = added["id"].as_str().unwrap();
		let path = transcript_path_of(&app, &space_id, id).unwrap();
		// Transcribed before the queue first runs, so nothing is transcribed here.
		fsx::write_text_atomic(&path, "Cells divide.\n").unwrap();
		write_cached_text(&app, &space_id, id, "Lecture 1.mp3", &gs_base::hash::sha256_hex(b"sound")[..16], "Cells divide.");
		let transcript = |file: &Json| readable_path(&app, &app.stores.spaces.get_space(&space_id).unwrap(), file);
		let as_study = settled_file(&app, &space_id, "Lecture 1.mp3").await;
		assert_eq!((&as_study["status"], transcript(&as_study).is_some()), (&json!("waiting-approval"), true), "{as_study:?}");
		// godspeed 0.5.8 and older saved the transcript alone.
		drop_file_texts(&app, &space_id, id);
		fsx::write_text_atomic(&path, "Cells divide.\n").unwrap();
		set_file_kind(&app, &space_id, id, FileKind::Info).unwrap();
		let as_info = settled_file(&app, &space_id, "Lecture 1.mp3").await;
		assert_eq!((&as_info["status"], transcript(&as_info).is_some()), (&json!("ready"), true), "a new kind keeps the transcript: {as_info:?}");

		let sound = space_file_path(&app, &app.stores.spaces.get_space(&space_id).unwrap(), &as_info).unwrap();
		fsx::write_atomic(Path::new(&sound), b"another sound", None).unwrap();
		drop_replaced_recording(&app, &space_id, &as_info, "the new fingerprint").await;
		let waiting = file_in(&app.stores.spaces.get_space(&space_id).unwrap(), id).unwrap()["status"].clone();
		assert_eq!((waiting, path.exists()), (json!("pending"), false), "a quit now would leave it as read");
		enqueue_file(&app, &space_id, id);
		let replaced = settled_file(&app, &space_id, "Lecture 1.mp3").await;
		assert_eq!((&replaced["status"], transcript(&replaced)), (&json!("ready"), None), "the first recording's words are not this one's");
	}

	#[tokio::test]
	async fn an_unreadable_linked_file_is_read_again_only_when_asked() {
		let root = scratch_dir("unreadable-linked");
		let app = test_app(&root);
		let folder = root.join("notes");
		let broken = folder.join("Notes.docx");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_text_atomic(&broken, "not a Word file").unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&space_id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		scan_linked_folder(&app, &space_id, ScanFor::NewFolder);
		let failed = settled_file(&app, &space_id, "Notes.docx").await;
		assert_eq!((failed["status"].as_str(), failed["statSig"].as_str()), (Some("failed"), Some(stat_sig(&broken).unwrap().as_str())));

		scan_linked_folder(&app, &space_id, ScanFor::NewFolder);
		assert!(app.spaces.queued.lock().is_empty(), "the scan queued a file that did not change");

		retry_file(&app, &space_id, failed["id"].as_str().unwrap()).unwrap();
		assert_eq!(app.spaces.queued.lock().len(), 1);
		let again = settled_file(&app, &space_id, "Notes.docx").await;
		assert_eq!((&again["status"], &again["error"]), (&failed["status"], &failed["error"]));
	}

	/// A space linked to a folder whose one file, "Lecture.docx", was read and is no Word file.
	/// Returns the space's id, the file as saved, and its path.
	async fn unreadable_lecture(app: &Arc<App>, root: &Path) -> (String, Json, std::path::PathBuf) {
		let folder = root.join("notes");
		let lecture = folder.join("Lecture.docx");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_text_atomic(&lecture, "Cells divide.").unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&space_id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		scan_linked_folder(app, &space_id, ScanFor::NewFolder);
		let failed = settled_file(app, &space_id, "Lecture.docx").await;
		assert_eq!(failed["status"], json!("failed"));
		let path = space_file_path(app, &app.stores.spaces.get_space(&space_id).unwrap(), &failed).unwrap();
		(space_id, failed, path.into())
	}

	#[tokio::test]
	async fn a_file_renamed_while_it_was_read_is_read_again_under_its_new_name() {
		let root = scratch_dir("renamed-in-read");
		let app = test_app(&root);
		let (space_id, file, lecture) = unreadable_lecture(&app, &root).await;
		crate::spaces::move_tree_entry(&app, &space_id, "Lecture.docx", "Lecture.md").unwrap();
		// The read that began under the old name fails after the rename.
		fsx::write_text_atomic(&lecture, "Cells divide.").unwrap();
		read_and_import(&app, &space_id, &file, &lecture, &mut None).await.unwrap();
		let read = settled_file(&app, &space_id, "Lecture.md").await;
		assert_eq!((&read["id"], &read["status"], read.get("error")), (&file["id"], &json!("waiting-approval"), None), "{read:?}");
	}

	#[tokio::test]
	async fn a_file_renamed_outside_godspeed_while_it_was_read_waits_for_the_folder_scan() {
		let root = scratch_dir("renamed-outside-in-read");
		let app = test_app(&root);
		let (space_id, file, lecture) = unreadable_lecture(&app, &root).await;
		std::fs::rename(&lecture, lecture.with_file_name("Week 1.docx")).unwrap();
		let failure = [("status", Some(FileStatus::Failed.into())), ("contentFp", Some("abc".into())), ("statSig", Some("1:2".into())), ("error", Some("No such file or directory".into()))];
		save_failed_read(&app, &space_id, file["id"].as_str().unwrap(), &lecture, &failure);
		let saved = settled_file(&app, &space_id, "Lecture.docx").await;
		assert_eq!((saved["error"].as_str(), saved["contentFp"].as_str(), saved.get("statSig")), (Some(FILE_NOT_FOUND), Some("abc"), None), "a signature would stop the scan from reading it");
	}

	#[test]
	fn only_a_first_read_of_a_kind_nobody_set_sorts() {
		let file = |extra: Json| {
			let mut file = json!({ "id": "f1", "origin": "copied", "name": "Syllabus.md", "kind": "study", "contentFp": "" });
			for (key, value) in extra.as_obj().unwrap().iter() {
				file.as_obj_mut().unwrap().insert(key.as_str(), value.clone());
			}
			file
		};
		assert!(sorts_on_read(&file(json!({}))));
		assert!(sorts_on_read(&file(json!({ "origin": "linked" }))));
		assert!(!sorts_on_read(&file(json!({ "kindChosen": true }))));
		assert!(!sorts_on_read(&file(json!({ "contentFp": "abc" }))), "read before");
		assert!(!sorts_on_read(&file(json!({ "name": "Lecture 1.vtt" }))));
		assert!(!sorts_on_read(&file(json!({ "name": "Lecture 1.mp3" }))));
	}

	/// A copied study file, "Week 1.md", that waits for the learner. Returns its space's id and its own.
	async fn waiting_file(app: &Arc<App>) -> (String, String) {
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let id = add_copied_file(app, &space_id, "Week 1.md", b"Cells divide.").unwrap()["id"].as_str().unwrap().to_owned();
		assert_eq!(settled_file(app, &space_id, "Week 1.md").await["status"], json!("waiting-approval"));
		(space_id, id)
	}

	/// `waiting_file` after the learner approved it and its facts could not be built.
	async fn approved_file_that_failed(app: &Arc<App>, agent: &FakeAgent) -> (String, String) {
		use_runtime(app, agent.runtime());
		let (space_id, id) = waiting_file(app).await;
		agent.push(vec![FakeStep::Fail("The model is down.".to_owned())]);
		crate::spaces::proposals::decide_files(app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		let failed = settled_file(app, &space_id, "Week 1.md").await;
		assert_eq!((&failed["status"], &failed["error"]), (&json!("failed"), &json!("The model is down.")), "the learner reads the reason alone");
		(space_id, id)
	}

	/// The teacher reads the reason to the learner, so it names the switch's place on screen.
	#[tokio::test]
	async fn a_study_file_added_while_the_graph_is_off_waits_with_the_switchs_place() {
		let root = scratch_dir("graph-off-reason");
		let app = test_app(&root);
		put_settings_section(&app, "graph", &json!({ "enabled": false })).unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let id = add_copied_file(&app, &space_id, "Week 1.md", b"Cells divide.").unwrap()["id"].as_str().unwrap().to_owned();
		let file = || file_in(&app.stores.spaces.get_space(&space_id).unwrap(), &id).unwrap().clone();
		for _ in 0..400 {
			if file()["error"].truthy() {
				break;
			}
			clock::sleep(10).await;
		}
		assert_eq!((file()["status"].as_str(), file()["error"].as_str()), (Some("pending"), Some("The Graph is turned off in Settings, Teacher")));
	}

	#[tokio::test]
	async fn an_approved_file_that_failed_is_not_asked_about_again_on_retry() {
		let root = scratch_dir("retry-approved");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		let (space_id, id) = approved_file_that_failed(&app, &agent).await;

		agent.push(vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [] }) }]);
		retry_file(&app, &space_id, &id).unwrap();
		let read = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&read["status"], read.get("approvedForFacts")), (&json!("ready"), None), "{read:?}");
	}

	/// How often `agent` was asked something.
	#[cfg(unix)]
	fn times_asked(agent: &FakeAgent) -> usize {
		agent.sent().iter().filter(|m| m["type"].as_str() == Some("send")).count()
	}

	/// "Week 1.md" as saved, once nothing can be saved in its space and its queue has ended.
	#[cfg(unix)]
	async fn ended_unsaved(app: &App, space_id: &str, id: &str) -> Json {
		let ended = async {
			while !app.spaces.queues.lock().is_empty() {
				clock::sleep(5).await;
			}
		};
		clock::within(4_000, ended).await.expect("the read ends");
		file_in(&app.stores.spaces.get_space(space_id).unwrap(), id).unwrap().clone()
	}

	/// The minute's pass saves "Week 1.md" as failed without asking `agent`, and a retry reads it.
	#[cfg(unix)]
	async fn fails_and_is_read_on_retry(app: &Arc<App>, agent: &FakeAgent, space_id: &str, id: &str) {
		let asked = times_asked(agent);
		fail_unsaved_reads(app);
		let failed = settled_file(app, space_id, "Week 1.md").await;
		assert_eq!((&failed["status"], failed["error"].as_str()), (&json!("failed"), Some(READ_NOT_SAVED)), "{failed:?}");
		assert!(app.spaces.unsaved_reads.lock().is_empty() && app.spaces.queued.lock().is_empty());
		assert_eq!(times_asked(agent), asked, "no tokens are spent before the learner asks");

		agent.push(vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [] }) }]);
		retry_file(app, space_id, id).unwrap();
		let read = settled_file(app, space_id, "Week 1.md").await;
		assert_eq!((&read["status"], read.get("error")), (&json!("ready"), None), "{read:?}");
		fail_unsaved_reads(app);
		assert_eq!(settled_file(app, space_id, "Week 1.md").await, read, "a file read meanwhile is left alone");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_read_whose_end_could_not_be_saved_is_failed_a_minute_later() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("read-end-unsaved");
		let app = test_app(&root);
		let agent = FakeAgent::new(vec![vec![FakeStep::Silence]]);
		use_runtime(&app, agent.runtime());
		let (space_id, id) = waiting_file(&app).await;
		crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		let reading = async {
			while times_asked(&agent) == 0 {
				clock::sleep(5).await;
			}
		};
		clock::within(4_000, reading).await.expect("the agent is asked");
		fail_unsaved_reads(&app);
		assert!(app.spaces.unsaved_reads.lock().is_empty(), "a file being read is left alone");

		let space_dir = app.paths.spaces.join(&space_id);
		set_writable(&space_dir, false);
		let stopped = crate::graph::extraction_runs::abort_extraction(&app, &source_id_for(&space_id, &id));
		let stuck = ended_unsaved(&app, &space_id, &id).await;
		fail_unsaved_reads(&app);
		let still_noted = app.spaces.unsaved_reads.lock().len();
		set_writable(&space_dir, true);
		assert!(stopped, "its read was running");
		assert_eq!((stuck["status"].as_str(), still_noted), (Some("extracting"), 1), "{stuck:?}");
		fails_and_is_read_on_retry(&app, &agent, &space_id, &id).await;
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_file_whose_read_a_failed_space_delete_stopped_is_read_again() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("read-delete-fails");
		let app = test_app(&root);
		let submit = FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [] }) };
		let agent = FakeAgent::new(vec![vec![FakeStep::Silence], vec![submit]]);
		use_runtime(&app, agent.runtime());
		let (space_id, id) = waiting_file(&app).await;
		crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		let reading = async {
			while times_asked(&agent) == 0 {
				clock::sleep(5).await;
			}
		};
		clock::within(4_000, reading).await.expect("the agent is asked");

		set_writable(&app.paths.spaces, false);
		let failed = crate::spaces::delete_space(&app, &space_id).await;
		set_writable(&app.paths.spaces, true);
		assert!(failed.is_err());
		let read = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&read["status"], read.get("error"), times_asked(&agent)), (&json!("ready"), None, 2), "{read:?}");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn no_agent_is_asked_when_the_start_of_a_read_cannot_be_saved() {
		use crate::app::test_support::set_writable;

		let root = scratch_dir("read-start-unsaved");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let (space_id, id) = waiting_file(&app).await;
		// The queue's task runs only once this test waits for it.
		crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		let space_dir = app.paths.spaces.join(&space_id);
		set_writable(&space_dir, false);
		let stuck = ended_unsaved(&app, &space_id, &id).await;
		set_writable(&space_dir, true);
		assert_eq!((stuck["status"].as_str(), times_asked(&agent)), (Some("pending"), 0), "{stuck:?}");
		fails_and_is_read_on_retry(&app, &agent, &space_id, &id).await;
	}

	#[tokio::test]
	async fn an_approved_file_that_failed_and_then_changed_waits_for_the_learner_again() {
		let root = scratch_dir("retry-changed");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		let (space_id, id) = approved_file_that_failed(&app, &agent).await;
		let asked = || agent.sent().iter().filter(|m| m["type"].as_str() == Some("send")).count();
		let before = asked();

		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let copy = space_file_path(&app, &record, file_in(&record, &id).unwrap()).unwrap();
		fsx::write_text_atomic(Path::new(&copy), "Cells divide in four phases.").unwrap();
		retry_file(&app, &space_id, &id).unwrap();
		let changed = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&changed["status"], changed.get("approvedForFacts")), (&json!("waiting-approval"), None), "{changed:?}");
		assert_eq!(asked(), before, "contents nobody approved were sent to the agent");
	}

	#[tokio::test]
	async fn a_failed_file_nobody_approved_waits_for_the_learner_on_retry() {
		let root = scratch_dir("retry-unapproved");
		let app = test_app(&root);
		let (space_id, id) = waiting_file(&app).await;
		patch_file(&app, &space_id, &id, &[("status", Some(FileStatus::Failed.into())), ("error", Some("Operation timed out".into()))]);
		retry_file(&app, &space_id, &id).unwrap();
		assert_eq!(settled_file(&app, &space_id, "Week 1.md").await["status"], json!("waiting-approval"));
	}

	#[tokio::test]
	async fn a_changed_folder_file_waits_for_the_learner_even_with_the_teachers_mark() {
		let root = scratch_dir("linked-written");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_text_atomic(&folder.join("Guide.md"), "Cells divide in four phases.").unwrap();
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&space_id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		let guide = json!({ "id": "f1", "origin": "linked", "name": "Guide.md", "path": "Guide.md", "kind": "study", "contentFp": "old", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z", "written": true });
		app.stores.spaces.save_files(&space_id, vec![guide], &[]).unwrap();
		enqueue_file(&app, &space_id, "f1");
		assert_eq!(settled_file(&app, &space_id, "Guide.md").await["status"], json!("waiting-approval"));
	}

	#[tokio::test]
	async fn a_first_read_the_agent_never_answered_is_sorted_on_retry_and_a_later_read_is_not() {
		let root = scratch_dir("retry-sorting");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		let findings = |space_info: bool| vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [], "spaceInfo": space_info }) }];
		let (space_id, id) = approved_file_that_failed(&app, &agent).await;
		assert_eq!(app.stores.graphs.read_sources(Some(&space_id)).unwrap(), Vec::<Json>::new(), "the failed import left its source in the graph");
		agent.push_for(ASKS_IF_LOGISTICS, findings(true));
		retry_file(&app, &space_id, &id).unwrap();
		let sorted = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&sorted["kind"], &sorted["sortedAsInfo"], &sorted["status"]), (&json!("info"), &json!(true), &json!("ready")), "{sorted:?}");

		// Read once as study material, so a failed import of its new contents leaves nothing to sort.
		let (space_id, id) = waiting_file(&app).await;
		let approve = || crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		agent.push_for(ASKS_IF_LOGISTICS, findings(false));
		approve();
		assert_eq!(settled_file(&app, &space_id, "Week 1.md").await["status"], json!("ready"));
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let copy = space_file_path(&app, &record, file_in(&record, &id).unwrap()).unwrap();
		fsx::write_text_atomic(Path::new(&copy), "Cells divide in four phases.").unwrap();
		enqueue_file(&app, &space_id, &id);
		assert_eq!(settled_file(&app, &space_id, "Week 1.md").await["status"], json!("waiting-approval"));
		agent.push(vec![FakeStep::Fail("The model is down.".to_owned())]);
		approve();
		assert_eq!(settled_file(&app, &space_id, "Week 1.md").await["status"], json!("failed"));
		agent.push(vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [] }) }]);
		agent.push_for(ASKS_IF_LOGISTICS, findings(true));
		retry_file(&app, &space_id, &id).unwrap();
		let read = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&read["kind"], &read["status"], read.get("sortedAsInfo")), (&json!("study"), &json!("ready"), None), "{read:?}");
	}

	#[tokio::test]
	async fn a_first_read_the_learner_stopped_is_sorted_on_retry() {
		let root = scratch_dir("stopped-sorting");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let (space_id, id) = waiting_file(&app).await;
		agent.push(vec![FakeStep::Silence]);
		crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		for _ in 0..400 {
			if agent.sent().iter().any(|m| m["type"].as_str() == Some("send")) {
				break;
			}
			clock::sleep(10).await;
		}
		assert!(crate::graph::extraction_runs::abort_extraction(&app, &source_id_for(&space_id, &id)), "no read to stop");
		let stopped = settled_file(&app, &space_id, "Week 1.md").await;
		assert_eq!((&stopped["status"], &stopped["error"]), (&json!("failed"), &json!(READ_STOPPED)), "the learner reads why it has no facts");
		agent.push_for(ASKS_IF_LOGISTICS, vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [], "spaceInfo": true }) }]);
		retry_file(&app, &space_id, &id).unwrap();
		assert_eq!(settled_file(&app, &space_id, "Week 1.md").await["sortedAsInfo"], json!(true));
	}

	#[tokio::test]
	async fn a_tex_whose_pdf_is_added_while_it_is_read_ends_with_no_facts_of_its_own() {
		let root = scratch_dir("tex-in-read");
		let app = test_app(&root);
		let go_on = Arc::new(tokio::sync::Notify::new());
		let submit = FakeStep::Tool { name: "submit_findings".to_owned(), args: json!({ "propositions": [], "chains": [], "reteaches": [] }) };
		let agent = FakeAgent::new(vec![vec![FakeStep::Hold(go_on.clone()), submit]]);
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		let id = add_copied_file(&app, &space_id, "HW 3.tex", b"Prove that the sum of two even numbers is even.").unwrap()["id"].as_str().unwrap().to_owned();
		assert_eq!(settled_file(&app, &space_id, "HW 3.tex").await["status"], json!("waiting-approval"));
		crate::spaces::proposals::decide_files(&app, &space_id, std::slice::from_ref(&id), &[]).unwrap();
		let status = || file_in(&app.stores.spaces.get_space(&space_id).unwrap(), &id).unwrap()["status"].clone();
		let reading = async {
			while status() != json!("extracting") {
				clock::sleep(10).await;
			}
		};
		clock::within(4_000, reading).await.expect("the .tex is read");
		let pdf = add_copied_file(&app, &space_id, "HW 3.pdf", b"%PDF-1.4").unwrap();
		go_on.notify_one();

		let tex = settled_file(&app, &space_id, "HW 3.tex").await;
		assert_eq!((&tex["status"], &tex["pdfId"], tex["contentFp"].as_str(), tex.get("sourceId")), (&json!("ready"), &pdf["id"], Some(""), None), "{tex:?}");
		assert!(agent.sent().iter().any(|m| m["type"].as_str() == Some("send")), "its read had begun");
		assert_eq!(app.stores.graphs.read_sources(Some(&space_id)).unwrap(), Vec::<Json>::new(), "the .tex left its facts in the graph");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_tex_whose_old_facts_cannot_be_removed_is_not_marked_as_read() {
		use gs_store::graph::Ledger;

		use crate::app::test_support::{give_fact, set_writable};

		let root = scratch_dir("tex-facts-fail");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		let tex = json!({ "id": "f_tex", "origin": "copied", "name": "HW 3.tex", "path": "f_tex/HW 3.tex", "kind": "study", "contentFp": "x", "sourceId": source_id_for(&space_id, "f_tex"), "status": "pending", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&space_id, vec![tex], &[]).unwrap();
		let graph_dir = give_fact(&app, &space_id, "f_tex");
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let saved = || file_in(&app.stores.spaces.get_space(&space_id).unwrap(), "f_tex").unwrap().clone();
		let tex = saved();
		set_writable(&graph_dir, false);
		take_facts_from(&app, &record, &tex, None);
		set_writable(&graph_dir, true);
		assert_eq!(saved(), tex, "its facts are still in the graph");

		take_facts_from(&app, &record, &tex, None);
		assert_eq!((saved()["status"].as_str(), saved().get("sourceId")), (Some("ready"), None));
		assert!(app.stores.graphs.read(Some(&space_id), Ledger::Nodes).unwrap().is_empty());
	}

	/// Where a reading is asked whether its file is logistics.
	const ASKS_IF_LOGISTICS: &str = "spaceInfo: true";

	/// The stand-in agent reads `files` files: logistics whenever it is asked whether the file is.
	fn reads_as_logistics(app: &Arc<App>, files: usize) -> FakeAgent {
		let agent = FakeAgent::default();
		let submit = |findings: Json| vec![FakeStep::Tool { name: "submit_findings".to_owned(), args: findings }];
		for _ in 0..files {
			agent.push(submit(json!({ "propositions": [], "chains": [], "reteaches": [] })));
			agent.push_for(ASKS_IF_LOGISTICS, submit(json!({ "propositions": [], "chains": [], "reteaches": [], "spaceInfo": true })));
		}
		use_runtime(app, agent.runtime());
		agent
	}

	/// The files among `names` whose reading asked whether they are logistics.
	fn asked_if_logistics(agent: &FakeAgent, names: &[&str]) -> Vec<String> {
		let sent = agent.sent();
		let sessions = sent.iter().filter(|m| m["type"].as_str() == Some("open") && m["systemPrompt"].str_or_empty().contains(ASKS_IF_LOGISTICS)).map(|m| m["session"].clone());
		let read = |session: Json| sent.iter().find(|m| m["type"].as_str() == Some("send") && m["session"] == session).map(|m| m["content"][0]["text"].str_or_empty().to_owned()).unwrap_or_default();
		sessions.map(|session| names.iter().find(|n| read(session.clone()).contains(**n)).expect("the file's name in the reading").to_string()).collect()
	}

	#[tokio::test]
	async fn a_file_the_learner_added_is_sorted_on_its_first_read_and_a_kind_set_on_purpose_is_not() {
		let root = scratch_dir("sorting");
		let app = test_app(&root);
		let agent = reads_as_logistics(&app, 5);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
		let id = |file: Json| file["id"].as_str().unwrap().to_owned();
		let syllabus = id(add_copied_file(&app, &space_id, "Syllabus.md", b"Office hours move to Tuesday.").unwrap());
		let moved = id(add_copied_file(&app, &space_id, "Week 1.md", b"Cells divide.").unwrap());
		set_file_kind(&app, &space_id, &moved, FileKind::Study).unwrap();
		let written = id(write_agent_file(&app, &space_id, "Study guide.md", b"Mitosis has four phases.", FileKind::Study).unwrap().0);
		let reading = root.join("Reading.md");
		fsx::write_text_atomic(&reading, "Meiosis halves the chromosomes.").unwrap();
		let from_path = id(add_file_from_path(&app, &space_id, reading.to_str().unwrap(), FileKind::Study).unwrap());
		let transcript = id(add_copied_file(&app, &space_id, "Lecture 1.vtt", b"WEBVTT\n\n00:00.000 --> 00:02.000\nCells divide.\n").unwrap());

		let file = |file_id: &str| file_in(&app.stores.spaces.get_space(&space_id).unwrap(), file_id).unwrap().clone();
		for _ in 0..400 {
			if [&syllabus, &moved, &from_path, &transcript].iter().all(|f| file(f)["status"] == json!("waiting-approval")) && file(&written)["status"] == json!("ready") {
				break;
			}
			clock::sleep(10).await;
		}
		crate::spaces::proposals::decide_files(&app, &space_id, &[syllabus.clone(), moved.clone(), from_path.clone(), transcript.clone()], &[]).unwrap();
		for _ in 0..400 {
			if [&syllabus, &moved, &written, &from_path, &transcript].iter().all(|f| file(f)["status"] == json!("ready")) {
				break;
			}
			clock::sleep(10).await;
		}
		let names = ["Syllabus.md", "Week 1.md", "Study guide.md", "Reading.md", "Lecture 1.vtt"];
		assert_eq!(asked_if_logistics(&agent, &names), ["Syllabus.md"]);
		assert_eq!((&file(&syllabus)["kind"], &file(&syllabus)["sortedAsInfo"]), (&json!("info"), &json!(true)));
		for kept in [&moved, &written, &from_path, &transcript] {
			let kept = file(kept);
			assert_eq!((&kept["kind"], &kept["status"], kept.get("sortedAsInfo")), (&json!("study"), &json!("ready"), None), "{kept:?}");
		}
	}
}
