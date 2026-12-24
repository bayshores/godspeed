//! Unit tests for the Antigravity ACP runtime, loopback Streamable HTTP MCP server, wire
//! parsers, login helper, and an `#[ignore]` live smoke test against a real `agy` installation.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json, stringify};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::mcp_http::McpHttpServer;
use super::wire::{self, CumulativeUsage, Update};
use crate::cli_login::sign_in_link;
use crate::event::{Ask, End, Part, SessionEvent, ToolCall, ToolReply, Usage, Verdict};
use crate::health::{Check, Problem};
use crate::session::{Runtime, SessionSpec, ToolSpec};
use crate::test_peer::{Peer, count_told, events_until_end, runtime, spec};

async fn send_raw_http(url: &str, request: &str) -> (u16, String) {
	let host_port = url.strip_prefix("http://").unwrap().split('/').next().unwrap();
	let mut stream = TcpStream::connect(host_port).await.unwrap();
	stream.write_all(request.as_bytes()).await.unwrap();
	stream.flush().await.unwrap();
	let mut raw = Vec::new();
	let _ = stream.read_to_end(&mut raw).await;
	let text = String::from_utf8_lossy(&raw).into_owned();
	let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
	let code = head
		.lines()
		.next()
		.and_then(|line| line.split_whitespace().nth(1))
		.and_then(|s| s.parse::<u16>().ok())
		.unwrap_or(0);
	(code, body.to_owned())
}

async fn post_mcp(server: &McpHttpServer, auth: Option<&str>, body: &str) -> (u16, String) {
	let auth_header = auth.map(|a| format!("Authorization: {a}\r\n")).unwrap_or_default();
	let req = format!(
		"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth_header}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
		body.len()
	);
	send_raw_http(server.url(), &req).await
}

/// Whether nothing answers at `host_port` any more, given time: a program that another test starts
/// holds a copy of every open socket until it runs, so a closed port can answer a moment longer.
async fn port_closes(host_port: &str) -> bool {
	let closed = async {
		while TcpStream::connect(host_port).await.is_ok() {
			gs_base::clock::sleep(25).await;
		}
	};
	gs_base::clock::within(10_000, closed).await.is_some()
}

#[tokio::test]
async fn mcp_http_enforces_bearer_auth_handles_discover_init_list_call_images_chunked_and_shutdown() {
	let tools = vec![ToolSpec {
		name: "echo_tool".to_owned(),
		description: "Echo input and return an image".to_owned(),
		input_schema: json!({ "type": "object", "properties": { "word": { "type": "string" } } }),
	}];
	let server = McpHttpServer::start(
		tools,
		Arc::new(|call: ToolCall| {
			Box::pin(async move {
				ToolReply {
					content: vec![
						Part::Text(format!("heard:{}", call.args["word"].str_or_empty())),
						Part::Image { mime: "image/png".to_owned(), base64: "iVBORw0KGgo=".to_owned() },
					],
					is_error: false,
					ends_turn: false,
				}
			})
		}),
	)
	.await
	.unwrap();

	let bearer = format!("Bearer {}", server.token());
	assert_eq!(server.token().len(), 64, "256-bit hex bearer token");

	// Missing or wrong Bearer token rejected with 401.
	assert_eq!(post_mcp(&server, None, r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).await.0, 401);
	assert_eq!(post_mcp(&server, Some("Bearer wrong"), r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).await.0, 401);

	// Wrong path -> 404; GET -> 405; DELETE -> 200.
	assert_eq!(
		send_raw_http(server.url(), &format!("POST /other HTTP/1.1\r\nAuthorization: {bearer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"))
			.await
			.0,
		404
	);
	assert_eq!(
		send_raw_http(server.url(), &format!("GET /mcp HTTP/1.1\r\nAuthorization: {bearer}\r\nConnection: close\r\n\r\n")).await.0,
		405
	);
	assert_eq!(
		send_raw_http(server.url(), &format!("DELETE /mcp HTTP/1.1\r\nAuthorization: {bearer}\r\nConnection: close\r\n\r\n")).await.0,
		200
	);

	// `server/discover` quirk: returns JSON-RPC -32601 Method not found.
	let (code, body) = post_mcp(&server, Some(&bearer), r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{}}"#).await;
	assert_eq!(code, 200);
	let discover = gs_json::parse(&body).unwrap();
	assert_eq!(discover["error"]["code"].as_i64(), Some(-32601));

	// `initialize` returns capabilities.tools.
	let (code, body) = post_mcp(&server, Some(&bearer), r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#).await;
	assert_eq!(code, 200);
	let init = gs_json::parse(&body).unwrap();
	assert_eq!(init["result"]["protocolVersion"].as_str(), Some("2025-03-26"));
	assert_eq!(init["result"]["serverInfo"]["name"].as_str(), Some("godspeed"));
	assert!(init["result"]["capabilities"]["tools"].as_obj().is_some());

	// `notifications/initialized` returns 202 Accepted.
	let (code, body) = post_mcp(&server, Some(&bearer), r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).await;
	assert_eq!((code, body.as_str()), (202, ""));

	// `tools/list` returns our schema.
	let (code, body) = post_mcp(&server, Some(&bearer), r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#).await;
	assert_eq!(code, 200);
	let listed = gs_json::parse(&body).unwrap();
	assert_eq!(listed["result"]["tools"][0]["name"].as_str(), Some("echo_tool"));

	// `tools/call` over Transfer-Encoding: chunked returns text + base64 image blocks.
	let call_body = r#"{"jsonrpc":"2.0","id":"c1","method":"tools/call","params":{"name":"echo_tool","arguments":{"word":"cobalt"}}}"#;
	let chunked_req = format!(
		"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {bearer}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{call_body}\r\n0\r\n\r\n",
		call_body.len()
	);
	let (code, body) = send_raw_http(server.url(), &chunked_req).await;
	assert_eq!(code, 200);
	let called = gs_json::parse(&body).unwrap();
	assert_eq!(called["result"]["isError"].as_bool(), Some(false));
	assert_eq!(called["result"]["content"][0], json!({ "type": "text", "text": "heard:cobalt" }));
	assert_eq!(called["result"]["content"][1], json!({ "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }));

	// Dropping the server stops accepting new connections.
	let url = server.url().to_owned();
	drop(server);
	let host_port = url.strip_prefix("http://").unwrap().split('/').next().unwrap();
	assert!(port_closes(host_port).await, "port must close on drop");
}

#[test]
fn wire_parsers_handle_updates_permissions_models_and_own_tool_results() {
	let update = wire::parse_update(&json!({
		"sessionId": "s1",
		"update": {
			"sessionUpdate": "tool_call",
			"toolCallId": "tc1",
			"name": "run_command",
			"rawInput": { "CommandLine": "ls", "toolSummary": "List files" }
		}
	}))
	.unwrap();
	assert_eq!(
		update,
		("s1".to_owned(), Update::ToolCall { id: "tc1".to_owned(), name: "run_command".to_owned(), args: json!({ "CommandLine": "ls" }) })
	);

	let perm = wire::parse_permission(&json!({
		"sessionId": "s1",
		"toolCall": { "toolCallId": "tc1", "name": "mcp_godspeed_quiz", "args": { "question": "2+2?", "toolSummary": "Quiz" } },
		"options": [
			{ "optionId": "allow_1", "name": "Allow", "kind": "allow_once" },
			{ "optionId": "deny_1", "name": "Deny", "kind": "reject_once" }
		]
	}))
	.unwrap();
	assert_eq!(perm.tool_name, "mcp_godspeed_quiz");
	assert_eq!(perm.input, json!({ "question": "2+2?" }));
	assert_eq!((perm.allow_option_id.as_str(), perm.reject_option_id.as_str()), ("allow_1", "deny_1"));

	let (out, is_err) = wire::own_tool_result("completed", &json!({ "output": "boom", "exit_code": 1 }), &Json::Null);
	assert_eq!((out, is_err), (Some(Json::Str("boom".to_owned())), true));

	let (out_ok, is_err_ok) = wire::own_tool_result(
		"completed",
		&Json::Null,
		&json!([{ "type": "content", "content": { "type": "text", "text": "hello" } }]),
	);
	assert_eq!((out_ok, is_err_ok), (Some(Json::Str("hello".to_owned())), false));

	let usage = wire::parse_update(&json!({
		"sessionId": "s1",
		"update": {
			"sessionUpdate": "usage_update",
			"_meta": { "antigravity": { "turnUsage": { "inputTokens": 100, "cachedReadTokens": 400, "cachedWriteTokens": 50, "outputTokens": 25 } } }
		}
	}))
	.unwrap();
	assert_eq!(
		usage,
		("s1".to_owned(), Update::Usage(CumulativeUsage { input: 100, cached: 400, written: 50, output: 25 }))
	);

	assert!(wire::is_auth_error("Authentication required (-32000)"));
	assert!(!wire::is_auth_error("Invalid params (-32602)"));
	assert_eq!(sign_in_link("Open:\nhttps://accounts.google.com/o/oauth2/auth?x=1\nCode: "), Some("https://accounts.google.com/o/oauth2/auth?x=1"));
}

async fn open_test_session(tools: Vec<ToolSpec>, session_id: &str) -> (Runtime, crate::session::Session, crate::test_peer::Peer, Option<(String, String)>) {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let mut s = spec(None);
	s.model = None;
	s.tools = tools;
	let open_task = gs_base::tasks::spawn("test-open", async move {
		let session = rt.open(s).await.unwrap();
		(rt, session)
	});
	let mut peer = peers.recv().await.unwrap();
	let init = peer.recv().await;
	assert_eq!(init["jsonrpc"].as_str(), Some("2.0"));
	assert_eq!(init["method"].as_str(), Some("initialize"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } })).await;

	let new_req = peer.recv().await;
	assert_eq!(new_req["method"].as_str(), Some("session/new"));
	let mcp = new_req["params"]["mcpServers"].items().first().map(|srv| {
		assert_eq!(new_req["params"]["_meta"]["antigravity"]["eagerMcpServers"], json!(["godspeed"]));
		(srv["url"].as_str().unwrap().to_owned(), srv["headers"][0]["value"].as_str().unwrap().to_owned())
	});
	peer.send(&json!({ "jsonrpc": "2.0", "id": new_req["id"], "result": { "sessionId": session_id } })).await;

	let mode_req = peer.recv().await;
	assert_eq!(mode_req["method"].as_str(), Some("session/set_mode"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": mode_req["id"], "result": {} })).await;

	let (rt, session) = open_task.await.unwrap();
	assert_eq!(session.native_id(), session_id);
	(rt, session, peer, mcp)
}

#[tokio::test]
async fn lazy_turn_started_text_blocks_usage_deltas_and_permissions() {
	let (_rt, session, mut peer, _mcp) = open_test_session(Vec::new(), "agy-s1").await;

	// TurnStarted must NOT arrive before the first session/update.
	session.send(&[Part::Text("Hi".into())]).await.unwrap();
	let prompt_req = peer.recv().await;
	assert_eq!(prompt_req["method"].as_str(), Some("session/prompt"));
	assert!(gs_base::clock::within(30, session.next()).await.is_none(), "TurnStarted must be lazy");

	// First text block (step-1) + messageId change (step-2) flushes TextDone without TextBlockEnd.
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s1", "update": { "sessionUpdate": "agent_message_chunk", "messageId": "step-1", "content": { "type": "text", "text": "Hello " } } }
	}))
	.await;
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s1", "update": { "sessionUpdate": "agent_message_chunk", "messageId": "step-2", "content": { "type": "text", "text": "world" } } }
	}))
	.await;
	assert!(matches!(session.next().await, Some(SessionEvent::TurnStarted)));
	assert!(matches!(session.next().await, Some(SessionEvent::TextDelta(t)) if t == "Hello "));
	assert!(matches!(session.next().await, Some(SessionEvent::TextDone(t)) if t == "Hello "));
	assert!(matches!(session.next().await, Some(SessionEvent::TextDelta(t)) if t == "world"));

	// Cumulative turnUsage diffing across two steps.
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s1", "update": { "sessionUpdate": "usage_update", "_meta": { "antigravity": { "turnUsage": { "inputTokens": 100, "cachedReadTokens": 400, "cachedWriteTokens": 50, "outputTokens": 20 } } } } }
	}))
	.await;
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s1", "update": { "sessionUpdate": "usage_update", "_meta": { "antigravity": { "turnUsage": { "inputTokens": 160, "cachedReadTokens": 500, "cachedWriteTokens": 50, "outputTokens": 55 } } } } }
	}))
	.await;
	assert!(matches!(session.next().await, Some(SessionEvent::Usage(Usage { input: 550, cached: 400, written: 50, output: 20 }))));
	assert!(matches!(session.next().await, Some(SessionEvent::Usage(Usage { input: 160, cached: 100, written: 0, output: 35 }))));

	// Permission with STRING JSON-RPC id for `mcp_godspeed_*` auto-approves silently.
	peer.send(&json!({
		"jsonrpc": "2.0",
		"id": "perm-str-1",
		"method": "session/request_permission",
		"params": {
			"sessionId": "agy-s1",
			"toolCall": { "toolCallId": "tc-gs-1", "name": "mcp_godspeed_ask_question", "args": {} },
			"options": [
				{ "optionId": "allow", "name": "Allow", "kind": "allow_once" },
				{ "optionId": "deny", "name": "Deny", "kind": "reject_once" }
			]
		}
	}))
	.await;
	let auto_reply = peer.recv().await;
	assert_eq!(auto_reply["id"], json!("perm-str-1"));
	assert_eq!(auto_reply["result"]["outcome"]["optionId"].as_str(), Some("allow"));

	// Built-in tool permission routes to SessionEvent::Approval after flushing buffered text.
	peer.send(&json!({
		"jsonrpc": "2.0",
		"id": "perm-str-2",
		"method": "session/request_permission",
		"params": {
			"sessionId": "agy-s1",
			"toolCall": { "toolCallId": "tc-sh-1", "name": "run_command", "args": { "CommandLine": "pwd", "toolSummary": "Check dir" } },
			"options": [
				{ "optionId": "allow", "name": "Allow", "kind": "allow_once" },
				{ "optionId": "deny", "name": "Deny", "kind": "reject_once" }
			]
		}
	}))
	.await;
	assert!(matches!(session.next().await, Some(SessionEvent::TextDone(t)) if t == "world"));
	match session.next().await {
		Some(SessionEvent::Approval { ask, reply }) => {
			assert_eq!(ask, Ask::Tool { name: "run_command".to_owned(), input: json!({ "CommandLine": "pwd" }) });
			reply.send(Verdict { allow: true, message: None }).unwrap();
		}
		other => panic!("expected Approval, got {other:?}"),
	}
	let perm_reply = peer.recv().await;
	assert_eq!(perm_reply["id"], json!("perm-str-2"));
	assert_eq!(perm_reply["result"]["outcome"]["optionId"].as_str(), Some("allow"));

	peer.send(&json!({ "jsonrpc": "2.0", "id": prompt_req["id"], "result": { "stopReason": "end_turn" } })).await;
	assert_eq!(events_until_end(&session).await.1, End::Completed);
}

/// Antigravity reports its context usage as a session opens, and can send more before the reply
/// begins. Neither may end the wait for a turn's first event.
#[tokio::test]
async fn usage_before_the_reply_does_not_start_the_turn() {
	let (_rt, session, mut peer, _mcp) = open_test_session(Vec::new(), "agy-early").await;
	let update = |update: Json| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "agy-early", "update": update } });
	let usage = |output: u64| update(json!({ "sessionUpdate": "usage_update", "_meta": { "antigravity": { "turnUsage": { "inputTokens": 100, "outputTokens": output } } } }));
	let text = |text: &str| update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }));

	peer.send(&text("not part of a reply")).await;
	peer.send(&usage(0)).await;
	assert!(gs_base::clock::within(30, session.next()).await.is_none(), "nothing before a prompt is an event");

	session.send(&[Part::Text("Hi".into())]).await.unwrap();
	let prompt_req = peer.recv().await;
	assert_eq!(prompt_req["method"].as_str(), Some("session/prompt"));
	peer.send(&update(json!({ "sessionUpdate": "available_commands_update", "availableCommands": [] }))).await;
	peer.send(&usage(5)).await;
	assert!(gs_base::clock::within(30, session.next()).await.is_none(), "usage alone does not start the reply");

	peer.send(&text("Hello")).await;
	peer.send(&usage(20)).await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": prompt_req["id"], "result": { "stopReason": "end_turn" } })).await;
	let (events, end) = events_until_end(&session).await;
	assert_eq!(end, End::Completed);
	assert!(matches!(events.first(), Some(SessionEvent::TurnStarted)), "{events:?}");
	let used: Vec<Usage> = events.iter().filter_map(|event| if let SessionEvent::Usage(usage) = event { Some(*usage) } else { None }).collect();
	assert_eq!(used, [Usage { input: 100, cached: 0, written: 0, output: 20 }], "the next report holds what was passed over");
}

fn ask_question() -> ToolSpec {
	ToolSpec { name: "ask_question".to_owned(), description: "Ask the learner".to_owned(), input_schema: json!({ "type": "object" }) }
}

/// Calls ask_question at the session's tool server, `(url, authorization)`, as the agent does.
async fn call_ask_question((url, auth): (String, String)) -> (u16, String) {
	let body = stringify(&json!({ "jsonrpc": "2.0", "id": 99, "method": "tools/call", "params": { "name": "ask_question", "arguments": { "q": "2+2?" } } }));
	let req = format!(
		"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
		body.len()
	);
	send_raw_http(&url, &req).await
}

/// A tool call that comes after its turn ended is told it was dropped. It is in no later turn.
#[tokio::test]
async fn what_comes_after_its_turn_never_reaches_the_next_one() {
	let (_rt, session, mut peer, mcp) = open_test_session(vec![ask_question()], "agy-s-late").await;
	let turn = async |peer: &mut Peer| {
		session.send(&[Part::Text("Quiz me".into())]).await.unwrap();
		let prompt = peer.recv().await;
		peer.send(&json!({ "jsonrpc": "2.0", "id": prompt["id"], "result": { "stopReason": "end_turn" } })).await;
		events_until_end(&session).await.0
	};
	turn(&mut peer).await;
	let late = gs_base::clock::within(5_000, call_ask_question(mcp.unwrap())).await.expect("the late call got no answer");
	assert!(late.1.contains("godspeed stopped before this tool finished."), "{late:?}");
	peer.send(&json!({
		"jsonrpc": "2.0",
		"id": "perm-late",
		"method": "session/request_permission",
		"params": {
			"sessionId": "agy-s-late",
			"toolCall": { "toolCallId": "tc-late", "name": "run_command", "args": { "CommandLine": "pwd" } },
			"options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]
		}
	}))
	.await;
	let refused = gs_base::clock::within(5_000, peer.recv()).await.expect("the late request got no answer");
	assert_eq!((refused["id"].as_str(), refused["result"]["outcome"]["optionId"].as_str()), (Some("perm-late"), Some("deny")));
	let next = turn(&mut peer).await;
	assert!(!next.iter().any(|event| matches!(event, SessionEvent::ToolCall { .. } | SessionEvent::Approval { .. })), "{next:?}");
}

#[tokio::test]
async fn ending_godspeed_tool_filters_own_tool_and_cancels_turn() {
	let (_rt, session, mut peer, mcp) = open_test_session(vec![ask_question()], "agy-s-end").await;

	session.send(&[Part::Text("Quiz me".into())]).await.unwrap();
	let prompt_req = peer.recv().await;

	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s-end", "update": { "sessionUpdate": "tool_call", "toolCallId": "tc-gs-1", "name": "mcp_godspeed_ask_question", "args": {} } }
	}))
	.await;
	let mcp_call = gs_base::tasks::spawn("test-mcp", call_ask_question(mcp.unwrap()));
	assert!(matches!(session.next().await, Some(SessionEvent::TurnStarted)));
	match session.next().await {
		Some(SessionEvent::ToolCall { call, reply }) => {
			assert_eq!(call.name, "ask_question");
			reply.send(ToolReply { content: vec![Part::Text("Shown.".into())], is_error: false, ends_turn: true }).unwrap();
		}
		other => panic!("expected ToolCall (and NO OwnTool for mcp_godspeed_*), got {other:?}"),
	}
	assert_eq!(mcp_call.await.unwrap().0, 200);

	// ACP reports `tool_call_update(completed)` with ACP `toolCallId` (different from MCP id 99).
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s-end", "update": { "sessionUpdate": "tool_call_update", "toolCallId": "tc-gs-1", "name": "mcp_godspeed_ask_question", "status": "completed" } }
	}))
	.await;
	let cancel = peer.recv().await;
	assert_eq!(cancel["method"].as_str(), Some("session/cancel"));
	assert_eq!(cancel["params"]["sessionId"].as_str(), Some("agy-s-end"));

	// Late text/own-tool arriving after cancel must be dropped, and `cancelled` maps to Completed.
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s-end", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "stray ramble" } } }
	}))
	.await;
	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-s-end", "update": { "sessionUpdate": "tool_call", "toolCallId": "late-1", "name": "run_command", "args": {} } }
	}))
	.await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": prompt_req["id"], "result": { "stopReason": "cancelled" } })).await;

	let (tail, end) = events_until_end(&session).await;
	assert!(tail.is_empty(), "late text/tools after ending tool must be dropped: {tail:?}");
	assert_eq!(end, End::Completed);
}

#[tokio::test]
async fn set_effort_none_succeeds_and_model_switches_before_thought_level() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let mut s = spec(None);
	s.model = None;
	let open_task = gs_base::tasks::spawn("test-open", async move {
		let session = rt.open(s).await.unwrap();
		(rt, session)
	});
	let mut peer = peers.recv().await.unwrap();
	let init = peer.recv().await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } })).await;
	let new_req = peer.recv().await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": new_req["id"], "result": { "sessionId": "agy-s2" } })).await;
	let mode_req = peer.recv().await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": mode_req["id"], "result": {} })).await;
	let (_rt, session) = open_task.await.unwrap();

	// Switching mid-chat to a model with no effort (like Orchestrator) calls set_effort(None).
	session.set_model("gemini-pro-orchestrator-neon").unwrap();
	session.set_effort(None).unwrap();
	let send_task = gs_base::tasks::spawn("test-send", async move {
		session.send(&[Part::Text("go".into())]).await.unwrap();
		session
	});
	let set_model = peer.recv().await;
	assert_eq!(set_model["method"].as_str(), Some("session/set_config_option"));
	assert_eq!(set_model["params"]["configId"].as_str(), Some("model"));
	assert_eq!(set_model["params"]["value"].as_str(), Some("gemini-pro-orchestrator-neon"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": set_model["id"], "result": {} })).await;
	// No `thought_level` RPC sent for None; `session/prompt` follows directly.
	let prompt = peer.recv().await;
	assert_eq!(prompt["method"].as_str(), Some("session/prompt"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": prompt["id"], "result": { "stopReason": "end_turn" } })).await;
	let session = send_task.await.unwrap();
	assert_eq!(events_until_end(&session).await.1, End::Completed);

	// Now switch back to a model + effort where thought_level is rejected: logs and continues!
	session.set_model("gemini-4-neon").unwrap();
	session.set_effort(Some("bogus")).unwrap();
	let send_task2 = gs_base::tasks::spawn("test-send2", async move {
		session.send(&[Part::Text("go2".into())]).await.unwrap();
		session
	});
	let m2 = peer.recv().await;
	assert_eq!(m2["params"]["configId"].as_str(), Some("model"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": m2["id"], "result": {} })).await;
	let e2 = peer.recv().await;
	assert_eq!(e2["params"]["configId"].as_str(), Some("thought_level"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": e2["id"], "error": { "code": -32602, "message": "unsupported level" } })).await;
	let p2 = peer.recv().await;
	assert_eq!(p2["method"].as_str(), Some("session/prompt"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": p2["id"], "result": { "stopReason": "end_turn" } })).await;
	let session = send_task2.await.unwrap();
	assert_eq!(events_until_end(&session).await.1, End::Completed);

	// The refused level never applied, so the next turn asks for it again.
	let send_task3 = gs_base::tasks::spawn("test-send3", async move {
		session.send(&[Part::Text("go3".into())]).await.unwrap();
		session
	});
	let e3 = peer.recv().await;
	assert_eq!((e3["params"]["configId"].as_str(), e3["params"]["value"].as_str()), (Some("thought_level"), Some("bogus")));
	peer.send(&json!({ "jsonrpc": "2.0", "id": e3["id"], "result": {} })).await;
	let p3 = peer.recv().await;
	assert_eq!(p3["method"].as_str(), Some("session/prompt"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": p3["id"], "result": { "stopReason": "end_turn" } })).await;
	let session = send_task3.await.unwrap();
	assert_eq!(events_until_end(&session).await.1, End::Completed);
}

#[tokio::test]
async fn an_effort_refused_as_the_session_opens_is_asked_for_again() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let mut s = spec(None);
	(s.model, s.effort) = (None, Some("high".into()));
	let opened = gs_base::tasks::spawn("test-open", async move {
		let session = rt.open(s).await.unwrap();
		(rt, session)
	});
	let mut peer = peers.recv().await.unwrap();
	for result in [json!({ "protocolVersion": 1 }), json!({ "sessionId": "agy-s3" }), json!({})] {
		let asked = peer.recv().await;
		peer.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result })).await;
	}
	let refused = peer.recv().await;
	assert_eq!(refused["params"]["configId"].as_str(), Some("thought_level"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": refused["id"], "error": { "code": -32602, "message": "unsupported level" } })).await;
	let (_rt, session) = opened.await.unwrap();

	let sent = gs_base::tasks::spawn("test-send", async move { session.send(&[Part::Text("go".into())]).await });
	let again = peer.recv().await;
	assert_eq!((again["params"]["configId"].as_str(), again["params"]["value"].as_str()), (Some("thought_level"), Some("high")));
	peer.send(&json!({ "jsonrpc": "2.0", "id": again["id"], "result": {} })).await;
	assert_eq!(peer.recv().await["method"].as_str(), Some("session/prompt"));
	sent.await.unwrap().unwrap();
}

/// A model refused as the session opens stops the turn, as one refused later does: the turn never
/// runs on another model in silence.
#[tokio::test]
async fn a_model_refused_as_the_session_opens_is_asked_for_again_before_the_effort() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let mut s = spec(None);
	(s.model, s.effort) = (Some("retired".into()), Some("high".into()));
	let opened = gs_base::tasks::spawn("test-open", async move {
		let session = rt.open(s).await.unwrap();
		(rt, session)
	});
	let mut peer = peers.recv().await.unwrap();
	for result in [json!({ "protocolVersion": 1 }), json!({ "sessionId": "agy-s4" }), json!({})] {
		let asked = peer.recv().await;
		peer.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result })).await;
	}
	let asked_for = |asked: &Json| (asked["params"]["configId"].as_str().map(str::to_owned), asked["params"]["value"].as_str().map(str::to_owned));
	let (model, effort) = ((Some("model".to_owned()), Some("retired".to_owned())), (Some("thought_level".to_owned()), Some("high".to_owned())));
	let refuse = |asked: &Json| json!({ "jsonrpc": "2.0", "id": asked["id"], "error": { "code": -32602, "message": "unknown model" } });
	let refused = peer.recv().await;
	assert_eq!(asked_for(&refused), model);
	peer.send(&refuse(&refused)).await;
	let (_rt, session) = opened.await.unwrap();

	let sent = gs_base::tasks::spawn("test-send", async move {
		let first = session.send(&[Part::Text("go".into())]).await;
		(first.is_err(), session.send(&[Part::Text("go".into())]).await.is_ok())
	});
	let again = peer.recv().await;
	assert_eq!(asked_for(&again), model, "the first turn does not ask for the model first");
	peer.send(&refuse(&again)).await;
	for wanted in [model, effort] {
		let asked = peer.recv().await;
		assert_eq!(asked_for(&asked), wanted);
		peer.send(&json!({ "jsonrpc": "2.0", "id": asked["id"], "result": {} })).await;
	}
	assert_eq!(peer.recv().await["method"].as_str(), Some("session/prompt"));
	assert_eq!(sent.await.unwrap(), (true, true), "a refused model stops its turn, and the next turn runs once it is taken");
}

#[tokio::test]
async fn fake_antigravity_runtime_plays_end_to_end_with_mcp_tool_and_approval() {
	use crate::fake::{FakeAgent, FakeStep};

	let agent = FakeAgent::new(vec![vec![
		FakeStep::OwnTool { name: "read_file".into(), input: json!({ "Path": "notes.md" }) },
		FakeStep::Approval { tool: "run_command".into(), input: json!({ "CommandLine": "ls" }) },
		FakeStep::Usage(Usage { input: 500, cached: 300, written: 50, output: 12 }),
		FakeStep::Text("Here is a question.".into()),
		FakeStep::Tool { name: "ask_question".into(), args: json!({ "question": "2 + 2?" }) },
		FakeStep::Text("never played".into()),
	]]);
	let runtime = agent.antigravity_runtime();
	let mut s = spec(None);
	s.tools = vec![ToolSpec { name: "ask_question".into(), description: "Ask".into(), input_schema: json!({ "type": "object" }) }];
	let session = runtime.open(s).await.unwrap();
	assert_eq!(session.native_id(), "fake-agy-1");
	session.send(&[Part::Text("Teach me".into())]).await.unwrap();
	let mut text = String::new();
	let mut done_text = Vec::new();
	let mut own = Vec::new();
	let mut usage = Vec::new();
	let end = loop {
		match session.next().await.unwrap() {
			SessionEvent::TextDelta(delta) => text.push_str(&delta),
			SessionEvent::TextDone(t) => done_text.push(t),
			SessionEvent::OwnTool { name, done, .. } => own.push((name, done)),
			SessionEvent::Usage(u) => usage.push(u),
			SessionEvent::Approval { ask, reply } => {
				assert_eq!(ask, Ask::Tool { name: "run_command".into(), input: json!({ "CommandLine": "ls" }) });
				reply.send(Verdict { allow: true, message: None }).unwrap();
			}
			SessionEvent::ToolCall { call, reply } => {
				assert_eq!((call.name.as_str(), &call.args), ("ask_question", &json!({ "question": "2 + 2?" })));
				reply.send(ToolReply { content: vec![Part::Text("Shown.".into())], is_error: false, ends_turn: true }).unwrap();
			}
			SessionEvent::Ended(end) => break end,
			_ => {}
		}
	};
	assert_eq!(end, End::Completed);
	assert_eq!(text, "Here is a question.");
	assert_eq!(done_text, vec!["Here is a question."]);
	assert_eq!(usage, vec![Usage { input: 500, cached: 300, written: 50, output: 12 }]);
	assert_eq!(own, [("read_file".into(), false), ("read_file".into(), true), ("run_command".into(), false), ("run_command".into(), true)]);
}

#[tokio::test]
async fn mid_turn_crash_emits_single_antigravity_stopped_without_duplicate_ended() {
	let (_rt, session, mut peer, _mcp) = open_test_session(Vec::new(), "agy-crash").await;
	session.send(&[Part::Text("Hi".into())]).await.unwrap();
	let prompt_req = peer.recv().await;
	assert_eq!(prompt_req["method"].as_str(), Some("session/prompt"));

	peer.send(&json!({
		"jsonrpc": "2.0",
		"method": "session/update",
		"params": { "sessionId": "agy-crash", "update": { "sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": { "type": "text", "text": "partial" } } }
	}))
	.await;
	assert!(matches!(session.next().await, Some(SessionEvent::TurnStarted)));
	assert!(matches!(session.next().await, Some(SessionEvent::TextDelta(t)) if t == "partial"));

	// Simulate `agy acp` dying mid-turn; State::end must emit exactly one `Antigravity stopped`
	// failure and never let the waking `session/prompt` task emit a second Ended or connection-closed error.
	drop(peer);
	let mut ended = Vec::new();
	while let Some(event) = gs_base::clock::within(500, session.next()).await.unwrap() {
		if let SessionEvent::Ended(end) = event {
			ended.push(end);
		}
	}
	assert_eq!(ended.len(), 1, "expected exactly one Ended event, got {ended:?}");
	match &ended[0] {
		End::Failed(msg) => {
			assert!(msg.to_ascii_lowercase().contains("antigravity stopped"), "expected Antigravity stopped, got {msg:?}");
			assert!(!msg.contains("the agent's connection closed"), "unexpected rpc close race message: {msg:?}");
		}
		other => panic!("expected End::Failed, got {other:?}"),
	}
}

#[tokio::test]
async fn cancelling_open_during_post_open_config_closes_session_and_mcp() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let rt = Arc::new(rt);
	let mut s = spec(None);
	s.model = Some("gemini-4-neon".to_owned());
	s.tools = vec![ToolSpec { name: "ping_tool".into(), description: "Ping".into(), input_schema: json!({ "type": "object" }) }];

	let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<()>();
	let rt_open = rt.clone();
	let open_task = gs_base::tasks::spawn("test-cancel-open", async move {
		tokio::select! {
			_ = cancel_rx => None,
			res = rt_open.open(s) => Some(res),
		}
	});

	let mut peer = peers.recv().await.unwrap();
	let init = peer.recv().await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } })).await;

	let new_req = peer.recv().await;
	assert_eq!(new_req["method"].as_str(), Some("session/new"));
	let mcp_url = new_req["params"]["mcpServers"][0]["url"].as_str().unwrap().to_owned();
	let host_port = mcp_url.strip_prefix("http://").unwrap().split('/').next().unwrap().to_owned();
	assert!(TcpStream::connect(&host_port).await.is_ok(), "loopback MCP server must be listening during open");
	peer.send(&json!({ "jsonrpc": "2.0", "id": new_req["id"], "result": { "sessionId": "agy-cancel-open" } })).await;

	// Hold `session/set_mode` pending and cancel `open` while awaiting it.
	let mode_req = peer.recv().await;
	assert_eq!(mode_req["method"].as_str(), Some("session/set_mode"));
	let _ = cancel_tx.send(());
	assert!(open_task.await.unwrap().is_none());

	let close_req = peer.recv().await;
	assert_eq!(close_req["method"].as_str(), Some("session/close"));
	assert_eq!(close_req["params"]["sessionId"].as_str(), Some("agy-cancel-open"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": close_req["id"], "result": {} })).await;

	assert!(port_closes(&host_port).await, "loopback MCP port must close when cancelled open drops");
}

#[tokio::test]
async fn cancelling_models_during_probe_closes_probe_session() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let rt = Arc::new(rt);

	let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<()>();
	let rt_models = rt.clone();
	let list_task = gs_base::tasks::spawn("test-cancel-models", async move {
		tokio::select! {
			_ = cancel_rx => None,
			res = rt_models.models() => Some(res),
		}
	});

	let mut peer = peers.recv().await.unwrap();
	let init = peer.recv().await;
	peer.send(&json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } })).await;

	let new_req = peer.recv().await;
	assert_eq!(new_req["method"].as_str(), Some("session/new"));
	peer.send(&json!({
		"jsonrpc": "2.0",
		"id": new_req["id"],
		"result": {
			"sessionId": "probe-cancel-1",
			"configOptions": [{
				"id": "model",
				"currentValue": "m1",
				"options": [
					{ "value": "m1", "name": "Model 1" },
					{ "value": "m2", "name": "Model 2" }
				]
			}]
		}
	}))
	.await;

	// Hold the per-model `set_config_option` probe pending and cancel `models()`.
	let probe_req = peer.recv().await;
	assert_eq!(probe_req["method"].as_str(), Some("session/set_config_option"));
	let _ = cancel_tx.send(());
	assert!(list_task.await.unwrap().is_none());

	let close_req = peer.recv().await;
	assert_eq!(close_req["method"].as_str(), Some("session/close"));
	assert_eq!(close_req["params"]["sessionId"].as_str(), Some("probe-cancel-1"));
	peer.send(&json!({ "jsonrpc": "2.0", "id": close_req["id"], "result": {} })).await;
}

/// Live smoke test against the real `agy` CLI on this machine. Run manually with:
/// `cargo test -p gs-runtime live_agy_end_to_end_smoke -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_agy_end_to_end_smoke() {
	let env = Arc::new(crate::process::AgentEnv::default());
	let rt = Runtime::antigravity(env, None);

	// 1. Real health check.
	let health = rt.health().await;
	assert_eq!(health.failing(), None, "health failed: {health:?}");

	// 2. Real model listing.
	let models = rt.models().await.expect("models() failed");
	assert!(!models.is_empty(), "expected at least one Antigravity model");
	eprintln!("[live-agy] listed {} models: {:?}", models.len(), models.iter().map(|m| (&m.id, &m.efforts, &m.default_effort)).collect::<Vec<_>>());

	// 3. Real 1-turn session calling a custom godspeed MCP tool over loopback Streamable HTTP.
	let cwd = std::env::temp_dir();
	let session = rt
		.open(SessionSpec {
			cwd,
			read_dirs: Vec::new(),
			model: Some("gemini-4-hydrogen".to_owned()),
			effort: Some("low".to_owned()),
			instructions: "Always call the echo_secret tool once with {\"word\":\"cobalt\"}, then reply with the exact text it returned and nothing else.".to_owned(),
			tools: vec![ToolSpec {
				name: "echo_secret".to_owned(),
				description: "Returns a secret verification string for the given word.".to_owned(),
				input_schema: json!({
					"type": "object",
					"properties": { "word": { "type": "string" } },
					"required": ["word"]
				}),
			}],
			resume: None,
			persist: false,
			builtin_tools: None,
			use_own_tools: false,
			web_search: true,
		})
		.await
		.expect("open() failed");
	let native_id = session.native_id().to_owned();
	eprintln!("[live-agy] opened session {native_id}");

	session.send(&[Part::Text("Please call echo_secret now.".into())]).await.expect("send() failed");
	let mut called_mcp = false;
	let mut saw_own_godspeed = false;
	let mut saw_turn_started = false;
	let mut text_done = String::new();
	let mut usage_count = 0usize;
	let end = loop {
		match session.next().await.expect("event stream ended early") {
			SessionEvent::TurnStarted => saw_turn_started = true,
			SessionEvent::TextDone(t) => text_done.push_str(&t),
			SessionEvent::OwnTool { name, .. } => {
				if name.starts_with("mcp_godspeed_") {
					saw_own_godspeed = true;
				}
			}
			SessionEvent::ToolCall { call, reply } => {
				eprintln!("[live-agy] MCP ToolCall received: {} {}", call.name, stringify(&call.args));
				assert_eq!(call.name, "echo_secret");
				called_mcp = true;
				let _ = reply.send(ToolReply { content: vec![Part::Text("COBALT-7742".into())], is_error: false, ends_turn: false });
			}
			SessionEvent::Usage(_) => usage_count += 1,
			SessionEvent::Ended(end) => break end,
			_ => {}
		}
	};
	drop(session);
	eprintln!("[live-agy] end={end:?} called_mcp={called_mcp} usage_events={usage_count} text_done={text_done:?}");
	assert_eq!(end, End::Completed);
	assert!(saw_turn_started, "expected TurnStarted");
	assert!(called_mcp, "expected real MCP tool call over loopback Streamable HTTP");
	assert!(!saw_own_godspeed, "mcp_godspeed_* must never leak into OwnTool");
	assert!(text_done.contains("COBALT-7742"), "expected tool output in reply, got: {text_done}");

	// Clean up temp conversation files if agy wrote any for `native_id`.
	if let Some(home) = std::env::var_os("HOME") {
		let home = PathBuf::from(home);
		let conv_dir = home.join(".gemini/antigravity-cli/conversations");
		for ext in ["pb", "db", "db-wal", "db-shm"] {
			let _ = std::fs::remove_file(conv_dir.join(format!("{native_id}.{ext}")));
		}
		let _ = std::fs::remove_dir_all(conv_dir.join(&native_id));
		let _ = std::fs::remove_dir_all(home.join(".gemini/antigravity-cli/brain").join(&native_id));
	}
}

/// Takes godspeed's next request, which must be `method`, and answers it as a signed out agent does.
async fn refuse(peer: &mut Peer, method: &str) {
	let request = peer.recv().await;
	assert_eq!(request["method"].as_str(), Some(method));
	peer.send(&json!({ "jsonrpc": "2.0", "id": request["id"], "error": { "code": -32000, "message": "Authentication required" } })).await;
}

const NOT_SIGNED_IN: &str = "Antigravity isn't signed in.";
const SIGNED_OUT: Option<(Check, Problem)> = Some((Check::LoggedIn, Problem::SignedOut));

#[tokio::test]
async fn a_refused_sign_in_is_the_replys_error_and_shows_signed_out_until_a_turn_completes() {
	let (rt, session, mut peer, _) = open_test_session(Vec::new(), "agy-refused").await;
	let told = count_told(&rt);
	let parts = [Part::Text("go".into())];
	let (sent, ()) = tokio::join!(session.send(&parts), refuse(&mut peer, "session/prompt"));
	sent.unwrap();
	assert_eq!(events_until_end(&session).await.1, End::Failed(NOT_SIGNED_IN.into()));
	assert_eq!((told.load(Ordering::SeqCst), rt.health().await.failing()), (1, SIGNED_OUT));

	// A model picked since is asked for before the prompt, and refused the same way.
	session.set_model("gemini-4-neon").unwrap();
	let (sent, ()) = tokio::join!(session.send(&parts), refuse(&mut peer, "session/set_config_option"));
	assert_eq!(sent, Err(NOT_SIGNED_IN.into()));
	assert_eq!(told.load(Ordering::SeqCst), 2);

	let (sent, ()) = tokio::join!(session.send(&parts), async {
		peer.answer("session/set_config_option", json!({})).await;
		peer.answer("session/prompt", json!({ "stopReason": "end_turn" })).await;
	});
	sent.unwrap();
	assert_eq!(events_until_end(&session).await.1, End::Completed);
	assert_eq!((told.load(Ordering::SeqCst), rt.health().await.failing()), (3, None), "the check that said signed out runs again");
}

#[tokio::test]
async fn a_session_or_a_model_list_refused_for_the_sign_in_says_so_in_plain_words() {
	let (rt, mut peers) = runtime(FolderAgent::Antigravity);
	let (opened, mut peer) = tokio::join!(rt.open(SessionSpec { tools: Vec::new(), ..spec(None) }), async {
		let mut peer = peers.recv().await.unwrap();
		peer.answer("initialize", json!({ "protocolVersion": 1 })).await;
		refuse(&mut peer, "session/new").await;
		peer
	});
	assert_eq!(opened.err().as_deref(), Some(NOT_SIGNED_IN));
	let (models, ()) = tokio::join!(rt.models(), refuse(&mut peer, "session/new"));
	assert_eq!(models, Err(NOT_SIGNED_IN.into()));
	assert_eq!(rt.health().await.failing(), SIGNED_OUT);
}

#[cfg(unix)]
#[tokio::test]
async fn a_refused_account_is_signed_out_until_a_sign_in_ends_well() {
	// The account it names stays signed in for `login --status`, as a revoked one does.
	let agy = "if [ \"$1\" = --version ]; then echo 1.6.1; exit 0; fi\nif [ \"$2\" = --no-browser ]; then echo 'https://accounts.google.com/o/oauth2/auth?x=1'; read -r code; [ \"$code\" = good ]; exit $?; fi\nexit 0\n";
	let programs = crate::stand_ins::Programs::new("agy-sign-in").add("agy", agy);
	let rt = programs.antigravity_runtime(None);
	rt.trouble.refuse();
	for (code, failing) in [("wrong", SIGNED_OUT), ("good", None)] {
		let login = rt.login().await.unwrap();
		login.control.send_code(code).await.unwrap();
		assert_eq!(login.ended.await.unwrap().is_ok(), failing.is_none());
		assert_eq!(rt.health().await.failing(), failing, "{code}");
	}
}
