//! What a linked folder scan leaves out. When the folder holds the learner's Obsidian vault, these
//! are the notes folders godspeed writes in, and the notes it wrote. Their facts come from the
//! lessons, so reading them again would count each idea twice. A note the learner took over or
//! handed to godspeed with `godspeed: keep` is still read. The notes godspeed wrote are left out by
//! their key too, so they stay out when the learner unlinks the vault or picks another one. When it
//! holds the godspeed folder, the app's data or the whole home folder, the folders in `never_read`
//! are left out too.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use gs_base::fsx;
use gs_core::contracts::space::extension_of;
use gs_core::records::settings::resolve_vault;
use gs_core::vault::frontmatter::{Doc, Owner};
use gs_core::vault::note_record::NoteState;
use gs_files::walk::Skip;
use gs_json::Json;

use crate::App;
use crate::app::agent_folder::shortcuts_dir;
use crate::vault::may_be_learners;

/// The skip lists for the linked folder at `root`.
pub(super) fn scan_skip(app: &App, root: &Path) -> Skip {
	let settings = app.stores.settings.read_settings().ok().flatten();
	let mut skip = match resolve_vault(settings.as_ref()).0 {
		Some(vault) => skip_in(root, Path::new(&vault), &app.stores.vault_notes.read()),
		None => Skip::default(),
	};
	skip.dirs.extend(never_read(app).iter().filter_map(|dir| really_under(root, dir)));
	skip
}

/// The folders no scan reads. A shortcut can be a hard link on Windows, and the data folder holds
/// the spaces' own copies: a scan that took either for a new file of the learner's would give it
/// the copied file's entry and delete the copy. Windows' AppData holds the files of other programs.
fn never_read(app: &App) -> [PathBuf; 3] {
	[shortcuts_dir(app), app.paths.data.clone(), app.paths.home.join("AppData")]
}

/// `under` for the places on disk, so a `root` reached through a link, or written in other letter
/// case, still matches. The paths are compared as written when one can't be looked up.
fn really_under(root: &Path, path: &Path) -> Option<String> {
	let real = fsx::real_path(root).zip(fsx::real_path(path));
	real.and_then(|(root, path)| under(&root, &path)).or_else(|| under(root, path))
}

/// `path` as a POSIX-style path under `root`, None when it is not inside it.
fn under(root: &Path, path: &Path) -> Option<String> {
	let rel = path.strip_prefix(root).ok()?;
	let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
	(!parts.is_empty()).then(|| parts.join("/"))
}

/// A note still godspeed's: its file names a topic. A file that is gone is skipped too, since the
/// scan would not find it; one the learner took over reads as theirs.
fn is_godspeeds(file: &Path) -> bool {
	match fsx::read_text(file) {
		Ok(text) => matches!(Doc::parse(&text).owner(), Some(Owner::Topic(_))),
		Err(_) => true,
	}
}

fn skip_in(root: &Path, vault: &Path, record: &Json) -> Skip {
	let mut skip = Skip::default();
	if let Some(folders) = record["folders"].as_obj() {
		skip.dirs.extend(folders.iter().filter_map(|(_, folder)| under(root, &vault.join(folder.as_str()?))));
	}
	for (_, note) in record["notes"].as_obj().into_iter().flatten() {
		let Some(file) = note["path"].as_str().map(|p| vault.join(p)) else { continue };
		let Some(rel) = under(root, &file) else { continue };
		match NoteState::parse(note["state"].str_or_empty()) {
			Some(NoteState::Active) if is_godspeeds(&file) => {
				skip.files.insert(rel);
			}
			Some(NoteState::Active | NoteState::Yours | NoteState::Kept) => {
				skip.keep.insert(rel);
			}
			Some(NoteState::Removed) | None => {}
		}
	}
	skip
}

/// The topic the `godspeed` key of the note `file` names, read again only once `sig` changed.
fn topic_of(app: &App, file: &Path, sig: &str) -> Option<String> {
	if let Some((seen, topic)) = app.spaces.note_topics.lock().get(file)
		&& seen == sig
	{
		return topic.clone();
	}
	// A file that can't be read names no topic: it is added, and the queue shows it as failed.
	let text = fsx::read_text(file).ok()?;
	let topic = match Doc::parse(&text).owner() {
		Some(Owner::Topic(id)) => Some(id),
		Some(Owner::Keep) | None => None,
	};
	app.spaces.note_topics.lock().insert(file.to_owned(), (sig.to_owned(), topic.clone()));
	topic
}

/// The files of the linked folder at `root` that are new to `space` and are notes godspeed wrote,
/// whichever vault is picked now. `files` are the files the walk found, each with its signature. A
/// note the learner took over or handed over is theirs, so it is not among them.
pub(super) fn godspeeds_new_notes(app: &App, root: &Path, space: &Json, skip: &Skip, files: &[(&String, io::Result<String>)]) -> HashSet<String> {
	let listed: HashSet<&str> = space["files"].items().iter().filter(|f| f["origin"].str_or_empty() == "linked").map(|f| f["path"].str_or_empty()).collect();
	let record = app.stores.vault_notes.read();
	let mut notes = HashSet::new();
	for (rel, sig) in files {
		let Ok(sig) = sig else { continue };
		if extension_of(rel) != ".md" || listed.contains(rel.as_str()) || skip.keep.contains(*rel) {
			continue;
		}
		if topic_of(app, &root.join(rel), sig).is_some_and(|topic| !may_be_learners(&record["notes"][topic.as_str()])) {
			notes.insert((*rel).clone());
		}
	}
	notes
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn write(root: &Path, rel: &str, text: &str) {
		let file = root.join(rel);
		std::fs::create_dir_all(file.parent().unwrap()).unwrap();
		fsx::write_text_atomic(&file, text).unwrap();
	}

	fn record() -> Json {
		json!({
			"folders": { "spc_a": "CSE 21" },
			"notes": {
				"tpc_1": { "spaceId": "spc_a", "path": "CSE 21/Sorting.md", "state": "active" },
				"tpc_2": { "spaceId": "spc_a", "path": "CSE 21/Taken.md", "state": "active" },
				"tpc_3": { "spaceId": "spc_a", "path": "Mine.md", "state": "kept" },
				"tpc_4": { "spaceId": "spc_a", "path": "CSE 21/Theirs.md", "state": "yours" },
				"tpc_5": { "spaceId": "spc_a", "path": "CSE 21/Gone.md", "state": "removed" }
			}
		})
	}

	#[test]
	fn the_notes_folder_and_godspeeds_notes_are_skipped_and_kept_notes_are_not() {
		let root = scratch_dir("vault-skip");
		write(&root, "CSE 21/Sorting.md", "---\ngodspeed: tpc_1\n---\nbody");
		write(&root, "CSE 21/Taken.md", "---\nclass: CSE 21\n---\nthe learner took the key out");
		write(&root, "Mine.md", "---\ngodspeed: keep\n---\nmine");
		let skip = skip_in(&root, &root, &record());
		assert_eq!(skip.dirs, ["CSE 21".to_owned()].into());
		assert_eq!(skip.files, ["CSE 21/Sorting.md".to_owned()].into());
		assert!(skip.keep.contains("CSE 21/Taken.md") && skip.keep.contains("Mine.md") && skip.keep.contains("CSE 21/Theirs.md"));
		assert!(!skip.keep.contains("CSE 21/Gone.md"));
	}

	#[test]
	fn a_notes_key_is_read_again_only_after_the_file_changed_and_an_unreadable_file_is_not_hidden() {
		let root = scratch_dir("vault-skip-new");
		let app = test_app(&root);
		let (note, gone) = ("Sorting.md".to_owned(), "Gone.md".to_owned());
		let new_notes = |sig: &str| {
			let files = [(&note, Ok(sig.to_owned())), (&gone, Ok("1:1".to_owned()))];
			godspeeds_new_notes(&app, &root, &Json::Null, &Skip::default(), &files)
		};
		write(&root, &note, "---\ngodspeed: tpc_1\n---\nbody");
		assert_eq!(new_notes("1:1"), HashSet::from([note.clone()]));
		write(&root, &note, "the learner took the key out");
		assert_eq!(new_notes("1:1"), HashSet::from([note.clone()]), "an unchanged file is not read again");
		assert!(new_notes("2:2").is_empty());
	}

	#[cfg(unix)]
	#[test]
	fn godspeeds_own_folders_are_skipped_in_a_home_folder_reached_through_a_link() {
		let root = scratch_dir("scan-skip-link");
		let app = test_app(&root);
		for dir in [shortcuts_dir(&app), root.join("home/AppData")] {
			std::fs::create_dir_all(dir).unwrap();
		}
		let alias = root.join("alias");
		std::os::unix::fs::symlink(root.join("home"), &alias).unwrap();
		assert_eq!(scan_skip(&app, &alias).dirs, ["godspeed/spaces".to_owned(), "AppData".to_owned()].into());
	}

	#[test]
	fn a_vault_outside_the_linked_folder_skips_nothing() {
		let root = scratch_dir("vault-skip-away");
		let skip = skip_in(&root.join("linked"), &root.join("vault"), &record());
		assert!(skip.dirs.is_empty() && skip.files.is_empty() && skip.keep.is_empty());
	}

	#[test]
	fn a_vault_inside_the_linked_folder_gives_paths_from_the_linked_folder() {
		let root = scratch_dir("vault-skip-inside");
		write(&root, "Notes/CSE 21/Sorting.md", "---\ngodspeed: tpc_1\n---\n");
		let skip = skip_in(&root, &root.join("Notes"), &record());
		assert!(skip.dirs.contains("Notes/CSE 21"));
		assert!(skip.files.contains("Notes/CSE 21/Sorting.md"));
	}
}
