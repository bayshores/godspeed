//! Questions from earlier, end to end against a stand-in agent (gs-runtime's FakeAgent): which
//! lessons and moments may show one, three a local day per space across lessons, the same question
//! after a reload, a skip that stores nothing, an answer written during a turn that lands before
//! the reply and reaches the agent once as a [From earlier] line, Ask Teacher on one, the
//! refusals, and the kept sentence a row brings back. The app clock is moved, so this file's tests
//! run one at a time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use gs_base::config::Paths;
use gs_base::{clock, ids, time};
use gs_core::messages::input_events::{About, ChatInput, TurnInput};
use gs_core::messages::native_messages::dangling_question_of;
use gs_core::messages::role::is_custom;
use gs_core::session::turn_cause::TurnCause;
use gs_json::{Json, json};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::App;
use gs_services::app::agent_actions::recent_agent_actions;
use gs_services::app::agents::use_runtime;
use gs_services::turns::active_turns::{StartingTurn, begin_turn};
use gs_services::turns::chat_handler::REVIEW_NOT_OPEN;
use gs_services::turns::review::{ReviewReply, answer_review, next_review, skip_review};
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::turn_work::lesson_work;
use gs_services::turns::{answer_approval, every_turn_rules_for, TurnStartOutcome, handle_chat_input, is_turn_running};
use gs_store::graph::Ledger;

const DAY_MS: i64 = 86_400_000;
/// The earlier topics, each answered right 10 days ago with a stored question from earlier.
const EARLIER: [(&str, &str); 4] = [("bayes", "Bayes' rule"), ("eig", "Eigenvalues"), ("gd", "Gradient descent"), ("pca", "PCA")];

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// An app over a fresh folder with one space whose earlier lesson holds four questions from
/// earlier, its lessons run on a stand-in agent, removed when dropped.
struct Fixture {
	app: Arc<App>,
	agent: FakeAgent,
	dir: PathBuf,
	space_id: String,
	turns: Mutex<HashMap<String, StartingTurn>>,
	_one: MutexGuard<'static, ()>,
}

impl Fixture {
	fn new() -> Fixture {
		let one = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
		let dir = std::env::temp_dir().join(format!("gs-review-flow-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning Foundations" })).unwrap()["id"].as_str().unwrap().to_owned();
		let fx = Fixture { app, agent, dir, space_id, turns: Mutex::new(HashMap::new()), _one: one };
		let earlier = fx.lesson(&[]);
		let then = clock::now_ms() - 10 * DAY_MS;
		let mut messages = Vec::new();
		let mut topics = Vec::new();
		for (node, name) in EARLIER {
			let fact = json!({ "id": format!("f_{node}"), "name": name, "statement": name, "createdAt": time::iso(then), "aliases": [], "provenance": [{ "chatId": earlier, "messageId": format!("m-q-{node}") }] });
			fx.app.stores.graphs.append(Some(&fx.space_id), Ledger::Nodes, &fact).unwrap();
			topics.push(json!({ "id": node, "name": name, "members": [format!("f_{node}")] }));
			let right = json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [{ "index": 1, "label": "A", "value": "A" }], "confidence": 80, "answeredAt": time::iso(then) });
			messages.extend([
				json!({ "role": "assistant", "id": format!("m-q-{node}"), "content": [{ "type": "toolCall", "id": format!("q-{node}"), "name": "quiz", "arguments": quiz(node) }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": format!("q-{node}"), "toolName": "quiz", "details": right, "isError": false, "timestamp": then }),
				json!({ "role": "assistant", "id": format!("m-t-{node}"), "content": [{ "type": "toolCall", "id": format!("t-{node}"), "name": "topic_done", "arguments": { "nodeId": node, "review": quiz(node) } }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": format!("t-{node}"), "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": then }),
			]);
		}
		fx.app.stores.graphs.append(Some(&fx.space_id), Ledger::Topics, &json!({ "at": time::iso(then), "topics": topics })).unwrap();
		fx.app.stores.chats.save_messages(&earlier, &messages).unwrap();
		fx
	}

	/// A Study lesson in the space on Regularization and Cross-validation holding `messages`.
	fn lesson(&self, messages: &[Json]) -> String {
		let id = self.app.stores.chats.create_chat("Study for Midterm", Some("study"), Some(&self.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] });
		self.app.stores.chats.save_tree(&id, &tree).unwrap();
		self.app.stores.chats.save_messages(&id, messages).unwrap();
		id
	}

	/// A Study lesson holding `messages` whose turn runs, as while the teacher writes its reply:
	/// questions from earlier show only then.
	fn waiting(&self, messages: &[Json]) -> String {
		let id = self.lesson(messages);
		let guard = begin_turn(&self.app, &id, TurnCause::First).unwrap();
		self.turns.lock().unwrap().insert(id.clone(), guard);
		id
	}

	fn end(&self, chat_id: &str) {
		self.turns.lock().unwrap().remove(chat_id);
	}

	fn messages(&self, chat_id: &str) -> Vec<Json> {
		self.app.stores.chats.get_chat(chat_id).unwrap()["messages"].as_arr().unwrap().clone()
	}

	fn next(&self, chat_id: &str) -> Option<Json> {
		match next_review(&self.app, chat_id).unwrap() {
			ReviewReply::Next(question) => question,
			other => panic!("{other:?}"),
		}
	}

	/// Answers the open question right.
	fn answer(&self, chat_id: &str) -> Json {
		let question = self.next(chat_id).expect("a question from earlier");
		assert_eq!(answer_review(&self.app, chat_id, &question["of"], &graded()).unwrap(), ReviewReply::Done);
		question
	}

	/// The permission question the turn waits on.
	async fn approval(&self, chat_id: &str) -> String {
		for _ in 0..2000 {
			if let Some(id) = lesson_work(&self.app, chat_id).and_then(|w| w.approvals.first().and_then(|card| card["id"].as_str()).map(str::to_owned)) {
				return id;
			}
			clock::sleep(5).await;
		}
		panic!("no permission question came");
	}

	/// The text parts of each turn the agent was sent.
	fn sends(&self) -> Vec<Vec<String>> {
		let sends = self.agent.sent().into_iter().filter(|m| m["type"].as_str() == Some("send"));
		sends.map(|m| m["content"].items().iter().filter_map(|p| p["text"].as_str().map(str::to_owned)).collect()).collect()
	}

	/// The text parts of the last turn the agent was sent, without the learner's rules that close
	/// every turn of a session that goes on.
	fn input(&self, chat_id: &str) -> Vec<String> {
		let mut parts = self.sends().pop().expect("a turn was sent");
		let rules = every_turn_rules_for(&self.app, &self.app.stores.chats.get_chat(chat_id).unwrap(), &self.app.stores.settings.effective_settings().unwrap(), true);
		if parts.last() == Some(&rules) {
			parts.pop();
		}
		parts
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

fn quiz(node: &str) -> Json {
	json!({ "type": "check", "nodeId": node, "question": format!("A question on {node}?"), "options": [{ "label": "A" }, { "label": "B" }], "explanation": "Because A.", "correctAnswer": "A" })
}

fn graded() -> Json {
	json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [{ "index": 1, "label": "A", "value": "A" }], "confidence": 80 })
}

fn user(words: &str, at: i64) -> Json {
	json!({ "role": "user", "id": ids::uuid(), "content": words, "timestamp": at })
}

fn reply(words: &str, at: i64) -> Json {
	json!({ "role": "assistant", "id": ids::uuid(), "content": [{ "type": "text", "text": words }], "timestamp": at })
}

fn topic(question: &Option<Json>) -> Option<&str> {
	question.as_ref().and_then(|q| q["nodeId"].as_str())
}

async fn settled(app: &App, chat_id: &str) {
	for _ in 0..2000 {
		if !is_turn_running(app, chat_id) {
			return;
		}
		clock::sleep(5).await;
	}
	panic!("the turn never settled");
}

fn says(words: &str) -> FakeStep {
	FakeStep::Text(words.to_owned())
}

/// A permission question: the turn waits there until the test answers it.
fn pause() -> FakeStep {
	FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls" }) }
}

async fn send(app: &Arc<App>, chat_id: &str, input: ChatInput) -> TurnStartOutcome {
	handle_chat_input(app, chat_id, TurnInput::Chat(input), Some(SentFrom::Window)).await
}

fn text(words: &str, about: Option<About>) -> ChatInput {
	ChatInput::Text { text: words.to_owned(), attachments: None, about }
}

#[tokio::test]
async fn the_window_opens_at_a_sittings_start_and_after_his_first_input_on_a_return() {
	let fx = Fixture::new();
	let now = clock::now_ms();
	let starting = fx.waiting(&[user("Study for Midterm", now)]);
	let first = fx.next(&starting).expect("the first reply not landed");
	assert_eq!(first, json!({ "of": { "chatId": first["of"]["chatId"], "messageId": "m-t-bayes", "toolCallId": "t-bayes" }, "nodeId": "bayes", "topic": "Bayes' rule", "quiz": { "question": "A question on bayes?", "options": [{ "label": "A" }, { "label": "B" }], "correctAnswer": "A", "explanation": "Because A." } }));
	let replied = fx.waiting(&[user("Study for Midterm", now - 60_000), reply("Here is Regularization.", now)]);
	assert_eq!(fx.next(&replied), None, "the reply landed");
	let returned = fx.waiting(&[user("Study for Midterm", now - DAY_MS), reply("Here is Regularization.", now - DAY_MS), user("I am back.", now)]);
	assert!(fx.next(&returned).is_some(), "his first input on a return");
	fx.end(&starting);
	assert_eq!(fx.next(&starting), None, "no turn runs");
	let teach = fx.app.stores.chats.create_chat("Sets", Some("teach"), Some(&fx.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let _teach_guard = begin_turn(&fx.app, &teach, TurnCause::First).unwrap();
	assert_eq!(fx.next(&teach), None, "Study lessons only");
	assert_eq!(next_review(&fx.app, "chat_gone").unwrap(), ReviewReply::UnknownLesson);
}

#[test]
fn three_a_day_across_two_lessons_and_a_reload_shows_the_same_question() {
	let fx = Fixture::new();
	let now = clock::now_ms();
	let (a, b) = (fx.waiting(&[user("Study", now)]), fx.waiting(&[user("Study", now)]));
	assert_eq!(fx.next(&a), fx.next(&a), "a reload shows the same question");
	assert_eq!(topic(&Some(fx.answer(&a))), Some("bayes"));
	assert_eq!(topic(&Some(fx.answer(&a))), Some("eig"));
	assert_eq!(topic(&Some(fx.answer(&b))), Some("gd"), "the other lesson goes on where this one stopped");
	assert_eq!(fx.next(&b), None, "three today in this space; PCA waits");
	assert_eq!(fx.next(&a), None);
	let markers: Vec<Json> = fx.messages(&a).into_iter().filter(|m| is_custom(m, "review")).collect();
	assert_eq!(markers.len(), 2);
	let details = &markers[0]["details"];
	assert_eq!(details["answer"]["correct"], json!(true));
	assert!(details["quickCheck"].is_null(), "an answer in the lesson shows there, unlike one on a Quick check");
	let stamped = details["answer"]["answeredAt"].as_str().and_then(time::parse_date).unwrap();
	assert!((clock::now_ms() - stamped).abs() < 60_000, "stamped with the server's clock");
	assert_eq!(details["sitting"], json!(time::iso(now)), "the sitting began with his first message");
}

#[test]
fn a_skip_stores_nothing_and_passes_the_question_by() {
	let fx = Fixture::new();
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let first = fx.next(&id).unwrap();
	let before = fx.messages(&id);
	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::Done);
	assert_eq!(fx.messages(&id), before, "nothing stored");
	assert_eq!(topic(&fx.next(&id)), Some("eig"));
	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::NotOpen, "no longer the open one");
	assert_eq!(answer_review(&fx.app, &id, &first["of"], &graded()).unwrap(), ReviewReply::NotOpen);
	let other = fx.waiting(&[user("Study", clock::now_ms())]);
	assert_eq!(topic(&fx.next(&other)), Some("bayes"), "a skip belongs to its lesson's sitting");
}

#[test]
fn the_question_on_screen_stays_answerable_after_the_picks_moved() {
	let fx = Fixture::new();
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let first = fx.next(&id).unwrap();
	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::Done);
	let second = fx.next(&id).unwrap();
	assert_eq!(second["nodeId"], json!("eig"));
	// Nobody writes anything while he leaves it on screen, so the next pick forgets the sitting's
	// skips and is Bayes' rule again.
	clock::advance(31 * 60_000);
	assert_eq!(topic(&fx.next(&id)), Some("bayes"));
	assert_eq!(answer_review(&fx.app, &id, &second["of"], &graded()).unwrap(), ReviewReply::Done, "the question he answered is still due");
	assert_eq!(fx.messages(&id).iter().filter(|m| is_custom(m, "review")).count(), 1);
}

#[test]
fn a_skipped_question_never_takes_the_place_of_the_one_on_screen() {
	// A second question on Bayes' rule: a topic asks one at a time.
	let fx = Fixture::new();
	let then = clock::now_ms() - 10 * DAY_MS;
	fx.lesson(&[
		json!({ "role": "assistant", "id": "m-t-again", "content": [{ "type": "toolCall", "id": "t-again", "name": "topic_done", "arguments": { "nodeId": "bayes", "review": quiz("bayes") } }], "timestamp": then }),
		json!({ "role": "toolResult", "toolCallId": "t-again", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": then }),
	]);
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let first = fx.next(&id).unwrap();
	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::Done);
	let second = fx.next(&id).unwrap();
	assert_eq!((first["nodeId"].as_str(), second["nodeId"].as_str()), (Some("bayes"), Some("bayes")));
	assert_ne!(first["of"], second["of"]);
	clock::advance(31 * 60_000);
	assert_eq!(answer_review(&fx.app, &id, &second["of"], &graded()).unwrap(), ReviewReply::Done, "the topic's other question is on screen");

	// One question left for the day.
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	fx.answer(&id);
	let third = fx.next(&id).unwrap();
	assert_eq!(skip_review(&fx.app, &id, &third["of"]).unwrap(), ReviewReply::Done);
	let last = fx.next(&id).unwrap();
	assert_ne!(third["nodeId"], last["nodeId"]);
	clock::advance(31 * 60_000);
	assert_eq!(answer_review(&fx.app, &id, &last["of"], &graded()).unwrap(), ReviewReply::Done, "the day's last question is on screen");
}

#[test]
fn a_skip_ends_with_its_sitting() {
	let fx = Fixture::new();
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let first = fx.next(&id).unwrap();
	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::Done);
	let second = fx.next(&id).unwrap();
	clock::advance(31 * 60_000);
	assert_eq!(skip_review(&fx.app, &id, &second["of"]).unwrap(), ReviewReply::Done);
	assert_eq!(fx.next(&id), Some(first.clone()), "a skip in a new sitting leaves the old one's behind");

	assert_eq!(skip_review(&fx.app, &id, &first["of"]).unwrap(), ReviewReply::Done);
	clock::advance(31 * 60_000);
	let back = [fx.messages(&id), vec![user("I am back.", clock::now_ms())]].concat();
	fx.app.stores.chats.save_messages(&id, &back).unwrap();
	assert_eq!(fx.next(&id), Some(first), "he wrote again after the gap, and both skips are over");
}

#[test]
fn the_refusals() {
	let fx = Fixture::new();
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let open = fx.next(&id).unwrap();
	let other = json!({ "chatId": open["of"]["chatId"], "toolCallId": "t-none" });
	assert_eq!(answer_review(&fx.app, &id, &other, &graded()).unwrap(), ReviewReply::NotOpen);
	for answer in [json!({ "kind": "quiz", "answers": [] }), json!({ "kind": "quiz", "answers": [{ "label": "A" }] }), json!({ "kind": "ask", "dontKnow": true }), json!({ "kind": "quiz", "dismissed": true, "dontKnow": true })] {
		assert_eq!(answer_review(&fx.app, &id, &open["of"], &answer).unwrap(), ReviewReply::NotAnAnswer, "{answer:?}");
	}
	assert_eq!(answer_review(&fx.app, "chat_gone", &open["of"], &graded()).unwrap(), ReviewReply::UnknownLesson);
	assert_eq!(skip_review(&fx.app, "chat_gone", &open["of"]).unwrap(), ReviewReply::UnknownLesson);
	let dont_know = json!({ "kind": "quiz", "dontKnow": true, "answers": [] });
	assert_eq!(answer_review(&fx.app, &id, &open["of"], &dont_know).unwrap(), ReviewReply::Done, "I don't know is an answer");
	let feed = recent_agent_actions(&fx.app);
	assert_eq!((feed[0]["label"].as_str(), feed[0]["target"]["id"].as_str()), (Some("Didn't know"), Some(id.as_str())), "the activity feed counts it like any quiz answer");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_during_a_turn_lands_before_the_reply_and_reaches_the_agent_once() {
	let fx = Fixture::new();
	let id = fx.lesson(&[]);
	fx.agent.push(vec![pause(), says("A penalty makes large weights cost something.")]);
	assert_eq!(send(&fx.app, &id, text("Teach me Regularization.", None)).await, TurnStartOutcome::Accepted);
	let approval = fx.approval(&id).await;
	let question = fx.answer(&id);
	assert!(answer_approval(&fx.app, &id, &approval, true, None, None));
	settled(&fx.app, &id).await;
	let record = fx.messages(&id);
	let marker = record.iter().position(|m| is_custom(m, "review")).unwrap();
	let answer = record.iter().position(|m| m["role"].as_str() == Some("assistant")).unwrap();
	assert!(marker < answer, "the answer sits before the turn's reply");
	assert_eq!(question["nodeId"], json!("bayes"));
	assert_eq!(fx.next(&id), None, "the reply landed");

	fx.agent.push(vec![says("Because the loss adds it.")]);
	assert_eq!(send(&fx.app, &id, text("Why does it cost something?", None)).await, TurnStartOutcome::Accepted);
	settled(&fx.app, &id).await;
	assert_eq!(fx.input(&id), ["[From earlier] Bayes' rule right, sure 4 of 5.", "Why does it cost something?"], "the line and his words; the marker itself never reaches the agent");

	fx.agent.push(vec![says("Then we split the data.")]);
	assert_eq!(send(&fx.app, &id, text("And then?", None)).await, TurnStartOutcome::Accepted);
	settled(&fx.app, &id).await;
	let told = fx.sends().concat().iter().filter(|p| p.contains("[From earlier]")).count();
	assert_eq!(told, 1, "told once");
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_teacher_sends_the_open_question_whole_and_refuses_another() {
	let fx = Fixture::new();
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	let open = fx.next(&id).unwrap();
	fx.end(&id);
	let not_open = About::Review { of: json!({ "chatId": open["of"]["chatId"], "toolCallId": "t-none" }), picked: vec![] };
	assert_eq!(send(&fx.app, &id, text("Is it A?", Some(not_open))).await, TurnStartOutcome::Refused(REVIEW_NOT_OPEN.to_owned()));
	let ask = About::Review { of: json!({ "chatId": open["of"]["chatId"], "toolCallId": open["of"]["toolCallId"] }), picked: vec!["B".into()] };
	fx.agent.push(vec![says("Think about what the question asks.")]);
	assert_eq!(send(&fx.app, &id, text("Is it A?", Some(ask))).await, TurnStartOutcome::Accepted);
	settled(&fx.app, &id).await;
	let input = fx.input(&id);
	let note = input.iter().find(|t| t.starts_with("[From earlier] He asked")).expect("the note");
	assert_eq!(note, "[From earlier] He asked about this question from earlier before answering; it stays open and godspeed grades his answer. Bayes' rule: A question on bayes? Options: A. B; B. A. He picked B so far. Explanation: Because A. Answer his question without giving the answer away, and end your turn.");
	assert_eq!(fx.next(&id), Some(open.clone()), "the reply landed, and a reload still shows the question it asked about");
	assert_eq!(answer_review(&fx.app, &id, &open["of"], &graded()).unwrap(), ReviewReply::Done, "it stays open to answer");
	assert_eq!(fx.next(&id), None, "answered, so the window rule decides again");
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_teacher_while_the_teachers_question_waits_behind_it_keeps_that_question_open() {
	let fx = Fixture::new();
	let id = fx.lesson(&[]);
	// The question from earlier shows while the turn runs; the teacher's quiz then lands behind it.
	fx.agent.push(vec![pause(), FakeStep::Tool { name: "quiz".to_owned(), args: quiz("reg") }]);
	assert_eq!(send(&fx.app, &id, text("Study", None)).await, TurnStartOutcome::Accepted);
	let approval = fx.approval(&id).await;
	let open = fx.next(&id).expect("a question from earlier");
	assert!(answer_approval(&fx.app, &id, &approval, true, None, None));
	settled(&fx.app, &id).await;
	let teacher = dangling_question_of(&fx.messages(&id)).expect("the teacher's question").tool_call_id;

	let ask = About::Review { of: json!({ "chatId": open["of"]["chatId"], "toolCallId": open["of"]["toolCallId"] }), picked: vec![] };
	fx.agent.push(vec![says("Think about what the question asks.")]);
	assert_eq!(send(&fx.app, &id, text("Why?", Some(ask))).await, TurnStartOutcome::Accepted);
	settled(&fx.app, &id).await;
	assert_eq!(dangling_question_of(&fx.messages(&id)).map(|d| d.tool_call_id), Some(teacher), "the teacher's question still waits");
	let input = fx.input(&id);
	assert_eq!(input.len(), 2, "the session that asked goes on with only the note and his words, nothing about its question: {input:?}");
	assert!(input[0].starts_with("[From earlier] He asked about this question from earlier"), "the note still rides with it");
	assert_eq!(input[1], "Why?");
}

/// A lesson where he kept two sentences on Bayes' rule on the day of `then`, the first up to an hour
/// before the second.
fn kept_on_bayes(then: i64) -> Vec<Json> {
	let keep_quiz = |id: &str, at: i64, keep: Json| {
		let mut args = quiz("bayes");
		args.as_obj_mut().unwrap().insert("keep", keep);
		let right = json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [{ "index": 1, "label": "A", "value": "A" }], "answeredAt": time::iso(at) });
		[
			json!({ "role": "assistant", "id": format!("m-{id}"), "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": args }], "timestamp": at }),
			json!({ "role": "custom", "customType": "keep-check", "content": "", "display": false, "details": { "quizCallId": id, "keep": "shown", "fits": true, "phrase": true }, "timestamp": at }),
			json!({ "role": "toolResult", "toolCallId": id, "toolName": "quiz", "details": right, "isError": false, "timestamp": at }),
		]
	};
	let first = json!({ "text": "Divide by everyone who got an A.", "fits": "A sieve fits one part.", "stops": "It stops at rates.", "phrase": "A over all A" });
	// Answers on two days would count as two sittings and raise the topic above the others, so in
	// the hour after midnight the first stays on the day of `then`.
	let day_began = time::local(then).start_of_day().unwrap().timestamp().as_millisecond();
	[keep_quiz("k1", day_began.max(then - 3_600_000), first), keep_quiz("k2", then, json!({ "text": "The base rate weighs in." }))].concat()
}

fn last_row(fx: &Fixture, chat_id: &str) -> Json {
	fx.messages(chat_id).into_iter().rfind(|m| is_custom(m, "review")).unwrap()["details"].clone()
}

#[test]
fn a_question_from_earlier_brings_back_the_sentence_he_kept_shown_longest_ago() {
	let fx = Fixture::new();
	let kept_in = fx.lesson(&kept_on_bayes(clock::now_ms() - 10 * DAY_MS));
	let id = fx.waiting(&[user("Study", clock::now_ms())]);
	assert_eq!(topic(&Some(fx.answer(&id))), Some("bayes"));
	let first = json!({ "of": { "chatId": kept_in, "messageId": "m-k1", "toolCallId": "k1" }, "text": "Divide by everyone who got an A.", "phrase": "A over all A" });
	assert_eq!(last_row(&fx, &id)["kept"], first, "kept first, never the analogy lines");
	assert_eq!(topic(&Some(fx.answer(&id))), Some("eig"));
	assert!(last_row(&fx, &id).get("kept").is_none(), "a topic with no kept sentence");

	clock::advance(10 * DAY_MS);
	let later = fx.waiting(&[user("Study", clock::now_ms())]);
	let bayes = loop {
		let question = fx.next(&later).expect("Bayes' rule comes back");
		if question["nodeId"] == json!("bayes") {
			break question;
		}
		assert_eq!(skip_review(&fx.app, &later, &question["of"]).unwrap(), ReviewReply::Done);
	};
	assert_eq!(answer_review(&fx.app, &later, &bayes["of"], &graded()).unwrap(), ReviewReply::Done);
	assert_eq!(last_row(&fx, &later)["kept"]["text"], json!("The base rate weighs in."), "the other one was shown longer ago");
}

#[test]
fn path_topics_and_no_space_study_lessons_surface_spaced_reviews() {
	let fx = Fixture::new();
	let then = clock::now_ms() - 10 * DAY_MS;
	let right = json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [{ "index": 1, "label": "A", "value": "A" }], "confidence": 80, "answeredAt": time::iso(then) });

	// 1. A goal space with a learning path (no extracted graph topics): path topics still review.
	let path_space = fx
		.app
		.stores
		.spaces
		.create_space(&json!({
			"name": "Backend",
			"path": { "goal": "backend dev", "topics": [{ "id": "pth_http", "name": "HTTP", "covers": "Methods and codes." }] }
		}))
		.unwrap();
	let path_space_id = path_space["id"].as_str().unwrap().to_owned();
	let pth_id = fx.app.stores.spaces.get_space(&path_space_id).unwrap()["path"]["topics"][0]["id"].as_str().unwrap().to_owned();
	let earlier_path = fx.app.stores.chats.create_chat("Study: HTTP", Some("study"), Some(&path_space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app
		.stores
		.chats
		.save_messages(
			&earlier_path,
			&[
				json!({ "role": "assistant", "id": "mp-q", "content": [{ "type": "toolCall", "id": "qp-1", "name": "quiz", "arguments": quiz(&pth_id) }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": "qp-1", "toolName": "quiz", "details": right, "isError": false, "timestamp": then }),
				json!({ "role": "assistant", "id": "mp-t", "content": [{ "type": "toolCall", "id": "tp-1", "name": "topic_done", "arguments": { "nodeId": pth_id, "review": quiz(&pth_id) } }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": "tp-1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": then }),
			],
		)
		.unwrap();
	let next_path = fx.app.stores.chats.create_chat("Study: SQL", Some("study"), Some(&path_space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app.stores.chats.save_tree(&next_path, &json!({ "nodes": [{ "id": "pth_sql", "title": "SQL" }], "edges": [] })).unwrap();
	fx.app.stores.chats.save_messages(&next_path, &[user("Study SQL", clock::now_ms())]).unwrap();
	let _path_guard = begin_turn(&fx.app, &next_path, TurnCause::First).unwrap();
	let path_pick = fx.next(&next_path).expect("path topic comes back for spaced review");
	assert_eq!((path_pick["nodeId"].as_str(), path_pick["topic"].as_str()), (Some(pth_id.as_str()), Some("HTTP")));
	assert_eq!(answer_review(&fx.app, &next_path, &path_pick["of"], &graded()).unwrap(), ReviewReply::Done);

	// 2. Two unrelated "No space" Study lessons reusing generic plan nodeId "n1":
	//    namespacing by (chatId, nodeId) prevents the active lesson from blocking or colliding with the earlier one.
	let earlier_solo = fx.app.stores.chats.create_chat("Study: Pointers", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app.stores.chats.save_tree(&earlier_solo, &json!({ "nodes": [{ "id": "n1", "title": "Pointers" }], "edges": [] })).unwrap();
	fx.app
		.stores
		.chats
		.save_messages(
			&earlier_solo,
			&[
				json!({ "role": "assistant", "id": "ms-q", "content": [{ "type": "toolCall", "id": "qs-1", "name": "quiz", "arguments": quiz("n1") }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": "qs-1", "toolName": "quiz", "details": right, "isError": false, "timestamp": then }),
				json!({ "role": "assistant", "id": "ms-t", "content": [{ "type": "toolCall", "id": "ts-1", "name": "topic_done", "arguments": { "nodeId": "n1", "review": quiz("n1") } }], "timestamp": then }),
				json!({ "role": "toolResult", "toolCallId": "ts-1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": then }),
			],
		)
		.unwrap();
	let next_solo = fx.app.stores.chats.create_chat("Study: Slices", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app.stores.chats.save_tree(&next_solo, &json!({ "nodes": [{ "id": "n1", "title": "Slices" }], "edges": [] })).unwrap();
	fx.app.stores.chats.save_messages(&next_solo, &[user("Study slices", clock::now_ms())]).unwrap();
	let _solo_guard = begin_turn(&fx.app, &next_solo, TurnCause::First).unwrap();
	let solo_pick = fx.next(&next_solo).expect("no-space topic comes back even when active lesson reuses n1");
	assert_eq!((solo_pick["nodeId"].as_str(), solo_pick["topic"].as_str()), (Some("n1"), Some("Pointers")));
	assert_eq!(answer_review(&fx.app, &next_solo, &solo_pick["of"], &graded()).unwrap(), ReviewReply::Done);
}

#[test]
fn plain_chat_review_opens_after_first_reply_and_closes_on_first_skip() {
	let fx = Fixture::new();
	let now = clock::now_ms();
	let plain = fx.app.stores.chats.create_chat("Quick question", Some("study"), Some(&fx.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app.stores.chats.save_messages(&plain, &[user("What is Bayes rule?", now - 10_000), reply("It updates prior beliefs.", now)]).unwrap();
	let first = fx.next(&plain).expect("plain chat offers one review after first reply");
	assert_eq!(first["nodeId"], json!("bayes"));
	assert_eq!(skip_review(&fx.app, &plain, &first["of"]).unwrap(), ReviewReply::Done);
	assert_eq!(fx.next(&plain), None, "skipping once closes plain-chat review for that chat");
}
