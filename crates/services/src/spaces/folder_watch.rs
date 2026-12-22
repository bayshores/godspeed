//! Live OS file-system watcher for linked space folders. Uses `notify` to detect Finder or
//! external changes immediately, debounces bursts (~350ms), emits `folder-tree-changed` so the UI
//! updates right away, and triggers `scan_linked_folder` instead of waiting for the 60s timer.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::tasks::detach;
use gs_files::walk::is_ignored_path;
use gs_json::json;
use notify::{Event, EventKind as NotifyKind, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;

use super::folder::{SETTLE_MS, ScanFor, scan_linked_folder};
use crate::App;

/// Debounce window for bursts of OS events (e.g. Finder copy or multi-file save).
const WATCH_DEBOUNCE_MS: i64 = 350;
/// Suppresses self-triggered watcher echoes right after our own tree mutations.
const SELF_SUPPRESS_MS: i64 = 750;
/// Follow-up scan delay just past folder.rs's SETTLE_MS so newly dropped files finish settling.
const SETTLE_FOLLOWUP_MS: i64 = SETTLE_MS + 1_000;

/// Live watcher state kept inside `SpacesState`. Starting or stopping a watch waits for the
/// watcher's own thread, and that thread may be reporting a change just then. So the lock a report
/// takes (`marks`) is never held while the watcher is called.
#[derive(Default)]
pub(super) struct FolderWatch {
	/// Locked only by `sync_folder_watchers`, for its whole run and before `marks`. A caller may hold
	/// a space's lock, so nothing under this one waits for a space's lock.
	watcher: Mutex<Option<RecommendedWatcher>>,
	/// Locked for a moment at a time.
	marks: Mutex<WatchMarks>,
}

/// What a reported change is checked against.
#[derive(Default)]
struct WatchMarks {
	/// Active watched canonical/resolved root path per space id.
	watched: HashMap<String, PathBuf>,
	/// Latest debounce generation per space id (only the newest timer fires).
	generations: HashMap<String, u64>,
	/// Timestamp (app clock ms) until which watcher echoes from our own edits are ignored.
	suppress_until: HashMap<String, i64>,
	/// Whether a follow-up settle scan is already scheduled for this space.
	followup_scheduled: HashSet<String>,
}

/// Marks `space_id` as just edited by godspeed itself so the OS echo does not double-scan.
pub(super) fn suppress_watch_echo(app: &App, space_id: &str) {
	app.spaces.folder_watch.marks.lock().suppress_until.insert(space_id.to_owned(), clock::now_ms() + SELF_SUPPRESS_MS);
}

/// Synchronizes OS watchers with every open space that currently has a linked folder.
pub(super) fn sync_folder_watchers(app: &Arc<App>) {
	// Before the spaces are read: a run that waited here with an older list would undo a newer one.
	let mut held = app.spaces.folder_watch.watcher.lock();
	let desired: HashMap<String, PathBuf> = app
		.stores
		.spaces
		.list_spaces()
		.into_iter()
		.filter(|s| !s["closed"].truthy())
		.filter_map(|s| {
			let id = s["id"].as_str()?.to_owned();
			let folder = s["linkedFolder"].as_str().filter(|p| !p.is_empty())?;
			Some((id, PathBuf::from(folder)))
		})
		.collect();

	if held.is_none() && !desired.is_empty() {
		match create_watcher(app.clone()) {
			Ok(made) => *held = Some(made),
			Err(err) => {
				eprintln!("[spaces] could not start folder watcher: {err}");
				return;
			}
		}
	}
	let Some(watcher) = held.as_mut() else { return };
	let marks = &app.spaces.folder_watch.marks;
	// Only this function changes `watched`, and one run at a time, so the copy stays true.
	let watched = marks.lock().watched.clone();

	for (id, old_path) in watched.iter().filter(|(id, path)| desired.get(*id) != Some(*path)) {
		let still_used = {
			let mut state = marks.lock();
			state.watched.remove(id);
			state.watched.values().any(|p| p == old_path)
		};
		if !still_used && let Err(err) = watcher.unwatch(old_path) {
			eprintln!("[spaces] could not unwatch {}: {err}", old_path.display());
		}
	}

	for (id, path) in desired {
		if watched.get(&id) == Some(&path) || !path.is_dir() {
			continue;
		}
		// Listed before the watch starts, so a change reported at once finds its space.
		let already = {
			let mut state = marks.lock();
			let already = state.watched.values().any(|p| p == &path);
			state.watched.insert(id.clone(), path.clone());
			already
		};
		if !already && let Err(err) = watcher.watch(&path, RecursiveMode::Recursive) {
			eprintln!("[spaces] could not watch {}: {err}", path.display());
			marks.lock().watched.remove(&id);
		}
	}
}

fn create_watcher(app: Arc<App>) -> notify::Result<RecommendedWatcher> {
	notify::recommended_watcher(move |res: notify::Result<Event>| {
		let event = match res {
			Ok(ev) => ev,
			Err(err) => {
				eprintln!("[spaces] folder watcher error: {err}");
				return;
			}
		};
		if matches!(event.kind, NotifyKind::Access(_)) {
			return;
		}
		let space_ids = matching_spaces(&app, &event.paths);
		for space_id in space_ids {
			schedule_debounced_refresh(&app, space_id);
		}
	})
}

fn matching_spaces(app: &App, paths: &[PathBuf]) -> Vec<String> {
	let now = clock::now_ms();
	// Copied out of the lock: looking a folder up on a paused Google Drive can hang.
	let roots: Vec<(String, PathBuf)> = {
		let state = app.spaces.folder_watch.marks.lock();
		let listening = state.watched.iter().filter(|(id, _)| state.suppress_until.get(*id).is_none_or(|until| now >= *until));
		listening.map(|(id, root)| (id.clone(), root.clone())).collect()
	};
	let mut hits = Vec::new();
	for (space_id, root) in roots {
		let canon_root = gs_base::fsx::real_path(&root).unwrap_or_else(|| root.clone());
		let relevant = paths.iter().any(|p| {
			let rel = p.strip_prefix(&root).or_else(|_| p.strip_prefix(&canon_root));
			rel.is_ok_and(|r| !is_ignored_path(&root, r, &app.paths.home))
		});
		if relevant {
			hits.push(space_id);
		}
	}
	hits
}

fn schedule_debounced_refresh(app: &Arc<App>, space_id: String) {
	let generation = {
		let mut state = app.spaces.folder_watch.marks.lock();
		let entry = state.generations.entry(space_id.clone()).or_insert(0);
		*entry += 1;
		*entry
	};
	let app = app.clone();
	detach("spaces-watch", async move {
		clock::sleep(WATCH_DEBOUNCE_MS).await;
		let is_latest = app.spaces.folder_watch.marks.lock().generations.get(&space_id) == Some(&generation);
		if !is_latest {
			return;
		}
		// Immediately refresh the tree view in the window.
		app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
		// Run a linked-folder scan right away so settled changes or settling markers appear fast.
		let scan_app = app.clone();
		let scan_id = space_id.clone();
		if let Err(err) = gs_base::tasks::spawn_blocking("spaces-watch-scan", move || {
			scan_linked_folder(&scan_app, &scan_id, ScanFor::Changes);
		})
		.await
		{
			eprintln!("[spaces] watch scan failed for {space_id}: {err}");
		}
		schedule_settle_followup(&app, space_id);
	});
}

fn schedule_settle_followup(app: &Arc<App>, space_id: String) {
	let settling = app
		.spaces
		.folder_scans
		.lock()
		.get(&space_id)
		.and_then(|s| s["settling"].as_f64())
		.unwrap_or(0.0);
	if settling <= 0.0 {
		return;
	}
	if !app.spaces.folder_watch.marks.lock().followup_scheduled.insert(space_id.clone()) {
		return;
	}
	let app = app.clone();
	detach("spaces-watch", async move {
		clock::sleep(SETTLE_FOLLOWUP_MS).await;
		app.spaces.folder_watch.marks.lock().followup_scheduled.remove(&space_id);
		let scan_app = app.clone();
		let scan_id = space_id.clone();
		if let Err(err) = gs_base::tasks::spawn_blocking("spaces-watch-settle", move || {
			scan_linked_folder(&scan_app, &scan_id, ScanFor::Changes);
		})
		.await
		{
			eprintln!("[spaces] watch settle scan failed for {space_id}: {err}");
		}
		app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	});
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicBool, Ordering};
	use std::sync::mpsc;
	use std::time::Duration;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	/// Longer than the work can take, so a run that waits for good fails instead of hanging.
	const GIVE_UP: Duration = Duration::from_secs(30);

	#[test]
	fn a_reported_change_never_waits_for_a_sync() {
		let root = scratch_dir("watch-report");
		let app = test_app(&root);
		app.spaces.folder_watch.marks.lock().watched.insert("busy".to_owned(), root.to_path_buf());
		let syncing = app.spaces.folder_watch.watcher.lock();
		let (tx, rx) = mpsc::channel();
		let (reporter, changed) = (app.clone(), root.join("week1.md"));
		std::thread::spawn(move || {
			let hits = matching_spaces(&reporter, &[changed]);
			schedule_debounced_refresh(&reporter, "busy".to_owned());
			suppress_watch_echo(&reporter, "busy");
			let _ = tx.send(hits);
		});
		assert_eq!(rx.recv_timeout(GIVE_UP), Ok(vec!["busy".to_owned()]));
		drop(syncing);
	}

	#[test]
	fn a_change_in_a_library_folder_counts_except_in_the_home_folders_own() {
		let root = scratch_dir("watch-library");
		let app = test_app(&root);
		let home = root.join("home");
		app.spaces.folder_watch.marks.lock().watched.insert("home".to_owned(), home.clone());
		assert!(matching_spaces(&app, &[home.join("Library/Caches/a.md")]).is_empty(), "other programs write there all the time");
		assert_eq!(matching_spaces(&app, &[home.join("Notes/Library/a.md")]), ["home"]);
	}

	#[test]
	fn a_sync_that_waited_for_another_watches_the_folders_linked_by_then() {
		let root = scratch_dir("watch-order");
		let app = test_app(&root);
		let (old, new) = (root.join("old"), root.join("new"));
		std::fs::create_dir_all(&old).unwrap();
		std::fs::create_dir_all(&new).unwrap();
		let id = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		let link = |folder: &std::path::Path| app.stores.spaces.update_space(&id, &json!({ "linkedFolder": folder.to_string_lossy() })).unwrap();
		link(&old);

		let running = app.spaces.folder_watch.watcher.lock();
		let waiting = app.clone();
		let waiter = std::thread::spawn(move || sync_folder_watchers(&waiting));
		// Long enough for the thread to reach the lock.
		std::thread::sleep(Duration::from_millis(200));
		link(&new);
		drop(running);
		waiter.join().unwrap();
		assert_eq!(app.spaces.folder_watch.marks.lock().watched.get(&id), Some(&new), "the folder unlinked meanwhile is watched");
	}

	#[test]
	fn folders_are_linked_and_unlinked_while_files_change_in_another() {
		let root = scratch_dir("watch-busy");
		let app = test_app(&root);
		let (busy, other) = (root.join("busy"), root.join("other"));
		std::fs::create_dir_all(&busy).unwrap();
		std::fs::create_dir_all(&other).unwrap();
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned();
		let (first, second) = (space("Algebra"), space("Biology"));
		app.stores.spaces.update_space(&first, &json!({ "linkedFolder": busy.to_string_lossy() })).unwrap();
		sync_folder_watchers(&app);
		assert_eq!(app.spaces.folder_watch.marks.lock().watched.get(&first), Some(&busy));

		let stop = Arc::new(AtomicBool::new(false));
		let (writer_stop, file) = (stop.clone(), busy.join("week1.md"));
		let writer = std::thread::spawn(move || {
			while !writer_stop.load(Ordering::Relaxed) {
				gs_base::fsx::write_text_atomic(&file, "Sets and functions.").unwrap();
			}
		});
		let (tx, rx) = mpsc::channel();
		let (linker, id, folder) = (app.clone(), second.clone(), other.to_string_lossy().into_owned());
		std::thread::spawn(move || {
			for _ in 0..25 {
				for linked in [json!(folder), json!(null)] {
					linker.stores.spaces.update_space(&id, &json!({ "linkedFolder": linked })).unwrap();
					sync_folder_watchers(&linker);
				}
			}
			let _ = tx.send(());
		});
		let done = rx.recv_timeout(GIVE_UP);
		stop.store(true, Ordering::Relaxed);
		writer.join().unwrap();
		assert_eq!(done, Ok(()), "linking a folder waited for good");
		assert_eq!(app.spaces.folder_watch.marks.lock().watched.keys().collect::<Vec<_>>(), [&first]);
	}
}
