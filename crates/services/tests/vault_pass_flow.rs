//! The pass that writes a lesson's notes, end to end against a stand-in agent: the block rides the
//! topic grouping on its way, or goes as a job of its own at once when none is, a lesson that is
//! left (in the window or by its last terminal) or found at the start is sent once, the keys
//! follow the record once a day, and the "My words" asks stop at three.

use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::events::EventKind;
use gs_base::{clock, ids, time};
use gs_core::session::turn_cause::TurnCause;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::tool::{Tool, ToolContext};
use gs_json::{Json, json};
use gs_runtime::Usage;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::App;
use gs_services::app::agents::use_runtime;
use gs_services::app::window_page::{WindowPage, set_window_page};
use gs_services::graph::extraction_runs::runs;
use gs_services::graph::topics::schedule_topic_grouping;
use gs_services::turns::active_turns::begin_turn;
use gs_services::turns::catch_up;
use gs_services::turns::terminal_views::open_terminal_view;
use gs_services::vault::{change_vault, lesson_left, lesson_vault_notes, minute_check, queue_lesson, refresh_keys_again, send_waiting, space_vault_notes, take_block};
use gs_store::graph::Ledger;

struct Fixture {
	app: Arc<App>,
	/// The learner's agent.
	agent: FakeAgent,
	dir: PathBuf,
	vault: PathBuf,
	space_id: String,
}

/// Gives the space a fact and a topic per `(id, name)`. The topics replace the ones it had.
fn put_topics(app: &App, space_id: &str, topics: &[(&str, &str)]) {
	let at = time::iso(clock::now_ms());
	let mut snapshot = Vec::new();
	for (id, name) in topics {
		let fact = json!({ "id": format!("f_{id}"), "name": name, "statement": name, "createdAt": at, "aliases": [], "provenance": [] });
		app.stores.graphs.append(Some(space_id), Ledger::Nodes, &fact).unwrap();
		snapshot.push(json!({ "id": id, "name": name, "members": [format!("f_{id}")] }));
	}
	app.stores.graphs.append(Some(space_id), Ledger::Topics, &json!({ "at": at, "topics": snapshot })).unwrap();
}

impl Fixture {
	/// A space "CSE 21" with the `(id, name)` topics and an empty vault picked.
	fn new(topics: &[(&str, &str)]) -> Fixture {
		let dir = std::env::temp_dir().join(format!("gs-vault-pass-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res", "Notes"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].as_str().unwrap().to_owned();
		put_topics(&app, &space_id, topics);
		let vault = dir.join("Notes");
		change_vault(&app, &json!({ "path": vault.to_string_lossy() })).unwrap();
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		Fixture { app, agent, dir, vault, space_id }
	}

	/// A topic grouping of the space waits to start, so a queued block waits to ride it.
	fn grouping_on_its_way(&self) {
		schedule_topic_grouping(&self.app, &self.space_id);
	}

	/// A lesson of this space in which each topic's question was answered wrong.
	fn lesson(&self, topics: &[&str]) -> String {
		let chat_id = self.app.stores.chats.create_chat("Study", Some("study"), Some(&self.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		self.app.stores.chats.set_vault_picked(&chat_id, true).unwrap();
		self.answer_wrong(&chat_id, topics, "a");
		chat_id
	}

	fn add_messages(&self, chat_id: &str, added: Vec<Json>) {
		let mut messages = self.app.stores.chats.get_chat(chat_id).unwrap()["messages"].as_arr().cloned().unwrap_or_default();
		messages.extend(added);
		self.app.stores.chats.save_messages(chat_id, &messages).unwrap();
	}

	fn answer_wrong(&self, chat_id: &str, topics: &[&str], tag: &str) {
		let mut messages = Vec::new();
		for topic in topics {
			let call = format!("q-{topic}-{tag}");
			let details = json!({ "kind": "quiz", "dontKnow": false, "correct": false, "answers": [], "questionText": format!("Question on {topic} {tag}?"), "answeredAt": time::iso(clock::now_ms()) });
			messages.extend([
				json!({ "role": "assistant", "id": format!("m-{call}"), "content": [{ "type": "toolCall", "id": call, "name": "quiz", "arguments": { "nodeId": topic, "type": "check", "question": "?" } }], "timestamp": clock::now_ms() }),
				json!({ "role": "toolResult", "toolCallId": call, "toolName": "quiz", "details": details, "isError": false, "timestamp": clock::now_ms() }),
			]);
		}
		self.add_messages(chat_id, messages);
	}

	fn close(&self, closed: bool) {
		self.app.stores.spaces.update_space(&self.space_id, &json!({ "closed": closed })).unwrap();
	}

	/// Picks the vault, or unlinks it.
	fn pick(&self, picked: bool) {
		let path = if picked { Json::from(self.vault.to_string_lossy().into_owned()) } else { Json::Null };
		change_vault(&self.app, &json!({ "path": path })).unwrap();
	}

	fn passes(&self) -> Json {
		self.app.stores.vault_notes.read()["passes"].clone()
	}

	/// The agent's next job writes the topics' notes, then says it is done.
	fn will_write(&self, topics: &[&str]) {
		let calls: Vec<(String, Json)> = topics.iter().map(|topic| ("write_vault_note".to_owned(), json!({ "topic_id": topic, "text": format!("What {topic} is."), "recall": format!("Say what {topic} is?") }))).collect();
		let writes = (!calls.is_empty()).then_some(FakeStep::Calls(calls));
		self.agent.push(writes.into_iter().chain([FakeStep::Text("Done.".to_owned())]).collect());
	}

	/// The jobs that ran on the agent: their tools and what each was asked.
	fn jobs(&self) -> Vec<(Vec<String>, String)> {
		let sent = self.agent.sent();
		let opens = sent.iter().filter(|m| m["type"].as_str() == Some("open"));
		opens
			.map(|open| {
				let tools = open["tools"].items().iter().filter_map(|t| t["name"].as_str().map(str::to_owned)).collect();
				let asked = sent.iter().find(|m| m["type"].as_str() == Some("send") && m["session"] == open["session"]).map(|m| m["content"][0]["text"].str_or_empty().to_owned());
				(tools, asked.unwrap_or_default())
			})
			.collect()
	}

	fn note_file(&self, name: &str) -> String {
		std::fs::read_to_string(self.vault.join("CSE 21").join(name)).unwrap()
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

/// Gives any job started a moment to run.
async fn settle() {
	clock::sleep(100).await;
}

/// Waits until the lesson's pass is marked sent.
async fn sent(f: &Fixture, chat_id: &str) {
	for _ in 0..2000 {
		if f.passes()[chat_id].as_str().is_some() {
			return;
		}
		clock::sleep(5).await;
	}
	panic!("the pass was never marked sent");
}

#[tokio::test]
async fn a_block_with_no_grouping_on_its_way_goes_as_a_job_of_its_own_at_once() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	let chat = f.lesson(&["t1", "t2"]);
	f.will_write(&["t1", "t2"]);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	let (tools, block) = f.jobs().remove(0);
	assert_eq!(tools, ["write_vault_note"]);
	assert!(block.contains("[Vault notes] One write_vault_note per idea") && block.contains("Binary search") && block.contains(r#"wrong: "Question on t1 a?""#), "{block}");
	assert!(f.note_file("Binary search.md").contains("What t1 is."));
	let record = f.app.stores.vault_notes.read();
	assert_eq!(record["notes"]["t1"]["mistakeIds"].items().len(), 0, "the agent sent no mistake, so none is marked");

	queue_lesson(&f.app, &chat);
	settle().await;
	assert_eq!(f.jobs().len(), 1, "sent once");
}

#[tokio::test]
async fn a_long_block_sent_on_its_own_gets_a_step_for_every_topic() {
	let names: Vec<(String, String)> = (1..=30).map(|n| (format!("t{n}"), format!("Topic {n}"))).collect();
	let topics: Vec<(&str, &str)> = names.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
	let ids: Vec<&str> = topics.iter().map(|(id, _)| *id).collect();
	let f = Fixture::new(&topics);
	let used = FakeStep::Usage(Usage { input: 900, cached: 700, written: 0, output: 60 });
	let write = |id: &str| FakeStep::Tool { name: "write_vault_note".to_owned(), args: json!({ "topic_id": id, "text": format!("What {id} is."), "recall": format!("Say what {id} is?") }) };
	f.agent.push(ids.iter().flat_map(|id| [used.clone(), write(id)]).chain([used.clone(), FakeStep::Text("Done.".to_owned())]).collect());
	let chat = f.lesson(&ids);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	assert!(f.note_file("Topic 30.md").contains("What t30 is."), "the last note is written too");
}

#[tokio::test]
async fn an_answer_on_a_path_topic_earns_the_note_of_the_graph_topic_of_its_name() {
	let f = Fixture::new(&[("tpc_sets", "Sets")]);
	let path = json!({ "goal": "math", "topics": [{ "id": "pth_sets", "name": "sets", "covers": "Unions." }, { "id": "pth_maps", "name": "Maps", "covers": "Keys." }] });
	let with_path = |record: &Json| {
		let mut next = record.clone();
		next.try_set("path", path).unwrap();
		next
	};
	f.app.stores.spaces.rewrite_space(&f.space_id, with_path).unwrap();
	let ungraphed = f.lesson(&["pth_maps"]);
	queue_lesson(&f.app, &ungraphed);
	settle().await;
	assert!(f.jobs().is_empty(), "a path topic the Graph does not have yet earns no note");

	let chat = f.lesson(&["pth_sets", "tpc_sets"]);
	f.will_write(&["tpc_sets"]);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	let (_, block) = f.jobs().remove(0);
	assert!(block.contains(r#"wrong: "Question on pth_sets a?""#) && block.contains(r#"wrong: "Question on tpc_sets a?""#), "{block}");
	assert!(f.note_file("Sets.md").contains("What tpc_sets is."));
	let view = lesson_vault_notes(&f.app, &chat).unwrap().unwrap();
	assert_eq!(view["pages"].items().len(), 1, "the two are one topic with one note");
}

#[tokio::test]
async fn a_block_waits_while_its_lesson_is_read_into_the_graph() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.will_write(&[]);
	assert!(runs(&f.app).claim(&chat));
	queue_lesson(&f.app, &chat);
	settle().await;
	assert!(f.jobs().is_empty(), "the reading asks for a grouping, which the block rides");
	runs(&f.app).release(&chat);
	send_waiting(&f.app);
	sent(&f, &chat).await;
	assert_eq!(f.jobs().len(), 1, "the reading wrote nothing, so no grouping came and the block went on its own");
}

#[tokio::test]
async fn the_grouping_takes_the_block_and_a_failed_run_waits_before_it_is_offered_again() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &chat);
	send_waiting(&f.app);
	settle().await;
	assert!(f.jobs().is_empty() && f.passes()[chat.as_str()].is_null(), "nothing was sent on its own");

	let taken = take_block(&f.app, &f.space_id).await.expect("the grouping takes the block");
	assert!(taken.riding().block.contains("Binary search"));
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "taken once");
	taken.done(&f.app, false);
	assert!(f.passes()[chat.as_str()].is_null());
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "a failed run waits before it is offered again");
}

#[tokio::test]
async fn a_grouping_that_carried_the_block_marks_the_lesson_sent() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &chat);
	take_block(&f.app, &f.space_id).await.unwrap().done(&f.app, true);
	assert!(f.passes()[chat.as_str()].as_str().is_some());
}

#[tokio::test]
async fn an_answer_with_no_topic_yet_is_sent_once_when_it_has_one() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1", "t2"]);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &chat);
	let first = take_block(&f.app, &f.space_id).await.unwrap();
	let block = first.riding().block;
	assert!(block.contains("Question on t1") && !block.contains("Question on t2"), "{block}");
	first.done(&f.app, true);
	queue_lesson(&f.app, &chat);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "the second answer still has no topic");

	put_topics(&f.app, &f.space_id, &[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	queue_lesson(&f.app, &chat);
	let second = take_block(&f.app, &f.space_id).await.expect("its topic came after the first pass");
	let block = second.riding().block;
	assert!(block.contains("Question on t2") && !block.contains("Question on t1"), "only the answer not sent yet goes: {block}");
	second.done(&f.app, true);
	queue_lesson(&f.app, &chat);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "each answer is sent once");
}

#[tokio::test]
async fn an_answer_graded_after_the_pass_is_sent_once_it_has_its_grade() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	let chat = f.lesson(&["t1"]);
	let answer = json!({ "kind": "explain", "answer": "Because.", "questionText": "Why must two share a box?", "answeredAt": time::iso(clock::now_ms()) });
	f.add_messages(
		&chat,
		vec![
			json!({ "role": "assistant", "id": "m-explain", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "nodeId": "t2", "question": "?" } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": "e1", "toolName": "explain", "details": answer, "isError": false, "timestamp": clock::now_ms() }),
		],
	);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &chat);
	let first = take_block(&f.app, &f.space_id).await.unwrap();
	let block = first.riding().block;
	assert!(block.contains("Question on t1") && !block.contains("Pigeonhole"), "{block}");
	first.done(&f.app, true);
	queue_lesson(&f.app, &chat);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "an answer with no grade earns no pass");

	f.add_messages(
		&chat,
		vec![
			json!({ "role": "assistant", "id": "m-grade", "content": [{ "type": "toolCall", "id": "g1", "name": "grade_answer", "arguments": { "toolCallId": "e1", "outcome": "wrong" } }], "timestamp": clock::now_ms() }),
			json!({ "role": "toolResult", "toolCallId": "g1", "toolName": "grade_answer", "details": { "part": "grade_answer", "targetCallId": "e1", "outcome": "wrong" }, "isError": false, "timestamp": clock::now_ms() }),
		],
	);
	queue_lesson(&f.app, &chat);
	let second = take_block(&f.app, &f.space_id).await.expect("the grade came after the first pass");
	let block = second.riding().block;
	assert!(block.contains(r#"wrong: "Why must two share a box?""#) && !block.contains("Question on t1"), "only the answer not sent yet goes: {block}");
	second.done(&f.app, true);
	queue_lesson(&f.app, &chat);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "each answer is sent once");
}

#[tokio::test]
async fn a_lesson_whose_reply_still_runs_waits_while_the_others_are_sent() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	let (writing, ended) = (f.lesson(&["t1"]), f.lesson(&["t2"]));
	f.grouping_on_its_way();
	let turn = begin_turn(&f.app, &writing, TurnCause::Message).unwrap();
	queue_lesson(&f.app, &writing);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "what the reply grades is not saved yet");
	queue_lesson(&f.app, &ended);
	let taken = take_block(&f.app, &f.space_id).await.expect("the other lesson's reply has ended");
	let block = taken.riding().block;
	assert!(block.contains("Question on t2") && !block.contains("Question on t1"), "{block}");
	taken.done(&f.app, true);
	assert!(f.passes()[writing.as_str()].is_null() && f.passes()[ended.as_str()].as_str().is_some());

	drop(turn);
	let block = take_block(&f.app, &f.space_id).await.expect("the lesson kept waiting for its reply").riding().block;
	assert!(block.contains("Question on t1") && !block.contains("Question on t2"), "{block}");
}

#[tokio::test]
async fn a_note_out_of_sight_in_a_vault_past_the_limit_is_not_asked_for_again() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	let first = f.lesson(&["t1"]);
	f.will_write(&["t1"]);
	queue_lesson(&f.app, &first);
	sent(&f, &first).await;
	// More notes than are read, in a folder that is read before the space's.
	let many = f.vault.join("A many");
	std::fs::create_dir_all(&many).unwrap();
	for n in 0..=5_000 {
		std::fs::File::create(many.join(format!("{n}.md"))).unwrap();
	}
	std::fs::rename(f.vault.join("CSE 21/Binary search.md"), f.vault.join("CSE 21/Bisect.md")).unwrap();
	minute_check(&f.app);

	let second = f.lesson(&["t1", "t2"]);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &second);
	let block = take_block(&f.app, &f.space_id).await.expect("the other topic has a note to write").riding().block;
	assert!(block.contains("Question on t2") && !block.contains("Question on t1"), "{block}");
}

#[tokio::test]
async fn a_note_the_learner_deleted_is_not_offered_as_a_link() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole"), ("t3", "Graphs")]);
	let first = f.lesson(&["t1"]);
	f.will_write(&["t1"]);
	queue_lesson(&f.app, &first);
	sent(&f, &first).await;
	f.grouping_on_its_way();
	for (topic, deleted, links) in [("t2", false, "links: Binary search\n"), ("t3", true, "links: none\n")] {
		if deleted {
			std::fs::remove_file(f.vault.join("CSE 21/Binary search.md")).unwrap();
			minute_check(&f.app);
		}
		let lesson = f.lesson(&[topic]);
		queue_lesson(&f.app, &lesson);
		let taken = take_block(&f.app, &f.space_id).await.expect("the topic has a note to write");
		let block = taken.riding().block;
		assert!(block.contains(links), "{block}");
		taken.done(&f.app, true);
	}
}

#[tokio::test]
async fn the_note_that_matches_a_topic_is_offered_as_a_link_before_newer_ones() {
	let others = ["Sets", "Binary search tree", "Graphs", "Parity", "Primes", "Trees", "Hashing"];
	let ids: Vec<String> = (1..=others.len()).map(|n| format!("t{n}")).collect();
	let topics: Vec<(&str, &str)> = ids.iter().map(String::as_str).zip(others).chain([("t9", "Binary search")]).collect();
	let f = Fixture::new(&topics);
	for id in &ids {
		let lesson = f.lesson(&[id]);
		f.will_write(&[id]);
		queue_lesson(&f.app, &lesson);
		sent(&f, &lesson).await;
	}
	f.grouping_on_its_way();
	let lesson = f.lesson(&["t9"]);
	queue_lesson(&f.app, &lesson);
	let taken = take_block(&f.app, &f.space_id).await.expect("the topic has a note to write");
	let block = taken.riding().block;
	assert!(block.contains("links: Binary search tree, Hashing, Trees, Primes, Parity, Graphs\n"), "{block}");
	taken.done(&f.app, true);
}

#[tokio::test]
async fn a_learners_long_note_is_offered_behind_many_short_ones_of_godspeed() {
	let f = Fixture::new(&[("t1", "Eigenvalues")]);
	for n in 1..=9 {
		gs_base::fsx::write_text_atomic(&f.vault.join(format!("Short {n}.md")), &format!("---\ngodspeed: tpc_{n}\n---\nEigenvalues, eigenvalues.")).unwrap();
	}
	let words: Vec<String> = (0..400).map(|n| format!("word{n}")).collect();
	gs_base::fsx::write_text_atomic(&f.vault.join("Lecture 14.md"), &format!("{} eigenvalues", words.join(" "))).unwrap();
	minute_check(&f.app);
	f.grouping_on_its_way();
	let lesson = f.lesson(&["t1"]);
	queue_lesson(&f.app, &lesson);
	let block = take_block(&f.app, &f.space_id).await.expect("the topic has a note to write").riding().block;
	assert!(block.contains("yours, maybe covering: Lecture 14.md \"word0 word1"), "{block}");
}

#[tokio::test]
async fn the_handed_over_note_on_the_blocks_topic_is_offered_first() {
	let f = Fixture::new(&[("t1", "Eigenvalues")]);
	for (name, text) in [("A", "Rice."), ("B", "Bread."), ("C", "Soup."), ("Lecture 4", "Eigenvalues scale a vector.")] {
		gs_base::fsx::write_text_atomic(&f.vault.join(format!("{name}.md")), &format!("---\ngodspeed: keep\n---\n{text}")).unwrap();
	}
	minute_check(&f.app);
	f.grouping_on_its_way();
	let lesson = f.lesson(&["t1"]);
	queue_lesson(&f.app, &lesson);
	let block = take_block(&f.app, &f.space_id).await.expect("the topic has a note to write").riding().block;
	assert!(block.ends_with("covered_by its path:\n   Lecture 4.md \"Lecture 4\"\n   A.md \"A\"\n   B.md \"B\"\n"), "{block}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_learners_note_is_offered_as_a_link_by_the_name_it_has_on_disk() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	for name in ["Binary search?.md", "Binary search #2.md"] {
		gs_base::fsx::write_text_atomic(&f.vault.join(name), "Binary search halves the range.").unwrap();
	}
	minute_check(&f.app);
	f.grouping_on_its_way();
	let lesson = f.lesson(&["t1"]);
	queue_lesson(&f.app, &lesson);
	let taken = take_block(&f.app, &f.space_id).await.expect("the topic has a note to write");
	let block = taken.riding().block;
	assert!(block.contains("links: Binary search? (yours)\n"), "{block}");
	taken.done(&f.app, true);
}

#[tokio::test]
async fn a_lesson_moved_while_its_notes_wait_is_sent_for_its_new_space() {
	// The new space may have the topics already, or get them once the lesson is read into its graph.
	for topics_at_once in [true, false] {
		let f = Fixture::new(&[("t1", "Binary search")]);
		let chat = f.lesson(&["t1"]);
		f.grouping_on_its_way();
		queue_lesson(&f.app, &chat);
		let other = f.app.stores.spaces.create_space(&json!({ "name": "CSE 30" })).unwrap()["id"].as_str().unwrap().to_owned();
		if topics_at_once {
			put_topics(&f.app, &other, &[("t1", "Binary search")]);
		}
		f.app.stores.chats.set_chat_space(&chat, Some(&other), &[]).unwrap();
		f.will_write(&[]);
		assert!(take_block(&f.app, &f.space_id).await.is_none(), "the old space has nothing to send");
		if !topics_at_once {
			assert!(f.passes()[chat.as_str()].is_null(), "its answers were marked as sent and never were");
			put_topics(&f.app, &other, &[("t1", "Binary search")]);
			queue_lesson(&f.app, &chat);
		}
		sent(&f, &chat).await;
		let jobs = f.jobs();
		assert_eq!(jobs.len(), 1);
		assert!(jobs[0].1.contains("Space CSE 30") && jobs[0].1.contains("Question on t1"), "{}", jobs[0].1);
	}
}

#[tokio::test]
async fn notes_that_cannot_be_written_now_are_not_marked_as_sent() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.grouping_on_its_way();
	queue_lesson(&f.app, &chat);
	f.close(true);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "the space is closed");
	assert!(f.passes()[chat.as_str()].is_null());
	f.close(false);

	queue_lesson(&f.app, &chat);
	f.pick(false);
	assert!(take_block(&f.app, &f.space_id).await.is_none(), "no folder is picked");
	assert!(f.passes()[chat.as_str()].is_null());
	f.pick(true);

	queue_lesson(&f.app, &chat);
	assert!(take_block(&f.app, &f.space_id).await.is_some(), "the answers were lost");
}

/// Writes the topic's note with a pass's own tool.
async fn write_with(tool: Arc<dyn Tool>, topic: &str) -> Result<Json, String> {
	let args = json!({ "topic_id": topic, "text": format!("What {topic} is.") });
	tool.execute(args, ToolContext { tool_call_id: topic.to_owned(), abort: Abort::new() }).await
}

#[tokio::test]
async fn notes_refused_while_their_pass_runs_are_sent_again() {
	for (unlinked, back_in_time) in [(false, true), (true, true), (false, false)] {
		let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
		let chat = f.lesson(&["t1", "t2"]);
		let usable = |usable: bool| if unlinked { f.pick(usable) } else { f.close(!usable) };
		f.grouping_on_its_way();
		queue_lesson(&f.app, &chat);
		let taken = take_block(&f.app, &f.space_id).await.expect("the grouping takes the block");
		write_with(taken.riding().tool, "t1").await.unwrap();
		usable(false);
		write_with(taken.riding().tool, "t2").await.unwrap_err();
		taken.done(&f.app, true);
		assert!(f.passes()[chat.as_str()].is_null(), "marked as sent with a note missing");

		let _after_the_wait = clock::hold_on_this_thread(clock::now_ms() + 11 * 60_000);
		if !back_in_time {
			let mut events = f.app.events.subscribe();
			assert!(take_block(&f.app, &f.space_id).await.is_none(), "nothing is sent for a closed space");
			assert!(events.try_recv().is_ok_and(|event| event.kind == EventKind::VaultNotesChanged), "the lesson end still says its notes are being saved");
		}
		usable(true);
		if !back_in_time {
			queue_lesson(&f.app, &chat);
		}
		let again = take_block(&f.app, &f.space_id).await.expect("the refused note was lost");
		for topic in ["t1", "t2"] {
			write_with(again.riding().tool, topic).await.unwrap();
		}
		again.done(&f.app, true);
		assert!(f.passes()[chat.as_str()].as_str().is_some());
		assert!(f.note_file("Pigeonhole.md").contains("What t2 is."));
		assert_eq!(std::fs::read_dir(f.vault.join("CSE 21")).unwrap().count(), 3, "one file per topic and the Base file");
	}
}

#[tokio::test]
async fn leaving_a_lesson_sends_it_once() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.will_write(&[]);
	lesson_left(&f.app, Some(&format!("/chat/{chat}")), Some(&format!("/chat/{chat}")));
	lesson_left(&f.app, Some("/progress"), Some("/home"));
	settle().await;
	assert!(f.passes()[chat.as_str()].is_null(), "still in the lesson, or never in one");
	lesson_left(&f.app, Some(&format!("/chat/{chat}")), Some("/progress"));
	sent(&f, &chat).await;
	assert_eq!(f.jobs().len(), 1);
}

#[tokio::test]
async fn a_terminals_sitting_is_sent_once_when_its_last_terminal_leaves() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	let chat = f.lesson(&["t1"]);
	f.will_write(&[]);
	let first = open_terminal_view(&f.app, &chat);
	let second = open_terminal_view(&f.app, &chat);
	f.answer_wrong(&chat, &["t2"], "b");
	drop(first);
	settle().await;
	assert!(f.jobs().is_empty(), "a second terminal still shows the chat, so the sitting goes on");
	drop(second);
	sent(&f, &chat).await;
	let (_, block) = f.jobs().remove(0);
	assert!(block.contains("Binary search") && block.contains("Pigeonhole"), "the sitting's answers go in one pass: {block}");

	// A sitting with nothing new answered sends nothing.
	drop(open_terminal_view(&f.app, &chat));
	settle().await;
	assert_eq!(f.jobs().len(), 1);

	// While the window shows the chat, the window's own leave sends it.
	f.answer_wrong(&chat, &["t1"], "c");
	f.will_write(&[]);
	let page = |path: String| Some(WindowPage { path, space_id: Some(f.space_id.clone()) });
	set_window_page(&f.app, page(format!("/chat/{chat}")));
	drop(open_terminal_view(&f.app, &chat));
	settle().await;
	assert_eq!(f.jobs().len(), 1, "the window still shows the chat");
	set_window_page(&f.app, page("/progress".to_owned()));
	for _ in 0..2000 {
		if f.jobs().len() == 2 {
			break;
		}
		clock::sleep(5).await;
	}
	assert_eq!(f.jobs().len(), 2, "sent once, by the window's leave");

	// While a terminal shows the chat, the window's leave leaves it to the terminal's.
	f.answer_wrong(&chat, &["t2"], "d");
	f.will_write(&[]);
	let terminal = open_terminal_view(&f.app, &chat);
	set_window_page(&f.app, page(format!("/chat/{chat}")));
	set_window_page(&f.app, page("/progress".to_owned()));
	settle().await;
	assert_eq!(f.jobs().len(), 2, "a terminal still shows the chat");
	drop(terminal);
	for _ in 0..2000 {
		if f.jobs().len() == 3 {
			break;
		}
		clock::sleep(5).await;
	}
	assert_eq!(f.jobs().len(), 3, "sent once, by the terminal's leave");
}

#[tokio::test]
async fn a_lesson_found_at_the_start_is_sent_once() {
	let g = Fixture::new(&[("t1", "Binary search")]);
	let found = g.lesson(&["t1"]);
	g.will_write(&[]);
	catch_up(&g.app);
	sent(&g, &found).await;
	catch_up(&g.app);
	settle().await;
	assert_eq!(g.jobs().len(), 1, "found once");
}

#[tokio::test]
async fn no_vault_means_no_pass() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	change_vault(&f.app, &json!({ "path": null })).unwrap();
	let chat = f.lesson(&["t1"]);
	queue_lesson(&f.app, &chat);
	settle().await;
	assert!(f.jobs().is_empty());
}

#[tokio::test]
async fn the_keys_follow_the_record_once_a_day_and_again_after_a_review() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.will_write(&["t1"]);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	minute_check(&f.app);
	assert!(f.note_file("Binary search.md").contains("answered: 0 of 1 right"));
	f.answer_wrong(&chat, &["t1"], "b");
	minute_check(&f.app);
	assert!(f.note_file("Binary search.md").contains("answered: 0 of 1 right"), "once a day: the first check already ran");
	refresh_keys_again(&f.app, &f.space_id);
	minute_check(&f.app);
	assert!(f.note_file("Binary search.md").contains("answered: 0 of 2 right"), "a review asks for the keys again");
}

#[tokio::test]
async fn a_note_that_waits_for_a_missing_folder_is_not_being_saved_once_the_folder_is_unlinked() {
	let f = Fixture::new(&[("t1", "Binary search")]);
	let chat = f.lesson(&["t1"]);
	f.will_write(&["t1"]);
	std::fs::remove_dir(&f.vault).unwrap();
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	let lesson = || lesson_vault_notes(&f.app, &chat).unwrap().unwrap();
	let listed = || space_vault_notes(&f.app, &f.space_id).unwrap().unwrap()["notes"].items().len();
	assert_eq!((lesson()["refused"].as_bool(), lesson()["pages"][0]["saving"].as_bool(), listed()), (Some(true), Some(true), 1));

	f.pick(false);
	assert_eq!((lesson()["refused"].as_bool(), lesson()["pages"].items().len(), listed()), (Some(false), 0, 0));

	std::fs::create_dir(&f.vault).unwrap();
	f.pick(true);
	minute_check(&f.app);
	assert!(f.note_file("Binary search.md").contains("What t1 is."), "the note that waited is written");
}

#[tokio::test]
async fn the_asks_stop_at_three() {
	let f = Fixture::new(&[("t1", "A"), ("t2", "B"), ("t3", "C"), ("t4", "D")]);
	change_vault(&f.app, &json!({ "words": "mine" })).unwrap();
	let chat = f.lesson(&["t1", "t2", "t3", "t4"]);
	f.will_write(&["t1", "t2", "t3", "t4"]);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	assert!(f.jobs()[0].1.contains("Mode: learner adds My words"));

	let view = lesson_vault_notes(&f.app, &chat).unwrap().unwrap();
	assert_eq!(view["pages"].items().len(), 4);
	assert_eq!(view["pages"][0]["kind"].as_str(), Some("godspeed"));
	assert_eq!(view["asks"].items().len(), 3, "at most three asks");
	assert_eq!(view["asks"][0]["maxLength"].as_i64(), Some(600), "each ask says how long the words may be");
}

#[tokio::test]
async fn a_pass_never_brings_back_a_note_the_learner_removed_whatever_it_sends() {
	let f = Fixture::new(&[("t1", "Binary search"), ("t2", "Pigeonhole")]);
	f.app
		.stores
		.vault_notes
		.update(|record| {
			record.get_mut("notes").and_then(Json::as_obj_mut).ok_or("no notes")?.insert("t2", json!({ "title": "Pigeonhole", "state": "removed" }));
			Ok(())
		})
		.unwrap();
	let chat = f.lesson(&["t1", "t2"]);
	let back = ("write_vault_note".to_owned(), json!({ "topic_id": "t2", "text": "Back again.", "asked": true }));
	f.agent.push(vec![FakeStep::Calls(vec![back]), FakeStep::Text("Done.".to_owned())]);
	queue_lesson(&f.app, &chat);
	sent(&f, &chat).await;
	settle().await;
	assert!(!f.vault.join("CSE 21/Pigeonhole.md").exists(), "the pass wrote a removed note again");
	assert_eq!(f.app.stores.vault_notes.read()["notes"]["t2"]["state"].as_str(), Some("removed"));
}
