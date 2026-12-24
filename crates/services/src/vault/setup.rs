//! The vault setting and its state for Settings: the folder, who writes "My words", whether
//! Obsidian knows the folder, and whether the folder can be read now.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::fsx;
use gs_core::records::settings::resolve_vault;
use gs_core::spaces::agent_folder::short_folder;
use gs_core::vault::obsidian::vault_paths;
use gs_json::Json;

use super::record::{bare, enter_vault, is_same_folder, set_aside};
use super::waiting::waits_for_space;
use super::write::FOLDER_NOT_READ;
use super::{VaultError, log, maintain, notes_changed, rescan, with_reader};
use crate::App;
use crate::app::vault_settings::set_vault_field;

pub(crate) struct Setting {
	pub path: Option<String>,
	pub words: &'static str,
}

pub(crate) fn setting(app: &App) -> Result<Setting, String> {
	let record = app.stores.settings.read_settings()?;
	let (path, words) = resolve_vault(record.as_ref());
	Ok(Setting { path, words })
}

/// Where Obsidian keeps its list of vaults.
fn obsidian_list(home: &Path) -> PathBuf {
	if cfg!(target_os = "macos") {
		home.join("Library/Application Support/obsidian/obsidian.json")
	} else if cfg!(windows) {
		std::env::var_os("APPDATA").map_or_else(|| home.join("AppData/Roaming"), PathBuf::from).join("obsidian/obsidian.json")
	} else {
		home.join(".config/obsidian/obsidian.json")
	}
}

/// The vaults Obsidian lists, newest first. A missing or unreadable list is an empty one: the
/// learner can still type or pick a folder.
fn listed_vaults(home: &Path) -> Vec<String> {
	fsx::read_text(&obsidian_list(home)).ok().and_then(|text| vault_paths(&text).ok()).unwrap_or_default()
}

/// The folder is a vault Obsidian lists, or holds `.obsidian`: the interface calls it "Obsidian".
fn in_obsidian(listed: &[String], path: &str) -> bool {
	listed.iter().any(|v| bare(v) == bare(path)) || Path::new(path).join(".obsidian").is_dir()
}

/// The path Obsidian has for `folder` inside the notes folder `notes`: from the top of the vault,
/// which may be a folder above `notes`. Outside every vault it is `folder` itself.
pub(super) fn path_in_vault(app: &App, notes: &Path, folder: &str) -> String {
	let listed = listed_vaults(&app.paths.home);
	let top = notes.ancestors().find(|dir| in_obsidian(&listed, &dir.to_string_lossy()));
	let above = top.and_then(|top| notes.strip_prefix(top).ok()).into_iter().flat_map(Path::iter);
	above.map(|part| part.to_string_lossy()).chain([folder.into()]).collect::<Vec<_>>().join("/")
}

/// The learner's notes folder is one Obsidian knows. It only picks a word, so settings that can't
/// be read count as no Obsidian.
pub(crate) fn notes_in_obsidian(app: &App) -> bool {
	setting(app).ok().and_then(|s| s.path).is_some_and(|path| in_obsidian(&listed_vaults(&app.paths.home), &path))
}

/// A folder as Settings names it, `short` and `parent` with the home folder as `~`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultFolder {
	pub path: String,
	pub name: String,
	pub short: String,
	pub parent: String,
}

fn folder_view(path: &str, home: &str) -> VaultFolder {
	let folder = Path::new(path.trim_end_matches(['/', '\\']));
	let name = folder.file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned());
	let parent = folder.parent().map_or_else(String::new, |parent| short_folder(&parent.to_string_lossy(), home));
	VaultFolder { path: path.to_owned(), name, short: short_folder(path, home), parent }
}

/// Whether the notes folder can be used now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultHealth {
	/// No folder is picked.
	None,
	Ok,
	Missing,
	Failed,
}

/// Notes that wait for a folder that is missing or a disk that refused them: why, and their titles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultWaiting {
	pub why: String,
	pub names: Vec<String>,
}

/// What Settings shows of the notes folder. `vaults` are the ones Obsidian lists. `obsidian`: the
/// folder is one of them or holds `.obsidian`. `message` says what went wrong when the state is
/// missing or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultStatus {
	pub folder: Option<VaultFolder>,
	pub words: String,
	pub obsidian: bool,
	pub vaults: Vec<VaultFolder>,
	pub notes: usize,
	pub capped: bool,
	pub state: VaultHealth,
	pub message: Option<String>,
	pub waiting: Option<VaultWaiting>,
}

pub fn vault_status(app: &App) -> Result<VaultStatus, String> {
	let setting = setting(app)?;
	let home = app.paths.home.to_string_lossy().into_owned();
	let listed = listed_vaults(&app.paths.home);
	let vaults = listed.iter().map(|vault| folder_view(vault, &home)).collect();
	let words = setting.words.to_owned();
	let Some(path) = setting.path else {
		return Ok(VaultStatus { folder: None, words, obsidian: false, vaults, notes: 0, capped: false, state: VaultHealth::None, message: None, waiting: None });
	};
	let obsidian = in_obsidian(&listed, &path);
	let (state, message) = match rescan(app) {
		Ok(_) => (VaultHealth::Ok, None),
		Err(err @ VaultError::Missing) => (VaultHealth::Missing, Some(err.message())),
		Err(err) => (VaultHealth::Failed, Some(err.message())),
	};
	let (notes, capped) = with_reader(app, |reader| (reader.len(), reader.capped)).unwrap_or((0, false));
	let waiting = waiting_view(app, state == VaultHealth::Missing, obsidian);
	Ok(VaultStatus { folder: Some(folder_view(&path, &home)), words, obsidian, vaults, notes, capped, state, message, waiting })
}

/// The picked folder is not there now.
pub(super) fn folder_missing(app: &App) -> bool {
	setting(app).ok().and_then(|s| s.path).is_some_and(|path| matches!(Path::new(&path).try_exists(), Ok(false)))
}

/// The note waits because it could not be written: its folder is `missing`, or a write failed. A
/// note that waits without a reason (iCloud has not brought its file yet) is still on its way.
pub(super) fn was_refused(note: &Json, missing: bool) -> bool {
	!note["pending"].is_null() && (missing || note["failure"].truthy())
}

/// The notes that could not be written, for Settings and the notice. One of a closed space is left
/// out: nothing writes it until the space is opened again, so Try again could not help.
fn waiting_view(app: &App, missing: bool, obsidian: bool) -> Option<VaultWaiting> {
	let record = app.stores.vault_notes.read();
	let waiting: Vec<&Json> = record["notes"].as_obj().into_iter().flatten().map(|(_, note)| note).filter(|note| was_refused(note, missing) && !waits_for_space(app, &note["pending"])).collect();
	let missing_line = if obsidian { "Can't find this vault." } else { "Can't find this folder." };
	let why = if missing { Some(missing_line) } else { waiting.iter().find_map(|note| note["failure"].as_str()) };
	let names: Vec<String> = waiting.iter().filter_map(|note| note["title"].as_str()).map(str::to_owned).collect();
	why.filter(|_| !names.is_empty()).map(|why| VaultWaiting { why: why.to_owned(), names })
}

/// Changes the vault setting one field at a time: `path` (a folder, or null to unlink) and
/// `words`. Answers the new state.
pub fn change_vault(app: &Arc<App>, body: &Json) -> Result<VaultStatus, String> {
	let fields = body.as_obj().ok_or("Send an object with path or words.")?;
	if fields.is_empty() || fields.keys().any(|key| key != "path" && key != "words") {
		return Err("Send path, words or both.".to_owned());
	}
	// A note being written ends in the folder it began in, before the record is settled for this one.
	let writing = app.vault.writing.lock();
	let before = setting(app)?.path;
	for (key, value) in fields.iter() {
		if let Some(folder) = value.as_str().filter(|_| key == "path")
			&& !Path::new(folder).is_dir()
		{
			return Err("That folder does not exist.".to_owned());
		}
		if let Some(Err(why)) = value.as_str().filter(|_| key == "path").map(std::fs::read_dir) {
			log("picked folder not read", &why.to_string());
			return Err(FOLDER_NOT_READ.to_owned());
		}
		set_vault_field(app, key, value.clone())?;
	}
	if let Some(path) = fields.get("path") {
		super::clear_reader(app);
		let settled = match (before.as_deref(), path.as_str()) {
			(Some(left), Some(folder)) if is_same_folder(left, folder) => Ok(()),
			(left, Some(folder)) => with_reader(app, |reader| app.stores.vault_notes.update(|rec| enter_vault(rec, left, folder, reader, &app.stores.spaces))).map_err(|err| err.message()).flatten(),
			(Some(left), None) => app.stores.vault_notes.update(|rec| {
				set_aside(rec, left);
				Ok(())
			}),
			(None, None) => Ok(()),
		};
		if let Err(why) = settled {
			log("notes of the old folder not settled", &why);
		}
	}
	drop(writing);
	notes_changed(app);
	vault_status(app)
}

/// "Try again" after a missing or failed vault: rereads it and writes the notes that waited.
pub fn retry_vault(app: &App) -> Result<VaultStatus, String> {
	maintain::minute_check(app);
	vault_status(app)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn the_list_is_read_from_obsidians_own_file_and_a_bad_one_is_empty() {
		let root = scratch_dir("vault-list");
		let list = obsidian_list(&root.join("home"));
		std::fs::create_dir_all(list.parent().unwrap()).unwrap();
		assert!(listed_vaults(&root.join("home")).is_empty());
		fsx::write_text_atomic(&list, r#"{"vaults":{"a":{"path":"/Users/me/Notes","ts":2},"b":{"path":"/Users/me/Old","ts":1}}}"#).unwrap();
		assert_eq!(listed_vaults(&root.join("home")), ["/Users/me/Notes", "/Users/me/Old"]);
		fsx::write_text_atomic(&list, "not json").unwrap();
		assert!(listed_vaults(&root.join("home")).is_empty());
	}

	#[test]
	fn status_follows_the_setting_and_the_folder() {
		let root = scratch_dir("vault-status");
		let app = test_app(&root);
		assert_eq!(vault_status(&app).unwrap().state, VaultHealth::None);
		let vault = root.join("Notes");
		std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
		fsx::write_text_atomic(&vault.join("A.md"), "alpha").unwrap();
		let status = change_vault(&app, &json!({ "path": vault.to_string_lossy() })).unwrap();
		assert_eq!((status.state, status.notes, status.obsidian, status.words.as_str()), (VaultHealth::Ok, 1, true, "teacher"));
		let folder = status.folder.unwrap();
		assert_eq!(folder.name, "Notes");
		assert_eq!(folder.parent, root.to_string_lossy(), "a folder outside the home folder keeps its full parent");
		let status = change_vault(&app, &json!({ "words": "mine" })).unwrap();
		assert_eq!(status.words, "mine");
		assert_eq!(status.folder.map(|f| f.path), Some(vault.to_string_lossy().into_owned()), "one field at a time");
		std::fs::remove_dir_all(&vault).unwrap();
		let status = vault_status(&app).unwrap();
		assert_eq!(status.state, VaultHealth::Missing);
		assert!(status.message.is_some());
		let status = change_vault(&app, &json!({ "path": null })).unwrap();
		assert_eq!((status.state, status.folder), (VaultHealth::None, None));
	}

	#[test]
	fn a_folder_whose_name_ends_in_a_space_can_be_picked() {
		let root = scratch_dir("vault-space-at-end");
		let app = test_app(&root);
		let vault = root.join("Notes ");
		std::fs::create_dir_all(&vault).unwrap();
		let status = change_vault(&app, &json!({ "path": vault.to_string_lossy() })).unwrap();
		assert_eq!((status.state, status.folder.map(|f| f.path)), (VaultHealth::Ok, Some(vault.to_string_lossy().into_owned())));
		assert!(change_vault(&app, &json!({ "path": "  " })).is_err(), "a path of spaces names no folder");
	}

	#[test]
	fn only_a_note_that_could_not_be_written_is_told() {
		let root = scratch_dir("vault-waiting");
		let app = test_app(&root);
		app.stores
			.vault_notes
			.update(|record| {
				let notes = record.get_mut("notes").and_then(Json::as_obj_mut).unwrap();
				notes.insert("t1", json!({ "title": "Limits", "pending": { "text": "x" }, "failure": "The disk is full." }));
				notes.insert("t2", json!({ "title": "Series", "pending": { "text": "x" } }));
				notes.insert("t3", json!({ "title": "Sets" }));
				Ok(())
			})
			.unwrap();
		let told = |missing| waiting_view(&app, missing, true).map(|waiting| (waiting.why, waiting.names.join(", ")));
		assert_eq!(told(false), Some(("The disk is full.".to_owned(), "Limits".to_owned())));
		assert_eq!(told(true), Some(("Can't find this vault.".to_owned(), "Limits, Series".to_owned())));
	}

	#[test]
	fn a_folder_that_is_not_there_or_a_stray_field_is_refused() {
		let root = scratch_dir("vault-change-refused");
		let app = test_app(&root);
		assert_eq!(change_vault(&app, &json!({ "path": root.join("nope").to_string_lossy() })).unwrap_err(), "That folder does not exist.");
		assert!(change_vault(&app, &json!({ "color": "red" })).is_err());
		assert!(change_vault(&app, &json!({})).is_err());
		assert!(change_vault(&app, &json!({ "words": "nobody" })).is_err());
		assert_eq!(vault_status(&app).unwrap().state, VaultHealth::None);
	}
}
