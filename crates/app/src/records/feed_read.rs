//! Blocking service-read helpers called off the UI thread by `records::feed::Feed`.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::Context;
use gs_base::clock;
use gs_core::spaces::new_files::is_recent;
use gs_core::spaces::space_record::summarize;
use gs_core::spaces::sync_overview::SpaceSyncStatus;
use gs_core::study::cheat_sheet::{ParsedSheet, SPACE_SHEET_ID};

use super::Read;
use super::feed::Feed;
use super::files::parse_space_file;
use super::progress::{MadeMock, MadeSheet, SpaceProgress, SpaceProgressExtras};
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
/// out a note an exam or quiz has passed since), the pages of its notes folder, its files, and
/// its created cheat sheets and mocks.
pub(super) fn space_progress(app: &Arc<gs_services::App>, id: &str) -> Result<Option<SpaceProgress>, String> {
	let Some(payload) = gs_services::graph::progress::progress_for(app, Some(id), None)? else { return Ok(None) };
	// The notes pages are read from the space's topics; if those cannot be read, the pages are left
	// out, as today's Progress does.
	let notes = gs_services::vault::space_vault_notes(app, id).unwrap_or_else(|why| {
		eprintln!("[feed] couldn't read the notes pages of space {id}: {why}");
		None
	});
	let (notes_is_obsidian, vault_root) = match gs_services::vault::vault_status(app) {
		Ok(status) => (
			status["obsidian"].truthy(),
			status["path"].as_str().filter(|p| !p.trim().is_empty()).map(str::to_owned),
		),
		Err(why) => {
			eprintln!("[feed] couldn't read vault status for space {id}: {why}");
			(false, None)
		}
	};
	let record = app.stores.spaces.get_space(id);
	let line = record.as_ref().map(|record| summarize(record, clock::now_ms()));
	let space_name = record.as_ref().map(|r| r["name"].str_or_empty()).unwrap_or("");
	let space_files = record.as_ref().map(|r| r["files"].items().iter().map(parse_space_file).collect()).unwrap_or_default();
	let deadline_names: HashMap<&str, &str> = record
		.as_ref()
		.map(|r| r["deadlines"].items().iter().filter_map(|d| Some((d["id"].as_str()?, d["name"].as_str()?))).collect())
		.unwrap_or_default();
	let made_sheets = match gs_services::cheat_sheets::space_sheets_view(app, id) {
		Ok(view) => {
			let space_running = gs_services::cheat_sheets::is_sheet_running(app, id, SPACE_SHEET_ID);
			let space_sheet = match app.stores.cheat_sheets.read_cheat_sheet(id, SPACE_SHEET_ID) {
				Ok(Some(ParsedSheet::Sheet(s))) => Some(s),
				Ok(Some(ParsedSheet::Newer)) => {
					eprintln!("[feed] space cheat sheet for {id} was written by a newer build");
					None
				}
				Ok(None) => None,
				Err(why) => {
					eprintln!("[feed] couldn't read space cheat sheet for {id}: {why}");
					None
				}
			};
			MadeSheet::from_views(id, space_name, view["cards"].items(), (space_sheet.as_ref(), space_running))
		}
		Err(why) => {
			eprintln!("[feed] couldn't read cheat sheets for space {id}: {why:?}");
			Vec::new()
		}
	};
	let made_mocks = match gs_services::mocks::mocks::list_mocks(app, id, None) {
		Ok(summaries) => MadeMock::from_summaries(&summaries, &deadline_names, space_name),
		Err(why) => {
			eprintln!("[feed] couldn't read mocks for space {id}: {why:?}");
			Vec::new()
		}
	};
	let due_reviews = gs_services::turns::review::due_reviews_for(app, Some(id)).map_or(0, |items| items.len());
	let extras = SpaceProgressExtras { due_reviews, made_sheets, made_mocks, notes_is_obsidian, vault_root, space_files };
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
