//! The teacher's chats from godspeed's terminal in an older build (data/teacher-chats.json). The
//! first time the talk chats are read, each Claude Code chat from the godspeed folder that the
//! learner typed in becomes a talk chat, and the file is kept aside. Its words are copied once
//! from Claude Code's own session file into the chat's messages (text only), so its page shows
//! them and a move to a space, which starts a new session, keeps them. Codex kept its chats in the
//! learner's own Codex folder, which godspeed's Codex cannot read, so they are not carried over.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::{clock, fsx, time};
use gs_core::messages::message_id::new_message_id;
use gs_core::messages::role::is_custom;
use gs_core::records::teacher_chats::parse_teacher_chats;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_core::contracts::chat::ChatKind;
use gs_json::{Json, json};
use gs_store::chats::TERMINAL_READING;

use super::name::{UNNAMED, chat_name, holds_wrapper, unwrapped};
use crate::App;
use crate::app::agent_folder::agent_folder;
use crate::turns::active_turns::is_turn_running;

const FILE: &str = "teacher-chats.json";

/// Carries the old chats over once, if the old file is still there. A file that is not valid
/// JSON is kept aside unread; one that is read is kept aside after its chats are carried over.
pub(super) fn carry_over(app: &App) {
	let file = app.paths.data.join(FILE);
	if !file.exists() {
		return;
	}
	let _carrying = app.turns.carrying_talk.lock();
	let Some(saved) = fsx::read_json_or_set_aside(&file) else { return };
	let folder = agent_folder(app);
	let carried: Vec<String> = app.stores.chats.list_chats().iter().filter_map(|chat| chat["terminalChat"].as_str().map(str::to_owned)).collect();
	let mut chats = parse_teacher_chats(&saved);
	chats.retain(|chat| chat.agent == FolderAgent::Claude && chat.used && chat.folder == folder && !carried.contains(&chat.id));
	chats.sort_by_key(|chat| chat.at);
	for chat in chats {
		let fields = json!({ "agentSession": { "agent": FolderAgent::Claude.name(), "id": chat.id.as_str(), "promptHash": null, "seen": null }, "terminalChat": chat.id.as_str() });
		if let Err(err) = app.stores.chats.import_talk_chat(chat.name.as_deref().unwrap_or(UNNAMED), &time::iso(chat.at), &fields) {
			// The file stays, so the next read tries again; chats already carried over are skipped.
			eprintln!("[talk] carrying over the terminal chat {} failed: {err}", chat.id);
			return;
		}
	}
	let aside = PathBuf::from(format!("{}.carried-over-{}", file.display(), clock::now_ms()));
	if let Err(err) = std::fs::rename(&file, &aside) {
		eprintln!("[talk] keeping {} aside failed: {err}", file.display());
	}
}

/// Whether this build's reading looked for the chat's terminal words. A build whose reading left
/// out lines or took in Claude Code's notices saved `true` here, so its chats are read once more.
fn is_read(chat: &Json) -> bool {
	chat["terminalRead"].as_f64() == Some(TERMINAL_READING.into())
}

/// Puts the words that each of `chats` (the talk list's summaries) had in the terminal before its
/// messages, once. A session file that cannot be read leaves the chat for a later read.
pub(super) fn save_words(app: &App, chats: &mut [Json]) {
	for chat in chats.iter_mut() {
		let Some(session) = chat["terminalChat"].as_str().filter(|_| !is_read(chat)) else { continue };
		let id = chat["id"].str_or_empty();
		if let Err(err) = save_words_of(app, id, session) {
			eprintln!("[talk] saving the terminal words of the chat {id} failed: {err}");
		} else if let Some(summary) = app.stores.chats.chat_summary(id) {
			*chat = summary;
		}
	}
}

fn save_words_of(app: &App, id: &str, session: &str) -> Result<(), String> {
	let _held = app.locks.lock(LockKey::Chat(id));
	// A running turn saves its session when it ends, so its chat waits for a later read.
	if is_turn_running(app, id) {
		return Ok(());
	}
	// Read again under the lock: another read may have saved them already.
	let Some(record) = app.stores.chats.get_chat(id).filter(|record| !is_read(record)) else { return Ok(()) };
	let looked_before = record["terminalRead"].truthy();
	let raw = session_text(app, session)?;
	if raw.is_none() && !looked_before {
		eprintln!("[talk] Claude Code no longer has the session of the chat {id}, so its terminal words are lost");
	}
	let raw = raw.unwrap_or_default();
	let messages = record["messages"].items();
	let copied = if looked_before { copied_from(&raw, messages) } else { 0..0 };
	let copies = &messages[copied.clone()];
	if looked_before && copies.is_empty() {
		// Nothing to put right, and what the learner took out since stays out.
		return app.stores.chats.save_terminal_words(id, Vec::new(), 0..0, record["agentSession"].clone());
	}
	// A chat that went on in godspeed wrote to the same file: those words are in its record.
	let own = messages[..copied.start].iter().chain(&messages[copied.end..]);
	let first = own.filter_map(|m| m["timestamp"].as_f64()).min_by(f64::total_cmp).map(|ms| time::iso(ms as i64));
	let words: Vec<Json> = words_of(&raw, first.as_deref()).iter().filter_map(|word| message_of(word, copies)).collect();
	let found = words != copies;
	let mut going_on = record["agentSession"].clone();
	if let Some(last) = words.last().filter(|_| found) {
		if going_on["id"].as_str() != Some(session) {
			// It never saw these words: a new session is sent the whole record.
			going_on = Json::Null;
		} else if going_on["promptHash"].is_null()
			&& let Some(fields) = going_on.as_obj_mut()
		{
			fields.insert("seen", last["id"].clone());
		}
	}
	app.stores.chats.save_terminal_words(id, words, copied, going_on)?;
	if found {
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": id }));
	}
	Ok(())
}

/// Which of a chat's `messages` an older reading copied from the session file `raw`: a copy keeps
/// the time of its entry there. They come first, or after the card of the space the chat was moved
/// to since.
fn copied_from(raw: &str, messages: &[Json]) -> Range<usize> {
	let times: HashSet<i64> = raw.lines().filter_map(|line| time::parse_date(gs_json::parse(line).ok()?["timestamp"].as_str()?)).collect();
	let start = usize::from(messages.first().is_some_and(|m| is_custom(m, "space-context")));
	start..start + messages.iter().skip(start).take_while(|m| m["timestamp"].as_f64().is_some_and(|at| times.contains(&(at as i64)))).count()
}

/// A terminal word as a chat's message, under the id its copy in `copies` has. None for a paste
/// with nothing in it.
fn message_of(word: &Json, copies: &[Json]) -> Option<Json> {
	let (role, at) = (&word["role"], &word["timestamp"]);
	let copy = copies.iter().find(|copy| copy["role"] == *role && copy["timestamp"] == *at);
	let id = copy.map_or_else(|| new_message_id().into(), |copy| copy["id"].clone());
	let text = word["text"].str_or_empty();
	if role.as_str() == Some("assistant") {
		return Some(json!({ "id": id, "role": "assistant", "content": [{ "type": "text", "text": text }], "stopReason": "stop", "timestamp": at.clone() }));
	}
	let typed = unwrapped(text);
	let typed = gs_base::text::trim(&typed);
	(!typed.is_empty()).then(|| json!({ "id": id, "role": "user", "content": typed, "timestamp": at.clone() }))
}

/// Names again each of `chats` (the talk list's summaries) that an older build named by a paste's
/// wrapper: by the learner's words in the message the old name was cut from, or, with the session
/// file gone, by what the old name still holds. A session file that cannot be read leaves the name
/// for a later read. Under the carry-over's lock, so two reads of the list never both rename.
pub(super) fn rename_wrapped(app: &App, chats: &mut [Json]) {
	if !chats.iter().any(|chat| ChatKind::of(chat) == ChatKind::Chat && holds_wrapper(chat["title"].str_or_empty())) {
		return;
	}
	let _carrying = app.turns.carrying_talk.lock();
	for chat in chats.iter_mut() {
		if ChatKind::of(chat) != ChatKind::Chat {
			continue;
		}
		let id = chat["id"].str_or_empty().to_owned();
		// Read again under the lock: another read may have named it already.
		let Some(record) = app.stores.chats.get_chat(&id).filter(|record| holds_wrapper(record["title"].str_or_empty())) else { continue };
		let old = record["title"].str_or_empty();
		let pasted = match record["terminalChat"].as_str().map(|session| pasted_message(app, session)) {
			Some(Err(err)) => {
				eprintln!("[talk] reading the session of the chat {id} failed: {err}");
				continue;
			}
			Some(Ok(pasted)) => pasted,
			None => None,
		};
		let name = chat_name(pasted.as_deref().unwrap_or(old));
		match app.stores.chats.rename_chat(&id, &name) {
			Ok(_) => {
				if let Some(fields) = chat.as_obj_mut() {
					fields.insert("title", name);
				}
			}
			Err(err) => eprintln!("[talk] naming the chat {id} again failed: {err}"),
		}
	}
}

/// The first message the learner sent in a terminal session that holds a paste, as it was saved:
/// the one an older build cut a wrapper name from. None when the file is gone or holds none.
fn pasted_message(app: &App, session: &str) -> Result<Option<String>, String> {
	let Some(raw) = session_text(app, session)? else { return Ok(None) };
	let pasted = words_of(&raw, None).into_iter().find(|word| word["role"].as_str() == Some("user") && holds_wrapper(word["text"].str_or_empty()));
	Ok(pasted.map(|word| word["text"].str_or_empty().to_owned()))
}

/// Claude Code's file of a terminal session. The learner may have changed the godspeed folder
/// since the session, whose file then stays under the old folder's name: one that is not under
/// the name of the folder in use is looked for under every other. None when it is gone.
fn session_text(app: &App, session: &str) -> Result<Option<String>, String> {
	if let Some(raw) = fsx::text_if_there(&session_file(app, session))? {
		return Ok(Some(raw));
	}
	let projects = projects_dir(app);
	let listed = |err: std::io::Error| fsx::node_error_message(&err, "scandir", &projects);
	let Some(folders) = fsx::if_there(std::fs::read_dir(&projects)).map_err(listed)? else { return Ok(None) };
	for folder in folders {
		let folder = folder.map_err(listed)?.path();
		if folder.is_dir()
			&& let Some(raw) = fsx::text_if_there(&folder.join(session_name(session)))?
		{
			return Ok(Some(raw));
		}
	}
	Ok(None)
}

fn session_file(app: &App, session: &str) -> PathBuf {
	sessions_dir(&projects_dir(app), &agent_folder(app)).join(session_name(session))
}

fn session_name(session: &str) -> String {
	format!("{session}.jsonl")
}

/// Where Claude Code keeps a folder of sessions for each folder it ran in.
fn projects_dir(app: &App) -> PathBuf {
	app.paths.claude_folder.join("projects")
}

/// The folder in `projects` for the sessions Claude Code ran in `folder`: every character that is
/// not a letter or a digit becomes "-".
fn sessions_dir(projects: &Path, folder: &str) -> PathBuf {
	let name: String = folder.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
	projects.join(name)
}

/// What was said in a session file as `[{role, text, timestamp}]`: what the learner typed and what
/// the agent wrote, older than `before`.
fn words_of(raw: &str, before: Option<&str>) -> Vec<Json> {
	let mut words: Vec<Json> = Vec::new();
	for line in raw.lines() {
		let Ok(entry) = gs_json::parse(line) else { continue };
		// A compact's summary retells messages that are already earlier in this file.
		if entry["isSidechain"].truthy() || entry["isMeta"].truthy() || entry["isCompactSummary"].truthy() {
			continue;
		}
		if before.is_some_and(|before| entry["timestamp"].as_str().is_some_and(|at| at >= before)) {
			break;
		}
		let (role, content) = match entry["type"].as_str() {
			Some("user") => ("user", &entry["message"]["content"]),
			Some("assistant") => ("assistant", &entry["message"]["content"]),
			Some("attachment") if typed_while_working(&entry["attachment"]) => ("user", &entry["attachment"]["prompt"]),
			_ => continue,
		};
		let text = text_of(content);
		if text.is_empty() || (role == "user" && is_claude_codes_own(&text)) {
			continue;
		}
		// The agent's text comes in pieces, one entry each: one reply is one block.
		match words.last_mut() {
			Some(last) if role == "assistant" && last["role"].as_str() == Some("assistant") => {
				let joined = format!("{}\n\n{text}", last["text"].str_or_empty());
				if let Some(fields) = last.as_obj_mut() {
					fields.insert("text", joined);
				}
			}
			_ => words.push(json!({ "role": role, "text": text, "timestamp": time::parse_date(entry["timestamp"].str_or_empty()) })),
		}
	}
	words
}

/// Whether an attachment is a line the learner typed while the agent worked, which Claude Code
/// saves in no other place. A notice that waited its turn is saved the same way.
fn typed_while_working(attachment: &Json) -> bool {
	let by_learner = attachment["origin"]["kind"].as_str().is_none_or(|kind| kind == "human");
	attachment["type"].as_str() == Some("queued_command") && attachment["commandMode"].as_str() == Some("prompt") && by_learner && !attachment["isMeta"].truthy()
}

/// The text of a message's content: a plain string, or its text blocks (tool calls and results
/// are left out).
fn text_of(content: &Json) -> String {
	match content {
		Json::Str(text) => gs_base::text::trim(text).to_owned(),
		Json::Arr(blocks) => {
			let texts: Vec<&str> = blocks.iter().filter(|b| b["type"].as_str() == Some("text")).map(|b| gs_base::text::trim(b["text"].str_or_empty())).filter(|t| !t.is_empty()).collect();
			texts.join("\n\n")
		}
		_ => String::new(),
	}
}

/// What Claude Code writes in the learner's name: a slash or shell command, its output, the notice
/// that background work ended, or the line for a reply the learner stopped.
fn is_claude_codes_own(text: &str) -> bool {
	["[Request interrupted by user]", "[Request interrupted by user for tool use]"].contains(&text)
		|| ["<command-name>", "<command-message>", "<local-command-", "<system-reminder>", "<task-notification>", "<bash-input>", "<bash-stdout>", "<bash-stderr>"].iter().any(|tag| text.starts_with(tag))
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	const A: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
	const B: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

	/// Claude Code's file of the session `session`, holding `lines`.
	fn write_session(app: &App, session: &str, lines: &[Json]) {
		let file = session_file(app, session);
		std::fs::create_dir_all(file.parent().unwrap()).unwrap();
		fsx::write_text_atomic(&file, &lines.iter().map(gs_json::stringify).collect::<Vec<_>>().join("\n")).unwrap();
	}

	fn typed(text: &str, at: &str) -> Json {
		json!({ "type": "user", "message": { "role": "user", "content": text }, "timestamp": at })
	}

	fn wrote(text: &str, at: &str) -> Json {
		json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] }, "timestamp": at })
	}

	/// A record's messages as who said what.
	fn said(record: &Json) -> Vec<(String, String)> {
		let text = |m: &Json| m["content"].as_str().unwrap_or_else(|| m["content"][0]["text"].str_or_empty()).to_owned();
		record["messages"].items().iter().map(|m| (m["role"].str_or_empty().to_owned(), text(m))).collect()
	}

	#[test]
	fn a_carried_over_chat_gets_its_terminal_words_as_messages_once() {
		let root = scratch_dir("talk-words");
		let app = test_app(&root);
		write_session(&app, A, &[typed("<pasted_content id=\"1\">\nProve the limit.\n</pasted_content id=\"1\">", "2026-11-01T10:00:00.000Z"), wrote("Take epsilon.", "2026-11-01T10:00:05.000Z")]);
		let at = "2026-11-01T10:00:05.000Z";
		let fields = json!({ "agentSession": { "agent": "claude", "id": A, "promptHash": null, "seen": null }, "terminalChat": A });
		let id = app.stores.chats.import_talk_chat("Limits proof", at, &fields).unwrap()["id"].str_or_empty().to_owned();
		let mut chats = app.stores.chats.list_chats();
		save_words(&app, &mut chats);
		assert_eq!(chats[0]["messageCount"], json!(2), "the list read answers with the chat as it is now");
		let record = app.stores.chats.get_chat(&id).unwrap();
		assert_eq!(said(&record), [("user".to_owned(), "Prove the limit.".to_owned()), ("assistant".to_owned(), "Take epsilon.".to_owned())]);
		assert_eq!(record["messages"][0]["timestamp"], json!(time::parse_date("2026-11-01T10:00:00.000Z")));
		assert_eq!(record["agentSession"]["seen"], record["messages"][1]["id"], "the terminal's session has these words already");
		assert_eq!(record["updatedAt"], json!(at), "no new work");
		let mut again = app.stores.chats.list_chats();
		save_words(&app, &mut again);
		assert_eq!(app.stores.chats.get_chat(&id).unwrap(), record, "once");
	}

	#[test]
	fn a_chat_that_was_moved_already_gets_its_terminal_words_before_its_own_messages() {
		let root = scratch_dir("talk-words-moved");
		let app = test_app(&root);
		write_session(&app, A, &[typed("Prove the limit.", "2026-11-01T10:00:00.000Z"), typed("Where were we?", "2026-11-02T09:00:01.000Z")]);
		// The move put the space card first, though the learner's message is older.
		let messages = json!([
			{ "id": "m_card", "role": "custom", "customType": "space-context", "content": "The space", "timestamp": time::parse_date("2026-11-03T09:00:00.000Z") },
			{ "id": "m_1", "role": "user", "content": "Where were we?", "timestamp": time::parse_date("2026-11-02T09:00:00.000Z") },
		]);
		let fields = json!({ "agentSession": { "agent": "claude", "id": B, "promptHash": "h", "seen": "m_1" }, "terminalChat": A, "messages": messages });
		app.stores.chats.import_talk_chat("Limits proof", &time::iso(1), &fields).unwrap();
		let mut chats = app.stores.chats.list_chats();
		save_words(&app, &mut chats);
		let record = app.stores.chats.get_chat(chats[0]["id"].str_or_empty()).unwrap();
		let texts: Vec<String> = said(&record).into_iter().map(|(_, text)| text).collect();
		assert_eq!(texts, ["Prove the limit.", "The space", "Where were we?"]);
		assert!(record["agentSession"].is_null(), "its session never saw these words, so a new one is sent them");
	}

	/// A line the learner typed while Claude Code worked, as its session file holds it.
	fn queued(text: &str, mode: &str, from: &str, at: &str) -> Json {
		json!({ "type": "attachment", "attachment": { "type": "queued_command", "prompt": text, "commandMode": mode, "origin": { "kind": from } }, "timestamp": at })
	}

	/// A session whose reply went on through a notice and a line typed meanwhile.
	fn busy_session() -> [Json; 6] {
		[
			typed("Prove the limit.", "2026-11-01T10:00:00.000Z"),
			wrote("Take epsilon.", "2026-11-01T10:00:05.000Z"),
			typed("<task-notification>\nThe job is done.\n</task-notification>", "2026-11-01T10:00:06.000Z"),
			wrote("Pick delta.", "2026-11-01T10:00:07.000Z"),
			// Saved when the reply takes it in, so it is older than the entry before it.
			queued("Use the hint too.", "prompt", "human", "2026-11-01T10:00:04.000Z"),
			wrote("Now with the hint.", "2026-11-01T10:00:09.000Z"),
		]
	}

	#[test]
	fn lines_typed_while_the_agent_worked_are_words_and_claude_codes_notices_are_not() {
		let mut lines = busy_session().to_vec();
		lines.extend([
			queued("<task-notification>x</task-notification>", "task-notification", "task-notification", "2026-11-01T10:01:00.000Z"),
			queued("A helper asks.", "prompt", "peer", "2026-11-01T10:01:01.000Z"),
			typed("<bash-input>ls</bash-input>", "2026-11-01T10:01:02.000Z"),
			typed("<bash-stdout>notes.md</bash-stdout><bash-stderr></bash-stderr>", "2026-11-01T10:01:03.000Z"),
		]);
		let raw = lines.iter().map(gs_json::stringify).collect::<Vec<_>>().join("\n");
		let words = words_of(&raw, None);
		assert_eq!(words.iter().map(|word| word["text"].str_or_empty()).collect::<Vec<_>>(), ["Prove the limit.", "Take epsilon.\n\nPick delta.", "Use the hint too.", "Now with the hint."]);
	}

	/// A terminal chat as the reading before this one left it, with `more` said in godspeed since.
	fn read_before(app: &App, more: &[Json]) -> String {
		let at = |time: &str| time::parse_date(time).unwrap();
		let reply = |id: &str, text: &str, time: &str| json!({ "id": id, "role": "assistant", "content": [{ "type": "text", "text": text }], "stopReason": "stop", "timestamp": at(time) });
		let mut messages = vec![
			json!({ "id": "m_1", "role": "user", "content": "Prove the limit.", "timestamp": at("2026-11-01T10:00:00.000Z") }),
			reply("m_2", "Take epsilon.", "2026-11-01T10:00:05.000Z"),
			json!({ "id": "m_3", "role": "user", "content": "<task-notification>\nThe job is done.\n</task-notification>", "timestamp": at("2026-11-01T10:00:06.000Z") }),
			reply("m_4", "Pick delta.\n\nNow with the hint.", "2026-11-01T10:00:07.000Z"),
		];
		messages.extend_from_slice(more);
		let session = json!({ "agent": "claude", "id": A, "promptHash": null, "seen": "m_4" });
		let fields = json!({ "agentSession": session, "terminalChat": A, "terminalRead": true, "messages": messages });
		app.stores.chats.import_talk_chat("Limits proof", &time::iso(1), &fields).unwrap()["id"].str_or_empty().to_owned()
	}

	#[test]
	fn a_chat_an_older_build_read_is_put_right_once() {
		let root = scratch_dir("talk-words-again");
		let app = test_app(&root);
		write_session(&app, A, &busy_session());
		let since = json!({ "id": "m_5", "role": "user", "content": "Where were we?", "timestamp": time::parse_date("2026-11-02T09:00:00.000Z") });
		let id = read_before(&app, std::slice::from_ref(&since));
		save_words(&app, &mut app.stores.chats.list_chats());
		let record = app.stores.chats.get_chat(&id).unwrap();
		let texts: Vec<String> = said(&record).into_iter().map(|(_, text)| text).collect();
		assert_eq!(texts, ["Prove the limit.", "Take epsilon.\n\nPick delta.", "Use the hint too.", "Now with the hint.", "Where were we?"]);
		let ids: Vec<&str> = record["messages"].items().iter().map(|m| m["id"].str_or_empty()).collect();
		assert_eq!((ids[0], ids[1], ids[4]), ("m_1", "m_2", "m_5"), "a word that was there keeps its id");
		assert_eq!(record["agentSession"]["seen"].as_str(), Some(ids[3]));
		save_words(&app, &mut app.stores.chats.list_chats());
		assert_eq!(app.stores.chats.get_chat(&id).unwrap(), record, "once");
	}

	#[test]
	fn a_chat_moved_to_a_space_since_an_older_build_read_it_is_put_right_after_its_card() {
		let root = scratch_dir("talk-words-again-moved");
		let app = test_app(&root);
		write_session(&app, A, &busy_session());
		let since = json!({ "id": "m_5", "role": "user", "content": "Where were we?", "timestamp": time::parse_date("2026-11-02T09:00:00.000Z") });
		let id = read_before(&app, std::slice::from_ref(&since));
		let card = json!({ "id": "m_card", "role": "custom", "customType": "space-context", "content": "The space", "timestamp": time::parse_date("2026-11-03T09:00:00.000Z") });
		let moved = [vec![card], app.stores.chats.get_chat(&id).unwrap()["messages"].items().to_vec()].concat();
		app.stores.chats.save_messages(&id, &moved).unwrap();
		save_words(&app, &mut app.stores.chats.list_chats());
		let record = app.stores.chats.get_chat(&id).unwrap();
		let texts: Vec<String> = said(&record).into_iter().map(|(_, text)| text).collect();
		assert_eq!(texts, ["The space", "Prove the limit.", "Take epsilon.\n\nPick delta.", "Use the hint too.", "Now with the hint.", "Where were we?"]);
	}

	#[test]
	fn a_chat_an_older_build_read_loses_nothing_when_there_is_nothing_to_put_right() {
		let root = scratch_dir("talk-words-again-gone");
		let app = test_app(&root);
		let id = read_before(&app, &[]);
		let before = app.stores.chats.get_chat(&id).unwrap();
		save_words(&app, &mut app.stores.chats.list_chats());
		let record = app.stores.chats.get_chat(&id).unwrap();
		assert_eq!((&record["messages"], &record["agentSession"]), (&before["messages"], &before["agentSession"]), "its session file is gone");
		// The learner took every word out since.
		write_session(&app, B, &busy_session());
		let emptied = json!({ "terminalChat": B, "terminalRead": true });
		let id = app.stores.chats.import_talk_chat("Emptied", &time::iso(1), &emptied).unwrap()["id"].str_or_empty().to_owned();
		save_words(&app, &mut app.stores.chats.list_chats());
		assert_eq!(said(&app.stores.chats.get_chat(&id).unwrap()), []);
	}

	#[test]
	fn a_session_file_that_is_gone_is_looked_for_once_and_one_that_cannot_be_read_again() {
		let root = scratch_dir("talk-words-gone");
		let app = test_app(&root);
		// A folder where the session file should be: reading it fails, but it is there.
		std::fs::create_dir_all(session_file(&app, B)).unwrap();
		for session in [A, B] {
			app.stores.chats.import_talk_chat(session, &time::iso(1), &json!({ "terminalChat": session })).unwrap();
		}
		let mut chats = app.stores.chats.list_chats();
		save_words(&app, &mut chats);
		let looked = |session: &str| chats.iter().find(|chat| chat["title"].as_str() == Some(session)).unwrap()["terminalRead"].truthy();
		assert_eq!((looked(A), looked(B)), (true, false));
		let why = session_text(&app, B).unwrap_err();
		assert!(why.contains(&session_file(&app, B).display().to_string()), "the log says which file failed: {why}");
	}

	#[test]
	fn a_session_is_looked_for_in_the_folder_claude_code_was_given() {
		let root = scratch_dir("talk-claude-folder");
		let mut paths = Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.join("res"));
		paths.claude_folder = root.join("claude");
		let app = App::new(paths, None);
		fsx::write_text_atomic(&root.join("claude/projects/-a-folder").join(session_name(A)), "said").unwrap();
		assert_eq!(session_text(&app, A), Ok(Some("said".to_owned())));
	}

	#[test]
	fn terminal_words_are_found_after_the_learner_changed_the_godspeed_folder() {
		let root = scratch_dir("talk-words-folder");
		let app = test_app(&root);
		write_session(&app, A, &[typed("Prove the limit.", "2026-11-01T10:00:00.000Z"), wrote("Take epsilon.", "2026-11-01T10:00:05.000Z")]);
		for session in [A, B] {
			app.stores.chats.import_talk_chat(session, &time::iso(1), &json!({ "terminalChat": session })).unwrap();
		}
		// A plain file beside the folders is passed over.
		fsx::write_text_atomic(&projects_dir(&app).join(".DS_Store"), "").unwrap();
		let moved = root.join("moved").to_string_lossy().into_owned();
		fsx::write_json_atomic(&app.paths.data.join("agent-folder.json"), &json!({ "folder": moved.as_str() })).unwrap();
		assert_eq!(agent_folder(&app), moved);
		let mut chats = app.stores.chats.list_chats();
		save_words(&app, &mut chats);
		let read = |session: &str| {
			let id = chats.iter().find(|chat| chat["title"].as_str() == Some(session)).unwrap()["id"].str_or_empty();
			let record = app.stores.chats.get_chat(id).unwrap();
			(record["terminalRead"].truthy(), said(&record).into_iter().map(|(_, text)| text).collect::<Vec<_>>())
		};
		assert_eq!(read(A), (true, vec!["Prove the limit.".to_owned(), "Take epsilon.".to_owned()]));
		assert_eq!(read(B), (true, Vec::new()), "no folder holds its session");
	}

	#[test]
	fn claude_names_a_folder_by_its_letters_and_digits() {
		assert_eq!(sessions_dir(Path::new("/h/.claude/projects"), "/Users/sam/god.speed"), PathBuf::from("/h/.claude/projects/-Users-sam-god-speed"));
	}

	#[test]
	fn the_words_are_text_only_one_block_per_reply_and_stop_at_the_first_new_message() {
		let lines = [
			json!({ "type": "user", "isMeta": true, "message": { "role": "user", "content": "<local-command-caveat>" }, "timestamp": "2026-11-01T10:00:00.000Z" }),
			json!({ "type": "user", "message": { "role": "user", "content": "<command-name>/model</command-name>" }, "timestamp": "2026-11-01T10:00:01.000Z" }),
			json!({ "type": "user", "message": { "role": "user", "content": "What is due this week?" }, "timestamp": "2026-11-01T10:00:02.000Z" }),
			json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Let me look." }] }, "timestamp": "2026-11-01T10:00:03.000Z" }),
			json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "tool_use", "id": "t1", "name": "read_space", "input": {} }] }, "timestamp": "2026-11-01T10:00:04.000Z" }),
			json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "{}" }] }, "timestamp": "2026-11-01T10:00:05.000Z" }),
			json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "HW7 on Friday." }] }, "timestamp": "2026-11-01T10:00:06.000Z" }),
			json!({ "type": "assistant", "isSidechain": true, "message": { "role": "assistant", "content": [{ "type": "text", "text": "A helper's words." }] }, "timestamp": "2026-11-01T10:00:07.000Z" }),
			json!({ "type": "user", "message": { "role": "user", "content": "Thanks" }, "timestamp": "2026-11-02T09:00:00.000Z" }),
		];
		let raw = lines.iter().map(gs_json::stringify).collect::<Vec<_>>().join("\n") + "\nnot json\n";
		let words = words_of(&raw, Some("2026-11-02T09:00:00.000Z"));
		let at = |time: &str| time::parse_date(time).unwrap();
		assert_eq!(words, [
			json!({ "role": "user", "text": "What is due this week?", "timestamp": at("2026-11-01T10:00:02.000Z") }),
			json!({ "role": "assistant", "text": "Let me look.\n\nHW7 on Friday.", "timestamp": at("2026-11-01T10:00:03.000Z") }),
		]);
		assert_eq!(words_of(&raw, None).len(), 3);
	}

	#[test]
	fn a_stopped_reply_s_line_and_a_compact_s_summary_are_not_the_learner_s_words() {
		let stopped = |line: &str, at: &str| json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": line }] }, "timestamp": at });
		let quoted = "Why did it say [Request interrupted by user]?";
		let lines = [
			typed("Prove the limit.", "2026-11-01T10:00:00.000Z"),
			stopped("[Request interrupted by user]", "2026-11-01T10:00:01.000Z"),
			stopped("[Request interrupted by user for tool use]", "2026-11-01T10:00:02.000Z"),
			json!({ "type": "user", "isCompactSummary": true, "isVisibleInTranscriptOnly": true, "message": { "role": "user", "content": "This session is being continued from a previous conversation." }, "timestamp": "2026-11-01T10:00:03.000Z" }),
			typed(quoted, "2026-11-01T10:00:04.000Z"),
		];
		let raw = lines.iter().map(gs_json::stringify).collect::<Vec<_>>().join("\n");
		let words = words_of(&raw, None);
		assert_eq!(words.iter().map(|word| word["text"].str_or_empty()).collect::<Vec<_>>(), ["Prove the limit.", quoted]);
	}

	#[test]
	fn the_used_claude_chats_of_this_folder_carry_over_once_and_the_file_is_kept_aside() {
		let root = scratch_dir("talk-carry-over");
		let app = test_app(&root);
		let folder = agent_folder(&app);
		let old = json!({ "version": 1, "chats": [
			{ "id": A, "agent": "claude", "folder": folder, "name": "Limits proof", "used": true, "at": 1_793_000_000_000_i64 },
			{ "id": B, "agent": "claude", "folder": folder, "name": null, "used": false, "at": 2 },
			{ "id": "11111111-2222-4333-8444-555555555555", "agent": "codex", "folder": folder, "name": "Codex chat", "used": true, "at": 3 },
			{ "id": "11111111-2222-4333-8444-666666666666", "agent": "claude", "folder": "/elsewhere", "name": "Other folder", "used": true, "at": 4 },
		] });
		let file = app.paths.data.join(FILE);
		fsx::write_json_atomic(&file, &old).unwrap();
		carry_over(&app);
		let talk = app.stores.chats.list_chats();
		assert_eq!(talk.len(), 1);
		assert_eq!((talk[0]["title"].as_str(), talk[0]["agentSession"]["agent"].as_str(), talk[0]["updatedAt"].as_str()), (Some("Limits proof"), Some("claude"), Some(time::iso(1_793_000_000_000).as_str())));
		let record = app.stores.chats.get_chat(talk[0]["id"].str_or_empty()).unwrap();
		assert_eq!(record["agentSession"], json!({ "agent": "claude", "id": A, "promptHash": null, "seen": null }));
		assert_eq!(record["terminalChat"], json!(A));
		assert!(!file.exists());
		let aside: Vec<_> = std::fs::read_dir(&app.paths.data).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("teacher-chats.json.carried-over-")).collect();
		assert_eq!(aside.len(), 1);
		assert_eq!(fsx::read_json(&aside[0].path()).unwrap(), old, "kept as it was");
		carry_over(&app);
		assert_eq!(app.stores.chats.list_chats().len(), 1, "once");
	}

	#[test]
	fn a_chat_named_by_a_paste_s_wrapper_is_named_again_by_the_learner_s_words_once() {
		let root = scratch_dir("talk-wrapper-name");
		let app = test_app(&root);
		let pasted = "<pasted_content id=\"7208\">\n\\documentclass{article}\n</pasted_content id=\"7208\">\n\ncan u check my proof";
		// godspeed's own nudge came first; the name was cut from the message with the paste.
		let lines = [
			typed("Your job is waiting.", "2026-11-01T09:00:00.000Z"),
			typed(pasted, "2026-11-01T10:00:00.000Z"),
			typed("<pasted_content id=\"9\">\n</pasted_content id=\"9\">", "2026-11-01T11:00:00.000Z"),
		];
		write_session(&app, A, &lines);
		let at = time::iso(1_793_000_000_000);
		app.stores.chats.import_talk_chat("<pasted_content id=\"7208\"> \\documentcla…", &at, &json!({ "terminalChat": A })).unwrap();
		app.stores.chats.import_talk_chat("<pasted_content id=\"9\"> Week 3 notes…", &at, &json!({ "terminalChat": B })).unwrap();
		app.stores.chats.import_talk_chat("Study for Test 2", &at, &json!({})).unwrap();
		let mut events = app.events.subscribe();
		let mut chats = app.stores.chats.list_chats();
		rename_wrapped(&app, &mut chats);
		let names = |chats: &[Json]| {
			let mut names: Vec<String> = chats.iter().map(|chat| chat["title"].str_or_empty().to_owned()).collect();
			names.sort();
			names
		};
		let expected = ["Study for Test 2", "Week 3 notes…", "can u check my proof"];
		assert_eq!(names(&chats), expected, "the list read answers with the new names; a session file that is gone leaves the old name's words");
		assert_eq!(names(&app.stores.chats.list_chats()), expected);
		assert!(app.stores.chats.list_chats().iter().all(|chat| chat["updatedAt"].as_str() == Some(at.as_str())), "naming is not activity");
		let renamed = std::iter::from_fn(|| events.try_recv().ok()).filter(|event| event.kind == EventKind::ChatsChanged).count();
		assert_eq!(renamed, 2);
		let mut again = app.stores.chats.list_chats();
		rename_wrapped(&app, &mut again);
		assert!(events.try_recv().is_err(), "once: a second read names nothing");
	}

	#[test]
	fn a_session_file_that_cannot_be_read_leaves_the_name_for_a_later_read() {
		let root = scratch_dir("talk-wrapper-unread");
		let app = test_app(&root);
		// A folder where the session file should be: reading it fails, but it is there.
		std::fs::create_dir_all(session_file(&app, A)).unwrap();
		let old = "<pasted_content id=\"7208\"> \\documentcla…";
		app.stores.chats.import_talk_chat(old, &time::iso(1), &json!({ "terminalChat": A })).unwrap();
		let mut chats = app.stores.chats.list_chats();
		rename_wrapped(&app, &mut chats);
		assert_eq!(app.stores.chats.list_chats()[0]["title"], json!(old));
	}

	#[test]
	fn a_damaged_file_is_kept_aside_and_nothing_is_carried_over() {
		let root = scratch_dir("talk-carry-over-damaged");
		let app = test_app(&root);
		let file = app.paths.data.join(FILE);
		fsx::write_text_atomic(&file, "{ not json").unwrap();
		carry_over(&app);
		assert!(app.stores.chats.list_chats().is_empty());
		assert!(!file.exists());
		let kept: Vec<String> = std::fs::read_dir(&app.paths.data).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("teacher-chats.json.corrupt-")).collect();
		assert_eq!(kept.len(), 1);
		assert_eq!(std::fs::read_to_string(app.paths.data.join(&kept[0])).unwrap(), "{ not json");
	}
}
