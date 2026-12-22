//! Chats on a stand-in agent (gs-runtime's FakeAgent): whole turns through the chat handler,
//! workspace tools, model and effort picks, plan cards, approvals, and session listing.

use gs_base::{clock, fsx};
use gs_core::messages::input_events::{ChatInput, TurnInput};
use crate::turns::learner_sent::SentFrom;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_engine::turn::tool::Tool;
use gs_json::{Json, json, stringify};
use gs_runtime::fake::FakeStep;

use super::{Notes, all_sessions, chat_effort_view, chat_model_view, set_chat_effort, set_chat_model, workspace_fn_tools};
use crate::app::agent_folder::{agent_folder, agent_folder_view, set_agent_efforts, set_agent_models};
use crate::app::test_support::{scratch_dir, test_app};
use crate::spaces::move_chat_to_space;
use crate::turns::chat_handler::{TurnStartOutcome, handle_chat_input};
use crate::turns::lessons::create_chat;
use crate::turns::stand_in::{Lesson, bash, lesson, text, tool};
use crate::turns::active_turns::{abort_turn, is_turn_running};
use crate::turns::approvals::answer_approval;
use crate::turns::turn_work::{WorkStep, lesson_work, teacher_work};

const A: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

fn chat(label: &str, turns: Vec<Vec<FakeStep>>) -> Lesson {
	lesson(label, Some("study"), turns)
}

/// What the agent was sent to open each session.
fn opens(fx: &Lesson) -> Vec<Json> {
	fx.sent("open")
}

/// A new space for the chats a test makes: every new chat is in one.
fn space(fx: &Lesson) -> String {
	fx.app.stores.spaces.create_space(&json!({ "name": "Sets" })).unwrap()["id"].str_or_empty().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_answers_with_workspace_tools_and_omits_vault_tools_without_a_vault() {
	let fx = chat("chat-workspace-tools", vec![vec![tool("create_space", json!({ "name": "Botany", "icon": "dna" })), text("I made Botany.")], vec![text("Glad to help.")]]);
	fx.say("Make a space for botany").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["I made Botany."]);
	assert!(fx.app.stores.spaces.list_space_records().iter().any(|s| s["name"] == json!("Botany")), "the tool ran");
	let opened = opens(&fx);
	let tools: Vec<&str> = opened[0]["tools"].items().iter().filter_map(|t| t["name"].as_str()).collect();
	assert!(tools.contains(&"create_space") && tools.contains(&"read_space") && tools.contains(&"set_space_note") && tools.contains(&"plan_init"), "{tools:?}");
	assert!(!tools.contains(&"search_vault") && !tools.contains(&"write_vault_note"), "vault tools omitted when no vault is configured");
	assert!(!tools.contains(&"work_plan"), "{tools:?}");

	fx.say("Thanks").await;
	fx.settled().await;
	assert_eq!(opens(&fx).len(), 1, "the chat goes on in its session");
	assert!(all_sessions(&fx.app).iter().any(|chat| chat["id"] == json!(fx.chat_id) && chat["agent"] == json!("claude")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_is_named_by_its_first_line() {
	let fx = chat("chat-name", Vec::new());
	let space = space(&fx);
	let made = create_chat(&fx.app, &format!("\n  What is due {}?\nand more", "this week ".repeat(8)), Some(&space)).unwrap().unwrap();
	let title = made["title"].str_or_empty();
	assert_eq!(title.chars().count(), 60);
	assert!(title.starts_with("What is due this week this week"));
	assert_eq!(create_chat(&fx.app, "", Some(&space)).unwrap().unwrap()["title"], json!("A chat"), "a picture alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_s_model_opens_its_session_and_a_new_pick_applies_from_the_next_reply() {
	let fx = chat("chat-model", vec![vec![text("One.")], vec![text("Two.")], vec![text("Three.")]]);
	set_chat_model(&fx.app, &fx.chat_id, Some("claude-sonnet-5-5")).unwrap();
	assert_eq!(agent_folder_view(&fx.app)["model"]["claude"], json!("claude-sonnet-5-5"), "sticky default follows the pick");
	fx.say("Hi").await;
	fx.settled().await;
	assert_eq!(opens(&fx)[0]["model"], json!("claude-sonnet-5-5"));
	set_chat_model(&fx.app, &fx.chat_id, Some("claude-opus-5-5")).unwrap();
	fx.say("Again").await;
	fx.settled().await;
	set_chat_model(&fx.app, &fx.chat_id, None).unwrap();
	assert!(agent_folder_view(&fx.app)["model"]["claude"].is_null(), "resetting to Default clears the sticky default");
	fx.say("Back to default").await;
	fx.settled().await;
	assert_eq!(opens(&fx).len(), 1);
	assert_eq!(fx.sent("model").iter().map(|m| m["model"].clone()).collect::<Vec<_>>(), [json!("claude-opus-5-5"), json!("default")]);
	assert!(set_chat_model(&fx.app, &fx.chat_id, Some("two\nlines")).is_err());
	assert!(set_chat_model(&fx.app, "chat_missing", Some("claude-opus-5-5")).is_err());
	assert!(agent_folder_view(&fx.app)["model"]["claude"].is_null(), "a refused pick leaves the sticky default alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn lessons_keep_their_own_model_and_effort_while_old_talk_is_refused() {
	let fx = lesson("lesson-picks", Some("study"), vec![vec![text("One.")], vec![text("Two.")]]);
	let hw = fx.app.stores.chats.create_chat("HW 1", Some("homework"), None, None, &[]).unwrap();
	let hw_id = hw["id"].str_or_empty().to_owned();
	set_chat_model(&fx.app, &fx.chat_id, Some("sonnet")).unwrap();
	set_chat_effort(&fx.app, &fx.chat_id, Some("high")).unwrap();
	assert_eq!(chat_model_view(&fx.app, &fx.record()).as_deref(), Some("sonnet"));
	assert_eq!(chat_effort_view(&fx.app, &fx.record()).as_deref(), Some("high"));
	// A fresh lesson inherits the sticky picks saved from the first lesson.
	let fresh = fx.app.stores.chats.get_chat(&hw_id).unwrap();
	assert_eq!(chat_model_view(&fx.app, &fresh).as_deref(), Some("sonnet"));
	assert_eq!(chat_effort_view(&fx.app, &fresh).as_deref(), Some("high"));
	// Resetting one lesson back to Default clears the sticky default too.
	set_chat_model(&fx.app, &hw_id, None).unwrap();
	set_chat_effort(&fx.app, &hw_id, None).unwrap();
	assert!(agent_folder_view(&fx.app)["model"]["claude"].is_null());
	assert!(agent_folder_view(&fx.app)["effort"]["claude"].is_null());
	// The first lesson still keeps its own explicit picks.
	assert_eq!(chat_model_view(&fx.app, &fx.record()).as_deref(), Some("sonnet"));
	assert_eq!(chat_effort_view(&fx.app, &fx.record()).as_deref(), Some("high"));
	// Read-only old Talk rejects both setters without touching agent-folder.json.
	let talk_file = fx.app.paths.chats.join("chat_talk.json");
	let raw = r#"{"id":"chat_talk","title":"Talk","createdAt":"x","updatedAt":"2026-02-01T00:00:00.000Z","kind":"talk","messages":[]}"#;
	fsx::write_text_atomic(&talk_file, raw).unwrap();
	assert!(set_chat_model(&fx.app, "chat_talk", Some("opus")).is_err());
	assert!(set_chat_effort(&fx.app, "chat_talk", Some("max")).is_err());
	assert!(agent_folder_view(&fx.app)["model"]["claude"].is_null());
	assert!(agent_folder_view(&fx.app)["effort"]["claude"].is_null());
	assert_eq!(std::fs::read_to_string(&talk_file).unwrap(), raw);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_lists_the_model_its_next_reply_runs_on() {
	let fx = chat("chat-model-listed", Vec::new());
	let listed = |id: &str| all_sessions(&fx.app).into_iter().find(|chat| chat["id"] == json!(id)).unwrap()["model"].clone();
	assert_eq!(listed(&fx.chat_id), Json::Null, "the agent's own default");
	set_agent_models(&fx.app, &json!({ "claude": "claude-sonnet-5-5" })).unwrap();
	assert_eq!(listed(&fx.chat_id), json!("claude-sonnet-5-5"), "the setup card's model");
	let picked = create_chat(&fx.app, "Hi", Some(&space(&fx))).unwrap().unwrap()["id"].str_or_empty().to_owned();
	set_chat_model(&fx.app, &picked, Some("claude-opus-5-5")).unwrap();
	assert_eq!(listed(&picked), json!("claude-opus-5-5"), "the chat's own model pick");
	assert!(set_chat_model(&fx.app, &picked, Some("two\nlines")).is_err());
	fx.app.stores.chats.set_agent_session(&picked, &json!({ "agent": "codex", "id": "thread-1" })).unwrap();
	assert_eq!(listed(&picked), json!("claude-opus-5-5"), "picked on this agent, whatever its session is on");
	fx.app.stores.chats.set_chat_model(&picked, "gpt-6-luna", FolderAgent::Codex).unwrap();
	assert_eq!(listed(&picked), json!("claude-opus-5-5"), "a pick made on the other agent falls back to the active agent's sticky default");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_sends_an_effort_only_its_model_offers_and_its_own_pick_holds_for_it() {
	let fx = chat("chat-effort", vec![vec![text("One.")], vec![text("Two.")], vec![text("Three.")], vec![text("Four.")]]);
	set_agent_efforts(&fx.app, &json!({ "claude": "high" })).unwrap();
	fx.say("Hi").await;
	fx.settled().await;
	assert_eq!(opens(&fx)[0]["effort"], json!("high"), "the saved effort, which the default model offers");
	let changes = || fx.sent("effort").iter().map(|sent| sent["effort"].clone()).collect::<Vec<_>>();

	set_chat_effort(&fx.app, &fx.chat_id, None).unwrap();
	fx.say("Again").await;
	fx.settled().await;
	assert_eq!(changes(), [Json::Null], "the chat picked the model's own default over the saved effort");

	set_chat_effort(&fx.app, &fx.chat_id, Some("max")).unwrap();
	fx.say("Harder").await;
	fx.settled().await;
	set_chat_model(&fx.app, &fx.chat_id, Some("sonnet")).unwrap();
	fx.say("Faster").await;
	fx.settled().await;
	assert_eq!(changes(), [Json::Null, json!("max"), Json::Null], "a model that offers no effort runs at its own default");
	assert_eq!(opens(&fx).len(), 1, "every change went to the open session");
	assert!(set_chat_effort(&fx.app, &fx.chat_id, Some("two words")).is_err());

	let inherited = create_chat(&fx.app, "Hi", Some(&space(&fx))).unwrap().unwrap();
	assert_eq!(chat_effort_view(&fx.app, &inherited).as_deref(), Some("max"), "a new chat inherits the sticky effort");
	let own_id = inherited["id"].str_or_empty().to_owned();
	set_chat_effort(&fx.app, &own_id, Some("low")).unwrap();
	assert_eq!(chat_effort_view(&fx.app, &fx.app.stores.chats.get_chat(&own_id).unwrap()).as_deref(), Some("low"), "a chat keeps its own effort");
	set_chat_effort(&fx.app, &own_id, None).unwrap();
	assert_eq!(chat_effort_view(&fx.app, &fx.app.stores.chats.get_chat(&own_id).unwrap()), None, "clearing effort returns to the model's default");
}

/// A chat last answered on Codex, its model picked there. The learner moves to Claude and picks
/// an effort: the first reply on Claude runs at it, and the Codex model pick is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_pick_made_after_an_agent_switch_holds_for_the_first_reply_on_the_new_agent() {
	let fx = chat("chat-switch-pick", vec![vec![text("On Claude now.")]]);
	set_agent_efforts(&fx.app, &json!({ "claude": "high" })).unwrap();
	let chats = &fx.app.stores.chats;
	chats.set_chat_model(&fx.chat_id, "gpt-6-luna", FolderAgent::Codex).unwrap();
	chats.set_agent_session(&fx.chat_id, &json!({ "agent": "codex", "id": "thread-1" })).unwrap();
	let record = || chats.get_chat(&fx.chat_id).unwrap();
	assert_eq!(chat_model_view(&fx.app, &record()), None, "a model picked on Codex is not Claude's");

	set_chat_effort(&fx.app, &fx.chat_id, Some("max")).unwrap();
	assert_eq!((record()["pickedOn"].clone(), record()["model"].clone()), (json!("claude"), Json::Null), "the Codex pick went");
	assert_eq!(chat_effort_view(&fx.app, &record()).as_deref(), Some("max"), "before any turn moved the session");
	fx.say("Hi").await;
	fx.settled().await;
	assert_eq!((opens(&fx)[0]["effort"].clone(), opens(&fx)[0]["model"].clone()), (json!("max"), Json::Null));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_runs_beside_a_lesson_turn() {
	let fx = lesson("chat-beside-lesson", None, vec![vec![FakeStep::Silence]]);
	fx.agent.push_for("propose_plan", vec![text("Here is your week.")]);
	fx.say("Teach me sets").await;
	let chat_id = create_chat(&fx.app, "Week", Some(&space(&fx))).unwrap().unwrap()["id"].str_or_empty().to_owned();
	let sent = handle_chat_input(&fx.app, &chat_id, TurnInput::Chat(ChatInput::Text { text: "What is due?".to_owned(), attachments: None, about: None }), Some(SentFrom::Window)).await;
	assert_eq!(sent, TurnStartOutcome::Accepted);
	for _ in 0..500 {
		if !is_turn_running(&fx.app, &chat_id) {
			break;
		}
		clock::sleep(10).await;
	}
	assert!(!is_turn_running(&fx.app, &chat_id), "the chat turn ended");
	assert!(is_turn_running(&fx.app, &fx.chat_id), "the lesson's turn still runs");
	let record = fx.app.stores.chats.get_chat(&chat_id).unwrap();
	assert!(gs_json::stringify(&record["messages"]).contains("Here is your week."));
	assert!(abort_turn(&fx.app, &fx.chat_id));
	fx.settled().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_card_in_a_chat_lets_the_turn_go_on_on_the_desk() {
	let fx = chat("chat-allow", vec![vec![bash(), text("Your folder has two files.")]]);
	fx.say("What is in my folder?").await;
	let id = fx.approval().await;
	let work = lesson_work(&fx.app, &fx.chat_id).unwrap();
	assert_eq!(work.cause, Some(gs_core::session::turn_cause::TurnCause::First));
	assert_eq!(work.approvals[0]["subject"], json!({ "kind": "command", "text": "ls" }));
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Your folder has two files."]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposed_plan_waits_on_the_desk_and_returns_selected_items_or_alternative() {
	let plan_call = tool(
		"propose_plan",
		json!({
			"title": "Update CSE 21",
			"summary": "Check the syllabus and add new homework deadlines.",
			"weight": "medium",
			"scope": "2 files, ~8k tokens",
			"items": [
				{ "id": "hw7", "label": "Add HW 7", "detail": "Due Friday" },
				{ "id": "syl", "label": "Link Syllabus.pdf" }
			]
		}),
	);
	let fx = chat("chat-plan", vec![vec![plan_call, text("Done with HW 7.")]]);
	fx.say("Update CSE 21").await;
	let id = fx.approval().await;
	let work = lesson_work(&fx.app, &fx.chat_id).unwrap();
	assert_eq!(work.approvals[0]["kind"], json!("plan"));
	assert_eq!(work.approvals[0]["title"], json!("Update CSE 21"));
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, Some(vec!["hw7".to_owned()])));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Done with HW 7."]);
	let result_text = fx.sent("tool_result")[0]["content"][0]["text"].str_or_empty().to_owned();
	assert!(result_text.contains("hw7 (Add HW 7)") && result_text.contains("Do NOT do unchecked items: syl"), "{result_text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_alternative_returns_the_learner_s_note_to_the_agent() {
	let plan_call = tool(
		"propose_plan",
		json!({
			"title": "Update CSE 21",
			"summary": "Check all files.",
			"weight": "heavy",
			"scope": "10 files, ~40k tokens",
			"items": [{ "id": "all", "label": "Scan every file" }]
		}),
	);
	let fx = chat("chat-plan-alt", vec![vec![plan_call, text("Got it, only checking the syllabus.")]]);
	fx.say("Update CSE 21").await;
	let id = fx.approval().await;
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, false, Some("Only read the syllabus.".to_owned()), None));
	fx.settled().await;
	let result_text = fx.sent("tool_result")[0]["content"][0]["text"].str_or_empty().to_owned();
	assert!(result_text.contains("Only read the syllabus."), "{result_text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_turn_is_the_teacher_s_round_for_follow_with_the_desk_s_steps_until_it_ends() {
	let web = FakeStep::OwnTool { name: "WebSearch".to_owned(), input: json!({ "query": "slope" }) };
	let fx = chat("chat-round", vec![vec![tool("list_spaces", json!({})), web, bash(), text("Both spaces are up to date.")]]);
	fx.say("Update my spaces").await;
	let id = fx.approval().await;
	let round = teacher_work(&fx.app).expect("the turn is the teacher's round");
	assert_eq!(round.chat_id, fx.chat_id);
	let words = |steps: &[WorkStep]| steps.iter().map(|s| s.text.clone()).collect::<Vec<_>>();
	assert_eq!(words(&round.steps), ["Looking at your spaces", "Searching the web for \u{201c}slope\u{201d}"]);
	assert_eq!(words(&round.steps), words(&lesson_work(&fx.app, &fx.chat_id).unwrap().steps), "the slip lists the desk's steps");
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(teacher_work(&fx.app), None, "the round ends with the turn");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_ends_a_chat_turn_and_denies_its_card() {
	let fx = chat("chat-stop", vec![vec![text("Let me look."), bash()]]);
	fx.say("What is in my folder?").await;
	let id = fx.approval().await;
	assert!(abort_turn(&fx.app, &fx.chat_id));
	fx.settled().await;
	assert!(!answer_approval(&fx.app, &fx.chat_id, &id, true, None, None), "denied by Stop");
	assert_eq!(fx.sent("approval")[0]["allow"], json!(false));
	assert_eq!(fx.replies(), ["Let me look."], "the words written stay");
	for _ in 0..100 {
		if !fx.sent("interrupt").is_empty() {
			return;
		}
		clock::sleep(10).await;
	}
	panic!("the agent was never stopped");
}

/// A chat carried over from the teacher's terminal, in no space, with Claude Code's file of its session.
fn terminal_chat(fx: &Lesson) -> String {
	let fields = json!({ "agentSession": { "agent": "claude", "id": A, "promptHash": null, "seen": null }, "terminalChat": A });
	let old = fx.app.stores.chats.import_talk_chat("Limits proof", "2026-11-01T10:00:00.000Z", &fields).unwrap();
	let folder: String = agent_folder(&fx.app).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
	let session_file = fx.app.paths.home.join(".claude/projects").join(folder).join(format!("{A}.jsonl"));
	let said = [
		json!({ "type": "user", "message": { "role": "user", "content": "Prove the limit." }, "timestamp": "2026-11-01T10:00:00.000Z" }),
		json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Take epsilon." }] }, "timestamp": "2026-11-01T10:00:05.000Z" }),
	];
	fsx::write_text_atomic(&session_file, &said.iter().map(gs_json::stringify).collect::<Vec<_>>().join("\n")).unwrap();
	old["id"].str_or_empty().to_owned()
}

/// Asks where the chat `id` was, and waits for the reply.
async fn ask_where_we_were(fx: &Lesson, id: &str) {
	let sent = handle_chat_input(&fx.app, id, TurnInput::Chat(ChatInput::Text { text: "Where were we?".to_owned(), attachments: None, about: None }), Some(SentFrom::Window)).await;
	assert_eq!(sent, TurnStartOutcome::Accepted);
	for _ in 0..500 {
		if !is_turn_running(&fx.app, id) {
			return;
		}
		clock::sleep(10).await;
	}
	panic!("the turn never settled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_from_the_terminal_goes_on_with_its_session() {
	let fx = chat("chat-terminal", vec![vec![text("Welcome back.")]]);
	let old_id = terminal_chat(&fx);
	all_sessions(&fx.app);
	// In a space without a move, which would clear the session.
	fx.app.stores.chats.set_chat_space(&old_id, fx.record()["spaceId"].as_str(), &[]).unwrap();
	ask_where_we_were(&fx, &old_id).await;
	assert_eq!(opens(&fx)[0]["resume"], json!(A), "it goes on with the terminal's session");
	let sent = fx.sends().remove(0);
	assert!(sent.contains("Where were we?") && !sent.contains("Take epsilon."), "the session is sent its own words again: {sent}");
	let record = fx.app.stores.chats.get_chat(&old_id).unwrap();
	assert_eq!(record["agentSession"]["id"], json!(A));
	assert!(record["agentSession"]["promptHash"].as_str().is_some(), "from then on like any chat");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_from_the_terminal_keeps_its_words_when_it_moves_into_a_space() {
	let fx = chat("chat-terminal-moved", vec![vec![text("We took epsilon.")]]);
	let old_id = terminal_chat(&fx);
	all_sessions(&fx.app);
	let space = space(&fx);
	move_chat_to_space(&fx.app, &old_id, &space).await.unwrap();
	ask_where_we_were(&fx, &old_id).await;
	assert!(opens(&fx)[0]["resume"].is_null(), "a new session, which reads the space's card");
	let sent = fx.sends().remove(0);
	assert!(sent.contains("Prove the limit.") && sent.contains("Take epsilon."), "the teacher forgot the terminal's words: {sent}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_is_about_the_open_space_the_learner_picked() {
	let fx = chat("chat-space", Vec::new());
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Botany" })).unwrap();
	let id = space["id"].str_or_empty().to_owned();
	let made = create_chat(&fx.app, "Hi", Some(&id)).unwrap().unwrap();
	assert_eq!(made["spaceId"], json!(id));
	assert!(made["tree"].is_null());
	assert_eq!(made["messages"].items().len(), 1);
	assert_eq!(made["messages"][0]["customType"], json!("space-context"));
	assert!(all_sessions(&fx.app).iter().any(|chat| chat["id"] == made["id"] && chat["spaceId"] == json!(id)), "the list says its space");
	assert!(matches!(create_chat(&fx.app, "Hi", Some("sp_missing")), Ok(Err(_))), "no such space");
	fx.app.stores.spaces.update_space(&id, &json!({ "closed": true })).unwrap();
	assert!(matches!(create_chat(&fx.app, "Hi", Some(&id)), Ok(Err(_))), "a closed space takes no new chat");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_sessions_lists_lessons_and_legacy_talk_chats_newest_first() {
	let fx = lesson("all-sessions", Some("talk"), Vec::new());
	let lesson = fx.app.stores.chats.create_chat("Bayes rule", Some("study"), None, None, &[]).unwrap();
	let lesson_id = lesson["id"].str_or_empty().to_owned();
	let codex_lesson = fx.app.stores.chats.create_chat("Codex eigenvalues", Some("study"), None, None, &[]).unwrap();
	let codex_id = codex_lesson["id"].str_or_empty().to_owned();
	fx.app.stores.chats.set_agent_session(&codex_id, &json!({ "agent": "codex", "id": "thread-1" })).unwrap();
	let list = all_sessions(&fx.app);
	let ids: Vec<&str> = list.iter().filter_map(|s| s["id"].as_str()).collect();
	assert!(ids.contains(&lesson_id.as_str()), "missing lesson: {ids:?}");
	assert!(ids.contains(&codex_id.as_str()), "missing codex lesson: {ids:?}");
	assert!(ids.contains(&fx.chat_id.as_str()), "missing legacy talk chat: {ids:?}");
	let found_lesson = list.iter().find(|s| s["id"] == json!(&lesson_id)).unwrap();
	assert_eq!(found_lesson["kind"], json!("study"));
	assert_eq!(found_lesson["running"], json!(false));
	assert!(found_lesson["agent"].is_null(), "unstarted lesson has null agent rather than defaulting to claude");
	let found_codex = list.iter().find(|s| s["id"] == json!(&codex_id)).unwrap();
	assert_eq!(found_codex["agent"], json!("codex"), "Codex lesson carries top-level agent from agentSession");
	let found_talk = list.iter().find(|s| s["id"] == json!(&fx.chat_id)).unwrap();
	assert_eq!(found_talk["kind"], json!("talk"));
}

#[test]
fn workspace_tool_descriptions_and_schemas_carry_no_stale_or_tool_first_phrases() {
	let root = scratch_dir("workspace-tools-words-first");
	let app = test_app(&root);
	// In a space and with notes, so the chat has every tool.
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Check" })).unwrap()["id"].str_or_empty().to_owned();
	let chat_id = app.stores.chats.create_chat("Check", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let effective = app.stores.settings.effective_settings().unwrap();
	std::fs::create_dir_all(root.join("vault")).unwrap();
	crate::vault::change_vault(&app, &json!({ "path": root.join("vault").to_string_lossy() })).unwrap();
	let tools = workspace_fn_tools(&app, FolderAgent::Claude, &chat_id, &effective, Notes::On);
	assert_eq!(tools.len(), 25, "inspect every workspace tool including vault and graph");
	const BANNED: [&str; 7] = [
		"where you left off",
		"outside lessons",
		"before writing any prose",
		"lookups first",
		"read lightly first",
		"work_plan",
		"plot",
	];
	for tool in &tools {
		let desc = tool.description().to_ascii_lowercase();
		let schema = stringify(tool.parameters()).to_ascii_lowercase();
		for phrase in BANNED {
			assert!(!desc.contains(phrase), "workspace tool `{}` description contains banned phrase `{phrase}`:\n{}", tool.name(), tool.description());
			assert!(!schema.contains(phrase), "workspace tool `{}` schema contains banned phrase `{phrase}`:\n{schema}", tool.name());
		}
	}
}
