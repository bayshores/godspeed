//! Scripted turns played over `agy acp`'s JSON-RPC 2.0 + Streamable HTTP MCP server.

use std::collections::{HashMap, VecDeque};

use gs_base::clock;
use gs_json::{Json, json, stringify};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf};
use tokio::net::TcpStream;

use super::{FakeAgent, FakeStep, write_line};
use crate::antigravity::wire;
use crate::jsonrpc::UNKNOWN_METHOD;

/// Brief settle window after a godspeed MCP tool completes so `session/cancel` for an ending tool
/// arrives before the fake continues to later steps.
const SETTLE_MS: i64 = 100;

struct McpEndpoint {
	host_port: String,
	auth: String,
}

struct Turn {
	prompt_id: Json,
	steps: VecDeque<FakeStep>,
	waiting_approval: Option<(Json, String, String, Json)>,
	settling: bool,
	cum_input: u64,
	cum_cached: u64,
	cum_written: u64,
	cum_output: u64,
}

#[derive(Default)]
struct FakeSession {
	key: Option<String>,
	mcp: Option<McpEndpoint>,
	turn: Option<Turn>,
}

struct Player {
	agent: FakeAgent,
	out: WriteHalf<DuplexStream>,
	sessions: HashMap<String, FakeSession>,
	next_id: u64,
}

pub(super) async fn play(agent: FakeAgent, pipe: DuplexStream) {
	let (reader, writer) = tokio::io::split(pipe);
	let mut player = Player { agent, out: writer, sessions: HashMap::new(), next_id: 1 };
	let mut lines = BufReader::new(reader).lines();
	loop {
		let line = if player.settling() {
			let Some(line) = clock::within(SETTLE_MS, lines.next_line()).await else {
				if player.settled().await.is_err() {
					return;
				}
				continue;
			};
			line
		} else {
			lines.next_line().await
		};
		let Ok(Some(line)) = line else { return };
		let Ok(message) = gs_json::parse(&line) else { continue };
		player.agent.script.lock().sent.push(message.clone());
		if player.take(&message).await.is_err() {
			return;
		}
	}
}

fn parse_mcp_endpoint(params: &Json) -> Option<McpEndpoint> {
	let server = params["mcpServers"].items().first()?;
	let url = server["url"].as_str()?;
	let rest = url.strip_prefix("http://")?;
	let host_port = rest.split('/').next()?.to_owned();
	let auth = server["headers"]
		.items()
		.iter()
		.find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("authorization")))
		.and_then(|h| h["value"].as_str())
		.unwrap_or_default()
		.to_owned();
	Some(McpEndpoint { host_port, auth })
}

async fn post_mcp(endpoint: &McpEndpoint, body: &Json) -> Option<Json> {
	let mut stream = TcpStream::connect(&endpoint.host_port).await.ok()?;
	let payload = stringify(body);
	let req = format!(
		"POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
		endpoint.host_port,
		endpoint.auth,
		payload.len(),
		payload
	);
	stream.write_all(req.as_bytes()).await.ok()?;
	stream.flush().await.ok()?;
	let mut raw = Vec::new();
	let _ = stream.read_to_end(&mut raw).await;
	let text = String::from_utf8_lossy(&raw);
	let (_, body_text) = text.split_once("\r\n\r\n")?;
	gs_json::parse(body_text.trim()).ok()
}

impl Player {
	async fn respond(&mut self, id: &Json, result: Json) -> std::io::Result<()> {
		write_line(&mut self.out, &json!({ "jsonrpc": "2.0", "id": id, "result": result })).await
	}

	async fn update(&mut self, session: &str, update: Json) -> std::io::Result<()> {
		write_line(&mut self.out, &json!({ "jsonrpc": "2.0", "method": wire::SESSION_UPDATE, "params": { "sessionId": session, "update": update } })).await
	}

	fn fresh_id(&mut self) -> u64 {
		let id = self.next_id;
		self.next_id += 1;
		id
	}

	fn settling(&self) -> bool {
		self.sessions.values().any(|s| s.turn.as_ref().is_some_and(|t| t.settling))
	}

	async fn settled(&mut self) -> std::io::Result<()> {
		let ids: Vec<String> = self
			.sessions
			.iter()
			.filter(|(_, s)| s.turn.as_ref().is_some_and(|t| t.settling))
			.map(|(id, _)| id.clone())
			.collect();
		for id in ids {
			if let Some(turn) = self.sessions.get_mut(&id).and_then(|s| s.turn.as_mut()) {
				turn.settling = false;
			}
			self.advance(&id).await?;
		}
		Ok(())
	}

	async fn take(&mut self, message: &Json) -> std::io::Result<()> {
		let params = &message["params"];
		let Some(method) = message["method"].as_str() else {
			return self.answered(&message["id"], &message["result"]).await;
		};
		let id = &message["id"];
		let session_id = params["sessionId"].str_or_empty().to_owned();
		match method {
			wire::INITIALIZE => self.respond(id, json!({ "protocolVersion": 1, "agentCapabilities": {} })).await,
			wire::SESSION_NEW | wire::SESSION_RESUME => {
				let sid = if method == wire::SESSION_NEW { format!("fake-agy-{}", self.fresh_id()) } else { session_id };
				let instructions = params["_meta"]["antigravity"]["systemPrompt"]["append"].str_or_empty();
				let key = self.agent.key_for(instructions);
				let mcp = parse_mcp_endpoint(params);
				let entry = self.sessions.entry(sid.clone()).or_default();
				entry.key = key;
				entry.mcp = mcp;
				self.respond(
					id,
					json!({
						"sessionId": sid,
						"configOptions": [
							{
								"id": "model",
								"currentValue": "gemini-4-neon",
								"options": [
									{ "value": "gemini-4-neon", "name": "Gemini Neon" },
									{ "value": "gemini-pro-orchestrator-neon", "name": "Orchestrator (Neon)" }
								]
							},
							{
								"id": "thought_level",
								"currentValue": "high",
								"options": [
									{ "value": "low", "name": "Low" },
									{ "value": "medium", "name": "Medium" },
									{ "value": "high", "name": "High" },
									{ "value": "xhigh", "name": "Extra" }
								]
							}
						]
					}),
				)
				.await
			}
			wire::SET_CONFIG_OPTION => {
				let config_id = params["configId"].str_or_empty();
				let value = params["value"].str_or_empty();
				if config_id == "model" && value == "gemini-pro-orchestrator-neon" {
					self.respond(id, json!({ "configOptions": [{ "id": "model", "currentValue": value }] })).await
				} else {
					self.respond(
						id,
						json!({
							"configOptions": [
								{ "id": "model", "currentValue": value },
								{
									"id": "thought_level",
									"currentValue": "high",
									"options": [
										{ "value": "low", "name": "Low" },
										{ "value": "medium", "name": "Medium" },
										{ "value": "high", "name": "High" },
										{ "value": "xhigh", "name": "Extra" }
									]
								}
							]
						}),
					)
					.await
				}
			}
			wire::SET_MODE => self.respond(id, json!({})).await,
			wire::SESSION_CLOSE => {
				self.sessions.remove(&session_id);
				self.respond(id, json!({})).await
			}
			wire::SESSION_PROMPT => {
				let key = self.sessions.get(&session_id).and_then(|s| s.key.clone());
				let steps = self.agent.next_turn(key.as_deref());
				self.sessions.entry(session_id.clone()).or_default().turn = Some(Turn {
					prompt_id: id.clone(),
					steps: steps.into(),
					waiting_approval: None,
					settling: false,
					cum_input: 0,
					cum_cached: 0,
					cum_written: 0,
					cum_output: 0,
				});
				self.advance(&session_id).await
			}
			wire::SESSION_CANCEL if self.agent.ignores_stop() => Ok(()),
			wire::SESSION_CANCEL => self.finish(&session_id, "cancelled").await,
			_ if message.get("id").is_some() => {
				write_line(&mut self.out, &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": UNKNOWN_METHOD, "message": "not handled" } })).await
			}
			_ => Ok(()),
		}
	}

	async fn answered(&mut self, request_id: &Json, result: &Json) -> std::io::Result<()> {
		let waiting = self
			.sessions
			.iter()
			.find(|(_, s)| s.turn.as_ref().is_some_and(|t| matches!(&t.waiting_approval, Some((id, _, _, _)) if id == request_id)))
			.map(|(sid, _)| sid.clone());
		let Some(sid) = waiting else { return Ok(()) };
		let Some((_, call_id, name, input)) = self.sessions.get_mut(&sid).and_then(|s| s.turn.as_mut()).and_then(|t| t.waiting_approval.take()) else {
			return Ok(());
		};
		let allowed = result["outcome"]["optionId"].as_str() == Some("allow");
		let status = if allowed { "completed" } else { "failed" };
		self.update(&sid, json!({ "sessionUpdate": "tool_call_update", "toolCallId": call_id, "name": name, "args": input, "status": status }))
			.await?;
		self.advance(&sid).await
	}

	async fn advance(&mut self, sid: &str) -> std::io::Result<()> {
		loop {
			let Some(step) = self.sessions.get_mut(sid).and_then(|s| s.turn.as_mut()).and_then(|t| t.steps.pop_front()) else {
				return self.finish(sid, "end_turn").await;
			};
			let n = self.fresh_id();
			match step {
				FakeStep::Text(text) => {
					let msg_id = format!("step-{n}");
					for word in text.split_inclusive(' ') {
						self.update(
							sid,
							json!({ "sessionUpdate": "agent_message_chunk", "messageId": msg_id, "content": { "type": "text", "text": word } }),
						)
						.await?;
					}
				}
				FakeStep::OwnTool { name, input } => {
					let call_id = format!("call_{n}");
					self.update(sid, json!({ "sessionUpdate": "tool_call", "toolCallId": call_id, "name": name, "args": input, "status": "in_progress" }))
						.await?;
					self.update(sid, json!({ "sessionUpdate": "tool_call_update", "toolCallId": call_id, "name": name, "args": input, "status": "completed" }))
						.await?;
				}
				FakeStep::Tool { name, args } => return self.play_tool(sid, n, name, args).await,
				FakeStep::Calls(calls) => {
					if let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.as_mut()) {
						for (name, args) in calls.into_iter().rev() {
							turn.steps.push_front(FakeStep::Tool { name, args });
						}
					}
				}
				FakeStep::Approval { tool, input } => return self.play_approval(sid, n, tool, input).await,
				FakeStep::Usage(usage) => self.play_usage(sid, usage).await?,
				FakeStep::Silence => return Ok(()),
				FakeStep::Hold(go_on) => go_on.notified().await,
				FakeStep::Quit => return Err(std::io::ErrorKind::BrokenPipe.into()),
				FakeStep::Fail(why) => {
					let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.take()) else { return Ok(()) };
					return write_line(&mut self.out, &json!({ "jsonrpc": "2.0", "id": turn.prompt_id, "error": { "code": -32001, "message": why } })).await;
				}
			}
		}
	}

	async fn play_tool(&mut self, sid: &str, n: u64, name: String, args: Json) -> std::io::Result<()> {
		let call_id = format!("call_{n}");
		let prefixed = format!("{}{name}", wire::TOOL_PREFIX);
		self.update(sid, json!({ "sessionUpdate": "tool_call", "toolCallId": call_id, "name": prefixed, "args": args, "status": "in_progress" }))
			.await?;
		if let Some(endpoint) = self.sessions.get(sid).and_then(|s| s.mcp.as_ref()) {
			let _ = post_mcp(
				endpoint,
				&json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": name, "arguments": args } }),
			)
			.await;
		}
		self.update(sid, json!({ "sessionUpdate": "tool_call_update", "toolCallId": call_id, "name": prefixed, "args": args, "status": "completed" }))
			.await?;
		if let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.as_mut()) {
			turn.settling = true;
		}
		Ok(())
	}

	async fn play_approval(&mut self, sid: &str, n: u64, tool: String, input: Json) -> std::io::Result<()> {
		let req_id = json!(format!("perm-{n}"));
		let call_id = format!("call_{n}");
		self.update(sid, json!({ "sessionUpdate": "tool_call", "toolCallId": call_id, "name": tool, "args": input, "status": "pending" }))
			.await?;
		write_line(
			&mut self.out,
			&json!({
				"jsonrpc": "2.0",
				"id": req_id,
				"method": wire::REQUEST_PERMISSION,
				"params": {
					"sessionId": sid,
					"toolCall": { "toolCallId": call_id, "name": tool, "args": input },
					"options": [
						{ "optionId": "allow", "name": "Allow", "kind": "allow_once" },
						{ "optionId": "deny", "name": "Deny", "kind": "reject_once" }
					]
				}
			}),
		)
		.await?;
		if let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.as_mut()) {
			turn.waiting_approval = Some((req_id, call_id, tool, input));
		}
		Ok(())
	}

	async fn play_usage(&mut self, sid: &str, usage: crate::event::Usage) -> std::io::Result<()> {
		let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.as_mut()) else { return Ok(()) };
		let uncached = usage.input.saturating_sub(usage.cached).saturating_sub(usage.written);
		turn.cum_input += uncached;
		turn.cum_cached += usage.cached;
		turn.cum_written += usage.written;
		turn.cum_output += usage.output;
		let turn_usage = json!({
			"inputTokens": turn.cum_input,
			"cachedReadTokens": turn.cum_cached,
			"cachedWriteTokens": turn.cum_written,
			"outputTokens": turn.cum_output,
			"totalTokens": turn.cum_input + turn.cum_cached + turn.cum_written + turn.cum_output,
		});
		self.update(sid, json!({ "sessionUpdate": "usage_update", "_meta": { "antigravity": { "turnUsage": turn_usage } } }))
			.await
	}

	async fn finish(&mut self, sid: &str, stop_reason: &str) -> std::io::Result<()> {
		let Some(turn) = self.sessions.get_mut(sid).and_then(|s| s.turn.take()) else { return Ok(()) };
		self.respond(&turn.prompt_id, json!({ "stopReason": stop_reason })).await
	}
}
