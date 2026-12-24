//! Linking, unlinking and scanning a space's folder on this computer (spaces.ts). A scan adds new
//! files (with the kind of the series they join), rebuilds edited ones and drops deleted ones,
//! each once the change has held still for SETTLE_MS (`folder_triage` compares the two first).

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use gs_base::config::{is_absolute, resolve};
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_base::text::composed;
use gs_base::{clock, fsx, time};
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_files::walk::{Skip, SkippedFiles, Walk, walk_linked_folder};
use gs_json::{Json, Obj, json};

use super::vault_skip::{godspeeds_new_notes, scan_skip};
use super::files::{FILE_NOT_REMOVED, drop_file, import_running, new_file_id};
use super::folder_triage::{GoneFiles, settle_changes, triage_done};
use super::pipeline::enqueue_file;
use super::state::SeenFile;
use super::{SpaceFailure, SpaceOutcome, fail, no_space};
use crate::App;

/// How long a folder change must hold still before a scan acts on it: a file still being written
/// or downloaded (a synced Drive folder) keeps changing size, and reading half a PDF would mean
/// building it twice.
pub(super) const SETTLE_MS: i64 = 30_000;

const FOLDER_NOT_RESPONDING: &str = "That folder isn't responding. If it's on Google Drive, make sure Drive is open and not paused, then try again.";

const FOLDER_REFUSED: &str = if cfg!(target_os = "macos") {
	"godspeed isn't allowed to read that folder. Allow it in System Settings, Privacy & Security, Files and Folders, then try again."
} else {
	"godspeed isn't allowed to read that folder."
};

/// Errors of a folder that is there but not answering (a synced folder whose app is paused or
/// offline), unlike one that is gone.
fn not_responding(err: &io::Error) -> bool {
	matches!(fsx::error_code(err), Some("ETIMEDOUT" | "EIO" | "EAGAIN" | "ECANCELED"))
}

/// Why a linked folder could not be read: it is not answering (Google Drive paused or offline), it is
/// refused (the right to read it was taken back), or it is gone (moved, renamed, drive unplugged).
fn unread_folder(err: &io::Error) -> &'static str {
	match err.kind() {
		_ if not_responding(err) => "not-responding",
		io::ErrorKind::PermissionDenied => "refused",
		_ => "missing",
	}
}

/// `${st.mtimeMs}:${st.size}`: a file's change signature.
pub(crate) fn stat_sig(file: &Path) -> io::Result<String> {
	let meta = std::fs::metadata(file)?;
	Ok(format!("{}:{}", gs_json::js_number(fsx::modified_ms(&meta)), meta.len()))
}

/// Why a space's linked folder is scanned.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanFor {
	/// To find what changed in it.
	Changes,
	/// The folder that was linked already was picked again.
	SameFolder,
	/// The space has just taken this folder, maybe in place of another.
	NewFolder,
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
	read_new_folder(app, space_id, ScanFor::NewFolder)
}

pub(crate) fn link_folder(app: &Arc<App>, space_id: &str, folder: &str) -> SpaceOutcome<Json> {
	open_space(app, space_id)?;
	let resolved = checked_folder(app, folder)?;
	// Linking another folder keeps the old folder's file entries: the scan drops the ones the new
	// folder lacks, and a file at the same path with the same contents keeps its facts.
	let scan = {
		let _held = app.locks.lock(LockKey::Space(space_id));
		let same = open_space(app, space_id)?["linkedFolder"].as_str() == Some(resolved.as_str());
		save_linked_folder(app, space_id, &resolved)?;
		if same { ScanFor::SameFolder } else { ScanFor::NewFolder }
	};
	read_new_folder(app, space_id, scan)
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
	// Listed too, since a folder godspeed isn't allowed to read still tells that it is a folder.
	let is_folder = std::fs::metadata(folder).and_then(|meta| if meta.is_dir() { std::fs::read_dir(folder).map(|_| true) } else { Ok(false) });
	match is_folder {
		Ok(true) => Ok(resolve(Path::new(folder)).to_string_lossy().into_owned()),
		Ok(false) => fail("not_a_folder", format!("{folder} is not a folder")),
		Err(err) if not_responding(&err) => fail("folder_not_responding", FOLDER_NOT_RESPONDING),
		Err(err) if err.kind() == io::ErrorKind::PermissionDenied => fail("folder_refused", FOLDER_REFUSED),
		Err(_) => fail("folder_not_found", format!("No folder at {folder}")),
	}
}

fn save_linked_folder(app: &Arc<App>, space_id: &str, resolved: &str) -> SpaceOutcome<()> {
	app.stores.spaces.update_space(space_id, &json!({ "linkedFolder": resolved })).map(|_| ()).map_err(SpaceFailure::thrown)
}

/// Watches and reads a folder just linked; Ok is the space after.
fn read_new_folder(app: &Arc<App>, space_id: &str, scan: ScanFor) -> SpaceOutcome<Json> {
	super::folder_watch::sync_folder_watchers(app);
	scan_linked_folder(app, space_id, scan);
	app.stores.spaces.get_space(space_id).ok_or_else(|| SpaceFailure::thrown("the space went away"))
}

/// Unlink: the linked files leave the space, their facts with them. The folder stays linked when one
/// could not leave, so the learner can unlink it again; until then the next scan adds back those
/// that had left, as new files.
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
			if let Some(current) = app.stores.spaces.get_space(space_id)
				&& !drop_file(app, &current, file, false)
			{
				return fail("save_failed", FILE_NOT_REMOVED);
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
/// are kept. The Sync files window reads it again when what it shows changes.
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
fn wait_for_triage(app: &Arc<App>, space_id: &str, scan: ScanFor) -> bool {
	let Some(triage) = app.spaces.triaging.lock().get(space_id).copied() else { return false };
	let (app, space_id) = (app.clone(), space_id.to_owned());
	detach("spaces", async move {
		triage_done(&app, &space_id, triage).await;
		scan_linked_folder(&app, &space_id, scan);
	});
	true
}

/// The linked folder of a space that is scanned (not closed).
fn scanned_folder(record: &Json) -> Option<&str> {
	record["linkedFolder"].as_str().filter(|f| !f.is_empty() && !record["closed"].truthy())
}

/// The paths of the space's folder files.
fn linked_paths(space: &Json) -> impl Iterator<Item = &str> {
	space["files"].items().iter().filter(|f| f["origin"].str_or_empty() == "linked").map(|f| f["path"].str_or_empty())
}

/// The space's folder files that a walk stopped at the file limit did not reach. The limit holds
/// back only new files, so an edit to one of these is still read.
fn listed_past_limit(space: &Json, walk: &Walk, skip: &Skip, respelled: &HashMap<String, String>) -> Vec<String> {
	if !walk.capped {
		return Vec::new();
	}
	let found: HashSet<&str> = walk.files.iter().map(String::as_str).collect();
	linked_paths(space).filter(|rel| !found.contains(rel) && !respelled.contains_key(*rel) && !walk.could_not_check(rel) && !skip.leaves_out(rel)).map(str::to_owned).collect()
}

/// Whether a gone file may be one of the `unsettled` (each path with its signature) under a new
/// name, so it stays until that settles: a rename keeps a file's time and size, and a file in a new
/// spelling is known by its name, also when it was edited.
fn may_be_unsettled(gone: &Json, unsettled: &HashMap<&str, String>, respelled: &HashMap<String, String>) -> bool {
	let has_twin = gone["statSig"].as_str().is_some_and(|sig| unsettled.values().any(|other| other == sig));
	has_twin || respelled.get(gone["path"].str_or_empty()).is_some_and(|now| unsettled.contains_key(now.as_str()))
}

/// The space's folder files that a walk found under another spelling, each path with the new one. On
/// a disk where capitals don't count the old name still opens the file, which tells that the two are
/// one file, whatever it holds by now. The disk is asked only about a name that differs.
fn respelled_files(space: &Json, root: &Path, walk: &Walk) -> HashMap<String, String> {
	let folded = |rel: &str| composed(rel).to_lowercase();
	let found: HashMap<String, &str> = walk.files.iter().map(|rel| (folded(rel), rel.as_str())).collect();
	let on_disk = |rel: &str| fsx::real_path(&root.join(rel));
	let respelled = |rel: &str| found.get(&folded(rel)).copied().filter(|now| *now != rel && on_disk(rel).is_some_and(|path| Some(path) == on_disk(now)));
	linked_paths(space).filter_map(|rel| Some((rel.to_owned(), respelled(rel)?.to_owned()))).collect()
}

/// One scan of a space's linked folder. For a folder that was just picked it takes the folder as it
/// is at once and announces nothing. Synchronous except for the triage of new files and the queued
/// processing; a scan asked for while new files are triaged runs after the triage.
pub(crate) fn scan_linked_folder(app: &Arc<App>, space_id: &str, scan: ScanFor) {
	if wait_for_triage(app, space_id, scan) {
		return;
	}
	let linking = scan != ScanFor::Changes;
	let Some(space) = app.stores.spaces.get_space(space_id) else { return };
	let Some(root) = scanned_folder(&space) else { return };
	let skip = scan_skip(app, Path::new(root));
	let walked = std::fs::metadata(root).and_then(|meta| {
		if !meta.is_dir() {
			return Err(io::Error::other("not a folder"));
		}
		walk_linked_folder(Path::new(root), &app.paths.home, &app.spaces.text_checks, &skip)
	});
	let walk = match walked {
		Ok(walk) => walk,
		Err(err) => {
			// Its files and facts stay, and the Sync files window says what is wrong.
			set_folder_status(app, space_id, Some(unread_folder(&err)), None);
			return;
		}
	};
	let respelled = respelled_files(&space, Path::new(root), &walk);
	let past_limit = listed_past_limit(&space, &walk, &skip, &respelled);
	let sigs: Vec<(&String, io::Result<String>)> = walk.files.iter().chain(&past_limit).map(|rel| (rel, stat_sig(&Path::new(root).join(rel)))).collect();
	let not_added = godspeeds_new_notes(app, Path::new(root), &space, &skip, &sigs);
	// The folder is read above without the lock (it can be slow); what it means is decided under
	// it, from the record and the files seen as the last scan left them, so two scans at once never
	// both add the same new file.
	let _held = app.locks.lock(LockKey::Space(space_id));
	if wait_for_triage(app, space_id, scan) {
		return;
	}
	let Some(record) = app.stores.spaces.get_space(space_id).filter(|record| scanned_folder(record) == Some(root)) else { return };
	let linked: Vec<&Json> = record["files"].items().iter().filter(|f| f["origin"].str_or_empty() == "linked").collect();
	// A synced folder (Google Drive starting up, signed out) can look empty for a while: that is
	// never taken as every file deleted, not even when the same folder is linked again. Only a
	// folder that takes another's place drops the old one's files, empty or not.
	if scan != ScanFor::NewFolder && walk.files.is_empty() && !linked.is_empty() {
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
	// stay. So does one whose facts are being made, which may only be renamed, unless it is a file of
	// the folder this one replaced: over the cap, no later scan would drop it.
	let mut gone: Vec<Json> = Vec::new();
	for (rel, file) in &known {
		if present.contains(rel) || walk.could_not_check(rel) || (walk.capped && !respelled.contains_key(*rel) && Path::new(root).join(rel).exists()) || (scan != ScanFor::NewFolder && import_running(app, space_id, file)) {
			continue;
		}
		if settled(rel, None) {
			gone.push((*file).clone());
		}
	}
	let mut added: Vec<Json> = Vec::new();
	let mut here: Vec<&Json> = Vec::new();
	let mut unsettled: HashMap<&str, String> = HashMap::new();
	let mut to_process: Vec<String> = Vec::new();
	let mut settling = 0;
	for (rel, sig) in sigs {
		let Ok(sig) = sig else { continue };
		if known_file(rel).is_none() && (not_added.contains(rel) || !present.contains(rel.as_str())) {
			continue;
		}
		if !settled(rel, Some(sig.clone())) {
			if known_file(rel).is_none() {
				settling += 1;
			}
			unsettled.insert(rel, sig);
			continue;
		}
		if let Some(file) = known_file(rel) {
			if file["statSig"].as_str() != Some(sig.as_str()) && FileStatus::of(file) != Some(FileStatus::Extracting) {
				to_process.push(file["id"].str_or_empty().to_owned());
			}
			here.push(file);
			continue;
		}
		added.push(new_linked_file(rel, linking));
	}
	app.spaces.seen_files.lock().insert(space_id.to_owned(), seen);
	set_folder_status(app, space_id, if walk.capped { Some("too-many-files") } else { None }, Some((settling, &walk.skipped)));
	for id in &to_process {
		enqueue_file(app, space_id, id);
	}
	gone.retain(|file| !may_be_unsettled(file, &unsettled, &respelled));
	// The files of a folder that another was just linked in place of leave, even over the limit.
	settle_changes(app, &record, added, &here, GoneFiles { files: gone, respelled, stay: walk.capped && !linking, replaced: scan == ScanFor::NewFolder }, !linking);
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
	use std::sync::atomic::{AtomicBool, Ordering};

	use gs_core::contracts::space::MAX_LINKED_FILES;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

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
				scan_linked_folder(&scanning, &space_id, ScanFor::Changes);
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

	#[cfg(unix)]
	#[tokio::test]
	async fn a_folder_stays_linked_while_the_facts_of_its_files_cannot_be_removed() {
		use gs_store::graph::Ledger;

		use crate::app::test_support::{give_fact, set_writable};

		let root = scratch_dir("unlink-facts-fail");
		let app = test_app(&root);
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f1", "origin": "linked", "name": "week1.md", "path": "week1.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![file], &[]).unwrap();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": root.join("notes").to_string_lossy() })).unwrap();
		let graph_dir = give_fact(&app, &id, "f1");
		let left = || {
			let record = app.stores.spaces.get_space(&id).unwrap();
			(record["linkedFolder"].truthy(), record["files"].items().len(), app.stores.graphs.read(Some(&id), Ledger::Nodes).unwrap().len())
		};
		set_writable(&graph_dir, false);
		let refused = unlink_folder(&app, &id);
		set_writable(&graph_dir, true);
		assert_eq!(refused.map(drop).unwrap_err().code, "save_failed");
		assert_eq!(left(), (true, 1, 1));

		unlink_folder(&app, &id).map(drop).unwrap();
		assert_eq!(left(), (false, 0, 0));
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
				gs_base::tasks::spawn_blocking("test", move || scan_linked_folder(&app, &id, ScanFor::NewFolder))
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

	#[tokio::test]
	async fn an_edit_to_a_listed_file_past_the_limit_is_read_and_no_new_file_is_added() {
		let root = scratch_dir("scan-past-limit");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(folder.join("a")).unwrap();
		for name in ["week12.md", "week13.md"] {
			fsx::write_text_atomic(&folder.join(name), "# A week\n\nSets and functions.\n").unwrap();
		}
		for n in 0..MAX_LINKED_FILES {
			std::fs::copy(folder.join("week12.md"), folder.join(format!("a/{n}.md"))).unwrap();
		}
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let listed = json!({ "id": "f_12", "origin": "linked", "name": "week12.md", "path": "week12.md", "kind": "study", "contentFp": "x", "statSig": "1:1", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![listed], &[]).unwrap();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		let settled = ["week12.md", "week13.md"].map(|name| (name.to_owned(), SeenFile { sig: Some(stat_sig(&folder.join(name)).unwrap()), since: 0 }));
		app.spaces.seen_files.lock().insert(id.clone(), HashMap::from(settled));

		scan_linked_folder(&app, &id, ScanFor::Changes);
		assert_eq!(app.spaces.queued.lock().iter().cloned().collect::<Vec<_>>(), [format!("{id}:f_12")]);
		let record = app.stores.spaces.get_space(&id).unwrap();
		assert_eq!(record["files"].items().iter().map(|f| f["path"].str_or_empty()).collect::<Vec<_>>(), ["week12.md"]);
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
		scan_linked_folder(app, id, ScanFor::NewFolder);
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

	/// The learner may move godspeed's notes into a folder of their own.
	#[tokio::test]
	async fn a_scan_reads_the_learners_files_beside_godspeeds_notes() {
		let root = scratch_dir("scan-shared-notes-folder");
		let (app, id) = space_on_a_vault(&root);
		fsx::write_text_atomic(&root.join("vault/CSE 21/Lecture.md"), "# Lecture\n\nSets and functions.\n").unwrap();
		assert_eq!(paths_after_a_scan(&app, &id), ["CSE 21/Lecture.md", "Handed.md", "Loose.md", "Mine.md"]);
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
		let (mac_programs, reading) = (root.join("home/Library/Caches/week1.md"), root.join("home/Notes/Library/week3.md"));
		for file in [&copy, &shortcut, &programs, &learners, &mac_programs, &reading] {
			std::fs::create_dir_all(file.parent().unwrap()).unwrap();
			fsx::write_text_atomic(file, "# Week 1\n\nSets and functions.\n").unwrap();
		}
		let copied = json!({ "id": "f_copy", "origin": "copied", "name": "week1.md", "path": "f_copy/week1.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		app.stores.spaces.save_files(&id, vec![copied], &[]).unwrap();
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": root.to_string_lossy() })).unwrap();
		assert_eq!(paths_after_a_scan(&app, &id), ["f_copy/week1.md", "home/Notes/AppData/week2.md", "home/Notes/Library/week3.md"]);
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

	#[cfg(unix)]
	#[test]
	fn a_folder_godspeed_is_not_allowed_to_read_is_refused_and_never_called_missing() {
		use std::os::unix::fs::PermissionsExt;

		let root = scratch_dir("folder-refused");
		let app = test_app(&root);
		let folder = root.join("notes");
		std::fs::create_dir_all(&folder).unwrap();
		let path = folder.to_string_lossy().into_owned();
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let set_mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();

		set_mode(0o000);
		let refused = link_folder(&app, &id, &path);
		let linked = app.stores.spaces.get_space(&id).unwrap()["linkedFolder"].truthy();
		// As when the right to read it is taken back after it was linked.
		app.stores.spaces.update_space(&id, &json!({ "linkedFolder": path })).unwrap();
		scan_linked_folder(&app, &id, ScanFor::Changes);
		set_mode(0o755);

		assert_eq!(refused.map(drop).unwrap_err().code, "folder_refused");
		assert!(!linked, "a refused folder is not linked");
		assert_eq!(folder_status_of(&app, &id)["problem"].as_str(), Some("refused"));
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
