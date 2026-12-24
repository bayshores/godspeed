//! The one-time move of the cheat sheets an older godspeed made into ordinary space files. Each
//! sheet's newest PDF becomes an info file in its space, marked as the teacher's (`written`, so
//! building it again in made/ replaces it) and with `fromSheet: "<space id>/<deadline id>"`. The
//! old records, PDFs and working folders are never changed or deleted. Run once at start-up.
//!
//! Before the first write, every sheet and every file the move rewrites (each sheet space's
//! record, and settings) is copied into `data/sheets-backup-<version>/`; a backup that fails stops
//! the move with nothing changed. The space store adds each moved file's `fromSheet` to the space
//! record's `movedSheets` in the same save as the file. A sheet listed there, or whose file is
//! still in the list, is never moved again, so a moved file the learner removes never comes back,
//! even with settings lost, and a trip back to an older godspeed (whose saves drop `movedSheets`
//! but keep `fromSheet`) moves no kept file twice. A file removed before such a trip comes back
//! once. `general.sheetsMoved` is written last, and only once every sheet has moved or
//! never can (a newer format, no PDF that is not empty, a space folder with no record left). A
//! sheet that could not be read or written is logged at each start and waits, while the rest go on.
//! The new files go through the usual file queue, so a topic grouping that was already owed may
//! run when it empties, as at any start.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::VERSION;
use gs_base::locks::LockKey;
use gs_base::text::composed;
use gs_base::{backup, fsx};
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::space_shortcuts::{safe_entry_name, unique_name};
use gs_core::spaces::tex_source::tex_output_for;
use gs_json::{Json, json, stringify};
use gs_store::old_sheets::{OldSheet, SheetSpace, spaces_with_old_sheets};

use super::files::{copied_entry, mutate_files, new_file_id};
use super::pipeline::enqueue_file;
use crate::App;
use crate::app::patch_settings_section;
use crate::outcome::Stop;

/// The newest sheet record format an older godspeed wrote.
const LAST_FORMAT: u32 = 4;
/// The deadline id of a sheet on the whole space.
const SPACE_SHEET_ID: &str = "space";

/// `data/sheets-backup-<version>/`: the sheets and what the move rewrites, copied before its first
/// change.
const BACKUP_PREFIX: &str = "sheets-backup-";

/// The most bytes a deadline's or space's name keeps in a file name, so " cheat sheet.pdf", a
/// " (2)" and a save's temporary ending still fit the 255 bytes a disk allows a name.
const NAME_BYTES: usize = 100;

/// Moves every old cheat sheet into its space as a file, once; how many moved on this start.
pub fn move_old_sheets(app: &Arc<App>) -> usize {
	let listed = match moved_already(app) {
		Ok(true) => return 0,
		Ok(false) => spaces_with_old_sheets(&app.stores.spaces),
		Err(why) => Err(why),
	};
	let spaces = match listed.and_then(|spaces| back_up(app, &spaces).map(|()| spaces)) {
		Ok(spaces) => spaces,
		Err(why) => {
			eprintln!("[sheets] the old cheat sheets wait for the next start: {why}");
			return 0;
		}
	};
	let (mut moved, mut waiting) = (0, false);
	for space in &spaces {
		let (count, waits) = move_space(app, space);
		moved += count;
		waiting |= waits;
	}
	if !waiting && let Err(why) = mark_moved(app) {
		eprintln!("[sheets] the old cheat sheets moved, but the marker was not saved: {why}");
	}
	moved
}

fn moved_already(app: &App) -> Result<bool, String> {
	Ok(app.stores.settings.read_settings()?.is_some_and(|record| record["general"]["sheetsMoved"].as_bool() == Some(true)))
}

fn mark_moved(app: &Arc<App>) -> Result<(), String> {
	let fields = json!({ "sheetsMoved": true });
	match patch_settings_section(app, "general", &fields) {
		Ok(_) => Ok(()),
		Err(Stop::Refuse(why)) => Err(format!("settings refused {}: {why}", stringify(&fields))),
		Err(Stop::Throw(why)) => Err(why),
	}
}

/// Copies every sheet, each sheet space's record and settings into
/// `data/sheets-backup-<version>/`, laid out as in the data folder. Once ever (a whole copy from
/// any version counts); with no sheets, nothing is copied.
fn back_up(app: &App, spaces: &[SheetSpace]) -> Result<(), String> {
	let data = &app.paths.data;
	if spaces.iter().all(|space| space.sheets.is_empty()) || backup::has_backup(data, BACKUP_PREFIX).map_err(|err| fsx::node_error_message(&err, "scandir", data))? {
		return Ok(());
	}
	backup::write_backup(&data.join(format!("{BACKUP_PREFIX}{VERSION}")), |partial| copy_into(app, spaces, partial)).map_err(|err| format!("backing up the old cheat sheets failed: {err}"))
}

fn copy_into(app: &App, spaces: &[SheetSpace], backup: &Path) -> io::Result<()> {
	let mut paths: Vec<PathBuf> = Vec::new();
	for space in spaces {
		paths.extend(space.record_files()?);
		paths.extend(space.sheets.iter().flat_map(OldSheet::paths));
	}
	for from in &paths {
		let to = backup.join(from.strip_prefix(&app.paths.data).map_err(|_| io::Error::other(format!("{} is not in the data folder", from.display())))?);
		if let Some(parent) = to.parent() {
			std::fs::create_dir_all(parent).map_err(|err| fsx::with_path(err, "mkdir", parent))?;
		}
		if from.is_dir() { fsx::copy_dir(from, &to)? } else { fsx::copy_synced(from, &to)? }
	}
	if app.paths.settings_file.exists() {
		fsx::copy_synced(&app.paths.settings_file, &backup.join("settings.json"))?;
	}
	Ok(())
}

/// Moves the space's sheets in one save of its file list, which also remembers them: how many
/// moved, and whether one waits.
fn move_space(app: &Arc<App>, space: &SheetSpace) -> (usize, bool) {
	let id = space.id.as_str();
	// Held from the read of the list to its save, as when any file is added.
	let _held = app.locks.lock(LockKey::Space(id));
	let (Some(record), Ok(dir)) = (app.stores.spaces.get_space(id), app.stores.spaces.files_dir(id)) else {
		// What is left of a space whose delete stopped half way: no space to move into, ever.
		if !space.has_record {
			eprintln!("[sheets] the folder {id} has no space record, so its old cheat sheets stay where they are");
			return (0, false);
		}
		eprintln!("[sheets] the space {id} cannot be read, so its old cheat sheets wait");
		return (0, true);
	};
	let files = record["files"].items();
	let remembered: HashSet<&str> = record["movedSheets"].items().iter().filter_map(Json::as_str).collect();
	let mut taken: HashSet<String> = files.iter().map(|file| composed(file["name"].str_or_empty()).to_lowercase()).collect();
	let (mut added, mut waiting) = (Vec::new(), false);
	for sheet in &space.sheets {
		let from = format!("{id}/{}", sheet.deadline_id);
		// Moved on an earlier start: checked before its record is read, so a record broken since
		// holds nothing back. An older godspeed's save drops `movedSheets` but keeps the file.
		if remembered.contains(from.as_str()) || files.iter().any(|file| file["fromSheet"].as_str() == Some(from.as_str())) {
			continue;
		}
		let sheet_record = match &sheet.record {
			Ok(sheet_record) => sheet_record,
			Err(why) => {
				eprintln!("[sheets] the cheat sheet {from} waits: {why}");
				waiting = true;
				continue;
			}
		};
		let pdf = match newest_pdf(sheet, sheet_record) {
			Ok(pdf) => pdf,
			Err(why) => {
				eprintln!("[sheets] the cheat sheet {from} stays where it is: {why}");
				continue;
			}
		};
		let name = free_name(&sheet_name(&record, &sheet.deadline_id), files, &added, &mut taken);
		let file_id = new_file_id();
		let copied = std::fs::read(&pdf).map_err(|err| fsx::node_error_message(&err, "open", &pdf)).and_then(|bytes| {
			let abs = dir.join(&file_id).join(&name);
			fsx::write_atomic(&abs, &bytes, None).map_err(|err| fsx::node_error_message(&err, "open", &abs))
		});
		if let Err(why) = copied {
			eprintln!("[sheets] the cheat sheet {from} waits: {why}");
			fsx::remove_leftover(&dir.join(&file_id));
			waiting = true;
			continue;
		}
		let mut entry = copied_entry(&file_id, &name, Some(FileKind::Info), true);
		entry.insert("fromSheet", from);
		added.push(Json::Obj(entry));
	}
	let ids: Vec<String> = added.iter().map(|file| file["id"].str_or_empty().to_owned()).collect();
	if !added.is_empty() {
		let saved = mutate_files(
			app,
			id,
			move |mut files| {
				files.extend(added);
				files
			},
			&[],
		);
		if saved.is_none() {
			eprintln!("[sheets] the file list of {id} was not saved, so its old cheat sheets wait");
			for file_id in &ids {
				fsx::remove_leftover(&dir.join(file_id));
			}
			return (0, true);
		}
		for file_id in &ids {
			enqueue_file(app, id, file_id);
		}
	}
	(ids.len(), waiting)
}

/// The newest version's PDF that is still there, or why the sheet can never move.
fn newest_pdf(sheet: &OldSheet, record: &Json) -> Result<PathBuf, &'static str> {
	if record["version"].as_f64().is_some_and(|format| format > f64::from(LAST_FORMAT)) {
		return Err("a newer godspeed saved it");
	}
	let mut versions: Vec<u64> = record["versions"].items().iter().filter_map(|v| v["n"].as_f64()).filter(|n| n.fract() == 0.0 && *n >= 1.0).map(|n| n as u64).collect();
	versions.sort_unstable_by(|a, b| b.cmp(a));
	versions.into_iter().find_map(|n| sheet.version_pdf(n)).ok_or("it has no PDF that is not empty")
}

/// "<deadline> cheat sheet.pdf", "<space> cheat sheet.pdf" for a sheet on the whole space, or
/// "Cheat sheet.pdf" when that name is gone.
fn sheet_name(space: &Json, deadline_id: &str) -> String {
	let named = if deadline_id == SPACE_SHEET_ID {
		space["name"].as_str()
	} else {
		space["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadline_id)).and_then(|d| d["name"].as_str())
	};
	match named.map(str::trim).filter(|name| !name.is_empty()) {
		Some(name) => format!("{} cheat sheet.pdf", name_part(name)),
		None => "Cheat sheet.pdf".to_owned(),
	}
}

/// A deadline's or space's name as part of a file name: cut to `NAME_BYTES` and made safe on every
/// OS, as the godspeed folder's shortcuts are.
pub(super) fn name_part(name: &str) -> String {
	safe_entry_name(cut_to(name, NAME_BYTES))
}

/// `text` cut to at most `bytes`, at the end of a character.
fn cut_to(text: &str, bytes: usize) -> &str {
	let end = text.char_indices().map(|(at, c)| at + c.len_utf8()).take_while(|end| *end <= bytes).last().unwrap_or(0);
	&text[..end]
}

/// `wanted`, or its first " (2)", " (3)"... form, that no file in the space has (in any case) and
/// that no .tex there would build, by core's rule: a .tex and the PDF it builds are one item, so a
/// sheet taking that name would hide the .tex's facts. `added` are the files this move adds.
fn free_name(wanted: &str, files: &[Json], added: &[Json], taken: &mut HashSet<String>) -> String {
	loop {
		let name = unique_name(wanted, taken);
		let mut after: Vec<Json> = files.iter().chain(added).cloned().collect();
		after.push(json!({ "id": "", "origin": "copied", "name": name.as_str() }));
		let candidate = &after[after.len() - 1];
		if !files.iter().any(|tex| tex_output_for(tex, &after).is_some_and(|pdf| std::ptr::eq(pdf, candidate))) {
			return name;
		}
	}
}

#[cfg(test)]
mod tests {
	use std::path::{Path, PathBuf};

	use gs_base::clock;
	use gs_runtime::fake::FakeAgent;

	use super::*;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::spaces::files::{add_made_file, drop_file, patch_file};
	use crate::spaces::space_checks::pending_checks_in;
	use crate::spaces::text_cache::write_cached_text;

	/// A space named `name` with one exam per name in `deadlines`: its id and theirs.
	fn space_with(app: &Arc<App>, name: &str, deadlines: &[&str]) -> (String, Vec<String>) {
		let id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let ids = deadlines.iter().map(|d| app.stores.spaces.add_deadline(&id, &json!({ "kind": "exam", "name": d, "date": "2099-03-02" })).unwrap()["id"].str_or_empty().to_owned()).collect();
		(id, ids)
	}

	fn sheets_dir(app: &App, space_id: &str) -> PathBuf {
		app.paths.spaces.join(space_id).join("cheat-sheets")
	}

	/// Saves a format 4 sheet listing `versions`, with a PDF ("%PDF-v<n>") for each of `pdfs`.
	fn write_sheet(app: &App, space_id: &str, deadline_id: &str, versions: &[u64], pdfs: &[u64]) -> PathBuf {
		let dir = sheets_dir(app, space_id);
		let listed: Vec<Json> = versions.iter().map(|n| json!({ "n": *n as f64, "prompt": "make it", "at": "2026-11-10T00:00:00.000Z", "pages": [] })).collect();
		fsx::write_json_atomic(&dir.join(format!("{deadline_id}.json")), &json!({ "version": 4, "deadlineId": deadline_id, "versions": listed, "messages": [], "rules": [] })).unwrap();
		for n in pdfs {
			fsx::write_atomic(&dir.join(format!("{deadline_id}-versions")).join(format!("v{n}.pdf")), format!("%PDF-v{n}").as_bytes(), None).unwrap();
		}
		dir
	}

	/// The space's files that came from a sheet.
	fn moved(app: &App, space_id: &str) -> Vec<Json> {
		app.stores.spaces.get_space(space_id).unwrap()["files"].items().iter().filter(|f| f["fromSheet"].as_str().is_some()).cloned().collect()
	}

	fn bytes_of(app: &App, space_id: &str, file: &Json) -> Vec<u8> {
		std::fs::read(app.stores.spaces.files_dir(space_id).unwrap().join(file["path"].str_or_empty())).unwrap()
	}

	fn marked(app: &App) -> bool {
		moved_already(app).unwrap()
	}

	fn remembered(app: &App, space_id: &str) -> Vec<String> {
		app.stores.spaces.get_space(space_id).unwrap()["movedSheets"].items().iter().filter_map(Json::as_str).map(str::to_owned).collect()
	}

	fn backups(app: &App) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(&app.paths.data).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(BACKUP_PREFIX)).collect();
		names.sort();
		names
	}

	/// Every file under `dir` with its bytes, by path from `dir`.
	fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
		let mut out = Vec::new();
		let mut stack = vec![dir.to_owned()];
		while let Some(at) = stack.pop() {
			for entry in std::fs::read_dir(&at).unwrap().map(Result::unwrap) {
				if entry.file_type().unwrap().is_dir() {
					stack.push(entry.path());
				} else {
					out.push((entry.path().strip_prefix(dir).unwrap().to_string_lossy().into_owned(), std::fs::read(entry.path()).unwrap()));
				}
			}
		}
		out.sort();
		out
	}

	#[cfg(unix)]
	fn set_mode(path: &Path, mode: u32) {
		use std::os::unix::fs::PermissionsExt;
		std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
	}

	#[test]
	fn a_sheet_becomes_a_file_in_its_space_and_everything_old_stays() {
		let root = scratch_dir("old-sheets-move");
		let app = test_app(&root);
		patch_settings_section(&app, "general", &json!({ "sounds": false })).unwrap();
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm 2"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1, 2], &[1, 2]);
		fsx::write_atomic(&sheets.join(format!("{}-files", deadlines[0])).join("pic.png"), b"png", None).unwrap();
		let old_sheets = listing(&sheets);
		let old_record = std::fs::read(app.paths.spaces.join(&space_id).join("space.json")).unwrap();
		let old_settings = std::fs::read(&app.paths.settings_file).unwrap();

		assert_eq!(move_old_sheets(&app), 1);

		let files = moved(&app, &space_id);
		assert_eq!(files.len(), 1);
		let from = format!("{space_id}/{}", deadlines[0]);
		let file = &files[0];
		assert_eq!(
			(file["name"].as_str(), file["kind"].as_str(), file["written"].as_bool(), file["fromSheet"].as_str(), file.get("madeFrom")),
			(Some("Midterm 2 cheat sheet.pdf"), Some("info"), Some(true), Some(from.as_str()), None)
		);
		assert_eq!(bytes_of(&app, &space_id, file), b"%PDF-v2", "the newest version");
		assert_eq!(listing(&sheets), old_sheets, "the old sheet is neither changed nor deleted");
		assert!(marked(&app));

		let backup = app.paths.data.join(format!("{BACKUP_PREFIX}{VERSION}"));
		let kept = backup.join("spaces").join(&space_id);
		assert_eq!(listing(&kept.join("cheat-sheets")), old_sheets, "the backup holds the whole sheet");
		assert_eq!(std::fs::read(kept.join("space.json")).unwrap(), old_record, "and the space as it was before");
		assert_eq!(std::fs::read(backup.join("settings.json")).unwrap(), old_settings, "and settings, which the marker rewrites");
	}

	#[test]
	fn a_sheet_whose_deadline_was_removed_or_undone_becomes_a_file() {
		let root = scratch_dir("old-sheets-deadline-gone");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm", "HW 6"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		write_sheet(&app, &space_id, &deadlines[1], &[1, 2], &[1, 2]);
		// Removed by the learner or the teacher, and undone the way a check's Undo removes a deadline it added.
		crate::spaces::remove_space_deadline(&app, &space_id, &deadlines[0]).unwrap();
		let added = app.stores.spaces.get_space(&space_id).unwrap()["deadlines"].items().iter().find(|d| d["id"].as_str() == Some(deadlines[1].as_str())).unwrap().clone();
		assert!(app.stores.spaces.restore_deadline(&space_id, &deadlines[1], &added, None, None, None).unwrap());
		assert!(app.stores.spaces.get_space(&space_id).unwrap()["deadlines"].items().is_empty());
		assert!(sheets.join(format!("{}.json", deadlines[0])).is_file() && sheets.join(format!("{}.json", deadlines[1])).is_file(), "the records stay");

		assert_eq!(move_old_sheets(&app), 2);
		let files = moved(&app, &space_id);
		let of = |deadline: &str| files.iter().find(|f| f["fromSheet"].as_str() == Some(format!("{space_id}/{deadline}").as_str())).cloned().unwrap();
		let (removed, undone) = (of(&deadlines[0]), of(&deadlines[1]));
		let mut names = [removed["name"].str_or_empty(), undone["name"].str_or_empty()];
		names.sort_unstable();
		assert_eq!(names, ["Cheat sheet (2).pdf", "Cheat sheet.pdf"], "the deadline's name is gone with it");
		assert_eq!((bytes_of(&app, &space_id, &removed), bytes_of(&app, &space_id, &undone)), (b"%PDF-v1".to_vec(), b"%PDF-v2".to_vec()));
		assert!(marked(&app));
	}

	#[test]
	fn building_a_moved_sheet_again_by_its_name_replaces_its_file() {
		let root = scratch_dir("old-sheets-rebuilt");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm 2"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1);
		let before = moved(&app, &space_id)[0].clone();
		let rebuilt = root.join("made").join("CSE 21").join("Midterm 2 cheat sheet.pdf");
		fsx::write_atomic(&rebuilt, b"%PDF-rebuilt", None).unwrap();
		let (file, replaced) = add_made_file(&app, &space_id, &rebuilt.to_string_lossy(), "made/CSE 21/Midterm 2 cheat sheet.tex", FileKind::Info).unwrap();
		assert!(replaced, "as the teacher's prompt says");
		assert_eq!((&file["id"], &file["fromSheet"]), (&before["id"], &before["fromSheet"]));
		assert_eq!(bytes_of(&app, &space_id, &file), b"%PDF-rebuilt");
		assert_eq!(moved(&app, &space_id).len(), 1);
	}

	#[test]
	fn the_newest_version_whose_pdf_is_there_is_moved() {
		let root = scratch_dir("old-sheets-newest");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Final"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1, 2, 3, 4], &[1, 2]);
		fsx::write_atomic(&sheets.join(format!("{}-versions", deadlines[0])).join("v3.pdf"), b"", None).unwrap();
		assert_eq!(move_old_sheets(&app), 1);
		assert_eq!(bytes_of(&app, &space_id, &moved(&app, &space_id)[0]), b"%PDF-v2", "the newest PDF that is there and not empty");
	}

	#[test]
	fn names_are_safe_on_every_disk_and_keep_their_ending() {
		let root = scratch_dir("old-sheets-safe-names");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Quiz 2: Logic", "What is a group?"]);
		for deadline in &deadlines {
			write_sheet(&app, &space_id, deadline, &[1], &[1]);
		}
		assert_eq!(move_old_sheets(&app), 2);
		let mut names: Vec<String> = moved(&app, &space_id).iter().map(|f| f["name"].str_or_empty().to_owned()).collect();
		names.sort();
		assert_eq!(names, ["Quiz 2- Logic cheat sheet.pdf", "What is a group- cheat sheet.pdf"]);
		assert!(moved(&app, &space_id).iter().all(|f| bytes_of(&app, &space_id, f) == b"%PDF-v1"), "each written under its name");

		let long = "Ä".repeat(200);
		let name = sheet_name(&json!({ "deadlines": [{ "id": "ddl_long", "name": long.as_str() }] }), "ddl_long");
		assert_eq!(name, format!("{} cheat sheet.pdf", "Ä".repeat(NAME_BYTES / 2)), "cut at a character, with its ending kept");
	}

	#[test]
	fn each_file_gets_a_name_no_other_file_in_its_space_has() {
		let root = scratch_dir("old-sheets-names");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["HW 1/2", "Final"]);
		let copied = |id: &str, name: &str| json!({ "id": id, "origin": "copied", "name": name, "path": format!("{id}/{name}"), "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" });
		// A copied .tex and a copied PDF of the same name stem are one item, so that name is taken too.
		app.stores.spaces.save_files(&space_id, vec![copied("f1", "final CHEAT sheet.pdf"), copied("f2", "CSE 21 cheat sheet.tex")], &[]).unwrap();
		for id in [deadlines[0].as_str(), deadlines[1].as_str(), SPACE_SHEET_ID, "ddl_gone1", "ddl_gone2"] {
			write_sheet(&app, &space_id, id, &[1], &[1]);
		}
		assert_eq!(move_old_sheets(&app), 5);
		let mut names: Vec<(String, String)> = moved(&app, &space_id).iter().map(|f| (f["fromSheet"].str_or_empty().rsplit('/').next().unwrap().to_owned(), f["name"].str_or_empty().to_owned())).collect();
		names.sort();
		let mut want = vec![
			(deadlines[0].clone(), "HW 1-2 cheat sheet.pdf".to_owned()),
			(deadlines[1].clone(), "Final cheat sheet (2).pdf".to_owned()),
			(SPACE_SHEET_ID.to_owned(), "CSE 21 cheat sheet (2).pdf".to_owned()),
			("ddl_gone1".to_owned(), "Cheat sheet.pdf".to_owned()),
			("ddl_gone2".to_owned(), "Cheat sheet (2).pdf".to_owned()),
		];
		want.sort();
		assert_eq!(names, want);
	}

	#[test]
	fn a_name_taken_with_its_accent_stored_apart_is_taken() {
		let root = scratch_dir("old-sheets-accents");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["\u{dc}bung"]);
		let name = "U\u{308}bung cheat sheet.pdf";
		let file = json!({ "id": "f1", "origin": "copied", "name": name, "path": format!("f1/{name}"), "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" });
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1);
		assert_eq!(moved(&app, &space_id)[0]["name"].as_str(), Some("\u{dc}bung cheat sheet (2).pdf"));
	}

	#[test]
	fn a_move_stopped_before_its_marker_adds_nothing_twice() {
		let root = scratch_dir("old-sheets-again");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1);
		let from = format!("{space_id}/{}", deadlines[0]);
		assert_eq!(remembered(&app, &space_id), [from.as_str()], "remembered in the save that listed the file");
		// As if the app stopped after the list was saved and before the marker.
		patch_settings_section(&app, "general", &json!({ "sheetsMoved": false })).unwrap();
		assert_eq!(move_old_sheets(&app), 0);
		assert_eq!(moved(&app, &space_id).len(), 1);
		assert_eq!(remembered(&app, &space_id), [from]);
		assert!(marked(&app));
		assert_eq!(backups(&app).len(), 1, "one backup, made once");
		// Once marked, the sheets are not read again.
		write_sheet(&app, &space_id, SPACE_SHEET_ID, &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 0);
	}

	#[test]
	fn a_damaged_record_is_left_as_it_is_and_the_marker_waits() {
		let root = scratch_dir("old-sheets-damaged");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm", "Final"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let damaged = sheets.join(format!("{}.json", deadlines[1]));
		fsx::write_text_atomic(&damaged, "{ nope").unwrap();
		assert_eq!(move_old_sheets(&app), 1, "the readable sheet still moves");
		assert_eq!(std::fs::read_to_string(&damaged).unwrap(), "{ nope", "never set aside");
		assert!(!marked(&app), "the next start tries again");
		write_sheet(&app, &space_id, &deadlines[1], &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1);
		assert!(marked(&app));
	}

	#[test]
	fn a_moved_file_the_learner_removes_never_comes_back() {
		let root = scratch_dir("old-sheets-removed");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm", "Final"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let damaged = sheets.join(format!("{}.json", deadlines[1]));
		fsx::write_text_atomic(&damaged, "{ nope").unwrap();
		assert_eq!(move_old_sheets(&app), 1);
		assert!(!marked(&app), "the damaged record holds the marker back");

		let record = app.stores.spaces.get_space(&space_id).unwrap();
		drop_file(&app, &record, &moved(&app, &space_id)[0], true);
		assert!(moved(&app, &space_id).is_empty());
		assert_eq!(move_old_sheets(&app), 0, "the next start does not bring it back");
		assert!(moved(&app, &space_id).is_empty() && !marked(&app));

		// A remembered sheet is skipped before its record is read, so one broken since holds nothing.
		fsx::write_text_atomic(&sheets.join(format!("{}.json", deadlines[0])), "{ broken").unwrap();
		write_sheet(&app, &space_id, &deadlines[1], &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1);
		assert_eq!(moved(&app, &space_id).iter().map(|f| f["name"].str_or_empty().to_owned()).collect::<Vec<_>>(), ["Final cheat sheet.pdf"]);
		assert!(marked(&app));
	}

	#[test]
	fn a_trip_back_to_an_older_godspeed_moves_no_kept_sheet_twice() {
		let root = scratch_dir("old-sheets-older-build");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm", "Final"]);
		for deadline in &deadlines {
			write_sheet(&app, &space_id, deadline, &[1], &[1]);
		}
		assert_eq!(move_old_sheets(&app), 2);
		// What 0.6.87 saves: the space without the fields it does not know (each file entry kept
		// whole, `fromSheet` with it), and settings without `sheetsMoved`.
		app.stores
			.spaces
			.rewrite_space(&space_id, |record| {
				let mut older = record.clone();
				older.as_obj_mut().unwrap().remove("movedSheets");
				older
			})
			.unwrap();
		patch_settings_section(&app, "general", &json!({ "sheetsMoved": null })).unwrap();
		assert!(!marked(&app) && remembered(&app, &space_id).is_empty());
		let space_file = app.paths.spaces.join(&space_id).join("space.json");
		let before = std::fs::read(&space_file).unwrap();

		assert_eq!(move_old_sheets(&app), 0, "a sheet whose file is still listed moves again");
		assert_eq!(std::fs::read(&space_file).unwrap(), before, "the space is not written");
		assert_eq!(moved(&app, &space_id).len(), 2);
		assert!(marked(&app));
	}

	#[test]
	fn a_lost_settings_file_brings_back_no_removed_sheet() {
		let root = scratch_dir("old-sheets-lost-settings");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm", "Final"]);
		for deadline in &deadlines {
			write_sheet(&app, &space_id, deadline, &[1], &[1]);
		}
		assert_eq!(move_old_sheets(&app), 2);
		assert!(marked(&app));
		let record = app.stores.spaces.get_space(&space_id).unwrap();
		let midterm = moved(&app, &space_id).into_iter().find(|f| f["name"].as_str() == Some("Midterm cheat sheet.pdf")).unwrap();
		drop_file(&app, &record, &midterm, true);
		let space_file = app.paths.spaces.join(&space_id).join("space.json");
		let before = std::fs::read(&space_file).unwrap();

		// Settings deleted, or damaged and set aside: the marker is gone with them.
		std::fs::remove_file(&app.paths.settings_file).unwrap();
		assert_eq!(move_old_sheets(&app), 0);
		assert_eq!(std::fs::read(&space_file).unwrap(), before, "the space is not written");
		assert_eq!(moved(&app, &space_id).iter().map(|f| f["name"].str_or_empty().to_owned()).collect::<Vec<_>>(), ["Final cheat sheet.pdf"]);
		assert!(marked(&app));
	}

	#[test]
	fn sheets_that_can_never_move_are_left_and_the_marker_is_written() {
		let root = scratch_dir("old-sheets-never");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Newer", "Never made", "Lost"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		fsx::write_json_atomic(&sheets.join(format!("{}.json", deadlines[0])), &json!({ "version": 9, "deadlineId": deadlines[0], "versions": [{ "n": 1.0 }] })).unwrap();
		fsx::write_json_atomic(&sheets.join(format!("{}.json", deadlines[1])), &json!({ "version": 2, "deadlineId": deadlines[1], "messages": [] })).unwrap();
		let lost = write_sheet(&app, &space_id, &deadlines[2], &[1, 2], &[]);
		fsx::write_atomic(&lost.join(format!("{}-versions", deadlines[2])).join("v2.pdf"), b"", None).unwrap();
		assert_eq!(move_old_sheets(&app), 0);
		assert!(moved(&app, &space_id).is_empty());
		assert!(marked(&app), "none of them can move on a later start either");
	}

	#[test]
	fn a_space_that_cannot_be_read_holds_its_sheets_and_the_marker() {
		let root = scratch_dir("old-sheets-torn");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let torn = app.paths.spaces.join("spc_torn").join("space.json");
		fsx::write_text_atomic(&torn, "{oops").unwrap();
		write_sheet(&app, "spc_torn", "ddl_x", &[1], &[1]);
		assert_eq!(move_old_sheets(&app), 1, "the readable space's sheet still moves");
		assert_eq!(std::fs::read_to_string(&torn).unwrap(), "{oops");
		let kept = app.paths.data.join(format!("{BACKUP_PREFIX}{VERSION}")).join("spaces").join("spc_torn");
		assert_eq!(std::fs::read_to_string(kept.join("space.json")).unwrap(), "{oops", "its record is in the backup too");
		assert!(!marked(&app), "its sheet waits for a later start");
		assert_eq!(move_old_sheets(&app), 0, "and is tried again there");
		assert!(!marked(&app));
	}

	#[test]
	fn a_space_folder_with_no_record_keeps_its_sheets_and_the_marker_is_written() {
		let root = scratch_dir("old-sheets-no-record");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let left = write_sheet(&app, "spc_left", "ddl_x", &[1], &[1]);
		let before = listing(&left);
		assert_eq!(move_old_sheets(&app), 1);
		assert_eq!(listing(&left), before, "left where it is");
		assert!(!app.paths.spaces.join("spc_left").join("space.json").exists(), "no space is made for it");
		assert!(marked(&app), "it can never move, so it does not hold the marker");
	}

	#[cfg(unix)]
	#[test]
	fn a_sheets_folder_that_cannot_be_listed_holds_the_whole_move() {
		let root = scratch_dir("old-sheets-unlisted");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		let (other, other_deadlines) = space_with(&app, "Algebra", &["Quiz"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let hidden = write_sheet(&app, &other, &other_deadlines[0], &[1], &[1]);
		set_mode(&hidden, 0o000);
		let moved_now = move_old_sheets(&app);
		set_mode(&hidden, 0o755);
		assert_eq!(moved_now, 0);
		assert!(moved(&app, &space_id).is_empty() && backups(&app).is_empty() && !marked(&app), "nothing happens while one space's sheets are unknown");
		assert_eq!(move_old_sheets(&app), 2);
	}

	#[cfg(unix)]
	#[test]
	fn a_failed_backup_changes_nothing() {
		let root = scratch_dir("old-sheets-backup");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		let sheets = write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let unreadable = sheets.join(format!("{}-files", deadlines[0])).join("pic.png");
		fsx::write_atomic(&unreadable, b"png", None).unwrap();
		set_mode(&unreadable, 0o000);
		let record = std::fs::read(app.paths.spaces.join(&space_id).join("space.json")).unwrap();

		let why = back_up(&app, &spaces_with_old_sheets(&app.stores.spaces).unwrap()).unwrap_err();
		let moved_now = move_old_sheets(&app);
		set_mode(&unreadable, 0o644);

		assert!(why.contains(&format!("copyfile '{}'", unreadable.display())), "the log names the file: {why}");
		assert_eq!(moved_now, 0);
		assert_eq!(std::fs::read(app.paths.spaces.join(&space_id).join("space.json")).unwrap(), record, "the space is untouched");
		assert!(std::fs::read_dir(app.stores.spaces.files_dir(&space_id).unwrap()).map_or(true, |mut dir| dir.next().is_none()), "no file was copied in");
		assert!(backups(&app).is_empty(), "no backup, whole or partial");
		assert!(!marked(&app));
		assert_eq!(move_old_sheets(&app), 1, "the next start makes the backup and moves the sheet");
	}

	#[cfg(unix)]
	#[test]
	fn a_space_that_cannot_take_its_file_waits_and_the_rest_move() {
		let root = scratch_dir("old-sheets-unwritable");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		let (other, other_deadlines) = space_with(&app, "Algebra", &["Quiz"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		write_sheet(&app, &other, &other_deadlines[0], &[1], &[1]);
		let files = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&files).unwrap();
		set_mode(&files, 0o555);
		let moved_now = move_old_sheets(&app);
		set_mode(&files, 0o755);
		assert_eq!(moved_now, 1);
		assert_eq!((moved(&app, &space_id).len(), moved(&app, &other).len()), (0, 1));
		assert!(!marked(&app), "the sheet that was not copied waits");
		assert_eq!(move_old_sheets(&app), 1);
		assert!(marked(&app));
	}

	#[cfg(unix)]
	#[test]
	fn a_file_list_that_cannot_be_saved_leaves_no_copy_behind() {
		let root = scratch_dir("old-sheets-unsaved");
		let app = test_app(&root);
		let (space_id, deadlines) = space_with(&app, "CSE 21", &["Midterm"]);
		write_sheet(&app, &space_id, &deadlines[0], &[1], &[1]);
		let folder = app.paths.spaces.join(&space_id);
		let files = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&files).unwrap();
		let record = std::fs::read(folder.join("space.json")).unwrap();
		// The copy goes into files/, which stays writable; the record next to it cannot be replaced.
		set_mode(&folder, 0o555);
		let moved_now = move_old_sheets(&app);
		set_mode(&folder, 0o755);
		assert_eq!(moved_now, 0);
		assert_eq!(std::fs::read(folder.join("space.json")).unwrap(), record);
		assert_eq!(std::fs::read_dir(&files).unwrap().count(), 0, "the copy was taken back");
		assert!(!marked(&app));
		assert_eq!(move_old_sheets(&app), 1);
	}

	#[tokio::test]
	async fn the_moved_files_start_no_teacher_run() {
		let root = scratch_dir("old-sheets-no-run");
		let app = test_app(&root);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		app.stores.spaces.save_files(&space_id, vec![json!({ "id": "f1", "origin": "copied", "name": "Notes.md", "path": "f1/Notes.md", "kind": "study", "contentFp": "x", "status": "ready", "addedAt": "2026-11-01T10:00:00.000Z" })], &[]).unwrap();
		let exam = app.stores.spaces.add_deadline(&space_id, &json!({ "kind": "exam", "name": "Midterm", "date": "2099-03-02", "fileIds": ["f1"] })).unwrap()["id"].str_or_empty().to_owned();
		fsx::write_json_atomic(&app.paths.data.join("deadline-requests.json"), &json!({ "version": 1, "since": "2026-11-02T00:00:00.000Z", "asked": [] })).unwrap();
		write_sheet(&app, &space_id, &exam, &[1], &[1]);
		let pending = |app: &Arc<App>| !pending_checks_in(app, &[app.stores.spaces.get_space(&space_id).unwrap()]).is_empty();
		assert!(!pending(&app), "nothing to check before the move");

		assert_eq!(move_old_sheets(&app), 1);
		let file_id = moved(&app, &space_id)[0]["id"].str_or_empty().to_owned();
		// The sheet's text, saved before the queue first runs: the test's PDF holds no page to read.
		let fp = gs_base::hash::sha256_hex(&bytes_of(&app, &space_id, &moved(&app, &space_id)[0]))[..16].to_owned();
		write_cached_text(&app, &space_id, &file_id, "Midterm cheat sheet.pdf", &fp, "--- Page 1 ---\nInduction");
		let status = || app.stores.spaces.get_space(&space_id).unwrap()["files"].items().iter().find(|f| f["id"].as_str() == Some(file_id.as_str())).unwrap()["status"].clone();
		for _ in 0..400 {
			if status() == json!("ready") {
				break;
			}
			clock::sleep(10).await;
		}
		assert_eq!(status(), json!("ready"), "read on this computer");
		assert!(agent.sent().is_empty(), "the agent was never opened: {:?}", agent.sent());
		assert!(!pending(&app), "a file the teacher made asks for no check");
		// The same file not marked as the teacher's would ask for one, so the check above can see.
		patch_file(&app, &space_id, &file_id, &[("written", None)]);
		assert!(pending(&app));
	}
}
