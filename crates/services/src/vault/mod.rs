//! Vault notes: godspeed writes one Obsidian-style note per idea into the learner's vault and
//! reads the vault for the teacher's search. The vault folder is the learner's own, so every
//! write goes through `write` and every read through the reader here.

mod index;
mod lesson_tool;
mod maintain;
mod notes_list;
mod pass;
mod record;
mod request;
mod search;
mod setup;
mod source;
#[cfg(test)]
pub(crate) mod test_support;
mod topic_data;
mod unwritten;
mod waiting;
mod whereabouts;
mod write;

use std::io;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::App;
use index::VaultReader;

pub(crate) use lesson_tool::{has_notes, lesson_vault_tool};
pub use maintain::{minute_check, refresh_keys_again};
pub use notes_list::space_vault_notes;
pub use pass::{lesson_left, lesson_vault_notes, queue_lesson, send_waiting, take_block};
pub(crate) use pass::chat_left;
pub(crate) use pass::{PassState, catch_up};
pub(crate) use record::may_be_learners;
pub(crate) use search::search_vault;
pub use setup::{VaultFolder, VaultHealth, VaultStatus, VaultWaiting, change_vault, retry_vault, vault_status};
pub(crate) use setup::notes_in_obsidian;
pub(crate) use write::write_vault_note;

pub(crate) const NO_VAULT: &str = "No vault picked. The learner picks one in Settings.";

#[derive(Default)]
struct ReaderSlot {
	generation: u64,
	snapshot: Option<Arc<VaultReader>>,
}

/// The vault's reader, opened on first use and again when the learner picks another folder.
#[derive(Default)]
pub struct VaultState {
	/// Current immutable vault snapshot; locked only to clone, swap or clear the `Arc`.
	reader: Mutex<ReaderSlot>,
	/// Serializes disk walks and single-note rereads without blocking snapshot readers.
	scanning: Mutex<()>,
	/// Held from reading a topic's waiting request to saving the note's record, so a request sent
	/// at the same moment is not lost, and while another vault is picked or the minute check follows
	/// the files, so no note is half in each.
	writing: Mutex<()>,
	pass: PassState,
}

/// Why the vault cannot be used now.
#[derive(Debug, PartialEq)]
pub(crate) enum VaultError {
	NoVault,
	/// The folder is not there (an unplugged drive, a folder the learner moved).
	Missing,
	Failed(String),
}

impl VaultError {
	fn of(err: &io::Error) -> VaultError {
		match err.kind() {
			io::ErrorKind::NotFound => VaultError::Missing,
			_ => VaultError::Failed(gs_base::fsx::error_code(err).map_or_else(|| err.to_string(), |code| format!("{code} ({err})"))),
		}
	}

	pub fn message(&self) -> String {
		match self {
			VaultError::NoVault => NO_VAULT.to_owned(),
			VaultError::Missing => "The vault folder is missing. Check that its drive is connected, or pick the vault again in Settings.".to_owned(),
			VaultError::Failed(why) => format!("The vault cannot be read: {why}"),
		}
	}
}

/// Drops the cached reader when the learner changes or unlinks the vault folder.
fn clear_reader(app: &App) {
	let mut slot = app.vault.reader.lock();
	slot.generation = slot.generation.wrapping_add(1);
	slot.snapshot = None;
}

/// Runs `read` on an immutable snapshot of the vault Settings names, opening it first when not
/// open. Reads never hold the vault or scanning mutex across search or indexing work.
fn with_reader<T>(app: &App, read: impl FnOnce(&VaultReader) -> T) -> Result<T, VaultError> {
	let setting = setup::setting(app).map_err(VaultError::Failed)?;
	let root = setting.path.ok_or(VaultError::NoVault)?;
	let root_path = Path::new(&root);
	let snap = if let Some(snap) = app.vault.reader.lock().snapshot.as_ref().filter(|r| r.root() == root_path).cloned() {
		snap
	} else {
		let _scan = app.vault.scanning.lock();
		let (generation, existing) = {
			let slot = app.vault.reader.lock();
			(slot.generation, slot.snapshot.as_ref().filter(|r| r.root() == root_path).cloned())
		};
		match existing {
			Some(snap) => snap,
			None => {
				let opened = Arc::new(VaultReader::open(root_path, &app.paths.home).map_err(|err| VaultError::of(&err))?);
				let mut slot = app.vault.reader.lock();
				if slot.generation == generation {
					slot.snapshot = Some(Arc::clone(&opened));
				}
				opened
			}
		}
	};
	Ok(read(&snap))
}

/// Walks the vault off the reader lock and swaps in a new snapshot when anything changed.
/// `Ok(true)` when the snapshot was opened or updated.
fn rescan(app: &App) -> Result<bool, VaultError> {
	let setting = setup::setting(app).map_err(VaultError::Failed)?;
	let root = setting.path.ok_or(VaultError::NoVault)?;
	let root_path = Path::new(&root);
	let _scan = app.vault.scanning.lock();
	let (generation, existing) = {
		let slot = app.vault.reader.lock();
		(slot.generation, slot.snapshot.as_ref().filter(|r| r.root() == root_path).cloned())
	};
	let (changed, next) = match existing {
		Some(current) => match current.rescan_snapshot().map_err(|err| VaultError::of(&err))? {
			Some(updated) => (true, Some(Arc::new(updated))),
			None => (false, None),
		},
		None => (true, Some(Arc::new(VaultReader::open(root_path, &app.paths.home).map_err(|err| VaultError::of(&err))?))),
	};
	if let Some(next) = next {
		let mut slot = app.vault.reader.lock();
		if slot.generation == generation {
			slot.snapshot = Some(next);
		}
	}
	Ok(changed)
}

/// Rereads one note off the reader lock and swaps the updated snapshot in.
fn reread(app: &App, rel: &str) -> Result<(), VaultError> {
	let setting = setup::setting(app).map_err(VaultError::Failed)?;
	let root = setting.path.ok_or(VaultError::NoVault)?;
	let root_path = Path::new(&root);
	let _scan = app.vault.scanning.lock();
	let (generation, existing) = {
		let slot = app.vault.reader.lock();
		(slot.generation, slot.snapshot.as_ref().filter(|r| r.root() == root_path).cloned())
	};
	let next = match existing {
		Some(current) => Arc::new(current.reread_snapshot(rel)),
		None => Arc::new(VaultReader::open(root_path, &app.paths.home).map_err(|err| VaultError::of(&err))?),
	};
	let mut slot = app.vault.reader.lock();
	if slot.generation == generation {
		slot.snapshot = Some(next);
	}
	Ok(())
}

fn log(what: &str, err: &str) {
	eprintln!("[vault] {what}: {err}");
}

pub(crate) fn notes_changed(app: &App) {
	app.events.emit(gs_base::events::EventKind::VaultNotesChanged, gs_json::json!({}));
}

#[cfg(test)]
mod tests {
	use super::test_support::Fixture;
	use super::*;

	#[test]
	fn reads_use_cached_snapshot_without_waiting_on_scanning_lock() {
		let fx = Fixture::new(&[]);
		fx.write("Mine/Alpha.md", "pigeonhole principle");
		// Even on cold open, `with_reader` drops `scanning` before running the caller's read closure.
		clear_reader(&fx.app);
		let unlocked_on_cold = with_reader(&fx.app, |r| {
			assert!(fx.app.vault.scanning.try_lock().is_some(), "scanning lock must be released before read runs");
			r.search("pigeonhole", 5).len()
		})
		.unwrap();
		assert_eq!(unlocked_on_cold, 1);
		// Hold the scanning lock as a background rescan would; snapshot reads must not block.
		let _held = fx.app.vault.scanning.lock();
		let count = with_reader(&fx.app, |r| r.search("pigeonhole", 5).len()).unwrap();
		assert_eq!(count, 1);
	}

	#[test]
	fn notes_in_a_folder_named_library_are_searched_but_not_the_home_folders_own() {
		let fx = Fixture::new(&[]);
		fx.write("Library/Reading.md", "pigeonhole principle");
		rescan(&fx.app).unwrap();
		assert_eq!(with_reader(&fx.app, |r| r.search("pigeonhole", 5).len()), Ok(1));
		let home = &fx.app.paths.home;
		std::fs::create_dir_all(home.join("Library")).unwrap();
		gs_base::fsx::write_atomic(&home.join("Library/Cache.md"), b"pigeonhole principle", None).unwrap();
		setup::change_vault(&fx.app, &gs_json::json!({ "path": home.to_string_lossy() })).unwrap();
		assert_eq!(with_reader(&fx.app, |r| r.search("pigeonhole", 5).len()), Ok(0));
	}
}
