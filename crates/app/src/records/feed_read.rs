//! Blocking service-read helpers called off the UI thread by `records::feed::Feed`.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{Context, SharedString};
use gs_base::clock;
use gs_core::spaces::new_files::is_recent;
use gs_core::spaces::space_record::summarize;
use gs_core::spaces::sync_overview::SpaceSyncStatus;

use super::JsonExt as _;
use super::Read;
use super::feed::{Feed, bump};
use super::files::parse_space_file;
use super::files_ops::NotesFolder;
use super::progress::{MadeMock, SpaceProgress, SpaceProgressExtras};
use super::spaces::Space;
use crate::bridge;
use crate::sound::SoundSettings;

/// Reads Settings -> General's `sounds` and `startupSound` switches, defaulting both to `true`.
pub(super) fn read_sound_settings(app: &gs_services::App) -> SoundSettings {
	let settings = match app.stores.settings.effective_settings() {
		Ok(settings) => settings,
		Err(err) => {
			eprintln!("[feed] couldn't read sound settings: {err}");
			return SoundSettings::default();
		}
	};
	SoundSettings {
		sounds: settings["general"]["sounds"].as_bool().unwrap_or(true),
		startup_sound: settings["general"]["startupSound"].as_bool().unwrap_or(true),
	}
}

/// A space's progress, with the note of its line in the space list (which leaves
/// out a note an exam or quiz has passed since), the pages of its notes folder, its files, and
/// its mocks. `notes_folder` is read once for every space a batch reads.
pub(super) fn space_progress(app: &Arc<gs_services::App>, id: &str, notes_folder: &NotesFolder) -> Result<Option<SpaceProgress>, String> {
	let Some(payload) = gs_services::graph::progress::progress_for(app, Some(id), None)? else { return Ok(None) };
	// The notes pages are read from the space's topics; if those cannot be read, the pages are left
	// out, as today's Progress does.
	let notes = gs_services::vault::space_vault_notes(app, id).unwrap_or_else(|why| {
		eprintln!("[feed] couldn't read the notes pages of space {id}: {why}");
		None
	});
	let record = app.stores.spaces.get_space(id);
	let line = record.as_ref().map(|record| summarize(record, clock::now_ms()));
	let space_name = record.as_ref().map(|r| r["name"].str_or_empty()).unwrap_or("");
	let space_files = record.as_ref().map(|r| r["files"].items().iter().map(parse_space_file).collect()).unwrap_or_default();
	let deadline_names: HashMap<&str, &str> = record
		.as_ref()
		.map(|r| r["deadlines"].items().iter().filter_map(|d| Some((d["id"].as_str()?, d["name"].as_str()?))).collect())
		.unwrap_or_default();
	let made_mocks = match gs_services::mocks::mocks::list_mocks(app, id, None) {
		Ok(summaries) => MadeMock::from_summaries(&summaries, &deadline_names, space_name),
		Err(why) => {
			eprintln!("[feed] couldn't read mocks for space {id}: {why:?}");
			Vec::new()
		}
	};
	let due_reviews = gs_services::turns::review::due_reviews_for(app, Some(id)).map_or(0, |items| items.len());
	let waiting_interview = record.as_ref().and_then(|r| r["waitingDeadline"]["name"].trimmed_shared());
	let extras = SpaceProgressExtras { due_reviews, made_mocks, notes_is_obsidian: notes_folder.obsidian, vault_root: notes_folder.root.clone(), space_files, waiting_interview };
	Ok(Some(SpaceProgress::from_payload(&payload).with_record(line.as_ref(), notes.as_ref(), extras)))
}

pub(super) fn progress_read(what: &str, read: Result<Result<Option<SpaceProgress>, String>, String>) -> Read<SpaceProgress> {
	match read.and_then(|answer| answer) {
		Ok(Some(progress)) => Read::Ready(progress),
		Ok(None) => failed(what, "the space is gone".to_owned()),
		Err(err) => failed(what, err),
	}
}

/// A read that failed, logged with what it read.
pub(super) fn failed<T>(what: &str, why: String) -> Read<T> {
	eprintln!("[feed] couldn't read {what}: {why}");
	Read::Failed(why)
}

/// The spaces, each with the files a scan of its linked folder found while its summary says the
/// last scan was lately: only those records are read.
pub(super) fn spaces_with_found(app: &gs_services::App) -> Vec<Space> {
	let now = clock::now_ms();
	let summaries = app.stores.spaces.list_spaces();
	summaries
		.iter()
		.map(|summary| {
			let mut space = Space::from_summary(summary);
			if is_recent(summary["lastFoundAt"].as_str(), now) {
				space.found = app.stores.spaces.get_space(&space.id).map(|record| Space::found_in(&record)).unwrap_or_default();
			}
			space
		})
		.collect()
}

impl Feed {
	/// Takes the deleted space `id` out of the list.
	pub(crate) fn drop_space(&mut self, id: &SharedString, cx: &mut Context<Self>) {
		self.change_spaces(|spaces| spaces.retain(|space| space.id != *id), cx);
	}

	/// Marks the space `id`, which was just closed, as closed.
	pub(crate) fn close_space(&mut self, id: &SharedString, cx: &mut Context<Self>) {
		self.change_spaces(|spaces| spaces.iter_mut().filter(|space| space.id == *id).for_each(|space| space.closed = true), cx);
	}

	/// Changes the list at once as the services just did, so nothing opens a space that is gone
	/// before the list is read again. The new read takes the place of one that began before.
	fn change_spaces(&mut self, change: impl FnOnce(&mut Vec<Space>), cx: &mut Context<Self>) {
		if let Read::Ready(spaces) = &mut self.data.spaces {
			change(spaces);
			bump(&mut self.versions.spaces);
		}
		self.read_spaces(true, cx);
		cx.notify();
	}

	/// Latest multi-space file-sync status across all open spaces.
	pub(crate) fn sync_overview(&self) -> &[SpaceSyncStatus] {
		&self.sync_overview
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn sync_attention(&self) -> usize {
		self.sync_overview.iter().map(SpaceSyncStatus::attention_count).sum()
	}

	/// Refreshes the multi-space sync overview immediately.
	pub(crate) fn reload_sync(&mut self, cx: &mut Context<Self>) {
		self.read_sync(cx);
	}

	/// Seeds `sync_overview` directly on a fixed test feed.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_sync_overview(&mut self, overview: Vec<SpaceSyncStatus>, cx: &mut Context<Self>) {
		self.sync_overview = overview;
		self.bump_sync(cx);
	}

	pub(super) fn read_sync(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.reading_sync = bridge::read(cx, "sync-overview", move || gs_services::spaces::sync_all::global_sync_overview(&app), move |feed, read, cx| {
			if let Ok(overview) = read
				&& feed.sync_overview != overview
			{
				feed.sync_overview = overview;
				feed.bump_sync(cx);
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use gs_base::fsx::write_text_atomic;
	use gs_base::{clock, config::Paths, ids, time};
	use gs_json::{Json, json, stringify};

	use super::*;
	use crate::records::files_ops::notes_folder;

	/// A space's note pages open from the notes folder: their paths join onto the folder's path.
	#[test]
	fn a_spaces_note_pages_resolve_inside_the_notes_folder() {
		let root = std::env::temp_dir().join(format!("gs-feed-notes-{}", ids::uuid()));
		let vault = root.join("Vault");
		std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
		let paths = Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res"));
		let app = gs_services::App::new(paths.clone(), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "MATH 2400" })).unwrap()["id"].as_str().unwrap().to_owned();
		let at = time::iso(clock::now_ms());
		let graph_dir = paths.spaces.join(&space_id).join("graph");
		std::fs::create_dir_all(&graph_dir).unwrap();
		let node = json!({ "id": "f_t1", "name": "Fourier series", "statement": "Fourier series", "createdAt": at, "aliases": [], "provenance": [] });
		let topics = json!({ "at": at, "topics": [{ "id": "t1", "name": "Fourier series", "members": ["f_t1"] }] });
		write_text_atomic(&graph_dir.join("nodes.jsonl"), &format!("{}\n", stringify(&node))).unwrap();
		write_text_atomic(&graph_dir.join("topics.jsonl"), &format!("{}\n", stringify(&topics))).unwrap();
		gs_services::vault::change_vault(&app, &json!({ "path": vault.to_string_lossy() })).unwrap();
		app.stores
			.vault_notes
			.update(|record| {
				let notes = record.as_obj_mut().and_then(|r| r.get_mut("notes")).and_then(Json::as_obj_mut).ok_or("no notes")?;
				notes.insert("t1", json!({ "spaceId": space_id, "path": "MATH 2400/Fourier series.md", "state": "active" }));
				Ok(())
			})
			.unwrap();

		let progress = space_progress(&app, &space_id, &notes_folder(&app, "test")).unwrap().unwrap();
		assert!(progress.notes_is_obsidian);
		let page = progress.notes.first().expect("the note's page");
		assert_eq!(page.path.as_deref(), Some(vault.join("MATH 2400/Fourier series.md").to_string_lossy().as_ref()));
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn an_interview_with_no_date_is_read_until_its_date_is_added() {
		let root = std::env::temp_dir().join(format!("gs-feed-waiting-{}", ids::uuid()));
		let paths = Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res"));
		let app = gs_services::App::new(paths, None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Larkspur loop" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores
			.spaces
			.rewrite_space(&space_id, |record| {
				let mut next = record.clone();
				next.as_obj_mut().unwrap().insert("waitingDeadline", json!({ "id": "ddl_0a1b2c3d4e5f", "name": "Larkspur onsite", "fileIds": [] }));
				next
			})
			.unwrap();
		let waiting = || space_progress(&app, &space_id, &notes_folder(&app, "test")).unwrap().unwrap().waiting_interview;
		assert_eq!(waiting().as_deref(), Some("Larkspur onsite"));

		let dated = json!({ "id": "ddl_0a1b2c3d4e5f", "kind": "interview", "name": "Larkspur onsite", "date": "2099-11-24" });
		gs_services::spaces::add_space_deadline(&app, &space_id, &dated).unwrap();
		assert_eq!(waiting(), None);
		let _ = std::fs::remove_dir_all(&root);
	}
}
