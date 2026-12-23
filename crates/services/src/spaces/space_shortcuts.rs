//! The godspeed folder's spaces/ (space-shortcuts.ts): shortcuts to every space file, so the
//! learner (and their agent) can find them next to CLAUDE.md. Where each one goes is
//! gs_core::spaces::space_shortcuts. A manifest in .godspeed/shortcuts.json lists what this made,
//! and a sync only ever removes those, so anything else in spaces/ is left alone. Copies in the
//! app's data folder are made read-only on macOS and Linux (deleting them still works, since that
//! depends on the folder, not the file). Windows makes a hard link where a symlink is refused.

use std::collections::{BTreeSet, HashMap};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gs_base::events::EventKind;
use gs_base::tasks::detach;
use gs_base::{clock, fsx, text};
use gs_core::spaces::space_shortcuts::{README_NAME, readme_text, shortcut_layout};
use gs_json::{Json, Obj, json, stringify_pretty};

use super::space_card::space_file_path;
use crate::App;

/// How long after the last space change a sync waits (a burst of changes syncs once).
const SYNC_DELAY_MS: i64 = 2000;

fn manifest_path(folder: &Path) -> PathBuf {
	folder.join(".godspeed").join("shortcuts.json")
}

/// The links (`{ path, target, ino? }`) and folders the last sync made. The full paths are the ones
/// of the folder the manifest names, so in a folder the learner moved since then they are read as
/// the same places in `folder`.
fn read_manifest(folder: &Path) -> Result<(Vec<Json>, Vec<String>), String> {
	let file = manifest_path(folder);
	let Some(m) = fsx::load_json(&file).map_err(|err| fsx::node_error_message(&err, "open", &file))? else { return Ok((Vec::new(), Vec::new())) };
	// A manifest from before the folder was saved in it: its paths are used as they are.
	let written_for = m["folder"].as_str().map_or(folder, Path::new);
	let place_now = |path: &str| match Path::new(path).strip_prefix(written_for) {
		Ok(rest) => rest.iter().fold(folder.to_path_buf(), |at, part| at.join(part)).to_string_lossy().into_owned(),
		Err(_) => path.to_owned(),
	};
	let mut links = m["links"].as_arr().cloned().unwrap_or_default();
	for made in &mut links {
		let at = place_now(path_of(made));
		if let Some(path) = made.get_mut("path") {
			*path = Json::from(at);
		}
	}
	let dirs = m["dirs"].as_arr().map(|d| d.iter().map(|v| place_now(v.str_or_empty())).collect()).unwrap_or_default();
	Ok((links, dirs))
}

fn path_of(made: &Json) -> &str {
	made["path"].str_or_empty()
}

/// Still the link this made (not something the learner put there since).
fn still_ours(made: &Json) -> bool {
	let Ok(st) = std::fs::symlink_metadata(path_of(made)) else { return false };
	if st.file_type().is_symlink() {
		return true;
	}
	made["ino"].as_f64().is_some_and(|ino| st.is_file() && ino_of(Path::new(path_of(made))) == Some(ino))
}

/// A hard link whose target was replaced (an edited linked file) is stale.
fn up_to_date(made: &Json) -> Result<bool, String> {
	let target = made["target"].str_or_empty();
	match made["ino"].as_f64() {
		None => {
			let at = Path::new(path_of(made));
			let link = std::fs::read_link(at).map_err(|err| fsx::node_error_message(&err, "readlink", at))?;
			// Windows keeps the long-path prefix on targets over 260 characters.
			Ok(fsx::without_long_prefix(link).to_string_lossy() == target)
		}
		Some(ino) => Ok(ino_of(Path::new(target)) == Some(ino)),
	}
}

/// `fs.statSync(file).ino`, the number a hard link shares with its target.
#[cfg(unix)]
fn ino_of(file: &Path) -> Option<f64> {
	use std::os::unix::fs::MetadataExt;
	std::fs::metadata(file).ok().map(|st| st.ino() as f64)
}

#[cfg(windows)]
fn ino_of(file: &Path) -> Option<f64> {
	match file_id::get_low_res_file_id(file) {
		Ok(file_id::FileId::LowRes { file_index, .. }) => Some(file_index as f64),
		_ => None,
	}
}

/// What the manifest says of a shortcut that is about to be made.
#[cfg(unix)]
fn planned(target: &str, at: &str) -> Json {
	json!({ "path": at, "target": target })
}

/// What the manifest says of a shortcut that is about to be made. It may become a hard link, which
/// is known by the number it shares with its target.
#[cfg(windows)]
fn planned(target: &str, at: &str) -> Json {
	match ino_of(Path::new(target)) {
		Some(ino) => json!({ "path": at, "target": target, "ino": ino }),
		None => json!({ "path": at, "target": target }),
	}
}

/// Makes the shortcut: a symlink, which always works on macOS and Linux (an error fails the sync).
#[cfg(unix)]
fn link(target: &str, at: &str) -> Result<Option<Json>, String> {
	std::os::unix::fs::symlink(target, at).map_err(|err| format!("{err}, symlink '{target}' -> '{at}'"))?;
	Ok(Some(planned(target, at)))
}

/// Makes the shortcut: a symlink, or a hard link where Windows refuses one (it needs a privilege
/// or developer mode). None when neither can be made.
#[cfg(windows)]
fn link(target: &str, at: &str) -> Result<Option<Json>, String> {
	if std::os::windows::fs::symlink_file(target, at).is_ok() {
		return Ok(Some(json!({ "path": at, "target": target })));
	}
	if std::fs::hard_link(target, at).is_err() {
		return Ok(None);
	}
	Ok(ino_of(Path::new(at)).map(|ino| json!({ "path": at, "target": target, "ino": ino })))
}

fn read_only(file: &str) -> Result<(), String> {
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let st = std::fs::metadata(file).map_err(|err| fsx::node_error_message(&err, "stat", Path::new(file)))?;
		let mode = st.permissions().mode();
		if mode & 0o222 != 0 {
			std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode & !0o222)).map_err(|err| fsx::node_error_message(&err, "chmod", Path::new(file)))?;
		}
	}
	#[cfg(windows)]
	let _ = file;
	Ok(())
}

/// A file's real location, and whether it is the app's own copy.
struct Target {
	path: String,
	copied: bool,
}

/// The spaces as shortcuts see them (records with only their files that are on disk), with each
/// file's real location.
fn current_spaces(app: &App) -> (Vec<Json>, HashMap<String, Target>) {
	let mut spaces = Vec::new();
	let mut targets = HashMap::new();
	for summary in app.stores.spaces.list_spaces() {
		let Some(record) = app.stores.spaces.get_space(summary["id"].str_or_empty()) else { continue };
		let files: Vec<Json> = record["files"].items()
			.iter()
			.filter(|f| {
				let Some(p) = space_file_path(app, &record, f).filter(|p| Path::new(p).exists()) else { return false };
				targets.insert(f["id"].str_or_empty().to_owned(), Target { path: p, copied: f["origin"].str_or_empty() == "copied" });
				true
			})
			.cloned()
			.collect();
		spaces.push(json!({ "id": record["id"], "name": record["name"], "closed": record["closed"], "files": files }));
	}
	(spaces, targets)
}

/// Finder leaves this in any folder it opens, so a folder holding only it counts as empty.
const FINDER_FILE: &str = ".DS_Store";

/// Nothing in the folder but Finder's file (and with `deep`, folders that hold nothing either).
fn holds_nothing(dir: &Path, deep: bool) -> std::io::Result<bool> {
	for entry in std::fs::read_dir(dir)? {
		let entry = entry?;
		let kind = entry.file_type()?;
		let empty = if entry.file_name() == FINDER_FILE { kind.is_file() } else { deep && kind.is_dir() && holds_nothing(&entry.path(), true)? };
		if !empty {
			return Ok(false);
		}
	}
	Ok(true)
}

/// Removes `dir` when holds_nothing passes: Finder's files, then each folder with rmdir, never a
/// recursive remove, so a file saved meanwhile keeps its folder (rmdir fails).
fn remove_if_empty(dir: &Path, deep: bool) -> std::io::Result<()> {
	fn remove(d: &Path, deep: bool) -> std::io::Result<()> {
		for entry in std::fs::read_dir(d)? {
			let entry = entry?;
			let kind = entry.file_type()?;
			if entry.file_name() == FINDER_FILE && kind.is_file() {
				std::fs::remove_file(entry.path())?;
			} else if deep && kind.is_dir() {
				remove(&entry.path(), deep)?;
			}
		}
		std::fs::remove_dir(d)
	}
	if holds_nothing(dir, deep)? { remove(dir, deep) } else { Ok(()) }
}

/// A real folder, not a link to one.
fn is_real_dir(p: &Path) -> bool {
	std::fs::symlink_metadata(p).is_ok_and(|st| st.is_dir())
}

/// Makes `<folder>/spaces` match the spaces now: adds missing shortcuts, replaces changed ones,
/// and removes the ones this made that are gone, then any folder it made that is left empty. A
/// link that cannot be made fails the sync on macOS and Linux, and on Windows is listed in the
/// README. `clear` empties it (the learner picked another folder), and writes nothing in a folder
/// this never made shortcuts in, or one that is gone.
fn sync_shortcuts(app: &App, folder: &Path, clear: bool) -> Result<(), String> {
	let root = folder.join("spaces");
	// No manifest yet: a folder the learner just picked, whose own classes/ stays.
	let synced_before = manifest_path(folder).exists();
	if clear && !synced_before {
		return Ok(());
	}
	let (old_links, old_dirs) = read_manifest(folder)?;
	let (spaces, targets) = if clear { (Vec::new(), HashMap::new()) } else { current_spaces(app) };
	let mut want: Vec<(String, &Target)> = Vec::new();
	for s in shortcut_layout(&spaces) {
		let at = s.at.iter().fold(root.clone(), |p, part| p.join(part)).to_string_lossy().into_owned();
		if let Some(target) = targets.get(&s.file_id) {
			want.push((at, target));
		}
	}
	let wanted = |at: &str| want.iter().find(|(p, _)| p == at).map(|(_, t)| *t);

	let mut links: Vec<Json> = Vec::new();
	for made in old_links {
		if !still_ours(&made) {
			continue;
		}
		if wanted(path_of(&made)).is_some_and(|t| made["target"].as_str() == Some(t.path.as_str())) && up_to_date(&made)? {
			links.push(made);
		} else {
			fsx::remove_leftover(Path::new(path_of(&made)));
		}
	}

	let mut skipped: Vec<String> = Vec::new();
	let mut dirs: Vec<String> = Vec::new();
	// A folder the learner replaced with a link is theirs now.
	for dir in &old_dirs {
		if is_real_dir(Path::new(dir)) && !dirs.contains(dir) {
			dirs.push(dir.clone());
		}
	}
	respell_dirs(&root, want.iter().map(|(at, _)| Path::new(at)), &mut dirs);
	let known_dirs = dirs.len();
	if !want.is_empty() {
		add_missing_dirs(&root, &mut dirs);
	}
	let mut plan = links.clone();
	// Only an empty spot is planned, since what the learner put at one is not this app's to remove.
	for (at, target) in want.iter().filter(|(at, _)| std::fs::symlink_metadata(at).is_err()) {
		if let Some(parent) = Path::new(at).parent() {
			add_missing_dirs(parent, &mut dirs);
		}
		plan.push(planned(&target.path, at));
	}
	// Saved before anything is made, so what a sync that stops halfway made is still known.
	if plan.len() > links.len() || dirs.len() > known_dirs {
		save_manifest(folder, plan, dirs.clone())?;
	}
	for (at, target) in &want {
		if target.copied {
			read_only(&target.path)?;
		}
		// A shortcut that is up to date stays, and so does something the learner put at this spot.
		if std::fs::symlink_metadata(at).is_ok() {
			continue;
		}
		let at_path = Path::new(at);
		if let Some(parent) = at_path.parent() {
			std::fs::create_dir_all(parent).map_err(|err| fsx::node_error_message(&err, "mkdir", parent))?;
		}
		match link(&target.path, at)? {
			Some(made) => links.push(made),
			None => skipped.push(at_path.strip_prefix(&root).unwrap_or(at_path).to_string_lossy().into_owned()),
		}
	}

	// spaces/ was classes/ before the rename: its note goes with its shortcuts, so the folder this
	// made can be removed once it is empty.
	let old_root = folder.join("classes");
	if old_dirs.iter().any(|d| *d == old_root.to_string_lossy()) {
		let note = old_root.join(README_NAME);
		fsx::remove_if_present(&note, "rm")?;
	}

	let readme = root.join(README_NAME);
	if !want.is_empty() {
		fsx::write_text_atomic(&readme, &readme_text(&skipped)).map_err(|err| fsx::node_error_message(&err, "open", &readme))?;
	} else {
		fsx::remove_leftover(&readme);
	}
	// Deepest first, so a space folder empties before spaces/ itself.
	let mut by_depth = dirs.clone();
	by_depth.sort_by_key(|d| std::cmp::Reverse(text::len16(d)));
	for dir in by_depth {
		let prefix = format!("{dir}{MAIN_SEPARATOR}");
		if want.iter().any(|(p, _)| p.starts_with(&prefix)) {
			continue;
		}
		let _ = remove_if_empty(Path::new(&dir), false);
		dirs.retain(|d| *d != dir);
	}
	// An earlier sync dropped classes/ from the manifest when Finder's file kept it; it still goes
	// once nothing else is under it (or is left for the next sync).
	if synced_before && is_real_dir(&old_root) {
		let _ = remove_if_empty(&old_root, true);
	}
	save_manifest(folder, links, dirs)
}

fn save_manifest(folder: &Path, links: Vec<Json>, dirs: Vec<String>) -> Result<(), String> {
	let mut manifest = Obj::new();
	manifest.insert("folder", folder.to_string_lossy().into_owned());
	manifest.insert("links", links);
	manifest.insert("dirs", dirs);
	let file = manifest_path(folder);
	fsx::write_text_atomic(&file, &format!("{}\n", stringify_pretty(&Json::Obj(manifest), "\t"))).map_err(|err| fsx::node_error_message(&err, "open", &file))
}

/// Adds `dir` and its parents to `dirs`, those that are not there yet, the outermost first.
fn add_missing_dirs(dir: &Path, dirs: &mut Vec<String>) {
	if dir.exists() {
		return;
	}
	if let Some(parent) = dir.parent() {
		add_missing_dirs(parent, dirs);
	}
	let dir = dir.to_string_lossy().into_owned();
	if !dirs.contains(&dir) {
		dirs.push(dir);
	}
}

/// A space renamed only in letter case gets no new folder on a disk that takes both spellings for one
/// folder. So a folder in `dirs` that a wanted shortcut needs in another spelling is renamed, and
/// `dirs` names it that way: a later sync knows it as this app's.
fn respell_dirs<'a>(root: &Path, want: impl Iterator<Item = &'a Path>, dirs: &mut [String]) {
	// In this order a folder comes before those in it.
	let needed: BTreeSet<&Path> = want.flat_map(|at| at.ancestors().skip(1).take_while(|dir| *dir != root)).collect();
	for new in needed {
		let spelled = new.to_string_lossy();
		let one_folder = |old: &str| old != spelled && text::same_name(old, &spelled) && fsx::real_path(Path::new(old)).is_some_and(|at| fsx::real_path(new) == Some(at));
		let Some(old) = dirs.iter_mut().find(|old| one_folder(old)) else { continue };
		if let Err(err) = std::fs::rename(&old, new) {
			eprintln!("[space-shortcuts] couldn't rename {old} to {spelled}: {err}");
		}
		*old = spelled.into_owned();
	}
}

/// Syncs without ever failing: shortcuts are a convenience. One sync at a time: each reads and
/// rewrites the manifest, so two at once would lose the links the other made.
pub fn sync_shortcuts_safely(app: &App, folder: &Path, clear: bool) {
	let _one_at_a_time = app.spaces.shortcut_sync.lock();
	if let Err(err) = sync_shortcuts(app, folder, clear) {
		eprintln!("[space-shortcuts] sync failed: {err}");
	}
}

/// Re-syncs about 2 s after spaces change (a burst of changes syncs once), once per process.
/// `folder` is read on each sync, so moving the folder needs no restart.
pub(crate) fn watch_shortcuts(app: &Arc<App>, folder: impl Fn(&App) -> Option<PathBuf> + Send + 'static) {
	if app.spaces.shortcut_watch.swap(true, Ordering::SeqCst) {
		return;
	}
	let mut events = app.events.subscribe();
	let app = app.clone();
	detach("space-shortcuts", async move {
		let mut due: Option<i64> = None;
		loop {
			let timer = async {
				match due {
					Some(at) => clock::sleep(at - clock::now_ms()).await,
					None => std::future::pending().await,
				}
			};
			tokio::select! {
				event = events.recv() => match event {
					Some(event) if event.kind == EventKind::SpacesChanged => due = Some(clock::now_ms() + SYNC_DELAY_MS),
					Some(_) => {}
					None => return,
				},
				() = timer => {
					due = None;
					if let Some(f) = folder(&app) {
						sync_shortcuts_safely(&app, &f, false);
					}
				}
			}
		}
	});
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn a_sync_waits_for_the_one_running() {
		let root = scratch_dir("shortcuts-one");
		let app = test_app(&root);
		let folder = root.join("godspeed");
		let running = app.spaces.shortcut_sync.lock();
		let (syncing, at) = (app.clone(), folder.clone());
		let sync = std::thread::spawn(move || sync_shortcuts_safely(&syncing, &at, false));
		std::thread::sleep(std::time::Duration::from_millis(100));
		assert!(!manifest_path(&folder).exists());
		drop(running);
		sync.join().unwrap();
		assert!(manifest_path(&folder).exists());
	}

	fn write_manifest(folder: &Path, dirs: &[&Path]) {
		let dirs: Vec<Json> = dirs.iter().map(|d| Json::from(d.to_string_lossy().into_owned())).collect();
		fsx::write_text_atomic(&manifest_path(folder), &stringify_pretty(&json!({ "links": [], "dirs": dirs }), "\t")).unwrap();
	}

	fn put(file: &Path, text: &str) {
		fsx::write_text_atomic(file, text).unwrap();
	}

	#[test]
	fn a_freshly_picked_folder_keeps_its_own_classes_folder() {
		let root = scratch_dir("shortcuts-fresh");
		let app = test_app(&root);
		let folder = root.join("godspeed");
		put(&folder.join("classes").join(".DS_Store"), "finder");
		std::fs::create_dir_all(folder.join("classes").join("empty")).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert!(folder.join("classes").join(".DS_Store").exists() && folder.join("classes").join("empty").exists());
		// A later sync finds only Finder's file and empty folders there, so it goes.
		sync_shortcuts_safely(&app, &folder, false);
		assert!(!folder.join("classes").exists());
	}

	#[test]
	fn the_old_classes_folder_this_made_goes_with_its_note() {
		let root = scratch_dir("shortcuts-old-root");
		let app = test_app(&root);
		let folder = root.join("godspeed");
		let (old, space) = (folder.join("classes"), folder.join("classes").join("Algebra"));
		put(&old.join(README_NAME), "shortcuts");
		put(&old.join(".DS_Store"), "finder");
		put(&space.join(".DS_Store"), "finder");
		write_manifest(&folder, &[&old, &space]);
		sync_shortcuts_safely(&app, &folder, false);
		assert!(!old.exists());
		let (_, dirs) = read_manifest(&folder).unwrap();
		assert!(dirs.is_empty());
	}

	#[test]
	fn a_learner_file_keeps_the_old_classes_folder() {
		let root = scratch_dir("shortcuts-old-kept");
		let app = test_app(&root);
		let folder = root.join("godspeed");
		let old = folder.join("classes");
		put(&old.join(README_NAME), "shortcuts");
		put(&old.join("Algebra").join("mine.txt"), "the learner's own file");
		put(&old.join(".DS_Store"), "finder");
		write_manifest(&folder, &[&old]);
		sync_shortcuts_safely(&app, &folder, false);
		assert!(!old.join(README_NAME).exists());
		assert!(old.join("Algebra").join("mine.txt").exists() && old.join(".DS_Store").exists());
		sync_shortcuts_safely(&app, &folder, false);
		assert!(old.join("Algebra").join("mine.txt").exists());
	}

	#[test]
	#[cfg(unix)]
	fn a_folder_replaced_by_a_link_is_the_learners() {
		let root = scratch_dir("shortcuts-old-link");
		let app = test_app(&root);
		let folder = root.join("godspeed");
		let elsewhere = root.join("elsewhere");
		put(&elsewhere.join(".DS_Store"), "finder");
		std::fs::create_dir_all(&folder).unwrap();
		std::os::unix::fs::symlink(&elsewhere, folder.join("classes")).unwrap();
		write_manifest(&folder, &[&folder.join("classes")]);
		sync_shortcuts_safely(&app, &folder, false);
		assert!(std::fs::symlink_metadata(folder.join("classes")).unwrap().file_type().is_symlink());
		assert!(elsewhere.join(".DS_Store").exists());
		assert!(read_manifest(&folder).unwrap().1.is_empty());
	}

	/// An app with one space, "Linear Algebra", that holds one linked file, notes.md.
	fn app_with_a_note(root: &Path, closed: bool) -> Arc<App> {
		let linked = root.join("linked");
		put(&linked.join("notes.md"), "x");
		let file = json!({ "id": "f_a00000000001", "origin": "linked", "name": "notes.md", "path": "notes.md", "kind": "study", "contentFp": "", "status": "done", "addedAt": "2026-01-05T10:00:00.000Z" });
		let space = json!({
			"id": "cls_a", "name": "Linear Algebra", "description": "", "createdAt": "2026-01-05T10:00:00.000Z", "updatedAt": "2026-01-05T10:00:00.000Z",
			"closed": closed, "linkedFolder": linked.to_string_lossy(), "deadlines": [], "color": 1, "version": 11, "files": [file],
		});
		put(&root.join("data").join("spaces").join("cls_a").join("space.json"), &stringify_pretty(&space, "\t"));
		test_app(root)
	}

	#[test]
	fn a_folder_moved_on_the_disk_keeps_its_shortcuts_in_step() {
		let root = scratch_dir("shortcuts-moved");
		let app = app_with_a_note(&root, false);
		let (before, folder) = (root.join("godspeed"), root.join("moved"));
		sync_shortcuts_safely(&app, &before, false);
		let (made, _) = read_manifest(&before).unwrap();
		assert_eq!(made.len(), 1);
		let from_folder = Path::new(path_of(&made[0])).strip_prefix(&before).unwrap().to_path_buf();
		std::fs::rename(&before, &folder).unwrap();

		sync_shortcuts_safely(&app, &folder, false);
		let (links, dirs) = read_manifest(&folder).unwrap();
		assert_eq!(links.iter().map(|l| PathBuf::from(path_of(l))).collect::<Vec<_>>(), [folder.join(&from_folder)]);
		assert!(!dirs.is_empty() && dirs.iter().all(|d| Path::new(d).starts_with(&folder)));
		assert_eq!(std::fs::read_to_string(folder.join(&from_folder)).unwrap(), "x");

		put(&folder.join("spaces").join("mine.txt"), "the learner's own file");
		app.stores.spaces.save_files("cls_a", Vec::new(), &[]).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert!(std::fs::symlink_metadata(folder.join(&from_folder)).is_err(), "the shortcut of a removed file goes");
		assert!(!folder.join("spaces").join("Linear Algebra").exists());
		assert_eq!(std::fs::read_to_string(folder.join("spaces").join("mine.txt")).unwrap(), "the learner's own file");
	}

	/// The folder where the note goes keeps a sync from writing it, after the shortcuts are made.
	fn block_the_note(folder: &Path) -> PathBuf {
		let note = folder.join("spaces").join(README_NAME);
		std::fs::create_dir_all(note.join("in the way")).unwrap();
		note
	}

	#[test]
	fn what_a_sync_that_stopped_halfway_made_is_removed_later() {
		let root = scratch_dir("shortcuts-halfway");
		let app = app_with_a_note(&root, false);
		let folder = root.join("godspeed");
		let note = block_the_note(&folder);
		assert!(sync_shortcuts(&app, &folder, false).is_err());
		let space = folder.join("spaces").join("Linear Algebra");
		assert!(space.exists());

		std::fs::remove_dir_all(&note).unwrap();
		app.stores.spaces.save_files("cls_a", Vec::new(), &[]).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert!(!space.exists());
	}

	#[test]
	#[cfg(unix)]
	fn a_link_of_the_learners_stays_after_a_sync_that_stopped_halfway() {
		let root = scratch_dir("shortcuts-halfway-mine");
		let app = app_with_a_note(&root, false);
		let folder = root.join("godspeed");
		sync_shortcuts_safely(&app, &folder, false);
		let at = PathBuf::from(path_of(&read_manifest(&folder).unwrap().0[0]));
		sync_shortcuts_safely(&app, &folder, true);
		let mine = root.join("mine.md");
		put(&mine, "the learner's own file");
		std::fs::create_dir_all(at.parent().unwrap()).unwrap();
		std::os::unix::fs::symlink(&mine, &at).unwrap();

		let note = block_the_note(&folder);
		assert!(sync_shortcuts(&app, &folder, false).is_err());
		std::fs::remove_dir_all(&note).unwrap();
		app.stores.spaces.save_files("cls_a", Vec::new(), &[]).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert_eq!(std::fs::read_link(&at).unwrap(), mine);
	}

	/// A godspeed folder as a build from before the rename left it: a closed space's shortcut
	/// under spaces/Archived/, which that build made and listed in its manifest.
	#[cfg(unix)]
	fn synced_under_archived(root: &Path) -> (Arc<App>, PathBuf) {
		let app = app_with_a_note(root, true);
		let folder = root.join("godspeed");
		sync_shortcuts_safely(&app, &folder, false);
		let spaces = folder.join("spaces");
		std::fs::rename(spaces.join("Closed"), spaces.join("Archived")).unwrap();
		let manifest = fsx::read_text(&manifest_path(&folder)).unwrap().replace(&*spaces.join("Closed").to_string_lossy(), &spaces.join("Archived").to_string_lossy());
		put(&manifest_path(&folder), &manifest);
		assert!(manifest.contains("Archived") && !manifest.contains("Closed"));
		(app, folder)
	}

	/// Read as empty, a manifest that cannot be read would be written over, and its shortcuts would
	/// never be updated or removed again.
	#[test]
	#[cfg(unix)]
	fn a_manifest_that_cannot_be_read_is_left_as_it_is() {
		use std::os::unix::fs::PermissionsExt as _;
		let root = scratch_dir("shortcuts-unreadable");
		let app = app_with_a_note(&root, false);
		let folder = root.join("godspeed");
		sync_shortcuts_safely(&app, &folder, false);
		let file = manifest_path(&folder);
		let before = fsx::read_text(&file).unwrap();
		let allow = |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
		allow(0o000);
		assert!(sync_shortcuts(&app, &folder, true).is_err());
		allow(0o600);
		assert_eq!(fsx::read_text(&file).unwrap(), before);
	}

	/// Every path under `dir` (links not followed), with each link's target.
	#[cfg(unix)]
	fn tree(dir: &Path) -> Vec<String> {
		let mut out = Vec::new();
		for entry in std::fs::read_dir(dir).unwrap() {
			let path = entry.unwrap().path();
			let st = std::fs::symlink_metadata(&path).unwrap();
			let target = if st.file_type().is_symlink() { format!(" -> {}", std::fs::read_link(&path).unwrap().to_string_lossy()) } else { String::new() };
			out.push(format!("{}{target}", path.to_string_lossy()));
			if st.is_dir() {
				out.extend(tree(&path));
			}
		}
		out.sort();
		out
	}

	#[test]
	#[cfg(unix)]
	fn the_archived_folder_godspeed_made_moves_to_closed() {
		let root = scratch_dir("shortcuts-archived");
		let (app, folder) = synced_under_archived(&root);
		sync_shortcuts_safely(&app, &folder, false);
		let spaces = folder.join("spaces");
		assert!(!spaces.join("Archived").exists());
		let (links, dirs) = read_manifest(&folder).unwrap();
		assert_eq!(links.len(), 1);
		assert!(path_of(&links[0]).starts_with(&spaces.join("Closed").join("Linear Algebra").to_string_lossy().into_owned()));
		assert_eq!(std::fs::read_to_string(path_of(&links[0])).unwrap(), "x");
		assert!(dirs.iter().all(|d| !d.contains("Archived")));
	}

	#[test]
	#[cfg(unix)]
	fn a_learner_file_keeps_the_archived_folder_and_only_it() {
		let root = scratch_dir("shortcuts-archived-mine");
		let (app, folder) = synced_under_archived(&root);
		let archived = folder.join("spaces").join("Archived");
		put(&archived.join("Linear Algebra").join("mine.txt"), "the learner's own file");
		sync_shortcuts_safely(&app, &folder, false);
		assert_eq!(tree(&archived), [archived.join("Linear Algebra").to_string_lossy().into_owned(), archived.join("Linear Algebra").join("mine.txt").to_string_lossy().into_owned()]);
		assert_eq!(std::fs::read_to_string(archived.join("Linear Algebra").join("mine.txt")).unwrap(), "the learner's own file");
		assert!(folder.join("spaces").join("Closed").join("Linear Algebra").exists());
	}

	#[test]
	#[cfg(unix)]
	fn a_link_the_learner_put_in_archived_is_not_followed_or_removed() {
		let root = scratch_dir("shortcuts-archived-link");
		let (app, folder) = synced_under_archived(&root);
		let elsewhere = root.join("elsewhere");
		put(&elsewhere.join(".DS_Store"), "finder");
		let link_at = folder.join("spaces").join("Archived").join("mine");
		std::os::unix::fs::symlink(&elsewhere, &link_at).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert!(std::fs::symlink_metadata(&link_at).unwrap().file_type().is_symlink());
		assert_eq!(std::fs::read_to_string(elsewhere.join(".DS_Store")).unwrap(), "finder");
	}

	#[test]
	#[cfg(unix)]
	fn a_second_sync_after_the_move_changes_nothing() {
		let root = scratch_dir("shortcuts-archived-twice");
		let (app, folder) = synced_under_archived(&root);
		put(&folder.join("spaces").join("Archived").join("mine.txt"), "the learner's own file");
		sync_shortcuts_safely(&app, &folder, false);
		let (first, manifest) = (tree(&folder), fsx::read_text(&manifest_path(&folder)).unwrap());
		sync_shortcuts_safely(&app, &folder, false);
		assert_eq!(tree(&folder), first);
		assert_eq!(fsx::read_text(&manifest_path(&folder)).unwrap(), manifest);
	}

	#[cfg(windows)]
	fn made_link(at: &Path, target: &Path) -> Json {
		link(&target.to_string_lossy(), &at.to_string_lossy()).unwrap().expect("a link can be made here")
	}

	#[test]
	#[cfg(windows)]
	fn a_sync_keeps_its_links_instead_of_making_them_again() {
		let root = scratch_dir("shortcuts-keep");
		let linked = root.join("linked");
		std::fs::create_dir_all(&linked).unwrap();
		fsx::write_text_atomic(&linked.join("notes.md"), "x").unwrap();
		let file = json!({ "id": "f_a00000000001", "origin": "linked", "name": "notes.md", "path": "notes.md", "kind": "study", "contentFp": "", "status": "done", "addedAt": "2026-01-05T10:00:00.000Z" });
		let space = json!({
			"id": "cls_a", "name": "Linear Algebra", "description": "", "createdAt": "2026-01-05T10:00:00.000Z", "updatedAt": "2026-01-05T10:00:00.000Z",
			"closed": false, "linkedFolder": linked.to_string_lossy(), "deadlines": [], "version": 7, "files": [file],
		});
		let at = root.join("data").join("spaces").join("cls_a").join("space.json");
		std::fs::create_dir_all(at.parent().unwrap()).unwrap();
		fsx::write_text_atomic(&at, &stringify_pretty(&space, "\t")).unwrap();
		let app = test_app(&root);
		let folder = root.join("godspeed");

		sync_shortcuts_safely(&app, &folder, false);
		let (links, _) = read_manifest(&folder).unwrap();
		assert_eq!(links.len(), 1);
		let shortcut = PathBuf::from(path_of(&links[0]));
		assert_eq!(std::fs::read_to_string(&shortcut).unwrap(), "x");
		let made_at = std::fs::symlink_metadata(&shortcut).unwrap().created().unwrap();

		sync_shortcuts_safely(&app, &folder, false);
		assert_eq!(read_manifest(&folder).unwrap().0, links);
		assert_eq!(std::fs::symlink_metadata(&shortcut).unwrap().created().unwrap(), made_at);

		sync_shortcuts_safely(&app, &folder, true);
		assert!(std::fs::symlink_metadata(&shortcut).is_err());
		assert!(read_manifest(&folder).unwrap().0.is_empty());
	}

	#[test]
	#[cfg(windows)]
	fn a_target_over_260_characters_gets_a_hard_link_since_a_symlink_to_it_is_refused() {
		let root = scratch_dir("shortcuts-long");
		let deep = (0..6).fold(root.to_path_buf(), |dir, i| dir.join(format!("{i}{}", "d".repeat(50))));
		std::fs::create_dir_all(&deep).unwrap();
		let target = deep.join("notes.md");
		fsx::write_text_atomic(&target, "x").unwrap();
		assert!(target.to_string_lossy().len() > 260);
		let made = made_link(&root.join("short.md"), &target);
		assert!(made.get("ino").is_some());
		assert!(still_ours(&made));
		assert_eq!(up_to_date(&made), Ok(true));
	}

	#[test]
	#[cfg(windows)]
	fn a_hard_link_is_ours_until_its_target_is_replaced() {
		let root = scratch_dir("shortcuts-hard");
		let (target, at) = (root.join("target.md"), root.join("shortcut.md"));
		fsx::write_text_atomic(&target, "x").unwrap();
		std::fs::hard_link(&target, &at).unwrap();
		let ino = ino_of(&at).expect("a file has an index");
		assert_eq!(ino_of(&target), Some(ino));
		let made = json!({ "path": at.to_string_lossy(), "target": target.to_string_lossy(), "ino": ino });
		assert!(still_ours(&made));
		assert_eq!(up_to_date(&made), Ok(true));

		fsx::write_atomic(&target, b"y", None).unwrap();
		assert_eq!(up_to_date(&made), Ok(false));

		std::fs::remove_file(&at).unwrap();
		fsx::write_text_atomic(&at, "the learner's own file").unwrap();
		assert!(!still_ours(&made));
	}

	/// A disk that tells the two spellings apart makes a new folder for the new one, as for any other
	/// name.
	#[test]
	fn a_space_renamed_in_letter_case_keeps_its_folder_known() {
		let root = scratch_dir("shortcuts-case");
		let app = app_with_a_note(&root, false);
		let folder = root.join("godspeed");
		sync_shortcuts_safely(&app, &folder, false);
		app.stores.spaces.update_space("cls_a", &json!({ "name": "LINEAR Algebra" })).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		let spaces = || -> Vec<String> { std::fs::read_dir(folder.join("spaces")).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name != README_NAME).collect() };
		assert_eq!(spaces(), ["LINEAR Algebra"]);
		let (links, dirs) = read_manifest(&folder).unwrap();
		assert_eq!(links.len(), 1);
		assert!(std::fs::read_to_string(path_of(&links[0])).is_ok());
		assert!(!dirs.iter().any(|dir| dir.contains("Linear Algebra")), "{dirs:?}");

		app.stores.spaces.save_files("cls_a", Vec::new(), &[]).unwrap();
		sync_shortcuts_safely(&app, &folder, false);
		assert!(!folder.join("spaces").exists(), "an empty folder of the old name stayed");
	}
}
