//! What a scan's new and gone files come to. A file with the contents of a copied file, or of a
//! folder file that went (renamed or moved), takes over that file's entry. The other new files are
//! announced and queued, and the other gone ones leave the space with their facts.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::tasks::detach;
use gs_core::contracts::space::{FILE_NOT_FOUND, extension_of};
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::lecture_transcript::transcript_for;
use gs_core::spaces::linked_folder::folder_source;
use gs_core::spaces::new_files::kinds_for_new_files;
use gs_files::fingerprint::fingerprint_file;
use gs_json::{Json, json};

use super::files::{drop_file, drop_from_search, file_in, import_running, mutate_files, source_id_for};
use super::folder::{remove_copy_dir, stat_sig};
use super::pipeline::enqueue_file;
use super::space_card::space_file_path;
use super::text_cache::drop_file_texts;
use crate::App;
use crate::app::agent_actions::record_folder_files;
use crate::graph::extraction_runs::abort_extraction;

/// The listed files a scan no longer found in the folder.
pub(super) struct GoneFiles {
	pub files: Vec<Json>,
	/// The paths of those whose name changed only in its capitals, each with the new one.
	pub respelled: HashMap<String, String>,
	/// The scan stopped at the file limit, so any of them may be past it under a new name. One that
	/// matches no file the scan reached stays listed, with its facts.
	pub stay: bool,
	/// They are of a folder that another was just linked in place of. No later scan may drop them, so
	/// they go even while their facts are made.
	pub replaced: bool,
}

impl GoneFiles {
	/// The one of `files` that `file` is, its name changed only in its capitals.
	fn respelled_as(&self, file: &Json) -> Option<&Json> {
		self.files.iter().find(|old| self.respelled.get(old["path"].str_or_empty()).is_some_and(|now| file["path"].as_str() == Some(now)))
	}
}

/// Lists the files the scan found and drops the ones that went, after comparing the two when a gone
/// file may only have been renamed or moved. `here` are the listed files still in the folder.
pub(super) fn settle_changes(app: &Arc<App>, record: &Json, added: Vec<Json>, here: &[&Json], gone: GoneFiles, announce: bool) {
	let space_id = record["id"].str_or_empty();
	let listed_ids = maybe_renamed(app, record, here, &gone);
	if added.is_empty() && listed_ids.is_empty() {
		if !gone.stay {
			drop_gone(app, space_id, &gone.files, announce);
		}
		return;
	}
	let added_ids = if added.is_empty() { Vec::new() } else { add_found_files(app, space_id, added) };
	triage_new_files(app, space_id, added_ids, listed_ids, gone, announce);
}

/// The listed files that may be one of the gone files under its new name. Such a file was listed
/// without its old entry when godspeed quit before the two were compared, or when the old one could
/// not go yet because its facts were being made. One never read has contents nobody knows yet: it is
/// compared too, but not while the gone files `stay`, or every scan would read it again.
fn maybe_renamed(app: &App, record: &Json, here: &[&Json], gone: &GoneFiles) -> Vec<String> {
	let contents: HashSet<&str> = gone.files.iter().filter_map(|f| f["contentFp"].as_str()).filter(|fp| !fp.is_empty()).collect();
	let may_match = |file: &&&Json| {
		let fp = file["contentFp"].str_or_empty();
		let alike = if fp.is_empty() { !gone.files.is_empty() && !gone.stay } else { contents.contains(fp) };
		alike || gone.respelled_as(file).or_else(|| moved_unread(gone.files.iter(), file, file["statSig"].str_or_empty())).is_some()
	};
	let alike: Vec<&&Json> = here.iter().filter(may_match).collect();
	if alike.is_empty() {
		return Vec::new();
	}
	let in_use = files_in_use(app, record);
	alike.into_iter().filter(|file| may_give_way(file, &in_use)).map(|file| file["id"].str_or_empty().to_owned()).collect()
}

/// The one of the `gone` files that `file` is under a new name, when that one was never read: a
/// recording its captions cover, or a .tex whose PDF is in the space. A rename keeps the size and the
/// time in `sig`. None when several could be it and not one has the file's name.
fn moved_unread<'a>(gone: impl Iterator<Item = &'a Json>, file: &Json, sig: &str) -> Option<&'a Json> {
	let name = file["name"].str_or_empty();
	let alike: Vec<&Json> = gone
		.filter(|old| !sig.is_empty() && old["contentFp"].str_or_empty().is_empty() && old["statSig"].as_str() == Some(sig) && extension_of(old["name"].str_or_empty()) == extension_of(name))
		.collect();
	let only = |alike: &[&'a Json]| if let [one] = alike { Some(*one) } else { None };
	only(&alike).or_else(|| only(&alike.iter().copied().filter(|old| old["name"].as_str() == Some(name)).collect::<Vec<_>>()))
}

/// Whether nothing is lost when a listed file's entry gives way to that of a gone file: it has no
/// facts, no choice of the learner's and no problem list, and nothing names it.
fn may_give_way(file: &Json, in_use: &HashSet<String>) -> bool {
	!in_use.contains(file["id"].str_or_empty()) && !["sourceId", "kindChosen", "approvedForFacts", "problems"].iter().any(|key| file[*key].truthy())
}

/// The ids of the files the space's deadlines and lessons name.
fn files_in_use(app: &App, record: &Json) -> HashSet<String> {
	let lessons = app.stores.chats.list_space_chats(record["id"].str_or_empty());
	let mut ids = HashSet::new();
	for holder in record["deadlines"].items().iter().chain([&record["waitingDeadline"]]).chain(&lessons) {
		let lists = ["fileIds", "leftOutIds"].iter().flat_map(|key| holder[*key].strs());
		let single = ["assignmentFileId", "aboutFileId"].iter().filter_map(|key| holder[*key].as_str());
		ids.extend(lists.chain(single).map(str::to_owned));
	}
	ids
}

/// Adds the files the scan found, each with the kind its name and the space's files suggest, and
/// returns their ids.
fn add_found_files(app: &Arc<App>, space_id: &str, mut added: Vec<Json>) -> Vec<String> {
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
	ids
}

/// Waits until the triage numbered `triage` of this space has ended.
pub(super) async fn triage_done(app: &App, space_id: &str, triage: u64) {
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
/// gone files nothing matched lose their facts unless they `stay`. `listed_ids` are files of the
/// list that may be a gone file renamed: they are only compared. Runs off the file queue, which can
/// wait a long time for the agent.
fn triage_new_files(app: &Arc<App>, space_id: &str, added_ids: Vec<String>, listed_ids: Vec<String>, gone: GoneFiles, announce: bool) {
	let triage = {
		let mut count = app.spaces.triage_count.lock();
		*count += 1;
		*count
	};
	app.spaces.triaging.lock().insert(space_id.to_owned(), triage);
	let (app, space_id) = (app.clone(), space_id.to_owned());
	detach("spaces", async move {
		let run = gs_base::tasks::spawn("folder", triage_files(app.clone(), space_id.clone(), added_ids, listed_ids, gone, announce));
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

/// A folder file as the triage read it. One already `listed` before the scan may only be a gone file
/// renamed: a copied file beside it stays.
struct ReadFile {
	file: Json,
	listed: bool,
	abs: String,
	sig: String,
	known_by: KnownBy,
}

/// How the entry a folder file takes over is found.
enum KnownBy {
	/// By the fingerprint of its contents.
	Contents(String),
	/// It is the gone file with this id, which was never read or changed its name only in its capitals.
	Id(String),
}

/// The entry `read` takes over: that of one of the folder files that went, or of a copied file with
/// the same contents.
fn entry_of<'a>(record: &'a Json, read: &ReadFile, gone: &HashSet<String>) -> Option<&'a Json> {
	match &read.known_by {
		KnownBy::Contents(fp) => {
			record["files"].items().iter().find(|f| f["contentFp"].str_or_empty() == fp && ((!read.listed && f["origin"].str_or_empty() == "copied") || gone.contains(f["id"].str_or_empty())))
		}
		KnownBy::Id(id) => file_in(record, id).filter(|_| gone.contains(id)),
	}
}

/// Gives the file `read` the entry it takes over, and deletes the space's own copy when
/// that entry had one. The file was read without the space's lock, and the folder may have been
/// unlinked or swapped meanwhile, so the space is checked again under it. False when nothing was
/// taken over or saved: the copy stays.
fn take_over_entry(app: &Arc<App>, space_id: &str, read: &ReadFile, unmatched: &mut HashSet<String>) -> bool {
	let _held = app.locks.lock(LockKey::Space(space_id));
	let Some(record) = app.stores.spaces.get_space(space_id) else { return false };
	let id = read.file["id"].str_or_empty();
	let Some(now) = file_in(&record, id) else { return false };
	if space_file_path(app, &record, now).as_ref() != Some(&read.abs) || (read.listed && !may_give_way(now, &files_in_use(app, &record))) {
		return false;
	}
	let Some(matched) = entry_of(&record, read, unmatched) else { return false };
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
						// In the learner's folder it is the learner's file, also when the teacher wrote it.
						obj.remove("written");
						obj.insert("name", read.file["name"].clone());
						obj.insert("path", read.file["path"].clone());
						// The signature tells the next scan that these contents were read. A file known by its
						// name may have been edited, and one looked for in vain was never read.
						if matches!(read.known_by, KnownBy::Contents(_)) && obj.get("error").and_then(Json::as_str) != Some(FILE_NOT_FOUND) {
							obj.insert("statSig", read.sig.as_str());
						}
					}
					f
				})
				.collect()
		},
		&[],
	)
	.is_some();
	if saved {
		// The file queue may have read the file under the id that goes.
		drop_file_texts(app, space_id, id);
		drop_from_search(app, space_id, id);
		if matched["origin"].str_or_empty() == "copied" {
			remove_copy_dir(app, space_id, matched_id);
		}
	}
	saved
}

async fn triage_files(app: Arc<App>, space_id: String, added_ids: Vec<String>, listed_ids: Vec<String>, gone: GoneFiles, announce: bool) {
	let app = &app;
	let space_id = space_id.as_str();
	let mut unmatched: HashSet<String> = gone.files.iter().map(|f| f["id"].str_or_empty().to_owned()).collect();
	// The gone files a file that could not be compared may still be: they stay for the next scan.
	let mut unsure: HashSet<String> = HashSet::new();
	let mut fresh: Vec<Json> = Vec::new();
	// The entries taken over by files whose contents were not compared, so the queue reads them.
	let mut moved: Vec<String> = Vec::new();
	let mut cache = RecordCache::new(app);
	for (id, listed) in added_ids.iter().map(|id| (id, false)).chain(listed_ids.iter().map(|id| (id, true))) {
		let Some(record) = cache.get(app, space_id) else { continue };
		let Some(file) = file_in(record, id).cloned() else { continue };
		let Some(abs) = space_file_path(app, record, &file) else { continue };
		let covered = transcript_for(&file, record["files"].items()).is_some();
		let Ok(sig) = stat_sig(Path::new(&abs)) else {
			unsure.extend(unmatched.iter().cloned());
			fresh.push(file);
			continue;
		};
		let is_left = |f: &&Json| unmatched.contains(f["id"].str_or_empty());
		let known_by = if let Some(old) = gone.respelled_as(&file).filter(is_left).or_else(|| moved_unread(gone.files.iter().filter(is_left), &file, &sig)) {
			KnownBy::Id(old["id"].str_or_empty().to_owned())
		} else if covered {
			// Never read: on Google Drive that would download the video.
			fresh.push(file);
			continue;
		} else if let Ok(fp) = fingerprint_file(Path::new(&abs)).await {
			KnownBy::Contents(fp)
		} else {
			// Unreadable (a Drive file that is online-only while offline): the queue marks it failed, with Retry.
			unsure.extend(gone.files.iter().filter(|f| f["statSig"].as_str() == Some(sig.as_str())).map(|f| f["id"].str_or_empty().to_owned()));
			fresh.push(file);
			continue;
		};
		let read = ReadFile { file, listed, abs, sig, known_by };
		let found = cache.get(app, space_id).and_then(|record| entry_of(record, &read, &unmatched)).map(|f| f["id"].str_or_empty().to_owned());
		// A file that changed or went while it was read is not known to match any more.
		let taken = found.is_some() && stat_sig(Path::new(&read.abs)).is_ok_and(|now| now == read.sig) && take_over_entry(app, space_id, &read, &mut unmatched);
		if !taken {
			unsure.extend(found);
			fresh.push(read.file);
		} else if let KnownBy::Id(id) = read.known_by {
			moved.push(id);
		}
	}
	// The files listed before this scan are neither new nor waiting for it to be read.
	fresh.retain(|file| !listed_ids.iter().any(|id| file["id"].as_str() == Some(id.as_str())));
	let still: Vec<Json> = gone
		.files
		.into_iter()
		.filter(|file| {
			!gone.stay
				&& unmatched.contains(file["id"].str_or_empty())
				&& !unsure.contains(file["id"].str_or_empty())
				&& app.stores.spaces.get_space(space_id).is_some_and(|r| file_in(&r, file["id"].str_or_empty()).is_some())
				&& (gone.replaced || !import_running(app, space_id, file))
		})
		.collect();
	drop_gone(app, space_id, &still, announce);
	let folder = app.stores.spaces.get_space(space_id).and_then(|r| r["linkedFolder"].as_str().filter(|f| !f.is_empty()).map(str::to_owned));
	if let Some(folder) = folder.filter(|_| announce && !fresh.is_empty()) {
		let files: Vec<Json> = fresh.iter().map(|f| json!({ "id": f["id"], "name": f["name"], "kind": f["kind"] })).collect();
		app.events.emit(EventKind::FilesAdded, json!({ "spaceId": space_id, "files": files }));
		record_folder_files(app, space_id, fresh.len(), &folder_source(&folder));
	}
	// The queue may have looked for a moved one at its old place, and saved it as not found.
	for id in fresh.iter().map(|file| file["id"].str_or_empty()).chain(moved.iter().map(String::as_str)) {
		enqueue_file(app, space_id, id);
	}
}

/// Files gone from the linked folder leave the space with their facts. Unless a folder was just
/// linked in its place, they are listed and announced (one notice). One that could not leave is
/// tried again by the next scan that finds the folder within the file limit.
fn drop_gone(app: &Arc<App>, space_id: &str, gone: &[Json], announce: bool) {
	let mut files: Vec<Json> = Vec::new();
	for file in gone {
		let Some(record) = app.stores.spaces.get_space(space_id) else { return };
		if !drop_file(app, &record, file, announce) {
			continue;
		}
		files.push(json!({ "id": file["id"], "name": file["name"] }));
		if abort_extraction(app, &source_id_for(space_id, file["id"].str_or_empty())) {
			eprintln!("[spaces] stopped making the facts of {}, which left the space", file["id"].str_or_empty());
		}
	}
	if announce && !files.is_empty() {
		app.events.emit(EventKind::FilesRemoved, json!({ "spaceId": space_id, "files": files }));
	}
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;
	use std::task::Poll;

	use gs_agent::extraction::extraction_runs::{ExtractionPhase, RunKind};
	use gs_base::{clock, fsx};
	use gs_core::contracts::space::MAX_LINKED_FILES;
	use gs_engine::turn::abort::Abort;
	use gs_store::graph::Ledger;

	use super::*;
	use crate::app::test_support::{Scratch, give_fact, scratch_dir, test_app};
	use crate::graph::extraction_runs::runs;
	use crate::spaces::files::{patch_file, write_agent_file};
	use crate::spaces::folder::{ScanFor, folder_status_of, link_folder, scan_linked_folder, unlink_folder};
	use crate::spaces::state::SeenFile;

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
			let mut triage = Box::pin(triage_files(self.app.clone(), self.id.clone(), vec!["f_new".to_owned()], Vec::new(), GoneFiles { files: Vec::new(), respelled: HashMap::new(), stay: false, replaced: false }, false));
			let reading = std::future::poll_fn(|cx| {
				// With this turn's budget spent, tokio hands over no result yet, however soon the file was read.
				while std::pin::pin!(tokio::task::consume_budget()).poll(cx).is_ready() {}
				Poll::Ready(triage.as_mut().poll(cx).is_pending())
			})
			.await;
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
	async fn a_teachers_file_put_in_the_folder_becomes_the_learners() {
		let space = CopyAndTwin::new("triage-written").await;
		patch_file(&space.app, &space.id, "f_copy", &[("written", Some(true.into()))]).unwrap();
		space.triage_during(|| {}).await;
		assert_eq!(space.listed(), [row("f_copy", "linked")]);
		let record = space.app.stores.spaces.get_space(&space.id).unwrap();
		assert!(record["files"][0].get("written").is_none(), "{record:?}");
		let refused = write_agent_file(&space.app, &space.id, "week1.md", b"# Week 1, again\n", FileKind::Study).expect_err("the teacher never writes over the learner's file");
		assert!(refused.contains("week1.md is a file in the learner's linked folder"), "{refused}");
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
		space.triage_during(|| drop(space.app.stores.spaces.update_space(&space.id, &json!({ "linkedFolder": other.to_string_lossy() })).unwrap())).await;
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

	/// Waits until the space's file queue is empty.
	async fn queue_ended(app: &App, space_id: &str) {
		let read = async {
			while app.spaces.queues.lock().contains_key(space_id) {
				clock::sleep(10).await;
			}
		};
		clock::within(10_000, read).await.expect("the files were never read");
	}

	/// A space whose week1.md moved from the place `old` to `new`. The entry of the old place has a
	/// fact and a deadline.
	struct Moved {
		root: Scratch,
		app: Arc<App>,
		id: String,
		fp: String,
		old: &'static str,
		new: &'static str,
	}

	impl Moved {
		async fn new(label: &str) -> Moved {
			let root = scratch_dir(label);
			let app = test_app(&root);
			let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
			let file = root.join("notes/new/week1.md");
			std::fs::create_dir_all(file.parent().unwrap()).unwrap();
			fsx::write_text_atomic(&file, "# Week 1\n\nSets and functions.\n").unwrap();
			let (fp, sig) = (fingerprint_file(&file).await.unwrap(), stat_sig(&file).unwrap());
			let source_id = source_id_for(&id, "f_old");
			let old = json!({ "id": "f_old", "origin": "linked", "name": "week1.md", "path": "old/week1.md", "kind": "study", "contentFp": fp, "statSig": sig, "sourceId": source_id, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
			app.stores.spaces.save_files(&id, vec![old], &[]).unwrap();
			app.stores.spaces.update_space(&id, &json!({ "linkedFolder": root.join("notes").to_string_lossy() })).unwrap();
			give_fact(&app, &id, "f_old");
			let moved = Moved { root, app, id, fp, old: "old/week1.md", new: "new/week1.md" };
			moved.add_deadline("Midterm", "f_old");
			moved
		}

		/// The file moved to a name that differs only in its capitals. None on a disk that tells the two
		/// names apart.
		async fn respelled(past_limit: bool) -> Option<Moved> {
			let mut moved = Moved::new("moved-respelled").await;
			std::fs::create_dir_all(moved.root.join("notes/a")).unwrap();
			if past_limit {
				moved.fill_to_the_limit();
			}
			let now = "a/0 Week1.md";
			std::fs::rename(moved.root.join("notes").join(moved.new), moved.root.join("notes").join(now)).unwrap();
			(moved.old, moved.new) = ("a/0 week1.md", now);
			if !moved.root.join("notes").join(moved.old).exists() {
				return None;
			}
			let mut entry = moved.record()["files"][0].clone();
			entry.try_set("path", moved.old).unwrap();
			moved.app.stores.spaces.save_files(&moved.id, vec![entry], &[]).unwrap();
			Some(moved)
		}

		fn edit(&self) {
			fsx::write_text_atomic(&self.root.join("notes").join(self.new), "# Week 1\n\nSets, functions and relations.\n").unwrap();
		}

		fn add_deadline(&self, name: &str, file_id: &str) {
			self.app.stores.spaces.add_deadline(&self.id, &json!({ "kind": "exam", "name": name, "date": "2099-03-02", "fileIds": [file_id] })).unwrap();
		}

		/// Lists the file at its new place too, as its reading left it: `read` or not yet.
		fn list_new(&self, read: bool) {
			let (fp, status) = if read { (self.fp.as_str(), "waiting-approval") } else { ("", "pending") };
			let mut files = self.record()["files"].items().to_vec();
			files.push(json!({ "id": "f_new", "origin": "linked", "name": "week1.md", "path": self.new, "kind": "study", "contentFp": fp, "status": status, "foundByScan": true, "addedAt": "2030-01-01T00:00:00.000Z" }));
			self.app.stores.spaces.save_files(&self.id, files, &[]).unwrap();
		}

		/// Puts as many files as a linked folder may hold in a folder that sorts before the moved file's
		/// new place, so a scan stops before it gets there.
		fn fill_to_the_limit(&self) {
			std::fs::create_dir_all(self.root.join("notes/a")).unwrap();
			fsx::write_text_atomic(&self.root.join("notes/a/0.md"), "# Another week\n").unwrap();
			for n in 1..MAX_LINKED_FILES {
				std::fs::copy(self.root.join("notes/a/0.md"), self.root.join(format!("notes/a/{n}.md"))).unwrap();
			}
		}

		/// One scan and its triage. The old place has been empty long enough, and the new file has
		/// been there since `since`.
		async fn scan(&self, since: i64) {
			let sig = stat_sig(&self.root.join("notes").join(self.new)).unwrap();
			let seen = HashMap::from([(self.old.to_owned(), SeenFile { sig: None, since: 0 }), (self.new.to_owned(), SeenFile { sig: Some(sig), since })]);
			self.app.spaces.seen_files.lock().insert(self.id.clone(), seen);
			scan_linked_folder(&self.app, &self.id, ScanFor::Changes);
			let triage = self.app.spaces.triaging.lock().get(&self.id).copied();
			if let Some(triage) = triage {
				triage_done(&self.app, &self.id, triage).await;
			}
		}

		/// Links the notes folder, while the facts of the old place's file are being made. Returns that
		/// run's abort once the new files are triaged.
		async fn link_in_import(&self) -> Abort {
			let source_id = source_id_for(&self.id, "f_old");
			runs(&self.app).set_phase(&self.app.events, &source_id, ExtractionPhase::Extracting, RunKind::Notes, None, None);
			let abort = runs(&self.app).get(&source_id).unwrap().abort;
			link_folder(&self.app, &self.id, &self.root.join("notes").to_string_lossy()).unwrap();
			let triage = self.app.spaces.triaging.lock().get(&self.id).copied().unwrap();
			triage_done(&self.app, &self.id, triage).await;
			abort
		}

		fn record(&self) -> Json {
			self.app.stores.spaces.get_space(&self.id).unwrap()
		}

		fn paths(&self) -> Vec<String> {
			self.record()["files"].items().iter().map(|f| f["path"].str_or_empty().to_owned()).collect()
		}

		fn facts(&self) -> usize {
			self.app.stores.graphs.read(Some(&self.id), Ledger::Nodes).unwrap().len()
		}

		fn assert_kept(&self) {
			let record = self.record();
			let files: Vec<_> = record["files"].items().iter().map(|f| (f["id"].str_or_empty(), f["path"].str_or_empty())).collect();
			assert_eq!(files, [("f_old", self.new)]);
			assert_eq!(record["files"][0]["sourceId"].as_str(), Some(source_id_for(&self.id, "f_old").as_str()));
			assert_eq!(record["deadlines"][0]["fileIds"], json!(["f_old"]));
			assert_eq!(self.facts(), 1);
		}
	}

	#[tokio::test]
	async fn a_moved_file_listed_twice_keeps_its_first_entry_and_facts() {
		for read in [false, true] {
			let space = Moved::new("moved-listed-twice").await;
			space.list_new(read);
			space.scan(0).await;
			space.assert_kept();
		}
	}

	#[tokio::test]
	async fn a_file_renamed_only_in_its_capitals_keeps_its_one_entry() {
		for past_limit in [false, true] {
			for (listed, edited) in [(false, false), (true, false), (false, true)] {
				let Some(space) = Moved::respelled(past_limit).await else { return };
				if listed {
					space.list_new(true);
				}
				if edited {
					space.edit();
				}
				space.scan(0).await;
				space.assert_kept();
			}
		}
	}

	/// The queue reads nothing at first, as when godspeed is quit before it gets to the file.
	#[tokio::test]
	async fn an_edit_to_a_file_renamed_in_its_capitals_is_read_after_a_quit() {
		for past_limit in [false, true] {
			let Some(space) = Moved::respelled(past_limit).await else { return };
			space.edit();
			space.app.spaces.cancelled.lock().insert(space.id.clone());
			space.scan(0).await;
			queue_ended(&space.app, &space.id).await;
			space.assert_kept();
			space.app.spaces.cancelled.lock().remove(&space.id);
			space.scan(0).await;
			queue_ended(&space.app, &space.id).await;
			let edited = fingerprint_file(&space.root.join("notes").join(space.new)).await.unwrap();
			assert_eq!(space.record()["files"][0]["contentFp"].as_str(), Some(edited.as_str()), "past the limit: {past_limit}");
		}
	}

	#[tokio::test]
	async fn a_file_moved_while_its_facts_are_made_keeps_its_entry() {
		let space = Moved::new("moved-in-import").await;
		let source_id = source_id_for(&space.id, "f_old");
		runs(&space.app).set_phase(&space.app.events, &source_id, ExtractionPhase::Extracting, RunKind::Notes, None, None);
		space.scan(0).await;
		assert_eq!(space.paths(), ["old/week1.md", "new/week1.md"], "the import still needs the old entry");
		runs(&space.app).finish(&space.app.events, &source_id);
		space.scan(0).await;
		space.assert_kept();
	}

	#[tokio::test]
	async fn a_gone_file_waits_for_the_file_it_may_have_become() {
		let space = Moved::new("moved-settling").await;
		space.scan(clock::now_ms()).await;
		assert_eq!(space.paths(), ["old/week1.md"]);
		space.scan(0).await;
		space.assert_kept();

		let Some(space) = Moved::respelled(false).await else { return };
		space.edit();
		space.scan(clock::now_ms()).await;
		assert_eq!(space.paths(), [space.old]);
		space.scan(0).await;
		space.assert_kept();
	}

	#[tokio::test]
	async fn a_file_moved_past_the_file_limit_keeps_its_entry_until_a_scan_reaches_it() {
		let space = Moved::new("moved-past-limit").await;
		space.fill_to_the_limit();
		space.scan(0).await;
		assert_eq!((space.paths(), space.facts()), (vec!["old/week1.md".to_owned()], 1));

		// A new file that is not the moved one does not make it leave either.
		let mut files = space.record()["files"].items().to_vec();
		let gone = GoneFiles { files: files.clone(), respelled: HashMap::new(), stay: true, replaced: false };
		files.push(json!({ "id": "f_other", "origin": "linked", "name": "0.md", "path": "a/0.md", "kind": "study", "contentFp": "", "status": "pending", "addedAt": "2030-01-01T00:00:00.000Z" }));
		space.app.stores.spaces.save_files(&space.id, files, &[]).unwrap();
		triage_files(space.app.clone(), space.id.clone(), vec!["f_other".to_owned()], Vec::new(), gone, false).await;
		assert_eq!((space.paths(), space.facts()), (vec!["old/week1.md".to_owned(), "a/0.md".to_owned()], 1));
		let (record, gone) = (space.record(), |stay: bool| GoneFiles { files: vec![space.record()["files"][0].clone()], respelled: HashMap::new(), stay, replaced: false });
		let here: Vec<&Json> = record["files"].items().iter().skip(1).collect();
		assert_eq!(maybe_renamed(&space.app, &record, &here, &gone(true)), Vec::<String>::new(), "every scan would read it again");
		assert_eq!(maybe_renamed(&space.app, &record, &here, &gone(false)), ["f_other"]);

		std::fs::remove_file(space.root.join("notes/a/1.md")).unwrap();
		space.scan(0).await;
		assert_eq!((space.paths(), space.facts()), (vec!["new/week1.md".to_owned(), "a/0.md".to_owned()], 1));
	}

	#[tokio::test]
	async fn a_folder_over_the_file_limit_linked_in_place_of_another_drops_the_old_ones_files() {
		let space = Moved::new("swapped-past-limit").await;
		space.fill_to_the_limit();
		scan_linked_folder(&space.app, &space.id, ScanFor::NewFolder);
		let triage = space.app.spaces.triaging.lock().get(&space.id).copied().unwrap();
		triage_done(&space.app, &space.id, triage).await;
		assert!(!space.paths().contains(&"old/week1.md".to_owned()));
		assert_eq!(space.facts(), 0);
	}

	#[tokio::test]
	async fn a_replaced_folders_file_leaves_while_its_facts_are_made_even_over_the_limit() {
		let space = Moved::new("swapped-in-import").await;
		space.fill_to_the_limit();
		let old_folder = space.root.join("old-notes");
		std::fs::create_dir_all(&old_folder).unwrap();
		space.app.stores.spaces.update_space(&space.id, &json!({ "linkedFolder": old_folder.to_string_lossy() })).unwrap();
		let abort = space.link_in_import().await;
		assert!(!space.paths().contains(&"old/week1.md".to_owned()));
		assert_eq!(space.facts(), 0);
		assert!(abort.is_aborted(), "the agent goes on reading a file that left");
	}

	#[tokio::test]
	async fn the_same_folder_linked_again_keeps_a_missing_file_whose_facts_are_made() {
		let space = Moved::new("relinked-in-import").await;
		let abort = space.link_in_import().await;
		assert_eq!((space.paths(), space.facts()), (vec!["old/week1.md".to_owned(), "new/week1.md".to_owned()], 1));
		assert!(!abort.is_aborted());

		// Nor when its facts began only after the scan had found it gone.
		let gone = GoneFiles { files: vec![space.record()["files"][0].clone()], respelled: HashMap::new(), stay: false, replaced: false };
		triage_files(space.app.clone(), space.id.clone(), Vec::new(), Vec::new(), gone, false).await;
		assert_eq!((space.paths().len(), space.facts()), (2, 1));
	}

	#[tokio::test]
	async fn a_folder_that_looks_empty_keeps_its_files_when_it_is_linked_again() {
		let space = Moved::new("relinked-empty").await;
		std::fs::remove_file(space.root.join("notes/new/week1.md")).unwrap();
		let before = space.record()["files"].clone();
		link_folder(&space.app, &space.id, &space.root.join("notes").to_string_lossy()).unwrap();
		assert_eq!((&space.record()["files"], space.facts()), (&before, 1));
		assert_eq!(folder_status_of(&space.app, &space.id)["problem"], json!("empty"));

		// Another folder takes this one's place, so the files leave though it is empty too.
		let other = space.root.join("other-notes");
		std::fs::create_dir_all(&other).unwrap();
		link_folder(&space.app, &space.id, &other.to_string_lossy()).unwrap();
		assert_eq!((space.paths(), space.facts()), (Vec::new(), 0));
	}

	#[tokio::test]
	async fn a_deleted_file_leaves_and_its_twin_in_use_stays() {
		let space = Moved::new("deleted-twin").await;
		space.list_new(true);
		space.add_deadline("Final", "f_new");
		space.scan(0).await;
		let record = space.record();
		assert_eq!((record["files"].items().len(), record["files"][0]["id"].as_str()), (1, Some("f_new")));
		assert_eq!(space.facts(), 0);
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_deleted_file_is_not_called_removed_while_its_facts_cannot_be() {
		use crate::app::test_support::set_writable;

		let space = Moved::new("deleted-facts-fail").await;
		let gone = [space.record()["files"][0].clone()];
		let graph_dir = space.app.paths.spaces.join(&space.id).join("graph");
		let mut events = space.app.events.subscribe();
		let mut told = || std::iter::from_fn(|| events.try_recv().ok()).filter(|event| event.kind == EventKind::FilesRemoved).count();
		set_writable(&graph_dir, false);
		drop_gone(&space.app, &space.id, &gone, true);
		set_writable(&graph_dir, true);
		assert_eq!((space.paths().len(), space.facts(), told()), (1, 1, 0));

		drop_gone(&space.app, &space.id, &gone, true);
		assert_eq!((space.paths().len(), space.facts(), told()), (0, 0, 1));
	}

	#[tokio::test]
	async fn a_moved_file_once_looked_for_in_vain_is_read_again() {
		let space = Moved::new("moved-not-found").await;
		patch_file(&space.app, &space.id, "f_old", &[("status", Some("failed".into())), ("error", Some(FILE_NOT_FOUND.into())), ("statSig", None)]);
		space.list_new(true);
		space.scan(0).await;
		space.assert_kept();
		assert!(space.record()["files"][0]["statSig"].is_null(), "a signature would stop the next scan from reading it");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_gone_file_stays_while_the_file_it_may_have_become_cannot_be_read() {
		use std::os::unix::fs::PermissionsExt;

		let space = Moved::new("moved-unreadable").await;
		space.list_new(false);
		std::fs::set_permissions(space.root.join("notes/new/week1.md"), std::fs::Permissions::from_mode(0o000)).unwrap();
		let gone = GoneFiles { files: vec![space.record()["files"][0].clone()], respelled: HashMap::new(), stay: false, replaced: false };
		triage_files(space.app.clone(), space.id.clone(), Vec::new(), vec!["f_new".to_owned()], gone, false).await;
		assert_eq!(space.paths(), ["old/week1.md", "new/week1.md"]);
		assert_eq!(space.facts(), 1);
	}

	/// A space whose folder old/ was renamed to new/, with a deadline on every file in it. Each pair is
	/// a file godspeed never reads, and the captions or PDF it reads in its place.
	struct Renamed {
		root: Scratch,
		app: Arc<App>,
		id: String,
	}

	const PAIRS: [(&str, &str); 3] = [("Lecture 7.mp4", "Lecture 7.vtt"), ("Lecture 8.wav", "Lecture 8.vtt"), ("HW3.tex", "HW3.pdf")];

	/// Writes `name` in new/ and gives its entry from before the rename. `read` is the file read in its
	/// place, when it has one.
	async fn entry_at_old(root: &Path, name: &str, read: Option<&str>) -> Json {
		let file = root.join("notes/new").join(name);
		fsx::write_text_atomic(&file, &format!("What {name} says\n")).unwrap();
		let fp = if read.is_some() { String::new() } else { fingerprint_file(&file).await.unwrap() };
		let mut entry = json!({ "id": format!("f_{name}"), "origin": "linked", "name": name, "path": format!("old/{name}"), "kind": "study", "contentFp": fp, "statSig": stat_sig(&file).unwrap(), "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" });
		if let Some(read) = read {
			entry.as_obj_mut().unwrap().insert(if name.ends_with(".tex") { "pdfId" } else { "transcriptId" }, format!("f_{read}"));
		}
		entry
	}

	impl Renamed {
		async fn new(label: &str) -> Renamed {
			let root = scratch_dir(label);
			let app = test_app(&root);
			let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
			let mut files: Vec<Json> = Vec::new();
			for (unread, read) in PAIRS {
				files.push(entry_at_old(&root, read, None).await);
				files.push(entry_at_old(&root, unread, Some(read)).await);
			}
			let ids: Vec<Json> = files.iter().map(|file| file["id"].clone()).collect();
			app.stores.spaces.save_files(&id, files, &[]).unwrap();
			app.stores.spaces.update_space(&id, &json!({ "linkedFolder": root.join("notes").to_string_lossy() })).unwrap();
			app.stores.spaces.add_deadline(&id, &json!({ "kind": "exam", "name": "Midterm", "date": "2099-03-02", "fileIds": ids })).unwrap();
			Renamed { root, app, id }
		}

		/// One scan, its triage and the reading it asks for. Gives the names of the files it told were
		/// gone.
		async fn scan(&self) -> Vec<String> {
			let mut events = self.app.events.subscribe();
			let mut seen = HashMap::new();
			for name in PAIRS.iter().flat_map(|(unread, read)| [unread, read]) {
				seen.insert(format!("old/{name}"), SeenFile { sig: None, since: 0 });
				let sig = stat_sig(&self.root.join("notes/new").join(name)).ok();
				seen.insert(format!("new/{name}"), SeenFile { sig, since: 0 });
			}
			self.app.spaces.seen_files.lock().insert(self.id.clone(), seen);
			scan_linked_folder(&self.app, &self.id, ScanFor::Changes);
			let triage = self.app.spaces.triaging.lock().get(&self.id).copied().unwrap();
			triage_done(&self.app, &self.id, triage).await;
			queue_ended(&self.app, &self.id).await;
			let gone = std::iter::from_fn(|| events.try_recv().ok()).filter(|event| event.kind == EventKind::FilesRemoved);
			gone.flat_map(|event| event.payload["files"].items().iter().map(|file| file["name"].str_or_empty().to_owned()).collect::<Vec<_>>()).collect()
		}

		/// Every file of `names` has its first entry, at its new place, ready and on the deadline.
		fn assert_kept(&self, names: &[&str]) {
			let record = self.app.stores.spaces.get_space(&self.id).unwrap();
			let mut files: Vec<[&str; 3]> = record["files"].items().iter().map(|f| [f["id"].str_or_empty(), f["path"].str_or_empty(), f["status"].str_or_empty()]).collect();
			files.sort_unstable();
			let wanted: Vec<[String; 3]> = names.iter().map(|name| [format!("f_{name}"), format!("new/{name}"), "ready".to_owned()]).collect();
			assert_eq!(files, wanted);
			let mut covered: Vec<&str> = record["deadlines"][0]["fileIds"].strs();
			covered.sort_unstable();
			assert_eq!(covered, wanted.iter().map(|file| file[0].as_str()).collect::<Vec<_>>());
		}
	}

	#[tokio::test]
	async fn a_renamed_folder_keeps_the_files_that_are_never_read() {
		let space = Renamed::new("renamed-unread").await;
		assert_eq!(space.scan().await, Vec::<String>::new());
		space.assert_kept(&["HW3.pdf", "HW3.tex", "Lecture 7.mp4", "Lecture 7.vtt", "Lecture 8.vtt", "Lecture 8.wav"]);
	}

	#[tokio::test]
	async fn a_never_read_file_deleted_from_a_renamed_folder_leaves() {
		let space = Renamed::new("renamed-deleted").await;
		std::fs::remove_file(space.root.join("notes/new/HW3.tex")).unwrap();
		assert_eq!(space.scan().await, ["HW3.tex"]);
		space.assert_kept(&["HW3.pdf", "Lecture 7.mp4", "Lecture 7.vtt", "Lecture 8.vtt", "Lecture 8.wav"]);
	}

	/// Two gone files may be the new one, by size and time: the one with its name is.
	#[test]
	fn a_never_read_file_is_known_by_its_name_among_several_alike() {
		let entry = |name: &str, fp: &str, sig: &str| json!({ "name": name, "contentFp": fp, "statSig": sig });
		let found = |name: &str, gone: &[Json]| moved_unread(gone.iter(), &json!({ "name": name }), "1:2").map(|file| file["name"].str_or_empty().to_owned());
		let two = [entry("Lecture 1.mp4", "", "1:2"), entry("Lecture 2.mp4", "", "1:2")];
		assert_eq!(found("Lecture 2.mp4", &two).as_deref(), Some("Lecture 2.mp4"));
		assert_eq!(found("Lecture 3.mp4", &two), None, "it could be either");
		assert_eq!(found("Week 1.mp4", &two[..1]).as_deref(), Some("Lecture 1.mp4"), "renamed itself");
		let others = [entry("Lecture 1.mov", "", "1:2"), entry("Lecture 1.mp4", "fp", "1:2"), entry("Lecture 1.mp4", "", "1:3")];
		assert_eq!(found("Lecture 1.mp4", &others), None, "another ending, one that was read, and another size");
	}
}
