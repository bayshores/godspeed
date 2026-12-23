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

use super::index::VaultReader;
use super::whereabouts::{is_gone, is_icloud_placeholder};

/// The mark of a note whose file or key was gone while it was `Kept`: when the file is found again
/// or the key is back, its body is still the learner's own.
pub(super) const WAS_KEPT: &str = "wasKept";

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
	state_of(note) == Some(NoteState::Yours) || state_at(note, "", "") == NoteState::Kept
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

/// A space whose folder is gone uses the one folder that all its notes are in now, since the
/// learner renamed it. The vault's top folder and another space's folder are never taken. True
/// when a space has another folder now.
pub(super) fn follow_folders(rec: &mut Json, vault: &Path) -> bool {
	let mut parents: BTreeMap<String, HashSet<String>> = BTreeMap::new();
	let mut written: HashSet<String> = HashSet::new();
	for (_, note) in rec["notes"].as_obj().into_iter().flatten() {
		let state = state_of(note);
		let (Some(space), Some(path)) = (note["spaceId"].as_str(), path_on_disk(vault, note)) else { continue };
		if !matches!(state, Some(NoteState::Active | NoteState::Kept)) {
			continue;
		}
		parents.entry(space.to_owned()).or_default().insert(path.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned());
		if state == Some(NoteState::Active) {
			written.insert(space.to_owned());
		}
	}
	let Some(folders) = rec.get_mut("folders").and_then(Json::as_obj_mut) else { return false };
	let mut changed = false;
	// A space with only the learner's own notes says nothing about where godspeed's go.
	for (space, parents) in parents.into_iter().filter(|(space, _)| written.contains(space)) {
		if folders.get(&space).and_then(Json::as_str).is_some_and(|folder| !is_gone(vault, folder).unwrap_or(false)) || parents.len() != 1 {
			continue;
		}
		let Some(folder) = parents.into_iter().next().filter(|folder| !folder.is_empty()) else { continue };
		if folders.iter().any(|(other, used)| *other != space && used.as_str() == Some(folder.as_str())) {
			continue;
		}
		folders.insert(space, folder);
		changed = true;
	}
	changed
}

/// The folder the space's new notes go in; None before its first note. One that is not there any
/// more was renamed or deleted, so its notes are settled first. In a vault past the most notes read
/// (`capped`), a note not in `found` may still be there, so its path is kept and it is not written
/// a second time. An error when the disk does not say whether the folder is there.
pub(super) fn space_folder(rec: &mut Json, vault: &Path, found: &HashMap<String, String>, capped: bool, space_id: &str) -> Result<Option<String>, String> {
	let folder = rec["folders"][space_id].as_str().map(str::to_owned);
	let Some(gone) = &folder else { return Ok(None) };
	if !is_gone(vault, gone)? {
		return Ok(folder);
	}
	let inside = format!("{gone}/");
	settle_missing(rec, vault, found, !capped, |_, note| note["spaceId"].as_str() == Some(space_id) && note["path"].as_str().is_some_and(|path| path.starts_with(&inside)))?;
	follow_folders(rec, vault);
	Ok(rec["folders"][space_id].as_str().map(str::to_owned))
}

/// The learner picked another vault. The paths and folders of the old one say nothing about it,
/// so only those that hold here too are kept. A note the learner deleted stays deleted. `reader` has
/// read the new vault.
pub(super) fn enter_vault(rec: &mut Json, vault: &Path, reader: &VaultReader) -> Result<(), String> {
	settle_missing(rec, vault, &reader.topic_paths(), true, |topic, note| path_on_disk(vault, note).is_none_or(|path| reader.is_anothers(path, topic)))?;
	let mut used: HashSet<String> = HashSet::new();
	for (_, note) in rec.get_mut("notes").and_then(Json::as_obj_mut).into_iter().flat_map(Obj::iter_mut) {
		if !matches!(state_of(note), Some(NoteState::Active | NoteState::Kept)) {
			continue;
		}
		let Some(path) = path_on_disk(vault, note) else { continue };
		// Which vault the handed-over note was in is not known, so a file here without godspeed's
		// words counts as it.
		if note[WAS_KEPT].truthy() && !has_godspeeds_words(note, &text_at(vault, path)) {
			mark_kept(note)?;
		}
		used.insert(note["spaceId"].str_or_empty().to_owned());
	}
	if let Some(folders) = rec.get_mut("folders").and_then(Json::as_obj_mut) {
		folders.retain(|space, _| used.contains(space));
	}
	follow_folders(rec, vault);
	Ok(())
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use super::super::test_support::Fixture;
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
		assert_eq!(fx.app.stores.vault_notes.read(), before);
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
			let mut rec = json!({ "folders": { "s1": "Gone", "s2": "Shared" }, "notes": { "t1": { "spaceId": "s1", "path": path, "state": "active" } } });
			assert!(!follow_folders(&mut rec, &fx.vault), "{path}");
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
