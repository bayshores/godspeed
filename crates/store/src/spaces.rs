//! ```text
//! <data>/spaces/<id>/space.json   the space record (class.json before the rename; read until
//!                                 the next write)
//! <data>/spaces/<id>/files/       copied space files (the app's own copies)
//! <data>/spaces/<id>/graph/       the space's own graph
//! ```
//!
//! A record is a `Json` object; reading checks it field by field (`gs_core::spaces::space_record`),
//! pure record changes live in `gs_core::spaces::space_mutations`, and every write stamps the
//! current version.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};

use gs_base::config::Paths;
use gs_base::events::{EventKind, Events};
use gs_base::locks::{LockKey, Locks};
use gs_base::{clock, fsx, ids, time};
use gs_core::contracts::space::{CURRENT_SPACE_VERSION, SpaceDeadlineError, is_space_color, is_space_id, next_space_color};
use gs_core::records::newer_first;
use gs_core::spaces::problem_list::ListOwner;
use gs_core::spaces::space_mutations::{
	apply_add_deadline, apply_close_work, apply_remove_deadline, apply_restore_deadline, apply_save_files, apply_save_problems, apply_space_patch, apply_update_deadline, new_space_record,
};
use gs_core::spaces::space_record::{fits_into, newer_version, prune_removed_files, read_space_record, summarize};
use gs_json::{Json, json, parse};
use parking_lot::Mutex;

use crate::app_file::write_stamped;
use crate::file_cache::{CacheLookup, FileCache};

/// Why a space change was refused: a deadline that is wrong or missing, or anything else
/// (an unknown space, a disk error).
#[derive(Debug, Clone, PartialEq)]
pub enum SpaceError {
	Deadline(SpaceDeadlineError),
	Other(String),
}

impl fmt::Display for SpaceError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			SpaceError::Deadline(e) => f.write_str(&e.message),
			SpaceError::Other(message) => f.write_str(message),
		}
	}
}

impl From<SpaceDeadlineError> for SpaceError {
	fn from(e: SpaceDeadlineError) -> SpaceError {
		SpaceError::Deadline(e)
	}
}

impl From<String> for SpaceError {
	fn from(message: String) -> SpaceError {
		SpaceError::Other(message)
	}
}

/// Spaces were kept in data/classes before the rename. The folder moves in one step, or, when
/// data/spaces is already there (a move that failed, or a space made first), entry by entry. An
/// entry both folders have stays where it is, so nothing is overwritten.
fn adopt_old_folder(old: &Path, spaces: &Path) {
	if !old.exists() {
		return;
	}
	if !spaces.exists() {
		if let Err(err) = std::fs::rename(old, spaces) {
			eprintln!("[spaces] moving data/classes to data/spaces failed: {}", fsx::node_error_message(&err, "rename", old));
		}
		return;
	}
	let mut names: Vec<std::ffi::OsString> = match std::fs::read_dir(old) {
		Ok(entries) => entries.filter_map(|e| Some(e.ok()?.file_name())).collect(),
		Err(err) => {
			eprintln!("[spaces] moving data/classes to data/spaces failed: {}", fsx::node_error_message(&err, "scandir", old));
			return;
		}
	};
	names.sort();
	let mut stayed = 0;
	for name in names {
		let (from, to) = (old.join(&name), spaces.join(&name));
		let moved = if std::fs::symlink_metadata(&to).is_err() {
			std::fs::rename(&from, &to).is_ok()
		// Finder's file on both sides would keep data/classes for good.
		} else if name == ".DS_Store" && std::fs::symlink_metadata(&from).is_ok_and(|st| st.is_file()) {
			std::fs::remove_file(&from).is_ok()
		} else {
			false
		};
		if !moved {
			stayed += 1;
		}
	}
	if stayed > 0 {
		eprintln!("[spaces] {stayed} entries stayed in data/classes: data/spaces has the same names or they could not move");
	} else if let Err(err) = std::fs::remove_dir(old) {
		eprintln!("[spaces] moving data/classes to data/spaces failed: {}", fsx::node_error_message(&err, "rmdir", old));
	}
}

/// The start of the name a deleted space's folder has until it is removed. `is_space_id` refuses it.
const DELETED_PREFIX: &str = "deleted-";

pub struct SpaceStore {
	root: PathBuf,
	/// data/classes, moved over once, before the store first reads (`adopt_old_folder`).
	old_root: PathBuf,
	adopted: Once,
	events: Events,
	locks: Locks,
	/// Held while a color is picked and saved, so each pick sees the colors saved before it, as
	/// in Node's one thread. Taken last: nothing else is locked under it.
	coloring: Mutex<()>,
	/// Validated, already-colored space records keyed by id while `space.json` is unchanged.
	cache: FileCache<String, Arc<Json>>,
}

impl SpaceStore {
	pub fn new(paths: &Paths, events: &Events, locks: &Locks) -> SpaceStore {
		SpaceStore {
			root: paths.spaces.clone(),
			old_root: paths.data.join("classes"),
			adopted: Once::new(),
			events: events.clone(),
			locks: locks.clone(),
			coloring: Mutex::new(()),
			cache: FileCache::new(),
		}
	}

	/// The spaces folder. Before the first read, data/classes is moved over.
	pub(crate) fn root(&self) -> &Path {
		self.adopted.call_once(|| adopt_old_folder(&self.old_root, &self.root));
		&self.root
	}

	fn space_dir(&self, id: &str) -> Result<PathBuf, String> {
		if !is_space_id(id) {
			return Err(format!("Invalid space id: {id}"));
		}
		Ok(self.root().join(id))
	}

	fn record_file(&self, id: &str) -> Result<PathBuf, String> {
		Ok(self.space_dir(id)?.join("space.json"))
	}

	/// The record under the name it had before spaces were called spaces.
	fn old_record_file(&self, id: &str) -> Result<PathBuf, String> {
		Ok(self.space_dir(id)?.join("class.json"))
	}

	/// Which record file currently exists on disk (`space.json`, else legacy `class.json`).
	pub fn existing_record_file(&self, id: &str) -> Option<PathBuf> {
		let file = self.record_file(id).ok()?;
		if file.is_file() {
			return Some(file);
		}
		let old = self.old_record_file(id).ok()?;
		old.is_file().then_some(old)
	}

	fn read_record_text(&self, id: &str) -> Option<String> {
		let (file, old) = (self.record_file(id).ok()?, self.old_record_file(id).ok()?);
		fsx::read_text(&file).or_else(|_| fsx::read_text(&old)).ok()
	}

	/// The space's own folder for copied files.
	pub fn files_dir(&self, id: &str) -> Result<PathBuf, String> {
		Ok(self.space_dir(id)?.join("files"))
	}

	/// The space's own graph folder.
	pub fn graph_dir(&self, id: &str) -> Result<PathBuf, String> {
		Ok(self.space_dir(id)?.join("graph"))
	}

	fn changed(&self) {
		self.events.emit(EventKind::SpacesChanged, json!({}));
	}

	/// Every write stamps the current version and goes through a temp file and a rename, so a torn
	/// write never replaces the record.
	fn write_space(&self, record: &Json) -> Result<(), String> {
		let id = record["id"].str_or_empty();
		let file = self.record_file(id)?;
		let old = self.old_record_file(id)?;
		self.cache.invalidate_after(id, || {
			write_stamped(&file, record, CURRENT_SPACE_VERSION)?;
			fsx::remove_if_present(&old, "rm")
		})
	}

	/// Locks, loads, mutates, and persists one space record. Announces `SpacesChanged` when `emit`
	/// is true and `change` marks the record dirty.
	fn mutate_space<T, E>(&self, id: &str, emit: bool, change: impl FnOnce(&mut Json) -> Result<(bool, T), E>) -> Result<T, E>
	where
		E: From<String>,
	{
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let (dirty, out) = change(&mut record)?;
		if dirty {
			self.write_space(&record)?;
			if emit {
				self.changed();
			}
		}
		Ok(out)
	}

	/// The colors the other spaces wear, reading cached records when warm.
	fn colors_beside(&self, id: &str) -> Vec<i64> {
		let Ok(entries) = std::fs::read_dir(self.root()) else { return Vec::new() };
		entries
			.filter_map(|e| e.ok()?.file_name().into_string().ok())
			.filter(|name| name != id && is_space_id(name))
			.filter_map(|name| {
				let file = self.existing_record_file(&name)?;
				match self.cache.lookup(&name, &file) {
					CacheLookup::Hit(hit) => is_space_color(&hit["color"]).then(|| hit["color"].as_f64().unwrap_or(0.0) as i64),
					CacheLookup::Missing => None,
					CacheLookup::Miss(_) => {
						let other = parse(&self.read_record_text(&name)?).ok()?;
						is_space_color(&other["color"]).then(|| other["color"].as_f64().unwrap_or(0.0) as i64)
					}
				}
			})
			.collect()
	}

	/// The record as stored, and whether it already had a color.
	fn read_space(&self, id: &str) -> Option<(Json, bool)> {
		let parsed = match parse(&self.read_record_text(id)?) {
			Ok(parsed) => parsed,
			Err(_) => {
				eprintln!("[space {id}] its record is not valid JSON; skipping the space");
				return None;
			}
		};
		// A newer record reads as absent, so a later write never rewrites what this build doesn't
		// understand.
		if let Some(version) = newer_version(&parsed) {
			eprintln!("[space {id}] record stamped with schema version {} > {CURRENT_SPACE_VERSION} — refusing to read it", gs_json::js_number(version));
			return None;
		}
		let record = read_space_record(&parsed, clock::now_ms(), || next_space_color(&self.colors_beside(id)))?;
		Some((record, is_space_color(&parsed["color"])))
	}

	/// The full record, or None (unknown id, corrupt, or written by a newer build).
	pub fn get_space(&self, id: &str) -> Option<Json> {
		let Some(file) = self.existing_record_file(id) else {
			self.cache.remove(id);
			return None;
		};
		let stamp = match self.cache.lookup(id, &file) {
			CacheLookup::Hit(hit) => return Some(prune_removed_files(&hit, clock::now_ms())),
			CacheLookup::Missing => return None,
			CacheLookup::Miss(stamp) => stamp,
		};
		let (record, colored) = self.read_space(id)?;
		if colored {
			self.cache.put_stamp(id.to_owned(), stamp, Arc::new(record.clone()));
			return Some(record);
		}
		// A space from before colors keeps the one it is given here. Read again under the lock, so
		// a change saved meanwhile is not written over. The caller may hold a lesson's lock, which
		// comes after the space's: while another thread holds the space's, a later read saves it.
		let Some(_guard) = self.locks.try_lock(LockKey::Space(id)) else { return Some(record) };
		let _coloring = self.coloring.lock();
		let (mut record, colored) = self.read_space(id)?;
		if !colored {
			if let Err(err) = self.write_space(&record) {
				eprintln!("[space {id}] saving its new color failed: {err}");
			} else if let Some(obj) = record.as_obj_mut() {
				obj.insert("version", CURRENT_SPACE_VERSION);
			}
		}
		Some(record)
	}

	fn require_space(&self, id: &str) -> Result<Json, String> {
		self.get_space(id).ok_or_else(|| format!("Space not found: {id}"))
	}

	/// A new space from `init`: `name`, and optionally `description`, `signature`, `icon` and a
	/// cleaned `path`. It takes the color the fewest other spaces wear.
	pub fn create_space(&self, init: &Json) -> Result<Json, String> {
		let id = ids::timed("spc");
		let coloring = self.coloring.lock();
		let color = next_space_color(&self.colors_beside(&id));
		let mut record = new_space_record(&id, init, color, &time::iso_now());
		self.write_space(&record)?;
		drop(coloring);
		self.changed();
		if let Some(obj) = record.as_obj_mut() {
			obj.insert("version", CURRENT_SPACE_VERSION);
		}
		Ok(record)
	}

	/// Every space's full record (closed ones included), most recently updated first.
	pub fn list_space_records(&self) -> Vec<Json> {
		let Ok(entries) = std::fs::read_dir(self.root()) else {
			self.cache.retain_keys(|_| false);
			return Vec::new();
		};
		let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| is_space_id(n)).collect();
		names.sort();
		let present: HashSet<&String> = names.iter().collect();
		self.cache.retain_keys(|cached| present.contains(cached));
		let mut records: Vec<Json> = names.iter().filter_map(|name| self.get_space(name)).collect();
		records.sort_by(newer_first);
		records
	}

	/// Every space (closed ones included), most recently updated first. A new space's line holds
	/// `fits`, the space its chat is offered a move to, only while that offer stands (`fits_into`).
	pub fn list_spaces(&self) -> Vec<Json> {
		let now = clock::now_ms();
		let records = self.list_space_records();
		let lines = records.iter().map(|record| {
			let mut line = summarize(record, now);
			let fits = record["fits"].as_str().filter(|id| records.iter().any(|other| other["id"].as_str() == Some(id) && fits_into(other, record)));
			if let (Some(obj), Some(fits)) = (line.as_obj_mut(), fits) {
				obj.insert("fits", fits);
			}
			line
		});
		lines.collect()
	}

	/// Merges a patch (`name`, `description`, `closed`, `rules`, `addRules`, `removeRules`, `replies`,
	/// `linkedFolder`, `signature`, `icon`, `color`, `tint`, `note`, a cleaned `path`; `null` unlinks
	/// the folder, clears the signature and takes the free color away) and bumps `updatedAt`. Err for
	/// a bad `tint` or `replies`, or for too many rules.
	pub fn update_space(&self, id: &str, patch: &Json) -> Result<Json, String> {
		self.mutate_space(id, true, |record| {
			apply_space_patch(record, patch, &time::iso_now())?;
			Ok((true, record.clone()))
		})
	}

	/// Writes `change(record)` over the record, quietly: the one-time upgrade of an old prep.
	pub fn rewrite_space(&self, id: &str, change: impl FnOnce(&Json) -> Json) -> Result<Json, String> {
		self.mutate_space(id, false, |record| {
			*record = change(record);
			Ok((true, record.clone()))
		})
	}

	/// Replaces the whole file list (the file pipeline's write), adds `removed` to the removed
	/// files and moves the teacher's round of work along. Quiet: no `updatedAt` bump, no event.
	pub fn save_files(&self, id: &str, files: Vec<Json>, removed: &[Json]) -> Result<Json, String> {
		self.mutate_space(id, false, |record| {
			apply_save_files(record, files, removed, &time::iso_now())?;
			Ok((true, record.clone()))
		})
	}

	/// Forgets the last round of work once it has ended (Close). False when the space is unknown or
	/// a round is still open.
	pub fn close_work(&self, id: &str) -> Result<bool, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let Some(mut record) = self.get_space(id) else { return Ok(false) };
		if !apply_close_work(&mut record) {
			return Ok(false);
		}
		self.write_space(&record)?;
		self.changed();
		Ok(true)
	}

	/// Adds a deadline (not done yet). `init` has `kind`, `name`, `date`, and optionally `time`,
	/// `fileIds`, `leftOutIds`, `source`, `assignmentFileId` and `aboutFileId`. With `id` the
	/// space's waiting deadline (an old prep with no day) becomes it: it keeps that id, so the
	/// prep's mocks belong to it, and the waiting deadline's files unless `init` names others.
	pub fn add_deadline(&self, id: &str, init: &Json) -> Result<Json, SpaceError> {
		self.mutate_space(id, true, |record| {
			let deadline = apply_add_deadline(record, init, ids::uuid_hex("ddl", 12), &time::iso_now())?;
			Ok((true, deadline))
		})
	}

	/// Changes one deadline; `time`, `source`, `assignmentFileId` and `aboutFileId` set to `null`
	/// are cleared, `done: true` stamps `doneAt` and `done: false` removes it. `addFileIds`,
	/// `removeFileIds` and `addLeftOutIds` change only the files they name.
	pub fn update_deadline(&self, id: &str, deadline_id: &str, patch: &Json) -> Result<Json, SpaceError> {
		self.mutate_space(id, true, |record| {
			let next = apply_update_deadline(record, deadline_id, patch, &time::iso_now())?;
			Ok((true, next))
		})
	}

	/// Saves a problem list (checked first) where `problems_of` reads it: a deadline's on its
	/// assignment file, or on the deadline when it has none; a file's on the file.
	pub fn save_problems(&self, id: &str, owner: ListOwner, problems: &Json) -> Result<(), SpaceError> {
		self.mutate_space(id, true, |record| {
			if !apply_save_problems(record, owner, problems, &time::iso_now())? {
				return Err(match owner {
					ListOwner::Deadline(deadline_id) => SpaceError::Deadline(SpaceDeadlineError {
						code: "deadline_not_found",
						message: format!("No deadline \"{deadline_id}\" in this space"),
					}),
					ListOwner::File(file_id) => SpaceError::Other(format!("No file \"{file_id}\" in this space")),
				});
			}
			Ok((true, ()))
		})
	}

	/// False when the space has no such deadline.
	pub fn remove_deadline(&self, id: &str, deadline_id: &str) -> Result<bool, String> {
		self.mutate_space(id, true, |record| {
			let removed = apply_remove_deadline(record, deadline_id, &time::iso_now());
			Ok((removed, removed))
		})
	}

	/// Puts a deadline back as it was, only while it still equals `now`: `back` replaces it, or
	/// None removes it. `list_on` is the file that took its own problem list meanwhile, which gives
	/// it back. `waiting` is the `waitingDeadline` that a removed one came from, which returns in the
	/// same save. False when it changed since or is gone.
	pub fn restore_deadline(&self, id: &str, deadline_id: &str, now: &Json, back: Option<&Json>, list_on: Option<&str>, waiting: Option<&Json>) -> Result<bool, String> {
		self.mutate_space(id, true, |record| {
			let restored = apply_restore_deadline(record, deadline_id, now, back, list_on, waiting, &time::iso_now());
			Ok((restored, restored))
		})
	}

	/// Deletes the space folder entirely (record, copied files, graph). False when unknown. On an
	/// error the space is whole. For a space that holds no chats: one that does is set aside, then
	/// its chats go, then its folder.
	pub fn delete_space(&self, id: &str) -> Result<bool, String> {
		let deleted = self.set_space_aside(id)?;
		if deleted {
			self.remove_set_aside(id);
		}
		Ok(deleted)
	}

	/// The step that deletes a space: its folder is renamed at once, before anything in it goes, so
	/// on an error the space is whole. False when unknown.
	pub fn set_space_aside(&self, id: &str) -> Result<bool, String> {
		let dir = self.space_dir(id)?;
		let _guard = self.locks.lock(LockKey::Space(id));
		// A graph write in flight finishes first: it would make the folder again once it is renamed.
		let _graph = self.locks.lock(LockKey::Graph(Some(id)));
		if !dir.exists() {
			return Ok(false);
		}
		self.remove_set_aside(id);
		self.cache.invalidate_after(id, || fsx::rename_over(&dir, &self.set_aside_folder(id)).map_err(|e| fsx::node_error_message(&e, "rename", &dir)))?;
		self.changed();
		Ok(true)
	}

	fn set_aside_folder(&self, id: &str) -> PathBuf {
		self.root().join(format!("{DELETED_PREFIX}{id}"))
	}

	/// Removes the folder of a space set aside.
	pub fn remove_set_aside(&self, id: &str) {
		fsx::remove_leftover(&self.set_aside_folder(id));
	}

	/// The spaces whose delete is not finished: their folder is still set aside, because the app
	/// ended or a file in it was held open. A space whose record is there again (a backup put back)
	/// is not deleted, so only its old folder goes.
	pub fn unfinished_deletes(&self) -> Vec<String> {
		// Before the first space there is no folder to read.
		let Ok(entries) = std::fs::read_dir(self.root()) else { return Vec::new() };
		let mut ids: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().to_string_lossy().strip_prefix(DELETED_PREFIX).filter(|id| is_space_id(id)).map(str::to_owned)).collect();
		ids.retain(|id| {
			let back = self.existing_record_file(id).is_some();
			if back {
				self.remove_set_aside(id);
			}
			!back
		});
		ids
	}
}

#[cfg(test)]
#[path = "spaces_tests.rs"]
mod tests;
