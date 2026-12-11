//! Cheat sheets an older godspeed saved, read for their one-time move into space files:
//! `data/spaces/<id>/cheat-sheets/<deadline id>.json`, with the PDFs it made in
//! `<deadline id>-versions/v<n>.pdf` and what was sent in its chat in `<deadline id>-files/`.
//! Read only: a record that does not parse is reported by its file name and left as it is, since
//! setting it aside would hide the learner's sheet from the next try. A folder that cannot be
//! listed is an error, never an empty list. Listed through the space store, so a data/classes
//! folder from before the rename has moved over first.

use std::io;
use std::path::{Path, PathBuf};

use gs_base::fsx;
use gs_core::contracts::space::is_space_id;
use gs_json::{Json, parse};

use crate::spaces::SpaceStore;

/// One saved sheet.
pub struct OldSheet {
	/// The deadline id, or "space" for a sheet on the whole space.
	pub deadline_id: String,
	/// The record, or why it could not be read.
	pub record: Result<Json, String>,
	folder: PathBuf,
}

impl OldSheet {
	/// Version `n`'s PDF, when it is there and not empty.
	pub fn version_pdf(&self, n: u64) -> Option<PathBuf> {
		let path = self.folder.join(format!("{}-versions", self.deadline_id)).join(format!("v{n}.pdf"));
		path.metadata().is_ok_and(|meta| meta.is_file() && meta.len() > 0).then_some(path)
	}

	/// The record and the folders beside it that exist: everything a backup of the sheet holds.
	pub fn paths(&self) -> Vec<PathBuf> {
		let id = &self.deadline_id;
		[format!("{id}.json"), format!("{id}-files"), format!("{id}-versions")].into_iter().map(|name| self.folder.join(name)).filter(|path| path.exists()).collect()
	}
}

/// A space folder that holds sheets.
pub struct SheetSpace {
	pub id: String,
	pub sheets: Vec<OldSheet>,
	/// Whether the folder has a space record file at all, readable or not.
	pub has_record: bool,
	folder: PathBuf,
}

impl SheetSpace {
	/// The files directly in the space's folder: its record, under whichever name it has.
	pub fn record_files(&self) -> io::Result<Vec<PathBuf>> {
		let listed = |err: io::Error| fsx::with_path(err, "scandir", &self.folder);
		let mut files = Vec::new();
		for entry in std::fs::read_dir(&self.folder).map_err(listed)? {
			let entry = entry.map_err(listed)?;
			if entry.file_type().map_err(|err| fsx::with_path(err, "lstat", &entry.path()))?.is_file() {
				files.push(entry.path());
			}
		}
		files.sort();
		Ok(files)
	}
}

/// Every space folder with a sheets folder, each with its sheets by deadline id. A space whose
/// record cannot be read, or is gone, is listed too, so its sheets are never missed.
pub fn spaces_with_old_sheets(store: &SpaceStore) -> Result<Vec<SheetSpace>, String> {
	let root = store.root();
	let Some(names) = folder_names(root)? else { return Ok(Vec::new()) };
	let mut spaces = Vec::new();
	for id in names.into_iter().filter(|name| is_space_id(name)) {
		let folder = root.join(&id);
		if let Some(sheets) = old_sheets(&folder.join("cheat-sheets"))? {
			let has_record = store.existing_record_file(&id).is_some();
			spaces.push(SheetSpace { id, sheets, has_record, folder });
		}
	}
	Ok(spaces)
}

/// The names in `folder`, sorted; None when it is not there.
fn folder_names(folder: &Path) -> Result<Option<Vec<String>>, String> {
	let listed = |err: io::Error| fsx::node_error_message(&err, "scandir", folder);
	let entries = match std::fs::read_dir(folder) {
		Ok(entries) => entries,
		Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
		Err(err) => return Err(listed(err)),
	};
	let mut names = Vec::new();
	for entry in entries {
		names.push(entry.map_err(listed)?.file_name().to_string_lossy().into_owned());
	}
	names.sort();
	Ok(Some(names))
}

/// The sheets saved in a space's sheets folder; None when it has none.
fn old_sheets(folder: &Path) -> Result<Option<Vec<OldSheet>>, String> {
	let Some(names) = folder_names(folder)? else { return Ok(None) };
	let sheets = names
		.iter()
		.filter_map(|name| Some((name, name.strip_suffix(".json").filter(|id| !id.is_empty() && !id.starts_with('.'))?)))
		.map(|(name, deadline_id)| {
			let file = folder.join(name);
			let record = fsx::read_text(&file).map_err(|err| fsx::node_error_message(&err, "open", &file)).and_then(|raw| parse(&raw).map_err(|err| format!("{} is not valid JSON: {err}", file.display())));
			OldSheet { deadline_id: deadline_id.to_owned(), record, folder: folder.to_owned() }
		})
		.collect();
	Ok(Some(sheets))
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;
	use gs_base::events::Events;
	use gs_base::ids;
	use gs_base::locks::Locks;

	use super::*;

	const SPACE: &str = "cls_cvq4t7in_101dfecb";

	struct Scratch {
		paths: Paths,
		root: PathBuf,
	}

	impl Scratch {
		fn new() -> Scratch {
			let root = std::env::temp_dir().join(format!("gs-old-sheets-{}", ids::uuid()));
			Scratch { paths: Paths::new(root.clone(), root.clone(), root.clone(), root.clone()), root }
		}

		/// A fresh store each time, as at each start.
		fn listed(&self) -> Result<Vec<SheetSpace>, String> {
			spaces_with_old_sheets(&SpaceStore::new(&self.paths, &Events::new(), &Locks::new()))
		}

		fn sheets(&self) -> PathBuf {
			self.paths.spaces.join(SPACE).join("cheat-sheets")
		}
	}

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.root);
		}
	}

	#[test]
	fn only_spaces_with_a_sheets_folder_are_listed() {
		let scratch = Scratch::new();
		assert!(scratch.listed().unwrap().is_empty(), "no spaces folder yet");
		fsx::write_text_atomic(&scratch.paths.spaces.join("cls_plain").join("space.json"), "{}").unwrap();
		fsx::write_text_atomic(&scratch.paths.spaces.join("not a space").join("cheat-sheets").join("ddl_x.json"), "{}").unwrap();
		std::fs::create_dir_all(scratch.sheets()).unwrap();
		let spaces = scratch.listed().unwrap();
		assert_eq!(spaces.iter().map(|s| (s.id.as_str(), s.sheets.len(), s.has_record)).collect::<Vec<_>>(), [(SPACE, 0, false)]);
	}

	#[test]
	fn sheets_still_in_the_folder_from_before_the_rename_are_found() {
		let scratch = Scratch::new();
		let old = scratch.paths.data.join("classes").join(SPACE);
		fsx::write_text_atomic(&old.join("class.json"), "{}").unwrap();
		fsx::write_text_atomic(&old.join("cheat-sheets").join("ddl_mid.json"), "{}").unwrap();
		let spaces = scratch.listed().unwrap();
		assert_eq!(spaces.iter().map(|s| (s.id.as_str(), s.sheets.len(), s.has_record)).collect::<Vec<_>>(), [(SPACE, 1, true)]);
		assert!(scratch.sheets().join("ddl_mid.json").is_file(), "moved over with its space");
	}

	#[test]
	fn each_record_is_listed_with_its_pdfs_and_a_damaged_one_stays_where_it_is() {
		let scratch = Scratch::new();
		let dir = scratch.sheets();
		fsx::write_text_atomic(&dir.join("ddl_mid.json"), r#"{"version":4,"deadlineId":"ddl_mid","versions":[{"n":1},{"n":2}]}"#).unwrap();
		fsx::write_atomic(&dir.join("ddl_mid-versions").join("v2.pdf"), b"%PDF-2", None).unwrap();
		fsx::write_atomic(&dir.join("ddl_mid-versions").join("v3.pdf"), b"", None).unwrap();
		fsx::write_atomic(&dir.join("ddl_mid-files").join("pic.png"), b"png", None).unwrap();
		fsx::write_text_atomic(&dir.join("space.json"), r#"{"version":4,"deadlineId":"space","versions":[]}"#).unwrap();
		fsx::write_text_atomic(&dir.join("ddl_bad.json"), "{ nope").unwrap();
		fsx::write_text_atomic(&dir.join("ddl_old.json.corrupt-1"), "{}").unwrap();
		fsx::write_text_atomic(&scratch.paths.spaces.join(SPACE).join("space.json"), "{}").unwrap();

		let spaces = scratch.listed().unwrap();
		let sheets = &spaces[0].sheets;
		let ids: Vec<&str> = sheets.iter().map(|s| s.deadline_id.as_str()).collect();
		assert_eq!(ids, ["ddl_bad", "ddl_mid", "space"], "a file set aside earlier is not a sheet");
		let bad = &sheets[0];
		assert!(bad.record.as_ref().is_err_and(|why| why.contains("ddl_bad.json is not valid JSON")), "{:?}", bad.record.as_ref().err());
		assert_eq!(std::fs::read_to_string(dir.join("ddl_bad.json")).unwrap(), "{ nope", "left as it is");

		let mid = &sheets[1];
		assert_eq!(mid.record.as_ref().unwrap()["versions"].items().len(), 2);
		assert_eq!(mid.version_pdf(2), Some(dir.join("ddl_mid-versions").join("v2.pdf")));
		assert_eq!(mid.version_pdf(1), None, "a version whose PDF is gone");
		assert_eq!(mid.version_pdf(3), None, "an empty PDF");
		assert_eq!(mid.paths(), [dir.join("ddl_mid.json"), dir.join("ddl_mid-files"), dir.join("ddl_mid-versions")]);
		assert_eq!(sheets[2].paths(), [dir.join("space.json")], "only what exists");
		assert_eq!(spaces[0].record_files().unwrap(), [scratch.paths.spaces.join(SPACE).join("space.json")]);
		assert!(spaces[0].has_record);
	}

	#[cfg(unix)]
	#[test]
	fn a_sheets_folder_that_cannot_be_listed_is_an_error() {
		use std::os::unix::fs::PermissionsExt;
		let scratch = Scratch::new();
		let dir = scratch.sheets();
		fsx::write_text_atomic(&dir.join("ddl_mid.json"), "{}").unwrap();
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
		let listed = scratch.listed();
		std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert!(listed.is_err_and(|why| why.starts_with("EACCES")));
	}
}
