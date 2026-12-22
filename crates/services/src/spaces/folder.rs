//! Linking, unlinking and scanning a space's folder on this computer (spaces.ts). A scan adds new
//! files (with the kind of the series they join), rebuilds edited ones and drops deleted ones,
//! each once the change has held still for SETTLE_MS. A new file with the contents of a copied
//! file, or of a folder file that just went (renamed or moved), takes over that file's entry.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use gs_base::config::{is_absolute, resolve};
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::{clock, fsx, time};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::spaces::lecture_transcript::transcript_for;
use gs_core::spaces::linked_folder::folder_source;
use gs_core::spaces::new_files::kinds_for_new_files;
use gs_files::fingerprint::fingerprint_file;
use gs_files::walk::{SkippedFiles, walk_linked_folder};
use gs_json::{Json, Obj, json};

use super::space_card::space_file_path;
use super::vault_skip::{godspeeds_new_notes, scan_skip};
use super::files::{drop_file, file_in, import_running, mutate_files, new_file_id};
use super::pipeline::enqueue_file;
use super::state::SeenFile;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;
use crate::app::agent_actions::record_folder_files;

/// How long a folder change must hold still before a scan acts on it: a file still being written
/// or downloaded (a synced Drive folder) keeps changing size, and reading half a PDF would mean
/// building it twice.
pub(super) const SETTLE_MS: i64 = 30_000;

const FOLDER_NOT_RESPONDING: &str = "That folder isn't responding. If it's on Google Drive, make sure Drive is open and not paused, then try again.";

/// Errors of a folder that is there but not answering (a synced folder whose app is paused or
/// offline), unlike one that is gone.
fn not_responding(err: &io::Error) -> bool {
	matches!(fsx::error_code(err), Some("ETIMEDOUT" | "EIO" | "EAGAIN" | "ECANCELED"))
}

/// `${st.mtimeMs}:${st.size}`: a file's change signature.
pub(super) fn stat_sig(file: &Path) -> io::Result<String> {
	let meta = std::fs::metadata(file)?;
	Ok(format!("{}:{}", gs_json::js_number(fsx::modified_ms(&meta)), meta.len()))
}

/// Links a folder to a space that has none. The learner never swaps a space's folder by a drop or
/// the bar's Add a folder, since the swap drops the old folder's files from the space; the teacher's
/// tool may, through `link_folder`.
pub fn link_first_folder(app: &Arc<App>, space_id: &str, folder: &str) -> SpaceOutcome<Json> {
	let resolved = checked_folder(app, folder)?;
	{
		// Held from the check to the save, and link_folder saves under it too, so a link the teacher
		// makes in between is never swapped out. The folder's slow read below runs without it.
		let _held = app.locks.lock(LockKey::Space(space_id));
		if open_space(app, space_id)?["linkedFolder"].truthy() {
			return fail("has_folder", "This space already has a folder.");
		}
		save_linked_folder(app, space_id, &resolved)?;
	}
	read_new_folder(app, space_id)
}

pub fn link_folder(app: &Arc<App>, space_id: &str, folder: &str) -> SpaceOutcome<Json> {
	open_space(app, space_id)?;
	let resolved = checked_folder(app, folder)?;
	// Linking another folder keeps the old folder's file entries: the scan drops the ones the new
	// folder lacks, and a file at the same path with the same contents keeps its facts.
	{
		let _held = app.locks.lock(LockKey::Space(space_id));
		save_linked_folder(app, space_id, &resolved)?;
	}
	read_new_folder(app, space_id)
}

/// The space a folder may be linked to. The scan skips closed spaces, so a link to one would add
/// nothing.
fn open_space(app: &Arc<App>, space_id: &str) -> SpaceOutcome<Json> {
	let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
	if record["closed"].truthy() {
		return fail("closed", "This space is closed. Reopen it first, then link the folder.");
	}
	Ok(record)
}

/// `folder` resolved, once it is a folder a space may link.
fn checked_folder(app: &Arc<App>, folder: &str) -> SpaceOutcome<String> {
	if !is_absolute(folder) {
		return fail("bad_path", "Give the folder's full (absolute) path");
	}
	if let Some(problem) = crate::app::agent_folder::shortcut_path_problem(app, folder) {
		return fail("shortcuts_folder", problem);
	}
	match std::fs::metadata(folder) {
		Ok(meta) if !meta.is_dir() => return fail("not_a_folder", format!("{folder} is not a folder")),
		Ok(_) => {}
		Err(err) if not_responding(&err) => return fail("folder_not_responding", FOLDER_NOT_RESPONDING),
		Err(_) => return fail("folder_not_found", format!("No folder at {folder}")),
	}
	Ok(resolve(Path::new(folder)).to_string_lossy().into_owned())
}

fn save_linked_folder(app: &Arc<App>, space_id: &str, resolved: &str) -> SpaceOutcome<()> {
	app.stores.spaces.update_space(space_id, &json!({ "linkedFolder": resolved })).map(|_| ()).map_err(SpaceFailure::thrown)
}

/// Watches and reads a folder just linked; Ok is the space after.
fn read_new_folder(app: &Arc<App>, space_id: &str) -> SpaceOutcome<Json> {
	super::folder_watch::sync_folder_watchers(app);
	scan_linked_folder(app, space_id, true);
	app.stores.spaces.get_space(space_id).ok_or_else(|| SpaceFailure::thrown("the space went away"))
}

/// Unlink: the linked files leave the space, their facts with them.
pub(crate) fn unlink_folder(app: &Arc<App>, space_id: &str) -> SpaceOutcome<Json> {
	let updated = {
		// Held until the folder is unlinked, so no scan adds a dropped file back in between: a scan
		// that waited finds no folder and stops.
		let _held = app.locks.lock(LockKey::Space(space_id));
		let Some(record) = app.stores.spaces.get_space(space_id) else { return no_space() };
		if !record["linkedFolder"].truthy() {
			return fail("no_folder", "This space has no linked folder");
		}
		let linked: Vec<Json> = record["files"].items().iter().filter(|f| f["origin"].str_or_empty() == "linked").cloned().collect();
		if linked.iter().any(|f| import_running(app, space_id, f)) {
			return fail("extraction_running", "A linked file is being turned into facts. Try again when it finishes.");
		}
		for file in &linked {
			if let Some(current) = app.stores.spaces.get_space(space_id) {
				drop_file(app, &current, file, false);
			}
		}
		app.spaces.folder_scans.lock().remove(space_id);
		app.stores.spaces.update_space(space_id, &json!({ "linkedFolder": null })).map_err(SpaceFailure::thrown)?
	};
	super::folder_watch::sync_folder_watchers(app);
	Ok(updated)
}

/// The linked folder as its last scan saw it: `{ problem, checkedAt, settling, skipped? }`.
pub(crate) fn folder_status_of(app: &App, space_id: &str) -> Json {
	app.spaces.folder_scans.lock().get(space_id).cloned().unwrap_or_else(|| json!({ "problem": null, "checkedAt": null, "settling": 0 }))
}

fn skipped_json(skipped: &SkippedFiles) -> Json {
	json!({ "count": skipped.count, "examples": skipped.examples.clone(), "google": skipped.google })
}

/// Records a scan's finding. `read` (how many files are settling, and the files skipped) is given
/// when the scan read the folder through (it counts as checked); otherwise the last skipped files
/// are kept. The Files page re-reads when what it shows changes.
fn set_folder_status(app: &App, space_id: &str, problem: Option<&str>, read: Option<(usize, &SkippedFiles)>) {
	let prev = folder_status_of(app, space_id);
	let kept = match read {
		Some((_, skipped)) => skipped_json(skipped),
		None => prev["skipped"].clone(),
	};
	let mut next = Obj::new();
	next.insert("problem", problem.map_or(Json::Null, Json::from));
	next.insert("checkedAt", if read.is_some() { Json::from(time::iso_now()) } else { prev["checkedAt"].clone() });
	next.insert("settling", read.map_or(0, |(settling, _)| settling));
	if kept["count"].as_f64().is_some_and(|c| c > 0.0) {
		next.insert("skipped", kept);
	}
	let next = Json::Obj(next);
	let changed = prev["problem"] != next["problem"] || prev["settling"] != next["settling"] || prev["skipped"] != next["skipped"];
	app.spaces.folder_scans.lock().insert(space_id.to_owned(), next);
	if changed {
		app.events.emit(EventKind::SpacesChanged, json!({}));
	}
}

/// A scan asked for while new files are triaged runs after the triage. True when it waits.
fn wait_for_triage(app: &Arc<App>, space_id: &str, linking: bool) -> bool {
	let Some(triage) = app.spaces.triaging.lock().get(space_id).copied() else { return false };
	let (app, space_id) = (app.clone(), space_id.to_owned());
	detach("spaces", async move {
		triage_done(&app, &space_id, triage).await;
		scan_linked_folder(&app, &space_id, linking);
	});
	true
}

/// The linked folder of a space that is scanned (not closed).
fn scanned_folder(record: &Json) -> Option<&str> {
	record["linkedFolder"].as_str().filter(|f| !f.is_empty() && !record["closed"].truthy())
}

/// One scan of a space's linked folder. `linking` (the folder was just picked) takes the folder as
/// it is at once and announces nothing. Synchronous except for the triage of new files and the
/// queued processing; a scan asked for while new files are triaged runs after the triage.
pub(crate) fn scan_linked_folder(app: &Arc<App>, space_id: &str, linking: bool) {
	if wait_for_triage(app, space_id, linking) {
		return;
	}
	let Some(space) = app.stores.spaces.get_space(space_id) else { return };
	let Some(root) = scanned_folder(&space) else { return };
	let skip = scan_skip(app, Path::new(root));
	let walked = std::fs::metadata(root).and_then(|meta| {
		if !meta.is_dir() {
			return Err(io::Error::other("not a folder"));
		}
		walk_linked_folder(Path::new(root), &app.spaces.text_checks, &skip)
	});
	let walk = match walked {
		Ok(walk) => walk,
		Err(err) => {
			// Folder gone (moved, renamed, drive unplugged) or not answering (Google Drive paused or
			// offline): its files and facts stay, and the Files page says which.
			set_folder_status(app, space_id, Some(if not_responding(&err) { "not-responding" } else { "missing" }), None);
			return;
		}
	};
	let sigs: Vec<(&String, io::Result<String>)> = walk.files.iter().map(|rel| (rel, stat_sig(&Path::new(root).join(rel)))).collect();
	let not_added = godspeeds_new_notes(app, Path::new(root), &space, &skip, &sigs);
	// The folder is read above without the lock (it can be slow); what it means is decided under
	// it, from the record and the files seen as the last scan left them, so two scans at once never
	// both add the same new file.
	let _held = app.locks.lock(LockKey::Space(space_id));
	if wait_for_triage(app, space_id, linking) {
		return;
	}
	let Some(record) = app.stores.spaces.get_space(space_id).filter(|record| scanned_folder(record) == Some(root)) else { return };
	let linked: Vec<&Json> = record["files"].items().iter().filter(|f| f["origin"].str_or_empty() == "linked").collect();
	// A synced folder (Google Drive starting up, signed out) can look empty for a while: that is
	// never taken as every file deleted.
	if !linking && walk.files.is_empty() && !linked.is_empty() {
		set_folder_status(app, space_id, Some("empty"), None);
		return;
	}

	let now = clock::now_ms();
	let before = app.spaces.seen_files.lock().get(space_id).cloned().unwrap_or_default();
	let mut seen: HashMap<String, SeenFile> = HashMap::new();
	let mut settled = |rel: &str, sig: Option<String>| -> bool {
		let since = match before.get(rel) {
			_ if linking => 0,
			Some(last) if last.sig == sig => last.since,
			_ => now,
		};
		seen.insert(rel.to_owned(), SeenFile { sig, since });
		now - since >= SETTLE_MS
	};

	let present: HashSet<&str> = walk.files.iter().map(String::as_str).collect();
	// Like `new Map(linked.map(f => [f.path, f]))`: first place, last file.
	let mut known: Vec<(&str, &Json)> = Vec::new();
	for file in &linked {
		let rel = file["path"].str_or_empty();
		match known.iter_mut().find(|(k, _)| *k == rel) {
			Some(slot) => slot.1 = file,
			None => known.push((rel, file)),
		}
	}
	let known_file = |rel: &str| known.iter().find(|(k, _)| *k == rel).map(|(_, f)| *f);
	// Gone from the folder: facts go. Files in a subfolder that can't be read, files that couldn't
	// be checked, or past the file cap where the walk stopped, are not known to be gone, so they
	// stay.
	let in_unreadable = |rel: &str| walk.unreadable.iter().any(|dir| rel == dir || rel.starts_with(&format!("{dir}/")));
	let mut gone: Vec<Json> = Vec::new();
	for (rel, file) in &known {
		if present.contains(rel) || in_unreadable(rel) || import_running(app, space_id, file) {
			continue;
		}
		if walk.capped && Path::new(root).join(rel).exists() {
			continue;
		}
		if settled(rel, None) {
			gone.push((*file).clone());
		}
	}
	let mut added: Vec<Json> = Vec::new();
	let mut to_process: Vec<String> = Vec::new();
	let mut settling = 0;
	for (rel, sig) in sigs {
		let Ok(sig) = sig else { continue };
		if not_added.contains(rel) && known_file(rel).is_none() {
			continue;
		}
		if !settled(rel, Some(sig.clone())) {
			if known_file(rel).is_none() {
				settling += 1;
			}
			continue;
		}
		if let Some(file) = known_file(rel) {
			if file["statSig"].as_str() != Some(sig.as_str()) && FileStatus::of(file) != Some(FileStatus::Extracting) {
				to_process.push(file["id"].str_or_empty().to_owned());
			}
			continue;
		}
		added.push(new_linked_file(rel, linking));
	}
	app.spaces.seen_files.lock().insert(space_id.to_owned(), seen);
	set_folder_status(app, space_id, if walk.capped { Some("too-many-files") } else { None }, Some((settling, &walk.skipped)));
	for id in &to_process {
		enqueue_file(app, space_id, id);
	}
	if added.is_empty() {
		drop_gone(app, space_id, &gone, !linking);
		return;
	}
	add_found_files(app, space_id, added, gone, !linking);
}

/// The entry for a file the scan found in the folder, before it is read.
fn new_linked_file(rel: &str, linking: bool) -> Json {
	let mut file = Obj::new();
	file.insert("id", new_file_id());
	file.insert("origin", "linked");
	file.insert("name", rel.rsplit('/').next().unwrap_or(rel));
	file.insert("path", rel);
	file.insert("kind", FileKind::Study);
	file.insert("contentFp", "");
	file.insert("status", FileStatus::Pending);
	file.insert("addedAt", time::iso_now());
	if !linking {
		file.insert("foundByScan", true);
	}
	Json::Obj(file)
}

/// Adds the files the scan found, each with the kind its name and the space's files suggest, and
/// triages them together with the files that went.
fn add_found_files(app: &Arc<App>, space_id: &str, mut added: Vec<Json>, gone: Vec<Json>, announce: bool) {
	let existing = app.stores.spaces.get_space(space_id).map(|r| r["files"].items().to_vec()).unwrap_or_default();
	let kinds = kinds_for_new_files(&existing, &added);
	for file in &mut added {
		let kind = kinds.get(file["id"].str_or_empty()).cloned().unwrap_or_else(|| FileKind::Study.as_str().to_owned());
		if let Some(obj) = file.as_obj_mut() {
			obj.insert("kind", kind);
		}
	}
	let ids: Vec<String> = added.iter().map(|f| f["id"].str_or_empty().to_owned()).collect();
	mutate_files(
		app,
		space_id,
		move |mut files| {
			files.extend(added);
			files
		},
		&[],
	);
	triage_new_files(app, space_id, ids, gone, announce);
}

/// Waits until the triage numbered `triage` of this space has ended.
async fn triage_done(app: &App, space_id: &str, triage: u64) {
	loop {
		let notified = app.spaces.settled.notified();
		tokio::pin!(notified);
		notified.as_mut().enable();
		if app.spaces.triaging.lock().get(space_id) != Some(&triage) {
			return;
		}
		notified.await;
	}
}

/// New folder files, before they are read. One with the same contents as a copied file, or as a
/// folder file that just went (renamed or moved), becomes that file's entry, which keeps its id,
/// kind, facts and deadlines. The rest are announced (one notice, however many) and queued, and the
/// gone files nothing matched lose their facts. Runs off the file queue, which can wait a long
/// time for the agent.
fn triage_new_files(app: &Arc<App>, space_id: &str, added_ids: Vec<String>, gone: Vec<Json>, announce: bool) {
	let triage = {
		let mut count = app.spaces.triage_count.lock();
		*count += 1;
		*count
	};
	app.spaces.triaging.lock().insert(space_id.to_owned(), triage);
	let (app, space_id) = (app.clone(), space_id.to_owned());
	detach("spaces", async move {
		let run = gs_base::tasks::spawn("folder", triage_files(app.clone(), space_id.clone(), added_ids, gone, announce));
		if let Err(err) = run.await {
			eprintln!("[spaces] new files in {space_id}: {err}");
		}
		let mut triaging = app.spaces.triaging.lock();
		if triaging.get(&space_id) == Some(&triage) {
			triaging.remove(&space_id);
		}
		drop(triaging);
		app.spaces.settled.notify_waiters();
	});
}

/// The space record as get_space gives it, read again only after a space was written (every space
/// write announces spaces-changed), so triaging hundreds of new files doesn't parse the whole
/// record twice per file.
struct RecordCache {
	changes: tokio::sync::mpsc::UnboundedReceiver<gs_base::events::Event>,
	record: Option<Json>,
}

impl RecordCache {
	fn new(app: &App) -> RecordCache {
		RecordCache { changes: app.events.subscribe(), record: None }
	}

	fn get(&mut self, app: &App, space_id: &str) -> Option<&Json> {
		let mut stale = self.record.is_none();
		while let Ok(event) = self.changes.try_recv() {
			stale |= event.kind == EventKind::SpacesChanged;
		}
		if stale {
			self.record = app.stores.spaces.get_space(space_id);
		}
		self.record.as_ref()
	}
}

/// The entry of a file with the contents `fp`: a copied file, or one of the folder files that went.
fn same_contents<'a>(record: &'a Json, fp: &str, gone: &HashSet<String>) -> Option<&'a Json> {
	record["files"].items().iter().find(|f| f["contentFp"].str_or_empty() == fp && (f["origin"].str_or_empty() == "copied" || gone.contains(f["id"].str_or_empty())))
}

/// Gives the entry with the same contents to the new file `file`, read at `abs`, and deletes the
/// space's own copy when that entry had one. The file was read without the space's lock, and the
/// folder may have been unlinked or swapped meanwhile, so the space is checked again under it. False
/// when nothing was taken over or saved: the copy stays.
fn take_over_entry(app: &Arc<App>, space_id: &str, file: &Json, abs: &str, sig: &str, fp: &str, unmatched: &mut HashSet<String>) -> bool {
	let _held = app.locks.lock(LockKey::Space(space_id));
	let Some(record) = app.stores.spaces.get_space(space_id) else { return false };
	let id = file["id"].str_or_empty();
	if file_in(&record, id).and_then(|listed| space_file_path(app, &record, listed)).as_deref() != Some(abs) {
		return false;
	}
	let Some(matched) = same_contents(&record, fp, unmatched) else { return false };
	let matched_id = matched["id"].str_or_empty();
	unmatched.remove(matched_id);
	let saved = mutate_files(
		app,
		space_id,
		|files| {
			files
				.into_iter()
				.filter(|f| f["id"].as_str() != Some(id))
				.map(|mut f| {
					if f["id"].as_str() == Some(matched_id)
						&& let Some(obj) = f.as_obj_mut()
					{
						obj.insert("origin", "linked");
						obj.insert("name", file["name"].clone());
						obj.insert("path", file["path"].clone());
						obj.insert("statSig", sig);
					}
					f
				})
				.collect()
		},
		&[],
	)
	.is_some();
	if saved && matched["origin"].str_or_empty() == "copied" {
		remove_copy_dir(app, space_id, matched_id);
	}
	saved
}

async fn triage_files(app: Arc<App>, space_id: String, added_ids: Vec<String>, gone: Vec<Json>, announce: bool) {
	let app = &app;
	let space_id = space_id.as_str();
	let mut unmatched: HashSet<String> = gone.iter().map(|f| f["id"].str_or_empty().to_owned()).collect();
	let mut fresh: Vec<Json> = Vec::new();
	let mut cache = RecordCache::new(app);
	for id in &added_ids {
		let Some(record) = cache.get(app, space_id) else { continue };
		let Some(file) = file_in(record, id).cloned() else { continue };
		let Some(abs) = space_file_path(app, record, &file) else { continue };
		// A covered recording is never read (on Google Drive that would download the video).
		if transcript_for(&file, record["files"].items()).is_some() {
			fresh.push(file);
			continue;
		}
		let Ok(sig) = stat_sig(Path::new(&abs)) else {
			fresh.push(file);
			continue;
		};
		// Unreadable (a Drive file that is online-only while offline): the queue marks it failed, with Retry.
		let Ok(fp) = fingerprint_file(Path::new(&abs)).await else {
			fresh.push(file);
			continue;
		};
		let found = cache.get(app, space_id).is_some_and(|record| same_contents(record, &fp, &unmatched).is_some());
		// A file that changed or went while it was read is not known to match any more.
		let taken = found && stat_sig(Path::new(&abs)).is_ok_and(|now| now == sig) && take_over_entry(app, space_id, &file, &abs, &sig, &fp, &mut unmatched);
		if !taken {
			fresh.push(file);
		}
	}
	let still: Vec<Json> = gone
		.into_iter()
		.filter(|file| {
			unmatched.contains(file["id"].str_or_empty())
				&& app.stores.spaces.get_space(space_id).is_some_and(|r| file_in(&r, file["id"].str_or_empty()).is_some())
				&& !import_running(app, space_id, file)
		})
		.collect();
	drop_gone(app, space_id, &still, announce);
	let folder = app.stores.spaces.get_space(space_id).and_then(|r| r["linkedFolder"].as_str().filter(|f| !f.is_empty()).map(str::to_owned));
	if let Some(folder) = folder.filter(|_| announce && !fresh.is_empty()) {
		let files: Vec<Json> = fresh.iter().map(|f| json!({ "id": f["id"], "name": f["name"], "kind": f["kind"] })).collect();
		app.events.emit(EventKind::FilesAdded, json!({ "spaceId": space_id, "files": files }));
		record_folder_files(app, space_id, fresh.len(), &folder_source(&folder));
	}
	for file in &fresh {
		enqueue_file(app, space_id, file["id"].str_or_empty());
	}
}

/// Files gone from the linked folder lose their facts. Unless a folder was just linked in its
/// place, they are listed and announced (one notice).
fn drop_gone(app: &Arc<App>, space_id: &str, gone: &[Json], announce: bool) {
	for file in gone {
		if let Some(record) = app.stores.spaces.get_space(space_id) {
			drop_file(app, &record, file, announce);
		}
	}
	if announce && !gone.is_empty() {
		let files: Vec<Json> = gone.iter().map(|f| json!({ "id": f["id"], "name": f["name"] })).collect();
		app.events.emit(EventKind::FilesRemoved, json!({ "spaceId": space_id, "files": files }));
	}
}

/// Deletes a copied file's folder, read-only files included (Windows deletes those as they are).
pub(super) fn remove_copy_dir(app: &App, space_id: &str, file_id: &str) {
	let Ok(dir) = app.stores.spaces.files_dir(space_id).map(|d| d.join(file_id)) else { return };
	#[cfg(unix)]
	if let Ok(entries) = std::fs::read_dir(&dir) {
		use std::os::unix::fs::PermissionsExt;
		for entry in entries.flatten() {
			let _ = std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o644));
		}
	}
	fsx::remove_leftover(&dir);
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;
	use std::sync::atomic::{AtomicBool, Ordering};
	use std::task::Poll;

	use super::*;
	use crate::app::test_support::{Scratch, scratch_dir, test_app};

	#[tokio::test]
	async fn a_folder_unlinked_while_it_is_scanned_leaves_none_of_its_files() {
		let root = scratch_dir("unlink-scan");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		let (mut files, mut seen) = (Vec::new(), HashMap::new());
		for week in 0..30 {
			let name = format!("week{week}.md");
			fsx::write_text_atomic(&folder.join(&name), &format!("# Week {week}\n\nSets and functions.\n")).unwrap();
			let sig = stat_sig(&folder.join(&name)).unwrap();
			files.push(json!({ "id": format!("f_{week}"), "origin": "linked", "name": name, "path": name, "kind": "study", "contentFp": "x", "statSig": sig, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" }));
			seen.insert(name, SeenFile { sig: Some(sig), since: 0 });
		}
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&id, files, &[]).unwrap();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		app.spaces.seen_files.lock().insert(id.clone(), seen);

		let unlinked = Arc::new(AtomicBool::new(false));
		let (scanning, space_id, done) = (app.clone(), id.clone(), unlinked.clone());
		let scans = gs_base::tasks::spawn_blocking("test", move || {
			while !done.load(Ordering::Relaxed) {
				scan_linked_folder(&scanning, &space_id, false);
			}
		});
		let (unlinking, space_id) = (app.clone(), id.clone());
		let unlink = gs_base::tasks::spawn_blocking("test", move || unlink_folder(&unlinking, &space_id).map(drop).map_err(|failure| failure.code)).await;
		unlinked.store(true, Ordering::Relaxed);
		scans.await.unwrap();
		assert_eq!(unlink.unwrap(), Ok(()));
		let record = app.stores.spaces.get_space(&id).unwrap();
		assert!(!record["linkedFolder"].truthy());
		assert!(record["files"].items().is_empty(), "files came back: {:?}", record["files"]);
	}

	/// A space with week1.md copied in, whose linked folder holds the same file, just found.
	struct CopyAndTwin {
		root: Scratch,
		app: Arc<App>,
		id: String,
		copy: PathBuf,
	}

	impl CopyAndTwin {
		async fn new(label: &str) -> CopyAndTwin {
			let root = scratch_dir(label);
			let app = test_app(&root);
			let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
			let folder = root.join("notes");
			let copy = app.stores.spaces.files_dir(&id).unwrap().join("f_copy").join("week1.md");
			for file in [&folder.join("week1.md"), &copy] {
				std::fs::create_dir_all(file.parent().unwrap()).unwrap();
				fsx::write_text_atomic(file, "# Week 1\n\nSets and functions.\n").unwrap();
			}
			let fp = fingerprint_file(&copy).await.unwrap();
			let files = vec![
				json!({ "id": "f_copy", "origin": "copied", "name": "week1.md", "path": "f_copy/week1.md", "kind": "study", "contentFp": fp, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" }),
				json!({ "id": "f_new", "origin": "linked", "name": "week1.md", "path": "week1.md", "kind": "study", "contentFp": "", "status": "pending", "addedAt": "2030-01-01T00:00:00.000Z" }),
			];
			app.stores.spaces.save_files(&id, files, &[]).unwrap();
			app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
			CopyAndTwin { root, app, id, copy }
		}

		/// Triages the new file, with `change` made while the file is being read.
		async fn triage_during(&self, change: impl FnOnce()) {
			let mut triage = Box::pin(triage_files(self.app.clone(), self.id.clone(), vec!["f_new".to_owned()], Vec::new(), false));
			let reading = std::future::poll_fn(|cx| Poll::Ready(triage.as_mut().poll(cx).is_pending())).await;
			assert!(reading, "the triage ended before the file was read");
			change();
			triage.await;
		}

		/// Each listed file's id and origin.
		fn listed(&self) -> Vec<(String, String)> {
			let record = self.app.stores.spaces.get_space(&self.id).unwrap();
			record["files"].items().iter().map(|f| (f["id"].str_or_empty().to_owned(), f["origin"].str_or_empty().to_owned())).collect()
		}
	}

	fn row(id: &str, origin: &str) -> (String, String) {
		(id.to_owned(), origin.to_owned())
	}

	#[tokio::test]
	async fn a_new_folder_file_takes_over_the_copied_file_with_its_contents() {
		let space = CopyAndTwin::new("triage-match").await;
		space.triage_during(|| {}).await;
		assert_eq!(space.listed(), [row("f_copy", "linked")]);
		assert!(!space.copy.exists(), "the folder's file replaces the copy");
	}

	#[tokio::test]
	async fn a_folder_unlinked_while_its_new_file_is_read_keeps_the_copied_file() {
		let space = CopyAndTwin::new("triage-unlink").await;
		space.triage_during(|| drop(unlink_folder(&space.app, &space.id).map_err(|failure| failure.code).unwrap())).await;
		assert_eq!(space.listed(), [row("f_copy", "copied")]);
		assert!(space.copy.exists());
	}

	#[tokio::test]
	async fn a_folder_swapped_while_its_new_file_is_read_keeps_the_copied_file() {
		let space = CopyAndTwin::new("triage-swap").await;
		let other = space.root.join("other");
		std::fs::create_dir_all(&other).unwrap();
		space.triage_during(|| save_linked_folder(&space.app, &space.id, &other.to_string_lossy()).map_err(|failure| failure.code).unwrap()).await;
		assert_eq!(space.listed(), [row("f_copy", "copied"), row("f_new", "linked")]);
		assert!(space.copy.exists());
	}

	#[tokio::test]
	async fn a_folder_file_deleted_while_it_is_read_keeps_the_copied_file() {
		let space = CopyAndTwin::new("triage-deleted").await;
		space.triage_during(|| std::fs::remove_file(space.root.join("notes/week1.md")).unwrap()).await;
		assert!(space.listed().contains(&row("f_copy", "copied")));
		assert!(space.copy.exists());
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_copied_file_stays_when_the_file_list_cannot_be_saved() {
		use crate::app::test_support::set_writable;

		let space = CopyAndTwin::new("triage-save-fails").await;
		let space_dir = space.app.paths.spaces.join(&space.id);
		space.triage_during(|| set_writable(&space_dir, false)).await;
		set_writable(&space_dir, true);
		assert_eq!(space.listed(), [row("f_copy", "copied"), row("f_new", "linked")]);
		assert!(space.copy.exists());
	}

	#[tokio::test]
	async fn two_scans_at_once_add_a_new_file_once() {
		let root = scratch_dir("scan-together");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		fsx::write_text_atomic(&folder.join("week1.md"), "# Week 1\n\nSets and functions.\n").unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		// Both scans read the folder, then reach the space while it is held.
		let held = app.locks.lock(LockKey::Space(&id));
		let scans: Vec<_> = (0..2)
			.map(|_| {
				let (app, id) = (app.clone(), id.clone());
				gs_base::tasks::spawn_blocking("test", move || scan_linked_folder(&app, &id, true))
			})
			.collect();
		std::thread::sleep(std::time::Duration::from_millis(200));
		drop(held);
		for scan in scans {
			scan.await.unwrap();
		}
		let record = app.stores.spaces.get_space(&id).unwrap();
		assert_eq!(record["files"].items().iter().filter(|f| f["path"].str_or_empty() == "week1.md").count(), 1);
	}

	/// A space linked to the vault picked in Settings. In it are a note godspeed wrote, a loose one,
	/// one with `godspeed: keep`, and one handed over that has its topic's id by now.
	fn space_on_a_vault(root: &Path) -> (Arc<App>, String) {
		let app = test_app(root);
		let folder = root.join("vault");
		let write = |rel: &str, text: &str| {
			std::fs::create_dir_all(folder.join(rel).parent().unwrap()).unwrap();
			fsx::write_text_atomic(&folder.join(rel), text).unwrap();
		};
		write("CSE 21/Sorting.md", "---\ngodspeed: tpc_1\n---\nSorting.\n");
		write("Mine.md", "---\ngodspeed: keep\n---\nMy note.\n");
		write("Handed.md", "---\ngodspeed: tpc_3\n---\nMy other note.\n");
		write("Loose.md", "# Loose\n\nA plain note.\n");
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		crate::app::vault_settings::set_vault_field(&app, "path", json!(folder.to_string_lossy())).unwrap();
		app.stores
			.vault_notes
			.update(|record| {
				record.get_mut("folders").unwrap().try_set(id.as_str(), "CSE 21").unwrap();
				record.get_mut("notes").unwrap().try_set("tpc_1", json!({ "spaceId": id, "path": "CSE 21/Sorting.md", "state": "active" })).unwrap();
				record.get_mut("notes").unwrap().try_set("tpc_2", json!({ "spaceId": id, "path": "Mine.md", "state": "kept" })).unwrap();
				record.get_mut("notes").unwrap().try_set("tpc_3", json!({ "spaceId": id, "path": "Handed.md", "state": "kept" })).unwrap();
				Ok(())
			})
			.unwrap();
		(app, id)
	}

	/// The paths of the space's files after a scan, in order.
	fn paths_after_a_scan(app: &Arc<App>, id: &str) -> Vec<String> {
		scan_linked_folder(app, id, true);
		let record = app.stores.spaces.get_space(id).unwrap();
		let mut paths: Vec<String> = record["files"].items().iter().map(|f| f["path"].str_or_empty().to_owned()).collect();
		paths.sort_unstable();
		paths
	}

	#[tokio::test]
	async fn a_scan_of_a_vault_skips_godspeeds_notes_but_reads_a_kept_one() {
		let root = scratch_dir("scan-vault");
		let (app, id) = space_on_a_vault(&root);
		assert_eq!(paths_after_a_scan(&app, &id), ["Handed.md", "Loose.md", "Mine.md"]);
	}

	#[tokio::test]
	async fn a_scan_skips_godspeeds_notes_after_the_vault_is_unlinked_or_another_is_picked() {
		for another in [false, true] {
			let root = scratch_dir("scan-old-vault");
			let (app, id) = space_on_a_vault(&root);
			let second = root.join("second");
			std::fs::create_dir_all(&second).unwrap();
			let path = if another { Json::from(second.to_string_lossy().into_owned()) } else { Json::Null };
			crate::vault::change_vault(&app, &json!({ "path": path })).unwrap();
			assert_eq!(paths_after_a_scan(&app, &id), ["Handed.md", "Loose.md", "Mine.md"], "another vault: {another}");
		}
	}

	#[tokio::test]
	async fn a_scan_never_takes_a_shortcut_or_a_spaces_own_copy_for_a_new_file() {
		let root = scratch_dir("scan-own-folders");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let copy = app.stores.spaces.files_dir(&id).unwrap().join("f_copy").join("week1.md");
		// The shortcut is a plain file, which is how a scan sees a hard link on Windows.
		let shortcut = crate::app::agent_folder::shortcuts_dir(&app).join("Algebra").join("week1.md");
		let (programs, learners) = (root.join("home/AppData/Local/week1.md"), root.join("home/Notes/AppData/week2.md"));
		for file in [&copy, &shortcut, &programs, &learners] {
			std::fs::create_dir_all(file.parent().unwrap()).unwrap();
			fsx::write_text_atomic(file, "# Week 1\n\nSets and functions.\n").unwrap();
		}
		let copied = json!({ "id": "f_copy", "origin": "copied", "name": "week1.md", "path": "f_copy/week1.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![copied], &[]).unwrap();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": root.to_string_lossy() })).unwrap();
		assert_eq!(paths_after_a_scan(&app, &id), ["f_copy/week1.md", "home/Notes/AppData/week2.md"]);
	}

	#[test]
	fn link_folder_refuses_godspeed_shortcuts_folder() {
		let root = scratch_dir("link-shortcuts-refuse");
		let app = test_app(&root);
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();
		let shortcuts = Path::new(&crate::app::agent_folder::agent_folder(&app)).join("spaces");
		std::fs::create_dir_all(&shortcuts).unwrap();
		let err = link_folder(&app, &id, &shortcuts.to_string_lossy()).expect_err("shortcuts folder must be refused");
		assert_eq!(err.code, "shortcuts_folder");
	}

	#[test]
	fn link_first_folder_never_swaps_a_linked_folder() {
		let root = scratch_dir("link-first-folder");
		let app = test_app(&root);
		let (first, second) = (root.join("first"), root.join("second"));
		std::fs::create_dir_all(&first).unwrap();
		std::fs::create_dir_all(&second).unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = space["id"].as_str().unwrap().to_owned();

		link_first_folder(&app, &id, &first.to_string_lossy()).expect("a space with no folder takes one");
		let err = link_first_folder(&app, &id, &second.to_string_lossy()).expect_err("a second folder must be refused");
		assert_eq!(err.code, "has_folder");
		let linked = app.stores.spaces.get_space(&id).unwrap()["linkedFolder"].str_or_empty().to_owned();
		assert_eq!(linked, resolve(&first).to_string_lossy());
	}
}
