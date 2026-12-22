//! The Claude adapter against recorded helper lines, over in-memory pipes.

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use super::protocol::{FromHelper, from_helper};
use crate::event::{Ask, Change, End, Part, SessionEvent, ToolCall, ToolReply, Usage};
use crate::session::{Runtime, Session, SessionSpec};
use crate::test_peer::{Peer, Seen, fixture, next, replay, runtime, seen_until_end, spec, text_reply};

/// Opens a session: the helper is asked to open it and answers with Claude Code's session id.
async fn open(runtime: &Runtime, peer: &mut Option<Peer>, peers: &mut UnboundedReceiver<Peer>, resume: Option<&str>) -> Session {
	let (session, ()) = tokio::join!(runtime.open(spec(resume)), async {
		if peer.is_none() {
			*peer = peers.recv().await;
		}
		let peer = peer.as_mut().unwrap();
		let open = peer.recv().await;
		let session = open["session"].clone();
		let native = resume.unwrap_or("sess-1");
		peer.send(&json!({ "type": "opened", "session": session, "nativeId": native })).await;
	});
	session.unwrap()
}

async fn send(session: &Session, peer: &mut Peer) {
	session.send(&[Part::Text("Explain what a derivative is.".into())]).await.unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "send", "session": "s1", "content": [{ "type": "text", "text": "Explain what a derivative is." }] }));
}

#[tokio::test]
async fn text_with_a_line_separator_reaches_the_helper_as_one_line() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let text = "One\u{2028}two\u{2029}three";
	session.send(&[Part::Text(text.into())]).await.unwrap();
	let line = peer.as_mut().unwrap().recv_line().await;
	assert!(!line.contains(['\u{2028}', '\u{2029}']), "Node's readline would cut this line: {line}");
	assert_eq!(gs_json::parse(&line).unwrap()["content"][0]["text"].as_str(), Some(text));
}

#[tokio::test]
async fn a_session_opens_with_godspeeds_tools_on_the_learners_own_claude() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let spec = SessionSpec { read_dirs: vec!["/data/chats/c1".into()], effort: Some("high".into()), ..spec(None) };
	let (session, mut peer) = tokio::join!(runtime.open(spec), async {
		let mut peer = peers.recv().await.unwrap();
		let open = peer.recv().await;
		assert_eq!(
			open,
			json!({
				"type": "open",
				"session": "s1",
				"cwd": "/work",
				"readDirs": ["/data/chats/c1"],
				"model": "claude-sonnet-5-5",
				"effort": "high",
				"resume": null,
				"persist": true,
				"useOwnTools": false,
				"webSearch": true,
				"systemPrompt": "You are a tutor inside godspeed.",
				"tools": [{ "name": "quiz", "description": "Show the learner one quiz question.", "inputSchema": { "type": "object", "properties": { "question": { "type": "string" } }, "required": ["question"] } }],
				"claudePath": "claude",
			})
		);
		peer.send(&json!({ "type": "opened", "session": "s1", "nativeId": "sess-1" })).await;
		peer
	});
	let session = session.unwrap();
	assert_eq!(session.native_id(), "sess-1");
	session.set_model("claude-opus-5-5").unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "model", "session": "s1", "model": "claude-opus-5-5" }));
	session.set_effort(Some("max")).unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "effort", "session": "s1", "effort": "max" }));
	session.set_effort(None).unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "effort", "session": "s1", "effort": null }), "null is the model's own default");
	session.send(&[Part::Image { mime: "image/png".into(), base64: "iVBO".into() }]).await.unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "send", "session": "s1", "content": [{ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "iVBO" } }] }));
	drop(session);
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }), "a dropped session closes its query");
}

#[tokio::test]
async fn a_session_with_own_tools_passes_use_own_tools_to_the_helper() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let spec = SessionSpec { use_own_tools: true, ..spec(None) };
	let (session, mut peer) = tokio::join!(runtime.open(spec), async {
		let mut peer = peers.recv().await.unwrap();
		let open = peer.recv().await;
		assert_eq!(open["useOwnTools"], json!(true));
		assert!(open["builtinTools"].is_null(), "builtinTools is omitted when unset");
		peer.send(&json!({ "type": "opened", "session": "s1", "nativeId": "sess-own" })).await;
		peer
	});
	drop(session.unwrap());
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }));
}

#[tokio::test]
async fn a_session_with_web_search_off_tells_the_helper() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let spec = SessionSpec { web_search: false, ..spec(None) };
	let (session, mut peer) = tokio::join!(runtime.open(spec), async {
		let mut peer = peers.recv().await.unwrap();
		let open = peer.recv().await;
		assert_eq!(open["webSearch"], json!(false));
		peer.send(&json!({ "type": "opened", "session": "s1", "nativeId": "sess-no-web" })).await;
		peer
	});
	drop(session.unwrap());
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }));
}

#[tokio::test]
async fn a_session_with_explicit_builtin_tools_passes_them_to_the_helper() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let spec = SessionSpec { builtin_tools: Some(vec!["WebSearch".into()]), ..spec(None) };
	let (session, mut peer) = tokio::join!(runtime.open(spec), async {
		let mut peer = peers.recv().await.unwrap();
		let open = peer.recv().await;
		assert_eq!(open["builtinTools"], json!(["WebSearch"]));
		peer.send(&json!({ "type": "opened", "session": "s1", "nativeId": "sess-job" })).await;
		peer
	});
	drop(session.unwrap());
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }));
}

#[tokio::test]
async fn a_recorded_lesson_turn_answers_godspeeds_tool_and_streams_the_reply() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let peer = peer.as_mut().unwrap();
	send(&session, peer).await;
	let spaces = "{\"spaces\":[],\"noSpaceLessons\":0}";
	let (mut seen, answers) = replay(peer, &session, &fixture("claude-lesson.jsonl"), &text_reply(spaces)).await;
	seen.extend(seen_until_end(&session).await);
	assert_eq!(answers, [json!({ "type": "tool_result", "id": "1", "content": [{ "type": "text", "text": spaces }], "isError": false, "endTurn": false })]);
	let reply = "A derivative measures how fast something is changing at one exact moment. Think of a car's speedometer: your position changes over time, and the speedometer shows the rate of that change right now. On a graph, the derivative is the slope of the curve at a single point, meaning how steep the line is there.";
	assert_eq!(
		seen,
		[
			Seen::Started,
			// The step's calls come before the call itself, so godspeed can check them together.
			Seen::Calls(vec![ToolCall { id: "toolu_1".into(), name: "list_spaces".into(), args: json!({}) }]),
			Seen::Usage(Usage { input: 23616, cached: 0, written: 23614, output: 37 }),
			Seen::Tool(ToolCall { id: "toolu_1".into(), name: "list_spaces".into(), args: json!({}) }),
			Seen::Delta("A derivative measures how fast something is changing at one exact moment. ".into()),
			Seen::Delta("Think of a car's speedometer: your position changes over time, and the speedometer shows the rate of that change right now. ".into()),
			Seen::Delta("On a graph, the derivative is the slope of the curve at a single point, meaning how steep the line is there.".into()),
			Seen::Done(reply.into()),
			Seen::Usage(Usage { input: 23678, cached: 23614, written: 62, output: 169 }),
			Seen::Ended(End::Completed),
		]
	);
}

#[tokio::test]
async fn a_recorded_bash_call_waits_for_the_learner_to_allow_it() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let peer = peer.as_mut().unwrap();
	send(&session, peer).await;
	let (mut seen, answers) = replay(peer, &session, &fixture("claude-approval.jsonl"), &text_reply("unused")).await;
	seen.extend(seen_until_end(&session).await);
	assert_eq!(answers, [json!({ "type": "approval", "id": "2", "allow": true, "message": null })]);
	let input = json!({ "command": "echo hello > approval-test.txt", "description": "Create approval-test.txt containing hello" });
	assert_eq!(
		seen,
		[
			Seen::Started,
			Seen::Own("Bash".into(), false),
			Seen::Usage(Usage { input: 23887, cached: 23676, written: 207, output: 91 }),
			Seen::Asked(Ask::Tool { name: "Bash".into(), input }),
			Seen::Own("Bash".into(), true),
			Seen::Delta("Done.".into()),
			Seen::Done("Done.".into()),
			Seen::Usage(Usage { input: 23993, cached: 23883, written: 108, output: 5 }),
			Seen::Ended(End::Completed),
		]
	);
}

#[tokio::test]
async fn stop_interrupts_the_running_turn_and_a_refusal_says_why() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let peer = peer.as_mut().unwrap();
	send(&session, peer).await;
	replay(peer, &session, &fixture("claude-interrupt.jsonl"), &text_reply("unused")).await;
	session.interrupt().await.unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "interrupt", "session": "s1" }));
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": { "type": "result", "subtype": "error_during_execution", "is_error": true, "num_turns": 2, "errors": [], "parent_tool_use_id": null } })).await;
	assert_eq!(
		seen_until_end(&session).await,
		[
			Seen::Started,
			Seen::Delta("# The History of Calculus: From Archimedes to Cauchy\n\n## Introduction\n\n".into()),
			Seen::Delta("Calculus is often presented as a finished machine.".into()),
			Seen::Ended(End::Interrupted),
		]
	);

	// A refusal the learner gives no words for still tells Claude Code why.
	send(&session, peer).await;
	peer.send(&json!({ "type": "approval", "id": "7", "session": "s1", "tool": "Write", "input": { "file_path": "/work/a.txt" }, "toolUseId": "toolu_7" })).await;
	let SessionEvent::Approval { reply, .. } = next(&session).await else { panic!("no approval") };
	reply.send(crate::event::Verdict { allow: false, message: None }).unwrap();
	assert_eq!(peer.recv().await, json!({ "type": "approval", "id": "7", "allow": false, "message": "The learner did not allow this." }));
}

/// Claude Code refuses a new model or effort and writes on, so the reply still belongs to the
/// message it answers and nothing of it reaches the next one.
#[tokio::test]
async fn a_refused_model_or_effort_leaves_each_reply_with_its_own_message() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let peer = peer.as_mut().unwrap();
	session.set_model("claude-opus-5-5").unwrap();
	session.set_effort(Some("max")).unwrap();
	assert_eq!((peer.recv().await["type"].as_str(), peer.recv().await["type"].as_str()), (Some("model"), Some("effort")));
	assert!(!session.take_refused(Change::Model), "not answered yet");
	send(&session, peer).await;
	for change in ["model", "effort"] {
		peer.send(&json!({ "type": "refused", "session": "s1", "change": change, "message": "restricted by your organization's settings" })).await;
	}
	for words in ["The first answer.", "The second answer."] {
		if words.contains("second") {
			send(&session, peer).await;
		}
		for message in [
			json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": words }] }, "parent_tool_use_id": null }),
			json!({ "type": "result", "subtype": "success", "is_error": false, "parent_tool_use_id": null }),
		] {
			peer.send(&json!({ "type": "sdk", "session": "s1", "message": message })).await;
		}
		assert_eq!(seen_until_end(&session).await, [Seen::Started, Seen::Done(words.into()), Seen::Ended(End::Completed)]);
	}
	for change in [Change::Model, Change::Effort] {
		assert!(session.take_refused(change), "{change:?}");
		assert!(!session.take_refused(change), "{change:?} is told once");
	}
}

#[tokio::test]
async fn a_question_tool_ends_the_turn_right_after_its_result() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let peer = peer.as_mut().unwrap();
	send(&session, peer).await;
	peer.send(&json!({ "type": "tool_call", "id": "3", "session": "s1", "toolUseId": "toolu_3", "name": "quiz", "args": { "question": "What is the derivative of x²?" } })).await;
	let SessionEvent::ToolCall { call, reply } = next(&session).await else { panic!("no tool call") };
	assert_eq!(call, ToolCall { id: "toolu_3".into(), name: "quiz".into(), args: json!({ "question": "What is the derivative of x²?" }) });
	reply.send(ToolReply { content: vec![Part::Text("Shown to the learner.".into()), Part::Image { mime: "image/png".into(), base64: "iVBO".into() }], is_error: false, ends_turn: true }).unwrap();
	assert_eq!(
		peer.recv().await,
		json!({ "type": "tool_result", "id": "3", "content": [{ "type": "text", "text": "Shown to the learner." }, { "type": "image", "data": "iVBO", "mimeType": "image/png" }], "isError": false, "endTurn": true })
	);
	// The helper's PostToolUse hook stops Claude Code; the SDK reports a finished turn.
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": { "type": "result", "subtype": "success", "is_error": false, "num_turns": 2, "stop_reason": "tool_use", "result": "", "parent_tool_use_id": null } })).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Started, Seen::Ended(End::Completed)]);
}

#[tokio::test]
async fn a_failed_open_and_a_claude_code_that_stops_mid_turn_are_reported() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let (failed, mut peer) = tokio::join!(runtime.open(spec(Some("gone"))), async {
		let mut peer = peers.recv().await.unwrap();
		let open = peer.recv().await;
		assert_eq!(open["resume"], json!("gone"));
		peer.send(&json!({ "type": "error", "session": "s1", "message": "No conversation found with session ID: gone" })).await;
		peer
	});
	assert_eq!(failed.err(), Some("No conversation found with session ID: gone".into()));

	let mut held = Some(peer);
	let session = open(&runtime, &mut held, &mut peers, None).await;
	peer = held.unwrap();
	session.send(&[Part::Text("hi".into())]).await.unwrap();
	peer.recv().await;
	peer.send(&json!({ "type": "sdk", "session": "s2", "message": { "type": "system", "subtype": "init", "parent_tool_use_id": null } })).await;
	peer.send(&json!({ "type": "closed", "session": "s2" })).await;
	assert_eq!(seen_until_end(&session).await, [Seen::Started, Seen::Ended(End::Failed("Claude Code stopped".into()))]);
	assert!(session.send(&[Part::Text("again".into())]).await.is_err(), "its query is gone");
}

#[tokio::test]
async fn when_the_helper_stops_its_sessions_end_and_the_next_open_starts_it_again() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	drop(peer);
	let SessionEvent::Ended(End::Failed(why)) = next(&session).await else { panic!("no end") };
	assert!(why.starts_with("the Claude helper stopped: it closed its output"), "{why}");
	assert!(session.next().await.is_none());
	assert_eq!(session.send(&[Part::Text("hi".into())]).await, Err("Claude Code stopped; open the session again".into()));
	let mut peer = None;
	let again = open(&runtime, &mut peer, &mut peers, Some("sess-1")).await;
	assert_eq!(again.native_id(), "sess-1");
}

/// The helper keeps running when the learner installs Claude Code another way, so a session opened
/// after that must be given the new place, while one with nothing moved goes on the same helper.
#[cfg(unix)]
#[tokio::test]
async fn a_session_opened_after_claude_code_moved_starts_it_from_its_new_place() {
	let programs = crate::stand_ins::Programs::new("moved-claude").claude("2.1.340", "{}");
	let dir = programs.0.display().to_string();
	let helper = format!("echo started >> '{dir}/starts'\nn=0\nwhile read -r line; do\nn=$((n+1))\nprintf '%s\\n' \"$line\" >> '{dir}/asked'\necho '{{\"type\":\"opened\",\"session\":\"s'$n'\",\"nativeId\":\"sess-'$n'\"}}'\ndone\n");
	let programs = programs.add("node", &helper);
	let runtime = programs.claude_runtime(None);
	let first = runtime.open(spec(None)).await.unwrap();
	let second = runtime.open(spec(None)).await.unwrap();

	let (old, new) = (programs.0.join("claude"), programs.0.join(".local/bin/claude"));
	std::fs::create_dir_all(new.parent().unwrap()).unwrap();
	std::fs::rename(&old, &new).unwrap();
	let third = runtime.open(spec(None)).await.unwrap();

	let read = |name: &str| std::fs::read_to_string(programs.0.join(name)).unwrap();
	let started_from: Vec<String> = read("asked").lines().map(|line| gs_json::parse(line).unwrap()["claudePath"].str_or_empty().to_owned()).collect();
	let (old, new) = (old.display().to_string(), new.display().to_string());
	assert_eq!(started_from, [old.clone(), old, new]);
	assert_eq!(read("starts"), "started\nstarted\n", "the first two share one helper");
	drop((first, second, third));
}


#[tokio::test]
async fn the_models_come_from_claude_code_through_the_helper_with_their_efforts_and_are_kept() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let (models, ()) = tokio::join!(runtime.models(), async {
		let mut peer = peers.recv().await.unwrap();
		let asked = peer.recv().await;
		assert_eq!(asked, json!({ "type": "models", "id": "m1", "claudePath": "claude" }));
		// What the SDK's supportedModels() gives, trimmed.
		let models = json!([
			{ "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": "Opus 5.5 · Best for everyday, complex tasks", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"] },
			{ "value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet", "description": "Sonnet 5.5 · Most efficient for everyday tasks" },
		]);
		peer.send(&json!({ "type": "models", "id": "m1", "models": models })).await;
	});
	let listed: Vec<(String, String, bool, Vec<String>)> = models.unwrap().into_iter().map(|model| (model.id, model.name, model.default, model.efforts)).collect();
	let efforts = ["low", "medium", "high", "xhigh", "max"].map(str::to_owned).to_vec();
	// The default row names the model its description starts with, not "Default (recommended)".
	assert_eq!(listed, [("default".to_owned(), "Default (Opus 5.5)".to_owned(), true, efforts), ("sonnet".to_owned(), "Sonnet".to_owned(), false, Vec::new())]);
	// The list is kept: no second question, and None names the default row.
	assert_eq!(runtime.model(Some("sonnet")).await.unwrap().map(|model| model.name), Some("Sonnet".to_owned()));
	let default = runtime.model(None).await.unwrap().unwrap();
	assert_eq!((default.id.as_str(), default.default_effort), ("default", None), "Claude Code names no default level");
	assert_eq!(runtime.model(Some("haiku")).await, Ok(None));
}

#[test]
fn the_default_row_names_its_described_model_else_the_listed_row_it_resolves_to_else_plain_default() {
	let names = |models: gs_json::Json| match from_helper(&gs_json::stringify(&json!({ "type": "models", "id": "m1", "models": models }))) {
		Ok(FromHelper::Models { models: Ok(models), .. }) => models.into_iter().map(|model| model.name).collect::<Vec<_>>(),
		other => panic!("{other:?}"),
	};
	// The shape Claude Code lists: its alias rows say only "Opus", the version is in the description.
	let default = |description: &str| json!({ "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": description });
	let opus = json!({ "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus", "description": "Opus 5.5 · Most capable for ambitious work" });
	assert_eq!(names(json!([default("Opus 5.5 · Best for everyday, complex tasks"), opus.clone()])), ["Default (Opus 5.5)", "Opus"]);
	assert_eq!(names(json!([default("Use the default model"), opus])), ["Default (Opus)", "Opus"]);
	assert_eq!(names(json!([default("Use the default model")])), ["Default"]);
}

#[test]
fn model_list_keeps_only_active_family_aliases_and_drops_pinned_legacy_rows() {
	let parsed = |models: gs_json::Json| match from_helper(&gs_json::stringify(&json!({ "type": "models", "id": "m1", "models": models }))) {
		Ok(FromHelper::Models { models: Ok(models), .. }) => models,
		other => panic!("{other:?}"),
	};
	let rows = json!([
		{ "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": "Opus 5.5 · Best for everyday, complex tasks", "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"] },
		{ "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5", "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"] },
		{ "value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2", "supportedEffortLevels": ["low", "medium", "high"] },
		{ "value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet 5.5", "supportedEffortLevels": ["low", "medium", "high"] },
		{ "value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku 5.5" },
		{ "value": "claude-opus-4-6", "resolvedModel": "claude-opus-4-6", "displayName": "Opus 4.6", "supportedEffortLevels": ["low", "medium", "high"] },
		{ "value": "claude-fable-5-1", "resolvedModel": "claude-fable-5-1", "displayName": "Fable 5.1" },
		{ "value": "claude-haiku-4-5-20251001", "resolvedModel": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5" },
	]);
	let kept = parsed(rows);
	let summary: Vec<(String, String, bool)> = kept.iter().map(|m| (m.id.clone(), m.name.clone(), m.default)).collect();
	assert_eq!(
		summary,
		[
			("default".into(), "Default (Opus 5.5)".into(), true),
			("opus".into(), "Opus 5.5".into(), false),
			("fable".into(), "Fable 5.2".into(), false),
			("sonnet".into(), "Sonnet 5.5".into(), false),
			("haiku".into(), "Haiku 5.5".into(), false),
		]
	);
	assert_eq!(kept[0].efforts, ["low", "medium", "high", "xhigh", "max"]);
	assert!(kept[4].efforts.is_empty());
}

#[test]
fn model_list_falls_back_to_keeping_all_rows_when_resolved_model_is_absent_or_no_aliases_exist() {
	let parsed = |models: gs_json::Json| match from_helper(&gs_json::stringify(&json!({ "type": "models", "id": "m1", "models": models }))) {
		Ok(FromHelper::Models { models: Ok(models), .. }) => models.into_iter().map(|m| (m.id, m.name)).collect::<Vec<_>>(),
		other => panic!("{other:?}"),
	};
	let without_resolved = json!([
		{ "value": "default", "displayName": "Default (recommended)", "description": "Opus 5.5 · Best for everyday, complex tasks" },
		{ "value": "sonnet", "displayName": "Sonnet 5.5" },
		{ "value": "haiku", "displayName": "Haiku 5.5" },
	]);
	assert_eq!(
		parsed(without_resolved),
		[
			("default".into(), "Default (Opus 5.5)".into()),
			("sonnet".into(), "Sonnet 5.5".into()),
			("haiku".into(), "Haiku 5.5".into()),
		]
	);
	let pinned_only = json!([
		{ "value": "claude-opus-4-6", "resolvedModel": "claude-opus-4-6", "displayName": "Opus 4.6" },
		{ "value": "claude-haiku-4-5-20251001", "resolvedModel": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5" },
	]);
	assert_eq!(
		parsed(pinned_only),
		[
			("claude-opus-4-6".into(), "Opus 4.6".into()),
			("claude-haiku-4-5-20251001".into(), "Haiku 4.5".into()),
		]
	);
}

#[tokio::test]
async fn a_models_question_claude_code_cannot_answer_says_why_once() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let (models, mut peer) = tokio::join!(runtime.models(), async {
		let mut peer = peers.recv().await.unwrap();
		let asked = peer.recv().await;
		peer.send(&json!({ "type": "models", "id": asked["id"], "error": "Claude Code process exited with code 1" })).await;
		peer
	});
	assert_eq!(models, Err("Claude Code process exited with code 1".into()));
	// The failure is kept: a turn finds no model and does not wait on a second question.
	assert_eq!(runtime.model(Some("sonnet")).await, Ok(None));
	assert!(peer.quiet(50).await, "the agent was asked again");
}

#[tokio::test]
async fn a_refused_sign_in_in_a_turn_is_told() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let told = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let count = told.clone();
	runtime.on_trouble(move || {
		count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
	});
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let mut peer = peer.unwrap();
	send(&session, &mut peer).await;
	// What the SDK sends when Claude Code is not signed in.
	let refused = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Not logged in · Please run /login" }] }, "parent_tool_use_id": null, "error": "authentication_failed" });
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": refused })).await;
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": { "type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login", "parent_tool_use_id": null } })).await;
	let (events, end) = crate::test_peer::events_until_end(&session).await;
	assert_eq!(end, End::Failed("Claude Code isn't signed in.".into()));
	assert!(!events.iter().any(|event| matches!(event, SessionEvent::TextDone(_))), "the refusal came as the teacher's words");
	assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_plan_limit_in_a_turn_is_its_error_and_not_the_teachers_words() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut peer = None;
	let session = open(&runtime, &mut peer, &mut peers, None).await;
	let mut peer = peer.unwrap();
	send(&session, &mut peer).await;
	let words = "You've hit your limit · resets 3pm";
	let limit = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": words }] }, "parent_tool_use_id": null, "error": "rate_limit" });
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": limit })).await;
	peer.send(&json!({ "type": "sdk", "session": "s1", "message": { "type": "result", "subtype": "success", "is_error": true, "result": words, "parent_tool_use_id": null } })).await;
	let (events, end) = crate::test_peer::events_until_end(&session).await;
	assert_eq!(end, End::Failed(words.into()));
	assert!(!events.iter().any(|event| matches!(event, SessionEvent::TextDone(_))), "the notice came as the teacher's words");
}

#[tokio::test]
async fn cancelling_an_open_cleans_up_state_and_closes_the_query() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let mut opening = Box::pin(runtime.open(spec(None)));
	let mut peer = tokio::select! {
		biased;
		res = &mut opening => panic!("open should wait for helper: {:?}", res.err()),
		peer = peers.recv() => peer.unwrap(),
	};
	let first = tokio::select! {
		biased;
		res = &mut opening => panic!("open should wait for helper: {:?}", res.err()),
		msg = peer.recv() => msg,
	};
	assert_eq!(first["type"].as_str(), Some("open"));
	assert_eq!(first["session"].as_str(), Some("s1"));
	drop(opening);
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }));
	let crate::session::Connection::Claude(conn) = runtime.connection().await.unwrap() else { panic!("expected claude") };
	assert_eq!(conn.open_counts(), (0, 0));

	// Subsequent opens still work on the same helper connection.
	let mut held = Some(peer);
	let session = open(&runtime, &mut held, &mut peers, None).await;
	assert_eq!(session.native_id(), "sess-1");
}

#[tokio::test]
async fn open_times_out_when_helper_never_replies_and_closes_the_query() {
	let (runtime, mut peers) = runtime(FolderAgent::Claude);
	let (opened, mut peer) = tokio::join!(runtime.open_within(spec(None), 50), async {
		let mut peer = peers.recv().await.unwrap();
		assert_eq!(peer.recv().await["type"].as_str(), Some("open"));
		peer
	});
	assert_eq!(opened.err(), Some("Claude Code took too long to open a session".into()));
	assert_eq!(peer.recv().await, json!({ "type": "close", "session": "s1" }));
	let crate::session::Connection::Claude(conn) = runtime.connection().await.unwrap() else { panic!("expected claude") };
	assert_eq!(conn.open_counts(), (0, 0));
}
