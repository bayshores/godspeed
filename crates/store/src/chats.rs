//! One `<id>.json` per lesson in data/chats, with an
//! `<id>/` folder beside it for the files the learner sent.
//!
//! Only create, rename, delete and the space change announce `chats-changed`: those change the
//! list's shape. The content writers stay silent, because every list-visible change they cause
//! is already announced by turn-started and turn-settled.
//!
//! The archived Talk chat an older build kept (`chat_talk.json` and its folder) is the learner's:
//! it is only read here, never written, made, listed or deleted.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::events::{EventKind, Events};
use gs_base::locks::{LockKey, Locks};
use gs_base::{fsx, ids, text, time};
use gs_core::contracts::chat::{CURRENT_CHAT_VERSION, ChatKind, TALK_CHAT_ID};
use gs_core::graph::ports::ChatListing;
use gs_core::messages::lesson_markers::is_ui_only;
use gs_core::records::newer_first;
use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, is_cut_reply, question_ignorable, summary_folds_throw};
use gs_core::messages::phases::{first_phase, phase_at3_lh};
use gs_core::messages::role::{Role, is_custom};
use gs_core::session::plan::has_plan;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj, js_number, json, parse};
use parking_lot::Mutex;

use crate::app_file::write_stamped;

const UNTITLED: &str = "Untitled lesson";

/// What a write to the old Talk chat answers.
const TALK_KEPT: &str = "The Talk chat is kept as it was and can't be changed";

/// The old Talk chat, by its id.
fn is_old_talk(id: &str) -> bool {
	id == TALK_CHAT_ID
}

/// A summary kept while its record file's version (modified time and size) is unchanged, so a
/// lesson list refresh does not parse every lesson again. None is a record that is not a lesson.
type CachedSummary = (String, Option<Arc<Json>>);

pub struct ChatStore {
	dir: PathBuf,
	events: Events,
	locks: Locks,
	summaries: Mutex<HashMap<String, CachedSummary>>,
}

impl ChatStore {
	pub fn new(paths: &Paths, events: &Events, locks: &Locks) -> ChatStore {
		ChatStore { dir: paths.chats.clone(), events: events.clone(), locks: locks.clone(), summaries: Mutex::new(HashMap::new()) }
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
		self.create(title, [("kind", kind), ("spaceId", space_id), ("deadlineId", deadline_id)], file_ids)
	}

	/// Starts a chat whose agent works in `folder`, a folder of the learner's own, which the
	/// record keeps.
	pub fn create_folder_chat(&self, title: &str, kind: &str, space_id: Option<&str>, folder: &str) -> Result<Json, String> {
		self.create(title, [("kind", Some(kind)), ("spaceId", space_id), ("folder", Some(folder))], &[])
	}

	fn create(&self, title: &str, fields: [(&str, Option<&str>); 3], file_ids: &[String]) -> Result<Json, String> {
		let title = text::trim(title);
		let mut record = new_record(if title.is_empty() { UNTITLED } else { title }, &time::iso_now());
		for (key, value) in fields {
			if let Some(value) = value.filter(|v| !v.is_empty()) {
				record.insert(key, value);
			}
		}
		if !file_ids.is_empty() {
			record.insert("fileIds", file_ids.iter().map(String::as_str).map(Json::from).collect::<Vec<_>>());
		}
		self.write_new(record)
	}

	/// Saves a record made by `new_record`, tells the lesson list, and returns it as it landed on disk.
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
		self.summaries.lock().remove(id);
		let file = self.chat_file(id)?;
		write_stamped(&file, record, CURRENT_CHAT_VERSION)
	}

	/// The record, or None when it is missing, unreadable, malformed, or stamped by a newer build
	/// (a read-modify-write store must not rewrite what it does not understand).
	pub fn get_chat(&self, id: &str) -> Option<Json> {
		let raw = fsx::read_text(&self.chat_file(id).ok()?).ok()?;
		let parsed = match parse(&raw) {
			Ok(parsed) => parsed,
			Err(_) => {
				eprintln!("[chat {id}] record is not valid JSON; skipping it");
				return None;
			}
		};
		let shaped = parsed["id"].as_str().is_some() && parsed["updatedAt"].as_str().is_some() && parsed["messages"].as_arr().is_some();
		if !shaped {
			eprintln!("[chat {id}] record has the wrong shape; skipping it");
			return None;
		}
		if let Some(version) = parsed["version"].as_f64().filter(|v| *v > CURRENT_CHAT_VERSION as f64) {
			eprintln!("[chat {id}] record stamped with schema version {} > {CURRENT_CHAT_VERSION} — this app build is older; refusing to read it", js_number(version));
			return None;
		}
		let mut parsed = parsed;
		upgrade_to_v2(&mut parsed);
		Some(parsed)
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
		self.summaries.lock().retain(|cached, _| present.contains(cached));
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
		let version = self.chat_version(id)?;
		if let Some((cached, summary)) = self.summaries.lock().get(id)
			&& *cached == version
		{
			return summary.clone();
		}
		let summary = self.get_chat(id).as_ref().and_then(|record| summarize(id, record)).map(Arc::new);
		self.summaries.lock().insert(id.to_owned(), (version, summary.clone()));
		summary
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

	/// Saves the session plan tree. Like a rename it is not conversation activity, so the
	/// sidebar order stays put.
	pub fn save_tree(&self, id: &str, tree: &Json) -> Result<(), String> {
		self.update(id, |record| set_field(record, "tree", tree.clone())).map(drop)
	}

	/// A chat from the teacher's terminal in an older build, carried over as a chat: named
	/// `title`, last used `at`, with `fields` (`agentSession`, `terminalChat`) set on it.
	pub fn import_talk_chat(&self, title: &str, at: &str, fields: &Json) -> Result<Json, String> {
		let mut record = new_record(title, at);
		record.insert("kind", ChatKind::Chat.name());
		for (key, value) in fields.as_obj().into_iter().flatten() {
			record.insert(key.as_str(), value.clone());
		}
		self.write_new(record)
	}

	/// Sets the chat's model, which its next reply runs on. Quiet like a plan save.
	pub fn set_chat_model(&self, id: &str, model: &str, agent: FolderAgent) -> Result<(), String> {
		self.set_chat_pick(id, ("model", model), "effort", agent)
	}

	/// A chat's own reasoning effort pick, made on `agent`.
	pub fn set_chat_effort(&self, id: &str, effort: &str, agent: FolderAgent) -> Result<(), String> {
		self.set_chat_pick(id, ("effort", effort), "model", agent)
	}

	/// Saves one of a chat's own picks and the agent it was made on. The `other` pick goes
	/// when it was made on another agent, whose models and levels differ.
	fn set_chat_pick(&self, id: &str, (field, value): (&str, &str), other: &str, agent: FolderAgent) -> Result<(), String> {
		self.update(id, |record| {
			let elsewhere = picked_on(record).is_some_and(|on| on != agent.name());
			if let Some(fields) = record.as_obj_mut() {
				if elsewhere {
					fields.remove(other);
				}
				fields.insert(field, value);
				fields.insert(PICKED_ON, agent.name());
			}
		})
		.map(drop)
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
		self.update(id, |record| append_once(record, "turns", entry, "id")).map(drop)
	}

	/// Adds one entry to the extraction log, once per start time, so an aborted run that reaches
	/// the append twice does not double-count its spend.
	pub fn append_extraction_usage(&self, id: &str, entry: &Json) -> Result<(), String> {
		self.update(id, |record| append_once(record, "extractions", entry, "startedAt")).map(drop)
	}

	/// Renames a chat. Not conversation activity: `updatedAt` stays put. A blank title becomes
	/// "Untitled lesson".
	pub fn rename_chat(&self, id: &str, title: &str) -> Result<Json, String> {
		let title = text::trim(title);
		let record = self.update(id, |record| {
			set_field(record, "title", if title.is_empty() { UNTITLED } else { title });
		})?;
		self.events.emit(EventKind::ChatsChanged, json!({}));
		Ok(record)
	}

	/// Deletes the record and its folder. False when the id is unknown. The lesson's graph traces
	/// and jobs are the route's job.
	pub fn delete_chat(&self, id: &str) -> bool {
		let _guard = self.locks.lock(LockKey::Chat(id));
		if is_old_talk(id) {
			return false;
		}
		self.summaries.lock().remove(id);
		let (Ok(file), Ok(dir)) = (self.chat_file(id), self.chat_dir(id)) else { return false };
		if std::fs::remove_file(&file).is_err() {
			return false;
		}
		fsx::remove_leftover_temps(&file);
		// Like rmSync(dir, { recursive, force }): a missing folder is fine, and a file or link in
		// its place goes too.
		let removed = match std::fs::symlink_metadata(&dir) {
			Err(err) => err.kind() == std::io::ErrorKind::NotFound,
			Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&dir).is_ok(),
			Ok(_) => std::fs::remove_file(&dir).is_ok(),
		};
		if !removed {
			return false;
		}
		// Announced only for a real removal.
		self.events.emit(EventKind::ChatsChanged, json!({}));
		true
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

	/// Sets or clears the lesson's space. Quiet like a rename (`updatedAt` stays put), but it
	/// changes which list the lesson shows in, so it announces `chats-changed`.
	pub fn set_chat_space(&self, id: &str, space_id: Option<&str>) -> Result<Json, String> {
		let record = self.update(id, |record| match space_id.filter(|c| !c.is_empty()) {
			Some(space_id) => set_field(record, "spaceId", space_id),
			None => {
				if let Some(o) = record.as_obj_mut() {
					o.remove("spaceId");
				}
			}
		})?;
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

/// The record's list summary: everything but the bulky parts, with the kind normalized and what
/// the session picker shows folded from the messages.
/// Liveness is not here; the route adds it. None for a record whose messages the folds cannot
/// read (Node's folds throw there, and the lesson stays out of the list rather than blanking it).
fn summarize(id: &str, record: &Json) -> Option<Json> {
	let messages = record["messages"].items();
	let start = first_phase(record["kind"].as_str());
	if summary_folds_throw(messages, start) {
		eprintln!("[chat {id}] summary projection failed");
		return None;
	}
	let mut summary: Obj = record.as_obj()?.iter().filter(|(key, _)| !matches!(key.as_str(), "messages" | "tree" | "turns" | "extractions")).map(|(key, value)| (key.clone(), value.clone())).collect();
	if summary.get("kind").is_none_or(Json::is_null) {
		summary.insert("kind", ChatKind::Teach.name());
	}
	let answered = messages
		.iter()
		.rev()
		.find(|m| !is_ui_only(m["customType"].as_str()))
		.is_some_and(|m| Role::Assistant.is(m) && !is_cut_reply(m));
	let has_plan = has_plan(record) || has_study_context(record) || record["deadlineId"].as_str().is_some_and(|s| !s.is_empty());
	summary.insert("messageCount", messages.len());
	summary.insert("phase", phase_at3_lh(messages, start).as_str());
	summary.insert("pendingQuestion", dangling_question_of(messages).is_some() && !question_ignorable(record));
	summary.insert("pendingProblem", active_problem_of(messages).is_some());
	summary.insert("answered", answered);
	summary.insert("hasPlan", has_plan);
	Some(Json::Obj(summary))
}

/// Whether `record` carries a `study-context` card (written by structured Study, Files, and
/// deadline lesson flows, and absent from plain chats).
fn has_study_context(record: &Json) -> bool {
	record["messages"].items().iter().any(|m| is_custom(m, "study-context"))
}

/// Sets `key` on a record, keeping its place when it already has one.
/// A chat with no messages yet, made at `at`.
fn new_record(title: &str, at: &str) -> Obj {
	let mut record = Obj::new();
	record.insert("id", ids::timed("chat"));
	record.insert("title", title);
	record.insert("createdAt", at);
	record.insert("updatedAt", at);
	record.insert("messages", Json::Arr(vec![]));
	record
}

const PICKED_ON: &str = "pickedOn";

/// The agent a talk chat's own model and effort picks were made on: `pickedOn`, or for a chat
/// saved before that field, the agent its session is on. None: they hold on either agent.
pub fn picked_on(record: &Json) -> Option<&str> {
	record[PICKED_ON].as_str().or_else(|| record["agentSession"]["agent"].as_str()).or_else(|| record["agent"].as_str())
}

fn set_field(record: &mut Json, key: &str, value: impl Into<Json>) {
	if let Some(o) = record.as_obj_mut() {
		o.insert(key, value);
	}
}

/// Appends `entry` to the record's `log` unless an entry with the same `by` field is already there.
fn append_once(record: &mut Json, log: &str, entry: &Json, by: &str) {
	let mut entries = record[log].as_arr().cloned().unwrap_or_default();
	if !entries.iter().any(|e| e.get(by) == entry.get(by)) {
		entries.push(entry.clone());
	}
	set_field(record, log, entries);
}

impl ChatListing for ChatStore {
	fn list_chats(&self) -> Vec<Json> {
		ChatStore::list_chats(self)
	}
}

/// `o[to] = o[from]; delete o[from]` when `from` is there.
fn rename(o: &mut Obj, from: &str, to: &str) {
	if let Some(value) = o.get(from).cloned() {
		o.insert(to, value);
		o.remove(from);
	}
}

/// v1 to v2: a record from before spaces were called spaces takes the new names. In memory only;
/// the next write saves them.
fn upgrade_to_v2(record: &mut Json) {
	if record["version"].as_f64().is_some_and(|v| v >= 2.0) {
		return;
	}
	let Some(obj) = record.as_obj_mut() else { return };
	rename(obj, "classId", "spaceId");
	let Some(messages) = obj.get_mut("messages").and_then(Json::as_arr_mut) else { return };
	for m in messages.iter_mut().filter_map(Json::as_obj_mut) {
		match m.get("customType").and_then(Json::as_str) {
			Some("class-context") => {
				m.insert("customType", "space-context");
				if let Some(details) = m.get_mut("details").and_then(Json::as_obj_mut) {
					rename(details, "classId", "spaceId");
				}
			}
			Some("app-request") => {
				let deadlines = m.get_mut("details").and_then(Json::as_obj_mut).and_then(|d| d.get_mut("deadlines")).and_then(Json::as_arr_mut);
				for d in deadlines.into_iter().flatten().filter_map(Json::as_obj_mut) {
					rename(d, "className", "spaceName");
				}
			}
			_ => {}
		}
	}
}

// v2 to v3 changes no field: the stamp alone closes these lessons to older builds, which would send
// the new UI-only markers (Keep going) to the agent as empty messages.

#[cfg(test)]
mod tests {
	use super::*;

	/// A store over its own temp folder, removed when the test ends.
	struct Fixture {
		store: ChatStore,
		events: Events,
		root: PathBuf,
	}

	impl Fixture {
		fn new() -> Fixture {
			let root = std::env::temp_dir().join(ids::timed("chats-test"));
			let paths = Paths::new(root.clone(), root.clone(), root.clone(), root.clone());
			let events = Events::new();
			Fixture { store: ChatStore::new(&paths, &events, &Locks::new()), events, root }
		}

		/// Saves a record the way an older build left it.
		fn seed(&self, record: Json) {
			self.store.write_chat(&record).unwrap();
		}

		fn file(&self, id: &str) -> PathBuf {
			self.store.dir.join(format!("{id}.json"))
		}
	}

	impl Drop for Fixture {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.root);
		}
	}

	fn keys(v: &Json) -> Vec<&str> {
		v.as_obj().unwrap().keys().map(String::as_str).collect()
	}

	fn old(id: &str, updated_at: &str) -> Json {
		json!({ "id": id, "title": id, "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": updated_at, "messages": [] })
	}

	#[test]
	fn a_new_lesson_lands_with_tabs_and_a_version_stamp() {
		let fx = Fixture::new();
		let mut changes = fx.events.subscribe();
		let record = fx.store.create_chat("  Limits  ", None, Some("cls_1"), Some(""), &[]).unwrap();
		assert_eq!(keys(&record), ["id", "title", "createdAt", "updatedAt", "messages", "spaceId", "version"]);
		assert_eq!(record["title"], json!("Limits"));
		let id = record["id"].as_str().unwrap();
		assert!(id.starts_with("chat_"));
		let raw = std::fs::read_to_string(fx.file(id)).unwrap();
		assert!(raw.starts_with(&format!("{{\n\t\"id\": \"{id}\",\n\t\"title\": \"Limits\",")));
		assert!(raw.ends_with("\"messages\": [],\n\t\"spaceId\": \"cls_1\",\n\t\"version\": 3\n}"));
		assert_eq!(fx.store.get_chat(id), Some(record));
		assert_eq!(changes.try_recv().unwrap().kind, EventKind::ChatsChanged);
	}

	#[test]
	fn a_record_from_before_spaces_takes_the_new_names_on_read() {
		let fx = Fixture::new();
		std::fs::create_dir_all(&fx.store.dir).unwrap();
		let v1 = r#"{"id":"chat_old","classId":"cls_1","updatedAt":"x","messages":[
			{"role":"custom","customType":"class-context","details":{"classId":"cls_1","n":1}},
			{"role":"custom","customType":"app-request","details":{"deadlines":[{"className":"Algebra","id":"d1"},"odd"]}},
			{"role":"user","content":"class"},
			"not a message"
		]}"#;
		fsx::write_text_atomic(&fx.file("chat_old"), v1).unwrap();
		let read = fx.store.get_chat("chat_old").unwrap();
		assert_eq!(keys(&read), ["id", "updatedAt", "messages", "spaceId"]);
		let m = read["messages"].as_arr().unwrap();
		assert_eq!(gs_json::stringify(&m[0]), r#"{"role":"custom","customType":"space-context","details":{"n":1,"spaceId":"cls_1"}}"#);
		assert_eq!(gs_json::stringify(&m[1]["details"]), r#"{"deadlines":[{"id":"d1","spaceName":"Algebra"},"odd"]}"#);
		assert_eq!(gs_json::stringify(&m[2]), r#"{"role":"user","content":"class"}"#);
		// In memory only: the file keeps its old names until the next write.
		assert_eq!(std::fs::read_to_string(fx.file("chat_old")).unwrap(), v1);
		fx.store.rename_chat("chat_old", "Now").unwrap();
		let saved = std::fs::read_to_string(fx.file("chat_old")).unwrap();
		assert!(saved.contains("\"spaceId\": \"cls_1\"") && saved.contains("space-context") && !saved.contains("classId") && !saved.contains("class-context") && saved.ends_with("\"version\": 3\n}"));

		// A v2 record is read as it is, and its next write stamps 3 with no other change.
		let v2 = r#"{"id":"chat_new","classId":"kept","updatedAt":"x","messages":[{"customType":"class-context"}],"version":2}"#;
		fsx::write_text_atomic(&fx.file("chat_new"), v2).unwrap();
		assert_eq!(gs_json::stringify(&fx.store.get_chat("chat_new").unwrap()), v2.replace('\n', ""));
		fx.store.save_tree("chat_new", &json!({ "nodes": [] })).unwrap();
		let saved = fx.store.get_chat("chat_new").unwrap();
		assert_eq!(gs_json::stringify(&saved), r#"{"id":"chat_new","classId":"kept","updatedAt":"x","messages":[{"customType":"class-context"}],"version":3,"tree":{"nodes":[]}}"#);
	}

	#[test]
	fn blank_titles_get_a_name() {
		let fx = Fixture::new();
		let lesson = fx.store.create_chat(" ", None, None, None, &[]).unwrap();
		assert_eq!(lesson["title"], json!("Untitled lesson"));
		let id = lesson["id"].as_str().unwrap();
		assert_eq!(fx.store.rename_chat(id, "  ").unwrap()["title"], json!("Untitled lesson"));
	}

	#[test]
	fn the_old_talk_chat_is_only_read() {
		let fx = Fixture::new();
		let text = r#"{"id":"chat_talk","title":"Talk","createdAt":"x","updatedAt":"2026-02-01T00:00:00.000Z","kind":"talk","messages":[{"role":"user","content":"hi"}]}"#;
		fsx::write_text_atomic(&fx.file("chat_talk"), text).unwrap();
		fsx::write_atomic(&fx.store.dir.join("chat_talk/0123456789ab-Notes.pdf"), b"%PDF-1.4 made up", None).unwrap();
		assert_eq!(fx.store.get_chat("chat_talk").unwrap()["messages"].as_arr().map(Vec::len), Some(1));
		assert!(fx.store.list_chats().is_empty(), "not a lesson");
		let kept = Err(TALK_KEPT.to_owned());
		assert_eq!(fx.store.save_messages("chat_talk", &[]), kept);
		assert_eq!(fx.store.save_tree("chat_talk", &json!({})), kept);
		assert_eq!(fx.store.append_turn_usage("chat_talk", &json!({ "id": "t" })), kept);
		assert_eq!(fx.store.append_extraction_usage("chat_talk", &json!({ "startedAt": 1 })), kept);
		assert_eq!(fx.store.rename_chat("chat_talk", "Mine").map(drop), kept);
		assert_eq!(fx.store.set_chat_space("chat_talk", Some("sp_1")).map(drop), kept);
		assert_eq!(fx.store.save_attachment("chat_talk", "x.pdf", b"%PDF").map(drop), kept);
		assert!(!fx.store.delete_chat("chat_talk"));
		assert_eq!(std::fs::read_to_string(fx.file("chat_talk")).unwrap(), text);
		assert_eq!(std::fs::read_dir(fx.store.dir.join("chat_talk")).unwrap().count(), 1);
		assert_eq!(std::fs::read(fx.store.dir.join("chat_talk/0123456789ab-Notes.pdf")).unwrap(), b"%PDF-1.4 made up");
	}

	#[test]
	fn legacy_talk_chats_are_included_in_chat_lists_and_space_lists() {
		let fx = Fixture::new();
		let talk = fx.store.create_chat("What is due this week?", Some("talk"), Some("sp_1"), None, &[]).unwrap();
		let id = talk["id"].as_str().unwrap();
		assert_eq!(talk["kind"], json!("talk"));
		fx.store.save_messages(id, &[json!({ "role": "user", "content": "What is due this week?" })]).unwrap();
		assert_eq!(fx.store.get_chat(id).unwrap()["messages"].as_arr().map(Vec::len), Some(1));
		assert_eq!(fx.store.list_chats().len(), 1);
		assert_eq!(fx.store.list_space_chats("sp_1").len(), 1);
		assert_eq!(fx.store.list_space_chats("sp_1")[0]["id"], json!(id));
		assert!(fx.store.delete_chat(id));
	}

	#[test]
	fn summary_tracks_ignorable_questions_and_plan_presence() {
		let fx = Fixture::new();
		let chat = fx.store.create_chat("Bayes", Some(ChatKind::Chat.name()), Some("sp_1"), None, &[]).unwrap();
		let id = chat["id"].as_str().unwrap();
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "?" } }] });

		// Plain chat with a dangling quiz: ignorable, so pendingQuestion is false and hasPlan is false.
		fx.store.save_messages(id, std::slice::from_ref(&quiz)).unwrap();
		let s = fx.store.chat_summary(id).unwrap();
		assert_eq!((s["pendingQuestion"].as_bool(), s["hasPlan"].as_bool()), (Some(false), Some(false)));

		// Adding a plan tree makes the quiz non-ignorable and sets hasPlan true.
		fx.store.save_tree(id, &json!({ "nodes": [{ "id": "n1", "title": "Bayes" }], "edges": [] })).unwrap();
		let s = fx.store.chat_summary(id).unwrap();
		assert_eq!((s["pendingQuestion"].as_bool(), s["hasPlan"].as_bool()), (Some(true), Some(true)));

		// Succeeded plan_init also sets hasPlan true even with an empty tree field.
		let by_init = fx.store.create_chat("Limits", Some(ChatKind::Chat.name()), Some(""), None, &[]).unwrap();
		assert!(by_init["spaceId"].is_null(), "an empty id is No space");
		let init_id = by_init["id"].as_str().unwrap();
		fx.store
			.save_messages(
				init_id,
				&[json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": true } })],
			)
			.unwrap();
		assert_eq!(fx.store.chat_summary(init_id).unwrap()["hasPlan"], json!(true));
	}

	#[test]
	fn summary_marks_structured_lessons_with_has_plan_from_turn_one() {
		let fx = Fixture::new();
		// A plain chat with only a space-context card stays hasPlan: false.
		let plain = fx.store.create_chat("Quick question", Some(ChatKind::Chat.name()), Some("sp_1"), None, &[]).unwrap();
		let plain_id = plain["id"].as_str().unwrap();
		fx.store
			.save_messages(
				plain_id,
				&[
					json!({ "role": "custom", "customType": "space-context", "content": "[Space]", "display": false }),
					json!({ "role": "user", "content": "What is due?" }),
				],
			)
			.unwrap();
		assert_eq!(fx.store.chat_summary(plain_id).unwrap()["hasPlan"], json!(false));

		// A topicless Study lesson carries study-context before plan_init runs and has hasPlan: true.
		let topicless = fx.store.create_chat("Sets", Some(ChatKind::Chat.name()), Some("sp_1"), None, &[]).unwrap();
		let topicless_id = topicless["id"].as_str().unwrap();
		fx.store
			.save_messages(
				topicless_id,
				&[json!({
					"role": "custom",
					"customType": "study-context",
					"content": gs_core::study::study::no_topics_text("Sets", &[]),
					"display": false
				})],
			)
			.unwrap();
		assert_eq!(fx.store.chat_summary(topicless_id).unwrap()["hasPlan"], json!(true));

		// A deadline-linked Study lesson has hasPlan: true even with no messages yet.
		let deadline = fx.store.create_chat("Midterm", Some(ChatKind::Chat.name()), Some("sp_1"), Some("ddl_1"), &[]).unwrap();
		let deadline_id = deadline["id"].as_str().unwrap();
		assert_eq!(fx.store.chat_summary(deadline_id).unwrap()["hasPlan"], json!(true));
	}

	#[test]
	fn a_chat_is_answered_when_its_newest_non_ui_only_message_is_a_whole_reply() {
		let fx = Fixture::new();
		let chat = fx.store.create_chat("What is due?", Some(ChatKind::Chat.name()), None, None, &[]).unwrap();
		let id = chat["id"].as_str().unwrap();
		let answered = || fx.store.list_chats()[0]["answered"].clone();
		let asked = json!({ "role": "user", "content": "What is due?" });
		fx.store.save_messages(id, std::slice::from_ref(&asked)).unwrap();
		assert_eq!(answered(), json!(false), "nothing is answered yet");
		for (stop, whole) in [("stop", true), ("aborted", false), ("error", false), ("toolUse", true)] {
			fx.store.save_messages(id, &[asked.clone(), json!({ "role": "assistant", "content": [], "stopReason": stop })]).unwrap();
			assert_eq!(answered(), json!(whole), "{stop}");
		}
		// Trailing UI-only markers (such as review) do not clear answered.
		fx.store
			.save_messages(
				id,
				&[
					asked,
					json!({ "role": "assistant", "content": [], "stopReason": "stop" }),
					json!({ "role": "custom", "customType": "review", "content": "", "details": {} }),
				],
			)
			.unwrap();
		assert_eq!(answered(), json!(true));
	}

	#[test]
	fn unusable_records_read_as_missing() {
		let fx = Fixture::new();
		std::fs::create_dir_all(&fx.store.dir).unwrap();
		let put = |id: &str, text: &str| fsx::write_text_atomic(&fx.file(id), text).unwrap();
		let plain = r#"{"id":"plain","updatedAt":"x","messages":[],"version":1}"#;
		put("broken", "{ nope");
		put("shapeless", r#"{"id":"shapeless","messages":[]}"#);
		put("future", r#"{"id":"future","updatedAt":"x","messages":[],"version":4}"#);
		put("plain", plain);
		for id in ["broken", "shapeless", "future", "missing", "../escape", ""] {
			assert!(fx.store.get_chat(id).is_none(), "{id}");
		}
		assert!(fx.store.get_chat("plain").is_some());
		assert_eq!(fx.store.chat_version("../escape"), None);
		assert!(fx.store.chat_version("plain").unwrap().ends_with(&format!(":{}", plain.len())));
	}

	#[test]
	fn writers_keep_updated_at_where_the_typescript_does() {
		let fx = Fixture::new();
		fx.seed(old("chat_a", "2026-01-02T00:00:00.000Z"));
		fx.store.rename_chat("chat_a", "New").unwrap();
		fx.store.set_chat_space("chat_a", Some("cls_1")).unwrap();
		fx.store.set_chat_deadline("chat_a", "ddl_1").unwrap();
		fx.store.save_tree("chat_a", &json!({ "nodes": [] })).unwrap();
		fx.store.append_turn_usage("chat_a", &json!({ "id": "t1", "tokens": 1 })).unwrap();
		fx.store.append_turn_usage("chat_a", &json!({ "id": "t1", "tokens": 2 })).unwrap();
		fx.store.append_turn_usage("chat_a", &json!({ "id": "t2" })).unwrap();
		fx.store.append_extraction_usage("chat_a", &json!({ "startedAt": "s" })).unwrap();
		fx.store.append_extraction_usage("chat_a", &json!({ "startedAt": "s" })).unwrap();
		let record = fx.store.get_chat("chat_a").unwrap();
		assert_eq!(record["updatedAt"], json!("2026-01-02T00:00:00.000Z"));
		assert_eq!((record["title"].as_str(), record["spaceId"].as_str()), (Some("New"), Some("cls_1")));
		assert_eq!(record["turns"], json!([{ "id": "t1", "tokens": 1 }, { "id": "t2" }]));
		assert_eq!(record["extractions"], json!([{ "startedAt": "s" }]));
		assert_eq!(record["deadlineId"], json!("ddl_1"));
		assert_eq!(keys(&record), ["id", "title", "createdAt", "updatedAt", "messages", "version", "spaceId", "deadlineId", "tree", "turns", "extractions"]);
		let cleared = fx.store.set_chat_space("chat_a", None).unwrap();
		assert!(cleared.get("spaceId").is_none());
		fx.store.save_messages("chat_a", &[json!({ "role": "user", "content": "hi" })]).unwrap();
		let saved = fx.store.get_chat("chat_a").unwrap();
		assert_ne!(saved["updatedAt"], json!("2026-01-02T00:00:00.000Z"));
		assert_eq!(saved["messages"].as_arr().unwrap().len(), 1);
		assert_eq!(fx.store.save_messages("chat_none", &[]), Err("Chat not found: chat_none".to_owned()));
		assert_eq!(fx.store.rename_chat("../x", "t").unwrap_err(), "Chat not found: ../x");
	}

	#[test]
	fn the_list_is_newest_first_with_summaries_that_follow_writes() {
		let fx = Fixture::new();
		fx.seed(old("chat_a", "2026-01-01T00:00:00.000Z"));
		let mut newer = old("chat_b", "2026-01-03T00:00:00.000Z");
		set_field(&mut newer, "turns", vec![json!({ "id": "t" })]);
		set_field(&mut newer, "messages", vec![json!({ "role": "user", "content": "hi" })]);
		fx.seed(newer);
		fsx::write_text_atomic(&fx.file("chat_talk"), r#"{"id":"chat_talk","title":"Talk","createdAt":"x","updatedAt":"2026-02-01T00:00:00.000Z","kind":"talk","messages":[]}"#).unwrap();
		fsx::write_text_atomic(&fx.file("not valid"), "x").unwrap();
		let list = fx.store.list_chats();
		assert_eq!(list.iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), ["chat_b", "chat_a"]);
		let tail = ["messageCount", "phase", "pendingQuestion", "pendingProblem", "answered", "hasPlan"];
		assert_eq!(keys(&list[1]), ["id", "title", "createdAt", "updatedAt", "version", "kind"].into_iter().chain(tail).collect::<Vec<_>>());
		assert_eq!(keys(&list[0]), ["id", "title", "createdAt", "updatedAt", "version", "kind"].into_iter().chain(tail).collect::<Vec<_>>());
		assert_eq!((list[0]["kind"].as_str(), list[0]["messageCount"].as_i64(), list[0]["pendingQuestion"].as_bool(), list[0]["pendingProblem"].as_bool()), (Some("teach"), Some(1), Some(false), Some(false)));
		fx.store.rename_chat("chat_a", "Renamed").unwrap();
		assert_eq!(fx.store.list_chats()[1]["title"], json!("Renamed"));
		assert!(fx.store.delete_chat("chat_a"));
		assert_eq!(fx.store.list_chats().len(), 1);
	}

	#[test]
	fn lone_surrogates_survive_a_read_and_a_write() {
		let fx = Fixture::new();
		std::fs::create_dir_all(&fx.store.dir).unwrap();
		let text = r#"{"id":"chat_s","title":"\ud800x","createdAt":"x","updatedAt":"y","messages":[{"role":"user","content":"\udfff"}]}"#;
		fsx::write_text_atomic(&fx.file("chat_s"), text).unwrap();
		fx.store.save_tree("chat_s", &json!({})).unwrap();
		let raw = std::fs::read_to_string(fx.file("chat_s")).unwrap();
		assert!(raw.contains(r#""title": "\ud800x""#) && raw.contains(r#""content": "\udfff""#), "{raw}");
	}

	#[test]
	fn lessons_whose_messages_break_the_folds_stay_out_of_the_list() {
		let fx = Fixture::new();
		let with = |id: &str, messages: Json| {
			let mut record = old(id, "2026-01-01T00:00:00.000Z");
			set_field(&mut record, "messages", messages);
			fx.seed(record);
		};
		with("chat_null", json!([null]));
		with("chat_bare", json!([{ "role": "assistant" }]));
		with("chat_odd", json!(["str", 5]));
		assert_eq!(fx.store.list_chats().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), ["chat_odd"]);
		assert!(fx.store.get_chat("chat_null").is_some());
	}

	#[test]
	fn delete_removes_the_record_and_its_folder_once() {
		let fx = Fixture::new();
		let id = fx.store.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let file = fx.store.save_attachment(&id, "a.png", b"png").unwrap();
		assert_eq!(std::fs::read(&file).unwrap(), b"png");
		assert_eq!(fx.store.save_attachment(&id, "dir/a.png", b"x").unwrap_err(), "Invalid attachment name: dir/a.png");
		assert_eq!(fx.store.save_attachment("../x", "a.png", b"x").unwrap_err(), "Invalid chat id: ../x");
		let mut changes = fx.events.subscribe();
		assert!(fx.store.delete_chat(&id));
		assert_eq!(changes.try_recv().unwrap().kind, EventKind::ChatsChanged);
		assert!(!fx.file(&id).exists() && !file.exists());
		assert!(!fx.store.delete_chat(&id) && !fx.store.delete_chat("../x"));
		assert!(changes.try_recv().is_err());
		// A file where the folder would be goes with the record, as rmSync takes it.
		fx.seed(old("chat_f", "x"));
		fsx::write_text_atomic(&fx.store.dir.join("chat_f"), "file").unwrap();
		assert!(fx.store.delete_chat("chat_f"));
		assert!(!fx.store.dir.join("chat_f").exists());
	}

	#[test]
	fn list_chats_combines_lessons_and_chats_and_excludes_archived_talk() {
		let fx = Fixture::new();
		fx.seed(old("chat_lesson", "2026-01-02T00:00:00.000Z"));
		let chat = fx.store.create_chat("Quick question", Some("talk"), Some("sp_1"), None, &[]).unwrap();
		let chat_id = chat["id"].as_str().unwrap().to_owned();
		fsx::write_text_atomic(&fx.file("chat_talk"), r#"{"id":"chat_talk","title":"Talk","createdAt":"x","updatedAt":"2099-02-01T00:00:00.000Z","kind":"talk","messages":[]}"#).unwrap();

		let all = fx.store.list_chats();
		let ids: Vec<&str> = all.iter().filter_map(|s| s["id"].as_str()).collect();
		assert_eq!(ids, [chat_id.as_str(), "chat_lesson"]);
		assert_eq!(all[0]["kind"], json!("talk"));
		assert_eq!(all[0]["phase"], json!("teach"));
		assert_eq!(all[0]["spaceId"], json!("sp_1"));
		assert_eq!(all[1]["kind"], json!("teach"));

		// Chats support rename, space move, and delete, while archived chat_talk stays protected.
		fx.store.rename_chat(&chat_id, "Renamed chat").unwrap();
		assert_eq!(fx.store.get_chat(&chat_id).unwrap()["title"], json!("Renamed chat"));
		fx.store.rename_chat(&chat_id, "   ").unwrap();
		assert_eq!(fx.store.get_chat(&chat_id).unwrap()["title"], json!("Untitled lesson"));
		fx.store.set_chat_space(&chat_id, None).unwrap();
		assert!(fx.store.get_chat(&chat_id).unwrap()["spaceId"].is_null());
		assert!(fx.store.delete_chat(&chat_id));
		assert!(fx.store.get_chat(&chat_id).is_none());
		assert!(fx.store.rename_chat("chat_talk", "No").is_err());
		assert!(!fx.store.delete_chat("chat_talk"));
	}
}
