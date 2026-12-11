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

use super::folder::{SETTLE_MS, scan_linked_folder};
use crate::App;

/// Debounce window for bursts of OS events (e.g. Finder copy or multi-file save).
const WATCH_DEBOUNCE_MS: i64 = 350;
/// Suppresses self-triggered watcher echoes right after our own tree mutations.
const SELF_SUPPRESS_MS: i64 = 750;
/// Follow-up scan delay just past folder.rs's SETTLE_MS so newly dropped files finish settling.
const SETTLE_FOLLOWUP_MS: i64 = SETTLE_MS + 1_000;

/// Live watcher state kept inside `SpacesState`.
pub(super) struct FolderWatcher {
	watcher: RecommendedWatcher,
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
	if let Some(state) = app.spaces.watcher.lock().as_mut() {
		state.suppress_until.insert(space_id.to_owned(), clock::now_ms() + SELF_SUPPRESS_MS);
	}
}

/// Synchronizes OS watchers with every open space that currently has a linked folder.
pub(super) fn sync_folder_watchers(app: &Arc<App>) {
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

	let mut guard = app.spaces.watcher.lock();
	if guard.is_none() && desired.is_empty() {
		return;
	}
	if guard.is_none() {
		match create_watcher(app.clone()) {
			Ok(w) => {
				*guard = Some(FolderWatcher {
					watcher: w,
					watched: HashMap::new(),
					generations: HashMap::new(),
					suppress_until: HashMap::new(),
					followup_scheduled: HashSet::new(),
				});
			}
			Err(err) => {
				eprintln!("[spaces] could not start folder watcher: {err}");
				return;
			}
		}
	}
	let Some(state) = guard.as_mut() else { return };

	let to_remove: Vec<(String, PathBuf)> = state
		.watched
		.iter()
		.filter(|(id, path)| desired.get(*id) != Some(*path))
		.map(|(id, path)| (id.clone(), path.clone()))
		.collect();
	for (id, old_path) in to_remove {
		state.watched.remove(&id);
		if !state.watched.values().any(|p| p == &old_path)
			&& let Err(err) = state.watcher.unwatch(&old_path)
		{
			eprintln!("[spaces] could not unwatch {}: {err}", old_path.display());
		}
	}

	for (id, path) in desired {
		if state.watched.get(&id) == Some(&path) {
			continue;
		}
		if !path.is_dir() {
			continue;
		}
		let already = state.watched.values().any(|p| p == &path);
		if already {
			state.watched.insert(id, path);
		} else if let Err(err) = state.watcher.watch(&path, RecursiveMode::Recursive) {
			eprintln!("[spaces] could not watch {}: {err}", path.display());
		} else {
			state.watched.insert(id, path);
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
	let guard = app.spaces.watcher.lock();
	let Some(state) = guard.as_ref() else { return Vec::new() };
	let now = clock::now_ms();
	let mut hits = Vec::new();
	for (space_id, root) in &state.watched {
		if state.suppress_until.get(space_id).is_some_and(|until| now < *until) {
			continue;
		}
		let canon_root = gs_base::fsx::real_path(root).unwrap_or_else(|| root.clone());
		let relevant = paths.iter().any(|p| {
			let rel = p.strip_prefix(root).or_else(|_| p.strip_prefix(&canon_root));
			rel.is_ok_and(|r| !is_ignored_path(r))
		});
		if relevant {
			hits.push(space_id.clone());
		}
	}
	hits
}

fn schedule_debounced_refresh(app: &Arc<App>, space_id: String) {
	let generation = {
		let mut guard = app.spaces.watcher.lock();
		let Some(state) = guard.as_mut() else { return };
		let entry = state.generations.entry(space_id.clone()).or_insert(0);
		*entry += 1;
		*entry
	};
	let app = app.clone();
	detach("spaces-watch", async move {
		clock::sleep(WATCH_DEBOUNCE_MS).await;
		let is_latest = app
			.spaces
			.watcher
			.lock()
			.as_ref()
			.and_then(|s| s.generations.get(&space_id).copied())
			== Some(generation);
		if !is_latest {
			return;
		}
		// Immediately refresh the tree view in the window.
		app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
		// Run a linked-folder scan right away so settled changes or settling markers appear fast.
		let scan_app = app.clone();
		let scan_id = space_id.clone();
		if let Err(err) = gs_base::tasks::spawn_blocking("spaces-watch-scan", move || {
			scan_linked_folder(&scan_app, &scan_id, false);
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
	{
		let mut guard = app.spaces.watcher.lock();
		let Some(state) = guard.as_mut() else { return };
		if !state.followup_scheduled.insert(space_id.clone()) {
			return;
		}
	}
	let app = app.clone();
	detach("spaces-watch", async move {
		clock::sleep(SETTLE_FOLLOWUP_MS).await;
		if let Some(state) = app.spaces.watcher.lock().as_mut() {
			state.followup_scheduled.remove(&space_id);
		}
		let scan_app = app.clone();
		let scan_id = space_id.clone();
		if let Err(err) = gs_base::tasks::spawn_blocking("spaces-watch-settle", move || {
			scan_linked_folder(&scan_app, &scan_id, false);
		})
		.await
		{
			eprintln!("[spaces] watch settle scan failed for {space_id}: {err}");
		}
		app.events.emit(EventKind::FolderTreeChanged, json!({ "spaceId": space_id }));
	});
}
