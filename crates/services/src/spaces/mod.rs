//! The space services: the cross-store work
//! behind every space route, MCP space tool and the linked-folder scanner.
//!
//! spaces.ts is split by job: `lifecycle` (create, edit, delete, move a lesson), `deadlines`,
//! `files` (add, re-kind, retry, remove), `folder` (link, unlink, scan), `pipeline` (the per-space
//! file queue that turns files into text, facts and search passages), `text_cache` and
//! `kept_pages` (the PDF reader's pages written out as Markdown), and `prep_upgrade` (the
//! one-time upgrade of spaces saved as preps). Its exports
//! are re-exported here, so callers write `spaces::add_copied_file`.

pub mod citations;
pub mod deadline_requests;
pub mod gaps;
pub mod proposals;
pub mod space_actions;
pub mod space_card;
pub mod space_checks;
pub mod space_search;
pub mod space_shortcuts;
mod start_lesson;
mod deadlines;
mod files;
mod folder;
mod folder_ops;
mod folder_tree;
mod folder_watch;
mod kept_pages;
mod lifecycle;
mod pipeline;
mod prep_upgrade;
mod state;
mod text_cache;
mod vault_skip;

pub use deadlines::{DeadlinesSnapshot, add_space_deadline, deadline_about, deadline_with_space, deadlines_snapshot, list_deadlines_done_on, list_open_deadlines, list_space_deadlines, remove_space_deadline, update_space_deadline};
pub use files::{add_copied_file, remove_file, retry_file, set_file_kind, source_id_for};
pub(crate) use files::{AGENT_FILE_READING_REFUSAL, add_file_from_path, add_made_file, tie_file_to_lesson, write_agent_file};
pub use folder::{folder_status_of, link_folder, scan_linked_folder, unlink_folder};
pub use folder_ops::{create_tree_folder, move_tree_entry, trash_tree_entry, upload_to_tree_folder};
pub use folder_tree::{space_tree, tree_file_preview, tree_pdf_page};
pub(crate) use kept_pages::{keep_page, kept_pages_at};
pub use lifecycle::{close_space_work, delete_space, move_chat_to_space, request_space_scope, update_space};
pub use pipeline::start_space_scanner;
pub(crate) use pipeline::queue_waiting_files;
pub use prep_upgrade::upgrade_old_preps;
pub(crate) use state::SpacesState;

/// Why a space action was refused: the HTTP status, a machine code and the message.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceFailure {
	pub status: u16,
	pub code: String,
	pub error: String,
}

impl SpaceFailure {
	/// What the TS threw (a disk error): routes answer it as an empty 500, like an uncaught throw.
	pub fn thrown(error: impl Into<String>) -> SpaceFailure {
		SpaceFailure { status: 500, code: String::new(), error: error.into() }
	}

	pub fn is_thrown(&self) -> bool {
		self.code.is_empty()
	}
}

/// `{ ok: true, value } | { ok: false, status, code, error }`.
pub(crate) type SpaceOutcome<T> = Result<T, SpaceFailure>;

pub(crate) fn fail<T>(status: u16, code: &str, error: impl Into<String>) -> SpaceOutcome<T> {
	Err(SpaceFailure { status, code: code.to_owned(), error: error.into() })
}

pub(crate) fn no_space<T>() -> SpaceOutcome<T> {
	fail(404, "not_found", "No such space")
}
