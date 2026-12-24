//! Keeps the record of the notes true when their files leave the vault, come back or move with
//! their folder, and when the learner picks another vault.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use gs_base::fsx;
use gs_core::vault::frontmatter::Doc;
use gs_core::vault::note_file::Written;
use gs_core::vault::note_record::{NoteState, written_fields, written_of};
use gs_core::vault::sections::{Kind, Sections};
use gs_json::{Json, Obj, json};
use gs_store::spaces::SpaceStore;

use super::index::VaultReader;
use super::whereabouts::{is_gone, is_icloud_placeholder};

/// The mark of a note whose file or key was gone while it was `Kept`: when the file is found again
/// or the key is back, its body is still the learner's own.
pub(super) const WAS_KEPT: &str = "wasKept";

/// The notes folders the note was in before, each with what is known of its file there.
pub(super) const ELSEWHERE: &str = "elsewhere";

/// The fields of a note that tell of its file in the notes folder picked now.
const OF_ITS_FILE: [&str; 8] = ["path", "keys", "sections", "kinds", "mistakeIds", "recall", "state", WAS_KEPT];

/// Beside those fields in `elsewhere`: the folder the note's space used there.
const SPACE_FOLDER: &str = "folder";

/// A folder's path without a slash at its end, so one folder has one name.
pub(super) fn bare(path: &str) -> &str {
	path.trim_end_matches(['/', '\\'])
}

pub(super) fn state_of(note: &Json) -> Option<NoteState> {
	NoteState::parse(note["state"].str_or_empty())
}

/// The path of the note's file, when it is in the vault or still coming from iCloud.
fn path_on_disk<'a>(vault: &Path, note: &'a Json) -> Option<&'a str> {
	note["path"].as_str().filter(|path| vault.join(path).is_file() || is_icloud_placeholder(vault, path))
}

fn mark_kept(note: &mut Json) -> Result<(), String> {
	note.try_set("state", NoteState::Kept.as_str())?;
	if let Some(fields) = note.as_obj_mut() {
		fields.remove(WAS_KEPT);
	}
	Ok(())
}

/// The record says the note at `path` is one the learner handed over.
pub(super) fn is_handed_over_at(note: &Json, path: &str) -> bool {
	state_of(note) == Some(NoteState::Kept) && note["path"].as_str() == Some(path)
}

/// The learner handed over the note at `path`, which holds `text`, for `topic`, so its body stays
/// theirs. When the record is about this same file, a key that still has the value godspeed gave it
/// stays godspeed's, or it would keep that value for good. A request that waited for the vault
/// stays, and is written next. The mistakes sent to a note that was there before are not in this
/// one, so it needs them all.
pub(super) fn mark_handed_over(rec: &mut Json, topic: &str, space_id: &str, path: &str, text: &str) -> Result<(), String> {
	let notes = rec.get_mut("notes").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no notes.")?;
	let mut note = notes.get(topic).cloned().unwrap_or_else(|| json!({}));
	let written = if note["path"].as_str() == Some(path) { written_of(&note).keys_still_in(text) } else { Written::default() };
	let fields = note.as_obj_mut().ok_or("vault-notes.json has a note that is not an object.")?;
	fields.extend([("spaceId", Json::from(space_id)), ("path", Json::from(path)), ("state", Json::from(NoteState::Kept.as_str())), ("kinds", json!([]))]);
	fields.extend(written_fields(&written));
	fields.remove(WAS_KEPT);
	fields.remove("mistakeIds");
	notes.insert(topic, note);
	Ok(())
}

/// The sections of `text` that are still as godspeed last wrote them for `note`, with their text.
pub(super) fn written_sections(note: &Json, text: &str) -> Vec<(Kind, String)> {
	let doc = Doc::parse(text);
	let sections = Sections::parse(&doc.body, doc.eol());
	let last = written_of(note);
	[Kind::Recall, Kind::InShort, Kind::Related, Kind::Check]
		.into_iter()
		.filter(|kind| sections.hash_of(*kind).is_some_and(|hash| last.sections.get(kind.name()) == Some(&hash)))
		.filter_map(|kind| Some((kind, sections.text_of(kind)?)))
		.collect()
}

/// `text` holds words godspeed wrote for `note`, so the file is not the learner's own. Only the
/// question and the short text count: the learner may have made the same list of links.
fn has_godspeeds_words(note: &Json, text: &str) -> bool {
	written_sections(note, text).iter().any(|(kind, _)| matches!(kind, Kind::Recall | Kind::InShort))
}

/// The record knows no question or short text of godspeed's for `note`, or `text` still has one.
fn fits_the_record(note: &Json, text: &str) -> bool {
	let known = written_of(note).sections;
	![Kind::Recall, Kind::InShort].iter().any(|kind| known.contains_key(kind.name())) || has_godspeeds_words(note, text)
}

/// The text that tells whose file is at `path`. A file that cannot be read shows no words of
/// godspeed's, so it counts as the learner's when it may be theirs.
fn text_at(vault: &Path, path: &str) -> String {
	fsx::read_text(&vault.join(path)).unwrap_or_default()
}

/// The state of a note godspeed may write, once its file is at `path` and holds `text`.
pub(super) fn state_at(note: &Json, path: &str, text: &str) -> NoteState {
	let state = state_of(note);
	let kept = match note[WAS_KEPT].as_bool() {
		// godspeed may have written its own note since the learner's went, and that one is not theirs,
		// also after they rename it or put it back.
		Some(was_kept) => was_kept && !(state == Some(NoteState::Active) && note["path"].as_str() == Some(path)) && !has_godspeeds_words(note, text),
		// A removed note saved without the mark: with no section godspeed wrote, the text may be the learner's.
		None => state == Some(NoteState::Removed) && note["sections"].as_obj().is_none_or(Obj::is_empty),
	};
	if kept || state == Some(NoteState::Kept) { NoteState::Kept } else { NoteState::Active }
}

/// The note's file is at `path` now.
pub(super) fn mark_found(note: &mut Json, vault: &Path, path: &str) -> Result<(), String> {
	let state = state_at(note, path, &text_at(vault, path));
	note.try_set("path", path)?;
	if state == NoteState::Kept { mark_kept(note) } else { note.try_set("state", state.as_str()) }
}

/// The note's file is not at its path any more. A note that was the learner's own keeps that mark,
/// so its body stays theirs when the file is found again.
fn mark_file_gone(note: &mut Json, state: NoteState) -> Result<(), String> {
	let kept = state_of(note) == Some(NoteState::Kept);
	if kept {
		// The learner may have handed over a note with godspeed's words in it. Those must not make it
		// godspeed's again when it is put back.
		note.try_set("sections", json!({}))?;
	}
	let was_kept = kept || note[WAS_KEPT].truthy();
	note.try_set(WAS_KEPT, was_kept)?;
	note.try_set("state", state.as_str())
}

/// A file whose key names the topic of `note` may be the learner's own: they took the note over or
/// handed it to godspeed. This holds in any folder, also one that is not the vault now.
pub(crate) fn may_be_learners(note: &Json) -> bool {
	let is_theirs = |facts: &Json| state_of(facts) == Some(NoteState::Yours) || state_at(facts, "", "") == NoteState::Kept;
	is_theirs(note) || note[ELSEWHERE].as_obj().into_iter().flatten().any(|(_, facts)| is_theirs(facts))
}

/// The learner deleted the note's file.
pub(super) fn mark_removed(note: &mut Json) -> Result<(), String> {
	mark_file_gone(note, NoteState::Removed)
}

/// The note's file is not found any more and the next note is a new file, so that one needs every
/// mistake again.
pub(super) fn mark_replaced(note: &mut Json, state: NoteState) -> Result<(), String> {
	mark_file_gone(note, state)?;
	if let Some(fields) = note.as_obj_mut() {
		fields.remove("mistakeIds");
	}
	Ok(())
}

/// Each note `of` picks is not where the record says: its path follows the file `found` names,
/// or, with `forget`, is forgotten, so the note is written again instead of counting as deleted.
fn settle_missing(rec: &mut Json, vault: &Path, found: &HashMap<String, String>, forget: bool, of: impl Fn(&str, &Json) -> bool) -> Result<(), String> {
	for (topic, note) in rec.get_mut("notes").and_then(Json::as_obj_mut).into_iter().flat_map(Obj::iter_mut) {
		if state_of(note) == Some(NoteState::Removed) || !of(topic, note) {
			continue;
		}
		if let Some(path) = found.get(topic) {
			mark_found(note, vault, path)?;
			continue;
		}
		if !forget {
			continue;
		}
		mark_replaced(note, NoteState::Active)?;
		if let Some(fields) = note.as_obj_mut() {
			fields.remove("path");
		}
	}
	Ok(())
}

/// The folders the other spaces use. The one of a deleted space, still in the record, is free to take.
pub(super) fn folders_of_others<'a>(rec: &'a Json, spaces: &SpaceStore, space_id: &str) -> Vec<&'a str> {
	let others = rec["folders"].as_obj().into_iter().flatten().filter(|(other, _)| other.as_str() != space_id && spaces.existing_record_file(other).is_some());
	others.filter_map(|(_, used)| used.as_str()).collect()
}

/// A space whose folder is gone uses the folder its notes are in now, since the learner renamed it:
/// the one that has a note in it and holds the folders of all the others. The vault's top folder and
/// another space's folder are never taken. True when a space has another folder now.
pub(super) fn follow_folders(rec: &mut Json, vault: &Path, spaces: &SpaceStore) -> bool {
	let mut parents: BTreeMap<String, HashSet<String>> = BTreeMap::new();
	// The learner's own notes say nothing about where godspeed's go.
	for (_, note) in rec["notes"].as_obj().into_iter().flatten().filter(|(_, note)| state_of(note) == Some(NoteState::Active)) {
		let (Some(space), Some(path)) = (note["spaceId"].as_str(), path_on_disk(vault, note)) else { continue };
		parents.entry(space.to_owned()).or_default().insert(path.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned());
	}
	let mut changed = false;
	for (space, parents) in parents {
		if rec["folders"][space.as_str()].as_str().is_some_and(|folder| !is_gone(vault, folder).unwrap_or(false)) {
			continue;
		}
		let Some(folder) = parents.iter().find(|top| !top.is_empty() && parents.iter().all(|folder| Path::new(folder).starts_with(top))) else { continue };
		if folders_of_others(rec, spaces, &space).contains(&folder.as_str()) {
			continue;
		}
		let Some(folders) = rec.get_mut("folders").and_then(Json::as_obj_mut) else { continue };
		folders.insert(space, folder.as_str());
		changed = true;
	}
	changed
}

/// The folder the space's new notes go in; None before its first note. One that is not there any
/// more was renamed or deleted, so its notes are settled first. In a vault past the most notes read
/// (`capped`), a note not in `found` may still be there, so its path is kept and it is not written
/// a second time. An error when the disk does not say whether the folder is there.
pub(super) fn space_folder(rec: &mut Json, vault: &Path, spaces: &SpaceStore, found: &HashMap<String, String>, capped: bool, space_id: &str) -> Result<Option<String>, String> {
	let folder = rec["folders"][space_id].as_str().map(str::to_owned);
	let Some(gone) = &folder else { return Ok(None) };
	if !is_gone(vault, gone)? {
		return Ok(folder);
	}
	let inside = format!("{gone}/");
	settle_missing(rec, vault, found, !capped, |_, note| note["spaceId"].as_str() == Some(space_id) && note["path"].as_str().is_some_and(|path| path.starts_with(&inside)))?;
	follow_folders(rec, vault, spaces);
	Ok(rec["folders"][space_id].as_str().map(str::to_owned))
}

/// The name a notes folder is kept under: its real path, so one folder has one name, or the path as
/// it was picked when the folder is not there.
fn kept_name(folder: &str) -> String {
	fsx::real_path(Path::new(folder)).map_or_else(|| bare(folder).to_owned(), |real| real.to_string_lossy().into_owned())
}

/// The two paths lead to one folder: through a link, or in other letter case.
pub(super) fn is_same_folder(one: &str, other: &str) -> bool {
	kept_name(one) == kept_name(other)
}

fn are_same_facts(one: &Json, other: &Json) -> bool {
	OF_ITS_FILE.iter().all(|key| one.get(key) == other.get(key))
}

/// The learner leaves the notes folder `folder`. What is known of each note's file there is kept
/// aside with the space's folder, since the next one may get a file of its own for the same topic. A
/// note that was the learner's own is kept too while its file is away.
pub(super) fn set_aside(rec: &mut Json, folder: &str) {
	let folders = rec["folders"].clone();
	for (_, note) in rec.get_mut("notes").and_then(Json::as_obj_mut).into_iter().flat_map(Obj::iter_mut) {
		if note["path"].is_null() && !note[WAS_KEPT].truthy() {
			continue;
		}
		let mut elsewhere = note[ELSEWHERE].as_obj().cloned().unwrap_or_default();
		// A note deleted in a folder before this one was never in this one.
		if state_of(note) == Some(NoteState::Removed) && elsewhere.iter().any(|(_, facts)| are_same_facts(facts, note)) {
			continue;
		}
		let mut known: Obj = OF_ITS_FILE.iter().filter_map(|key| Some((*key, note.get(key)?.clone()))).collect();
		if let Some(used) = folders.get(note["spaceId"].str_or_empty()) {
			known.insert(SPACE_FOLDER, used.clone());
		}
		elsewhere.insert(kept_name(folder), Json::Obj(known));
		if let Some(fields) = note.as_obj_mut() {
			fields.insert(ELSEWHERE, Json::Obj(elsewhere));
		}
	}
}

/// The name `set_aside` kept the facts of `folder` under: its own, or that of a folder that is gone
/// and whose notes are here as godspeed last wrote them, since the learner moved or renamed it. None
/// when the notes fit the folder they `left` better, which is still there: `folder` is a copy of it,
/// and the record has those facts already.
fn name_of_facts(rec: &Json, left: Option<&str>, folder: &str, reader: &VaultReader) -> Option<String> {
	let left = left.map(kept_name);
	let is_away = |name: &str| !Path::new(name).is_dir();
	let (vault, found) = (Path::new(folder), reader.topic_paths());
	let own = [kept_name(folder), bare(folder).to_owned()];
	let mut moved: BTreeMap<&str, usize> = BTreeMap::new();
	for (topic, note) in rec["notes"].as_obj().into_iter().flatten() {
		for (name, facts) in note[ELSEWHERE].as_obj().into_iter().flatten() {
			if own.contains(name) {
				return Some(name.to_owned());
			}
			let Some(path) = found.get(topic).filter(|_| is_away(name) || left.as_deref() == Some(name)) else { continue };
			let text = text_at(vault, path);
			*moved.entry(name).or_default() += written_of(facts).keys_still_in(&text).keys.len() + written_sections(facts, &text).len();
		}
	}
	moved.into_iter().filter(|(_, as_written)| *as_written > 0).max_by_key(|(name, as_written)| (*as_written, is_away(name))).filter(|(name, _)| is_away(name)).map(|(name, _)| name.to_owned())
}

/// The learner is back in the notes folder `folder`: each note gets back what `set_aside` kept of
/// it, also one whose file is away, so a note they handed over is still theirs when it returns.
/// Answers the topics of those notes.
fn put_back(rec: &mut Json, left: Option<&str>, folder: &str, reader: &VaultReader) -> HashSet<String> {
	let (vault, mut back, mut folders) = (Path::new(folder), HashSet::new(), Vec::new());
	let Some(name) = name_of_facts(rec, left, folder, reader) else { return back };
	for (topic, note) in rec.get_mut("notes").and_then(Json::as_obj_mut).into_iter().flat_map(Obj::iter_mut) {
		let Some(fields) = note.as_obj_mut() else { continue };
		let Some(mut elsewhere) = fields.get(ELSEWHERE).and_then(Json::as_obj).cloned() else { continue };
		let Some(known) = elsewhere.remove(&name) else { continue };
		if elsewhere.is_empty() {
			fields.remove(ELSEWHERE);
		} else {
			fields.insert(ELSEWHERE, Json::Obj(elsewhere));
		}
		for key in OF_ITS_FILE {
			match known.get(key) {
				Some(value) => fields.insert(key, value.clone()),
				None => fields.remove(key),
			};
		}
		back.insert(topic.to_owned());
		folders.push((fields.get("spaceId").map_or("", Json::str_or_empty).to_owned(), known[SPACE_FOLDER].clone()));
	}
	if let Some(used) = rec.get_mut("folders").and_then(Json::as_obj_mut) {
		for (space, used_here) in folders {
			if used_here.as_str().is_some_and(|used_here| vault.join(used_here).is_dir()) {
				used.insert(space, used_here);
			} else {
				used.remove(&space);
			}
		}
	}
	back
}

/// The learner picked another vault than the one they `left`. The paths and folders of the old one
/// say nothing about it, so only those that hold here too are kept. A note the learner deleted stays
/// deleted. `reader` has read the new vault, `folder`.
pub(super) fn enter_vault(rec: &mut Json, left: Option<&str>, folder: &str, reader: &VaultReader, spaces: &SpaceStore) -> Result<(), String> {
	if let Some(left) = left {
		set_aside(rec, left);
	}
	let back = put_back(rec, left, folder, reader);
	let vault = Path::new(folder);
	settle_missing(rec, vault, &reader.topic_paths(), true, |topic, note| path_on_disk(vault, note).is_none_or(|path| reader.is_anothers(path, topic)))?;
	let mut used: HashSet<String> = HashSet::new();
	for (topic, note) in rec.get_mut("notes").and_then(Json::as_obj_mut).into_iter().flat_map(Obj::iter_mut) {
		if !matches!(state_of(note), Some(NoteState::Active | NoteState::Kept)) {
			continue;
		}
		let Some(path) = path_on_disk(vault, note) else { continue };
		// A note the learner handed over in any vault may be here too. So a file counts as theirs when
		// it has no words of godspeed's, or not the ones the facts of this vault tell of.
		if may_be_learners(note) {
			let text = text_at(vault, path);
			let is_godspeeds = if back.contains(topic) { fits_the_record(note, &text) } else { has_godspeeds_words(note, &text) };
			if !is_godspeeds {
				mark_kept(note)?;
			}
		}
		used.insert(note["spaceId"].str_or_empty().to_owned());
	}
	if let Some(folders) = rec.get_mut("folders").and_then(Json::as_obj_mut) {
		folders.retain(|space, _| used.contains(space));
	}
	follow_folders(rec, vault, spaces);
	Ok(())
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use super::super::test_support::{Fixture, new_space};
	use super::super::{change_vault, minute_check, search_vault, space_vault_notes, write_vault_note};
	use super::*;

	fn note_of(fx: &Fixture, topic: &str) -> Json {
		fx.app.stores.vault_notes.read()["notes"][topic].clone()
	}

	/// Writes the note of `topic` without the learner asking, and gives its status and path.
	fn write(fx: &Fixture, topic: &str) -> (String, String) {
		let answer = write_vault_note(&fx.app, &fx.request(topic, json!({ "text": "Halving the boxes." }))).unwrap();
		(answer["status"].str_or_empty().to_owned(), answer["path"].str_or_empty().to_owned())
	}

	fn pick(fx: &Fixture, vault: &Path) {
		change_vault(&fx.app, &json!({ "path": vault.to_string_lossy() })).unwrap();
	}

	fn is(status: &str, path: &str) -> (String, String) {
		(status.to_owned(), path.to_owned())
	}

	#[test]
	fn another_vault_gets_every_note_again_and_the_old_one_still_has_its_own() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
		for topic in ["t1", "t2", "t3"] {
			write(&fx, topic);
		}
		let second = fx.vault.with_file_name("Second");
		std::fs::create_dir_all(second.join("CSE 21")).unwrap();
		pick(&fx, &second);
		assert_eq!(space_vault_notes(&fx.app, &fx.space_id).unwrap().unwrap()["notes"].items().len(), 0, "no page for a note that is not here");
		assert_eq!(write(&fx, "t1"), is("written", "CSE 21 (2)/Binary search.md"), "a folder of the learner's is left alone");
		minute_check(&fx.app);
		assert_eq!(write(&fx, "t2"), is("written", "CSE 21 (2)/Pigeonhole.md"));
		assert_eq!(note_of(&fx, "t2")["state"].as_str(), Some("active"));

		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t3")["path"].as_str(), Some("CSE 21/Graphs.md"));
		assert_eq!(write(&fx, "t2"), is("updated", "CSE 21/Pigeonhole.md"));
		assert_eq!(fx.app.stores.vault_notes.read()["folders"][fx.space_id.as_str()].as_str(), Some("CSE 21"));
	}

	#[test]
	fn a_note_of_another_topic_in_the_same_place_of_another_vault_is_not_taken() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write(&fx, "t1");
		let second = fx.vault.with_file_name("Second");
		let (file, theirs) = (second.join("CSE 21/Binary search.md"), "---\ngodspeed: t2\n---\nToo many items for the boxes.\n");
		std::fs::create_dir_all(second.join("CSE 21")).unwrap();
		fsx::write_text_atomic(&file, theirs).unwrap();
		pick(&fx, &second);
		assert_eq!(write(&fx, "t1"), is("written", "CSE 21 (2)/Binary search (2).md"));
		assert_eq!(fsx::read_text(&file).unwrap(), theirs);
	}

	#[cfg(unix)]
	#[test]
	fn a_space_folder_the_disk_does_not_tell_of_is_not_taken_for_deleted() {
		use std::os::unix::fs::PermissionsExt;
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write(&fx, "t1");
		std::fs::create_dir_all(fx.vault.join("School")).unwrap();
		std::fs::rename(fx.vault.join("CSE 21"), fx.vault.join("School/CSE 21")).unwrap();
		minute_check(&fx.app);
		let before = fx.app.stores.vault_notes.read();
		assert_eq!(before["folders"][fx.space_id.as_str()].as_str(), Some("School/CSE 21"));

		let set_mode = |mode: u32| std::fs::set_permissions(fx.vault.join("School"), std::fs::Permissions::from_mode(mode)).unwrap();
		set_mode(0o000);
		let answer = write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Too many items for the boxes." })));
		let after = fx.app.stores.vault_notes.read();
		set_mode(0o755);
		assert_eq!(answer.unwrap()["status"].as_str(), Some("waiting"));
		assert_eq!((&after["folders"], &after["notes"]["t1"]), (&before["folders"], &before["notes"]["t1"]));
		assert!(!fx.vault.join("CSE 21").exists(), "a second folder was made");
		minute_check(&fx.app);
		assert!(fx.read("School/CSE 21/Pigeonhole.md").contains("Too many items for the boxes."));
	}

	#[test]
	fn a_moved_vault_picked_again_keeps_its_record() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write(&fx, "t1");
		write(&fx, "t2");
		let before = fx.app.stores.vault_notes.read();
		let moved = fx.vault.with_file_name("Moved");
		std::fs::rename(&fx.vault, &moved).unwrap();
		pick(&fx, &moved);
		let mut after = fx.app.stores.vault_notes.read();
		for (_, note) in after.get_mut("notes").and_then(Json::as_obj_mut).unwrap().iter_mut() {
			note.as_obj_mut().unwrap().remove(ELSEWHERE);
		}
		assert_eq!(after, before);
	}

	/// A second notes folder beside the first, picked now.
	fn second_vault(fx: &Fixture) -> PathBuf {
		let second = fx.vault.with_file_name("Second");
		std::fs::create_dir_all(&second).unwrap();
		pick(fx, &second);
		second
	}

	fn with_text(fx: &Fixture, text: &str) -> Json {
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": text }))).unwrap()
	}

	#[test]
	fn a_note_written_in_two_vaults_is_updated_in_each() {
		for unlink_between in [false, true] {
			let fx = Fixture::new(&[("t1", "Binary search")]);
			let mistake = |id: &str, text: &str| json!({ "mistakes": [{ "id": id, "kind": "Off by one", "text": text }] });
			with_text(&fx, "First words.");
			let first_text = fx.read("CSE 21/Binary search.md");
			if unlink_between {
				change_vault(&fx.app, &json!({ "path": null })).unwrap();
			}
			let second = second_vault(&fx);
			with_text(&fx, "Other words.");
			write_vault_note(&fx.app, &fx.request("t1", mistake("m1", "Counted n steps."))).unwrap();
			let second_note = second.join("CSE 21/Binary search.md");
			let second_text = fsx::read_text(&second_note).unwrap();
			assert!(second_text.contains("Other words."), "{second_text}");

			pick(&fx, &fx.vault);
			assert_eq!(fx.read("CSE 21/Binary search.md"), first_text, "picking a folder changed its note");
			assert_eq!(note_of(&fx, "t1").get("mistakeIds"), None, "the mistake is not in this note");
			let answer = with_text(&fx, "Third words.");
			assert_eq!((answer["status"].as_str(), answer.get("kept")), (Some("updated"), None), "{answer:?}");
			let text = fx.read("CSE 21/Binary search.md");
			assert!(text.contains("Third words.") && !text.contains("First words."), "{text}");

			pick(&fx, Path::new(&format!("{}/", second.display())));
			assert_eq!(note_of(&fx, "t1")["mistakeIds"], json!(["m1"]));
			let answer = with_text(&fx, "Fourth words.");
			assert_eq!((answer["status"].as_str(), answer.get("kept")), (Some("updated"), None), "{answer:?}");
			let text = fsx::read_text(&second_note).unwrap();
			assert!(text.contains("Fourth words.") && !text.contains("Other words."), "{text}");
		}
	}

	#[test]
	fn a_note_that_is_the_learners_own_in_one_vault_stays_so_after_another() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let file = fx.vault.join("CSE 21/Binary search.md");
		with_text(&fx, "First words.");
		let theirs = fx.read("CSE 21/Binary search.md").replace("godspeed: t1\n", "");
		fsx::write_text_atomic(&file, &theirs).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("yours"));
		let second = second_vault(&fx);
		with_text(&fx, "Other words.");
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("yours"));
		assert_eq!(fsx::read_text(&file).unwrap(), theirs);
		assert!(second.join("CSE 21/Binary search.md").is_file());
	}

	#[test]
	fn a_note_deleted_while_another_vault_was_picked_is_written_again() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		second_vault(&fx);
		with_text(&fx, "Other words.");
		std::fs::remove_dir_all(fx.vault.join("CSE 21")).unwrap();
		pick(&fx, &fx.vault);
		assert_eq!(with_text(&fx, "Third words.")["status"].as_str(), Some("written"));
		assert!(fx.read("CSE 21/Binary search.md").contains("Third words."));
	}

	/// The learner moves the notes folder `from` to `to`, and picks it there.
	fn move_vault(fx: &Fixture, from: &Path, to: &Path) {
		std::fs::rename(from, to).unwrap();
		pick(fx, to);
	}

	#[test]
	fn a_vault_moved_away_and_back_is_still_updated() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let moved = fx.vault.with_file_name("Moved");
		move_vault(&fx, &fx.vault, &moved);
		with_text(&fx, "Second words.");
		move_vault(&fx, &moved, &fx.vault);
		let answer = with_text(&fx, "Third words.");
		assert_eq!((answer["status"].as_str(), answer.get("kept")), (Some("updated"), None), "{answer:?}");
		let text = fx.read("CSE 21/Binary search.md");
		assert!(text.contains("Third words.") && !text.contains("Second words."), "{text}");
	}

	#[test]
	fn a_note_handed_over_while_its_vault_was_moved_keeps_its_body() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let moved = fx.vault.with_file_name("Moved");
		move_vault(&fx, &fx.vault, &moved);
		let file = moved.join("CSE 21/Binary search.md");
		fsx::write_text_atomic(&file, &fsx::read_text(&file).unwrap().replace("godspeed: t1", "godspeed: keep")).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		move_vault(&fx, &moved, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		with_text(&fx, "Second words.");
		assert!(fx.read("CSE 21/Binary search.md").contains("First words."));
	}

	#[test]
	fn a_vault_renamed_while_another_was_picked_gets_its_own_facts() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		with_text(&fx, "First words.");
		write(&fx, "t2");
		let first = fx.vault.join("CSE 21/Binary search.md");
		fsx::write_text_atomic(&first, &fsx::read_text(&first).unwrap().replace("godspeed: t1", "godspeed: keep")).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		second_vault(&fx);
		with_text(&fx, "Other words.");
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Too many items." }))).unwrap();
		let renamed = fx.vault.with_file_name("Renamed");
		move_vault(&fx, &fx.vault, &renamed);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		with_text(&fx, "Third words.");
		assert!(fsx::read_text(&renamed.join("CSE 21/Binary search.md")).unwrap().contains("First words."));
		assert_eq!(write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Two in one box." }))).unwrap().get("kept"), None);
		assert!(fsx::read_text(&renamed.join("CSE 21/Pigeonhole.md")).unwrap().contains("Two in one box."));
	}

	#[test]
	fn a_copy_of_a_vault_with_a_handed_over_note_leaves_its_body_alone() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		second_vault(&fx);
		with_text(&fx, "Other words.");
		let copy = fx.vault.with_file_name("Copy");
		std::fs::create_dir_all(copy.join("Mine")).unwrap();
		std::fs::copy(fx.vault.join("Mine/Binary search.md"), copy.join("Mine/Binary search.md")).unwrap();
		pick(&fx, &copy);
		with_text(&fx, "Third words.");
		assert_eq!(body(&copy.join("Mine/Binary search.md")), "My own words.\n");
	}

	const HANDED_OVER: &str = "---\ngodspeed: keep\n---\nMy own words.\n";

	/// A lesson adds a question and an answer to the topic's note.
	fn ask_and_answer(fx: &Fixture) {
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Third words.", "recall": "Why halve?" }))).unwrap();
	}

	/// The learner hands over the topic's note at `path` in the vault picked now.
	fn hand_over_own(fx: &Fixture, vault: &Path, path: &str) {
		let file = vault.join(path);
		std::fs::create_dir_all(file.parent().unwrap()).unwrap();
		fsx::write_text_atomic(&file, HANDED_OVER).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(fx, "t1")["state"].as_str(), Some("kept"));
	}

	#[test]
	fn a_vault_that_takes_the_name_of_a_deleted_one_keeps_a_handed_over_body() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		with_text(&fx, "Other words.");
		hand_over_own(&fx, &second, "CSE 21/Binary search.md");
		std::fs::remove_dir_all(&fx.vault).unwrap();
		move_vault(&fx, &second, &fx.vault);
		ask_and_answer(&fx);
		assert_eq!(body(&fx.vault.join("CSE 21/Binary search.md")), "My own words.\n");
	}

	#[test]
	fn a_copy_of_a_vault_is_not_taken_for_a_deleted_one() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		with_text(&fx, "First words.");
		write(&fx, "t2");
		hand_over_own(&fx, &fx.vault, "CSE 21/Binary search.md");
		let second = second_vault(&fx);
		with_text(&fx, "Other words.");
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Too many items." }))).unwrap();
		pick(&fx, &fx.vault);
		std::fs::remove_dir_all(second).unwrap();
		let copy = fx.vault.with_file_name("Copy");
		std::fs::create_dir_all(copy.join("CSE 21")).unwrap();
		for name in ["CSE 21/Binary search.md", "CSE 21/Pigeonhole.md"] {
			std::fs::copy(fx.vault.join(name), copy.join(name)).unwrap();
		}
		pick(&fx, &copy);
		ask_and_answer(&fx);
		assert_eq!(body(&copy.join("CSE 21/Binary search.md")), "My own words.\n");
		assert_eq!(write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Two in one box." }))).unwrap().get("kept"), None);
		assert!(fsx::read_text(&copy.join("CSE 21/Pigeonhole.md")).unwrap().contains("Two in one box."));
	}

	#[test]
	fn a_handed_over_note_moved_to_another_vault_keeps_its_body_there() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		hand_over_own(&fx, &second, "Mine/Binary search.md");
		std::fs::remove_dir_all(fx.vault.join("CSE 21")).unwrap();
		std::fs::rename(second.join("Mine"), fx.vault.join("Mine")).unwrap();
		pick(&fx, &fx.vault);
		ask_and_answer(&fx);
		assert_eq!(body(&fx.vault.join("Mine/Binary search.md")), "My own words.\n");
	}

	#[test]
	fn a_handed_over_note_that_is_away_when_its_vault_is_picked_again_keeps_its_body() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		with_text(&fx, "Other words.");
		pick(&fx, &fx.vault);
		hand_over_own(&fx, &fx.vault, "CSE 21/Binary search.md");
		pick(&fx, &second);
		let (file, aside) = (fx.vault.join("CSE 21/Binary search.md"), fx.vault.with_file_name("aside.md"));
		std::fs::rename(&file, &aside).unwrap();
		pick(&fx, &fx.vault);
		pick(&fx, &second);
		pick(&fx, &fx.vault);
		std::fs::rename(&aside, &file).unwrap();
		minute_check(&fx.app);
		ask_and_answer(&fx);
		assert_eq!(body(&file), "My own words.\n");
	}

	#[cfg(unix)]
	#[test]
	fn a_vault_picked_through_a_link_is_the_same_vault() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let link = fx.vault.with_file_name("Link");
		std::os::unix::fs::symlink(&fx.vault, &link).unwrap();
		with_text(&fx, "First words.");
		pick(&fx, &link);
		assert_eq!(note_of(&fx, "t1").get(ELSEWHERE), None);
		with_text(&fx, "Second words.");
		second_vault(&fx);
		with_text(&fx, "Other words.");
		pick(&fx, &fx.vault);
		let answer = with_text(&fx, "Third words.");
		assert_eq!((answer["status"].as_str(), answer.get("kept")), (Some("updated"), None), "{answer:?}");
	}

	#[test]
	fn a_note_handed_over_in_one_vault_may_be_the_learners_while_another_is_picked() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		std::fs::create_dir_all(second.join("Mine")).unwrap();
		fsx::write_text_atomic(&second.join("Mine/Binary search.md"), "---\ngodspeed: keep\n---\nMy own words.\n").unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
		assert!(may_be_learners(&note_of(&fx, "t1")));
	}

	#[test]
	fn a_note_deleted_in_one_vault_stays_deleted_there_after_another() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		with_text(&fx, "Other words.");
		write(&fx, "t2");
		std::fs::remove_file(second.join("CSE 21/Binary search.md")).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
		pick(&fx, &fx.vault);
		assert_eq!(with_text(&fx, "Third words.")["status"].as_str(), Some("updated"));
		pick(&fx, &second);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
		assert!(write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Fourth words." }))).is_err());
	}

	#[test]
	fn a_note_deleted_in_one_vault_is_not_taken_for_deleted_in_the_next() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		with_text(&fx, "First words.");
		write(&fx, "t2");
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		minute_check(&fx.app);
		let second = second_vault(&fx);
		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Second words.", "asked": true }))).unwrap();
		pick(&fx, &second);
		assert_eq!(with_text(&fx, "Other words.")["status"].as_str(), Some("written"));
	}

	#[test]
	fn a_note_of_godspeeds_is_not_taken_for_a_handed_over_one_of_another_vault() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		let second = second_vault(&fx);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": [{ "id": "m1", "kind": "Off by one", "text": "Counted n steps." }] }))).unwrap();
		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		pick(&fx, &second);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
	}

	#[test]
	fn a_refresh_of_keys_makes_no_note_in_a_vault_just_picked() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = second_vault(&fx);
		assert!(write_vault_note(&fx.app, &fx.request("t1", json!({}))).is_err());
		assert!(!second.join("CSE 21").exists());
	}

	#[test]
	fn a_space_goes_on_in_the_folder_it_used_in_each_vault() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
		fx.write("Mine/Pigeonhole.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		assert_eq!(write(&fx, "t1"), is("written", "CSE 21/Binary search.md"));
		let second = fx.vault.with_file_name("Second");
		std::fs::create_dir_all(second.join("CSE 21")).unwrap();
		pick(&fx, &second);
		assert_eq!(write(&fx, "t1"), is("written", "CSE 21 (2)/Binary search.md"));
		pick(&fx, &fx.vault);
		assert_eq!(write(&fx, "t3"), is("written", "CSE 21/Graphs.md"));
		pick(&fx, &second);
		assert_eq!(write(&fx, "t3"), is("written", "CSE 21 (2)/Graphs.md"));
	}

	#[test]
	fn another_vault_is_not_picked_while_a_note_is_being_written() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let second = fx.vault.with_file_name("Second");
		std::fs::create_dir_all(&second).unwrap();
		std::thread::scope(|scope| {
			let writing = fx.app.vault.writing.lock();
			let picking = scope.spawn(|| pick(&fx, &second));
			std::thread::sleep(std::time::Duration::from_millis(100));
			let path = super::super::setup::setting(&fx.app).unwrap().path;
			drop(writing);
			picking.join().unwrap();
			assert_eq!(path, Some(fx.vault.to_string_lossy().into_owned()));
		});
	}

	#[cfg(unix)]
	#[test]
	fn a_vault_that_cannot_be_read_is_not_picked() {
		use std::os::unix::fs::PermissionsExt;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		with_text(&fx, "First words.");
		let second = fx.vault.with_file_name("Second");
		std::fs::create_dir_all(&second).unwrap();
		std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o000)).unwrap();
		let refused = change_vault(&fx.app, &json!({ "path": second.to_string_lossy() }));
		std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert_eq!(refused.unwrap_err(), "The folder could not be read.");
		assert_eq!(with_text(&fx, "Second words.")["status"].as_str(), Some("updated"));
	}

	#[test]
	fn a_deleted_note_the_learner_puts_back_is_updated_again() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write(&fx, "t1");
		let (file, aside) = (fx.vault.join("CSE 21/Binary search.md"), fx.vault.with_file_name("aside.md"));
		for checked_after in [true, false] {
			std::fs::rename(&file, &aside).unwrap();
			minute_check(&fx.app);
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
			std::fs::rename(&aside, &file).unwrap();
			if checked_after {
				minute_check(&fx.app);
				assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
			}
			assert_eq!(write(&fx, "t1"), is("updated", "CSE 21/Binary search.md"));
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
		}
	}

	#[test]
	fn a_handed_over_note_put_back_keeps_its_own_body() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		let (file, aside) = (fx.vault.join("Mine/Binary search.md"), fx.vault.with_file_name("aside.md"));
		for marked in [true, false] {
			std::fs::rename(&file, &aside).unwrap();
			minute_check(&fx.app);
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
			if !marked {
				// As an older record, saved without the mark.
				fx.app.stores.vault_notes.update(|rec| {
					rec.get_mut("notes").and_then(|n| n.get_mut("t1")).and_then(Json::as_obj_mut).unwrap().remove(WAS_KEPT);
					Ok(())
				})
				.unwrap();
			}
			std::fs::rename(&aside, &file).unwrap();
			write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words.", "asked": true }))).unwrap();
			let text = fx.read("Mine/Binary search.md");
			assert!(text.contains("My own words.") && !text.contains("Teacher words."), "{text}");
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		}
	}

	/// The learner hands over a note, deletes it and asks for the topic's note again, so godspeed
	/// writes its own at "CSE 21/Binary search.md". Gives where the learner's file is now. Both
	/// files have the same mistake and the same link.
	fn write_after_a_handed_over_note(fx: &Fixture) -> PathBuf {
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n\n## Related\n- [[Pigeonhole]]\n");
		minute_check(&fx.app);
		write(fx, "t2");
		let mistakes = json!([{ "kind": "Off by one", "text": "Counted n steps." }]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": mistakes }))).unwrap();
		let aside = fx.vault.with_file_name("aside.md");
		std::fs::rename(fx.vault.join("Mine/Binary search.md"), &aside).unwrap();
		minute_check(&fx.app);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "First words.", "links": ["Pigeonhole"], "mistakes": mistakes, "asked": true }))).unwrap();
		assert!(fx.read("CSE 21/Binary search.md").contains("First words."));
		aside
	}

	fn body(file: &Path) -> String {
		Doc::parse(&fsx::read_text(file).unwrap()).body
	}

	#[test]
	fn a_note_written_after_a_handed_over_one_is_updated_when_renamed_or_put_back() {
		for (checked_before, put_back) in [(true, false), (false, false), (true, true), (false, true)] {
			let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
			write_after_a_handed_over_note(&fx);
			let (file, away) = (fx.vault.join("CSE 21/Binary search.md"), fx.vault.with_file_name("away.md"));
			let now = if put_back { "CSE 21/Binary search.md" } else { "CSE 21/Bisect.md" };
			std::fs::rename(&file, &away).unwrap();
			if put_back {
				minute_check(&fx.app);
				assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
			}
			std::fs::rename(&away, fx.vault.join(now)).unwrap();
			if checked_before {
				minute_check(&fx.app);
				assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
			}
			assert_eq!(write(&fx, "t1"), is("updated", now));
			assert!(fx.read(now).contains("Halving the boxes."), "{}", fx.read(now));
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
		}
	}

	#[test]
	fn a_handed_over_note_put_back_after_godspeed_wrote_its_own_keeps_its_body() {
		for checked_before in [true, false] {
			let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
			let aside = write_after_a_handed_over_note(&fx);
			let before = body(&aside);
			std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
			minute_check(&fx.app);
			let file = fx.vault.join("Mine/Binary search.md");
			std::fs::rename(&aside, &file).unwrap();
			if checked_before {
				minute_check(&fx.app);
			}
			assert_eq!(write(&fx, "t1"), is("updated", "Mine/Binary search.md"));
			assert_eq!(body(&file), before);
			assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		}
	}

	#[test]
	fn a_note_of_godspeeds_the_learner_handed_over_keeps_its_body_when_put_back() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write(&fx, "t1");
		let text = fx.read("CSE 21/Binary search.md").replace("godspeed: t1", "godspeed: keep");
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		fx.write("Mine/Search.md", &text);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Search.md", "asked": true }))).unwrap();
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		let (file, aside) = (fx.vault.join("Mine/Search.md"), fx.vault.with_file_name("aside.md"));
		std::fs::rename(&file, &aside).unwrap();
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("removed"));
		std::fs::rename(&aside, &file).unwrap();
		let before = body(&file);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words." }))).unwrap();
		assert_eq!(body(&file), before);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
	}

	#[test]
	fn picking_the_folder_again_locks_only_the_learners_own_file() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let aside = write_after_a_handed_over_note(&fx);
		change_vault(&fx.app, &json!({ "path": null })).unwrap();
		pick(&fx, &fx.vault);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("active"));
		assert_eq!(write(&fx, "t1"), is("updated", "CSE 21/Binary search.md"));
		assert!(fx.read("CSE 21/Binary search.md").contains("Halving the boxes."));

		// The other folder has the learner's own file where godspeed's note is in this one.
		let second = fx.vault.with_file_name("Second");
		let file = second.join("CSE 21/Binary search.md");
		std::fs::create_dir_all(second.join("CSE 21")).unwrap();
		std::fs::rename(&aside, &file).unwrap();
		let before = body(&file);
		pick(&fx, &second);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		assert_eq!(write(&fx, "t1"), is("updated", "CSE 21/Binary search.md"));
		assert_eq!(body(&file), before);
	}

	#[test]
	fn a_renamed_space_folder_takes_the_new_notes() {
		for checked_before in [true, false] {
			let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
			write(&fx, "t1");
			std::fs::rename(fx.vault.join("CSE 21"), fx.vault.join("Discrete math")).unwrap();
			if checked_before {
				minute_check(&fx.app);
			}
			assert_eq!(write(&fx, "t2"), is("written", "Discrete math/Pigeonhole.md"));
			assert!(!fx.vault.join("CSE 21").exists());
			let hits = search_vault(&fx.app, &json!({ "query": "boxes", "space_id": fx.space_id })).unwrap();
			assert_eq!(hits["notes"].items().len(), 2, "{hits:?}");
		}
	}

	#[test]
	fn a_renamed_space_folder_is_followed_with_a_note_of_the_learners_elsewhere_or_one_in_a_subfolder() {
		for theirs in [true, false] {
			let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
			write(&fx, "t1");
			if theirs {
				fx.write("Mine/Pigeonhole.md", "---\ngodspeed: keep\n---\nMy own words.\n");
				minute_check(&fx.app);
				assert_eq!(note_of(&fx, "t2")["state"].as_str(), Some("kept"));
			} else {
				write(&fx, "t2");
				std::fs::create_dir_all(fx.vault.join("CSE 21/Week 1")).unwrap();
				std::fs::rename(fx.vault.join("CSE 21/Pigeonhole.md"), fx.vault.join("CSE 21/Week 1/Pigeonhole.md")).unwrap();
			}
			std::fs::rename(fx.vault.join("CSE 21"), fx.vault.join("Discrete math")).unwrap();
			minute_check(&fx.app);
			assert_eq!(write(&fx, "t3"), is("written", "Discrete math/Graphs.md"), "theirs: {theirs}");
			assert!(!fx.vault.join("CSE 21").exists(), "theirs: {theirs}");
		}
	}

	#[test]
	fn a_deleted_spaces_folder_name_is_free_for_a_new_space() {
		for renamed_to_it in [false, true] {
			let mut fx = Fixture::new(&[("t1", "Binary search")]);
			write(&fx, "t1");
			fx.app.stores.spaces.delete_space(&fx.space_id).unwrap();
			fx.space_id = new_space(&fx.app, &[("t2", "Pigeonhole"), ("t3", "Graphs")]);
			let old = fx.vault.join("CSE 21");
			if renamed_to_it {
				assert_eq!(write(&fx, "t2"), is("written", "CSE 21 (2)/Pigeonhole.md"), "the old folder is still there");
				std::fs::remove_dir_all(&old).unwrap();
				std::fs::rename(fx.vault.join("CSE 21 (2)"), &old).unwrap();
				minute_check(&fx.app);
			} else {
				std::fs::remove_dir_all(&old).unwrap();
				assert_eq!(write(&fx, "t2"), is("written", "CSE 21/Pigeonhole.md"));
			}
			assert_eq!(write(&fx, "t3"), is("written", "CSE 21/Graphs.md"));
			assert!(!fx.vault.join("CSE 21 (2)").exists());
		}
	}

	#[test]
	fn a_space_folder_renamed_past_the_most_notes_read_gets_no_second_copies() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
		fx.fill_past_the_limit();
		write(&fx, "t1");
		write(&fx, "t2");
		std::fs::rename(fx.vault.join("CSE 21"), fx.vault.join("Discrete math")).unwrap();
		minute_check(&fx.app);
		let refused = |topic: &str| write_vault_note(&fx.app, &fx.request(topic, json!({ "text": "Halving the boxes." }))).unwrap_err();
		assert!(refused("t1").contains("more notes than godspeed reads"));
		// The first note of another topic makes the space's folder again. The others keep their paths.
		assert_eq!(write(&fx, "t3"), is("written", "CSE 21/Graphs.md"));
		minute_check(&fx.app);
		for (topic, name) in [("t1", "Binary search.md"), ("t2", "Pigeonhole.md")] {
			assert!(refused(topic).contains("more notes than godspeed reads"));
			assert!(!fx.vault.join("CSE 21").join(name).exists(), "a second copy of {name} was written");
			assert_eq!(note_of(&fx, topic)["state"].as_str(), Some("active"));
		}
	}

	#[test]
	fn a_handed_over_note_out_of_sight_keeps_its_body_after_the_learner_asked_for_a_new_one() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
		fx.fill_past_the_limit();
		let mine = fx.vault.join("Mine/Halving.md");
		std::fs::rename(fx.vault.join("Mine/Binary search.md"), &mine).unwrap();
		let before = body(&mine);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words.", "asked": true }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		std::fs::remove_dir_all(fx.vault.join("A many")).unwrap();
		assert_eq!(write(&fx, "t1"), is("updated", "Mine/Halving.md"));
		assert_eq!(body(&mine), before);
		assert_eq!(note_of(&fx, "t1")["state"].as_str(), Some("kept"));
	}

	#[test]
	fn a_folder_that_is_the_vaults_top_or_another_spaces_is_not_taken() {
		let fx = Fixture::new(&[]);
		fx.write("Loose.md", "a");
		fx.write("Shared/One.md", "b");
		for path in ["Loose.md", "Shared/One.md"] {
			let mut rec = json!({ "folders": { "s1": "Gone" }, "notes": { "t1": { "spaceId": "s1", "path": path, "state": "active" } } });
			rec.get_mut("folders").unwrap().try_set(&fx.space_id, "Shared").unwrap();
			assert!(!follow_folders(&mut rec, &fx.vault, &fx.app.stores.spaces), "{path}");
		}
	}

	#[test]
	fn a_deleted_space_folder_comes_back_with_each_note() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write(&fx, "t1");
		write(&fx, "t2");
		std::fs::remove_dir_all(fx.vault.join("CSE 21")).unwrap();
		assert_eq!(write(&fx, "t1"), is("written", "CSE 21/Binary search.md"));
		minute_check(&fx.app);
		assert_eq!(write(&fx, "t2"), is("written", "CSE 21/Pigeonhole.md"));
		assert_eq!(note_of(&fx, "t2")["state"].as_str(), Some("active"));
	}
}
