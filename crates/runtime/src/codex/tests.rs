//! The Codex adapter against recorded app-server turns, over in-memory pipes.

use std::sync::atomic::Ordering;

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::event::{Ask, End, Part, SessionEvent, ToolCall, ToolReply, Usage};
use crate::health::{Check, Problem};
use crate::session::{Runtime, Session, SessionSpec};
use crate::test_peer::{Peer, Seen, both, count_told, events_until_end, fixture, next, replay, runtime, seen_until_end, spec, text_reply};

/// Opens a session on a new app-server: the handshake, and the thread started or resumed. Gives
/// the thread request's params too.
async fn open(runtime: &Runtime, peers: &mut UnboundedReceiver<Peer>, resume: Option<&str>) -> (Session, Peer, Json) {
	open_with(runtime, peers, spec(resume)).await
}

async fn open_with(runtime: &Runtime, peers: &mut UnboundedReceiver<Peer>, spec: SessionSpec) -> (Session, Peer, Json) {
	let resume = spec.resume.clone();
	let resume = resume.as_deref();
	let (session, (peer, params)) = both(runtime.open(spec), async {
		let mut peer = peers.recv().await.unwrap();
		let init = peer.answer("initialize", json!({ "userAgent": "godspeed/0.169.0", "codexHome": "/h", "platformFamily": "unix", "platformOs": "macos" })).await;
		assert_eq!(init["capabilities"], json!({ "experimentalApi": true, "requestAttestation": false }));
		assert_eq!(peer.recv().await, json!({ "method": "initialized" }));
		let method = if resume.is_some() { "thread/resume" } else { "thread/start" };
		let params = peer.answer(method, json!({ "thread": { "id": resume.unwrap_or("thr_1") }, "model": "gpt-6-luna" })).await;
		(peer, params)
	}).await;
	(session.unwrap(), peer, params)
}

/// Starts a turn and answers `turn/start`; gives its params.
async fn send(session: &Session, peer: &mut Peer, turn: &str) -> Json {
	let input = [Part::Text("Explain what a derivative is.".into())];
	let (sent, params) = both(session.send(&input), peer.answer("turn/start", json!({ "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }))).await;
	sent.unwrap();
	params
}

fn note(method: &str, params: Json) -> Json {
	json!({ "method": method, "params": params })
}

#[tokio::test]
async fn a_thread_starts_with_godspeeds_tools_and_without_what_codex_adds_by_default() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, params) = open(&runtime, &mut peers, None).await;
	assert_eq!(session.native_id(), "thr_1");
	assert_eq!(
		params,
		json!({
			"cwd": "/work",
			"model": "claude-sonnet-5-5",
			"sandbox": "workspace-write",
			"approvalPolicy": "on-request",
			"developerInstructions": "You are a tutor inside godspeed.",
			"config": { "features.apps": false, "agents.enabled": false, "skills.include_instructions": false, "project_doc_max_bytes": 0, "features.code_mode.direct_only_tool_namespaces": ["godspeed"] },
			"dynamicTools": [{
				"type": "namespace",
				"name": "godspeed",
				"description": "The tools of godspeed, the app this session runs in.",
				"tools": [{ "type": "function", "name": "quiz", "description": "Show the learner one quiz question.", "inputSchema": { "type": "object", "properties": { "question": { "type": "string" } }, "required": ["question"] } }],
			}],
			"ephemeral": false,
		})
	);
	let turn = send(&session, &mut peer, "turn_1").await;
	assert_eq!(turn, json!({ "threadId": "thr_1", "input": [{ "type": "text", "text": "Explain what a derivative is.", "text_elements": [] }] }));
}

#[tokio::test]
async fn a_threads_effort_goes_with_its_first_turn_since_a_thread_starts_without_one() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, params) = open_with(&runtime, &mut peers, SessionSpec { effort: Some("low".into()), ..spec(None) }).await;
	assert!(params["effort"].is_null());
	assert_eq!(send(&session, &mut peer, "turn_1").await["effort"], json!("low"));
	assert!(send(&session, &mut peer, "turn_2").await["effort"].is_null(), "Codex keeps it for the turns after");
}

#[tokio::test]
async fn a_recorded_lesson_turn_streams_its_reply_around_a_tool() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_1").await;
	let (mut seen, answers) = replay(&mut peer, &session, &fixture("codex-lesson.jsonl"), &text_reply("unused")).await;
	seen.extend(seen_until_end(&session).await);
	assert!(answers.is_empty());
	let first = "I’ll check the learner’s study spaces first, then tailor a brief beginner explanation.";
	let second = "A derivative tells you how quickly something is changing at a particular moment. Imagine a car’s position changing over time: its derivative is the car’s speed right then. On a graph, it’s the slope of the curve at one point. If a curve is steep there, what does that tell you about how quickly the value is changing?";
	assert_eq!(
		seen,
		[
			Seen::Started,
			Seen::Delta("I’ll check the learner’s study spaces first, ".into()),
			Seen::Delta("then tailor a brief beginner explanation.".into()),
			Seen::Done(first.into()),
			Seen::Own("mcpToolCall".into(), false),
			Seen::Own("mcpToolCall".into(), true),
			Seen::Usage(Usage { input: 39273, cached: 39040, written: 0, output: 72 }),
			Seen::Delta("A derivative tells you how quickly something is changing at a particular moment. ".into()),
			Seen::Delta("Imagine a car’s position changing over time: its derivative is the car’s speed right then. ".into()),
			Seen::Delta("On a graph, it’s the slope of the curve at one point. If a curve is steep there, what does that tell you about how quickly the value is changing?".into()),
			Seen::Done(second.into()),
			Seen::Ended(End::Completed),
		]
	);
}

#[tokio::test]
async fn a_recorded_command_waits_for_the_learner_to_allow_it() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_2").await;
	let (mut seen, answers) = replay(&mut peer, &session, &fixture("codex-approval.jsonl"), &text_reply("unused")).await;
	seen.extend(seen_until_end(&session).await);
	assert_eq!(answers, [json!({ "id": 0, "result": { "decision": "accept" } })]);
	let command = "/bin/zsh -lc \"printf 'hello' > approval-test.txt\"";
	assert_eq!(
		seen,
		[
			Seen::Started,
			Seen::Delta("I’ll create the file in the current folder with the requested single word.".into()),
			Seen::Done("I’ll create the file in the current folder with the requested single word.".into()),
			Seen::Own("commandExecution".into(), false),
			Seen::Asked(Ask::Command { command: command.into(), cwd: "/work".into(), reason: None }),
			Seen::Own("commandExecution".into(), true),
			Seen::Delta("Done. Created `approval-test.txt` with the single word `hello`.".into()),
			Seen::Done("Done. Created `approval-test.txt` with the single word `hello`.".into()),
			Seen::Usage(Usage { input: 39836, cached: 39552, written: 0, output: 19 }),
			Seen::Ended(End::Completed),
		]
	);
}

#[tokio::test]
async fn stop_interrupts_the_running_turn() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_3").await;
	replay(&mut peer, &session, &fixture("codex-interrupt.jsonl"), &text_reply("unused")).await;
	let (stopped, params) = both(session.interrupt(), peer.answer("turn/interrupt", json!({}))).await;
	stopped.unwrap();
	assert_eq!(params, json!({ "threadId": "thr_1", "turnId": "turn_3" }));
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_3", "items": [], "status": "interrupted", "error": null } }))).await;
	assert_eq!(
		seen_until_end(&session).await,
		[
			Seen::Started,
			Seen::Delta("# The History of Calculus: From Archimedes to Cauchy\n\n".into()),
			Seen::Delta("Calculus is the mathematics of change and accumulation.".into()),
			Seen::Ended(End::Interrupted),
		]
	);
}

#[tokio::test]
async fn a_question_tool_ends_the_turn_only_once_codex_has_recorded_it() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_4").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_4", "items": [], "status": "inProgress", "error": null } }))).await;
	let call = |id: &str, call: &str, tool: &str, args: Json| json!({ "id": id, "method": "item/tool/call", "params": { "threadId": "thr_1", "turnId": "turn_4", "callId": call, "namespace": "godspeed", "tool": tool, "arguments": args } });
	let completed = |call: &str, tool: &str| note("item/completed", json!({ "threadId": "thr_1", "turnId": "turn_4", "completedAtMs": 0, "item": { "type": "dynamicToolCall", "id": call, "namespace": "godspeed", "tool": tool, "arguments": {}, "status": "completed", "contentItems": null, "success": true, "durationMs": 1 } }));

	// A picture goes back as an image item.
	peer.send(&call("r1", "call_1", "show_page", json!({}))).await;
	assert!(matches!(next(&session).await, crate::event::SessionEvent::TurnStarted));
	let crate::event::SessionEvent::ToolCall { call: asked, reply } = next(&session).await else { panic!("no tool call") };
	assert_eq!(asked, ToolCall { id: "call_1".into(), name: "show_page".into(), args: json!({}) });
	reply.send(ToolReply { content: vec![Part::Image { mime: "image/png".into(), base64: "iVBORw0KGgo=".into() }], is_error: false, ends_turn: false }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "r1", "result": { "contentItems": [{ "type": "inputImage", "imageUrl": "data:image/png;base64,iVBORw0KGgo=" }], "success": true } }));
	peer.send(&completed("call_1", "show_page")).await;
	assert!(peer.quiet(150).await, "a tool that does not end the turn leaves it running");

	peer.send(&call("r2", "call_2", "quiz", json!({ "question": "What is the derivative of x²?" }))).await;
	let crate::event::SessionEvent::ToolCall { reply, .. } = next(&session).await else { panic!("no tool call") };
	reply.send(ToolReply { content: vec![Part::Text("Shown to the learner.".into())], is_error: false, ends_turn: true }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "r2", "result": { "contentItems": [{ "type": "inputText", "text": "Shown to the learner." }], "success": true } }));
	assert!(peer.quiet(150).await, "an interrupt before Codex records the call would cancel it");
	peer.send(&completed("call_2", "quiz")).await;
	assert_eq!(peer.answer("turn/interrupt", json!({})).await, json!({ "threadId": "thr_1", "turnId": "turn_4" }));
	// What Codex writes before the interrupt lands is not part of the reply.
	peer.send(&note("item/agentMessage/delta", json!({ "threadId": "thr_1", "turnId": "turn_4", "itemId": "item_x", "delta": "Take your time!" }))).await;
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_4", "items": [], "status": "interrupted", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);
}

#[tokio::test]
async fn a_resumed_thread_takes_a_new_model_and_a_steer() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, params) = open(&runtime, &mut peers, Some("thr_old")).await;
	assert_eq!(session.native_id(), "thr_old");
	assert_eq!(params["threadId"], json!("thr_old"));
	assert_eq!(params["excludeTurns"], json!(true));
	assert!(params["dynamicTools"].is_null(), "a thread keeps its tools");
	assert_eq!(params["developerInstructions"], json!("You are a tutor inside godspeed."));

	session.set_model("gpt-6").unwrap();
	session.set_effort(Some("high")).unwrap();
	let started = send(&session, &mut peer, "turn_5").await;
	assert_eq!((&started["model"], &started["effort"]), (&json!("gpt-6"), &json!("high")));
	assert!(session.set_effort(None).is_err(), "Codex's default is named, never sent as none");
	let steer = [Part::Text("Use an example.".into())];
	let (steered, params) = both(session.steer(&steer), peer.answer("turn/steer", json!({ "turnId": "turn_5" }))).await;
	steered.unwrap();
	assert_eq!(params, json!({ "threadId": "thr_old", "input": [{ "type": "text", "text": "Use an example.", "text_elements": [] }], "expectedTurnId": "turn_5" }));
	peer.send(&note("turn/completed", json!({ "threadId": "thr_old", "turn": { "id": "turn_5", "status": "failed", "error": { "message": "usage limit reached" } } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Failed("usage limit reached".into()))]);
	let next = send(&session, &mut peer, "turn_6").await;
	assert!(next["model"].is_null() && next["effort"].is_null(), "the model and effort went with the turn they were picked for");

	peer.send(&json!({ "id": 9, "method": "attestation/generate", "params": {} })).await;
	assert_eq!(peer.recv().await["error"]["code"], json!(-32601));
}

#[tokio::test]
async fn when_app_server_stops_its_sessions_end_and_the_next_open_starts_it_again() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, peer, _) = open(&runtime, &mut peers, None).await;
	drop(peer);
	let crate::event::SessionEvent::Ended(End::Failed(why)) = next(&session).await else { panic!("no end") };
	assert!(why.starts_with("Codex stopped: it closed its output"), "{why}");
	assert!(session.next().await.is_none());
	assert_eq!(session.send(&[Part::Text("hi".into())]).await, Err("Codex stopped; open the session again".into()));
	let (again, _, _) = open(&runtime, &mut peers, Some("thr_1")).await;
	assert_eq!(again.native_id(), "thr_1");
}

#[cfg(unix)]
#[tokio::test]
async fn app_server_runs_through_the_learners_own_command_in_godspeeds_codex_folder() {
	let dir = std::env::temp_dir().join(format!("gs-runtime-codex-launcher-{}", std::process::id()));
	std::fs::create_dir_all(&dir).unwrap();
	let seen = dir.join("seen");
	let home = dir.join("codex-home");
	// A stand-in for the learner's launcher: it notes its arguments and Codex's folder, then
	// answers the handshake and `thread/start` in turn.
	let launcher = dir.join("launcher.sh");
	let answers = [r#"{"id":1,"result":{}}"#, "", r#"{"id":2,"result":{"thread":{"id":"thr_9"}}}"#];
	let replies = answers.iter().map(|answer| if answer.is_empty() { "read -r _\n".to_owned() } else { format!("read -r _; echo '{answer}'\n") }).collect::<String>();
	gs_base::fsx::write_text_atomic(&launcher, &format!("printf '%s\\n' \"$@\" \"$CODEX_HOME\" > '{}'\n{replies}cat > /dev/null\n", seen.display())).unwrap();
	let env = std::sync::Arc::new(crate::process::AgentEnv::fixed(vec![("PATH".into(), "/usr/bin:/bin".into()), ("CODEX_HOME".into(), "/the/learners/own".into())]));
	let runtime = Runtime::codex(env, home.clone(), Some(format!("sh '{}' launch codex --", launcher.display())));
	let session = runtime.open(spec(None)).await.unwrap();
	assert_eq!(session.native_id(), "thr_9");
	let memories_off = "--disable\nmemories\n-c\nmemories.generate_memories=false\n-c\nmemories.use_memories=false";
	assert_eq!(std::fs::read_to_string(&seen).unwrap(), format!("launch\ncodex\n--\napp-server\n{memories_off}\n{}\n", home.display()), "Codex's own memories are off");
	assert!(home.is_dir(), "godspeed's Codex folder is made before Codex starts");
	std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_sign_in_gives_its_page_and_says_how_it_ended() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (login, mut peer) = both(runtime.login(), async {
		let mut peer = peers.recv().await.unwrap();
		peer.answer("initialize", json!({})).await;
		peer.recv().await;
		let start = peer.answer("account/login/start", json!({ "type": "chatgpt", "loginId": "l1", "authUrl": "https://auth.openai.com/oauth/authorize?state=s" })).await;
		assert_eq!(start, json!({ "type": "chatgpt" }));
		peer
	}).await;
	let login = login.unwrap();
	assert_eq!((login.url.as_str(), login.takes_code), ("https://auth.openai.com/oauth/authorize?state=s", false));
	assert_eq!(login.control.send_code("123").await, Err("Codex's sign-in takes no code".into()));
	let (cancelled, ()) = both(login.control.cancel(), async {
		assert_eq!(peer.answer("account/login/cancel", json!({ "status": "canceled" })).await, json!({ "loginId": "l1" }));
		// What Codex sends then, as recorded on the real CLI.
		peer.send(&note("account/login/completed", json!({ "loginId": "l1", "success": false, "error": "Login server error: Login was not completed", "onboardingEntrypoint": null }))).await;
	}).await;
	cancelled.unwrap();
	assert_eq!(login.ended.await.unwrap(), Err("Login server error: Login was not completed".into()));
}

#[tokio::test]
async fn a_finished_sign_in_ends_well() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (login, mut peer) = both(runtime.login(), async {
		let mut peer = peers.recv().await.unwrap();
		peer.answer("initialize", json!({})).await;
		peer.recv().await;
		peer.answer("account/login/start", json!({ "type": "chatgpt", "loginId": "l2", "authUrl": "https://auth.openai.com/oauth/authorize?state=t" })).await;
		peer
	}).await;
	let login = login.unwrap();
	peer.send(&note("account/login/completed", json!({ "loginId": "l2", "success": true, "error": null }))).await;
	assert_eq!(login.ended.await.unwrap(), Ok(()));
}

#[tokio::test]
async fn the_models_are_listed_page_by_page() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let model = |id: &str, default: bool| json!({ "id": id, "model": id, "displayName": id.to_uppercase(), "description": "", "hidden": false, "isDefault": default });
	let (models, ()) = both(runtime.models(), async {
		let mut peer = peers.recv().await.unwrap();
		peer.answer("initialize", json!({})).await;
		peer.recv().await;
		assert_eq!(peer.answer("model/list", json!({ "data": [model("gpt-6.1-sol", true)], "nextCursor": "p2" })).await, json!({ "cursor": null }));
		assert_eq!(peer.answer("model/list", json!({ "data": [model("gpt-6-luna", false)], "nextCursor": null })).await, json!({ "cursor": "p2" }));
	}).await;
	let ids: Vec<(String, bool)> = models.unwrap().into_iter().map(|model| (model.id, model.default)).collect();
	assert_eq!(ids, [("gpt-6.1-sol".to_owned(), true), ("gpt-6-luna".to_owned(), false)]);
}

#[tokio::test]
async fn a_refused_sign_in_in_a_turn_and_a_session_that_cannot_open_are_told() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let told = count_told(&runtime);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_1").await;
	assert_eq!(ended(&session, &mut peer, "failed", refusal()).await, End::Failed("Codex isn't signed in.".into()), "Codex's own text means nothing to the learner");
	assert_eq!(told.load(Ordering::SeqCst), 1);
	let (opened, ()) = both(runtime.open(spec(None)), async {
		let request = peer.recv().await;
		assert_eq!(request["method"].as_str(), Some("thread/start"));
		peer.send(&json!({ "id": request["id"], "error": { "code": -32000, "message": "not signed in" } })).await;
	}).await;
	assert!(opened.is_err());
	assert_eq!(told.load(Ordering::SeqCst), 2);
}

/// What Codex says when its sign-in is refused.
fn refusal() -> Json {
	json!({ "message": "unexpected status 401 Unauthorized", "codexErrorInfo": "unauthorized", "additionalDetails": null })
}

/// Ends the running turn as `status` with `error`; gives the end godspeed passes on.
async fn ended(session: &Session, peer: &mut Peer, status: &str, error: Json) -> End {
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn", "items": [], "status": status, "error": error } }))).await;
	events_until_end(session).await.1
}

const SIGNED_OUT: Option<(Check, Problem)> = Some((Check::LoggedIn, Problem::SignedOut));

#[tokio::test]
async fn a_refusal_told_before_the_turns_end_is_its_error_unless_a_retry_got_past_it() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	let error = |error: Json, will_retry: bool| note("error", json!({ "threadId": "thr_1", "turnId": "turn", "willRetry": will_retry, "error": error }));
	let lost = json!({ "message": "stream disconnected", "codexErrorInfo": "other", "additionalDetails": null });

	send(&session, &mut peer, "turn_1").await;
	peer.send(&error(refusal(), true)).await;
	peer.send(&error(lost.clone(), false)).await;
	assert_eq!(ended(&session, &mut peer, "failed", lost.clone()).await, End::Failed("stream disconnected".into()), "the retry failed for another reason");
	assert_eq!(runtime.health().await.failing(), None, "a refusal that was tried again is not the last word");

	send(&session, &mut peer, "turn_2").await;
	peer.send(&error(refusal(), false)).await;
	assert_eq!(ended(&session, &mut peer, "failed", lost).await, End::Failed("Codex isn't signed in.".into()));
	assert_eq!(runtime.health().await.failing(), SIGNED_OUT);
}

#[tokio::test]
async fn a_refused_account_is_signed_out_until_a_turn_completes() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let told = count_told(&runtime);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_1").await;
	ended(&session, &mut peer, "failed", refusal()).await;
	assert_eq!(runtime.health().await.failing(), SIGNED_OUT);
	send(&session, &mut peer, "turn_2").await;
	assert_eq!(ended(&session, &mut peer, "completed", Json::Null).await, End::Completed);
	assert_eq!(told.load(Ordering::SeqCst), 2, "the check that said signed out runs again");
	assert_eq!(runtime.health().await.failing(), None);
	send(&session, &mut peer, "turn_3").await;
	ended(&session, &mut peer, "completed", Json::Null).await;
	assert_eq!(told.load(Ordering::SeqCst), 2, "a turn after no refusal starts no check");
}

#[tokio::test]
async fn a_refused_account_is_signed_out_until_a_sign_in_ends_well() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_1").await;
	ended(&session, &mut peer, "failed", refusal()).await;
	for (success, failing) in [(false, SIGNED_OUT), (true, None)] {
		let (login, _) = both(runtime.login(), peer.answer("account/login/start", json!({ "type": "chatgpt", "loginId": "l1", "authUrl": "https://auth.openai.com/oauth/authorize?state=s" }))).await;
		peer.send(&note("account/login/completed", json!({ "loginId": "l1", "success": success, "error": null }))).await;
		assert_eq!(login.unwrap().ended.await.unwrap().is_ok(), success);
		assert_eq!(runtime.health().await.failing(), failing, "the sign-in ended well: {success}");
	}
}

async fn connect_codex(runtime: &Runtime, peers: &mut UnboundedReceiver<Peer>) -> Peer {
	let (conn, peer) = both(runtime.connection(), async {
		let mut peer = peers.recv().await.unwrap();
		peer.answer("initialize", json!({})).await;
		assert_eq!(peer.recv().await, json!({ "method": "initialized" }));
		peer
	}).await;
	conn.unwrap();
	peer
}

#[tokio::test]
async fn cancelling_a_thread_start_cleans_pending_and_unsubscribes_a_late_reply() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let mut peer = connect_codex(&runtime, &mut peers).await;
	let conn = runtime.codex_connection().await.unwrap();

	let mut opening = Box::pin(runtime.open(spec(None)));
	let req = tokio::select! {
		biased;
		res = &mut opening => panic!("open should wait for thread/start: {:?}", res.err()),
		msg = peer.recv() => msg,
	};
	assert_eq!(req["method"].as_str(), Some("thread/start"));
	assert_eq!(conn.pending_counts(), (1, 0, 0));
	drop(opening);
	assert_eq!(conn.pending_counts(), (0, 0, 0), "cancelled RPC waiter is removed synchronously");

	// A late thread/start response still triggers thread/unsubscribe so Codex drops the thread.
	peer.send(&json!({ "id": req["id"], "result": { "thread": { "id": "thr_late" } } })).await;
	let unsub = peer.answer("thread/unsubscribe", json!({})).await;
	assert_eq!(unsub, json!({ "threadId": "thr_late" }));
}

#[tokio::test]
async fn cancelling_a_thread_resume_unsubscribes_and_dropping_login_clears_waiter() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let mut peer = connect_codex(&runtime, &mut peers).await;
	let conn = runtime.codex_connection().await.unwrap();

	let mut opening = Box::pin(runtime.open(spec(Some("thr_res"))));
	let req = tokio::select! {
		biased;
		res = &mut opening => panic!("open should wait for thread/resume: {:?}", res.err()),
		msg = peer.recv() => msg,
	};
	assert_eq!(req["method"].as_str(), Some("thread/resume"));
	drop(opening);
	let unsub = peer.answer("thread/unsubscribe", json!({})).await;
	assert_eq!(unsub, json!({ "threadId": "thr_res" }));
	let settled = gs_base::clock::within(2_000, async {
		while conn.pending_counts() != (0, 0, 0) {
			gs_base::clock::sleep(10).await;
		}
	});
	assert!(settled.await.is_some(), "unsubscribe RPC settles cleanly");

	// Dropping login.ended without completion removes the login waiter.
	let (login, ()) = both(runtime.login(), async {
		peer.answer("account/login/start", json!({ "type": "chatgpt", "loginId": "l_drop", "authUrl": "https://auth.openai.com/x" })).await;
	}).await;
	let login = login.unwrap();
	assert_eq!(conn.pending_counts().2, 1);
	drop(login);
	let cleared = gs_base::clock::within(2_000, async {
		while conn.pending_counts().2 != 0 {
			gs_base::clock::sleep(10).await;
		}
	});
	assert!(cleared.await.is_some(), "dropped login clears its pending waiter");
}

#[tokio::test]
async fn hung_codex_handshake_and_open_time_out_without_wedging_runtime() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (first, _hung_peer) = both(runtime.connection_within(50), async {
		let mut peer = peers.recv().await.unwrap();
		assert_eq!(peer.recv().await["method"].as_str(), Some("initialize"));
		peer
	}).await;
	assert_eq!(first.err(), Some("Codex took too long to start".into()));

	// Connection mutex was released, so a fresh connection succeeds immediately.
	let mut peer = connect_codex(&runtime, &mut peers).await;
	let conn = runtime.codex_connection().await.unwrap();

	let (opened, ()) = both(runtime.open_within(spec(None), 50), async {
		assert_eq!(peer.recv().await["method"].as_str(), Some("thread/start"));
	}).await;
	assert_eq!(opened.err(), Some("Codex took too long to open a session".into()));
	assert_eq!(conn.pending_counts(), (0, 0, 0));
}

#[tokio::test]
async fn context_compaction_item_and_thread_compacted_both_emit_compacted() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_c").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_c", "items": [], "status": "inProgress", "error": null } }))).await;
	// Started compaction item emits nothing yet; completed compaction item emits Compacted.
	peer.send(&note("item/started", json!({ "threadId": "thr_1", "turnId": "turn_c", "item": { "type": "contextCompaction", "id": "cmp_1" } }))).await;
	peer.send(&note("item/completed", json!({ "threadId": "thr_1", "turnId": "turn_c", "item": { "type": "contextCompaction", "id": "cmp_1" } }))).await;
	// Legacy thread/compacted notification continues to emit Compacted too.
	peer.send(&note("thread/compacted", json!({ "threadId": "thr_1" }))).await;
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_c", "items": [], "status": "completed", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Started, Seen::Compacted, Seen::Compacted, Seen::Ended(End::Completed)]);
}

#[tokio::test]
async fn end_after_matches_by_call_id_before_falling_back_to_tool_name() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_q").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_q", "items": [], "status": "inProgress", "error": null } }))).await;
	let call = |id: &str, call: &str| json!({ "id": id, "method": "item/tool/call", "params": { "threadId": "thr_1", "turnId": "turn_q", "callId": call, "namespace": "godspeed", "tool": "quiz", "arguments": {} } });
	let completed = |call: &str| note("item/completed", json!({ "threadId": "thr_1", "turnId": "turn_q", "completedAtMs": 0, "item": { "type": "dynamicToolCall", "id": call, "namespace": "godspeed", "tool": "quiz", "arguments": {}, "status": "completed", "contentItems": null, "success": true, "durationMs": 1 } }));

	assert!(matches!(next(&session).await, crate::event::SessionEvent::TurnStarted));
	// First quiz fails validation (`ends_turn: false`), second quiz succeeds (`ends_turn: true`).
	peer.send(&call("r1", "call_1")).await;
	let crate::event::SessionEvent::ToolCall { reply: r1, .. } = next(&session).await else { panic!("no tool call 1") };
	peer.send(&call("r2", "call_2")).await;
	let crate::event::SessionEvent::ToolCall { reply: r2, .. } = next(&session).await else { panic!("no tool call 2") };
	r1.send(ToolReply { content: vec![Part::Text("bad args".into())], is_error: true, ends_turn: false }).unwrap();
	let _ = peer.recv().await;
	r2.send(ToolReply { content: vec![Part::Text("Shown.".into())], is_error: false, ends_turn: true }).unwrap();
	let _ = peer.recv().await;

	// Completing call_1 must NOT match call_2 by tool name "quiz" and interrupt early.
	peer.send(&completed("call_1")).await;
	assert!(peer.quiet(150).await, "earlier same-named tool call must not trigger turn/interrupt");
	// Completing call_2 matches by id and interrupts.
	peer.send(&completed("call_2")).await;
	assert_eq!(peer.answer("turn/interrupt", json!({})).await, json!({ "threadId": "thr_1", "turnId": "turn_q" }));
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_q", "items": [], "status": "interrupted", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);

	// Empty call id falls back to matching by tool name.
	send(&session, &mut peer, "turn_q2").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_q2", "items": [], "status": "inProgress", "error": null } }))).await;
	assert!(matches!(next(&session).await, crate::event::SessionEvent::TurnStarted));
	peer.send(&json!({ "id": "r3", "method": "item/tool/call", "params": { "threadId": "thr_1", "turnId": "turn_q2", "callId": "call_3", "namespace": "godspeed", "tool": "quiz", "arguments": {} } })).await;
	let crate::event::SessionEvent::ToolCall { reply: r3, .. } = next(&session).await else { panic!("no tool call 3") };
	r3.send(ToolReply { content: vec![Part::Text("Shown.".into())], is_error: false, ends_turn: true }).unwrap();
	let _ = peer.recv().await;
	peer.send(&note("item/completed", json!({ "threadId": "thr_1", "turnId": "turn_q2", "completedAtMs": 0, "item": { "type": "dynamicToolCall", "id": "", "namespace": "godspeed", "tool": "quiz", "arguments": {}, "status": "completed", "contentItems": null, "success": true, "durationMs": 1 } }))).await;
	assert_eq!(peer.answer("turn/interrupt", json!({})).await, json!({ "threadId": "thr_1", "turnId": "turn_q2" }));
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_q2", "items": [], "status": "interrupted", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);

	// Empty callId on item/tool/call also falls back to matching by tool name when item/completed carries an id.
	send(&session, &mut peer, "turn_q3").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_q3", "items": [], "status": "inProgress", "error": null } }))).await;
	assert!(matches!(next(&session).await, crate::event::SessionEvent::TurnStarted));
	peer.send(&json!({ "id": "r4", "method": "item/tool/call", "params": { "threadId": "thr_1", "turnId": "turn_q3", "callId": "", "namespace": "godspeed", "tool": "quiz", "arguments": {} } })).await;
	let crate::event::SessionEvent::ToolCall { reply: r4, .. } = next(&session).await else { panic!("no tool call 4") };
	r4.send(ToolReply { content: vec![Part::Text("Shown.".into())], is_error: false, ends_turn: true }).unwrap();
	let _ = peer.recv().await;
	peer.send(&note("item/completed", json!({ "threadId": "thr_1", "turnId": "turn_q3", "completedAtMs": 0, "item": { "type": "dynamicToolCall", "id": "gen_4", "namespace": "godspeed", "tool": "quiz", "arguments": {}, "status": "completed", "contentItems": null, "success": true, "durationMs": 1 } }))).await;
	assert_eq!(peer.answer("turn/interrupt", json!({})).await, json!({ "threadId": "thr_1", "turnId": "turn_q3" }));
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_q3", "items": [], "status": "interrupted", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);
}

#[tokio::test]
async fn pending_model_and_effort_survive_a_failed_turn_start() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	session.set_model("gpt-6").unwrap();
	session.set_effort(Some("high")).unwrap();

	let input = [Part::Text("try 1".into())];
	let (first, req) = both(session.send(&input), async {
		let req = peer.recv().await;
		assert_eq!(req["method"].as_str(), Some("turn/start"));
		peer.send(&json!({ "id": req["id"], "error": { "code": -32000, "message": "temporary failure" } })).await;
		req["params"].clone()
	}).await;
	assert!(first.is_err());
	assert_eq!((&req["model"], &req["effort"]), (&json!("gpt-6"), &json!("high")));

	// Retrying send still carries the pending model and effort, and clears them once accepted.
	let retry = send(&session, &mut peer, "turn_ok").await;
	assert_eq!((&retry["model"], &retry["effort"]), (&json!("gpt-6"), &json!("high")));
	let after = send(&session, &mut peer, "turn_next").await;
	assert!(after["model"].is_null() && after["effort"].is_null());
}

#[tokio::test]
async fn declining_an_approval_with_a_note_steers_codex_and_a_bare_denial_does_not() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	assert!(session.folds_steers());
	send(&session, &mut peer, "turn_a").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_a", "items": [], "status": "inProgress", "error": null } }))).await;
	assert!(matches!(next(&session).await, crate::event::SessionEvent::TurnStarted));

	let ask = |id: &str| json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": { "threadId": "thr_1", "turnId": "turn_a", "command": "rm -rf /", "cwd": "/work" } });

	// Denial with a note responds with decline, then steers the note into the live turn.
	peer.send(&ask("a1")).await;
	let crate::event::SessionEvent::Approval { reply, .. } = next(&session).await else { panic!("no approval") };
	reply.send(crate::event::Verdict { allow: false, message: Some("Use ls instead.".into()) }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "a1", "result": { "decision": "decline" } }));
	let steer = peer.answer("turn/steer", json!({ "turnId": "turn_a" })).await;
	assert_eq!(steer, json!({ "threadId": "thr_1", "input": [{ "type": "text", "text": "Approval declined: Use ls instead.", "text_elements": [] }], "expectedTurnId": "turn_a" }));

	// Denial without a note responds with decline and sends no steer.
	peer.send(&ask("a2")).await;
	let crate::event::SessionEvent::Approval { reply, .. } = next(&session).await else { panic!("no approval") };
	reply.send(crate::event::Verdict { allow: false, message: Some("   ".into()) }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "a2", "result": { "decision": "decline" } }));
	assert!(peer.quiet(100).await, "blank denial note sends no turn/steer");

	// Dropped approval channel responds with decline and sends no steer.
	peer.send(&ask("a3")).await;
	let crate::event::SessionEvent::Approval { reply, .. } = next(&session).await else { panic!("no approval") };
	drop(reply);
	assert_eq!(peer.recv().await, json!({ "id": "a3", "result": { "decision": "decline" } }));
	assert!(peer.quiet(100).await, "dropped approval channel sends no turn/steer");
}

/// Words of the message `item`, as they stream.
fn words(item: &str, delta: &str) -> Json {
	note("item/agentMessage/delta", json!({ "threadId": "thr_1", "turnId": "turn_w", "itemId": item, "delta": delta }))
}

/// What a session tells of a turn whose lines are `lines`, up to its end as `status`.
async fn seen_of(lines: Vec<Json>, status: &str) -> Vec<Seen> {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	send(&session, &mut peer, "turn_w").await;
	peer.send(&note("turn/started", json!({ "threadId": "thr_1", "turn": { "id": "turn_w", "items": [], "status": "inProgress", "error": null } }))).await;
	for line in &lines {
		peer.send(line).await;
	}
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_w", "items": [], "status": status, "error": null } }))).await;
	seen_until_end(&session).await
}

#[tokio::test]
async fn a_message_codex_writes_again_after_a_lost_connection_voids_its_cut_half() {
	// A quick first retry comes without the error.
	let retrying = note("error", json!({ "threadId": "thr_1", "turnId": "turn_w", "willRetry": true, "error": { "message": "Reconnecting... 1/5" } }));
	for told in [Some(retrying), None] {
		let mut lines = vec![words("item_a", "The answer is th")];
		lines.extend(told);
		lines.extend([words("item_b", ""), words("item_b", "The"), words("item_b", " answer")]);
		assert_eq!(
			seen_of(lines, "interrupted").await,
			[
				Seen::Started,
				Seen::Delta("The answer is th".into()),
				Seen::Delta(String::new()),
				Seen::Restart,
				Seen::Delta("The".into()),
				Seen::Delta(" answer".into()),
				Seen::Ended(End::Interrupted),
			],
			"once, with the new message's first words"
		);
	}
}

#[tokio::test]
async fn a_message_after_a_whole_one_and_a_command_beside_one_void_nothing() {
	let item = |method: &str, item: Json| note(method, json!({ "threadId": "thr_1", "turnId": "turn_w", "item": item }));
	let lines = vec![
		words("item_a", "Let me look."),
		item("item/completed", json!({ "type": "agentMessage", "id": "item_a", "text": "Let me look." })),
		words("item_b", "It"),
		item("item/started", json!({ "type": "commandExecution", "id": "item_c", "command": "ls" })),
		words("item_b", " works."),
		item("item/completed", json!({ "type": "agentMessage", "id": "item_b", "text": "It works." })),
	];
	assert_eq!(
		seen_of(lines, "completed").await,
		[
			Seen::Started,
			Seen::Delta("Let me look.".into()),
			Seen::Done("Let me look.".into()),
			Seen::Delta("It".into()),
			Seen::Own("commandExecution".into(), false),
			Seen::Delta(" works.".into()),
			Seen::Done("It works.".into()),
			Seen::Ended(End::Completed),
		]
	);
	// A cut message that never comes again keeps its words.
	let cut = seen_of(vec![words("item_a", "The answer is th")], "interrupted").await;
	assert_eq!(cut, [Seen::Started, Seen::Delta("The answer is th".into()), Seen::Ended(End::Interrupted)]);
}

fn turn_started(thread: &str, turn: &str) -> Json {
	note("turn/started", json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": "inProgress", "error": null } }))
}

/// Codex says `thread` started the helper `helper`, whose turn `turn` runs: the turn is told before
/// the item that names the helper, as it can be.
async fn start_helper(peer: &mut Peer, thread: &str, helper: &str, turn: &str) {
	peer.send(&turn_started(helper, turn)).await;
	peer.send(&note("item/started", json!({ "threadId": thread, "turnId": "t", "item": { "type": "subAgentActivity", "id": format!("start-{helper}"), "kind": "started", "agentThreadId": helper, "agentPath": format!("/root/{helper}") } }))).await;
}

/// A lesson in a running turn with a helper, `thr_child`, which runs `t_child`.
async fn lesson_with_a_helper(runtime: &Runtime, peers: &mut UnboundedReceiver<Peer>) -> (Session, Peer) {
	let (session, mut peer, _) = open_with(runtime, peers, SessionSpec { use_own_tools: true, ..spec(None) }).await;
	send(&session, &mut peer, "turn_1").await;
	peer.send(&turn_started("thr_1", "turn_1")).await;
	assert!(matches!(next(&session).await, SessionEvent::TurnStarted));
	start_helper(&mut peer, "thr_1", "thr_child", "t_child").await;
	assert!(matches!(next(&session).await, SessionEvent::OwnTool { name, done: false, .. } if name == "subAgentActivity"));
	(session, peer)
}

/// The next request, which goes unanswered: its method, thread and turn.
async fn asked(peer: &mut Peer) -> (String, String, String) {
	let request = peer.recv().await;
	let word = |value: &Json| value.str_or_empty().to_owned();
	(word(&request["method"]), word(&request["params"]["threadId"]), word(&request["params"]["turnId"]))
}

fn asks(method: &str, thread: &str, turn: &str) -> (String, String, String) {
	(method.to_owned(), thread.to_owned(), turn.to_owned())
}

#[tokio::test]
async fn stop_reaches_the_helpers_which_codex_runs_as_threads_of_their_own() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer) = lesson_with_a_helper(&runtime, &mut peers).await;
	// Codex answers an interrupt only once that turn has stopped: the helper's goes unanswered.
	let (stopped, helper) = both(session.interrupt(), async {
		let helper = asked(&mut peer).await;
		assert_eq!(peer.answer("turn/interrupt", json!({})).await, json!({ "threadId": "thr_1", "turnId": "turn_1" }));
		helper
	}).await;
	stopped.unwrap();
	assert_eq!(helper, asks("turn/interrupt", "thr_child", "t_child"));

	// Once the helper has stopped, only the lesson's own turn is interrupted. What happens to a
	// helper besides its start is no step.
	peer.send(&note("turn/completed", json!({ "threadId": "thr_child", "turn": { "id": "t_child", "items": [], "status": "interrupted", "error": null } }))).await;
	peer.send(&note("item/started", json!({ "threadId": "thr_1", "turnId": "turn_1", "item": { "type": "subAgentActivity", "id": "a2", "kind": "interrupted", "agentThreadId": "thr_child", "agentPath": "/root/thr_child" } }))).await;
	peer.send(&note("thread/compacted", json!({ "threadId": "thr_1" }))).await;
	assert!(matches!(next(&session).await, SessionEvent::Compacted));
	let (stopped, turn) = both(session.interrupt(), peer.answer("turn/interrupt", json!({}))).await;
	stopped.unwrap();
	assert_eq!(turn["threadId"], json!("thr_1"));
}

#[tokio::test]
async fn a_closed_session_stops_its_helpers_and_theirs_and_lets_go_of_them() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer) = lesson_with_a_helper(&runtime, &mut peers).await;
	// The helper's own helper, which only the helper's items name.
	start_helper(&mut peer, "thr_child", "thr_grandchild", "t_grandchild").await;
	// The turn ends, and the helpers work on.
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_1", "items": [], "status": "completed", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);
	drop(session);
	let mut sent = Vec::new();
	for _ in 0..5 {
		sent.push(asked(&mut peer).await);
	}
	sent.sort();
	assert_eq!(
		sent,
		[
			asks("thread/unsubscribe", "thr_1", ""),
			asks("thread/unsubscribe", "thr_child", ""),
			asks("thread/unsubscribe", "thr_grandchild", ""),
			asks("turn/interrupt", "thr_child", "t_child"),
			asks("turn/interrupt", "thr_grandchild", "t_grandchild"),
		]
	);
	assert!(peer.quiet(100).await);
}

#[tokio::test]
async fn a_lesson_opened_again_is_not_taken_for_a_helper_of_its_own() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer, _) = open(&runtime, &mut peers, None).await;
	drop(session);
	assert_eq!(asked(&mut peer).await, asks("thread/unsubscribe", "thr_1", ""));
	// The turn sent just before the close, which Codex tells of only now.
	peer.send(&turn_started("thr_1", "turn_old")).await;
	let (session, _) = both(runtime.open(spec(Some("thr_1"))), peer.answer("thread/resume", json!({ "thread": { "id": "thr_1" } }))).await;
	let session = session.unwrap();
	send(&session, &mut peer, "turn_new").await;
	let (stopped, turn) = both(session.interrupt(), peer.answer("turn/interrupt", json!({}))).await;
	stopped.unwrap();
	assert_eq!(turn, json!({ "threadId": "thr_1", "turnId": "turn_new" }));
}

#[tokio::test]
async fn a_helpers_permission_question_goes_to_the_learner() {
	let (runtime, mut peers) = runtime(FolderAgent::Codex);
	let (session, mut peer) = lesson_with_a_helper(&runtime, &mut peers).await;
	let ask = |id: &str, thread: &str| json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": { "threadId": thread, "turnId": "t_child", "command": "ls", "cwd": "/work" } });

	peer.send(&ask("a1", "thr_child")).await;
	let SessionEvent::Approval { ask: asked, reply } = next(&session).await else { panic!("no approval") };
	assert_eq!(asked, Ask::Command { command: "ls".into(), cwd: "/work".into(), reason: None });
	reply.send(crate::event::Verdict { allow: true, message: None }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "a1", "result": { "decision": "accept" } }));

	// The learner's note goes to the helper that asked, not to the teacher.
	peer.send(&ask("a2", "thr_child")).await;
	let SessionEvent::Approval { reply, .. } = next(&session).await else { panic!("no approval") };
	reply.send(crate::event::Verdict { allow: false, message: Some("Read the file instead.".into()) }).unwrap();
	assert_eq!(peer.recv().await, json!({ "id": "a2", "result": { "decision": "decline" } }));
	let steer = peer.answer("turn/steer", json!({})).await;
	assert_eq!((&steer["threadId"], &steer["expectedTurnId"]), (&json!("thr_child"), &json!("t_child")));

	// A thread nobody started is not asked for, and godspeed's tools are the teacher's alone.
	peer.send(&ask("a3", "thr_strange")).await;
	assert_eq!(peer.recv().await["error"]["code"], json!(-32601));
	peer.send(&json!({ "id": "a4", "method": "item/tool/call", "params": { "threadId": "thr_child", "turnId": "t_child", "callId": "c", "namespace": "godspeed", "tool": "quiz", "arguments": {} } })).await;
	assert_eq!(peer.recv().await["error"]["code"], json!(-32601));

	// A question Codex settles by itself, as when its helper stopped, asks nobody any more.
	peer.send(&ask("a6", "thr_child")).await;
	let SessionEvent::Approval { mut reply, .. } = next(&session).await else { panic!("no approval") };
	peer.send(&note("serverRequest/resolved", json!({ "threadId": "thr_child", "requestId": "a6" }))).await;
	gs_base::clock::within(4_000, reply.closed()).await.expect("the learner is still asked");
	assert!(peer.quiet(100).await, "nothing is left to answer");

	// Between turns no card can show: the helper is refused at once.
	peer.send(&note("turn/completed", json!({ "threadId": "thr_1", "turn": { "id": "turn_1", "items": [], "status": "completed", "error": null } }))).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Ended(End::Completed)]);
	peer.send(&ask("a5", "thr_child")).await;
	assert_eq!(peer.recv().await, json!({ "id": "a5", "result": { "decision": "decline" } }));
}
