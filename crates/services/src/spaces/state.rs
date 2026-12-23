//! The space services' live state (the TS module's globalThis maps), kept in memory only: every
//! launch rescans.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gs_files::text::TextChecks;
use gs_json::Json;
use gs_transcribe::model::ModelDownload;
use parking_lot::Mutex;
use tokio::sync::Notify;

/// A linked-folder path at a space's last scan: its size and time (None once gone) and since
/// when it has held still.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SeenFile {
	pub sig: Option<String>,
	pub since: i64,
}

/// One space's file queue: files wait in order and one worker processes them.
#[derive(Default)]
pub(super) struct Queue {
	pub waiting: VecDeque<String>,
	pub running: bool,
}

#[derive(Default)]
pub struct SpacesState {
	pub(super) requests: super::deadline_requests::DeadlineRequestsState,
	pub(super) checks: super::space_checks::SpaceChecksState,
	pub(super) queues: Mutex<HashMap<String, Queue>>,
	/// `<space>:<file>` keys waiting in a queue (a file is queued once).
	pub(super) queued: Mutex<HashSet<String>>,
	/// Files, by space id and file id, whose read ended with nothing saved of how it went, as on a
	/// full disk. Each still says it is being read until `fail_unsaved_reads` saves it as failed.
	/// Never locked before `queued`.
	pub(super) unsaved_reads: Mutex<HashSet<(String, String)>>,
	/// Told whenever a queue drains or a triage ends, so `triage_done` looks again.
	pub(super) settled: Arc<Notify>,
	/// Each space's linked folder at its last scan (a FolderStatus).
	pub(super) folder_scans: Mutex<HashMap<String, Json>>,
	/// Spaces deleted while work was queued: their queued work is skipped.
	pub(super) cancelled: Mutex<HashSet<String>>,
	pub(super) seen_files: Mutex<HashMap<String, HashMap<String, SeenFile>>>,
	/// Spaces whose new folder files are being triaged, by triage number.
	pub(super) triaging: Mutex<HashMap<String, u64>>,
	pub(super) triage_count: Mutex<u64>,
	pub(super) scanner_started: AtomicBool,
	pub(super) shortcut_watch: AtomicBool,
	/// Held through a shortcut sync. The sync reads spaces under it, which only ever `try_lock`s a space.
	pub(super) shortcut_sync: Mutex<()>,
	pub(super) text_checks: TextChecks,
	/// The topic each checked note's `godspeed` key names, with the file's signature then, so an
	/// unchanged note is not read again every minute.
	pub(super) note_topics: Mutex<HashMap<PathBuf, (String, Option<String>)>>,
	pub(super) speech_model: ModelDownload,
	pub(super) folder_watch: super::folder_watch::FolderWatch,
	/// Held while a new space gets its first chat and while the new spaces left as made are
	/// removed, so one is never removed before its chat is saved.
	pub(super) new_spaces: Mutex<()>,
	/// Cached zero-token semantic links (file-to-topic and file-to-file) per space.
	pub(super) file_links: Mutex<HashMap<String, super::file_links::CachedSpaceLinks>>,
}
