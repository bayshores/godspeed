//! Writes one note into the vault: a new file, an update of godspeed's own note, or a link to a
//! note the learner already wrote. The learner's own files are only ever read, except that a
//! note handed over with `godspeed: keep` gets its keys and mistake lines.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use gs_base::text::composed;
use gs_base::{clock, fsx};
use gs_core::spaces::space_shortcuts::{safe_entry_name, unique_name};
use gs_core::spaces::today_note::{day_label, local_day};
use gs_core::vault::base_file::base_text;
use gs_core::vault::frontmatter::{Doc, Owner, scalar_block};
use gs_core::vault::mistakes::{Mistake, line_kind};
use gs_core::vault::note_file::{self, Merged, NoteData, Source, Up, fits_in_link, name_at, note_name};
use gs_core::vault::note_keys::{OWNER_KEY, confidence_word};
use gs_core::vault::note_record::{NoteState, written_fields, written_of};
use gs_core::vault::sections::{Kind, Sections};
use gs_json::{Json, json};

use super::index::VaultReader;
use super::record::{WAS_KEPT, folders_of_others, is_handed_over_at, mark_handed_over, mark_removed, mark_replaced, space_folder, state_at, state_of};
use super::request::Request;
use super::search::is_note_path;
use super::setup::path_in_vault;
use super::source::source_for;
use super::topic_data::{TopicFacts, space_topics};
use super::unwritten::{Unwritten, io_failure, read_failure};
use super::waiting::{joined, without_refs};
use super::whereabouts::{Missing, Sight, may_link_to};
use super::{NO_VAULT, VaultError, log, notes_changed, reread, rescan, with_reader};
use crate::App;
use crate::spaces::space_actions::{CLOSED_SPACE, no_space_text};

const REMOVED: &str = "The learner removed this note, so it is not written again unless they ask with Note this.";
const OUT_OF_SIGHT: &str = "This note is not where godspeed left it, and the vault has more notes than godspeed reads, so it cannot be found. It is not written again unless the learner asks with Note this.";
pub(super) const FOLDER_NOT_READ: &str = "The folder could not be read.";

/// The vault folder Settings names, when there is one.
pub(crate) fn picked_vault(app: &App) -> bool {
	super::setup::setting(app).is_ok_and(|s| s.path.is_some())
}

#[derive(PartialEq)]
enum Covered {
	Learner,
	/// Handed over with `godspeed: keep`.
	Kept,
	Godspeed,
}

/// What is read from the vault before its record is locked.
struct Seen {
	/// Where the topic's own note is.
	sight: Sight,
	/// Whose note is at `covered_by`.
	covered: Option<Covered>,
	up: Up,
	taken_files: HashSet<String>,
	/// Where the note of each topic is, by topic id.
	topic_paths: HashMap<String, String>,
	link_names: HashSet<String>,
}

/// "Nov 20" for today.
fn today_label() -> String {
	let label = day_label(&local_day(clock::now_ms()));
	label.split_once(' ').map_or(label.clone(), |(_, rest)| rest.to_owned())
}

fn mistake_kinds(note_text: &str) -> Vec<String> {
	let doc = Doc::parse(note_text);
	Sections::parse(&doc.body, doc.eol()).list_lines(Kind::Mistakes).iter().filter_map(|l| line_kind(l)).collect()
}

enum Outcome {
	Done(Json),
	Refused(String),
	/// The note cannot be written now; the request waits in the record.
	Waits,
}

/// Writes the note for `args` and answers `{status, name, path, confidence, next_review?, kept?}`.
/// `status` is written, updated, linked or waiting. A request of the topic that still waits is
/// written with this one.
pub(crate) fn write_vault_note(app: &App, args: &Json) -> Result<Json, String> {
	write_note(app, args).map_err(Unwritten::message)
}

/// `write_vault_note`, telling a refusal from a failure that may pass.
pub(super) fn write_note(app: &App, args: &Json) -> Result<Json, Unwritten> {
	let sent = Request::parse(args).map_err(Unwritten::Refused)?;
	let _writing = app.vault.writing.lock();
	let pending = app.stores.vault_notes.read()["notes"][sent.topic_id.as_str()]["pending"].clone();
	if pending.is_null() {
		return write_request(app, sent, args);
	}
	let write_with = |waiting: &Json| {
		let both = joined(waiting, args);
		write_request(app, Request::parse(&both).map_err(Unwritten::Refused)?, &both)
	};
	// Its links and source were not checked while the vault was away.
	let bare = without_refs(&pending);
	match write_with(&pending) {
		Err(Unwritten::Refused(why)) if bare != pending => {
			log(&format!("waiting note for {} tried without its links and source", sent.topic_id), &why);
			write_with(&bare)
		}
		written => written,
	}
}

/// Where the notes of a space lead up to: its page, a note with the space's name that is no topic's.
fn up_from(r: &VaultReader, vault: &Path, space_name: &str) -> Up {
	if r.paths_named(space_name).into_iter().filter_map(|p| r.note(p)).any(|n| !matches!(n.owner, Some(Owner::Topic(_)))) {
		return Up::Page(space_name.to_owned());
	}
	let page = format!("{space_name}.md");
	if r.capped || (r.note(&page).is_none() && may_link_to(vault, &page)) { Up::NotKnown } else { Up::Nowhere }
}

fn write_request(app: &App, req: Request, args: &Json) -> Result<Json, Unwritten> {
	let setting = super::setup::setting(app)?;
	let vault = setting.path.ok_or_else(|| NO_VAULT.to_owned())?;
	let no_space = || {
		let why = no_space_text(&req.space_id);
		if app.stores.spaces.existing_record_file(&req.space_id).is_some() { Unwritten::NotNow { why, line: "The space could not be read." } } else { Unwritten::Refused(why) }
	};
	let space = app.stores.spaces.get_space(&req.space_id).ok_or_else(no_space)?;
	if space["closed"].truthy() {
		return Err(CLOSED_SPACE.to_owned().into());
	}
	let topics = space_topics(app, &req.space_id).map_err(|why| Unwritten::NotNow { why, line: "The space's topics could not be read." })?.ok_or_else(no_space)?;
	let topic = topics.into_iter().find(|t| t.id == req.topic_id).ok_or_else(|| Unwritten::Refused(format!("No topic \"{}\" in this space. Use read_space.", req.topic_id)))?;
	let source = req.source.as_deref().map(|id| source_for(app, &space, Path::new(&vault), id)).transpose().map_err(Unwritten::Refused)?;
	let space_name = space["name"].str_or_empty().to_owned();
	let note_title = req.title.clone().unwrap_or_else(|| topic.name.clone());
	let record = app.stores.vault_notes.read();
	let recorded = record["notes"][topic.id.as_str()]["path"].as_str();

	let seen = match rescan(app) {
		Ok(_) => with_reader(app, |r| Seen {
			sight: Sight::of(r, &topic.id, recorded),
			covered: req.covered_by.as_deref().and_then(|p| r.note(p)).map(|n| match n.owner {
				None => Covered::Learner,
				Some(Owner::Keep) => Covered::Kept,
				Some(Owner::Topic(_)) => Covered::Godspeed,
			}),
			up: up_from(r, Path::new(&vault), &space_name),
			taken_files: r.file_names(),
			topic_paths: r.topic_paths(),
			link_names: r.names(),
		}),
		Err(err) => Err(err),
	};
	let mut refused = None;
	let outcome = match seen {
		Ok(seen) => match place(app, Path::new(&vault), &req, &space_name, &note_title, &topic, source, seen) {
			Err(Unwritten::NotNow { line, .. }) if req.worth_keeping() => {
				refused = Some(line);
				Outcome::Waits
			}
			placed => placed?,
		},
		Err(VaultError::Missing) => Outcome::Waits,
		Err(VaultError::Failed(_)) if req.worth_keeping() => {
			refused = Some(FOLDER_NOT_READ);
			Outcome::Waits
		}
		Err(err) => return Err(Unwritten::NotNow { why: err.message(), line: FOLDER_NOT_READ }),
	};
	match outcome {
		Outcome::Done(answer) => {
			if let Some(path) = answer["path"].as_str() {
				let _ = reread(app, path);
			}
			notes_changed(app);
			Ok(answer)
		}
		Outcome::Refused(why) => {
			notes_changed(app);
			Err(Unwritten::Refused(why))
		}
		Outcome::Waits => {
			app.stores.vault_notes.update(|rec| keep_waiting(rec, &req, args, refused, &note_title))?;
			notes_changed(app);
			Ok(json!({ "status": "waiting", "name": note_name(&note_title), "path": null, "confidence": confidence_word(topic.status) }))
		}
	}
}

/// Keeps the request until the vault takes it, with the note's name for the failure notice.
/// `refused` is why it was not written; "Try again" repeats the write.
fn keep_waiting(rec: &mut Json, req: &Request, args: &Json, refused: Option<&str>, name: &str) -> Result<(), String> {
	let notes = rec.get_mut("notes").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no notes.")?;
	let mut note = notes.get(&req.topic_id).cloned().unwrap_or_else(|| json!({ "spaceId": req.space_id, "state": NoteState::Active.as_str() }));
	note.try_set("pending", args.clone())?;
	note.try_set("title", name)?;
	match refused {
		Some(why) => note.try_set("failure", why)?,
		None => {
			if let Some(fields) = note.as_obj_mut() {
				fields.remove("failure");
			}
		}
	}
	notes.insert(&req.topic_id, note);
	Ok(())
}

/// The learner deleted the note, and nothing here brings it back.
fn stays_removed(note: &Json, req: &Request, seen: &Seen) -> bool {
	state_of(note) == Some(NoteState::Removed) && !req.asked && seen.sight.found.is_none()
}

/// Matches the topic with the learner's note at `covered`. Their own is only linked. One they handed
/// over is recorded as theirs before anything is written to it, and None says that `place` writes it.
fn cover(app: &App, vault: &Path, req: &Request, covered: &str, topic: &TopicFacts, seen: &Seen) -> Result<Option<Outcome>, Unwritten> {
	let handed_over = seen.covered == Some(Covered::Kept);
	// A note that cannot be changed is refused before it is recorded.
	let text = handed_over.then(|| text_to_change(vault, covered)).transpose()?;
	let recorded = app.stores.vault_notes.update(|rec| {
		let existing = &rec["notes"][req.topic_id.as_str()];
		// With `keep` the learner asked for the match, and it makes no deleted note again.
		if !handed_over && stays_removed(existing, req, seen) {
			return Ok(Some(Outcome::Refused(REMOVED.to_owned())));
		}
		// An earlier write that failed left the note recorded with `keep` still in it.
		if handed_over && seen.sight.found.is_none() && is_handed_over_at(existing, covered) {
			return Ok(None);
		}
		let recorded = existing["path"].as_str();
		if seen.sight.path_now(vault, recorded).is_some() {
			return Ok(Some(Outcome::Refused("This topic already has a note, so it cannot be marked as covered.".to_owned())));
		}
		if let Some(Missing::Unreadable(why)) = recorded.map(|path| seen.sight.missing(vault, path)) {
			return Err(why);
		}
		if let Some(text) = &text {
			mark_handed_over(rec, &req.topic_id, &req.space_id, covered, text)?;
			return Ok(None);
		}
		save_note(rec, req, covered, NoteState::Yours, None, None);
		Ok(Some(Outcome::Done(answer("linked", covered, topic, &[]))))
	});
	recorded.map_err(Unwritten::from)
}

#[expect(clippy::too_many_arguments, reason = "the one caller holds each of these apart, and a struct made only to carry them would be a type with one use")]
fn place(app: &App, vault: &Path, req: &Request, space_name: &str, note_title: &str, topic: &TopicFacts, source: Option<Source>, seen: Seen) -> Result<Outcome, Unwritten> {
	for link in &req.links {
		let name = composed(link).to_lowercase();
		if !seen.link_names.contains(&name) && !recorded_names(app, vault).contains(&name) {
			return Err(Unwritten::Refused(format!("There is no note named \"{link}\" to link to.")));
		}
		if !fits_in_link(link) {
			return Err(Unwritten::Refused(format!("No link can lead to the note \"{link}\": a link cannot hold #, ^, |, [ or ].")));
		}
	}
	if let Some(path) = &req.covered_by
		&& !matches!(seen.covered, Some(Covered::Learner | Covered::Kept))
	{
		// A note that could not be read is not among the ones seen, but it may be the learner's.
		if seen.covered.is_none() && is_note_path(path) && vault.join(path).is_file() {
			text_to_change(vault, path)?;
		}
		return Err(Unwritten::Refused(format!("covered_by must be the path of one of the learner's notes, and {path} is not.")));
	}
	let data = NoteData {
		title: note_title.to_owned(),
		space: space_name.to_owned(),
		deadlines: topic.deadlines.clone(),
		standing: topic.status,
		answered: Some(topic.answered.clone()),
		next_review: topic.next_review.clone(),
		facts: topic.facts.clone(),
		up: seen.up.clone(),
		text: req.text.clone(),
		recall: req.recall.clone(),
		mistakes: req.mistakes.iter().map(|(kind, text)| Mistake { kind: kind.clone(), text: text.clone(), date: today_label() }).collect(),
		links: req.links.clone(),
		source,
		words: req.words.clone(),
	};
	if let Some(covered) = &req.covered_by
		&& let Some(outcome) = cover(app, vault, req, covered, topic, &seen)?
	{
		return Ok(outcome);
	}
	let placed = app.stores.vault_notes.update(|rec| {
		let existing = rec["notes"][req.topic_id.as_str()].clone();
		if stays_removed(&existing, req, &seen) {
			return Ok(Outcome::Refused(REMOVED.to_owned()));
		}
		let Some(rel) = seen.sight.path_now(vault, existing["path"].as_str()) else {
			// The daily refresh of a note's keys, whose vault the learner has just left.
			if !req.worth_keeping() {
				return Ok(Outcome::Refused("There is no note to update, and nothing to write in a new one.".to_owned()));
			}
			if let Some(gone) = existing["path"].as_str() {
				let note = rec.get_mut("notes").and_then(|n| n.get_mut(&req.topic_id)).ok_or("vault-notes.json lost the note.")?;
				match seen.sight.missing(vault, gone) {
					Missing::Unreadable(why) => return Err(why),
					// The learner asked for the note, so a new one is written.
					_ if req.asked => {}
					Missing::Coming => return Ok(Outcome::Waits),
					Missing::OutOfSight => return Ok(Outcome::Refused(OUT_OF_SIGHT.to_owned())),
					Missing::Deleted => {
						mark_removed(note)?;
						return Ok(Outcome::Refused(REMOVED.to_owned()));
					}
					Missing::FolderGone => {}
				}
				// The new note is godspeed's. The one before it may be the learner's and turn up again.
				mark_replaced(note, state_of(&existing).unwrap_or(NoteState::Active))?;
			}
			return create(app, rec, vault, req, &data, topic, seen).map(Outcome::Done);
		};
		let text = fsx::read_text(&vault.join(&rel)).map_err(|e| read_failure(&rel, &e))?;
		let Some(owner) = Doc::parse(&text).owner() else {
			save_note(rec, req, &rel, NoteState::Yours, None, Some(&text));
			return Ok(Outcome::Done(answer("linked", &rel, topic, &[])));
		};
		let text = match text_to_change(vault, &rel) {
			Ok(text) => text,
			Err(Unwritten::Refused(why)) => return Ok(Outcome::Refused(why)),
			Err(Unwritten::NotNow { why, .. }) => return Err(why),
		};
		let (last, data) = (written_of(&existing), named(&data, &rel));
		let kept = state_at(&existing, &rel, &text) == NoteState::Kept;
		let mut merged = if kept { note_file::merge_handed_over(&text, &data, &last) } else { note_file::merge(&text, &data, &last) }.ok_or("The note has no godspeed key.")?;
		if kept && owner == Owner::Keep {
			merged.text = with_topic(&merged.text, &req.topic_id);
		}
		let new_state = if kept { NoteState::Kept } else { NoteState::Active };
		write_file(vault, &rel, &text, &merged)?;
		save_note(rec, req, &rel, new_state, Some(&merged), Some(&merged.text));
		let mut left: Vec<String> = merged.kept_keys.clone();
		left.extend(merged.kept_sections.iter().cloned());
		Ok(Outcome::Done(answer("updated", &rel, topic, &left)))
	});
	placed.map_err(Unwritten::from)
}

/// The text of a note that is about to be written back. In any encoding but UTF-8 its accented
/// letters would be lost for good, so such a note is refused.
pub(super) fn text_to_change(vault: &Path, rel: &str) -> Result<String, Unwritten> {
	let bytes = std::fs::read(vault.join(rel)).map_err(|e| read_failure(rel, &e))?;
	String::from_utf8(bytes).map_err(|_| Unwritten::Refused(format!("The note {rel} is not saved as UTF-8, so godspeed does not change it. The learner can save it as UTF-8 in their editor.")))
}

/// The note's text with the topic's id in place of `keep`.
fn with_topic(text: &str, topic_id: &str) -> String {
	let mut doc = Doc::parse(text);
	doc.set_first_line(OWNER_KEY, &scalar_block(OWNER_KEY, topic_id));
	doc.render()
}

/// `data` under the name the note's file has, which need not be the topic's.
fn named(data: &NoteData, rel: &str) -> NoteData {
	NoteData { title: name_at(rel).to_owned(), ..data.clone() }
}

/// A note handed over with `godspeed: keep` gets the topic's id in place of `keep`.
pub(super) fn hand_over(vault: &Path, rel: &str, topic_id: &str) -> Result<(), String> {
	let text = with_topic(&text_to_change(vault, rel).map_err(Unwritten::message)?, topic_id);
	fsx::write_text_over(&vault.join(rel), &text).map_err(|e| io_failure(&e))
}

/// File names of the notes godspeed recorded, composed and lowercase, for `links` to the notes of
/// the same lesson. A note the learner deleted keeps its path but is no place to link to.
fn recorded_names(app: &App, vault: &Path) -> HashSet<String> {
	let rec = app.stores.vault_notes.read();
	rec["notes"].as_obj().into_iter().flatten().filter(|(_, n)| state_of(n) != Some(NoteState::Removed)).filter_map(|(_, n)| n["path"].as_str()).filter(|path| may_link_to(vault, path)).map(|p| composed(name_at(p)).to_lowercase()).collect()
}

fn write_file(vault: &Path, rel: &str, before: &str, merged: &Merged) -> Result<(), String> {
	if merged.text == before {
		return Ok(());
	}
	fsx::write_text_over(&vault.join(rel), &merged.text).map_err(|e| io_failure(&e))
}

/// A name for a new file or folder in `dir` that neither `dir` nor `taken` (composed and lowercase)
/// has. The disk is asked too, since it can take two names for the same one.
fn free_name(dir: &Path, name: &str, mut taken: HashSet<String>) -> String {
	taken.extend(std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| composed(&e.file_name().to_string_lossy()).to_lowercase()));
	loop {
		let pick = unique_name(&composed(name), &mut taken);
		if std::fs::symlink_metadata(dir.join(&pick)).is_err() {
			return pick;
		}
	}
}

fn create(app: &App, rec: &mut Json, vault: &Path, req: &Request, data: &NoteData, topic: &TopicFacts, seen: Seen) -> Result<Json, String> {
	let folder_known = space_folder(rec, vault, &app.stores.spaces, &seen.topic_paths, seen.sight.capped, &req.space_id)?;
	let folder = match &folder_known {
		Some(folder) => folder.clone(),
		None => {
			let taken = folders_of_others(rec, &app.stores.spaces, &req.space_id).into_iter().map(|used| composed(used).to_lowercase()).collect();
			free_name(vault, &safe_entry_name(&data.space), taken)
		}
	};
	let file = free_name(&vault.join(&folder), &note_file::file_name(&data.title), seen.taken_files);
	let rel = format!("{folder}/{file}");
	let built = note_file::build(&topic.id, &named(data, &rel));
	std::fs::create_dir_all(vault.join(&folder)).map_err(|e| io_failure(&e))?;
	if folder_known.is_none() {
		fsx::write_text_atomic(&vault.join(&folder).join(format!("{folder}.base")), &base_text(&path_in_vault(app, vault, &folder))).map_err(|e| io_failure(&e))?;
		rec.get_mut("folders").and_then(Json::as_obj_mut).ok_or("vault-notes.json has no folders.")?.insert(&req.space_id, folder.as_str());
	}
	fsx::write_text_atomic(&vault.join(&rel), &built.text).map_err(|e| io_failure(&e))?;
	save_note(rec, req, &rel, NoteState::Active, Some(&built), Some(&built.text));
	Ok(answer("written", &rel, topic, &[]))
}

/// Stores the note's record: where it is, what godspeed wrote and its state. The waiting
/// request is cleared, since the note is now written.
fn save_note(rec: &mut Json, req: &Request, rel: &str, state: NoteState, merged: Option<&Merged>, text: Option<&str>) {
	let Some(notes) = rec.get_mut("notes").and_then(Json::as_obj_mut) else { return };
	let mut note = notes.get(&req.topic_id).cloned().unwrap_or_else(|| json!({}));
	let was_kept = state_of(&note) == Some(NoteState::Kept);
	let mistake_ids: Option<Vec<Json>> = (!req.mistake_ids.is_empty()).then(|| {
		let mut ids: Vec<String> = note["mistakeIds"].items().iter().filter_map(|id| id.as_str().map(str::to_owned)).collect();
		for id in &req.mistake_ids {
			if !ids.contains(id) {
				ids.push(id.clone());
			}
		}
		ids.into_iter().map(Json::from).collect()
	});
	if let Some(fields) = note.as_obj_mut() {
		fields.insert("spaceId", req.space_id.as_str());
		fields.insert("path", rel);
		fields.insert("state", state.as_str());
		if state == NoteState::Kept {
			fields.remove(WAS_KEPT);
		} else if state == NoteState::Yours && was_kept {
			// Words of godspeed's in the note must not make it godspeed's again once its key is back.
			fields.insert(WAS_KEPT, true);
			fields.insert("sections", json!({}));
		}
		if let Some(merged) = merged {
			for (key, value) in written_fields(&merged.written) {
				fields.insert(key, value);
			}
		}
		if let Some(text) = text {
			fields.insert("kinds", Json::Arr(mistake_kinds(text).into_iter().map(Json::from).collect()));
		}
		if let Some(recall) = &req.recall {
			fields.insert("recall", recall.as_str());
		}
		if let Some(ids) = mistake_ids {
			fields.insert("mistakeIds", Json::Arr(ids));
		}
		if req.words.is_some() {
			fields.insert("words", true);
		}
		fields.remove("pending");
		fields.remove("failure");
	}
	notes.insert(&req.topic_id, note);
}

fn answer(status: &str, rel: &str, topic: &TopicFacts, kept: &[String]) -> Json {
	let mut out = json!({ "status": status, "name": name_at(rel), "path": rel, "confidence": confidence_word(topic.status) });
	if let Some(fields) = out.as_obj_mut() {
		if let Some(date) = &topic.next_review {
			fields.insert("next_review", date.as_str());
		}
		if !kept.is_empty() {
			fields.insert("kept", Json::Arr(kept.iter().map(|k| Json::from(k.as_str())).collect()));
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::super::test_support::Fixture;
	use super::*;
	use crate::spaces::space_actions::MISSING_SPACE_ID;

	#[test]
	fn a_first_note_makes_the_space_folder_with_one_base_file() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range each step.", "recall": "How many steps for n items?" }))).unwrap();
		assert_eq!((answer["status"].as_str(), answer["name"].as_str(), answer["path"].as_str()), (Some("written"), Some("Binary search"), Some("CSE 21/Binary search.md")));
		let text = fx.read("CSE 21/Binary search.md");
		assert!(text.contains("godspeed: t1") && text.contains("Halve the range each step."), "{text}");
		let base = fx.read("CSE 21/CSE 21.base");
		let second = write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Too many items for the boxes." }))).unwrap();
		assert_eq!(second["path"].as_str(), Some("CSE 21/Pigeonhole.md"));
		assert_eq!(fx.read("CSE 21/CSE 21.base"), base, "the Base file is written only when the folder is first made");
		let record = fx.app.stores.vault_notes.read();
		assert_eq!(record["folders"][fx.space_id.as_str()].as_str(), Some("CSE 21"));
		assert_eq!(record["notes"]["t1"]["recall"].as_str(), Some("How many steps for n items?"));
	}

	#[test]
	fn the_base_file_names_its_folder_from_the_top_of_the_obsidian_vault() {
		let base_of = |vault_in_root: Option<&str>| {
			let fx = Fixture::new(&[("t1", "Binary search")]);
			if let Some(folder) = vault_in_root {
				std::fs::create_dir_all(fx.vault.parent().unwrap().join(folder).join(".obsidian")).unwrap();
			}
			write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
			fx.read("CSE 21/CSE 21.base")
		};
		assert!(base_of(Some("")).contains(r#"inFolder(\"Notes/CSE 21\")"#), "the notes folder is inside the vault");
		assert!(base_of(Some("Notes")).contains(r#"inFolder(\"CSE 21\")"#), "the notes folder is the vault");
		assert!(base_of(None).contains(r#"inFolder(\"CSE 21\")"#), "no vault is around");
	}

	#[test]
	fn a_folder_name_already_in_the_vault_gets_a_number_and_a_clashing_file_too() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("CSE 21/Mine.md", "mine");
		fx.write("Elsewhere/Binary search.md", "the learner's own note of that name");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21 (2)/Binary search (2).md"));
		assert_eq!(fx.read("CSE 21/Mine.md"), "mine");
	}

	#[test]
	fn a_note_links_to_the_learners_note_of_the_topics_name_and_never_to_itself() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Binary search.md", "mine");
		let write = |links: &[&str]| write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range.", "links": links }))).unwrap();
		assert_eq!(write(&["Binary search"])["path"].as_str(), Some("CSE 21/Binary search (2).md"));
		for links in [&["Binary search"][..], &["Binary search (2)", "Binary search"][..]] {
			write(links);
			assert!(fx.read("CSE 21/Binary search (2).md").ends_with("## Related\n- [[Binary search]]\n"), "{}", fx.read("CSE 21/Binary search (2).md"));
		}
	}

	#[test]
	fn a_topic_named_like_its_space_is_not_the_page_the_notes_link_up_to() {
		let fx = Fixture::new(&[("t1", "CSE 21"), ("t2", "Stars and bars")]);
		let (same_name, other) = ("CSE 21/CSE 21.md", "CSE 21/Stars and bars.md");
		let write_both = || {
			for topic in ["t1", "t2"] {
				write_vault_note(&fx.app, &fx.request(topic, json!({ "text": "Units and walls." }))).unwrap();
			}
		};
		write_both();
		write_both();
		for path in [same_name, other] {
			assert!(!fx.read(path).contains("\nup:"), "{}", fx.read(path));
		}
		fx.write("CSE 21.md", "My page of the class.\n");
		write_both();
		assert!(fx.read(other).contains("\nup: \"[[CSE 21]]\"\n"), "{}", fx.read(other));
		assert!(!fx.read(same_name).contains("\nup:"), "{}", fx.read(same_name));
	}

	#[test]
	fn the_notes_keep_a_link_to_the_spaces_page_while_it_may_only_be_unread() {
		let fx = Fixture::new(&[("t1", "Stars and bars")]);
		let written = || {
			write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Units and walls." }))).unwrap();
			fx.read("CSE 21/Stars and bars.md")
		};
		let up = "\nup: \"[[CSE 21]]\"\n";
		let (page, in_icloud) = (fx.vault.join("CSE 21.md"), fx.vault.join(".CSE 21.md.icloud"));
		fx.write("CSE 21.md", "My page of the class.\n");
		assert!(written().contains(up));
		std::fs::rename(&page, &in_icloud).unwrap();
		assert!(written().contains(up), "the page waits in iCloud");
		std::fs::remove_file(&in_icloud).unwrap();
		fx.fill_past_the_limit();
		assert!(written().contains(up), "the page may stand past the notes that are read");
		std::fs::remove_dir_all(fx.vault.join("A many")).unwrap();
		assert!(written().contains("\nup:\n"), "the page is deleted");
	}

	#[test]
	fn a_second_write_updates_the_note_and_keeps_what_the_learner_added() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		let mut text = fx.read("CSE 21/Binary search.md");
		text = text.replacen("godspeed: t1", "godspeed: t1\ntags: mine", 1);
		fx.write("CSE 21/Binary search.md", &text);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": [{ "kind": "Off by one", "text": "Counted n steps, not log n." }] }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("updated"));
		let after = fx.read("CSE 21/Binary search.md");
		assert!(after.contains("tags: mine"), "{after}");
		assert!(after.contains("Off by one"), "{after}");
	}

	#[test]
	fn a_renamed_note_is_found_again_by_its_key() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		std::fs::create_dir_all(fx.vault.join("Moved")).unwrap();
		std::fs::rename(fx.vault.join("CSE 21/Binary search.md"), fx.vault.join("Moved/Bisect.md")).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
		assert_eq!((answer["status"].as_str(), answer["path"].as_str()), (Some("updated"), Some("Moved/Bisect.md")));
		assert!(!fx.vault.join("CSE 21/Binary search.md").exists(), "no second copy");
	}

	#[test]
	fn a_missing_vault_keeps_the_request_and_the_minute_check_writes_it_later() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let aside = fx.vault.with_file_name("Notes-aside");
		std::fs::rename(&fx.vault, &aside).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Kept for later." }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		assert!(answer["path"].is_null());
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["pending"]["text"].as_str(), Some("Kept for later."));
		std::fs::rename(&aside, &fx.vault).unwrap();
		super::super::minute_check(&fx.app);
		let record = fx.app.stores.vault_notes.read();
		assert!(record["notes"]["t1"]["pending"].is_null());
		assert!(fx.read("CSE 21/Binary search.md").contains("Kept for later."));
	}

	#[test]
	fn two_requests_for_a_missing_vault_are_both_in_the_note() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let aside = fx.vault.with_file_name("Notes-aside");
		std::fs::rename(&fx.vault, &aside).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": [{ "id": "m1", "kind": "Off by one", "text": "Counted n steps." }] }))).unwrap();
		std::fs::rename(&aside, &fx.vault).unwrap();
		// A write that comes before the minute check does not lose them either.
		write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
		let text = fx.read("CSE 21/Binary search.md");
		assert!(text.contains("Halve the range.") && text.contains("Off by one") && text.contains("Why halve?"), "{text}");
		assert!(fx.app.stores.vault_notes.read()["notes"]["t1"]["pending"].is_null());
	}

	#[test]
	fn a_waiting_note_is_written_without_a_link_that_is_not_there() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let aside = fx.vault.with_file_name("Notes-aside");
		std::fs::rename(&fx.vault, &aside).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range.", "links": ["Nope"] }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		std::fs::rename(&aside, &fx.vault).unwrap();
		super::super::minute_check(&fx.app);
		let text = fx.read("CSE 21/Binary search.md");
		assert!(text.contains("Halve the range.") && !text.contains("Nope"), "{text}");
	}

	#[test]
	fn a_copy_the_learner_made_is_left_alone() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		let copy = fx.read("CSE 21/Binary search.md");
		fx.write("CSE 21/Binary search 1.md", &copy);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21/Binary search.md"));
		assert!(fx.read("CSE 21/Binary search.md").contains("Why halve?"));
		assert_eq!(fx.read("CSE 21/Binary search 1.md"), copy);
	}

	#[test]
	fn a_note_the_learner_deleted_is_marked_removed_and_only_note_this_may_bring_it_back() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		let why = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "again" }))).unwrap_err();
		assert_eq!(why, REMOVED);
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("removed"));
		assert!(!fx.vault.join("CSE 21/Binary search.md").exists());
	}

	#[test]
	fn asked_writes_a_removed_note_again() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "again" }))).unwrap_err();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "again", "asked": true }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("written"));
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("active"));
	}

	#[test]
	fn a_note_written_again_after_the_learner_deleted_it_needs_every_mistake_again() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let ids = || fx.app.stores.vault_notes.read()["notes"]["t1"]["mistakeIds"].clone();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": [{ "id": "m1", "kind": "Off by one", "text": "Counted n steps." }] }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		super::super::minute_check(&fx.app);
		assert_eq!(ids(), json!(["m1"]), "a note the learner puts back still has its mistakes");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "asked": true, "mistakes": [{ "id": "m2", "kind": "Wrong half", "text": "Kept the left half." }] }))).unwrap();
		assert_eq!(ids(), json!(["m2"]));
	}

	#[test]
	fn a_keep_note_covers_a_topic_whose_note_the_learner_deleted() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		super::super::minute_check(&fx.app);
		fx.write("Mine/Plain.md", "Not handed over.\n");
		fx.write("Mine/Halving.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		assert_eq!(write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Plain.md" }))).unwrap_err(), REMOVED);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		assert_eq!((answer["status"].as_str(), answer["path"].as_str()), (Some("updated"), Some("Mine/Halving.md")));
		let text = fx.read("Mine/Halving.md");
		assert!(text.contains("godspeed: t1\n") && text.ends_with("---\nMy own words.\n"), "{text}");
	}

	#[cfg(unix)]
	#[test]
	fn a_recorded_note_that_became_a_link_stays_one_and_the_file_it_names_gets_the_text() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		let (note, moved) = (fx.vault.join("CSE 21/Binary search.md"), fx.vault.with_file_name("Binary search.md"));
		std::fs::rename(&note, &moved).unwrap();
		std::os::unix::fs::symlink(&moved, &note).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "recall": "Why halve?" }))).unwrap();
		assert_eq!(std::fs::read_link(&note).unwrap(), moved);
		assert!(fsx::read_text(&moved).unwrap().contains("Why halve?"));
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_handed_over_note_keeps_its_creation_date() {
		use std::os::macos::fs::FileTimesExt;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Halving.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		let file = fx.vault.join("Mine/Halving.md");
		let created = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
		std::fs::File::options().write(true).open(&file).unwrap().set_times(std::fs::FileTimes::new().set_created(created)).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		assert!(fx.read("Mine/Halving.md").contains("godspeed: t1"));
		assert_eq!(std::fs::metadata(&file).unwrap().created().unwrap(), created);
	}

	#[test]
	fn a_kept_note_no_name_matched_becomes_the_topics_note_when_the_teacher_covers_it() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Halving.md", "---\ngodspeed: keep\n---\nMy own words.\n");
		super::super::rescan(&fx.app).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		assert_eq!((answer["status"].as_str(), answer["path"].as_str()), (Some("updated"), Some("Mine/Halving.md")));
		let text = fx.read("Mine/Halving.md");
		assert!(text.contains("godspeed: t1") && !text.contains("godspeed: keep") && text.contains("My own words."), "{text}");
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("kept"));
	}

	#[cfg(unix)]
	#[test]
	fn a_covered_keep_note_is_not_touched_while_its_record_cannot_be_saved() {
		use crate::app::test_support::set_writable;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let mine = "---\ngodspeed: keep\n---\nMy own words.\n";
		fx.write("Mine/Halving.md", mine);
		set_writable(&fx.app.paths.data, false);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" })));
		set_writable(&fx.app.paths.data, true);
		assert!(answer.is_err(), "{answer:?}");
		assert_eq!(fx.read("Mine/Halving.md"), mine);
	}

	#[cfg(unix)]
	#[test]
	fn a_covered_keep_note_the_disk_refused_is_still_the_learners_after_try_again() {
		use crate::app::test_support::set_writable;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let mine = "---\ngodspeed: keep\n---\nMy own words.\n";
		fx.write("Mine/Halving.md", mine);
		set_writable(&fx.vault.join("Mine"), false);
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Halving.md" }))).unwrap();
		set_writable(&fx.vault.join("Mine"), true);
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		assert_eq!(fx.read("Mine/Halving.md"), mine);
		assert_eq!(super::super::retry_vault(&fx.app).unwrap().waiting, None);
		assert!(fx.read("Mine/Halving.md").contains("godspeed: t1\n"));
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words." }))).unwrap();
		let text = fx.read("Mine/Halving.md");
		assert!(text.contains("confidence:") && text.ends_with("---\nMy own words.\n"), "{text}");
	}

	#[test]
	fn two_requests_sent_at_once_while_the_folder_is_missing_both_wait() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		std::fs::remove_dir_all(&fx.vault).unwrap();
		for round in 0..20 {
			std::thread::scope(|scope| {
				for id in [format!("a{round}"), format!("b{round}")] {
					let args = fx.request("t1", json!({ "mistakes": [{ "id": id, "kind": "Off by one", "text": id }] }));
					let app = &fx.app;
					scope.spawn(move || assert_eq!(write_vault_note(app, &args).unwrap()["status"].as_str(), Some("waiting")));
				}
			});
			let waiting = fx.app.stores.vault_notes.read()["notes"]["t1"]["pending"]["mistakes"].clone();
			let has = |id: String| waiting.items().iter().any(|sent| sent["id"].as_str() == Some(id.as_str()));
			assert!(has(format!("a{round}")) && has(format!("b{round}")), "round {round}: {waiting:?}");
		}
	}

	#[test]
	fn the_mistake_ids_sent_are_remembered_once() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let mistakes = json!([{ "id": "m1a2b3c", "kind": "Off by one", "text": "Used < for <=." }]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x", "mistakes": mistakes }))).unwrap();
		write_vault_note(&fx.app, &fx.request("t1", json!({ "mistakes": mistakes }))).unwrap();
		assert_eq!(gs_json::stringify(&fx.app.stores.vault_notes.read()["notes"]["t1"]["mistakeIds"]), r#"["m1a2b3c"]"#);
	}

	#[test]
	fn a_note_whose_whole_folder_is_gone_is_written_again_not_marked_removed() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_dir_all(fx.vault.join("CSE 21")).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("written"));
	}

	#[test]
	fn an_icloud_placeholder_means_wait_not_removed() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		fx.write("CSE 21/.Binary search.md.icloud", "");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "y" }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("active"));
	}

	#[test]
	fn a_note_the_learner_wrote_is_linked_never_changed() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Mine/Bisection.md", "My own words about halving.\n");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/Bisection.md" }))).unwrap();
		assert_eq!((answer["status"].as_str(), answer["path"].as_str()), (Some("linked"), Some("Mine/Bisection.md")));
		assert_eq!(fx.read("Mine/Bisection.md"), "My own words about halving.\n");
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("yours"));
		let again = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "ignored" }))).unwrap();
		assert_eq!(again["status"].as_str(), Some("linked"));
		assert_eq!(fx.read("Mine/Bisection.md"), "My own words about halving.\n");
	}

	#[test]
	fn a_kept_note_gets_keys_and_mistakes_and_its_body_stays() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		fx.write("Notes/Bisection.md", "---\ngodspeed: t1\n---\nMy own body.\n");
		fx.app.stores.vault_notes.update(|rec| {
			rec.get_mut("notes").and_then(Json::as_obj_mut).unwrap().insert("t1", json!({ "spaceId": fx.space_id, "path": "Notes/Bisection.md", "state": "kept", "keys": {}, "sections": {}, "kinds": [] }));
			Ok(())
		})
		.unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words.", "mistakes": [{ "kind": "Off by one", "text": "Counted wrong." }] }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("updated"));
		let text = fx.read("Notes/Bisection.md");
		assert!(text.contains("My own body.") && !text.contains("Teacher words."), "{text}");
		assert!(text.contains("Off by one") && text.contains("confidence"), "{text}");
		assert_eq!(fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].as_str(), Some("kept"));
	}

	#[test]
	fn a_handed_over_note_whose_key_was_taken_out_and_put_back_keeps_its_body() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let state = || fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].str_or_empty().to_owned();
		let place = "Mine/Binary search.md";
		fx.write(place, "---\ngodspeed: keep\n---\nMy own words.\n");
		super::super::minute_check(&fx.app);
		let with_key = fx.read(place);
		assert!(with_key.contains("godspeed: t1\n"), "{with_key}");
		fx.write(place, &with_key.replace("godspeed: t1\n", ""));
		write_vault_note(&fx.app, &fx.request("t1", json!({}))).unwrap();
		assert_eq!(state(), "yours");
		fx.write(place, &with_key);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Teacher words.", "recall": "Why halve?" }))).unwrap();
		let text = fx.read(place);
		assert!(text.contains("godspeed: t1\n") && text.ends_with("---\nMy own words.\n"), "{text}");
		assert_eq!(state(), "kept");
	}

	#[test]
	fn godspeeds_own_note_whose_key_was_taken_out_and_put_back_is_still_updated() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let state = || fx.app.stores.vault_notes.read()["notes"]["t1"]["state"].str_or_empty().to_owned();
		let place = "CSE 21/Binary search.md";
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve the range." }))).unwrap();
		let with_key = fx.read(place);
		fx.write(place, &with_key.replace("godspeed: t1\n", ""));
		write_vault_note(&fx.app, &fx.request("t1", json!({}))).unwrap();
		assert_eq!(state(), "yours");
		fx.write(place, &with_key);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Drop half each step." }))).unwrap();
		let text = fx.read(place);
		assert!(text.contains("Drop half each step.") && !text.contains("Halve the range."), "{text}");
		assert_eq!(state(), "active");
	}

	#[cfg(unix)]
	#[test]
	fn a_folder_the_disk_refuses_keeps_the_note_waiting_until_try_again() {
		use std::os::unix::fs::PermissionsExt;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		std::fs::set_permissions(&fx.vault, std::fs::Permissions::from_mode(0o555)).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve it." }))).unwrap();
		assert_eq!(answer["status"].as_str(), Some("waiting"));
		let waiting = super::super::vault_status(&fx.app).unwrap().waiting.unwrap();
		assert_eq!((waiting.names[0].as_str(), waiting.why.as_str()), ("Binary search", "The folder or the note is read-only."));
		std::fs::set_permissions(&fx.vault, std::fs::Permissions::from_mode(0o755)).unwrap();
		assert_eq!(super::super::retry_vault(&fx.app).unwrap().waiting, None);
		assert!(fx.read("CSE 21/Binary search.md").contains("Halve it."));
	}

	#[cfg(unix)]
	#[test]
	fn a_folder_that_cannot_be_read_keeps_the_note_but_no_key_refresh() {
		use std::os::unix::fs::PermissionsExt;
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let set_mode = |mode: u32| std::fs::set_permissions(&fx.vault, std::fs::Permissions::from_mode(mode)).unwrap();
		let note = || fx.app.stores.vault_notes.read()["notes"]["t1"].clone();
		set_mode(0o000);
		let refresh = write_vault_note(&fx.app, &fx.request("t1", json!({})));
		let after_refresh = note();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve it." })));
		set_mode(0o755);
		assert!(refresh.is_err() && after_refresh.is_null(), "{refresh:?}");
		assert_eq!(answer.unwrap()["status"].as_str(), Some("waiting"));
		assert_eq!((note()["pending"]["text"].as_str(), note()["failure"].as_str()), (Some("Halve it."), Some(FOLDER_NOT_READ)));
		super::super::minute_check(&fx.app);
		assert!(fx.read("CSE 21/Binary search.md").contains("Halve it."));
		assert!(note()["pending"].is_null());
	}

	#[test]
	fn a_link_to_a_note_the_learner_deleted_is_refused() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		std::fs::remove_file(fx.vault.join("CSE 21/Binary search.md")).unwrap();
		for checked in [false, true] {
			if checked {
				super::super::minute_check(&fx.app);
			}
			let why = write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "y", "links": ["Binary search"] }))).unwrap_err();
			assert_eq!(why, "There is no note named \"Binary search\" to link to.");
		}
	}

	#[test]
	fn the_refusals_say_what_to_fix() {
		let fx = Fixture::new(&[("t1", "Binary search")]);
		let refused = |extra: Json| write_vault_note(&fx.app, &fx.request("t1", extra)).unwrap_err();
		assert!(refused(json!({ "text": "x".repeat(1201) })).contains("1200"));
		assert!(refused(json!({ "recall": "x".repeat(201) })).contains("200"));
		assert!(refused(json!({ "links": ["a", "b", "c", "d", "e", "f", "g"] })).contains('6'));
		assert!(refused(json!({ "text": "x", "covered_by": "Any.md" })).contains("nothing else"));
		assert!(refused(json!({ "links": ["No such note"] })).contains("No such note"));
		assert!(refused(json!({ "covered_by": "Missing.md" })).contains("learner's notes"));
		let unknown = write_vault_note(&fx.app, &fx.request("nope", json!({ "text": "x" }))).unwrap_err();
		assert!(unknown.contains("No topic"), "{unknown}");
		assert_eq!(write_vault_note(&fx.app, &json!({ "topic_id": "t1" })).unwrap_err(), MISSING_SPACE_ID);
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "closed": true })).unwrap();
		assert_eq!(write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap_err(), CLOSED_SPACE);
	}

	#[test]
	fn no_vault_picked_is_refused_with_where_to_pick_one() {
		let root = crate::app::test_support::scratch_dir("vault-none");
		let app = crate::app::test_support::test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].as_str().unwrap().to_owned();
		let why = write_vault_note(&app, &json!({ "space_id": space_id, "topic_id": "t1" })).unwrap_err();
		assert_eq!(why, NO_VAULT);
	}

	#[test]
	fn a_link_to_a_note_written_in_the_same_pass_or_in_the_vault_is_allowed() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		fx.write("Mine/Sorting.md", "sorting");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "x" }))).unwrap();
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "y", "links": ["Binary search", "sorting"] }))).unwrap();
		let text = fx.read("CSE 21/Pigeonhole.md");
		assert!(text.contains("[[Binary search]]") && text.contains("[[sorting]]"), "{text}");
	}

	#[cfg(unix)]
	#[test]
	fn a_link_has_the_name_the_note_has_on_disk() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		fx.write("Mine/What is entropy?.md", "Disorder.");
		fx.write("Mine/Notes on C#.md", "Classes.");
		write_vault_note(&fx.app, &fx.request("t1", json!({ "covered_by": "Mine/What is entropy?.md" }))).unwrap();
		let why = write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "y", "links": ["Notes on C#"] }))).unwrap_err();
		assert!(why.starts_with("No link can lead to the note \"Notes on C#\""), "{why}");
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "y", "links": ["What is entropy?"] }))).unwrap();
		let text = fx.read("CSE 21/Pigeonhole.md");
		assert!(text.contains("## Related\n- [[What is entropy?]]\n"), "{text}");
	}

	#[test]
	fn an_accented_name_stored_in_the_other_form_is_taken() {
		let fx = Fixture::new(&[("t1", "Caf\u{e9}"), ("t2", "Sorting")]);
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Sort it." }))).unwrap();
		fx.write("CSE 21/Cafe\u{301}.md", "mine");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Coffee." }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21/Caf\u{e9} (2).md"));
		assert_eq!(fx.read("CSE 21/Cafe\u{301}.md"), "mine");

		// The learner's note may be in any folder, or a note's link could mean either.
		let fx = Fixture::new(&[("t1", "Caf\u{e9}")]);
		fx.write("Drinks/Cafe\u{301}.md", "mine");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Coffee." }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21/Caf\u{e9} (2).md"));

		let fx = Fixture::new(&[("t1", "Beans")]);
		fx.app.stores.spaces.update_space(&fx.space_id, &json!({ "name": "Caf\u{e9}" })).unwrap();
		fx.write("Cafe\u{301}/Mine.md", "mine");
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Roasted." }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("Caf\u{e9} (2)/Beans.md"));
	}

	#[test]
	fn a_new_note_does_not_overwrite_an_unindexed_file_on_disk() {
		let fx = Fixture::new(&[("t1", "Binary search"), ("t2", "Sorting")]);
		// First write establishes the space's vault folder ("CSE 21").
		write_vault_note(&fx.app, &fx.request("t2", json!({ "text": "Sort it." }))).unwrap();
		// Drop an unreadable (invalid UTF-8) file with the exact target name so the index skips it.
		gs_base::fsx::write_atomic(&fx.vault.join("CSE 21/Binary search.md"), &[0xff, 0xfe, 0xfd], None).unwrap();
		let answer = write_vault_note(&fx.app, &fx.request("t1", json!({ "text": "Halve it." }))).unwrap();
		assert_eq!(answer["path"].as_str(), Some("CSE 21/Binary search (2).md"), "{answer:?}");
		assert_eq!(std::fs::read(fx.vault.join("CSE 21/Binary search.md")).unwrap(), vec![0xff, 0xfe, 0xfd], "existing file is untouched");
	}
}
