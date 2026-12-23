//! The space services: the cross-store work
//! behind every space route, MCP space tool and the linked-folder scanner.
//!
//! spaces.ts is split by job: `lifecycle` (create, edit, delete, move a lesson), `deadlines`,
//! `files` (add, re-kind, retry, move to the Trash), `folder` (link, unlink, scan), `folder_triage`
//! (what a scan's new and gone files come to), `pipeline` (the per-space file queue that turns
//! files into text, facts and search passages), `text_cache` and
//! `kept_pages` (the PDF reader's pages written out as Markdown), `prep_upgrade` (the one-time
//! upgrade of spaces saved as preps) and `old_sheets` (the one-time move of old cheat sheets into
//! space files). Its exports are re-exported here, so callers write `spaces::add_copied_file`.

pub mod citations;
pub mod deadline_requests;
pub mod file_links;
pub mod gaps;
pub mod proposals;
pub mod space_actions;
pub mod space_card;
pub mod space_checks;
pub mod space_search;
pub mod space_shortcuts;
pub mod sync_all;
mod deadlines;
mod files;
mod folder;
mod folder_ops;
mod folder_tree;
mod folder_triage;
mod folder_watch;
mod kept_pages;
mod lifecycle;
mod old_sheets;
mod pipeline;
mod prep_upgrade;
mod state;
mod text_cache;
mod vault_skip;

pub(crate) use deadlines::about_file;
pub use deadlines::{DeadlinesSnapshot, add_space_deadline, deadline_about, deadline_with_space, deadlines_snapshot, remove_space_deadline, update_space_deadline};
pub(crate) use deadlines::list_open_deadlines;
pub use files::{add_copied_file, source_id_for, trash_file, trashed_together};
pub(crate) use files::{AGENT_FILE_READING_REFUSAL, add_file_from_path, add_made_file, set_file_kind, tie_file_to_lesson, write_agent_file};
pub use folder::{link_first_folder, link_folder};
pub(crate) use folder::{stat_sig, unlink_folder};
pub use folder_ops::{move_tree_entry, validate_entry_name};
pub use folder_tree::{tree_file_preview, tree_pdf_page};
pub(crate) use kept_pages::{keep_page, kept_pages_at};
pub use lifecycle::{MovedToFit, add_new_space, delete_space, drop_untouched_spaces, finish_space_deletes, fitting_space, move_chat_to_fitting_space, move_chat_to_new_space, move_chat_to_space, untouched_space_ids, update_space};
pub(crate) use lifecycle::new_space_with;
pub use old_sheets::move_old_sheets;
pub use pipeline::start_space_scanner;
pub(crate) use pipeline::resume_spaces;
pub use prep_upgrade::upgrade_old_preps;
pub(crate) use state::SpacesState;

/// Why a space action was refused: a machine code and the message.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceFailure {
	pub code: String,
	pub error: String,
}

impl SpaceFailure {
	/// An unexpected failure, such as a disk error: it has no code.
	pub fn thrown(error: impl Into<String>) -> SpaceFailure {
		SpaceFailure { code: String::new(), error: error.into() }
	}

	pub fn is_thrown(&self) -> bool {
		self.code.is_empty()
	}
}

pub(crate) type SpaceOutcome<T> = Result<T, SpaceFailure>;

pub(crate) fn fail<T>(code: &str, error: impl Into<String>) -> SpaceOutcome<T> {
	Err(SpaceFailure { code: code.to_owned(), error: error.into() })
}

pub(crate) fn no_space<T>() -> SpaceOutcome<T> {
	fail("not_found", "No such space")
}
