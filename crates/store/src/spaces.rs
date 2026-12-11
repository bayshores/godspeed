//! ```text
//! <data>/spaces/<id>/space.json   the space record (class.json before the rename; read until
//!                                 the next write)
//! <data>/spaces/<id>/files/       copied space files (the app's own copies)
//! <data>/spaces/<id>/graph/       the space's own graph
//! ```
//!
//! A record is a `Json` object; reading checks it field by field (`gs_core::spaces::space_record`)
//! and every write stamps the current version.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};

use gs_base::config::Paths;
use gs_base::events::{EventKind, Events};
use gs_base::locks::{LockKey, Locks};
use gs_base::{clock, fsx, ids, time};
use gs_core::spaces::new_files::is_recent_change;
use gs_core::spaces::problem_list::{ListOwner, hand_list_to_file, with_problem_list};
use gs_core::spaces::space_deadlines::{changed_deadline, checked_problems, file_ids_of, new_deadline};
use gs_core::contracts::space::{CURRENT_SPACE_VERSION, SpaceDeadlineError, clean_space_tint, compare_deadlines, is_space_color, is_space_id, nearest_space_color, next_space_color};
use gs_core::spaces::space_record::{clean_name, newer_version, read_space_record, summarize};
use gs_core::spaces::space_work::{work_after_deadline, work_after_files};
use gs_core::records::newer_first;
use gs_core::records::teaching_areas::sanitize_rules;
use gs_json::{Json, Obj, json, parse};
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

	/// Moves data/classes over, once.
	fn adopt_old_folder(&self) {
		self.adopted.call_once(|| adopt_old_folder(&self.old_root, &self.root));
	}

	pub(crate) fn root(&self) -> &Path {
		self.adopt_old_folder();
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
	pub(crate) fn existing_record_file(&self, id: &str) -> Option<PathBuf> {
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
		write_stamped(&file, record, CURRENT_SPACE_VERSION)?;
		let old = self.old_record_file(id)?;
		fsx::remove_if_present(&old, "rm")?;
		// A same-size write within the clock's tick keeps the file's mtime and size.
		self.cache.remove(id);
		Ok(())
	}

	/// The colors the other spaces wear, read straight from their records.
	fn colors_beside(&self, id: &str) -> Vec<i64> {
		let Ok(entries) = std::fs::read_dir(self.root()) else { return Vec::new() };
		entries
			.filter_map(|e| e.ok()?.file_name().into_string().ok())
			.filter(|name| name != id && is_space_id(name))
			.filter_map(|name| {
				let other = parse(&self.read_record_text(&name)?).ok()?;
				is_space_color(&other["color"]).then(|| other["color"].as_f64().unwrap_or(0.0) as i64)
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
			CacheLookup::Hit(hit) => return Some(prune_removed(&hit, clock::now_ms())),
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
		let now = time::iso_now();
		let id = ids::timed("spc");
		let mut record = Obj::new();
		record.insert("id", id.clone());
		record.insert("name", clean_name(init["name"].str_or_empty()));
		record.insert("description", gs_base::text::trim(init["description"].str_or_empty()));
		record.insert("createdAt", now.clone());
		record.insert("updatedAt", now);
		record.insert("closed", false);
		record.insert("files", Json::Arr(Vec::new()));
		for key in ["signature", "icon", "path"] {
			if init[key].truthy() {
				record.insert(key, init[key].clone());
			}
		}
		let coloring = self.coloring.lock();
		record.insert("color", next_space_color(&self.colors_beside(&id)));
		let mut record = Json::Obj(record);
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

	/// Every space (closed ones included), most recently updated first.
	pub fn list_spaces(&self) -> Vec<Json> {
		let now = clock::now_ms();
		self.list_space_records().iter().map(|r| summarize(r, now)).collect()
	}

	/// Merges a patch (`name`, `description`, `closed`, `rules`, `linkedFolder`, `signature`,
	/// `icon`, `color`, `tint`, `note`, a cleaned `path`; `null` unlinks the folder, clears the
	/// signature and takes the free color away) and bumps `updatedAt`. Err for a bad `tint`.
	pub fn update_space(&self, id: &str, patch: &Json) -> Result<Json, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let obj = record.as_obj_mut().ok_or_else(|| format!("Space not found: {id}"))?;
		if let Some(name) = patch["name"].as_str() {
			obj.insert("name", clean_name(name));
		}
		if let Some(description) = patch["description"].as_str() {
			obj.insert("description", gs_base::text::trim(description));
		}
		if let Some(closed) = patch["closed"].as_bool() {
			obj.insert("closed", closed);
		}
		if let Some(raw) = patch.get("rules") {
			let rules = sanitize_rules(raw);
			if rules.is_empty() {
				obj.remove("rules");
			} else {
				obj.insert("rules", rules);
			}
		}
		for key in ["linkedFolder", "signature", "fileCheckSnoozedUntil"] {
			match patch.get(key) {
				Some(Json::Null) => {
					obj.remove(key);
				}
				Some(value) => {
					obj.insert(key, value.clone());
				}
				None => {}
			}
		}
		if let Some(muted) = patch["fileRemindersMuted"].as_bool() {
			if muted {
				obj.insert("fileRemindersMuted", true);
			} else {
				obj.remove("fileRemindersMuted");
			}
		}
		for key in ["icon", "color", "note", "path"] {
			obj.insert_present(key, patch.get(key));
		}
		// A free color wears the nearest of the eight as `color`, for tags and older builds; a pick of
		// one of the eight takes the free color away.
		match patch.get("tint") {
			Some(Json::Null) => {
				obj.remove("tint");
			}
			Some(raw) => {
				let tint = clean_space_tint(raw).ok_or("A space's color needs a hue, a chroma from 0 to 0.37 and a lightness from 0 to 1")?;
				obj.insert("color", nearest_space_color(tint["hue"].as_f64().unwrap_or_default()));
				obj.insert("tint", tint);
			}
			None if patch.get("color").is_some() => {
				obj.remove("tint");
			}
			None => {}
		}
		// A new note or reminder preference alone doesn't count as an edit: the space list is
		// ordered by updatedAt and shouldn't reshuffle after every lesson or snooze.
		if patch.as_obj().is_some_and(|p| p.keys().any(|k| !matches!(k.as_str(), "note" | "fileRemindersMuted" | "fileCheckSnoozedUntil"))) {
			obj.insert("updatedAt", time::iso_now());
		}
		self.write_space(&record)?;
		self.changed();
		Ok(record)
	}

	/// Writes `change(record)` over the record, quietly: the one-time upgrade of an old prep.
	pub fn rewrite_space(&self, id: &str, change: impl FnOnce(&Json) -> Json) -> Result<Json, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let record = change(&self.require_space(id)?);
		self.write_space(&record)?;
		Ok(record)
	}

	/// Replaces the whole file list (the file pipeline's write), adds `removed` to the removed
	/// files and moves the teacher's round of work along. Quiet: no `updatedAt` bump, no event.
	pub fn save_files(&self, id: &str, files: Vec<Json>, removed: &[Json]) -> Result<Json, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let before = record["files"].as_arr().cloned().unwrap_or_default();
		let work = work_after_files(record.get("lastWork"), &before, &files, &time::iso_now());
		let obj = record.as_obj_mut().ok_or_else(|| format!("Space not found: {id}"))?;
		obj.set_or_remove("lastWork", work);
		// A file moved from an older godspeed's cheat sheet is remembered in the same write, so
		// removing the file never lets the mover bring the sheet back.
		let mut moved = obj.get("movedSheets").map(|keys| keys.items().to_vec()).unwrap_or_default();
		for key in files.iter().filter_map(|file| file["fromSheet"].as_str()) {
			if !moved.iter().any(|known| known.as_str() == Some(key)) {
				moved.push(Json::from(key));
			}
		}
		if !moved.is_empty() {
			obj.insert("movedSheets", Json::Arr(moved));
		}
		obj.insert("files", Json::Arr(files));
		if !removed.is_empty() {
			let mut all = obj.get("removedFiles").and_then(Json::as_arr).cloned().unwrap_or_default();
			all.extend_from_slice(removed);
			obj.insert("removedFiles", Json::Arr(all));
		}
		self.write_space(&record)?;
		Ok(record)
	}

	/// Forgets the last round of work once it has ended (Close). False when the space is unknown or
	/// a round is still open.
	pub fn close_work(&self, id: &str) -> Result<bool, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let Some(mut record) = self.get_space(id) else { return Ok(false) };
		if !record["lastWork"]["endedAt"].truthy() {
			return Ok(false);
		}
		if let Some(obj) = record.as_obj_mut() {
			obj.remove("lastWork");
		}
		self.write_space(&record)?;
		self.changed();
		Ok(true)
	}

	/// Saves the deadlines sorted, soonest first.
	fn save_deadlines(&self, record: &mut Json, mut deadlines: Vec<Json>) -> Result<(), String> {
		deadlines.sort_by(compare_deadlines);
		if let Some(obj) = record.as_obj_mut() {
			obj.insert("deadlines", Json::Arr(deadlines));
			obj.insert("updatedAt", time::iso_now());
		}
		self.write_space(record)?;
		self.changed();
		Ok(())
	}

	/// Adds a deadline (not done yet). `init` has `kind`, `name`, `date`, and optionally `time`,
	/// `fileIds`, `leftOutIds`, `source`, `assignmentFileId` and `aboutFileId`. With `id` the
	/// space's waiting deadline (an old prep with no day) becomes it: it keeps that id, so the
	/// prep's mocks belong to it, and the waiting deadline's files unless `init` names others.
	pub fn add_deadline(&self, id: &str, init: &Json) -> Result<Json, SpaceError> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let waiting = record.get("waitingDeadline").filter(|w| init["id"].as_str().is_some_and(|i| w["id"].as_str() == Some(i))).cloned();
		let (init, deadline_id) = match &waiting {
			Some(waiting) => {
				let mut filled = init.as_obj().cloned().unwrap_or_default();
				for key in ["fileIds", "aboutFileId"] {
					if filled.get(key).is_none()
						&& let Some(value) = waiting.get(key)
					{
						filled.insert(key, value.clone());
					}
				}
				(Json::Obj(filled), waiting["id"].str_or_empty().to_owned())
			}
			None => (init.clone(), ids::uuid_hex("ddl", 12)),
		};
		let deadline = new_deadline(&file_ids_of(&record), &init, deadline_id)?;
		let work = work_after_deadline(record.get("lastWork"), deadline["id"].str_or_empty());
		if let Some(obj) = record.as_obj_mut() {
			obj.set_or_remove("lastWork", work);
			if waiting.is_some() {
				obj.remove("waitingDeadline");
			}
		}
		let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
		deadlines.push(deadline.clone());
		self.save_deadlines(&mut record, deadlines)?;
		Ok(deadline)
	}

	/// Changes one deadline; `time`, `source`, `assignmentFileId` and `aboutFileId` set to `null`
	/// are cleared,
	/// `done: true` stamps `doneAt` and `done: false` removes it.
	pub fn update_deadline(&self, id: &str, deadline_id: &str, patch: &Json) -> Result<Json, SpaceError> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
		let Some(prev) = deadlines.iter().find(|d| d["id"].as_str() == Some(deadline_id)) else {
			return Err(SpaceDeadlineError { code: "deadline_not_found", message: format!("No deadline \"{deadline_id}\" in this space") }.into());
		};
		let mut next = changed_deadline(&file_ids_of(&record), prev, patch, &time::iso_now())?;
		let mut files = record["files"].as_arr().cloned().unwrap_or_default();
		hand_list_to_file(&mut files, &mut next);
		record.try_set("files", files)?;
		for d in deadlines.iter_mut().filter(|d| d["id"].as_str() == Some(deadline_id)) {
			*d = next.clone();
		}
		self.save_deadlines(&mut record, deadlines)?;
		Ok(next)
	}

	/// Saves a problem list (checked first) where `problems_of` reads it: a deadline's on its
	/// assignment file, or on the deadline when it has none; a file's on the file.
	pub fn save_problems(&self, id: &str, owner: ListOwner, problems: &Json) -> Result<(), SpaceError> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let record = self.require_space(id)?;
		let list = checked_problems(Some(problems))?;
		let Some(mut record) = with_problem_list(&record, owner, list) else {
			return Err(match owner {
				ListOwner::Deadline(deadline_id) => SpaceDeadlineError { code: "deadline_not_found", message: format!("No deadline \"{deadline_id}\" in this space") }.into(),
				ListOwner::File(file_id) => SpaceError::Other(format!("No file \"{file_id}\" in this space")),
			});
		};
		let deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
		Ok(self.save_deadlines(&mut record, deadlines)?)
	}

	/// False when the space has no such deadline.
	pub fn remove_deadline(&self, id: &str, deadline_id: &str) -> Result<bool, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
		let before = deadlines.len();
		deadlines.retain(|d| d["id"].as_str() != Some(deadline_id));
		if deadlines.len() == before {
			return Ok(false);
		}
		self.save_deadlines(&mut record, deadlines)?;
		Ok(true)
	}

	/// Puts a deadline back as it was, only while it still equals `now`: `back` replaces it, or
	/// None removes it. False when it changed since or is gone.
	pub fn restore_deadline(&self, id: &str, deadline_id: &str, now: &Json, back: Option<&Json>) -> Result<bool, String> {
		let _guard = self.locks.lock(LockKey::Space(id));
		let mut record = self.require_space(id)?;
		let mut deadlines = record["deadlines"].as_arr().cloned().unwrap_or_default();
		let Some(at) = deadlines.iter().position(|d| d["id"].as_str() == Some(deadline_id) && d == now) else { return Ok(false) };
		match back {
			Some(back) => deadlines[at] = back.clone(),
			None => {
				deadlines.remove(at);
			}
		}
		self.save_deadlines(&mut record, deadlines)?;
		Ok(true)
	}

	/// Deletes the space folder entirely (record, copied files, graph). False when unknown.
	pub fn delete_space(&self, id: &str) -> Result<bool, String> {
		let dir = self.space_dir(id)?;
		let _guard = self.locks.lock(LockKey::Space(id));
		// A graph write in flight finishes first: a file added to the folder while it is being
		// removed makes the removal fail and stay behind.
		let _graph = self.locks.lock(LockKey::Graph(Some(id)));
		if !dir.exists() {
			return Ok(false);
		}
		std::fs::remove_dir_all(&dir).map_err(|e| fsx::node_error_message(&e, "rm", &dir))?;
		self.cache.remove(id);
		self.changed();
		Ok(true)
	}
}

/// Filters `removedFiles` against the current time window on a cache hit without re-parsing
/// `space.json`. When no `removedFiles` key is present (the common case), returns a direct clone.
fn prune_removed(record: &Json, now: i64) -> Json {
	let Some(removed) = record.get("removedFiles").and_then(Json::as_arr) else {
		return record.clone();
	};
	if removed.iter().all(|r| is_recent_change(r["at"].str_or_empty(), now)) {
		return record.clone();
	}
	let mut out = record.clone();
	let kept: Vec<Json> = removed.iter().filter(|r| is_recent_change(r["at"].str_or_empty(), now)).cloned().collect();
	if let Some(obj) = out.as_obj_mut() {
		if kept.is_empty() {
			obj.remove("removedFiles");
		} else {
			obj.insert("removedFiles", Json::Arr(kept));
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	fn store() -> (SpaceStore, Events, PathBuf) {
		let dir = std::env::temp_dir().join(format!("gs-store-spaces-{}", ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let events = Events::new();
		(SpaceStore::new(&paths, &events, &Locks::new()), events, paths.spaces)
	}

	#[test]
	fn a_space_is_created_listed_changed_and_deleted() {
		let (store, events, root) = store();
		let mut rx = events.subscribe();
		let made = store.create_space(&json!({ "name": "  Math   101 ", "description": " Discrete " })).unwrap();
		let id = made["id"].as_str().unwrap().to_owned();
		assert_eq!(made["name"], Json::from("Math 101"));
		assert_eq!(made["version"], Json::from(13));
		assert!(rx.try_recv().is_ok());
		let on_disk = std::fs::read_to_string(root.join(&id).join("space.json")).unwrap();
		assert!(on_disk.starts_with("{\n\t\"id\": \"spc_") && on_disk.ends_with("\n}") && on_disk.contains("\"version\": 13"));

		let updated = store.update_space(&id, &json!({ "rules": ["Be brief"], "icon": "cpu", "linkedFolder": "/x" })).unwrap();
		assert_eq!(stringify(&updated["rules"]), r#"["Be brief"]"#);
		assert_eq!(store.list_spaces().len(), 1);
		assert_eq!(store.list_spaces()[0]["linkedFolder"], Json::from("/x"));
		let cleared = store.update_space(&id, &json!({ "linkedFolder": null, "rules": [] })).unwrap();
		assert!(cleared.get("linkedFolder").is_none() && cleared.get("rules").is_none());
		assert_eq!(store.update_space("cls_nope", &json!({})).unwrap_err(), "Space not found: cls_nope");

		assert!(store.delete_space(&id).unwrap());
		assert!(!store.delete_space(&id).unwrap());
		assert_eq!(store.delete_space("bad").unwrap_err(), "Invalid space id: bad");
		assert!(store.get_space(&id).is_none());
	}

	#[test]
	fn a_note_alone_leaves_the_update_time() {
		let (store, _, _) = store();
		let made = store.create_space(&json!({ "name": "A" })).unwrap();
		let id = made["id"].as_str().unwrap();
		clock::advance(5000);
		let noted = store.update_space(id, &json!({ "note": { "text": "hi", "at": "t" } })).unwrap();
		assert_eq!(noted["updatedAt"], made["updatedAt"]);
		let renamed = store.update_space(id, &json!({ "name": "B" })).unwrap();
		assert_ne!(renamed["updatedAt"], made["updatedAt"]);
	}

	#[test]
	fn a_path_is_saved_on_create_and_replaced_on_update() {
		let (store, _, _) = store();
		let path = |name: &str| json!({ "goal": "backend developer", "topics": [{ "id": "pth_1", "name": name, "covers": "c" }] });
		let id = store.create_space(&json!({ "name": "Backend", "path": path("Git") })).unwrap()["id"].as_str().unwrap().to_owned();
		assert_eq!(store.get_space(&id).unwrap()["path"], path("Git"));
		store.update_space(&id, &json!({ "path": path("SQL") })).unwrap();
		assert_eq!(store.get_space(&id).unwrap()["path"], path("SQL"));
		store.update_space(&id, &json!({ "name": "Back end" })).unwrap();
		assert_eq!(store.get_space(&id).unwrap()["path"], path("SQL"), "a patch without a path keeps it");
	}

	#[test]
	fn deadlines_are_added_changed_sorted_and_removed() {
		let (store, _, _) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let late = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
		let early = store.add_deadline(&id, &json!({ "kind": "quiz", "name": "Quiz", "date": "2026-11-01", "time": "09:00" })).unwrap();
		let names: Vec<_> = store.get_space(&id).unwrap()["deadlines"].as_arr().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_owned()).collect();
		assert_eq!(names, ["Quiz", "Final"]);
		let ticked = store.update_deadline(&id, early["id"].as_str().unwrap(), &json!({ "done": true })).unwrap();
		assert_eq!(ticked["done"], Json::from(true));
		assert!(ticked["doneAt"].as_str().is_some());
		match store.update_deadline(&id, "ddl_nope", &json!({})).unwrap_err() {
			SpaceError::Deadline(e) => assert_eq!((e.code, e.message.as_str()), ("deadline_not_found", "No deadline \"ddl_nope\" in this space")),
			other => panic!("{other:?}"),
		}
		assert!(store.remove_deadline(&id, late["id"].as_str().unwrap()).unwrap());
		assert!(!store.remove_deadline(&id, late["id"].as_str().unwrap()).unwrap());
	}

	/// A space with files f1 and f2 and one homework deadline, its id.
	fn homework_space(store: &SpaceStore) -> (String, String) {
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let file = |f: &str| json!({ "id": f, "origin": "copied", "name": format!("{f}.pdf"), "path": "p", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "t" });
		store.save_files(&id, vec![file("f1"), file("f2")], &[]).unwrap();
		let deadline = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW", "date": "2026-12-01" })).unwrap();
		(id, deadline["id"].as_str().unwrap().to_owned())
	}

	fn numbers_of(store: &SpaceStore, id: &str, deadline_id: &str) -> Vec<String> {
		let record = store.get_space(id).unwrap();
		let deadline = record["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)).unwrap();
		gs_core::spaces::problem_list::problem_list(&record, deadline).iter().map(|p| format!("{}{}", p["number"].str_or_empty(), if p["done"].truthy() { "+" } else { "" })).collect()
	}

	fn list(numbers: &[(&str, bool)]) -> Json {
		Json::Arr(numbers.iter().map(|(n, done)| json!({ "number": n, "text": "x", "done": done })).collect())
	}

	#[test]
	fn problems_are_saved_on_the_assignment_file_or_else_on_the_deadline() {
		let (store, _, _) = store();
		let (id, hw) = homework_space(&store);
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
		assert!(store.get_space(&id).unwrap()["deadlines"][0]["problems"].truthy(), "no assignment file: on the deadline");
		assert_eq!(numbers_of(&store, &id, &hw), ["1+"]);

		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true), ("2", false)])).unwrap();
		let record = store.get_space(&id).unwrap();
		assert_eq!(record["files"][0]["problems"].items().len(), 2);
		assert!(record["deadlines"][0].get("problems").is_none());
		assert_eq!(numbers_of(&store, &id, &hw), ["1+", "2"]);

		match store.save_problems(&id, ListOwner::Deadline("ddl_nope"), &list(&[])).unwrap_err() {
			SpaceError::Deadline(e) => assert_eq!(e.code, "deadline_not_found"),
			other => panic!("{other:?}"),
		}
		match store.save_problems(&id, ListOwner::Deadline(&hw), &json!("x")).unwrap_err() {
			SpaceError::Deadline(e) => assert_eq!(e.code, "bad_problems"),
			other => panic!("{other:?}"),
		}
	}

	#[test]
	fn a_new_assignment_file_shows_its_own_list_and_the_old_file_keeps_its_list() {
		let (store, _, _) = store();
		let (id, hw) = homework_space(&store);
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f2" })).unwrap();
		assert!(numbers_of(&store, &id, &hw).is_empty());
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
		assert_eq!(numbers_of(&store, &id, &hw), ["1+"], "the list stayed with f1");
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": null })).unwrap();
		assert!(numbers_of(&store, &id, &hw).is_empty(), "no file: the deadline's own list, which it handed on");
	}

	#[test]
	fn a_first_assignment_file_takes_the_deadlines_list_unless_it_has_its_own() {
		let (store, _, _) = store();
		let (id, hw) = homework_space(&store);
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", true)])).unwrap();
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
		let record = store.get_space(&id).unwrap();
		assert!(record["deadlines"][0].get("problems").is_none());
		assert_eq!(numbers_of(&store, &id, &hw), ["1+"], "moved onto f1");

		let other = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 2", "date": "2026-12-02", "assignmentFileId": "f2" })).unwrap();
		let other = other["id"].as_str().unwrap();
		store.save_problems(&id, ListOwner::Deadline(other), &list(&[("7", false)])).unwrap();
		let third = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 3", "date": "2026-12-03" })).unwrap();
		let third = third["id"].as_str().unwrap();
		store.save_problems(&id, ListOwner::Deadline(third), &list(&[("3", true)])).unwrap();
		store.update_deadline(&id, third, &json!({ "assignmentFileId": "f2" })).unwrap();
		assert_eq!(numbers_of(&store, &id, third), ["7"], "the file's own list wins");
		assert_eq!(numbers_of(&store, &id, other), ["7"]);
		store.update_deadline(&id, third, &json!({ "name": "HW 3b" })).unwrap();
		store.update_deadline(&id, third, &json!({ "assignmentFileId": null })).unwrap();
		assert_eq!(numbers_of(&store, &id, third), ["3+"], "back to none: its own list and done marks are back");
		assert_eq!(numbers_of(&store, &id, other), ["7"]);
	}

	#[test]
	fn a_removed_assignment_file_leaves_its_deadline_with_no_problems() {
		let (store, _, _) = store();
		let (id, hw) = homework_space(&store);
		store.update_deadline(&id, &hw, &json!({ "assignmentFileId": "f1" })).unwrap();
		store.save_problems(&id, ListOwner::Deadline(&hw), &list(&[("1", false)])).unwrap();
		let other = store.add_deadline(&id, &json!({ "kind": "homework", "name": "HW 2", "date": "2026-12-02" })).unwrap();
		let other = other["id"].as_str().unwrap();
		store.save_problems(&id, ListOwner::Deadline(other), &list(&[("2", true)])).unwrap();
		store.update_deadline(&id, other, &json!({ "assignmentFileId": "f1" })).unwrap();
		assert_eq!(numbers_of(&store, &id, other), ["1"]);
		let kept = store.get_space(&id).unwrap()["files"][1].clone();
		store.save_files(&id, vec![kept], &[]).unwrap();
		assert!(numbers_of(&store, &id, &hw).is_empty());
		assert!(store.get_space(&id).unwrap()["deadlines"][0].get("assignmentFileId").is_none());
		assert_eq!(numbers_of(&store, &id, other), ["2+"], "its own list shows again once the file leaves");
	}

	#[test]
	fn a_deadline_goes_back_only_while_it_is_as_it_was_left() {
		let (store, _, _) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let before = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
		let final_id = before["id"].as_str().unwrap().to_owned();
		let after = store.update_deadline(&id, &final_id, &json!({ "date": "2026-12-03" })).unwrap();
		assert!(!store.restore_deadline(&id, &final_id, &before, Some(&before)).unwrap(), "it is not as the check left it");
		assert!(store.restore_deadline(&id, &final_id, &after, Some(&before)).unwrap());
		assert_eq!(store.get_space(&id).unwrap()["deadlines"][0], before);
		assert!(store.restore_deadline(&id, &final_id, &before, None).unwrap());
		assert!(store.get_space(&id).unwrap()["deadlines"].items().is_empty());
		assert!(!store.restore_deadline(&id, &final_id, &before, None).unwrap(), "gone");
	}

	#[test]
	fn saving_files_is_quiet_and_removed_files_pile_up() {
		let (store, events, _) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let mut rx = events.subscribe();
		let file = json!({ "id": "f1", "origin": "copied", "name": "a.pdf", "path": "p", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "t" });
		let gone = json!({ "id": "f0", "name": "old.pdf", "at": time::iso_now() });
		let saved = store.save_files(&id, vec![file], &[gone]).unwrap();
		assert!(rx.try_recv().is_err());
		assert_eq!(store.get_space(&id).unwrap()["files"], saved["files"]);
		assert_eq!(store.get_space(&id).unwrap()["removedFiles"].as_arr().unwrap().len(), 1);
		assert_eq!(store.files_dir(&id).unwrap().file_name().unwrap(), "files");
	}

	#[test]
	fn a_file_moved_from_a_sheet_stays_remembered_when_it_goes() {
		let (store, _, _) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let moved = json!({ "id": "f1", "origin": "copied", "name": "Midterm cheat sheet.pdf", "path": "f1/Midterm cheat sheet.pdf", "kind": "info", "contentFp": "", "status": "pending", "addedAt": "t", "fromSheet": format!("{id}/ddl_mid") });
		store.save_files(&id, vec![moved.clone()], &[]).unwrap();
		store.save_files(&id, vec![moved], &[]).unwrap();
		store.save_files(&id, vec![], &[]).unwrap();
		assert_eq!(store.get_space(&id).unwrap()["movedSheets"], json!([format!("{id}/ddl_mid")]), "once, and kept after the file goes");
	}

	#[test]
	fn a_newer_or_broken_record_reads_as_absent() {
		let (store, _, root) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		let file = root.join(&id).join("space.json");
		let text = std::fs::read_to_string(&file).unwrap();
		fsx::write_text_atomic(&file, &text.replace("\"version\": 13", "\"version\": 14")).unwrap();
		assert!(store.get_space(&id).is_none());
		fsx::write_text_atomic(&file, "{ nope").unwrap();
		assert!(store.get_space(&id).is_none() && store.list_spaces().is_empty());
	}

	#[test]
	fn new_spaces_take_the_least_worn_color_and_a_color_can_change() {
		let (store, _, _) = store();
		let colors: Vec<Json> = (0..3).map(|i| store.create_space(&json!({ "name": format!("S{i}") })).unwrap()["color"].clone()).collect();
		assert_eq!(colors, [Json::from(1), Json::from(2), Json::from(3)]);
		let first = store.list_space_records().into_iter().find(|r| r["color"] == Json::from(1)).unwrap();
		let id = first["id"].as_str().unwrap();
		assert_eq!(store.update_space(id, &json!({ "color": 3 })).unwrap()["color"], Json::from(3));
		assert_eq!(store.create_space(&json!({ "name": "S3" })).unwrap()["color"], Json::from(1));
	}

	#[test]
	fn a_free_color_wears_the_nearest_of_the_eight_and_a_pick_of_the_eight_removes_it() {
		let (store, _, root) = store();
		let id = store.create_space(&json!({ "name": "Free" })).unwrap()["id"].as_str().unwrap().to_owned();
		// A blue hue (264) sits nearest Blue, the first color.
		let set = store.update_space(&id, &json!({ "color": 5, "tint": { "hue": 264.04, "chroma": 0.2, "lightness": 0.5 } })).unwrap();
		assert_eq!((set["color"].clone(), gs_json::stringify(&set["tint"])), (Json::from(1), r#"{"hue":264,"chroma":0.2,"lightness":0.5}"#.to_owned()));
		assert_eq!(gs_json::stringify(&store.list_spaces()[0]["tint"]), r#"{"hue":264,"chroma":0.2,"lightness":0.5}"#);
		let saved = std::fs::read_to_string(root.join(&id).join("space.json")).unwrap();
		assert!(saved.contains("\"version\": 13") && saved.contains("\"tint\": {"), "no version bump: {saved}");
		// A bad free color is refused and nothing is written.
		assert!(store.update_space(&id, &json!({ "tint": { "hue": 10, "chroma": 0.5, "lightness": 0.5 } })).is_err());
		assert_eq!(std::fs::read_to_string(root.join(&id).join("space.json")).unwrap(), saved);
		// Another field leaves it; a pick of the eight takes it away; so does null.
		assert!(store.update_space(&id, &json!({ "name": "Free 2" })).unwrap().get("tint").is_some());
		let picked = store.update_space(&id, &json!({ "color": 6 })).unwrap();
		assert!(picked.get("tint").is_none() && picked["color"] == Json::from(6));
		store.update_space(&id, &json!({ "tint": { "hue": 30, "chroma": 0.1, "lightness": 0.7 } })).unwrap();
		let cleared = store.update_space(&id, &json!({ "tint": null })).unwrap();
		assert!(cleared.get("tint").is_none() && cleared["color"] == Json::from(4));
	}

	#[test]
	fn an_old_prep_survives_every_write_until_the_upgrade_drops_it() {
		let (store, _, root) = store();
		let id = store.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].as_str().unwrap().to_owned();
		let file = root.join(&id).join("space.json");
		let saved = std::fs::read_to_string(&file).unwrap().replace("\t\"color\": 1,", "\t\"color\": 1,\n\t\"prep\": { \"goal\": \"Larkspur onsite\", \"date\": \"2026-11-24\" },");
		fsx::write_text_atomic(&file, &saved).unwrap();
		store.update_space(&id, &json!({ "name": "Larkspur" })).unwrap();
		store.add_deadline(&id, &json!({ "kind": "exam", "name": "Quiz", "date": "2026-11-20" })).unwrap();
		assert_eq!(store.get_space(&id).unwrap()["prep"], json!({ "goal": "Larkspur onsite", "date": "2026-11-24" }));
		assert!(store.list_spaces()[0].get("prep").is_none(), "the list never shows it");
		let done = store.rewrite_space(&id, |r| {
			let mut next = r.clone();
			next.as_obj_mut().unwrap().remove("prep");
			next
		}).unwrap();
		assert!(done.get("prep").is_none() && store.get_space(&id).unwrap().get("prep").is_none());
	}

	#[test]
	fn the_waiting_deadline_of_an_old_prep_becomes_the_deadline_added_with_its_id() {
		let (store, _, root) = store();
		let id = store.create_space(&json!({ "name": "Larkspur onsite" })).unwrap()["id"].as_str().unwrap().to_owned();
		let f = json!({ "id": "f_guide", "origin": "copied", "name": "Study guide.md", "path": "f_guide/Study guide.md", "kind": "study", "contentFp": "", "status": "pending", "addedAt": "t" });
		store.rewrite_space(&id, |r| {
			let mut next = r.clone();
			next.as_obj_mut().unwrap().insert("files", json!([f]));
			next.as_obj_mut().unwrap().insert("waitingDeadline", json!({ "id": "ddl_waiting", "name": "Larkspur onsite", "fileIds": ["f_guide"] }));
			next
		}).unwrap();
		assert!(std::fs::read_to_string(root.join(&id).join("space.json")).unwrap().contains("\"waitingDeadline\": {"));
		let other = store.add_deadline(&id, &json!({ "id": "ddl_other", "kind": "quiz", "name": "Quiz", "date": "2026-11-20" })).unwrap();
		assert_ne!(other["id"], json!("ddl_other"), "only the waiting deadline's id is taken");
		assert!(store.get_space(&id).unwrap()["waitingDeadline"].truthy());
		let added = store.add_deadline(&id, &json!({ "id": "ddl_waiting", "kind": "interview", "name": "Larkspur onsite", "date": "2026-11-24", "time": "14:00" })).unwrap();
		assert_eq!(stringify(&added), r#"{"id":"ddl_waiting","kind":"interview","name":"Larkspur onsite","date":"2026-11-24","time":"14:00","fileIds":["f_guide"],"done":false}"#);
		assert!(store.get_space(&id).unwrap().get("waitingDeadline").is_none(), "cleared in the same write");
	}

	#[test]
	fn a_record_without_a_color_is_given_one_and_saved_at_once() {
		let (store, events, root) = store();
		let mut rx = events.subscribe();
		let colored = old_record("cls_e1");
		fsx::write_text_atomic(&root.join("cls_e1").join("space.json"), &colored).unwrap();
		fsx::write_text_atomic(&root.join("cls_e2").join("class.json"), &old_record("cls_e2").replace("\t\"color\": 1,\n", "")).unwrap();
		let record = store.get_space("cls_e2").unwrap();
		assert_eq!((record["color"].clone(), record["version"].clone()), (Json::from(2), Json::from(13)));
		let saved = std::fs::read_to_string(root.join("cls_e2").join("space.json")).unwrap();
		assert!(saved.contains("\"closed\": true,\n\t\"files\": [],\n\t\"color\": 2,\n\t\"version\": 13\n}"));
		assert!(!root.join("cls_e2").join("class.json").exists());
		assert!(rx.try_recv().is_err(), "a read is quiet");
		// The colored one is only read.
		assert_eq!(std::fs::read_to_string(root.join("cls_e1").join("space.json")).unwrap(), colored);
	}

	#[test]
	fn a_color_is_saved_only_when_the_spaces_lock_is_free_and_two_picks_never_meet() {
		let dir = std::env::temp_dir().join(format!("gs-store-colors-{}", ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let locks = Locks::new();
		let store = std::sync::Arc::new(SpaceStore::new(&paths, &Events::new(), &locks));
		let uncolored = |id: &str| fsx::write_text_atomic(&paths.spaces.join(id).join("space.json"), &old_record(id).replace("\t\"color\": 1,\n", "")).unwrap();
		uncolored("cls_a");
		// A space delete holds the space's lock and waits for a lesson's, which this reader may hold.
		let held = locks.clone();
		let (taken, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
		let holder = std::thread::spawn(move || {
			let _guard = held.lock(LockKey::Space("cls_a"));
			taken.0.send(()).unwrap();
			release.1.recv().unwrap();
		});
		taken.1.recv().unwrap();
		assert_eq!(store.get_space("cls_a").unwrap()["color"], Json::from(1), "read without waiting");
		assert!(!std::fs::read_to_string(paths.spaces.join("cls_a").join("space.json")).unwrap().contains("color"));
		release.0.send(()).unwrap();
		holder.join().unwrap();
		store.get_space("cls_a").unwrap();
		assert!(std::fs::read_to_string(paths.spaces.join("cls_a").join("space.json")).unwrap().contains("\"color\": 1"));

		let ids: Vec<String> = (0..7).map(|i| format!("cls_b{i}")).collect();
		for id in &ids {
			uncolored(id);
		}
		let start = std::sync::Arc::new(std::sync::Barrier::new(ids.len()));
		let readers: Vec<_> = ids
			.iter()
			.map(|id| {
				let (store, start, id) = (store.clone(), start.clone(), id.clone());
				std::thread::spawn(move || {
					start.wait();
					store.get_space(&id).unwrap()["color"].as_f64().unwrap() as i64
				})
			})
			.collect();
		let mut colors: Vec<i64> = readers.into_iter().map(|r| r.join().unwrap()).collect();
		colors.sort_unstable();
		assert_eq!(colors, [2, 3, 4, 5, 6, 7, 8], "spaces colored at the same time each take their own");
	}

	fn study(id: &str, status: &str) -> Json {
		json!({ "id": id, "origin": "copied", "name": id, "path": id, "kind": "study", "contentFp": "x", "status": status, "addedAt": "t" })
	}

	#[test]
	fn file_saves_and_new_deadlines_keep_the_round_of_work_and_close_forgets_an_ended_one() {
		let (store, events, _) = store();
		let id = store.create_space(&json!({ "name": "A" })).unwrap()["id"].as_str().unwrap().to_owned();
		store.save_files(&id, vec![study("f1", "pending")], &[]).unwrap();
		let deadline = store.add_deadline(&id, &json!({ "kind": "exam", "name": "Final", "date": "2026-12-01" })).unwrap();
		let open = store.get_space(&id).unwrap()["lastWork"].clone();
		assert_eq!(open["deadlineIds"], json!([deadline["id"].clone()]));
		let mut rx = events.subscribe();
		assert!(!store.close_work(&id).unwrap(), "a round still going stays");
		let ended = store.save_files(&id, vec![study("f1", "ready")], &[]).unwrap();
		assert_eq!(ended["lastWork"]["fileIds"], json!(["f1"]));
		assert!(ended["lastWork"]["endedAt"].as_str().is_some());
		assert!(rx.try_recv().is_err());
		assert!(store.close_work(&id).unwrap());
		assert!(rx.try_recv().is_ok());
		assert!(store.get_space(&id).unwrap().get("lastWork").is_none());
		assert!(!store.close_work(&id).unwrap() && !store.close_work("cls_nope").unwrap());
	}

	#[test]
	fn a_delete_waits_for_a_graph_write_and_leaves_no_folder() {
		let (store, _events, root) = store();
		let made = store.create_space(&json!({ "name": "Algebra" })).unwrap();
		let id = made["id"].as_str().unwrap().to_owned();
		let graph = store.graph_dir(&id).unwrap();
		let (locks, space_id) = (store.locks.clone(), id.clone());
		let (started, wait) = std::sync::mpsc::channel();
		let writer = std::thread::spawn(move || {
			let _held = locks.lock(LockKey::Graph(Some(&space_id)));
			started.send(()).unwrap();
			std::thread::sleep(std::time::Duration::from_millis(100));
			std::fs::create_dir_all(&graph).unwrap();
			gs_base::fsx::write_text_atomic(&graph.join("sources.json"), "{}").unwrap();
		});
		wait.recv().unwrap();
		assert_eq!(store.delete_space(&id), Ok(true));
		writer.join().unwrap();
		assert!(!root.join(&id).exists());
	}

	/// A record in the shape it had before the renames (class.json, `archived`), with a color so reading
	/// it writes nothing.
	fn old_record(id: &str) -> String {
		format!("{{\n\t\"id\": \"{id}\",\n\t\"name\": \"Old\",\n\t\"description\": \"\",\n\t\"createdAt\": \"2026-01-01T00:00:00.000Z\",\n\t\"updatedAt\": \"2026-01-01T00:00:00.000Z\",\n\t\"archived\": true,\n\t\"files\": [],\n\t\"color\": 1,\n\t\"version\": 7\n}}")
	}

	fn lab(name: &str) -> (PathBuf, SpaceStore) {
		let dir = std::env::temp_dir().join(format!("gs-store-{name}-{}", ids::uuid()));
		let paths = Paths::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
		let store = SpaceStore::new(&paths, &Events::new(), &Locks::new());
		(dir, store)
	}

	fn names(dir: &Path) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
		names.sort();
		names
	}

	#[test]
	fn an_old_data_folder_moves_whole_on_first_use() {
		let (data, store) = lab("old-folder");
		let old = data.join("classes");
		fsx::write_text_atomic(&old.join("cls_a1").join("class.json"), &old_record("cls_a1")).unwrap();
		fsx::write_text_atomic(&old.join("cls_a1").join("files").join("notes.md"), "x").unwrap();
		assert!(old.exists(), "nothing moves before the store is used");
		let space = store.get_space("cls_a1").unwrap();
		assert_eq!(space["name"], Json::from("Old"));
		assert!(!old.exists());
		assert_eq!(names(&data.join("spaces").join("cls_a1")), ["class.json", "files"]);
	}

	#[test]
	fn the_old_record_file_is_read_until_the_next_write() {
		let (data, store) = lab("old-record");
		let dir = data.join("spaces").join("cls_b1");
		fsx::write_text_atomic(&dir.join("class.json"), &old_record("cls_b1")).unwrap();
		assert_eq!(store.list_spaces().len(), 1);
		assert_eq!(names(&dir), ["class.json"]);
		store.update_space("cls_b1", &json!({ "name": "New" })).unwrap();
		assert_eq!(names(&dir), ["space.json"]);
		let saved = std::fs::read_to_string(dir.join("space.json")).unwrap();
		assert!(saved.contains("\"name\": \"New\"") && saved.ends_with("\"version\": 13\n}"));
		// space.json wins over a class.json left beside it.
		fsx::write_text_atomic(&dir.join("class.json"), &old_record("cls_b1")).unwrap();
		assert_eq!(store.get_space("cls_b1").unwrap()["name"], Json::from("New"));
	}

	#[test]
	fn a_half_moved_folder_moves_entry_by_entry_and_keeps_both_names() {
		let (data, store) = lab("half-moved");
		let (old, new) = (data.join("classes"), data.join("spaces"));
		fsx::write_text_atomic(&old.join("cls_c1").join("class.json"), &old_record("cls_c1")).unwrap();
		fsx::write_text_atomic(&old.join("cls_c2").join("class.json"), &old_record("cls_c2")).unwrap();
		fsx::write_text_atomic(&new.join("cls_c2").join("space.json"), &old_record("cls_c2").replace("Old", "Kept")).unwrap();
		fsx::write_text_atomic(&old.join(".DS_Store"), "finder").unwrap();
		fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
		assert_eq!(store.list_spaces().len(), 2);
		// The same-named entry stays in data/classes, so the folder does too; Finder's file goes.
		assert_eq!(names(&old), ["cls_c2"]);
		assert_eq!(names(&new), [".DS_Store", "cls_c1", "cls_c2"]);
		assert_eq!(store.get_space("cls_c2").unwrap()["name"], Json::from("Kept"));
	}

	#[test]
	fn a_half_moved_folder_goes_once_everything_moved() {
		let (data, store) = lab("half-moved-empty");
		let (old, new) = (data.join("classes"), data.join("spaces"));
		fsx::write_text_atomic(&old.join("cls_d1").join("class.json"), &old_record("cls_d1")).unwrap();
		fsx::write_text_atomic(&old.join(".DS_Store"), "finder").unwrap();
		fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
		std::fs::create_dir_all(new.join("spc_made_first")).unwrap();
		assert_eq!(store.get_space("cls_d1").unwrap()["id"], Json::from("cls_d1"));
		assert!(!old.exists());
		assert_eq!(names(&new), [".DS_Store", "cls_d1", "spc_made_first"]);
	}

	#[test]
	fn a_finder_folder_on_both_sides_stays_as_an_entry() {
		let (data, store) = lab("finder-dir");
		let (old, new) = (data.join("classes"), data.join("spaces"));
		std::fs::create_dir_all(old.join(".DS_Store")).unwrap();
		fsx::write_text_atomic(&new.join(".DS_Store"), "finder").unwrap();
		assert!(store.list_spaces().is_empty());
		assert_eq!(names(&old), [".DS_Store"]);
	}

	#[test]
	fn space_cache_invalidates_on_same_size_write_and_prunes_expired_removed_files() {
		let (store, _, _) = store();
		let id = store.create_space(&json!({ "name": "Alpha" })).unwrap()["id"].as_str().unwrap().to_owned();
		let now_iso = time::iso_now();
		store.save_files(&id, vec![], &[json!({ "id": "f1", "name": "Old.pdf", "at": now_iso })]).unwrap();
		// Prime cache and verify removedFiles is present.
		let cached = store.get_space(&id).unwrap();
		assert_eq!(cached["removedFiles"].items().len(), 1);
		// Same-length rename invalidates cache immediately.
		store.update_space(&id, &json!({ "name": "Brava" })).unwrap();
		assert_eq!(store.get_space(&id).unwrap()["name"], Json::from("Brava"));
		// Past the 14-day window, cache hits prune removedFiles without shifting the global clock.
		let pruned = prune_removed(&cached, clock::now_ms() + 15 * 86_400_000);
		assert!(pruned.get("removedFiles").is_none());
	}
}
