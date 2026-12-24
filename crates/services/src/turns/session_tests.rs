//! Lessons on a stand-in agent (gs-runtime's FakeAgent): whole turns through the chat handler, the
//! record they leave, the agent session the lesson keeps, and what the agent was sent.

use std::sync::Arc;

use gs_base::{base64, clock};
use gs_core::messages::attachments::{ChatAttachment, pdf_note_of};
use gs_core::messages::input_events::{ChatInput, TurnInput};
use crate::turns::learner_sent::SentFrom;
use gs_core::messages::lesson_markers::OWN_TOOL_MARKER;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::messages::role::{Role, is_custom};
use gs_core::session::tool_activity::{TOOL_REFUSED, TOOL_STOPPED};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_core::spaces::file_state::FileKind;
use gs_core::spaces::today_note::local_day;
use gs_core::study::reply_nudges::{LAST_REPLY_LEAD, Nudge};
use gs_json::{Json, json};
use gs_runtime::Runtime;
use gs_runtime::process::AgentEnv;
use gs_runtime::fake::{FakeAgent, FakeStep};

use crate::app::agent_health::check_health;
use crate::app::agent_health::tests::{checked, found_too_old};
use super::chat_handler::{TurnStartOutcome, handle_chat_input};
use super::stand_in::{Lesson, bash, lesson, lesson_in, lesson_on, text, tool};
use super::active_turns::{abort_turn, is_turn_running, turn_failure};
use super::approvals::answer_approval;
use super::turn_work::lesson_work;
use crate::App;
use crate::app::agent_folder::{agent_folder, folder_agent, set_agent_models, set_folder_agent, set_start_command, set_up_agent_folder};
use crate::app::agent_update::start_update;
use crate::app::agents::use_runtime;
use crate::app::patch_settings_section;
use crate::app::test_support::scratch_dir;
use crate::jobs::steer_live_chat;
use crate::spaces::{add_file_from_path, write_agent_file};
use crate::workspace::{all_sessions, set_chat_effort, set_chat_model};

const QUESTIONS: &str = "1. What is the score?\n2. Which lambda wins?";

#[tokio::test(flavor = "multi_thread")]
async fn a_question_ends_the_turn_and_the_next_turn_goes_on_with_what_is_new() {
	let ask = tool("ask_user_question", json!({ "question": "Which part of sets?" }));
	let fx = lesson("session-question", None, vec![vec![text("One check first."), ask, text("never played")], vec![text("Unions, then.")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["One check first."], "the question ended the turn");
	let calls: Vec<Json> = fx.messages().iter().filter(|m| Role::Assistant.is(m)).flat_map(|m| m["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")).cloned().collect::<Vec<_>>()).collect();
	assert_eq!(calls[0]["name"].as_str(), Some("ask_user_question"));
	let stored = fx.record()["agentSession"].clone();
	assert_eq!((stored["agent"].as_str(), stored["seen"].as_str()), (Some("claude"), fx.messages().last().unwrap()["id"].as_str()));

	fx.say("why?").await;
	fx.settled().await;
	assert_eq!(fx.sent("open").len(), 1, "the lesson's open session goes on");
	let sends = fx.sends();
	assert!(sends[0].contains("Teach me sets"));
	assert!(sends[1].contains("why?") && !sends[1].contains("Teach me sets"), "only what is new: {}", sends[1]);
	assert!(
		sends[1].ends_with("One idea per reply, at most four short lines (under 120 words), then their move. Never narrate setup or tool calls. After a wrong check, your first sentence names what their chosen answer got wrong. A worked example: one short line per step."),
		"their rules come last: {}",
		sends[1]
	);
	assert_eq!(fx.replies(), ["One check first.", "Unions, then."]);
}

/// A figure the teacher draws is stored with its svg, which the lesson shows, and its render goes
/// back to the lesson's session as an image in the tool's result. It does not end the turn: the
/// teacher goes on and ends the turn itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_drawn_figure_is_stored_with_its_svg_and_its_render_goes_back_as_an_image() {
	let fx = lesson("session-figure", Some("study"), vec![vec![text("Here it is."), tool("visual", json!({ "svg": FIGURE })), text("Look at the tick marks.")]]);
	fx.say("Draw the number line").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["Here it is.", "Look at the tick marks."], "the turn went on after the figure");
	let result = fx.messages().into_iter().find(|m| Role::ToolResult.is(m) && m["toolName"].as_str() == Some("visual")).expect("the figure's result is stored");
	assert_eq!(result["isError"], json!(false), "{result:?}");
	assert!(result["details"]["svg"].str_or_empty().starts_with("<svg"), "{result:?}");
	let reply = fx.sent("tool_result").pop().expect("the figure's result went back to the agent");
	let image = &reply["content"][1];
	assert_eq!((image["type"].as_str(), image["mimeType"].as_str(), reply["endTurn"].as_bool()), (Some("image"), Some("image/png"), Some(false)), "{reply:?}");
	assert!(!image["data"].str_or_empty().is_empty());
	assert_eq!(last_stop(&fx).as_deref(), Some("stop"), "the turn ended by itself");
}

const FIGURE: &str = r#"<svg viewBox="0 0 100 40"><line x1="10" y1="20" x2="90" y2="20" stroke="var(--ink)" stroke-width="2"/></svg>"#;

/// The last assistant message's stop reason: "stop" for a turn that ended by itself.
fn last_stop(fx: &Lesson) -> Option<String> {
	fx.messages().iter().rev().find(|m| Role::Assistant.is(m)).and_then(|m| m["stopReason"].as_str().map(str::to_owned))
}

/// No figure ends the turn, drawn before the words or after them: the teacher writes on and ends
/// the turn itself.
#[tokio::test(flavor = "multi_thread")]
async fn no_figure_ends_the_turn_before_or_after_the_words() {
	let draw = || tool("visual", json!({ "svg": FIGURE }));
	let fx = lesson("session-figure-twice", Some("study"), vec![vec![draw(), text("Here is the line."), draw(), text("And the same line, shifted.")]]);
	fx.say("Draw the number line").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["Here is the line.", "And the same line, shifted."]);
	let ends: Vec<Option<bool>> = fx.sent("tool_result").iter().map(|r| r["endTurn"].as_bool()).collect();
	assert_eq!(ends, [Some(false), Some(false)]);
	assert_eq!(last_stop(&fx).as_deref(), Some("stop"), "the turn ended by itself");
}

/// Over Codex too a figure never ends the turn: one drawn first is followed by the words, and a
/// turn that ends on a figure was ended by Codex itself, never by godspeed's interrupt.
#[tokio::test(flavor = "multi_thread")]
async fn over_codex_no_figure_ends_the_turn() {
	let fx = lesson_on("session-figure-codex", Some("study"), vec![vec![tool("visual", json!({ "svg": FIGURE })), text("Look at the line.")], vec![text("I'll sketch it."), tool("visual", json!({ "svg": FIGURE }))]], FakeAgent::codex_runtime);
	fx.say("Draw the number line").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["Look at the line."]);
	assert_eq!(last_stop(&fx).as_deref(), Some("stop"), "the turn ended by itself");
	fx.say("Draw it again").await;
	fx.settled().await;
	assert_eq!(fx.replies(), ["Look at the line.", "I'll sketch it."]);
	assert!(fx.requests("turn/interrupt").is_empty(), "godspeed never cut a turn short");
}

/// A homework lesson's turns end with the time now and the time due on the day it is due, after
/// his rules when the session goes on, and never on another day.
#[tokio::test(flavor = "multi_thread")]
async fn a_homework_lesson_ends_with_the_clock_only_on_the_day_it_is_due() {
	let mut fx = lesson("session-due-today", None, vec![vec![text("Problem 1 first.")], vec![text("Good.")], vec![text("Later.")]]);
	let space = fx.app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
	let homework_due = |date: &str| {
		let deadline = fx.app.stores.spaces.add_deadline(&space, &json!({ "name": "HW 7", "kind": "homework", "date": date, "time": "23:59" })).unwrap()["id"].str_or_empty().to_owned();
		fx.app.stores.chats.create_chat("Work on HW 7", Some("homework"), Some(&space), Some(&deadline), &[]).unwrap()["id"].str_or_empty().to_owned()
	};
	let (today, another_day) = (homework_due(&local_day(clock::now_ms())), homework_due("2099-01-15"));
	let last_line = |send: &str| send.lines().last().unwrap_or_default().to_owned();
	fx.chat_id = today;
	for words in ["Start HW 7", "Done with 1"] {
		fx.say(words).await;
		fx.settled().await;
	}
	let sends = fx.sends();
	for send in &sends {
		assert!(last_line(send).starts_with("Now ") && send.ends_with("; due 11:59 PM."), "{send}");
	}
	assert!(sends[1].contains("then their move."), "the rules come before the clock: {}", sends[1]);
	fx.chat_id = another_day;
	fx.say("Start").await;
	fx.settled().await;
	assert!(!fx.sends()[2].contains("; due "), "another day: no clock: {}", fx.sends()[2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_permission_question_lets_the_turn_go_on() {
	let fx = lesson("session-allow", None, vec![vec![bash(), text("Listed.")]]);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	assert_eq!(lesson_work(&fx.app, &fx.chat_id).unwrap().approvals[0], json!({ "id": id, "kind": "permission", "text": "Teacher wants to run this command.", "subject": { "kind": "command", "text": "ls" } }));
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	assert!(!answer_approval(&fx.app, &fx.chat_id, &id, true, None, None), "answered once");
	fx.settled().await;
	assert_eq!(fx.replies(), ["Listed."]);
	assert_eq!(fx.sent("approval")[0]["allow"], json!(true));
}

/// A lesson's turn and a file's reading run at once on the picked agent, each in a session of its
/// own playing its own script: the reading is done while the lesson waits on the learner.
#[tokio::test(flavor = "multi_thread")]
async fn a_lesson_and_a_reading_run_together_each_in_a_session_of_its_own() {
	let fx = lesson("session-with-job", None, vec![vec![bash(), text("Listed.")]]);
	let reading = "You are the extraction stage of a learning app.";
	fx.agent.push_for(reading, vec![tool("submit_findings", json!({ "propositions": [], "chains": [], "reteaches": [] }))]);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;

	let space = fx.app.stores.spaces.create_space(&json!({ "name": "Biology" })).unwrap()["id"].str_or_empty().to_owned();
	let file = write_agent_file(&fx.app, &space, "Study guide.md", b"Mitosis has four phases.", FileKind::Study).unwrap().0["id"].str_or_empty().to_owned();
	let status = || fx.app.stores.spaces.get_space(&space).unwrap()["files"].items().iter().find(|f| f["id"].as_str() == Some(file.as_str())).unwrap()["status"].clone();
	for _ in 0..500 {
		if status() == json!("ready") {
			break;
		}
		clock::sleep(10).await;
	}
	assert_eq!(status(), json!("ready"));
	assert!(is_turn_running(&fx.app, &fx.chat_id), "the lesson still waits on its question");

	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Listed."]);
	let opened = fx.sent("open");
	assert_eq!(opened.len(), 2, "{opened:?}");
	assert_eq!(opened.iter().filter(|m| m["systemPrompt"].str_or_empty().starts_with(reading)).count(), 1, "one session reads, the other teaches");
}

/// The PDF reader a lesson sends out reads in a session of its own, and what it reads shows as a
/// step on the lesson's desk at its page while the lesson's turn lasts. It needs pdfium.
#[tokio::test(flavor = "multi_thread")]
async fn the_pdf_reader_s_lines_are_steps_on_the_lesson_s_desk() {
	let Some(pdfium) = gs_pdf::test_support::pdfium_dir() else { return };
	let root = scratch_dir("session-pdf-steps");
	for name in ["data", "home", "tmp"] {
		std::fs::create_dir_all(root.join(name)).unwrap();
	}
	let app = App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), pdfium), None);
	let pdf = root.join("lines.pdf");
	std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../pdf/tests/fixtures/lines.pdf"), &pdf).unwrap();
	let path = pdf.to_string_lossy().into_owned();
	let fx = lesson_in(app, root, None, vec![vec![tool("pdf", json!({ "path": path, "question": "What is on page 2?" })), bash(), text("Listed.")]], FakeAgent::runtime);
	fx.agent.push_for("You are a PDF reading specialist", vec![tool("pdf_extract", json!({ "pages": "2" })), text("Page 2 lists lines (p. 2).")]);
	fx.say("Read my PDF").await;
	let id = fx.approval().await;

	let step = || lesson_work(&fx.app, &fx.chat_id).unwrap().steps.into_iter().find(|s| s.text == "Reading page 2 of lines.pdf");
	for _ in 0..500 {
		if step().is_some() {
			break;
		}
		clock::sleep(10).await;
	}
	let step = step().expect("the reader's line is a step on the desk");
	assert_eq!(step.reads, Some(json!({ "name": "lines.pdf", "path": path, "kind": "pdf", "from": null, "to": null, "page": 2 })));
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	let opened = fx.sent("open");
	assert!(opened.iter().any(|m| m["systemPrompt"].str_or_empty().starts_with("You are a PDF reading specialist")), "the reader has a session of its own");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_denies_the_waiting_permission_question_and_stops_the_agent() {
	let fx = lesson("session-stop", None, vec![vec![bash(), text("after")]]);
	fx.say("Look at my folder").await;
	fx.approval().await;
	assert!(abort_turn(&fx.app, &fx.chat_id));
	fx.settled().await;
	assert_eq!(fx.sent("approval")[0]["allow"], json!(false));
	for _ in 0..100 {
		if !fx.sent("interrupt").is_empty() {
			return;
		}
		clock::sleep(10).await;
	}
	panic!("the agent was never stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_during_the_turn_goes_to_claude_code_as_the_next_turn() {
	let fx = lesson("session-steer", None, vec![vec![bash(), text("first")], vec![text("second")]]);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("also this", "steer_1"), SentFrom::Window));
	answer_approval(&fx.app, &fx.chat_id, &id, true, None, None);
	fx.settled().await;
	assert_eq!(fx.replies(), ["first", "second"]);
	assert!(fx.sends()[1].contains("also this"));
	let steer_at = fx.messages().iter().position(|m| m["id"].as_str() == Some("steer_1")).unwrap_or_else(|| panic!("the steer is saved: {:?}", fx.messages()));
	assert_eq!(fx.messages()[steer_at + 1]["content"][0]["text"].as_str(), Some("second"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_during_the_turn_goes_to_codex_in_the_same_turn() {
	let fx = lesson_on("session-steer-codex", None, vec![vec![bash(), text("after")]], FakeAgent::codex_runtime);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	assert!(steer_live_chat(&fx.app, &fx.chat_id, new_user_steer("also this", "steer_1"), SentFrom::Window));
	for _ in 0..500 {
		if !fx.requests("turn/steer").is_empty() {
			break;
		}
		clock::sleep(10).await;
	}
	answer_approval(&fx.app, &fx.chat_id, &id, true, None, None);
	fx.settled().await;
	let steers = fx.requests("turn/steer");
	assert_eq!(steers.len(), 1, "{:?}", fx.agent.sent());
	assert_eq!(steers[0]["params"]["input"][0]["text"].as_str(), Some("also this"));
	assert_eq!(fx.requests("turn/start").len(), 1, "the message joined the turn that was running");
	assert_eq!(fx.replies(), ["after"]);
	let steer_at = fx.messages().iter().position(|m| m["id"].as_str() == Some("steer_1")).unwrap_or_else(|| panic!("the steer is saved: {:?}", fx.messages()));
	assert_eq!(fx.messages()[steer_at + 1]["content"][0]["text"].as_str(), Some("after"));
}

/// Antigravity's answer to a permission question holds no words, so the learner's note goes to it
/// as the next turn. The other agents hear the note with the refusal, and never twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_with_a_refusal_reaches_every_agent_once() {
	const NOTE: &str = "use the notes in week 3";
	let refused = |label: &'static str, runtime: fn(&FakeAgent) -> Runtime| async move {
		let fx = lesson_on(label, None, vec![vec![bash(), text("first")], vec![text("second")]], runtime);
		fx.say("Look at my folder").await;
		let id = fx.approval().await;
		assert!(answer_approval(&fx.app, &fx.chat_id, &id, false, Some(NOTE.to_owned()), None));
		fx.settled().await;
		fx
	};
	let agy = refused("session-refusal-note-agy", FakeAgent::antigravity_runtime).await;
	assert_eq!(agy.replies(), ["first", "second"]);
	let prompts = agy.requests("session/prompt");
	assert_eq!(prompts.len(), 2);
	assert!(gs_json::stringify(&prompts[1]).contains(NOTE), "{:?}", prompts[1]);
	assert_eq!(agy.messages().iter().filter(|m| Role::User.is(m) && m["content"].as_str() == Some(NOTE)).count(), 1, "the note shows in the chat as the learner's line");

	let claude = refused("session-refusal-note", FakeAgent::runtime).await;
	assert_eq!(claude.replies(), ["first"], "no turn follows for the note");
	assert_eq!(claude.sent("approval")[0]["message"], json!(format!("{TOOL_REFUSED} They wrote: {NOTE}")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_command_is_saved_as_refused_and_one_stopped_while_it_asks_as_stopped() {
	for (label, stop, output) in [("session-refused-row", false, TOOL_REFUSED), ("session-stopped-row", true, TOOL_STOPPED)] {
		let fx = lesson_on(label, None, vec![vec![bash(), text("after")]], FakeAgent::codex_runtime);
		fx.say("Look at my folder").await;
		let id = fx.approval().await;
		if stop {
			assert!(abort_turn(&fx.app, &fx.chat_id));
		} else {
			assert!(answer_approval(&fx.app, &fx.chat_id, &id, false, None, None));
		}
		fx.settled().await;
		let messages = fx.messages();
		let marker = messages.iter().find(|m| is_custom(m, OWN_TOOL_MARKER)).unwrap_or_else(|| panic!("no own-tool marker: {messages:?}"));
		assert_eq!((marker["details"]["output"].as_str(), marker["details"]["isError"].as_bool()), (Some(output), Some(true)), "{label}");
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_the_agent_cannot_go_on_with_rolls_over_to_a_new_one() {
	let fx = lesson("session-resume", None, vec![vec![text("hello")], vec![FakeStep::Fail("No conversation found".to_owned())], vec![text("again")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let first = fx.record()["agentSession"]["id"].str_or_empty().to_owned();
	// As after a restart: the session is no longer open, so the lesson resumes it.
	fx.app.turns.sessions.lock().clear();
	fx.say("more").await;
	fx.settled().await;
	let opens: Vec<Json> = fx.sent("open").iter().map(|o| o["resume"].clone()).collect();
	assert_eq!(opens, [Json::Null, json!(first), Json::Null]);
	assert_eq!(fx.replies(), ["hello", "again"]);
	assert!(fx.sends()[2].contains("Teach me sets"), "the new session gets the whole lesson");
	assert_ne!(fx.record()["agentSession"]["id"].as_str(), Some(first.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_instructions_roll_over_to_a_new_session() {
	let fx = lesson("session-hash", None, vec![vec![text("hello")], vec![text("again")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let mut stored = fx.record()["agentSession"].clone();
	stored.try_set("promptHash", "an older prompt").unwrap();
	fx.app.stores.chats.set_agent_session(&fx.chat_id, &stored).unwrap();
	fx.say("more").await;
	fx.settled().await;
	assert_eq!(fx.sent("open")[1]["resume"], Json::Null);
	let sends = fx.sends();
	assert!(sends[1].contains("Teach me sets") && !sends[1].contains("One idea per reply"), "{}", sends[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_mark_that_points_at_nothing_is_taken_out_and_noted_for_the_next_reply() {
	let fx = lesson("session-cites", None, vec![vec![text("Sets are collections [[f_000000000000:9]].")], vec![text("ok")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	assert!(!fx.replies()[0].contains("[["), "{}", fx.replies()[0]);
	fx.say("more").await;
	fx.settled().await;
	assert!(fx.sends()[1].starts_with(&format!("{LAST_REPLY_LEAD}\nRemoved source marks that don't point at a passage of a space file: f_000000000000:9.")), "{}", fx.sends()[1]);
	assert_eq!(fx.sends()[1].matches("Removed source marks").count(), 1, "told once: {}", fx.sends()[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_legacy_talk_record_loses_the_same_mark_and_notes_it_for_the_next_reply() {
	let fx = lesson("session-talk-cites", Some("talk"), vec![vec![text("Sets are collections [[f_000000000000:9]].")]]);
	fx.say("What is a set?").await;
	fx.settled().await;
	assert!(!fx.replies()[0].contains("[["), "{}", fx.replies()[0]);
	assert!(!fx.app.turns.notes.lock().is_empty(), "legacy talk chats note removed marks like any chat");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_study_reply_with_a_list_of_questions_is_noted_for_the_next_reply() {
	let fx = lesson("session-prose", Some("study"), vec![vec![text(QUESTIONS)], vec![text("ok")]]);
	fx.say("Teach me regularization").await;
	fx.settled().await;
	assert_eq!(fx.replies(), [QUESTIONS], "the words were shown and are kept");
	fx.say("more").await;
	fx.settled().await;
	assert!(fx.sends()[1].starts_with(&format!("{LAST_REPLY_LEAD}\n{}", Nudge::QuestionList.note())), "{}", fx.sends()[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_with_bad_arguments_is_an_error_and_the_turn_goes_on() {
	let fx = lesson("session-tool-error", None, vec![vec![tool("ask_user_question", json!({})), text("Let me ask that again.")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let result = fx.messages().into_iter().find(|m| Role::ToolResult.is(m)).expect("the failed call's result is saved");
	assert_eq!(result["isError"].as_bool(), Some(true));
	assert_eq!(fx.replies(), ["Let me ask that again."], "a failed question does not end the turn");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_of_one_step_stay_in_one_message() {
	let fx = lesson("session-step", None, Vec::new());
	let home = fx.app.paths.home.to_string_lossy().into_owned();
	fx.agent.push(vec![FakeStep::Calls(vec![("ls".to_owned(), json!({ "path": home })), ("ls".to_owned(), json!({ "path": home }))]), text("Two looks.")]);
	fx.say("What is in my folder?").await;
	fx.settled().await;
	// Each message as its role and the ids of its calls: no call is written twice, none waits.
	let shape: Vec<String> = fx
		.messages()
		.iter()
		.map(|m| {
			let ids: Vec<&str> = m["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")).map(|b| b["id"].str_or_empty()).collect();
			format!("{} {}{}", m["role"].str_or_empty(), ids.join(","), m["toolCallId"].str_or_empty())
		})
		.collect();
	assert_eq!(shape, ["custom ", "user ", "assistant toolu_1.0,toolu_1.1", "toolResult toolu_1.0", "toolResult toolu_1.1", "assistant "], "{:?}", fx.messages());
}

/// A lesson's session starts on the model the learner picked for the agent; a job keeps the
/// agent's own default.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_lesson_session_starts_on_the_picked_model() {
	for runtime in [FakeAgent::runtime as fn(&FakeAgent) -> Runtime, FakeAgent::codex_runtime] {
		let fx = lesson_on("session-model", None, vec![vec![text("Sets, then.")]], runtime);
		let agent = folder_agent(&fx.app);
		let mut picked = gs_json::Obj::new();
		picked.insert(agent.name(), "a-picked-model");
		set_agent_models(&fx.app, &Json::Obj(picked)).unwrap();
		fx.say("Teach me sets").await;
		fx.settled().await;
		let opened = if agent == FolderAgent::Claude { fx.sent("open")[0]["model"].clone() } else { fx.requests("thread/start")[0]["params"]["model"].clone() };
		assert_eq!(opened.as_str(), Some("a-picked-model"), "{}", agent.name());
	}
}

/// A Codex thread with no effort saved is sent its model's default with its first turn, opened or
/// resumed, so a resumed thread cannot keep an effort it had before. A model that offers no
/// levels is sent none, its named default included.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_thread_runs_at_its_models_default_effort_when_none_is_saved() {
	let turns = ["Sets.", "More.", "Faster.", "Again."].map(|words| vec![text(words)]).to_vec();
	let fx = lesson_on("session-codex-effort", None, turns, FakeAgent::codex_runtime);
	let say = |words: &'static str| {
		let fx = &fx;
		async move {
			fx.say(words).await;
			fx.settled().await;
		}
	};
	say("Teach me sets").await;
	say("Go on").await;
	set_agent_models(&fx.app, &json!({ "codex": "gpt-6-luna" })).unwrap();
	say("Faster now").await;
	fx.app.turns.sessions.lock().clear();
	say("And again").await;
	assert_eq!(fx.requests("thread/resume").len(), 1, "the last turn resumed the thread");
	let sent = |field: &str| fx.requests("turn/start").iter().map(|start| start["params"][field].clone()).collect::<Vec<_>>();
	assert_eq!(sent("model"), [Json::Null, Json::Null, json!("gpt-6-luna"), Json::Null]);
	assert_eq!(sent("effort"), [json!("medium"), Json::Null, Json::Null, Json::Null], "gpt-6-luna offers no levels");
}

/// Switching a kept live lesson session back to Default calls set_model on the live session on
/// both Claude Code (`"default"`) and Codex (the agent's default model id, with its default effort).
#[tokio::test(flavor = "multi_thread")]
async fn a_kept_lesson_session_resets_back_to_default_on_claude_and_codex() {
	let turns = || ["One.", "Two.", "Three."].map(|words| vec![text(words)]).to_vec();

	let claude = lesson("session-reset-claude", None, turns());
	set_chat_model(&claude.app, &claude.chat_id, Some("sonnet")).unwrap();
	claude.say("Start").await;
	claude.settled().await;
	set_chat_model(&claude.app, &claude.chat_id, None).unwrap();
	claude.say("Back to default").await;
	claude.settled().await;
	claude.say("Stay on default").await;
	claude.settled().await;
	assert_eq!(claude.sent("open").len(), 1);
	assert_eq!(claude.sent("model").iter().map(|m| m["model"].clone()).collect::<Vec<_>>(), [json!("default")]);

	let codex = lesson_on("session-reset-codex", None, turns(), FakeAgent::codex_runtime);
	set_chat_model(&codex.app, &codex.chat_id, Some("gpt-6-luna")).unwrap();
	codex.say("Start").await;
	codex.settled().await;
	set_chat_model(&codex.app, &codex.chat_id, None).unwrap();
	codex.say("Back to default").await;
	codex.settled().await;
	codex.say("Stay on default").await;
	codex.settled().await;
	assert_eq!(codex.requests("thread/start").len(), 1);
	let sent = |field: &str| codex.requests("turn/start").iter().map(|start| start["params"][field].clone()).collect::<Vec<_>>();
	assert_eq!(sent("model"), [Json::Null, json!("gpt-6.1-sol"), Json::Null]);
	assert_eq!(sent("effort"), [Json::Null, json!("medium"), Json::Null]);
}

/// Claude Code can refuse a new model or effort after godspeed sent it. The reply under way is still
/// the answer to its own message, and the next turn asks for the change again, also for the
/// agent's own default, which has no name in the chat.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_claude_code_refuses_keeps_the_reply_and_is_asked_for_again() {
	let fx = lesson("session-refused-change", None, ["One.", "Two.", "Three."].map(|words| vec![text(words)]).to_vec());
	fx.agent.refuse_changes();
	set_chat_model(&fx.app, &fx.chat_id, Some("sonnet")).unwrap();
	fx.say("Start").await;
	fx.settled().await;
	set_chat_model(&fx.app, &fx.chat_id, None).unwrap();
	set_chat_effort(&fx.app, &fx.chat_id, Some("high")).unwrap();
	for words in ["Back to default", "Go on"] {
		fx.say(words).await;
		fx.settled().await;
		assert_eq!(turn_failure(&fx.app, &fx.chat_id), None, "{words}");
	}
	assert_eq!(fx.replies(), ["One.", "Two.", "Three."]);
	assert_eq!(fx.sent("open").len(), 1, "the session goes on");
	let asked = |field: &str| fx.sent(field).iter().map(|m| m[field].clone()).collect::<Vec<_>>();
	assert_eq!(asked("model"), [json!("default"), json!("default")]);
	assert_eq!(asked("effort"), [json!("high"), json!("high")]);
}

/// A session keeps the model it last had when it is opened again, so a chat set back to Default
/// while its session was closed names the agent's default as it resumes.
#[tokio::test(flavor = "multi_thread")]
async fn a_lesson_set_back_to_default_resumes_its_session_on_the_agents_default_model() {
	async fn resumed(label: &str, picked: &str, runtime: fn(&FakeAgent) -> Runtime) -> Lesson {
		let fx = lesson_on(label, None, vec![vec![text("One.")], vec![text("Two.")]], runtime);
		set_chat_model(&fx.app, &fx.chat_id, Some(picked)).unwrap();
		fx.say("Start").await;
		fx.settled().await;
		// As after a restart: the session is no longer open, so the lesson resumes it.
		fx.app.turns.sessions.lock().clear();
		set_chat_model(&fx.app, &fx.chat_id, None).unwrap();
		fx.say("Back to default").await;
		fx.settled().await;
		fx
	}

	let claude = resumed("session-resume-default-claude", "sonnet", FakeAgent::runtime).await;
	let opens = claude.sent("open");
	assert_eq!((opens.len(), opens[1]["resume"].is_null()), (2, false), "the second turn resumed the session");
	assert_eq!(opens[1]["model"], json!("default"));

	let codex = resumed("session-resume-default-codex", "gpt-6-luna", FakeAgent::codex_runtime).await;
	let resumes = codex.requests("thread/resume");
	assert_eq!(resumes.len(), 1);
	assert_eq!(resumes[0]["params"]["model"], json!("gpt-6.1-sol"));

	let agy = resumed("session-resume-default-agy", "gemini-pro-orchestrator-neon", FakeAgent::antigravity_runtime).await;
	assert_eq!(agy.requests("session/resume").len(), 1);
	let models: Vec<String> = config_options(&agy).into_iter().filter(|option| option.starts_with("model=")).collect();
	assert_eq!(models, ["model=gemini-pro-orchestrator-neon", "model=gemini-4-neon"]);
}

/// The options Antigravity was given for the lesson's own session, in order, as "option=value".
fn config_options(fx: &Lesson) -> Vec<String> {
	let session = fx.requests("session/prompt")[0]["params"]["sessionId"].clone();
	fx.requests("session/set_config_option").iter().map(|m| &m["params"]).filter(|params| params["sessionId"] == session).map(|params| format!("{}={}", params["configId"].str_or_empty(), params["value"].str_or_empty())).collect()
}

/// Antigravity runs a model it changes to at that model's own effort, so the learner's effort is
/// sent again after the model.
#[tokio::test(flavor = "multi_thread")]
async fn an_antigravity_lesson_keeps_its_effort_when_the_model_changes() {
	let fx = lesson_on("session-agy-effort", None, vec![vec![text("One.")], vec![text("Two.")]], FakeAgent::antigravity_runtime);
	set_chat_effort(&fx.app, &fx.chat_id, Some("low")).unwrap();
	fx.say("Start").await;
	fx.settled().await;
	set_chat_model(&fx.app, &fx.chat_id, Some("gemini-4-neon")).unwrap();
	fx.say("On this model").await;
	fx.settled().await;
	assert_eq!(config_options(&fx), ["thought_level=low", "model=gemini-4-neon", "thought_level=low"]);
}

/// Stop leaves a turn the agent has not ended. Its late end would end the next reply, so the next
/// turn runs on a new session.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_left_before_its_end_is_not_gone_on_with() {
	let fx = lesson_on("session-left-unfinished", None, vec![vec![FakeStep::Silence], vec![text("Sets, then.")]], FakeAgent::antigravity_runtime);
	fx.agent.ignore_stop();
	fx.say("Teach me sets").await;
	for _ in 0..500 {
		if !fx.requests("session/prompt").is_empty() {
			break;
		}
		clock::sleep(10).await;
	}
	assert!(abort_turn(&fx.app, &fx.chat_id));
	fx.settled().await;
	assert!(fx.record()["agentSession"].is_null(), "the record names no session to resume");
	assert!(!fx.app.turns.sessions.lock().contains_key(&fx.chat_id), "closed");

	fx.say("Again").await;
	fx.settled().await;
	let prompts = fx.requests("session/prompt");
	assert_eq!(prompts.len(), 2);
	assert_ne!(prompts[0]["params"]["sessionId"], prompts[1]["params"]["sessionId"]);
	assert_eq!(fx.replies().last().map(String::as_str), Some("Sets, then."));
}

/// Try again after a failed reply runs on from the record on a new session: the agent hears the
/// learner's line once and answers it once, and the record holds the line once.
#[tokio::test(flavor = "multi_thread")]
async fn try_again_after_a_failed_reply_answers_the_line_once() {
	const LINE: &str = "Why are sets unordered?";
	for runtime in [FakeAgent::runtime as fn(&FakeAgent) -> Runtime, FakeAgent::codex_runtime] {
		let fx = lesson_on("session-try-again", None, vec![vec![FakeStep::Fail("overloaded".to_owned())], vec![text("Order is not part of a set.")]], runtime);
		let agent = folder_agent(&fx.app);
		fx.say(LINE).await;
		fx.settled().await;
		let retry = handle_chat_input(&fx.app, &fx.chat_id, TurnInput::Chat(ChatInput::Continue), Some(SentFrom::Window)).await;
		assert_eq!(retry, TurnStartOutcome::Accepted);
		fx.settled().await;
		let (opens, inputs): (usize, Vec<String>) = if agent == FolderAgent::Claude {
			(fx.sent("open").len(), fx.sends())
		} else {
			let words = |t: &Json| t["params"]["input"].items().iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
			(fx.requests("thread/start").len(), fx.requests("turn/start").iter().map(words).collect())
		};
		assert_eq!(opens, 2, "{}: Try again opens a new session", agent.name());
		assert_eq!(inputs.len(), 2, "{}", agent.name());
		assert_eq!(inputs[1].matches(LINE).count(), 1, "{}: the new session hears the line once", agent.name());
		assert_eq!(fx.replies(), ["Order is not part of a set."], "{}", agent.name());
		let users = fx.messages().iter().filter(|m| Role::User.is(m) && m["content"].as_str() == Some(LINE)).count();
		assert_eq!(users, 1, "{}: the record holds the line once", agent.name());
	}
}

/// A turn that fails before it is attached to still says so: a view that reads the lesson after
/// the turn ended sees the failure, and the next turn starts without it.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_turn_is_remembered_for_a_view_that_reads_it_later() {
	let fx = lesson("session-failed-late", None, vec![vec![text("Sets, then.")]]);
	use_runtime(&fx.app, missing_agent());
	fx.say("Teach me sets").await;
	fx.settled().await;
	assert_eq!(
		turn_failure(&fx.app, &fx.chat_id).as_deref(),
		Some("godspeed's Claude helper is missing: /nonexistent/claude-helper.mjs"),
	);
	use_runtime(&fx.app, fx.agent.runtime());
	fx.say("again").await;
	fx.settled().await;
	assert_eq!(turn_failure(&fx.app, &fx.chat_id), None, "the next turn starts without the old failure");
	assert_eq!(fx.replies(), ["Sets, then."]);
}

/// The lists of chats tell a reply that failed in the middle; one the learner stopped did not fail.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_failed_in_the_middle_is_listed_as_failed_until_the_next_one() {
	let fx = lesson("session-failed-listed", None, vec![vec![text("Sets are"), FakeStep::Fail("overloaded".to_owned())], vec![FakeStep::Silence]]);
	let listed_as_failed = || all_sessions(&fx.app).iter().find(|chat| chat["id"].as_str() == Some(&fx.chat_id)).unwrap()["failed"].truthy();
	fx.say("Teach me sets").await;
	fx.settled().await;
	assert!(listed_as_failed(), "a chat that is not on screen says nothing of its failed reply");
	fx.say("again").await;
	assert!(!listed_as_failed(), "the next turn starts without the old failure");
	assert!(abort_turn(&fx.app, &fx.chat_id));
	fx.settled().await;
	assert!(!listed_as_failed(), "a reply the learner stopped is listed as failed");
}

/// A Claude Code runtime that cannot start because its helper is not there.
fn missing_agent() -> Runtime {
	let env = AgentEnv::fixed(vec![(std::ffi::OsString::from("PATH"), std::ffi::OsString::new())]);
	Runtime::claude(Arc::new(env), std::path::PathBuf::from("/nonexistent/claude-helper.mjs"), Some("claude".to_owned()))
}

/// A new install has no godspeed folder: the first session sets it up, so the agent finds its
/// space-setup steps there, and what an older godspeed left in the folder goes.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_session_sets_up_the_godspeed_folder() {
	let fx = lesson("session-folder", Some("talk"), vec![vec![text("Let's set one up.")]]);
	let folder = std::path::PathBuf::from(agent_folder(&fx.app));
	std::fs::create_dir_all(&folder).unwrap();
	gs_base::fsx::write_text_atomic(&folder.join("CLAUDE.md"), "<!-- godspeed rewrites this file each time it starts. Put your own notes for Claude in CLAUDE.local.md. -->\n").unwrap();
	assert!(!folder.join(".godspeed/setup-spaces.md").exists());
	fx.say("Set up a space").await;
	fx.settled().await;
	assert!(folder.join(".godspeed/setup-spaces.md").is_file(), "the space-setup steps are there");
	assert!(!folder.join("CLAUDE.md").exists(), "an older godspeed's file goes");
	assert_eq!(fx.sent("open")[0]["cwd"].as_str(), folder.to_str());
	assert_eq!(fx.replies(), ["Let's set one up."]);
}

/// A chat used just before the learner picks another godspeed folder works in the new one from its
/// next message, in a new session that gets the whole chat.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_godspeed_folder_rolls_over_to_a_session_that_works_in_it() {
	let fx = lesson("session-new-folder", None, vec![vec![text("hello")], vec![text("again")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let moved = fx.app.paths.home.join("moved").to_string_lossy().into_owned();
	set_up_agent_folder(&fx.app, &moved).unwrap();
	fx.say("more").await;
	fx.settled().await;
	let opened = fx.sent("open");
	assert_eq!(opened.len(), 2, "{opened:?}");
	assert_eq!((opened[1]["cwd"].as_str(), opened[1]["resume"].clone()), (Some(moved.as_str()), Json::Null));
	assert!(fx.sends()[1].contains("Teach me sets"), "{}", fx.sends()[1]);
}

/// Web search switched off in Settings reaches a chat that is already open: its next message opens
/// a session in which the agent has no web search of its own.
#[tokio::test(flavor = "multi_thread")]
async fn web_search_switched_off_reaches_an_open_chat_with_its_next_message() {
	let turns = || vec![vec![text("hello")], vec![text("again")]];
	let claude = lesson("session-web-off", None, turns());
	let codex = lesson_on("session-web-off-codex", None, turns(), FakeAgent::codex_runtime);
	for fx in [&claude, &codex] {
		fx.say("Teach me sets").await;
		fx.settled().await;
		patch_settings_section(&fx.app, "agent", &json!({ "tools": { "research": false } })).unwrap();
		fx.say("more").await;
		fx.settled().await;
	}
	let opened = claude.sent("open");
	assert_eq!(opened.iter().map(|open| open["webSearch"].clone()).collect::<Vec<_>>(), [json!(true), json!(false)]);
	assert!(opened[1]["systemPrompt"].str_or_empty().contains("Web search is off"), "the teacher is told");
	let started = codex.requests("thread/start");
	assert_eq!(started.iter().map(|start| start["params"]["config"]["web_search"].clone()).collect::<Vec<_>>(), [Json::Null, json!("disabled")]);
}

/// A PDF the learner attaches is saved in the chat's own folder, which the agent reads without
/// asking: Claude Code takes it as an added folder, and Codex's sandbox reads every folder. A
/// space file made from it keeps the name the learner gave it.
#[tokio::test(flavor = "multi_thread")]
async fn an_attached_pdf_is_read_without_asking_and_keeps_its_name_in_a_space() {
	let fx = lesson("session-attached-pdf", Some("talk"), vec![vec![text("A space from your notes, then.")]]);
	let pdf = ChatAttachment { name: "graph notes.pdf".to_owned(), mime_type: "application/pdf".to_owned(), data: base64::encode(b"%PDF-1.4 notes") };
	let sent = handle_chat_input(&fx.app, &fx.chat_id, TurnInput::Chat(ChatInput::Text { text: "Make a space from this".to_owned(), attachments: Some(vec![pdf]), about: None }), Some(SentFrom::Window)).await;
	assert_eq!(sent, TurnStartOutcome::Accepted);
	fx.settled().await;
	let parts: Vec<Json> = fx.messages().iter().flat_map(|m| m["content"].items().to_vec()).collect();
	let (_, path) = parts.iter().find_map(|part| pdf_note_of(part["text"].as_str()?)).expect("the PDF's note");
	assert!(parts.iter().any(|part| part["text"].str_or_empty().ends_with("\nRead it with the pdf tool when you need its content.")), "every chat has the pdf tool");
	let read_dirs = fx.sent("open")[0]["readDirs"].clone();
	assert_eq!(read_dirs.items().len(), 1);
	assert!(std::path::Path::new(&path).starts_with(read_dirs[0].str_or_empty()), "{path} is in a folder the agent reads without asking");
	assert!(std::path::Path::new(&path).file_name().unwrap().to_string_lossy().ends_with("-graph notes.pdf"), "stored by its content");
	let space_id = fx.app.stores.spaces.create_space(&json!({ "name": "Graphs" })).unwrap()["id"].str_or_empty().to_owned();
	let file = add_file_from_path(&fx.app, &space_id, &path, FileKind::Study).unwrap();
	assert_eq!(file["name"].as_str(), Some("graph notes.pdf"));
}

/// Picking Claude Code closes the Codex chats' idle sessions and lets go of Codex's runtime, so
/// `codex app-server` stops at once instead of when godspeed quits.
#[tokio::test(flavor = "multi_thread")]
async fn picking_the_other_agent_stops_the_first_one_s_idle_sessions() {
	let fx = lesson_on("session-switch", None, vec![vec![text("Sets, then.")]], FakeAgent::codex_runtime);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let codex = Arc::downgrade(&crate::app::agents::runtime(&fx.app));
	assert!(fx.app.turns.sessions.lock().contains_key(&fx.chat_id), "the idle session is kept for the next turn");
	set_folder_agent(&fx.app, FolderAgent::Claude).unwrap();
	assert!(!fx.app.turns.sessions.lock().contains_key(&fx.chat_id), "closed");
	let_go(&codex).await;
}

/// A chat with an open session starts the new command at its next message, on the same session.
/// Saving the command it already has starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_start_command_is_used_from_the_next_message_on() {
	let fx = lesson("session-start-command", None, vec![vec![text("Sets, then.")], vec![text("Unions.")], vec![text("Subsets.")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	set_start_command(&fx.app, FolderAgent::Claude, "").unwrap();
	fx.say("And unions?").await;
	fx.settled().await;
	assert_eq!(fx.sent("open").len(), 1, "the command it had already is no reason to open again");

	set_start_command(&fx.app, FolderAgent::Claude, "claude-work").unwrap();
	use_runtime(&fx.app, fx.agent.runtime());
	fx.say("And subsets?").await;
	fx.settled().await;
	let opens = fx.sent("open");
	assert_eq!(opens.len(), 2, "the next message runs on the new command");
	assert_eq!(opens[1]["resume"], fx.record()["agentSession"]["id"]);
	assert_eq!(fx.replies(), ["Sets, then.", "Unions.", "Subsets."]);
}

/// A turn still running when the learner picks the other agent keeps its session to the end, and
/// it closes when the turn settles.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_running_through_the_pick_closes_its_session_when_it_settles() {
	let fx = lesson_on("session-switch-running", None, vec![vec![bash(), text("Listed.")]], FakeAgent::codex_runtime);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	let codex = Arc::downgrade(&crate::app::agents::runtime(&fx.app));
	set_folder_agent(&fx.app, FolderAgent::Claude).unwrap();
	assert!(fx.app.turns.sessions.lock().contains_key(&fx.chat_id), "the running turn keeps its session");
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Listed."]);
	assert!(!fx.app.turns.sessions.lock().contains_key(&fx.chat_id), "closed once the turn settled");
	let_go(&codex).await;
}

/// An update closes the idle chats' sessions on that agent, so its program ends and Windows can
/// replace the file. A chat in a turn keeps its session. The stand-in itself has no update.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_lets_go_of_the_agent_s_sessions_and_leaves_a_running_turn() {
	let mut fx = lesson_on("session-update", None, vec![vec![text("Sets, then.")], vec![bash(), text("Listed.")]], FakeAgent::codex_runtime);
	fx.say("Teach me sets").await;
	fx.settled().await;
	let space = fx.record()["spaceId"].str_or_empty().to_owned();
	let running = fx.app.stores.chats.create_chat("Files", None, Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let idle = std::mem::replace(&mut fx.chat_id, running);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	let kept = |chat_id: &str| fx.app.turns.sessions.lock().contains_key(chat_id);
	assert!(kept(&idle) && kept(&fx.chat_id));
	start_update(&fx.app).await.unwrap_err();
	assert!(!kept(&idle) && !kept(&fx.chat_id), "no chat's next message goes to the program as it was");
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Listed."]);
}

/// Once a check finds an agent that was too old new enough, no chat goes on with what the old program
/// opened: not an idle one, and not one whose reply ran meanwhile, from its next message on.
#[tokio::test(flavor = "multi_thread")]
async fn an_updated_agent_is_used_from_each_chat_s_next_message_on() {
	let mut fx = lesson("session-updated", None, vec![vec![text("Sets, then.")], vec![bash(), text("Listed.")], vec![text("Done.")]]);
	fx.say("Teach me sets").await;
	fx.settled().await;
	checked(&fx.app).await;
	found_too_old(&fx.app);
	let space = fx.record()["spaceId"].str_or_empty().to_owned();
	let running = fx.app.stores.chats.create_chat("Files", None, Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let idle = std::mem::replace(&mut fx.chat_id, running);
	fx.say("Look at my folder").await;
	let id = fx.approval().await;
	check_health(&fx.app);
	checked(&fx.app).await;
	assert!(!fx.app.turns.sessions.lock().contains_key(&idle), "the idle chat holds the old program");
	assert!(answer_approval(&fx.app, &fx.chat_id, &id, true, None, None));
	fx.settled().await;
	assert_eq!(fx.replies(), ["Listed."], "the running reply went on to its end");
	let before = fx.sent("open").len();
	fx.say("Anything else?").await;
	fx.settled().await;
	let opens = fx.sent("open");
	assert_eq!((opens.len(), &opens[before]["resume"]), (before + 1, &fx.record()["agentSession"]["id"]));
}

/// Waits until nothing holds `runtime`; the health check the pick starts makes the new agent's.
async fn let_go(runtime: &std::sync::Weak<Runtime>) {
	for _ in 0..500 {
		if runtime.upgrade().is_none() {
			return;
		}
		clock::sleep(10).await;
	}
	panic!("something still holds the first agent's runtime");
}
