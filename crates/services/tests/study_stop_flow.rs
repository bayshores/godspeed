//! A topic's end, end to end against a stand-in agent (gs-runtime's FakeAgent): a Study topic
//! ends on a conclude, the agent reads and stores the next topic's opener in the same turn, the
//! opener shows at once, the learner's answer, skip or question about it saves Keep going and
//! reaches the agent as one [Opener] line ([Resumed] first on a later day), and a long practice
//! problem makes no stop. The learner's own Stop is here too, on an agent that hangs. The app clock
//! is moved, so this file's tests run one at a time and no other file shares their process.

use std::path::PathBuf;
use std::sync::Arc;

use gs_base::config::Paths;
use gs_base::{clock, ids};
use gs_core::contracts::chat::{STUDY_TOPIC_END_ACK_TEXT, TOPIC_DONE_STORED_TEXT, conclude_ack_text};
use gs_core::messages::input_events::{About, ChatInput, TurnInput};
use gs_core::messages::role::is_custom;
use gs_core::study::topic_end::{lesson_stop, shown_openers};
use gs_json::{Json, json};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::App;
use gs_services::app::agents::use_runtime;
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::{abort_turn, every_turn_rules_for, TurnStartOutcome, handle_chat_input, is_turn_running};
use tokio::sync::Mutex;

/// Every test moves or reads the one app clock.
static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

const MINUTE_MS: i64 = 60_000;

/// An app over a fresh folder whose lessons run on a stand-in agent, removed when dropped.
struct Fixture {
	app: Arc<App>,
	agent: FakeAgent,
	dir: PathBuf,
}

impl Fixture {
	fn new() -> Fixture {
		let dir = std::env::temp_dir().join(format!("gs-study-stop-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		Fixture { app, agent, dir }
	}

	/// The learner's input; its turn starts and runs in the background.
	async fn send(&self, chat_id: &str, input: ChatInput) {
		let reply = handle_chat_input(&self.app, chat_id, TurnInput::Chat(input), Some(SentFrom::Window)).await;
		assert_eq!(reply, TurnStartOutcome::Accepted);
	}

	async fn settled(&self, chat_id: &str) {
		for _ in 0..2000 {
			if !is_turn_running(&self.app, chat_id) {
				return;
			}
			clock::sleep(5).await;
		}
		panic!("the turn never settled");
	}

	fn messages(&self, chat_id: &str) -> Vec<Json> {
		self.app.stores.chats.get_chat(chat_id).unwrap()["messages"].as_arr().unwrap().clone()
	}

	/// The text parts of the last turn the agent was sent, without the learner's rules that close
	/// every turn of a session that goes on.
	fn input(&self, chat_id: &str) -> Vec<String> {
		let sent = self.agent.sent().into_iter().rfind(|m| m["type"].as_str() == Some("send")).expect("a turn was sent");
		let mut parts: Vec<String> = sent["content"].items().iter().filter_map(|p| p["text"].as_str().map(str::to_owned)).collect();
		let rules = every_turn_rules_for(&self.app, &self.app.stores.chats.get_chat(chat_id).unwrap(), &self.app.stores.settings.effective_settings().unwrap(), true);
		if parts.last() == Some(&rules) {
			parts.pop();
		}
		parts
	}

	/// The text of each tool result the agent was sent, in order.
	fn results(&self) -> Vec<String> {
		self.agent.sent().iter().filter(|m| m["type"].as_str() == Some("tool_result")).map(|m| m["content"][0]["text"].str_or_empty().to_owned()).collect()
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

fn says(words: &str) -> FakeStep {
	FakeStep::Text(words.to_owned())
}

fn call(name: &str, args: Json) -> FakeStep {
	FakeStep::Tool { name: name.to_owned(), args }
}

fn text(words: &str) -> ChatInput {
	ChatInput::Text { text: words.to_owned(), attachments: None, about: None }
}

/// Where the call `name` sits in `messages`, and its id.
fn call_of(messages: &[Json], name: &str) -> (usize, String) {
	let at = messages.iter().position(|m| m["content"].as_arr().is_some_and(|c| c.iter().any(|b| b["name"].as_str() == Some(name)))).unwrap();
	let block = messages[at]["content"].as_arr().unwrap().iter().find(|b| b["name"].as_str() == Some(name)).unwrap();
	(at, block["id"].as_str().unwrap().to_owned())
}

fn result_of<'a>(messages: &'a [Json], call_id: &str) -> &'a Json {
	messages.iter().find(|m| m["role"].as_str() == Some("toolResult") && m["toolCallId"].as_str() == Some(call_id)).unwrap()
}

fn tree() -> Json {
	json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [{ "from": "reg", "to": "cv" }] })
}

fn quiz(kind: &str, node_id: &str, question: &str) -> Json {
	let options = json!([{ "label": "It can move a lot" }, { "label": "It barely moves" }, { "label": "It always drops" }, { "label": "It always rises" }]);
	json!({ "type": kind, "nodeId": node_id, "question": question, "options": options, "explanation": "Each split sees different points.", "correctAnswer": "It can move a lot" })
}

fn topic_done_args() -> Json {
	json!({
		"nodeId": "reg",
		"review": quiz("check", "reg", "What does a larger lambda do to the weights?"),
		"opener": { "lead": "One split of the data can mislead you.", "quiz": quiz("predict", "cv", "If you split the data again, how much can the test score move?") },
	})
}

/// A Study lesson on Regularization then Cross-validation with Regularization's problem posed.
async fn study_lesson(fx: &Fixture) -> String {
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Machine Learning" })).unwrap();
	let chat_id = fx.app.stores.chats.create_chat("Study for Midterm", Some("study"), space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.app.stores.chats.save_tree(&chat_id, &tree()).unwrap();
	let problem = json!({ "statement": "Why does an L2 penalty shrink the weights?", "mode": "recall", "modelSolution": "The penalty grows with each weight, so smaller weights lower the loss.", "nodeId": "reg" });
	fx.agent.push(vec![call("problem", problem)]);
	fx.send(&chat_id, text("Teach me Regularization.")).await;
	fx.settled(&chat_id).await;
	chat_id
}

/// His answer is right: the agent concludes, reads, then stores the opener, all in one turn. The
/// conclude's call id.
async fn end_regularization(fx: &Fixture, chat_id: &str) -> String {
	let conclude = json!({ "outcome": "solved", "verdict": "You named the cost of a large weight exactly.", "rung": null, "missClass": null, "retest": false });
	fx.agent.push(vec![call("conclude", conclude), call("ls", json!({ "path": fx.app.paths.home.to_string_lossy() })), call("topic_done", topic_done_args())]);
	fx.send(chat_id, text("Bigger weights cost more, so the fit keeps them small.")).await;
	fx.settled(chat_id).await;
	let read = fx.results();
	assert_eq!(read[read.len() - 3], STUDY_TOPIC_END_ACK_TEXT, "the conclude's result the agent read, before the read and topic_done");
	call_of(&fx.messages(chat_id), "conclude").1
}

#[tokio::test(flavor = "multi_thread")]
async fn a_topic_ends_on_a_stop_and_its_opener_shows_in_the_same_turn() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let chat_id = study_lesson(&fx).await;
	let conclude_id = end_regularization(&fx, &chat_id).await;

	let record = fx.messages(&chat_id);
	let (conclude_at, _) = call_of(&record, "conclude");
	let (ls_at, _) = call_of(&record, "ls");
	let (done_at, done_id) = call_of(&record, "topic_done");
	assert!(conclude_at < ls_at && ls_at < done_at);
	assert!(record[conclude_at..].iter().all(|m| m["role"].as_str() != Some("user")), "conclude, reads and topic_done in one turn");

	let stop = &result_of(&record, &conclude_id)["details"]["stop"];
	assert_eq!((stop["kind"].as_str(), stop["nodeId"].as_str()), (Some("topic"), Some("reg")));
	assert!(stop["activeMinutes"].as_f64().is_some() && stop["at"].as_str().is_some());

	let stored = result_of(&record, &done_id);
	assert_eq!(stored["content"], json!([{ "type": "text", "text": TOPIC_DONE_STORED_TEXT }]));
	assert_eq!(stored["details"], json!({ "part": "topic_done", "v": 1, "lead": "One split of the data can mislead you." }));
	assert_eq!(record[done_at]["content"][0]["arguments"], topic_done_args(), "the call is stored as sent");

	assert!(shown_openers(&record).contains_key(&done_id), "the opener shows once topic_done landed");
	assert!(!record.iter().any(|m| is_custom(m, "keep-going")));
	let at_stop = lesson_stop(&record, Some(&tree())).unwrap();
	assert_eq!((at_stop["kind"].as_str(), at_stop["next"].as_str(), at_stop["keptGoing"].as_bool()), (Some("topic"), Some("Cross-validation"), Some(false)), "it waits for his input");
}

#[tokio::test(flavor = "multi_thread")]
async fn his_answer_to_the_opener_passes_the_stop_and_reaches_the_agent() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let chat_id = study_lesson(&fx).await;
	let conclude_id = end_regularization(&fx, &chat_id).await;

	let (_, done_id) = call_of(&fx.messages(&chat_id), "topic_done");
	let answer_data = json!({ "kind": "quiz", "dontKnow": false, "answers": [{ "index": 1, "label": "It can move a lot", "value": "It can move a lot" }], "confidence": 60 });
	fx.agent.push(vec![says("Yes: each split sees different points.")]);
	fx.send(&chat_id, ChatInput::OpenerAnswer { topic_done_call_id: done_id, answer: Some(answer_data) }).await;
	fx.settled(&chat_id).await;
	assert_eq!(fx.input(&chat_id), ["[Opener] Cross-validation: he picked A, It can move a lot, sure 3 of 5."]);
	let record = fx.messages(&chat_id);
	let kept = record.iter().position(|m| is_custom(m, "keep-going")).expect("his answer saved Keep going");
	assert_eq!(record[kept]["details"]["stopOf"], json!(conclude_id));
	assert!(is_custom(&record[kept + 1], "opener-answer"), "right before his answer");
	assert_eq!(lesson_stop(&record, Some(&tree())).unwrap()["keptGoing"], json!(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn asking_about_the_opener_keeps_it_open_and_skipping_it_says_so() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let chat_id = study_lesson(&fx).await;
	end_regularization(&fx, &chat_id).await;
	let (_, done_id) = call_of(&fx.messages(&chat_id), "topic_done");

	let ask = ChatInput::Text { text: "What is a split?".to_owned(), attachments: None, about: Some(About::Opener(done_id.clone())) };
	fx.agent.push(vec![says("A split is one way to divide the data.")]);
	fx.send(&chat_id, ask).await;
	fx.settled(&chat_id).await;
	let heard = fx.input(&chat_id);
	assert!(heard[0].starts_with("[Opener] Cross-validation: he asked about it before answering; it stays open. Answer his question and end your turn.\nOn the learner's screen the options have this order and these letters:\nA. "), "{heard:?}");
	assert_eq!(heard[1..], ["What is a split?"]);

	fx.agent.push(vec![says("Fine, let's look at it together.")]);
	fx.send(&chat_id, ChatInput::OpenerAnswer { topic_done_call_id: done_id, answer: None }).await;
	fx.settled(&chat_id).await;
	assert_eq!(fx.input(&chat_id), ["[Opener] Cross-validation: he skipped it."]);
	assert_eq!(fx.messages(&chat_id).iter().filter(|m| is_custom(m, "keep-going")).count(), 1, "his question passed the stop once");
}

#[tokio::test(flavor = "multi_thread")]
async fn coming_back_the_next_day_tells_the_agent_he_resumed() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let chat_id = study_lesson(&fx).await;
	end_regularization(&fx, &chat_id).await;
	clock::advance(24 * 60 * MINUTE_MS);
	let (_, done_id) = call_of(&fx.messages(&chat_id), "topic_done");
	fx.agent.push(vec![says("Let's start with the split.")]);
	fx.send(&chat_id, ChatInput::OpenerAnswer { topic_done_call_id: done_id, answer: None }).await;
	fx.settled(&chat_id).await;
	assert_eq!(fx.input(&chat_id), ["[Resumed] He came back to this session after a stop.\n[Opener] Cross-validation: he skipped it."]);
}

/// Five learner messages five minutes apart, each answered: with his answer next, 25 active minutes.
async fn work_25_minutes(fx: &Fixture, chat_id: &str) {
	for step in 1..=5 {
		clock::advance(5 * MINUTE_MS);
		fx.agent.push(vec![says("Go on.")]);
		fx.send(chat_id, text(&format!("Step {step} of my work."))).await;
		fx.settled(chat_id).await;
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_practice_problem_makes_no_stop_and_the_agent_goes_on() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Machine Learning" })).unwrap();
	let chat_id = fx.app.stores.chats.create_chat("Practice ridge regression", Some("practice"), space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let problem = json!({ "statement": "Pick lambda for a model that overfits.", "mode": "composition", "modelSolution": "Raise lambda until the validation error stops falling." });
	fx.agent.push(vec![call("problem", problem)]);
	fx.send(&chat_id, text("Give me a problem.")).await;
	fx.settled(&chat_id).await;
	work_25_minutes(&fx, &chat_id).await;

	let conclude = json!({ "outcome": "solved", "verdict": "Right.", "rung": null, "missClass": null, "retest": false });
	fx.agent.push(vec![call("conclude", conclude), says("Well done.")]);
	fx.send(&chat_id, text("Here is my answer.")).await;
	fx.settled(&chat_id).await;
	let record = fx.messages(&chat_id);
	assert_eq!(result_of(&record, &call_of(&record, "conclude").1)["details"], Json::Null);
	assert_eq!(fx.results().last().map(String::as_str), Some(conclude_ack_text(&json!("solved"), false)));
	assert_eq!(lesson_stop(&record, None), None);
}

/// An agent that hangs in the middle of a reply never says its turn is over. Stop frees the chat all
/// the same: a message sent right after it gets its reply, on a new session.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_right_after_stopping_a_hung_agent_gets_its_reply() {
	let _one = ONE_AT_A_TIME.lock().await;
	let fx = Fixture::new();
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Math" })).unwrap();
	let chat_id = fx.app.stores.chats.create_chat("Sets", None, space["id"].as_str(), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	fx.agent.ignore_stop();
	fx.agent.push(vec![says("Sets hold things."), call("ls", json!({ "path": fx.app.paths.home.to_string_lossy() })), FakeStep::Silence]);
	fx.send(&chat_id, text("Teach me sets")).await;
	for _ in 0..2000 {
		if !fx.results().is_empty() {
			break;
		}
		clock::sleep(5).await;
	}
	assert_eq!(fx.results().len(), 1, "the reply is under way");

	assert!(abort_turn(&fx.app, &chat_id));
	fx.agent.push(vec![says("Sets, then.")]);
	// In steps, so the stopped turn waits on its limit before the clock has passed it.
	let time_passes = async {
		for _ in 0..9 {
			clock::sleep(50).await;
			clock::advance(1_000);
		}
	};
	tokio::join!(fx.send(&chat_id, text("Again")), time_passes);
	fx.settled(&chat_id).await;
	let messages = fx.messages(&chat_id);
	let wrote = |words: &str| messages.iter().any(|m| m["content"].items().iter().any(|part| part["text"].as_str() == Some(words)));
	assert!(wrote("Sets hold things.") && wrote("Sets, then."), "{messages:?}");
	let sessions: Vec<Json> = fx.agent.sent().iter().filter(|m| m["type"].as_str() == Some("send")).map(|m| m["session"].clone()).collect();
	assert_eq!(sessions.len(), 2);
	assert_ne!(sessions[0], sessions[1], "the late end of the first reply cannot end the second");
}
