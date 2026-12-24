//! The minute check of the vault: rereads it, follows godspeed's notes the learner renamed or
//! moved, notices a note the learner deleted, takes over notes handed over with
//! `godspeed: keep`, and writes the notes that waited for the vault.

use std::collections::HashMap;
use std::path::Path;

use gs_base::clock;
use gs_base::text::composed;
use gs_core::spaces::today_note::local_day;
use gs_core::vault::note_record::NoteState;
use gs_json::{Json, json};

use super::record::{ELSEWHERE, follow_folders, is_handed_over_at, mark_found, mark_handed_over, mark_removed, state_of};
use super::topic_data::regrouped_topics;
use super::unwritten::Unwritten;
use super::waiting::{waits_for_space, without_refs};
use super::whereabouts::{Missing, Sight, may_link_to};
use super::write::{hand_over, picked_vault, text_to_change, write_note, write_vault_note};
use super::{log, notes_changed, reread, rescan, with_reader};
use crate::App;

/// Everything the vault needs once a minute, and again when the learner presses Try again.
pub fn minute_check(app: &App) {
	if !picked_vault(app) || rescan(app).is_err() {
		return;
	}
	let mut changed = false;
	for step in [follow_files, take_over_kept, write_waiting, refresh_keys] {
		match step(app) {
			Ok(did) => changed |= did,
			Err(err) => log("check", &err),
		}
	}
	if changed {
		notes_changed(app);
	}
}

enum Seen {
	Found(String, String),
	Gone(String),
}

/// A note godspeed wrote that is no longer at its recorded path is found again by its
/// `godspeed` key. So are a removed one the learner put back, and one that lost its key and has it
/// again. A space whose folder was renamed uses the new name. A note the learner deleted (`Missing::Deleted`) is marked removed, but only when
/// it is the only one gone: several at once mean a moved folder or a sync still running.
fn follow_files(app: &App) -> Result<bool, String> {
	let _writing = app.vault.writing.lock();
	let Some(vault) = super::setup::setting(app)?.path else { return Ok(false) };
	let vault = Path::new(&vault);
	let mut record = app.stores.vault_notes.read();
	let seen = with_reader(app, |r| {
		let mut seen = Vec::new();
		for (topic, note) in record["notes"].as_obj().into_iter().flatten() {
			let Some(state) = state_of(note) else { continue };
			let path = note["path"].as_str();
			let sight = Sight::of(r, topic, path);
			if state == NoteState::Yours {
				// A note of the learner's own that is still there keeps its place in the record.
				if let Some(now) = sight.found.filter(|now| path.is_none_or(|path| path == now || !may_link_to(vault, path))) {
					seen.push(Seen::Found(topic.to_owned(), now));
				}
				continue;
			}
			let removed = state == NoteState::Removed;
			if !removed && path.is_some_and(|path| sight.is_at(vault, path)) {
				continue;
			}
			match &sight.found {
				Some(now) => seen.push(Seen::Found(topic.to_owned(), now.to_owned())),
				None if !removed && path.is_some_and(|path| matches!(sight.missing(vault, path), Missing::Deleted)) => seen.push(Seen::Gone(topic.to_owned())),
				None => {}
			}
		}
		seen
	})
	.map_err(|e| e.message())?;
	let gone = seen.iter().filter(|s| matches!(s, Seen::Gone(_))).count();
	// The copy tells whether a folder has to follow, so a minute with nothing new writes nothing.
	if seen.is_empty() && !follow_folders(&mut record, vault, &app.stores.spaces) {
		return Ok(false);
	}
	app.stores.vault_notes.update(|rec| {
		let notes = rec.get_mut("notes").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no notes.")?;
		for item in &seen {
			match item {
				Seen::Found(topic, now) => {
					if let Some(note) = notes.get_mut(topic) {
						mark_found(note, vault, now)?;
					}
				}
				Seen::Gone(topic) if gone == 1 => {
					if let Some(note) = notes.get_mut(topic) {
						mark_removed(note)?;
					}
				}
				Seen::Gone(_) => {}
			}
		}
		follow_folders(rec, vault, &app.stores.spaces);
		Ok(())
	})?;
	Ok(true)
}

/// A topic a note with `godspeed: keep` may be for.
struct Topic {
	id: String,
	/// Composed and lowercase, as the note's name is compared.
	name: String,
	space_id: String,
}

/// The topic the note at `path` is for: the only one recorded with this note, else the only one
/// named like it.
fn topic_of_kept<'a>(topics: &'a [Topic], notes: &Json, path: &str, name: &str) -> Option<&'a Topic> {
	let only = |is_it: &dyn Fn(&Topic) -> bool| {
		let mut matches = topics.iter().filter(|topic| is_it(topic));
		matches.next().filter(|_| matches.next().is_none())
	};
	let recorded = |topic: &Topic| {
		let note = &notes[topic.id.as_str()];
		note["path"].as_str() == Some(path) && state_of(note) != Some(NoteState::Removed)
	};
	only(&recorded).or_else(|| only(&|topic: &Topic| topic.name == name))
}

/// The topic's `note` is another one than the one at `path`. A note the learner deleted keeps its
/// path, and theirs may take its place. So may it when the note recorded as theirs is gone and
/// `follow_files` found no other with the topic's key.
fn has_another_note(vault: &Path, note: &Json, path: &str) -> bool {
	note["path"].as_str().filter(|recorded| *recorded != path).is_some_and(|recorded| match state_of(note) {
		Some(NoteState::Removed) => false,
		Some(NoteState::Yours) => may_link_to(vault, recorded),
		_ => true,
	})
}

/// A note with `godspeed: keep` gets the id of its topic (`topic_of_kept`) in place of `keep`. Any
/// other note stays for the teacher to match. The record is saved first: a note with the topic's id
/// that no record calls the learner's would count as godspeed's.
fn take_over_kept(app: &App) -> Result<bool, String> {
	let _writing = app.vault.writing.lock();
	let Some(vault) = super::setup::setting(app)?.path else { return Ok(false) };
	let vault = Path::new(&vault);
	let kept = with_reader(app, |r| r.kept_paths().into_iter().filter_map(|p| Some((p.to_owned(), composed(&r.note(p)?.name).to_lowercase()))).collect::<Vec<_>>()).map_err(|e| e.message())?;
	if kept.is_empty() {
		return Ok(false);
	}
	let mut topics: Vec<Topic> = Vec::new();
	for space in app.stores.spaces.list_space_records().iter().filter(|s| !s["closed"].truthy()) {
		let space_id = space["id"].str_or_empty();
		let snapshot = app.stores.graphs.read_topics(Some(space_id))?.unwrap_or(Json::Null);
		topics.extend(snapshot["topics"].items().iter().map(|t| Topic { id: t["id"].str_or_empty().to_owned(), name: composed(t["name"].str_or_empty()).to_lowercase(), space_id: space_id.to_owned() }));
	}
	let mut changed = false;
	for (path, name) in kept {
		let record = app.stores.vault_notes.read();
		let Some(Topic { id: topic, space_id, .. }) = topic_of_kept(&topics, &record["notes"], &path, &name) else { continue };
		let before = record["notes"][topic.as_str()].clone();
		// A check that was cut off left the note recorded with `keep` still in it.
		let recorded = is_handed_over_at(&before, &path);
		if !recorded {
			if has_another_note(vault, &before, &path) {
				continue;
			}
			// A note that cannot be changed is refused before it is recorded.
			let text = match text_to_change(vault, &path) {
				Ok(text) => text,
				Err(why) => {
					log("note not taken over", &why.message());
					continue;
				}
			};
			app.stores.vault_notes.update(|rec| mark_handed_over(rec, topic, space_id, &path, &text))?;
		}
		if let Err(why) = hand_over(vault, &path, topic) {
			log("note not taken over", &why);
			if !recorded {
				app.stores.vault_notes.update(|rec| {
					let notes = rec.get_mut("notes").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no notes.")?;
					if before.is_null() {
						notes.remove(topic);
					} else {
						notes.insert(topic, before);
					}
					Ok(())
				})?;
			}
			continue;
		}
		let _ = reread(app, &path);
		refresh_keys_again(app, space_id);
		changed = true;
	}
	Ok(changed)
}

/// Writes each request that waited for the vault. One for a closed space waits until the learner
/// opens it again. One that is refused (its topic is gone) is dropped with a log line. One that
/// failed for a reason that may pass stays, with that reason for the notice.
fn write_waiting(app: &App) -> Result<bool, String> {
	let record = app.stores.vault_notes.read();
	let waiting: Vec<(String, Json)> = record["notes"].as_obj().into_iter().flatten().filter(|(_, n)| !n["pending"].is_null() && !waits_for_space(app, &n["pending"])).map(|(t, n)| (t.to_owned(), n["pending"].clone())).collect();
	for (topic, request) in &waiting {
		// `write_note` adds what the record still holds, and leaves the links and source out only
		// when they are refused. Sent whole, this request would put them back.
		let Err(unwritten) = write_note(app, &without_refs(request)) else { continue };
		let line = match &unwritten {
			Unwritten::Refused(_) => None,
			Unwritten::NotNow { line, .. } => Some(*line),
		};
		// The reason is logged and saved once, not at every check.
		if line.is_some() && record["notes"][topic.as_str()]["failure"].as_str() == line {
			continue;
		}
		log(&format!("waiting note for {topic} {}", if line.is_some() { "still waits" } else { "dropped" }), &unwritten.message());
		app.stores.vault_notes.update(|rec| {
			let Some(note) = rec.get_mut("notes").and_then(Json::as_obj_mut).and_then(|n| n.get_mut(topic)).and_then(Json::as_obj_mut) else { return Ok(()) };
			if let Some(line) = line {
				note.insert("failure", line);
			} else if note.get("pending") == Some(request) {
				// Another request may have come to wait since this one was refused.
				note.remove("pending");
				note.remove("failure");
			}
			Ok(())
		})?;
	}
	Ok(!waiting.is_empty())
}

/// The mark on the record of a topic that is taking over a note, until the move is done: the topic the
/// note comes from.
const TAKEN_FROM: &str = "takenFrom";

/// The note of a topic that a regrouping dropped becomes the note of the topic that took its facts,
/// when that one never had a note. Only the id in its `godspeed` key changes, and a note that cannot
/// be written keeps its record. The learner's own is recorded for both topics while its file changes,
/// so it counts as the learner's at every moment, and a move that was cut off (`TAKEN_FROM`) is
/// finished. One with a file in another notes folder too is left alone, since that file would keep the
/// old id.
fn follow_regrouped(app: &App, vault: &Path, space_id: &str, regrouped: &HashMap<String, String>) -> Result<(), String> {
	let _writing = app.vault.writing.lock();
	let notes = app.stores.vault_notes.read()["notes"].clone();
	for (topic, note) in notes.as_obj().into_iter().flatten() {
		let is_written = matches!(state_of(note), Some(NoteState::Active | NoteState::Kept)) && note["pending"].is_null() && note[ELSEWHERE].is_null();
		let (Some(heir), Some(path)) = (regrouped.get(topic), note["path"].as_str()) else { continue };
		let mut heirs = app.stores.vault_notes.read()["notes"][heir.as_str()].clone();
		let is_taking_over = heirs[TAKEN_FROM].as_str() == Some(topic);
		let record_for = |records: &[(&str, &Json)]| {
			app.stores.vault_notes.update(|rec| {
				let notes = rec.get_mut("notes").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no notes.")?;
				notes.remove(topic);
				notes.remove(heir);
				for (topic, note) in records {
					notes.insert(*topic, (*note).clone());
				}
				Ok(())
			})
		};
		if is_taking_over && with_reader(app, |r| heirs["path"].as_str().is_some_and(|at| r.path_of_topic(heir, Some(at)) == Some(at))).map_err(|e| e.message())? {
			// Cut off after its file got the new id: only the record is left.
			if let Some(fields) = heirs.as_obj_mut() {
				fields.remove(TAKEN_FROM);
			}
			record_for(&[(heir, &heirs)])?;
			continue;
		}
		if !is_written || note["spaceId"].as_str() != Some(space_id) || !(heirs.is_null() || is_taking_over) {
			continue;
		}
		let moves = with_reader(app, |r| r.path_of_topic(topic, Some(path)) == Some(path) && r.path_of_topic(heir, None).is_none()).map_err(|e| e.message())?;
		if !moves {
			continue;
		}
		let is_theirs = state_of(note) == Some(NoteState::Kept);
		if is_theirs {
			let mut taken = note.clone();
			taken.try_set(TAKEN_FROM, topic)?;
			record_for(&[(topic, note), (heir, &taken)])?;
		}
		if let Err(why) = hand_over(vault, path, heir) {
			log(&format!("note of {topic} not moved to {heir}"), &why);
			if is_theirs {
				record_for(&[(topic, note)])?;
			}
			continue;
		}
		let saved = record_for(&[(heir, note)]);
		if saved.is_err() {
			hand_over(vault, path, topic)?;
		}
		let _ = reread(app, path);
		saved?;
	}
	Ok(())
}

/// Once a day per space, the notes it has are written again with no new words, so their
/// `confidence`, `next_review` and `test` follow the record. A note whose file is gone is left
/// for `follow_files`, and one whose topic a regrouping dropped goes on as it is unless it could
/// move (`follow_regrouped`). `refresh_keys_again` asks for it again the same day, also while it runs.
fn refresh_keys(app: &App) -> Result<bool, String> {
	let Some(vault) = super::setup::setting(app)?.path else { return Ok(false) };
	let vault = Path::new(&vault);
	let today = local_day(clock::now_ms());
	let days = app.stores.vault_notes.read()["keyUpdates"].clone();
	let mut wrote = false;
	for space in app.stores.spaces.list_space_records().iter().filter(|s| !s["closed"].truthy()) {
		let space_id = space["id"].str_or_empty();
		if days[space_id].as_str() == Some(today.as_str()) {
			continue;
		}
		// `refresh_keys_again` takes this out when an answer comes too late for a note already written.
		app.stores.vault_notes.update(|rec| rec.get_mut("keyUpdates").ok_or("vault-notes.json has no keyUpdates.")?.try_set(space_id, ""))?;
		let regrouped = regrouped_topics(app, space_id).unwrap_or_else(|why| {
			log("topics of dropped notes not known", &why);
			HashMap::new()
		});
		follow_regrouped(app, vault, space_id, &regrouped)?;
		let record = app.stores.vault_notes.read();
		let due: Vec<&str> = with_reader(app, |r| {
			let is_there = |topic: &str, note: &Json| note["path"].as_str().is_some_and(|path| Sight::of(r, topic, Some(path)).is_at(vault, path));
			record["notes"].as_obj().into_iter().flatten().filter(|(topic, n)| n["spaceId"].as_str() == Some(space_id) && n["pending"].is_null() && matches!(state_of(n), Some(NoteState::Active | NoteState::Kept)) && !regrouped.contains_key(*topic) && is_there(topic, n)).map(|(topic, _)| topic.as_str()).collect()
		})
		.map_err(|e| e.message())?;
		for topic in due {
			if let Err(why) = write_vault_note(app, &json!({ "space_id": space_id, "topic_id": topic })) {
				log(&format!("keys of {topic} not refreshed"), &why);
			}
			wrote = true;
		}
		app.stores.vault_notes.update(|rec| {
			if let Some(day) = rec.get_mut("keyUpdates").and_then(|days| days.get_mut(space_id)) {
				*day = Json::from(today.as_str());
			}
			Ok(())
		})?;
	}
	Ok(wrote)
}

/// The space's notes get their keys again at the next refresh, also when today's ran: a review was
/// answered, or the learner handed over a note, which has none yet.
pub fn refresh_keys_again(app: &App, space_id: &str) {
	let cleared = app.stores.vault_notes.update(|rec| {
		if let Some(days) = rec.get_mut("keyUpdates").and_then(Json::as_obj_mut) {
			days.remove(space_id);
		}
		Ok(())
	});
	if let Err(why) = cleared {
		log("keys not asked for again", &why);
	}
}

#[cfg(test)]
mod tests {
	use gs_store::graph::Ledger;

	use super::super::test_support::Fixture;
	use super::*;

	#[test]
	fn a_keep_note_named_like_one_topic_gets_that_topics_id() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		fx.write("Notes/Binary search.md", "---\ngodspeed: keep\ntags: mine\n---\nMy own words.\n");
		fx.write("Notes/Something else.md", "---\ngodspeed: keep\n---\nNo topic has this name.\n");
		minute_check(&fx.app);
		let text = fx.read("Notes/Binary search.md");
		assert!(text.contains("godspeed: t1") && !text.contains("godspeed: keep") && text.contains("tags: mine") && text.contains("My own words."), "{text}");
		assert!(fx.read("Notes/Something else.md").contains("godspeed: keep"), "left for the teacher");
		let record = fx.app.stores.vault_notes.read();
		assert_eq!((record["notes"]["t1"]["state"].as_str(), record["notes"]["t1"]["path"].as_str()), (Some("kept"), Some("Notes/Binary search.md")));
	}

	#[test]
	fn a_comment_under_the_key_of_a_keep_note_stays() {
		for eol in ["\n", "\r\n"] {
			let fx = Fixture::new(&[("t1", "Binary search")]);
			let mine = "---\ngodspeed: keep\n# my reminder\n\ntags: mine\n---\nMy own words.\n".replace('\n', eol);
			fx.write("Notes/Binary search.md", &mine);
			minute_check(&fx.app);
			let text = fx.read("Notes/Binary search.md");
			assert!(text.contains(&format!("godspeed: t1{eol}# my reminder{eol}{eol}tags: mine{eol}")), "{text}");
		}
	}

	#[test]
	fn a_keep_note_gets_every_key_at_the_check_that_takes_it_over() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		minute_check(&fx.app);
		assert!(fx.app.stores.vault_notes.read()["keyUpdates"][fx.space_id.as_str()].truthy(), "today's refresh ran");
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		let text = fx.read("Mine/Binary search.md");
		assert!(text.contains("godspeed: t1") && text.contains("confidence:") && text.ends_with("---\nMy own words.\n"), "{text}");
	}

	#[test]
	fn an_answer_while_the_keys_are_refreshed_asks_for_the_next_check_too() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		let day = || fx.app.stores.vault_notes.read()["keyUpdates"][fx.space_id.as_str()].as_str().map(str::to_owned);
		std::thread::scope(|scope| {
			let writing = fx.app.vault.writing.lock();
			let refresh = scope.spawn(|| refresh_keys(&fx.app));
			for _ in 0..500 {
				if day().is_some() {
					break;
				}
				std::thread::sleep(std::time::Duration::from_millis(10));
			}
			refresh_keys_again(&fx.app, &fx.space_id);
			drop(writing);
			assert!(refresh.join().unwrap().unwrap());
		});
		assert_eq!(day(), None);
		minute_check(&fx.app);
		assert_eq!(day(), Some(local_day(clock::now_ms())));
	}

	#[test]
	fn a_keep_note_takes_the_place_of_a_note_the_learner_deleted() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let note = || fx.app.stores.vault_notes.read()["notes"]["t1"].clone();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve it.", "mistakes": [{ "id": "m1", "kind": "Off by one", "text": "Counted n steps." }] }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		minute_check(&fx.app);
		assert_eq!(note()["state"].as_str(), Some("removed"));
		fx.write("Mine/Binary search.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		minute_check(&fx.app);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words." }))).unwrap();
		let text = fx.read("Mine/Binary search.md");
		assert!(text.contains("godspeed: t1") && text.ends_with("---\nMy own words.\n"), "{text}");
		assert_eq!((note()["state"].as_str(), note()["path"].as_str()), (Some("kept"), Some("Mine/Binary search.md")));
		assert!(note()["mistakeIds"].is_null(), "the mistakes of the deleted note are not in this one");
		assert!(!fx.vault.join("CSE 21/Binary search.md").exists());
	}

	#[test]
	fn a_note_already_linked_to_a_topic_is_taken_over_whatever_its_name() {
		for path in ["Mine/Binary search.md", "Mine/Halving.md"] {
			let fx = Fixture::new(&[("t1", "Binary search")]);
			let note = || fx.app.stores.vault_notes.read()["notes"]["t1"].clone();
			fx.write(path, "---\ntags: mine\n---\nMy own words.\n");
			write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": path }))).unwrap();
			assert_eq!(note()["state"].as_str(), Some("yours"));
			fx.write(path, "---\ntags: mine\ngodspeed: keep\n---\nMy own words.\n");
			minute_check(&fx.app);
			let text = fx.read(path);
			assert!(text.contains("tags: mine\ngodspeed: t1\n") && text.contains("confidence:") && text.ends_with("---\nMy own words.\n"), "{text}");
			assert_eq!((note()["state"].as_str(), note()["path"].as_str()), (Some("kept"), Some(path)));
		}
	}

	#[test]
	fn a_keep_note_takes_the_place_of_a_linked_one_only_when_that_one_is_gone() {
		let keep = "---\ngodspeed: keep\n---\nMy own words.\n";
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let path_of = |topic: &str| fx.app.stores.vault_notes.read()["notes"][topic]["path"].str_or_empty().to_owned();
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Too many items." }))).unwrap();
		fx.write("Mine/Halving.md", "Linked words.\n");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		for (topic, place, second) in [("t1", "Mine/Halving.md", "Other/Binary search.md"), ("t2", "CSE 21/Pigeonhole.md", "Other/Pigeonhole.md")] {
			fx.write(second, keep);
			minute_check(&fx.app);
			assert_eq!((fx.read(second).as_str(), path_of(topic).as_str()), (keep, place));
		}
		std::fs::remove_file(fx.vault.join("Mine/Halving.md")).unwrap();
		minute_check(&fx.app);
		assert!(fx.read("Other/Binary search.md").contains("godspeed: t1\n"));
		assert_eq!(path_of("t1"), "Other/Binary search.md");
	}

	#[test]
	fn godspeeds_own_note_handed_over_keeps_its_body_and_gets_new_values_in_the_keys_not_changed() {
		for key_taken_out in [true, false] {
			let fx = Fixture::new(&[("t1", "Binary search")]);
			let place = "CSE 21/Binary search.md";
			write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
			let text = fx.read(place).replace("confidence:\n", "confidence: almost\n");
			assert!(text.contains("class: CSE 21\n") && text.contains("confidence: almost\n"), "{text}");
			if key_taken_out {
				fx.write(place, &text.replace("godspeed: t1\n", ""));
				let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
				assert_eq!(answer["status"].as_str(), Some("linked"));
			}
			fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "name": "CSE 100" })).unwrap();
			fx.write(place, &text.replace("godspeed: t1\n", "godspeed: keep\n"));
			minute_check(&fx.app);
			let after = fx.read(place);
			assert!(after.contains("godspeed: t1\n") && after.contains("class: CSE 100\n") && after.contains("confidence: almost\n"), "{after}");
			write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words." }))).unwrap();
			assert!(fx.read(place).ends_with("---\n## In short\nHalve the range.\n"), "{}", fx.read(place));
			assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("kept"));
		}
	}

	#[cfg(unix)]
	#[test]
	fn a_keep_note_keeps_its_body_when_its_record_could_not_be_saved() {
		use crate::app::test_support::set_writable;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let mine = "---\ngodspeed: keep\n---\nMy own words.\n";
		fx.write("Mine/Binary search.md", mine);
		set_writable(&fx.app.paths.data, false);
		minute_check(&fx.app);
		set_writable(&fx.app.paths.data, true);
		assert_eq!(fx.read("Mine/Binary search.md"), mine);
		minute_check(&fx.app);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words.", "recall": "Why halve?" }))).unwrap();
		let text = fx.read("Mine/Binary search.md");
		assert!(text.contains("godspeed: t1") && text.ends_with("---\nMy own words.\n"), "{text}");
	}

	#[test]
	fn a_check_cut_off_before_the_id_was_written_is_finished_by_the_next() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let mine = "---\ngodspeed: keep\n---\nMy own words.\n";
		fx.write("Mine/Binary search.md", mine);
		fx.app.stores.vault_notes.update(|rec| mark_handed_over(rec, "t1", &fx.space_id, "Mine/Binary search.md", mine)).unwrap();
		minute_check(&fx.app);
		assert!(fx.read("Mine/Binary search.md").contains("godspeed: t1"));
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("kept"));
	}

	#[test]
	fn a_keep_note_whose_name_two_topics_share_is_left_alone() {
		let fx = Fixture::new(&[("t1", "Sets"), ("t2", "Sets")]);
		fx.write("Sets.md", "---\ngodspeed: keep\n---\nbody\n");
		minute_check(&fx.app);
		assert!(fx.read("Sets.md").contains("godspeed: keep"));
	}

	#[test]
	fn a_moved_note_is_followed_and_one_deleted_note_is_marked_removed() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "a" }))).unwrap();
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "b" }))).unwrap();
		std::fs::create_dir_all(fx.vault.join("Moved")).unwrap();
		std::fs::rename(fx.vault.join("CSE 21/Binary search.md"), fx.vault.join("Moved/Search.md")).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Pigeonhole.md")).unwrap();
		minute_check(&fx.app);
		let record = fx.app.stores.vault_notes.read();
		assert_eq!(record["notes"]["t1"]["path"].as_str(), Some("Moved/Search.md"));
		assert_eq!(record["notes"]["t2"]["state"].as_str(), Some("removed"));
	}

	#[test]
	fn a_note_whose_key_is_put_back_is_followed_again() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let state = |topic: &str| fx.app.stores.vault_notes.read()["notes"][topic]["state"].str_or_empty().to_owned();
		fx.write("Mine/Pigeonhole.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		minute_check(&fx.app);
		for (topic, place, after) in [("t1", "CSE 21/Binary search.md", "active"), ("t2", "Mine/Pigeonhole.md", "kept")] {
			let with_key = fx.read(place);
			let without = with_key.replace(&format!("godspeed: {topic}\n"), "");
			assert_ne!(without, with_key);
			fx.write(place, &without);
			write_vault_note(&fx.app, &fx.request(topic, json!({}))).unwrap();
			minute_check(&fx.app);
			assert_eq!(state(topic), "yours", "{topic} without its key");
			fx.write(place, &with_key);
			minute_check(&fx.app);
			assert_eq!(state(topic), after, "{topic} with its key again");
		}
		assert!(fx.read("Mine/Pigeonhole.md").ends_with("---\nMy own words.\n"));
	}

	#[test]
	fn a_linked_note_keeps_its_place_until_it_is_gone() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let recorded = || {
			let note = fx.app.stores.vault_notes.read()["notes"]["t1"].clone();
			(note["path"].str_or_empty().to_owned(), note["state"].str_or_empty().to_owned())
		};
		let is = |path: &str, state: &str| (path.to_owned(), state.to_owned());
		fx.write("Mine/Halving.md", "Linked words.\n");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		fx.write("Old/Binary search.md", "---\ngodspeed: t1\n---\nAn older note.\n");
		minute_check(&fx.app);
		assert_eq!(recorded(), is("Mine/Halving.md", "yours"));
		std::fs::remove_file(fx.vault.join("Mine/Halving.md")).unwrap();
		minute_check(&fx.app);
		assert_eq!(recorded(), is("Old/Binary search.md", "active"));
	}

	#[test]
	fn a_note_renamed_past_the_most_notes_read_is_neither_marked_removed_nor_written_twice() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.fill_past_the_limit();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "a" }))).unwrap();
		let (file, renamed) = (fx.vault.join("CSE 21/Binary search.md"), fx.vault.join("CSE 21/Bisect.md"));
		std::fs::rename(&file, &renamed).unwrap();
		let state = || fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].str_or_empty().to_owned();
		minute_check(&fx.app);
		assert_eq!(state(), "active");
		let why = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "b" }))).unwrap_err();
		assert!(why.contains("more notes than godspeed reads"), "{why}");
		assert_eq!(state(), "active");
		assert!(!file.exists(), "a second copy was written");

		// Renamed back, it is followed again, also when it counted as removed.
		fx.app.stores.vault_notes.update(|rec| mark_removed(rec.get_mut("notes").and_then(|notes| notes.get_mut("t1")).unwrap())).unwrap();
		std::fs::rename(&renamed, &file).unwrap();
		minute_check(&fx.app);
		assert_eq!(state(), "active");
		assert_eq!(write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "b" }))).unwrap()["status"].as_str(), Some("updated"));
	}

	#[test]
	fn several_notes_gone_at_once_are_not_marked_removed() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "a" }))).unwrap();
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "b" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Pigeonhole.md")).unwrap();
		minute_check(&fx.app);
		let record = fx.app.stores.vault_notes.read();
		assert_eq!((record["notes"]["t1"]["state"].as_str(), record["notes"]["t2"]["state"].as_str()), (Some("active"), Some("active")));
	}

	#[test]
	fn a_note_renamed_to_a_deleted_notes_name_gets_nothing_of_the_deleted_one() {
		for several_gone in [false, true] {
			let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
			for topic in ["t1", "t2", "t3"] {
				write_vault_note(&fx.app, &fx.request(topic, json!({ "text": format!("What {topic} is.") }))).unwrap();
			}
			let place = "CSE 21/Binary search.md";
			std::fs::remove_file(fx.vault.join(place)).unwrap();
			if several_gone {
				std::fs::remove_file(fx.vault.join("CSE 21/Graphs.md")).unwrap();
			}
			std::fs::rename(fx.vault.join("CSE 21/Pigeonhole.md"), fx.vault.join(place)).unwrap();
			minute_check(&fx.app);
			let record = fx.app.stores.vault_notes.read();
			assert_eq!(record["notes"]["t1"]["state"].as_str(), Some(if several_gone { "active" } else { "removed" }));
			assert_eq!(record["notes"]["t2"]["path"].as_str(), Some(place));
			let before = fx.read(place);
			assert!(before.contains("godspeed: t2") && before.contains("What t2 is."), "{before}");
			let mistakes = json!([{ "kind": "Off by one", "text": "Counted n steps." }]);
			let why = write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": mistakes }))).unwrap_err();
			assert!(why.contains("The learner removed this note"), "{why}");
			assert_eq!(fx.read(place), before);
		}
	}

	#[test]
	fn a_note_renamed_to_a_deleted_notes_name_in_other_capitals_gets_nothing_of_the_deleted_one() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		for topic in ["t1", "t2"] {
			write_vault_note(&fx.app, &fx.request(topic, json!({ "text": format!("What {topic} is.") }))).unwrap();
		}
		let (deleted, place) = ("CSE 21/Binary search.md", "CSE 21/Binary Search.md");
		std::fs::remove_file(fx.vault.join(deleted)).unwrap();
		std::fs::rename(fx.vault.join("CSE 21/Pigeonhole.md"), fx.vault.join(place)).unwrap();
		if !fx.vault.join(deleted).exists() {
			return; // This disk tells the two names apart.
		}
		minute_check(&fx.app);
		let record = fx.app.stores.vault_notes.read();
		assert_eq!(record["notes"]["t1"]["state"].as_str(), Some("removed"));
		assert_eq!(record["notes"]["t2"]["path"].as_str(), Some(place));
		let before = fx.read(place);
		let mistakes = json!({ "mistakes": [{ "kind": "Off by one", "text": "Counted n steps." }] });
		let why = write_vault_note(&fx.app, &fx.request("t1", mistakes.clone())).unwrap_err();
		assert!(why.contains("The learner removed this note"), "{why}");
		assert_eq!(fx.read(place), before);

		// Asked for by the learner, it gets a file of its own.
		let mut asked = mistakes;
		asked.try_set("asked", true).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", asked)).unwrap();
		assert_eq!(fx.read(place), before);
		assert!(fx.read("CSE 21/Binary search (2).md").contains("Counted n steps."));
	}

	#[test]
	fn a_waiting_note_of_a_closed_space_waits_until_it_is_opened_again() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let aside = fx.vault.with_file_name("Notes-aside");
		std::fs::rename(&fx.vault, &aside).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Kept for later." }))).unwrap();
		std::fs::rename(&aside, &fx.vault).unwrap();
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "closed": true })).unwrap();
		minute_check(&fx.app);
		assert!(!fx.vault.join("CSE 21").exists());
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "closed": false })).unwrap();
		minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
	}

	#[test]
	fn a_keep_note_that_is_not_utf8_keeps_its_bytes_and_the_others_are_taken_over() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let (file, bytes) = (fx.vault.join("Binary search.md"), b"---\ngodspeed: keep\n---\nCaf\xe9\n");
		gs_base::fsx::write_atomic(&file, bytes, None).unwrap();
		fx.write("Pigeonhole.md", "---\ngodspeed: keep\n---\nMine.\n");
		minute_check(&fx.app);
		assert_eq!(std::fs::read(&file).unwrap(), bytes);
		assert!(fx.read("Pigeonhole.md").contains("godspeed: t2"));
		assert!(fx.app.stores.vault_notes.read()["notes"]["t1"].is_null(), "a note that was not taken over is not recorded");
		let why = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Binary search.md" }))).unwrap_err();
		assert!(why.contains("UTF-8"), "{why}");
		assert_eq!(std::fs::read(&file).unwrap(), bytes);
	}

	/// Sends a request while the vault is away, so it waits, and puts the vault back.
	fn send_while_away(fx: &Fixture, extra: Json) {
		let aside = fx.vault.with_file_name("Notes-aside");
		std::fs::rename(&fx.vault, &aside).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", extra)).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		std::fs::rename(&aside, &fx.vault).unwrap();
	}

	/// The names in the failure notice and its reason, when notes wait.
	fn notice(fx: &Fixture) -> Option<(Vec<String>, String)> {
		super::super::vault_status(&fx.app).unwrap().waiting.map(|waiting| (waiting.names, waiting.why))
	}

	fn waits_for(why: &str) -> Option<(Vec<String>, String)> {
		Some((vec!["Binary search".to_owned()], why.to_owned()))
	}

	#[cfg(unix)]
	fn set_readable(file: &Path, readable: bool) {
		use std::os::unix::fs::PermissionsExt;
		std::fs::set_permissions(file, std::fs::Permissions::from_mode(if readable { 0o644 } else { 0o000 })).unwrap();
	}

	#[cfg(unix)]
	#[test]
	fn a_waiting_note_whose_file_cannot_be_read_stays_until_it_can() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "First words." }))).unwrap();
		send_while_away(&fx, json!({ "text": "Kept for later." }));
		let file = fx.vault.join("CSE 21/Binary search.md");
		set_readable(&file, false);
		minute_check(&fx.app);
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["pending"]["text"].as_str(), Some("Kept for later."));
		assert_eq!(notice(&fx), waits_for("The note could not be read."));
		set_readable(&file, true);
		minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
		assert_eq!(notice(&fx), None);
	}

	#[cfg(unix)]
	#[test]
	fn a_note_whose_folder_cannot_be_read_is_not_taken_for_deleted() {
		use std::os::unix::fs::PermissionsExt;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Halving.md", "My own words.\n");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "First words." }))).unwrap();
		let set_mode = |mode: u32| std::fs::set_permissions(fx.vault.join("CSE 21"), std::fs::Permissions::from_mode(mode)).unwrap();
		set_mode(0o000);
		minute_check(&fx.app);
		let checked = fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].clone();
		let covered = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" })));
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Kept for later." })));
		let (note, told) = (fx.app.stores.vault_notes.read()["notes"]["t1"].clone(), notice(&fx));
		set_mode(0o755);
		assert_eq!((checked.as_str(), note["state"].as_str()), (Some("active"), Some("active")));
		assert_eq!(covered.unwrap()["status"].as_str(), Some("waiting"));
		assert_eq!(answer.unwrap()["status"].as_str(), Some("waiting"));
		assert_eq!(told, waits_for("The note could not be read."));
		minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
		assert_eq!(notice(&fx), None);
	}

	#[cfg(unix)]
	#[test]
	fn a_note_that_could_not_be_written_is_not_told_while_its_space_is_closed() {
		use crate::app::test_support::set_writable;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		set_writable(&fx.vault, false);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Kept for later." }))).unwrap();
		set_writable(&fx.vault, true);
		assert_eq!(notice(&fx), waits_for("The folder or the note is read-only."));
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "closed": true })).unwrap();
		minute_check(&fx.app);
		assert_eq!(notice(&fx), None);
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "closed": false })).unwrap();
		minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
	}

	#[cfg(unix)]
	#[test]
	fn a_waiting_link_to_the_learners_note_stays_until_that_note_can_be_read() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Halving.md", "My own words.\n");
		let file = fx.vault.join("Mine/Halving.md");
		set_readable(&file, false);
		send_while_away(&fx, json!({ "covered_by": "Mine/Halving.md" }));
		minute_check(&fx.app);
		assert_eq!(notice(&fx), waits_for("The note could not be read."));
		set_readable(&file, true);
		minute_check(&fx.app);
		let note = fx.app.stores.vault_notes.read()["notes"]["t1"].clone();
		assert_eq!((note["state"].as_str(), note["path"].as_str(), note["pending"].is_null()), (Some("yours"), Some("Mine/Halving.md"), true));
	}

	/// "Ridge penalty" (`tpc_a`) with a note that has the learner's own changes, and one answer since.
	/// `tpc_b` gets a note with `other` in it, if given. Then a regrouping drops `tpc_a`, and `tpc_b`
	/// has its facts.
	fn note_of_a_dropped_topic(other: Option<Json>) -> Fixture {
		let fx = Fixture::new(&[("tpc_a", "Ridge penalty"), ("tpc_b", "Regularization")]);
		let (app, scope, at) = (&fx.app, Some(fx.space_id.as_str()), "2020-01-01T12:00:00.000Z");
		write_vault_note(app, &fx.request("tpc_a", json!({ "text": "Godspeed's words." }))).unwrap();
		if let Some(extra) = other {
			write_vault_note(app, &fx.request("tpc_b", extra)).unwrap();
		}
		let messages = json!([
			{ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "tpc_a", "question": "?" } }] },
			{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true, "answeredAt": at } },
		]);
		let lesson = app.stores.chats.import_talk_chat("Ridge", at, &json!({ "spaceId": fx.space_id, "messages": messages })).unwrap();
		let fact = json!({ "id": "n_1", "name": "Ridge", "statement": "Ridge", "aliases": [], "createdAt": at, "provenance": [{ "chatId": lesson["id"], "messageId": "m1" }] });
		app.stores.graphs.append(scope, Ledger::Nodes, &fact).unwrap();
		let text = fx.read(RIDGE).replace("class: CSE 21", "class: Mine") + "\nMy own line.\n";
		assert!(text.contains("godspeed: tpc_a") && text.contains("class: Mine"), "{text}");
		fx.write(RIDGE, &text);
		let topics = json!([{ "id": "tpc_b", "name": "Regularization", "members": ["f_tpc_a", "f_tpc_b", "n_1"] }]);
		app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": at, "topics": topics })).unwrap();
		fx
	}

	const RIDGE: &str = "CSE 21/Ridge penalty.md";

	#[test]
	fn the_note_of_a_dropped_topic_becomes_the_note_of_the_one_with_its_facts() {
		let fx = note_of_a_dropped_topic(None);
		let files = || std::fs::read_dir(fx.vault.join("CSE 21")).unwrap().count();
		let (before, files_before) = (fx.read(RIDGE), files());
		minute_check(&fx.app);
		let text = fx.read(RIDGE);
		assert!(text.contains("godspeed: tpc_b"), "{text}");
		assert!(text.contains("class: Mine") && text.contains("Godspeed's words.") && text.ends_with("\nMy own line.\n"), "{text}");
		assert!(before.contains("answered: none yet") && text.contains("answered: 1 of 1 right"), "its keys follow the new topic: {text}");
		let notes = fx.app.stores.vault_notes.read()["notes"].clone();
		assert_eq!((notes.get("tpc_a"), notes["tpc_b"]["path"].as_str(), notes["tpc_b"]["state"].as_str()), (None, Some(RIDGE), Some("active")));

		write_vault_note(&fx.app, &fx.request("tpc_b", json!({ "text": "More words." }))).unwrap();
		assert_eq!(files(), files_before, "the next lesson writes no second note");
	}

	/// The note's own words would be godspeed's to replace once no record calls the note the learner's.
	#[cfg(unix)]
	#[test]
	fn a_handed_over_note_of_a_dropped_topic_moves_only_after_its_record() {
		use crate::app::test_support::set_writable;
		let fx = note_of_a_dropped_topic(None);
		let text = fx.read(RIDGE);
		fx.app.stores.vault_notes.update(|rec| mark_handed_over(rec, "tpc_a", &fx.space_id, RIDGE, &text)).unwrap();
		let saved_at = || std::fs::metadata(fx.vault.join(RIDGE)).unwrap().modified().unwrap();
		let before = saved_at();
		set_writable(&fx.app.paths.data, false);
		minute_check(&fx.app);
		set_writable(&fx.app.paths.data, true);
		assert_eq!(saved_at(), before, "its record could not be saved, so the file is not touched");

		let state = |topic: &str| fx.app.stores.vault_notes.read()["notes"][topic]["state"].as_str().map(str::to_owned);
		set_writable(&fx.vault.join("CSE 21"), false);
		minute_check(&fx.app);
		set_writable(&fx.vault.join("CSE 21"), true);
		assert_eq!((state("tpc_a").as_deref(), state("tpc_b")), (Some("kept"), None), "its file could not be written, so its record is back");

		refresh_keys_again(&fx.app, &fx.space_id);
		minute_check(&fx.app);
		assert_eq!((state("tpc_a"), state("tpc_b").as_deref()), (None, Some("kept")));
		assert!(fx.read(RIDGE).contains("godspeed: tpc_b"));
	}

	#[test]
	fn a_move_of_a_handed_over_note_that_was_cut_off_is_finished_by_the_next_check() {
		for renamed in [false, true] {
			let fx = note_of_a_dropped_topic(None);
			let text = fx.read(RIDGE);
			for topic in ["tpc_a", "tpc_b"] {
				fx.app.stores.vault_notes.update(|rec| mark_handed_over(rec, topic, &fx.space_id, RIDGE, &text)).unwrap();
			}
			fx.app.stores.vault_notes.update(|rec| rec.get_mut("notes").and_then(|notes| notes.get_mut("tpc_b")).unwrap().try_set(TAKEN_FROM, "tpc_a")).unwrap();
			let path = if renamed { "CSE 21/Ridge.md" } else { RIDGE };
			std::fs::rename(fx.vault.join(RIDGE), fx.vault.join(path)).unwrap();
			minute_check(&fx.app);
			assert!(fx.read(path).contains("godspeed: tpc_b"), "renamed: {renamed}");
			let notes = fx.app.stores.vault_notes.read()["notes"].clone();
			assert_eq!((notes.get("tpc_a"), notes["tpc_b"]["state"].as_str(), notes["tpc_b"]["path"].as_str()), (None, Some("kept"), Some(path)));
			assert_eq!(notes["tpc_b"].get(TAKEN_FROM), None);
		}
	}

	/// godspeed quit after the file got the new topic's id and before the record was saved.
	#[test]
	fn a_move_cut_off_after_its_file_changed_is_finished_in_the_record() {
		for renamed in [false, true] {
			let fx = note_of_a_dropped_topic(None);
			let text = fx.read(RIDGE);
			for topic in ["tpc_a", "tpc_b"] {
				fx.app.stores.vault_notes.update(|rec| mark_handed_over(rec, topic, &fx.space_id, RIDGE, &text)).unwrap();
			}
			fx.app.stores.vault_notes.update(|rec| rec.get_mut("notes").and_then(|notes| notes.get_mut("tpc_b")).unwrap().try_set(TAKEN_FROM, "tpc_a")).unwrap();
			fx.write(RIDGE, &text.replace("godspeed: tpc_a", "godspeed: tpc_b"));
			let path = if renamed { "CSE 21/Ridge.md" } else { RIDGE };
			std::fs::rename(fx.vault.join(RIDGE), fx.vault.join(path)).unwrap();
			minute_check(&fx.app);
			let notes = fx.app.stores.vault_notes.read()["notes"].clone();
			assert_eq!((notes.get("tpc_a"), notes["tpc_b"].get(TAKEN_FROM)), (None, None), "renamed: {renamed}");
			assert_eq!((notes["tpc_b"]["state"].as_str(), notes["tpc_b"]["path"].as_str()), (Some("kept"), Some(path)));
			assert!(fx.read(path).ends_with("\nMy own line.\n"));
		}
	}

	/// The learner deletes the note of the topic that takes over, and gives its name to the other one.
	#[test]
	fn a_topic_whose_note_the_learner_deleted_takes_over_no_note() {
		const OWN: &str = "CSE 21/Regularization.md";
		let fx = note_of_a_dropped_topic(Some(json!({ "text": "Its own note." })));
		std::fs::rename(fx.vault.join(RIDGE), fx.vault.join(OWN)).unwrap();
		minute_check(&fx.app);
		refresh_keys_again(&fx.app, &fx.space_id);
		minute_check(&fx.app);
		assert!(fx.read(OWN).contains("godspeed: tpc_a"));
		let notes = fx.app.stores.vault_notes.read()["notes"].clone();
		assert_eq!((notes["tpc_a"]["path"].as_str(), notes["tpc_b"]["path"].as_str(), notes["tpc_b"]["state"].as_str()), (Some(OWN), Some(OWN), Some("removed")));
	}

	#[test]
	fn the_note_of_a_dropped_topic_stays_as_it_is_when_the_other_has_one() {
		let fx = note_of_a_dropped_topic(Some(json!({ "text": "Its own note." })));
		let (before, note) = (fx.read(RIDGE), fx.app.stores.vault_notes.read()["notes"]["tpc_a"].clone());
		minute_check(&fx.app);
		assert_eq!(fx.read(RIDGE), before);
		let notes = fx.app.stores.vault_notes.read()["notes"].clone();
		assert_eq!((&notes["tpc_a"], notes["tpc_b"]["path"].as_str()), (&note, Some("CSE 21/Regularization.md")));

		std::fs::remove_file(fx.vault.join("CSE 21/Regularization.md")).unwrap();
		refresh_keys_again(&fx.app, &fx.space_id);
		rescan(&fx.app).unwrap();
		assert!(!refresh_keys(&fx.app).unwrap(), "nothing is left to refresh, so the dropped topic is not tried");
	}

	#[cfg(unix)]
	#[test]
	fn a_key_refresh_of_a_note_that_cannot_be_read_does_not_wait() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		set_readable(&fx.vault.join("CSE 21/Binary search.md"), false);
		minute_check(&fx.app);
		assert!(fx.app.stores.vault_notes.read()["keyUpdates"][fx.space_id.as_str()].truthy(), "the refresh ran");
		assert_eq!(notice(&fx), None);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		assert_eq!(notice(&fx), waits_for("The note could not be read."));
	}

	#[test]
	fn a_waiting_note_stays_while_the_spaces_topics_or_the_space_cannot_be_read() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		send_while_away(&fx, json!({ "text": "Kept for later." }));
		let nodes = gs_base::config::GraphFiles::new(&fx.app.stores.spaces.graph_dir(&fx.space_id).unwrap()).nodes;
		let space = fx.app.stores.spaces.existing_record_file(&fx.space_id).unwrap();
		let kept = fx.vault.with_file_name("kept");
		// A folder in the ledger's place cannot be read as a file on any system.
		std::fs::rename(&nodes, &kept).unwrap();
		std::fs::create_dir(&nodes).unwrap();
		minute_check(&fx.app);
		assert_eq!(notice(&fx), waits_for("The space's topics could not be read."));
		std::fs::remove_dir(&nodes).unwrap();
		std::fs::rename(&kept, &nodes).unwrap();

		std::fs::rename(&space, &kept).unwrap();
		gs_base::fsx::write_text_atomic(&space, "{ broken").unwrap();
		minute_check(&fx.app);
		assert_eq!(notice(&fx), waits_for("The space could not be read."));
		std::fs::rename(&kept, &space).unwrap();
		minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
		assert_eq!(notice(&fx), None);
	}

	#[test]
	fn a_waiting_note_that_is_refused_for_good_is_dropped() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let waits = || !fx.app.stores.vault_notes.read()["notes"]["t1"]["pending"].is_null();
		send_while_away(&fx, json!({ "covered_by": "Missing.md" }));
		minute_check(&fx.app);
		assert!(!waits(), "no such note of the learner's");

		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "First words." }))).unwrap();
		send_while_away(&fx, json!({ "text": "Kept for later." }));
		let bytes = b"---\ngodspeed: t1\n---\nCaf\xe9\n";
		gs_base::fsx::write_atomic(&fx.vault.join("CSE 21/Binary search.md"), bytes, None).unwrap();
		minute_check(&fx.app);
		assert!(!waits(), "a note that is not UTF-8 is never changed");

		send_while_away(&fx, json!({ "text": "Kept for later." }));
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		minute_check(&fx.app);
		assert!(!waits(), "the learner removed the note");
		assert_eq!(notice(&fx), None);
	}

	#[test]
	fn a_waiting_request_whose_topic_is_gone_is_dropped_not_kept_forever() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.app.stores.vault_notes.update(|rec| {
			rec.get_mut("notes").and_then(Json::as_obj_mut).unwrap().insert("ghost", json!({ "spaceId": fx.space_id, "state": "active", "pending": fx.request("ghost", json!({ "text": "x" })) }));
			Ok(())
		})
		.unwrap();
		minute_check(&fx.app);
		assert!(fx.app.stores.vault_notes.read()["notes"]["ghost"]["pending"].is_null());
	}
}
