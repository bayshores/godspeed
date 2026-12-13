//! A chat started from a terminal in a folder of the learner's, end to end against a stand-in
//! agent (gs-runtime's FakeAgent): its session works in that folder and reads godspeed's, the
//! teacher is told so, a file change inside the folder is not asked about, and one outside it
//! still is.

use std::path::PathBuf;
use std::sync::Arc;

use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_json::{Json, json};
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::App;
use gs_services::app::agents::use_runtime;
use gs_services::turns::folder_chats::create_folder_chat;
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::turn_work::lesson_work;
use gs_services::turns::{answer_approval, TurnStartOutcome, handle_chat_input, is_turn_running};

/// An app over a fresh folder whose chats run on a stand-in agent, removed when dropped.
struct Fixture {
	app: Arc<App>,
	agent: FakeAgent,
	dir: PathBuf,
}

impl Fixture {
	fn new() -> Fixture {
		let dir = std::env::temp_dir().join(format!("gs-folder-chat-{}", ids::uuid()));
		for name in ["data", "home", "tmp", "res", "code", "other"] {
			std::fs::create_dir_all(dir.join(name)).unwrap();
		}
		let app = App::new(Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.join("res")), None);
		let agent = FakeAgent::default();
		use_runtime(&app, agent.runtime());
		Fixture { app, agent, dir: dir.canonicalize().unwrap() }
	}

	/// A new space's id: every chat is in one.
	fn space(&self) -> String {
		self.app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned()
	}

	async fn send(&self, chat_id: &str, words: &str) {
		let input = ChatInput::Text { text: words.to_owned(), attachments: None, about: None };
		let reply = handle_chat_input(&self.app, chat_id, TurnInput::Chat(input), Some(SentFrom::Window)).await;
		assert_eq!(reply, TurnStartOutcome::Accepted);
	}

	/// Waits until the turn ended (None) or waits on a permission question (its id).
	async fn settled_or_asking(&self, chat_id: &str) -> Option<String> {
		for _ in 0..2000 {
			if let Some(id) = lesson_work(&self.app, chat_id).and_then(|work| work.approvals.first().and_then(|card| card["id"].as_str()).map(str::to_owned)) {
				return Some(id);
			}
			if !is_turn_running(&self.app, chat_id) {
				return None;
			}
			clock::sleep(5).await;
		}
		panic!("the turn neither ended nor asked");
	}

	/// The messages that opened the agent's sessions, oldest first.
	fn opens(&self) -> Vec<Json> {
		self.agent.sent().into_iter().filter(|message| message["type"].as_str() == Some("open")).collect()
	}
}

impl Drop for Fixture {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

fn writes(file: &std::path::Path) -> FakeStep {
	FakeStep::Approval { tool: "Write".to_owned(), input: json!({ "file_path": file.to_string_lossy().into_owned(), "content": "int main() {}" }) }
}

fn says(words: &str) -> FakeStep {
	FakeStep::Text(words.to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_chat_works_in_its_folder_and_changes_its_files_without_asking() {
	let fx = Fixture::new();
	let (code, other) = (fx.dir.join("code"), fx.dir.join("other"));
	let folder = code.to_string_lossy().into_owned();
	let chat_id = create_folder_chat(&fx.app, "Pointers", Some(&fx.space()), &folder).unwrap().unwrap()["id"].str_or_empty().to_owned();

	fx.agent.push(vec![writes(&code.join("swap.c")), says("Your starter file is swap.c.")]);
	fx.send(&chat_id, "Give me a problem").await;
	assert_eq!(fx.settled_or_asking(&chat_id).await, None, "a file of the folder is changed without a question");
	let allowed: Vec<Json> = fx.agent.sent().into_iter().filter(|message| message["type"].as_str() == Some("approval")).collect();
	assert_eq!(allowed.len(), 1);
	assert_eq!(allowed[0]["allow"], json!(true));

	let open = &fx.opens()[0];
	assert_eq!(open["cwd"], json!(folder));
	assert_eq!(open["readDirs"].items().len(), 2, "the chat's sent files and godspeed's folder: {open:?}");
	let prompt = open["systemPrompt"].str_or_empty();
	assert!(prompt.contains(&format!("# In the learner's terminal\n\nThe learner reads and writes this chat in a terminal inside their own code editor, in the folder `{folder}`.")), "{prompt}");

	fx.agent.push(vec![writes(&other.join("x.c")), says("Done.")]);
	fx.send(&chat_id, "Now write outside").await;
	let asked = fx.settled_or_asking(&chat_id).await.expect("a file outside the folder is asked about");
	assert!(answer_approval(&fx.app, &chat_id, &asked, false, None, None));
	while fx.settled_or_asking(&chat_id).await.is_some() {
		clock::sleep(5).await;
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_with_no_folder_stays_in_godspeeds_and_asks_before_every_file_change() {
	let fx = Fixture::new();
	let chat_id = fx.app.stores.chats.create_chat("Pointers", Some(ChatKind::Chat.name()), Some(&fx.space()), None, &[]).unwrap()["id"].str_or_empty().to_owned();

	fx.agent.push(vec![writes(&fx.dir.join("code/swap.c")), says("Done.")]);
	fx.send(&chat_id, "Write a file").await;
	let asked = fx.settled_or_asking(&chat_id).await.expect("every file change is asked about");
	assert!(answer_approval(&fx.app, &chat_id, &asked, true, None, None));
	while fx.settled_or_asking(&chat_id).await.is_some() {
		clock::sleep(5).await;
	}

	let open = &fx.opens()[0];
	assert_ne!(open["cwd"], json!(fx.dir.join("code").to_string_lossy().into_owned()));
	assert_eq!(open["readDirs"].items().len(), 1);
	assert!(!open["systemPrompt"].str_or_empty().contains("# In the learner's terminal"));
}
