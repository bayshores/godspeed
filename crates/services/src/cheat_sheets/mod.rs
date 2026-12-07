//! cheat-sheets.ts and cheat-sheet-pdf.ts: the one writer of a deadline's cheat sheet and the
//! requests behind it. Each message in a sheet's chat is one background request to the learner's
//! agent; one request at a time per sheet, and each change goes out as "cheat-sheet-changed".

mod approve;
mod cheat_sheet_pdf;
mod context;
mod files;
mod folder;
#[cfg(all(test, unix))]
mod golden_tests;
mod reads;
mod run;

use std::collections::{HashMap, HashSet};

use gs_base::events::EventKind;
use gs_engine::turn::abort::Abort;
use gs_json::json;
use parking_lot::Mutex;

use crate::App;

pub use reads::{cheat_sheet_file, cheat_sheet_view, is_sheet_running, render_sheet_page, sheet_pdf_file, space_sheets_view};
pub use run::{AskInput, ask, remove_rule, retry, stop};

/// The message a sheet's agent is answering.
pub(crate) struct Running {
	pub message_id: String,
	pub abort: Abort,
}

/// The message the last request failed on and why, for Try again.
pub(crate) struct Failed {
	pub message_id: String,
	pub error: String,
}

/// The live state inside `App`.
#[derive(Default)]
pub struct CheatSheetsState {
	pub(crate) runs: Mutex<HashMap<String, Running>>,
	pub(crate) failed: Mutex<HashMap<String, Failed>>,
	/// Folder PDFs already looked at ("<path> <mtime>"), so each is read once.
	pub(crate) folder_seen: Mutex<HashSet<String>>,
}

pub(crate) fn changed(app: &App, deadline_id: &str) {
	app.events.emit(EventKind::CheatSheetChanged, json!({ "deadlineId": deadline_id }));
}

pub(crate) const NEWER: &str = "A newer godspeed saved this cheat sheet. Update godspeed to change it.";
pub(crate) const BUSY: &str = "The teacher is still answering your last message about this sheet.";
