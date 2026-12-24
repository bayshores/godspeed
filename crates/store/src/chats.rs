//! One `<id>.json` per lesson in data/chats, with an
//! `<id>/` folder beside it for the files the learner sent.
//!
//! Only create, rename, delete and the space change announce `chats-changed`: those change the
//! list's shape. The content writers stay silent, because every list-visible change they cause
//! is already announced by turn-started and turn-settled.
//!
//! The archived Talk chat an older build kept (`chat_talk.json` and its folder) is the learner's:
//! it is only read here, never written, made, listed or deleted.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::events::{EventKind, Events};
use gs_base::locks::{LockKey, Locks};
use gs_base::{fsx, ids, time};
use gs_core::contracts::chat::{CURRENT_CHAT_VERSION, ChatKind, TALK_CHAT_ID};
use gs_core::messages::chat_record::{apply_chat_pick, clean_chat_title, new_chat_record, summarize_chat, upgrade_chat};
use gs_core::records::newer_first;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj, js_number, json, parse};

use crate::app_file::write_stamped;
use crate::file_cache::FileCache;

/// The number of the newest reading of a terminal chat's old words, as `terminalRead` holds it.
pub const TERMINAL_READING: i32 = 2;

/// What a write to the old Talk chat answers.
const TALK_KEPT: &str = "The Talk chat is kept as it was and can't be changed";

/// The old Talk chat, by its id.
fn is_old_talk(id: &str) -> bool {
	id == TALK_CHAT_ID
}

/// What a new chat opens with, saved with its record in one write: a chat saved without it would
/// show as a lesson that holds nothing.
#[derive(Default)]
pub struct Opening {
	pub messages: Vec<Json>,
	/// The session plan tree; None until the teacher writes one.
	pub tree: Option<Json>,
}

pub struct ChatStore {
	dir: PathBuf,
	events: Events,
	locks: Locks,
	/// Cached list summaries keyed by chat id while the record file is unchanged; None caches a
	/// record that is not summarizable so refreshes do not re-parse it.
	summaries: FileCache<String, Option<Arc<Json>>>,
}

impl ChatStore {
	pub fn new(paths: &Paths, events: &Events, locks: &Locks) -> ChatStore {
		ChatStore { dir: paths.chats.clone(), events: events.clone(), locks: locks.clone(), summaries: FileCache::new() }
	}

	/// The lesson's folder for files the learner sent. The id becomes a file name, so it may hold
	/// only letters, digits, `_` and `-`.
	fn chat_dir(&self, id: &str) -> Result<PathBuf, String> {
		if ids::is_file_id(id) { Ok(self.dir.join(id)) } else { Err(format!("Invalid chat id: {id}")) }
	}

	fn chat_file(&self, id: &str) -> Result<PathBuf, String> {
		Ok(self.chat_dir(id)?.with_extension("json"))
	}

	/// Starts a chat or lesson. `kind` is absent for a teach lesson, and `space_id` for "No
	/// space"; `file_ids` are the files a lesson on files works from, its first file first.
	/// Returns the record as it landed on disk.
	pub fn create_chat(&self, title: &str, kind: Option<&str>, space_id: Option<&str>, deadline_id: Option<&str>, file_ids: &[String]) -> Result<Json, String> {
		self.create_opened_chat(title, kind, space_id, deadline_id, file_ids, Opening::default())
	}

	/// `create_chat`, for a chat that opens with `opening`.
	pub fn create_opened_chat(&self, title: &str, kind: Option<&str>, space_id: Option<&str>, deadline_id: Option<&str>, file_ids: &[String], opening: Opening) -> Result<Json, String> {
		self.create(title, [("kind", kind), ("spaceId", space_id), ("deadlineId", deadline_id)], file_ids, opening)
	}

	/// Starts a chat whose agent works in `folder`, a folder of the learner's own, which the
	/// record keeps. It opens with `messages`.
	pub fn create_folder_chat(&self, title: &str, kind: &str, space_id: Option<&str>, folder: &str, messages: Vec<Json>) -> Result<Json, String> {
		self.create(title, [("kind", Some(kind)), ("spaceId", space_id), ("folder", Some(folder))], &[], Opening { messages, tree: None })
	}

	fn create(&self, title: &str, fields: [(&str, Option<&str>); 3], file_ids: &[String], opening: Opening) -> Result<Json, String> {
		let mut record = new_chat_record(ids::timed("chat"), clean_chat_title(title), &time::iso_now());
		for (key, value) in fields {
			if let Some(value) = value.filter(|v| !v.is_empty()) {
				record.insert(key, value);
			}
		}
		if !file_ids.is_empty() {
			record.insert("fileIds", file_ids.iter().map(String::as_str).map(Json::from).collect::<Vec<_>>());
		}
		record.insert("messages", opening.messages);
		if let Some(tree) = opening.tree {
			record.insert("tree", tree);
		}
		self.write_new(record)
	}

	/// Saves a record made by `new_chat_record`, tells the lesson list, and returns it as it landed on disk.
	fn write_new(&self, record: Obj) -> Result<Json, String> {
		let mut record = Json::Obj(record);
		{
			let _guard = self.locks.lock(LockKey::Chat(record["id"].str_or_empty()));
			self.write_chat(&record)?;
		}
		self.events.emit(EventKind::ChatsChanged, json!({}));
		set_field(&mut record, "version", CURRENT_CHAT_VERSION);
		Ok(record)
	}

	/// Every record persist goes through here and carries the current version stamp: existing
	/// files only get stamped on their next write.
	fn write_chat(&self, record: &Json) -> Result<(), String> {
		let id = record["id"].str_or_empty();
		if is_old_talk(id) {
			return Err(TALK_KEPT.to_owned());
		}
		let file = self.chat_file(id)?;
		self.summaries.invalidate_after(id, || write_stamped(&file, record, CURRENT_CHAT_VERSION))
	}

	/// The record, or None when it is missing, unreadable, malformed, or stamped by a newer build
	/// (a read-modify-write store must not rewrite what it does not understand).
	pub fn get_chat(&self, id: &str) -> Option<Json> {
		self.read_chat(id).unwrap_or_else(|err| {
			eprintln!("[chat {id}] {err}");
			None
		})
	}

	/// `get_chat`, with an error for a file that is there but could not be read, which says nothing
	/// about the record in it.
	fn read_chat(&self, id: &str) -> Result<Option<Json>, String> {
		let Ok(file) = self.chat_file(id) else { return Ok(None) };
		Ok(fsx::text_if_there(&file)?.and_then(|raw| usable_record(id, &raw)))
	}

	/// The record file's version (modified time and size), read without parsing it: what a cache
	/// of something derived from a record keys on.
	pub fn chat_version(&self, id: &str) -> Option<String> {
		let meta = std::fs::metadata(self.chat_file(id).ok()?).ok()?;
		Some(format!("{}:{}", js_number(fsx::modified_ms(&meta)), meta.len()))
	}

	/// Every chat's summary, newest activity first. The archived read-only Talk chat is excluded.
	pub fn list_chats(&self) -> Vec<Json> {
		self.summaries_where(|summary| !is_old_talk(summary["id"].str_or_empty()))
	}

	/// The summaries of a space's chats, newest activity first.
	pub fn list_space_chats(&self, space_id: &str) -> Vec<Json> {
		self.summaries_where(|summary| !is_old_talk(summary["id"].str_or_empty()) && summary["spaceId"].as_str() == Some(space_id))
	}

	fn summaries_where(&self, keep: impl Fn(&Json) -> bool) -> Vec<Json> {
		let names = crate::json_ids_in(&self.dir);
		let present: HashSet<&String> = names.iter().collect();
		self.summaries.retain_keys(|cached| present.contains(cached));
		let mut summaries: Vec<Json> = names
			.iter()
			.filter_map(|id| self.chat_summary_arc(id))
			.filter(|summary| keep(summary))
			.map(|summary| (*summary).clone())
			.collect();
		summaries.sort_by(newer_first);
		summaries
	}

	/// One record's summary through the cache; None for an unreadable record or an invalid id.
	pub fn chat_summary(&self, id: &str) -> Option<Json> {
		self.chat_summary_arc(id).map(|summary| (*summary).clone())
	}

	fn chat_summary_arc(&self, id: &str) -> Option<Arc<Json>> {
		let file = self.chat_file(id).ok()?;
		let kept = self.summaries.try_load(id, &file, || {
			let summary = self.read_chat(id)?.and_then(|record| {
				summarize_chat(&record).or_else(|| {
					eprintln!("[chat {id}] summary projection failed");
					None
				})
			});
			Ok::<_, String>(Some(summary.map(Arc::new)))
		});
		// Nothing is kept of a failed read, so the next list shows the lesson again.
		kept.unwrap_or_else(|err| {
			eprintln!("[chat {id}] {err}");
			None
		})
		.flatten()
	}

	/// Whether a lesson is in the space, or a lesson file cannot be read as one and so may be. A
	/// space is removed by this answer, so a chats folder that cannot be listed counts too.
	pub fn space_may_hold_chats(&self, space_id: &str) -> bool {
		let unlisted = std::fs::read_dir(&self.dir).is_err_and(|err| err.kind() != std::io::ErrorKind::NotFound);
		unlisted
			|| crate::json_ids_in(&self.dir)
				.iter()
				.filter(|id| ids::is_file_id(id) && !is_old_talk(id))
				.any(|id| self.chat_summary_arc(id).is_none_or(|summary| summary["spaceId"].as_str() == Some(space_id)))
	}

	/// Runs `change` on the saved record under the lesson's lock and saves the result.
	fn update(&self, id: &str, change: impl FnOnce(&mut Json)) -> Result<Json, String> {
		let _guard = self.locks.lock(LockKey::Chat(id));
		let mut record = self.get_chat(id).ok_or_else(|| format!("Chat not found: {id}"))?;
		change(&mut record);
		self.write_chat(&record)?;
		Ok(record)
	}

	/// Saves the whole message list: the record is the agent's state.
	pub fn save_messages(&self, id: &str, messages: &[Json]) -> Result<(), String> {
		self.update(id, |record| {
			set_field(record, "messages", messages.to_vec());
			set_field(record, "updatedAt", time::iso_now());
		})
		.map(drop)
	}

	/// Saves the message list after a change that is not work in the lesson, so `updatedAt` stays
	/// put: an answer the learner gave outside it, or godspeed's own summary of its earlier part.
	pub fn save_messages_quietly(&self, id: &str, messages: &[Json]) -> Result<(), String> {
		self.update(id, |record| set_field(record, "messages", messages.to_vec())).map(drop)
	}

	/// Saves the session plan tree. Like a rename it is not conversation activity, so the
	/// sidebar order stays put.
	pub fn save_tree(&self, id: &str, tree: &Json) -> Result<(), String> {
		self.update(id, |record| set_field(record, "tree", tree.clone())).map(drop)
	}

	/// A chat from the teacher's terminal in an older build, carried over as a chat: named
	/// `title`, last used `at`, with `fields` (`agentSession`, `terminalChat`) set on it.
	pub fn import_talk_chat(&self, title: &str, at: &str, fields: &Json) -> Result<Json, String> {
		let mut record = new_chat_record(ids::timed("chat"), title, at);
		record.insert("kind", ChatKind::Chat.name());
		for (key, value) in fields.as_obj().into_iter().flatten() {
			record.insert(key.as_str(), value.clone());
		}
		self.write_new(record)
	}

	/// Puts `words`, said in the teacher's terminal before the chat came to godspeed, before its
	/// messages, in place of the `copied` ones an older reading put there, and saves the agent
	/// `session` that goes on with it. `terminalRead` says which reading looked for the words, so
	/// each looks once. Quiet like a plan save.
	pub fn save_terminal_words(&self, id: &str, words: Vec<Json>, copied: Range<usize>, session: Json) -> Result<(), String> {
		self.update(id, |record| {
			let mut messages = record["messages"].items().to_vec();
			messages.splice(copied, words);
			set_field(record, "messages", messages);
			set_field(record, "agentSession", session);
			set_field(record, "terminalRead", TERMINAL_READING);
		})
		.map(drop)
	}

	/// Sets the chat's model, which its next reply runs on. Quiet like a plan save.
	pub fn set_chat_model(&self, id: &str, model: &str, agent: FolderAgent) -> Result<(), String> {
		self.update(id, |record| apply_chat_pick(record, "model", model, "effort", agent)).map(drop)
	}

	/// A chat's own reasoning effort pick, made on `agent`.
	pub fn set_chat_effort(&self, id: &str, effort: &str, agent: FolderAgent) -> Result<(), String> {
		self.update(id, |record| apply_chat_pick(record, "effort", effort, "model", agent)).map(drop)
	}

	/// Saves which agent session holds the lesson (`{agent, id, promptHash, seen}`, null for none).
	/// Quiet like a plan save.
	pub fn set_agent_session(&self, id: &str, session: &Json) -> Result<(), String> {
		self.update(id, |record| set_field(record, "agentSession", session.clone())).map(drop)
	}

	/// Stamps whether a vault was picked when the lesson began, so its tool list never changes.
	/// Quiet like a plan save.
	pub fn set_vault_picked(&self, id: &str, picked: bool) -> Result<(), String> {
		self.update(id, |record| set_field(record, "vaultPicked", picked)).map(drop)
	}

	/// Adds one entry to the turn log, once per turn id: a replayed persist appends nothing new,
	/// while continuation turns that share a response message each keep their usage.
	pub fn append_turn_usage(&self, id: &str, entry: &Json) -> Result<(), String> {
		self.update(id, |record| {
			let mut turns = record["turns"].as_arr().cloned().unwrap_or_default();
			if !turns.iter().any(|turn| turn.get("id") == entry.get("id")) {
				turns.push(entry.clone());
			}
			set_field(record, "turns", turns);
		})
		.map(drop)
	}

	/// Renames a chat. Not conversation activity: `updatedAt` stays put. A blank title becomes
	/// "Untitled lesson".
	pub fn rename_chat(&self, id: &str, title: &str) -> Result<Json, String> {
		let record = self.update(id, |record| set_field(record, "title", clean_chat_title(title)))?;
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(record)
	}

	/// Deletes the record, then its folder. False when the id is unknown. On an error the record and
	/// its folder are whole. The lesson's graph traces and jobs are the route's job.
	pub fn delete_chat(&self, id: &str) -> Result<bool, String> {
		let _guard = self.locks.lock(LockKey::Chat(id));
		if is_old_talk(id) {
			return Ok(false);
		}
		let (Ok(file), Ok(dir)) = (self.chat_file(id), self.chat_dir(id)) else { return Ok(false) };
		match self.summaries.invalidate_after(id, || std::fs::remove_file(&file)) {
			Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
			Err(err) => return Err(fsx::node_error_message(&err, "unlink", &file)),
			Ok(()) => {}
		}
		// The chat is gone with its record, so what can't be removed now is only a leftover.
		fsx::remove_leftover_temps(&file);
		fsx::remove_leftover(&dir);
		// Announced only for a real removal.
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(true)
	}

	/// The lesson's folder for files the learner sent, made when missing: its agent session may read
	/// there from the first turn, before any file comes.
	pub fn attachments_dir(&self, id: &str) -> Result<PathBuf, String> {
		let dir = self.chat_dir(id)?;
		std::fs::create_dir_all(&dir).map_err(|err| fsx::node_error_message(&err, "mkdir", &dir))?;
		Ok(dir)
	}

	/// Saves a file the learner sent into the lesson's folder and returns where it landed.
	pub fn save_attachment(&self, id: &str, file_name: &str, data: &[u8]) -> Result<PathBuf, String> {
		if file_name.contains('/') {
			return Err(format!("Invalid attachment name: {file_name}"));
		}
		if is_old_talk(id) {
			return Err(TALK_KEPT.to_owned());
		}
		let file = self.chat_dir(id)?.join(file_name);
		let _guard = self.locks.lock(LockKey::Chat(id));
		fsx::write_atomic(&file, data, None).map_err(|err| fsx::node_error_message(&err, "open", &file))?;
		Ok(file)
	}

	/// Sets or clears the lesson's space, and the `fields` that change with it, in one save: a
	/// save cut short never leaves the lesson in one space with what belongs to another. Quiet
	/// like a rename (`updatedAt` stays put unless it is among `fields`), but it changes which list
	/// the lesson shows in, so it announces `chats-changed`.
	pub fn set_chat_space(&self, id: &str, space_id: Option<&str>, fields: &[(&str, Json)]) -> Result<Json, String> {
		let record = self.update(id, |record| {
			match space_id.filter(|c| !c.is_empty()) {
				Some(space_id) => set_field(record, "spaceId", space_id),
				None => {
					if let Some(o) = record.as_obj_mut() {
						o.remove("spaceId");
					}
				}
			}
			for (key, value) in fields {
				set_field(record, key, value.clone());
			}
		})?;
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(record)
	}

	/// Makes the chat one that works in `folder`, and returns it. Refused, with nothing written,
	/// when it works in a folder already. Quiet like a rename, but the chat lists show the folder,
	/// so it announces `chats-changed`.
	pub fn set_chat_folder(&self, id: &str, folder: &str) -> Result<Json, FolderRefused> {
		let guard = self.locks.lock(LockKey::Chat(id));
		let mut record = self.get_chat(id).ok_or(FolderRefused::Gone)?;
		if record["folder"].as_str().is_some_and(|had| !had.is_empty()) {
			return Err(FolderRefused::Taken);
		}
		set_field(&mut record, "folder", folder);
		self.write_chat(&record).map_err(FolderRefused::NotSaved)?;
		drop(guard);
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(record)
	}

	/// Ties the lesson to a deadline of its space, so that deadline's Study key goes on with it.
	/// Quiet like a rename, but the pages that list a deadline's lessons reload.
	pub fn set_chat_deadline(&self, id: &str, deadline_id: &str) -> Result<Json, String> {
		let record = self.update(id, |record| set_field(record, "deadlineId", deadline_id))?;
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(record)
	}
}

/// Why a chat did not take a folder.
#[derive(Debug, PartialEq, Eq)]
pub enum FolderRefused {
	/// It works in a folder already.
	Taken,
	/// No such chat.
	Gone,
	/// Its file could not be written, for this reason.
	NotSaved(String),
}

/// The record in a chat file's text, upgraded to this build's shape. None, with the reason logged,
/// for one this build cannot use.
fn usable_record(id: &str, raw: &str) -> Option<Json> {
	let Ok(mut parsed) = parse(raw) else {
		eprintln!("[chat {id}] record is not valid JSON; skipping it");
		return None;
	};
	let shaped = parsed["id"].as_str().is_some() && parsed["updatedAt"].as_str().is_some() && parsed["messages"].as_arr().is_some();
	if !shaped {
		eprintln!("[chat {id}] record has the wrong shape; skipping it");
		return None;
	}
	if let Some(version) = parsed["version"].as_f64().filter(|v| *v > CURRENT_CHAT_VERSION as f64) {
		eprintln!("[chat {id}] record stamped with schema version {} > {CURRENT_CHAT_VERSION}: this app build is older; refusing to read it", js_number(version));
		return None;
	}
	upgrade_chat(&mut parsed);
	Some(parsed)
}

fn set_field(record: &mut Json, key: &str, value: impl Into<Json>) {
	if let Some(o) = record.as_obj_mut() {
		o.insert(key, value);
	}
}

// v2 to v3 changes no field: the stamp alone closes these lessons to older builds, which would send
// the new UI-only markers (Keep going) to the agent as empty messages.

#[cfg(test)]
#[path = "chats_tests.rs"]
mod tests;
