//! Blocking service-read helpers called off the UI thread by `records::feed::Feed`.

use gpui_kit::Context;
use gs_base::clock;
use gs_core::spaces::new_files::is_recent;
use gs_core::spaces::space_record::summarize;
use gs_core::spaces::sync_overview::SpaceSyncStatus;

use super::Read;
use super::feed::Feed;
use super::progress::SpaceProgress;
use super::spaces::Space;
use crate::bridge;
use crate::sound::SoundSettings;

pub(super) fn no_space_progress(app: &gs_services::App) -> Result<Option<SpaceProgress>, String> {
	gs_services::graph::progress::progress_for(app, None, None).map(|payload| payload.map(|payload| SpaceProgress::from_payload(&payload)))
}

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

/// A space's progress, with the description and note of its line in the space list (which leaves
/// out a note an exam or quiz has passed since) and the pages of its notes folder.
pub(super) fn space_progress(app: &gs_services::App, id: &str) -> Result<Option<SpaceProgress>, String> {
	let Some(payload) = gs_services::graph::progress::progress_for(app, Some(id), None)? else { return Ok(None) };
	// The notes pages are read from the space's topics; if those cannot be read, the pages are left
	// out, as today's Progress does.
	let notes = gs_services::vault::space_vault_notes(app, id).unwrap_or_else(|why| {
		eprintln!("[feed] couldn't read the notes pages of space {id}: {why}");
		None
	});
	let line = app.stores.spaces.get_space(id).map(|record| summarize(&record, clock::now_ms()));
	let due_reviews = gs_services::turns::review::due_reviews_for(app, Some(id)).map_or(0, |items| items.len());
	Ok(Some(SpaceProgress::from_payload(&payload).with_record(line.as_ref(), notes.as_ref(), due_reviews)))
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
	/// Latest multi-space file-sync status across all open spaces.
	pub(crate) fn sync_overview(&self) -> &[SpaceSyncStatus] {
		&self.sync_overview
	}

	pub(crate) fn sync_attention(&self) -> usize {
		self.sync_overview.iter().map(SpaceSyncStatus::attention_count).sum()
	}

	pub(crate) fn sync_has_error(&self) -> bool {
		self.sync_overview.iter().any(SpaceSyncStatus::has_error)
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
