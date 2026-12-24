use super::*;
use crate::file_cache::CacheLookup;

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
fn a_chat_that_opens_with_messages_and_a_plan_lands_whole_at_once() {
	let fx = Fixture::new();
	let mut changes = fx.events.subscribe();
	let messages = vec![json!({ "role": "custom", "id": "m1", "content": "the space card" })];
	let tree = json!({ "nodes": [{ "id": "n1", "title": "Limits" }], "edges": [] });
	let opening = Opening { messages: messages.clone(), tree: Some(tree.clone()) };
	let record = fx.store.create_opened_chat("Limits", Some("study"), Some("cls_1"), Some("d1"), &["f1".to_owned()], opening).unwrap();
	assert_eq!(keys(&record), ["id", "title", "createdAt", "updatedAt", "messages", "kind", "spaceId", "deadlineId", "fileIds", "tree", "version"]);
	assert_eq!((&record["messages"], &record["tree"]), (&json!(messages), &tree));
	assert_eq!(fx.store.get_chat(record["id"].as_str().unwrap()), Some(record));
	assert_eq!(changes.try_recv().unwrap().kind, EventKind::ChatsChanged);
	assert!(changes.try_recv().is_err(), "the lesson list was told twice");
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
fn a_call_saved_as_the_teacher_sent_it_reads_as_its_tool_read_it() {
	let fx = Fixture::new();
	std::fs::create_dir_all(&fx.store.dir).unwrap();
	let sent = r#"{"id":"chat_x","updatedAt":"x","messages":[
		{"role":"user","content":"go"},
		{"role":"assistant","content":[{"type":"text","text":"Try it."},{"type":"toolCall","id":"p1","name":"problem","arguments":{"number":1,"options":"[{\"label\":\"Yes\"},{\"label\":\"No\"}]"}}]},
		{"role":"assistant","content":[{"type":"toolCall","id":"c1","name":"conclude","arguments":{"outcome":"\"solved\"","verdict":"Right."}}]}
	],"version":3}"#;
	fsx::write_text_atomic(&fx.file("chat_x"), sent).unwrap();
	let read = fx.store.get_chat("chat_x").unwrap();
	assert_eq!(read["messages"][1]["content"][1]["arguments"], json!({ "number": "1", "options": [{ "label": "Yes" }, { "label": "No" }] }));
	assert_eq!(read["messages"][2]["content"][0]["arguments"], json!({ "outcome": "solved", "verdict": "Right." }));
	assert_eq!(std::fs::read_to_string(fx.file("chat_x")).unwrap(), sent, "the file waits for the next write");
}

/// Puts a folder where `file` was, which no system reads as a file. The returned call puts the
/// file back as it was.
fn unreadable(file: PathBuf) -> impl FnOnce() {
	let kept = file.with_extension("kept");
	std::fs::rename(&file, &kept).unwrap();
	std::fs::create_dir(&file).unwrap();
	move || {
		std::fs::remove_dir(&file).unwrap();
		std::fs::rename(&kept, &file).unwrap();
	}
}

#[test]
fn a_summary_that_could_not_be_read_is_not_kept() {
	let fx = Fixture::new();
	fx.seed(old("chat_a", "2026-01-02T00:00:00.000Z"));
	let put_back = unreadable(fx.file("chat_a"));
	assert!(fx.store.list_chats().is_empty() && fx.store.get_chat("chat_a").is_none());
	assert!(matches!(fx.store.summaries.lookup("chat_a", &fx.file("chat_a")), CacheLookup::Miss(_)), "the failed read was kept as an answer");
	put_back();
	assert_eq!(fx.store.list_chats().len(), 1);
}

#[test]
fn a_space_may_hold_every_lesson_that_cannot_be_read() {
	let fx = Fixture::new();
	assert!(!fx.store.space_may_hold_chats("cls_1"), "no chats at all");
	fx.store.create_chat("Limits", None, Some("cls_2"), None, &[]).unwrap();
	assert!(!fx.store.space_may_hold_chats("cls_1") && fx.store.space_may_hold_chats("cls_2"));
	fx.seed(old("chat_a", "2026-01-02T00:00:00.000Z"));
	assert!(!fx.store.space_may_hold_chats("cls_1"), "a lesson of no space");
	let put_back = unreadable(fx.file("chat_a"));
	assert!(fx.store.space_may_hold_chats("cls_1"), "a lesson that cannot be read");
	put_back();
	for unusable in ["{ broken", r#"{"id":"chat_a","updatedAt":"x","messages":[],"version":999}"#] {
		fsx::write_text_atomic(&fx.file("chat_a"), unusable).unwrap();
		assert!(fx.store.space_may_hold_chats("cls_1"), "{unusable}");
	}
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
	assert_eq!(fx.store.rename_chat("chat_talk", "Mine").map(drop), kept);
	assert_eq!(fx.store.set_chat_space("chat_talk", Some("sp_1"), &[]).map(drop), kept);
	assert_eq!(fx.store.save_attachment("chat_talk", "x.pdf", b"%PDF").map(drop), kept);
	assert_eq!(fx.store.delete_chat("chat_talk"), Ok(false));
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
	assert_eq!(fx.store.delete_chat(id), Ok(true));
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
		.save_messages(init_id, &[json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": true } })])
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
fn a_chat_is_answered_when_its_newest_message_that_is_no_marker_is_a_whole_reply() {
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
	// A marker after the reply, such as the one a shortened chat gets, changes nothing.
	for marker in ["review", "compaction", "plan-ended", "plan-resumed"] {
		for (stop, whole) in [("stop", true), ("aborted", false)] {
			let messages = [asked.clone(), json!({ "role": "assistant", "content": [], "stopReason": stop }), json!({ "role": "custom", "customType": marker, "content": "", "details": {} })];
			fx.store.save_messages(id, &messages).unwrap();
			assert_eq!(answered(), json!(whole), "{marker} after {stop}");
		}
	}
	// A reply that ended at a tool's result, such as a problem it posed, is not one cut off.
	let result = json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "problem", "content": [], "isError": false });
	fx.store.save_messages(id, &[asked.clone(), json!({ "role": "assistant", "content": [], "stopReason": "toolUse" }), result.clone()]).unwrap();
	assert_eq!((answered(), fx.store.list_chats()[0].get("cutOff").cloned()), (json!(false), None), "a problem was posed");
	for stop in ["aborted", "error"] {
		fx.store.save_messages(id, &[asked.clone(), result.clone(), json!({ "role": "assistant", "content": [], "stopReason": stop })]).unwrap();
		assert_eq!((answered(), fx.store.list_chats()[0].get("cutOff").cloned()), (json!(false), Some(json!(true))), "{stop}");
		// A line sent during a reply is saved after it, and answers nothing.
		fx.store.save_messages(id, &[asked.clone(), json!({ "role": "assistant", "content": [], "stopReason": stop }), asked.clone()]).unwrap();
		assert_eq!((answered(), fx.store.list_chats()[0].get("cutOff").cloned()), (json!(false), Some(json!(true))), "a line after {stop}");
		// Closing the problem lets the cut reply go, and is no answer.
		let closed = json!({ "role": "custom", "customType": "problem-dismissed", "content": "", "details": {} });
		fx.store.save_messages(id, &[asked.clone(), json!({ "role": "assistant", "content": [], "stopReason": stop }), closed]).unwrap();
		assert_eq!((answered(), fx.store.list_chats()[0].get("cutOff").cloned()), (json!(false), None), "a closed problem after {stop}");
	}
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
	fx.store.set_chat_space("chat_a", Some("cls_1"), &[]).unwrap();
	fx.store.set_chat_deadline("chat_a", "ddl_1").unwrap();
	fx.store.save_tree("chat_a", &json!({ "nodes": [] })).unwrap();
	fx.store.append_turn_usage("chat_a", &json!({ "id": "t1", "tokens": 1 })).unwrap();
	fx.store.append_turn_usage("chat_a", &json!({ "id": "t1", "tokens": 2 })).unwrap();
	fx.store.append_turn_usage("chat_a", &json!({ "id": "t2" })).unwrap();
	fx.store.save_messages_quietly("chat_a", &[json!({ "role": "custom", "customType": "review" })]).unwrap();
	let record = fx.store.get_chat("chat_a").unwrap();
	assert_eq!(record["updatedAt"], json!("2026-01-02T00:00:00.000Z"));
	assert_eq!((record["title"].as_str(), record["spaceId"].as_str()), (Some("New"), Some("cls_1")));
	assert_eq!(record["turns"], json!([{ "id": "t1", "tokens": 1 }, { "id": "t2" }]));
	assert_eq!(record["deadlineId"], json!("ddl_1"));
	assert_eq!(record["messages"].as_arr().unwrap().len(), 1);
	assert_eq!(keys(&record), ["id", "title", "createdAt", "updatedAt", "messages", "version", "spaceId", "deadlineId", "tree", "turns"]);
	let cleared = fx.store.set_chat_space("chat_a", None, &[]).unwrap();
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
	assert_eq!(fx.store.delete_chat("chat_a"), Ok(true));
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
	assert_eq!(fx.store.delete_chat(&id), Ok(true));
	assert_eq!(changes.try_recv().unwrap().kind, EventKind::ChatsChanged);
	assert!(!fx.file(&id).exists() && !file.exists());
	assert_eq!((fx.store.delete_chat(&id), fx.store.delete_chat("../x")), (Ok(false), Ok(false)));
	assert!(changes.try_recv().is_err());
	// A file where the folder would be goes with the record, as rmSync takes it.
	fx.seed(old("chat_f", "x"));
	fsx::write_text_atomic(&fx.store.dir.join("chat_f"), "file").unwrap();
	assert_eq!(fx.store.delete_chat("chat_f"), Ok(true));
	assert!(!fx.store.dir.join("chat_f").exists());
}

#[cfg(unix)]
#[test]
fn a_chat_whose_record_cannot_be_removed_says_so_and_stays_whole() {
	use std::os::unix::fs::PermissionsExt;

	let fx = Fixture::new();
	let id = fx.store.create_chat("t", None, None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let sent = fx.store.save_attachment(&id, "a.png", b"png").unwrap();
	let mut changes = fx.events.subscribe();
	std::fs::set_permissions(&fx.store.dir, std::fs::Permissions::from_mode(0o555)).unwrap();
	let failed = fx.store.delete_chat(&id);
	std::fs::set_permissions(&fx.store.dir, std::fs::Permissions::from_mode(0o755)).unwrap();
	assert!(failed.is_err(), "a chat that stayed reads as {failed:?}");
	assert!(fx.store.get_chat(&id).is_some() && sent.exists());
	assert!(changes.try_recv().is_err(), "a chat that stayed was announced as removed");
	assert_eq!(fx.store.delete_chat(&id), Ok(true));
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
	fx.store.set_chat_space(&chat_id, None, &[]).unwrap();
	assert!(fx.store.get_chat(&chat_id).unwrap()["spaceId"].is_null());
	assert_eq!(fx.store.delete_chat(&chat_id), Ok(true));
	assert!(fx.store.get_chat(&chat_id).is_none());
	assert!(fx.store.rename_chat("chat_talk", "No").is_err());
	assert_eq!(fx.store.delete_chat("chat_talk"), Ok(false));
}

fn plain_chat(fx: &Fixture) -> String {
	fx.store.create_chat("Loops", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned()
}

#[test]
fn a_chat_takes_a_folder_once_and_nothing_else_of_it_changes() {
	let fx = Fixture::new();
	let id = plain_chat(&fx);
	let mut expected = fx.store.get_chat(&id).unwrap();
	expected.as_obj_mut().unwrap().insert("folder", "/code");
	assert_eq!(fx.store.set_chat_folder(&id, "/code"), Ok(expected.clone()));
	assert_eq!(fx.store.get_chat(&id), Some(expected), "only the folder changed, and it is saved");

	// A refused pick writes nothing: the file keeps its bytes and its time.
	let file = fx.file(&id);
	let written = || (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
	let before = written();
	std::thread::sleep(std::time::Duration::from_millis(20));
	assert_eq!(fx.store.set_chat_folder(&id, "/other"), Err(FolderRefused::Taken));
	assert_eq!(written(), before);
	assert_eq!(fx.store.set_chat_folder("chat_gone", "/code"), Err(FolderRefused::Gone));
}

#[test]
fn of_two_picks_at_once_one_takes_the_chat_and_the_other_is_refused() {
	let fx = Fixture::new();
	let id = plain_chat(&fx);
	let (store, chat) = (&fx.store, id.as_str());
	let picks = std::thread::scope(|scope| ["/one", "/two"].map(|folder| scope.spawn(move || store.set_chat_folder(chat, folder))).map(|pick| pick.join().unwrap()));
	let won: Vec<&Json> = picks.iter().filter_map(|pick| pick.as_ref().ok()).collect();
	assert_eq!(won.len(), 1, "{picks:?}");
	assert!(picks.contains(&Err(FolderRefused::Taken)), "{picks:?}");
	assert_eq!(fx.store.get_chat(&id).unwrap()["folder"], won[0]["folder"], "the winner's folder is the one saved");
}

#[cfg(unix)]
#[test]
fn a_folder_pick_that_cannot_be_saved_says_so_and_leaves_the_chat_as_it_was() {
	use std::os::unix::fs::PermissionsExt;
	let fx = Fixture::new();
	let id = plain_chat(&fx);
	let before = fx.store.get_chat(&id);
	// A chat is saved through a new file beside it, which a read-only folder refuses.
	let folder = fx.file(&id).parent().unwrap().to_owned();
	let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
	mode(0o555);
	let refused = fx.store.set_chat_folder(&id, "/code");
	mode(0o755);
	assert!(matches!(refused, Err(FolderRefused::NotSaved(_))), "{refused:?}");
	assert_eq!(fx.store.get_chat(&id), before);
}
