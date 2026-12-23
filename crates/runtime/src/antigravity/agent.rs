//! One `agy acp` process and its sessions: each godspeed session is one ACP session backed by its
//! own loopback Streamable HTTP MCP server for godspeed's teaching tools.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gs_base::config::VERSION;
use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::Json;
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};

use super::mcp_http::McpHttpServer;
use super::wire::{self, CumulativeUsage, ToolProgress, Update};
use crate::event::{Ask, End, Part, SessionEvent, ToolCall, ToolReply, Usage, Verdict};
use crate::jsonrpc::{CancelledOpens, Incoming, Rpc, RpcAsk, Taken, UNKNOWN_METHOD, finish_request};
use crate::models::Model;
use crate::pipes::{self, Reader, Started};
use crate::session::{Session, SessionSpec, Trouble};

const LABEL: &str = "antigravity acp";

pub(crate) struct AgyConnection(Arc<State>, Reader);

struct State {
	rpc: Rpc,
	sessions: Mutex<HashMap<String, Arc<AgySession>>>,
	cancelled_opens: CancelledOpens,
	trouble: Trouble,
}

/// One open ACP session: where its events go, its loopback MCP server, and its active turn state.
struct AgySession {
	events: mpsc::UnboundedSender<SessionEvent>,
	turn: Mutex<Turn>,
	/// Pending model picked since the last turn started, applied before the next `session/prompt`.
	model: Mutex<Option<String>>,
	/// Effort to ask for as the next turn starts: one picked since the last turn, or one the agent
	/// refused (`Some(None)` clears effort without error).
	effort: Mutex<Option<Option<String>>>,
	/// Loopback Streamable HTTP MCP server kept alive for the lifetime of this session.
	mcp: Mutex<Option<McpHttpServer>>,
	/// True once `State::end` or `AgySessionLink::close` ended this session so a waking
	/// `session/prompt` task never emits a duplicate `Ended` after the crash error.
	stopped: AtomicBool,
}

#[derive(Default)]
struct Turn {
	/// True between a prompt and its answer. What the agent sends outside a turn, such as its
	/// context usage as the session opens, is no part of a reply.
	running: bool,
	/// True once `SessionEvent::TurnStarted` has been emitted lazily for the current turn.
	started: bool,
	/// Buffered text of the active message block, flushed via `SessionEvent::TextDone`.
	text_buf: String,
	/// `messageId` of the active text block so a new message id flushes the previous block.
	text_message_id: Option<String>,
	/// Unprefixed godspeed tool names whose reply returned `ends_turn: true`.
	ending: Vec<String>,
	/// True once an ending tool completed and `session/cancel` was sent; drops late chunks and
	/// maps `stopReason: "cancelled"` to `End::Completed`.
	ended_by_tool: bool,
	/// Maps ACP `toolCallId` -> unprefixed godspeed tool name for `mcp_godspeed_*` calls.
	godspeed_calls: HashMap<String, String>,
	/// Maps ACP `toolCallId` -> `(name, input)` for non-godspeed tools already announced as started.
	started_tools: HashMap<String, (String, Json)>,
	/// Cumulative `turnUsage` last seen in this turn so `Usage` events carry per-step deltas.
	last_usage: CumulativeUsage,
}

impl AgySession {
	fn emit(&self, event: SessionEvent) {
		let _ = self.events.send(event);
	}

	fn ensure_started(&self, turn: &mut Turn) {
		if !turn.started {
			turn.started = true;
			self.emit(SessionEvent::TurnStarted);
		}
	}

	/// Hands a godspeed tool the agent called to the app and waits for the answer.
	async fn call_tool(&self, call: ToolCall) -> ToolReply {
		let tool_name = call.name.clone();
		let (reply_tx, reply_rx) = oneshot::channel();
		{
			let mut turn = self.turn.lock();
			// A call that comes after its turn ended would run in the next one.
			if !turn.running {
				return ToolReply::dropped();
			}
			self.ensure_started(&mut turn);
			self.flush_text(&mut turn);
			self.emit(SessionEvent::ToolCall { call, reply: reply_tx });
		}
		let reply = reply_rx.await.unwrap_or_else(|_| ToolReply::dropped());
		// Key `turn.ending` by the unprefixed godspeed tool name BEFORE the MCP
		// HTTP response goes back so `tool_call_update(completed)` always matches.
		if reply.ends_turn {
			self.turn.lock().ending.push(tool_name);
		}
		reply
	}

	fn flush_text(&self, turn: &mut Turn) {
		if !turn.text_buf.is_empty() {
			let done = std::mem::take(&mut turn.text_buf);
			turn.text_message_id = None;
			if !turn.ended_by_tool {
				self.emit(SessionEvent::TextDone(done));
			}
		}
	}

	fn apply_usage_delta(&self, turn: &mut Turn, cumulative: CumulativeUsage) {
		let d_uncached = cumulative.input.saturating_sub(turn.last_usage.input);
		let d_cached = cumulative.cached.saturating_sub(turn.last_usage.cached);
		let d_written = cumulative.written.saturating_sub(turn.last_usage.written);
		let d_output = cumulative.output.saturating_sub(turn.last_usage.output);
		turn.last_usage.input = turn.last_usage.input.max(cumulative.input);
		turn.last_usage.cached = turn.last_usage.cached.max(cumulative.cached);
		turn.last_usage.written = turn.last_usage.written.max(cumulative.written);
		turn.last_usage.output = turn.last_usage.output.max(cumulative.output);
		let d_input = d_uncached.saturating_add(d_cached).saturating_add(d_written);
		if d_input > 0 || d_output > 0 {
			self.emit(SessionEvent::Usage(Usage { input: d_input, cached: d_cached, written: d_written, output: d_output }));
		}
	}

	fn close_mcp(&self) {
		self.mcp.lock().take();
	}
}

impl AgyConnection {
	pub async fn start(started: Started, trouble: Trouble) -> Result<Arc<AgyConnection>, String> {
		let state = Arc::new(State {
			rpc: Rpc::new_v2(pipes::writer(LABEL, started.writer)),
			sessions: Mutex::new(HashMap::new()),
			cancelled_opens: CancelledOpens::default(),
			trouble,
		});
		let (reading, ending) = (state.clone(), state.clone());
		let reader = pipes::serve(LABEL, started.reader, started.process, move |line| reading.take(&line), move |why| ending.end(why));
		let connection = Arc::new(AgyConnection(state, reader));
		connection.0.rpc.request(wire::INITIALIZE, wire::initialize(VERSION)).await?;
		Ok(connection)
	}

	pub fn alive(&self) -> bool {
		self.1.alive()
	}

	/// Opens a new ACP session or resumes `spec.resume`.
	pub async fn open(self: &Arc<Self>, spec: SessionSpec) -> Result<Session, String> {
		let (events, rx) = mpsc::unbounded_channel();
		let session = Arc::new(AgySession {
			events,
			turn: Mutex::new(Turn::default()),
			model: Mutex::new(None),
			effort: Mutex::new(None),
			mcp: Mutex::new(None),
			stopped: AtomicBool::new(false),
		});

		let mcp_spec = if spec.tools.is_empty() {
			None
		} else {
			let handler_session = Arc::downgrade(&session);
			let server = McpHttpServer::start(
				spec.tools.clone(),
				Arc::new(move |call: ToolCall| {
					let handler_session = handler_session.clone();
					Box::pin(async move {
						let Some(session) = handler_session.upgrade() else {
							return ToolReply::dropped();
						};
						session.call_tool(call).await
					})
				}),
			)
			.await?;
			let spec_json = server.server_spec();
			*session.mcp.lock() = Some(server);
			Some(spec_json)
		};

		let (method, params) = match &spec.resume {
			Some(id) => (wire::SESSION_RESUME, wire::session_resume(id, &spec, mcp_spec)),
			None => (wire::SESSION_NEW, wire::session_new(&spec, mcp_spec)),
		};
		let (request_id, answer) = self.0.rpc.send_request(method, params)?;
		let mut guard = OpenGuard { state: self.0.clone(), request_id, answer, session_id: spec.resume.clone(), armed: true };
		let result = match finish_request(method, &mut guard.answer).await {
			Ok(result) => result,
			Err(err) => {
				guard.armed = false;
				session.close_mcp();
				return Err(self.0.failure(err));
			}
		};
		let id = match wire::session_id(&result).or_else(|| spec.resume.clone()) {
			Some(id) => id,
			None => {
				guard.armed = false;
				session.close_mcp();
				return Err("Antigravity started a session without an id".to_owned());
			}
		};
		self.0.sessions.lock().insert(id.clone(), session);
		guard.armed = false;
		// Construct `Session` before post-open RPCs so a timeout or caller drop still runs
		// `AgySessionLink::close` (freeing the session entry, loopback MCP port, and ACP session).
		let opened = Session::new(id.clone(), rx, crate::session::Link::Antigravity(AgySessionLink { connection: self.clone(), id: id.clone() }));

		if let Err(err) = self.0.rpc.request(wire::SET_MODE, wire::set_mode(&id, "default")).await {
			eprintln!("[{LABEL}] set_mode(default) on {id}: {err}");
		}
		if let Some(model) = spec.model.as_deref()
			&& let Err(err) = self.0.rpc.request(wire::SET_CONFIG_OPTION, wire::set_config_option(&id, "model", model)).await
		{
			eprintln!("[{LABEL}] set model {model} on {id}: {err}");
			// Pending, so the first turn asks again and stops if it is refused, instead of running on
			// another model. An effort is checked against its model, so it waits too.
			if let Some(session) = self.0.sessions.lock().get(&id) {
				*session.model.lock() = Some(model.to_owned());
				*session.effort.lock() = spec.effort.clone().map(Some);
			}
			return Ok(opened);
		}
		if let Some(effort) = spec.effort.as_deref()
			&& let Err(err) = self.0.rpc.request(wire::SET_CONFIG_OPTION, wire::set_config_option(&id, "thought_level", effort)).await
		{
			eprintln!("[{LABEL}] set thought_level {effort} on {id}: {err}");
			// Pending, so the first turn asks for it again.
			if let Some(session) = self.0.sessions.lock().get(&id) {
				*session.effort.lock() = Some(Some(effort.to_owned()));
			}
		}

		Ok(opened)
	}

	/// Queries every base model returned by the learner's account and its exact `thought_level`
	/// options and default effort, then closes the ephemeral probe session cleanly.
	pub async fn models(&self) -> Result<Vec<Model>, String> {
		let cwd = std::env::temp_dir().to_string_lossy().into_owned();
		let (request_id, answer) = self.0.rpc.send_request(wire::SESSION_NEW, wire::model_probe_new(&cwd))?;
		let mut guard = OpenGuard { state: self.0.clone(), request_id, answer, session_id: None, armed: true };
		let opened = match finish_request(wire::SESSION_NEW, &mut guard.answer).await {
			Ok(opened) => opened,
			Err(err) => {
				guard.armed = false;
				return Err(self.0.failure(err));
			}
		};
		let Some(session_id) = wire::session_id(&opened) else {
			guard.armed = false;
			return Err("Antigravity opened a model-list session without an id".to_owned());
		};
		guard.session_id = Some(session_id.clone());
		let base_models = wire::parse_base_models(&opened);
		let mut listed = Vec::with_capacity(base_models.len());
		for (id, name, default) in base_models {
			let (efforts, default_effort) = match self.0.rpc.request(wire::SET_CONFIG_OPTION, wire::set_config_option(&session_id, "model", &id)).await {
				Ok(res) => wire::parse_thought_levels(&res),
				Err(err) => {
					eprintln!("[{LABEL}] probing thought_level for {id}: {err}");
					(Vec::new(), None)
				}
			};
			listed.push(Model { id, name, default, efforts, default_effort });
		}
		guard.armed = false;
		if let Err(err) = self.0.rpc.request(wire::SESSION_CLOSE, wire::session_close(&session_id)).await {
			eprintln!("[{LABEL}] closing model-list session {session_id}: {err}");
		}
		Ok(listed)
	}
}

/// A session's hold on its ACP session.
pub(crate) struct AgySessionLink {
	connection: Arc<AgyConnection>,
	id: String,
}

impl AgySessionLink {
	fn session(&self) -> Result<Arc<AgySession>, String> {
		self.connection
			.0
			.sessions
			.lock()
			.get(&self.id)
			.cloned()
			.ok_or_else(|| "Antigravity stopped; open the session again".to_owned())
	}

	pub async fn send(&self, parts: &[Part]) -> Result<(), String> {
		let session = self.session()?;
		let pending_model = session.model.lock().clone();
		let pending_effort = session.effort.lock().clone();

		// Always apply `model` BEFORE `thought_level` so switching from a model with efforts to one
		// without (or vice versa) validates against the newly selected model.
		if let Some(model) = pending_model.as_deref() {
			self.connection
				.0
				.rpc
				.request(wire::SET_CONFIG_OPTION, wire::set_config_option(&self.id, "model", model))
				.await
				.map_err(|err| self.connection.0.failure(err))?;
			let mut held = session.model.lock();
			if held.as_deref() == Some(model) {
				held.take();
			}
		}
		if let Some(effort_opt) = pending_effort {
			let mut refused = false;
			if let Some(effort) = effort_opt.as_deref()
				&& let Err(err) = self
					.connection
					.0
					.rpc
					.request(wire::SET_CONFIG_OPTION, wire::set_config_option(&self.id, "thought_level", effort))
					.await
			{
				eprintln!("[{LABEL}] thought_level {effort} rejected on {}: {err}", self.id);
				refused = true;
			}
			// A refused effort stays pending, so the next turn asks for it again.
			let mut held = session.effort.lock();
			if !refused && *held == Some(effort_opt) {
				held.take();
			}
		}

		*session.turn.lock() = Turn { running: true, ..Turn::default() };

		// Do NOT emit `TurnStarted` synchronously here: `SessionTurn::wait_first_event` relies on
		// the first event arriving from the agent to detect a hung process or MCP handshake.
		let (_, mut answer) = self.connection.0.rpc.send_request(wire::SESSION_PROMPT, wire::session_prompt(&self.id, parts))?;
		let state = self.connection.0.clone();
		tasks::detach(LABEL, async move {
			let response = finish_request(wire::SESSION_PROMPT, &mut answer).await;
			let mut turn = session.turn.lock();
			if session.stopped.load(Ordering::Acquire) {
				return;
			}
			turn.running = false;
			session.ensure_started(&mut turn);
			session.flush_text(&mut turn);
			let end = match response {
				Ok(result) => {
					if let Some(usage) = wire::prompt_usage(&result) {
						session.apply_usage_delta(&mut turn, usage);
					}
					match wire::stop_reason(&result) {
						"cancelled" if turn.ended_by_tool => End::Completed,
						"cancelled" => End::Interrupted,
						"refusal" => End::Failed("Antigravity refused the request.".to_owned()),
						_ => End::Completed,
					}
				}
				Err(err) if turn.ended_by_tool && err.to_ascii_lowercase().contains("cancel") => End::Completed,
				Err(err) => End::Failed(state.failure(err)),
			};
			if end == End::Completed {
				state.trouble.turn_completed();
			}
			session.emit(SessionEvent::Ended(end));
		});
		Ok(())
	}

	pub fn interrupt(&self) -> Result<(), String> {
		let _ = self.session()?;
		self.connection.0.rpc.notify_with_params(wire::SESSION_CANCEL, wire::session_cancel(&self.id));
		Ok(())
	}

	pub fn set_model(&self, model: &str) -> Result<(), String> {
		*self.session()?.model.lock() = Some(model.to_owned());
		Ok(())
	}

	pub fn set_effort(&self, effort: Option<&str>) -> Result<(), String> {
		*self.session()?.effort.lock() = Some(effort.map(str::to_owned));
		Ok(())
	}

	pub fn close(&self) {
		let Some(session) = self.connection.0.sessions.lock().remove(&self.id) else {
			return;
		};
		session.stopped.store(true, Ordering::Release);
		session.close_mcp();
		self.connection.0.detach_close(self.id.clone());
	}
}

/// Cleans up an ACP `session/new` if cancelled or timed out before a `Session` takes ownership.
struct OpenGuard {
	state: Arc<State>,
	request_id: u64,
	answer: RpcAsk,
	session_id: Option<String>,
	armed: bool,
}

impl Drop for OpenGuard {
	fn drop(&mut self) {
		if !self.armed {
			return;
		}
		if self.session_id.is_none() {
			self.state.cancelled_opens.note(self.request_id);
			if let Some(ans) = self.answer.cancel() {
				self.state.cancelled_opens.take(self.request_id);
				if let Ok(Ok(result)) = ans {
					self.session_id = wire::session_id(&result);
				}
			}
		} else {
			let _ = self.answer.cancel();
		}
		if let Some(id) = self.session_id.take() {
			self.state.detach_close(id);
		}
	}
}

impl State {
	fn session(&self, id: &str) -> Option<Arc<AgySession>> {
		self.sessions.lock().get(id).cloned()
	}

	/// The words for a request that failed with `err`. A refused sign-in is noted on the way, and
	/// its own text, which means nothing to the learner, goes to the log.
	fn failure(&self, err: String) -> String {
		if !wire::is_auth_error(&err) {
			return err;
		}
		eprintln!("[{LABEL}] the sign-in was refused: {err}");
		self.trouble.refuse();
		FolderAgent::Antigravity.not_signed_in()
	}

	fn detach_close(self: &Arc<Self>, id: String) {
		let state = self.clone();
		tasks::detach(LABEL, async move {
			if let Err(err) = state.rpc.request(wire::SESSION_CLOSE, wire::session_close(&id)).await {
				eprintln!("[{LABEL}] closing session {id}: {err}");
			}
		});
	}

	fn take(self: &Arc<Self>, line: &str) {
		match self.rpc.take_line(line) {
			Taken::Handled => {}
			Taken::Incoming(Incoming::Notification { method, params }) => {
				if method == wire::SESSION_UPDATE {
					self.on_update(&params);
				}
			}
			Taken::Incoming(Incoming::Request { id, method, params }) => self.on_request(id, &method, &params),
			Taken::Unmatched { id, result } => {
				if self.cancelled_opens.take(id) {
					if let Ok(result) = result
						&& let Some(session_id) = wire::session_id(&result)
					{
						self.detach_close(session_id);
					}
				} else {
					eprintln!("[jsonrpc] an answer to no request: {id}");
				}
			}
		}
	}

	fn on_update(self: &Arc<Self>, params: &Json) {
		let Some((session_id, update)) = wire::parse_update(params) else { return };
		let Some(session) = self.session(&session_id) else { return };
		let mut cancel_after = false;
		{
			let mut turn = session.turn.lock();
			if !turn.running {
				return;
			}
			// Usage and updates godspeed does not read are no sign that the reply began. Usage is a
			// running total, so what is passed over here comes with the next one.
			if !turn.started && matches!(update, Update::Usage(_) | Update::Other) {
				return;
			}
			session.ensure_started(&mut turn);
			match update {
				Update::TextChunk { message_id, text } => {
					if turn.ended_by_tool {
						return;
					}
					if turn.text_message_id.is_some() && message_id.is_some() && turn.text_message_id != message_id {
						session.flush_text(&mut turn);
					}
					if message_id.is_some() {
						turn.text_message_id = message_id;
					}
					turn.text_buf.push_str(&text);
					session.emit(SessionEvent::TextDelta(text));
				}
				Update::ThoughtChunk => {}
				Update::ToolCall { id, name, args } => {
					session.flush_text(&mut turn);
					if let Some(unprefixed) = wire::unprefix_godspeed_tool(&name) {
						if !id.is_empty() {
							turn.godspeed_calls.insert(id, unprefixed.to_owned());
						}
						return;
					}
					if turn.ended_by_tool || name.is_empty() {
						return;
					}
					let call_id = if id.is_empty() { format!("agy-tool-{}", turn.started_tools.len() + 1) } else { id };
					if !turn.started_tools.contains_key(&call_id) {
						turn.started_tools.insert(call_id.clone(), (name.clone(), args.clone()));
						session.emit(SessionEvent::OwnTool { id: call_id, name, input: args, done: false, output: None, is_error: false });
					}
				}
				Update::ToolProgress(progress) => {
					cancel_after = handle_tool_progress(&session, &mut turn, progress);
				}
				Update::Usage(cumulative) => {
					session.apply_usage_delta(&mut turn, cumulative);
				}
				Update::Other => {}
			}
		}
		if cancel_after {
			self.rpc.notify_with_params(wire::SESSION_CANCEL, wire::session_cancel(&session_id));
		}
	}

	fn on_request(self: &Arc<Self>, id: Json, method: &str, params: &Json) {
		if method != wire::REQUEST_PERMISSION {
			eprintln!("[{LABEL}] a request godspeed does not answer: {method}");
			return self.rpc.respond_error(id, UNKNOWN_METHOD, "godspeed does not handle this request");
		}
		let Some(req) = wire::parse_permission(params) else {
			return self.rpc.respond_error(id, UNKNOWN_METHOD, "malformed permission request");
		};
		// Always auto-approve godspeed's own MCP tools immediately without surfacing an approval card.
		if wire::unprefix_godspeed_tool(&req.tool_name).is_some() {
			self.rpc.respond(id, wire::permission_answer(&req.allow_option_id));
			return;
		}
		let Some(session) = self.session(&req.session_id) else {
			return self.rpc.respond_error(id, UNKNOWN_METHOD, "this session is closed in godspeed");
		};
		{
			let mut turn = session.turn.lock();
			// Nobody is there to answer once its turn is over, and the next turn would show it.
			if !turn.running {
				return self.rpc.respond(id, wire::permission_answer(&req.reject_option_id));
			}
			session.ensure_started(&mut turn);
			session.flush_text(&mut turn);
		}
		let (reply_tx, reply_rx) = oneshot::channel();
		session.emit(SessionEvent::Approval { ask: Ask::Tool { name: req.tool_name, input: req.input }, reply: reply_tx });
		let state = self.clone();
		tasks::detach(LABEL, async move {
			let verdict = reply_rx.await.unwrap_or_else(|_| Verdict::refused());
			let picked = if verdict.allow { &req.allow_option_id } else { &req.reject_option_id };
			state.rpc.respond(id, wire::permission_answer(picked));
		});
	}

	fn end(&self, why: &str) {
		eprintln!("[{LABEL}] stopped: {why}");
		self.cancelled_opens.clear();
		let why = format!("Antigravity stopped: {why}");
		for (_, session) in self.sessions.lock().drain() {
			session.close_mcp();
			let _turn = session.turn.lock();
			if !session.stopped.swap(true, Ordering::AcqRel) {
				session.emit(SessionEvent::Ended(End::Failed(why.clone())));
			}
		}
		// Close RPC after marking and notifying every session so detached `session/prompt` tasks
		// waking with `"the agent's connection closed"` see `stopped` and emit nothing.
		self.rpc.close();
	}
}

/// Processes one `tool_call_update` notification; returns `true` when an ending godspeed tool
/// completed and the caller must send `session/cancel`.
fn handle_tool_progress(session: &AgySession, turn: &mut Turn, progress: ToolProgress) -> bool {
	let ToolProgress { id, name, args, status, raw_output, content } = progress;
	let godspeed_name = wire::unprefix_godspeed_tool(&name)
		.map(str::to_owned)
		.or_else(|| turn.godspeed_calls.get(&id).cloned());
	if let Some(unprefixed) = godspeed_name {
		if !matches!(status.as_str(), "completed" | "failed") {
			return false;
		}
		turn.godspeed_calls.remove(&id);
		if let Some(pos) = turn.ending.iter().position(|n| n == &unprefixed) {
			turn.ending.remove(pos);
			turn.ended_by_tool = true;
			return true;
		}
		return false;
	}
	if turn.ended_by_tool {
		return false;
	}
	let Some((effective_name, effective_input)) = resolve_own_tool(turn, &id, name, args) else {
		return false;
	};
	if matches!(status.as_str(), "completed" | "failed") {
		session.flush_text(turn);
		if !turn.started_tools.contains_key(&id) {
			session.emit(SessionEvent::OwnTool {
				id: id.clone(),
				name: effective_name.clone(),
				input: effective_input.clone(),
				done: false,
				output: None,
				is_error: false,
			});
		}
		turn.started_tools.remove(&id);
		let (output, is_error) = wire::own_tool_result(&status, &raw_output, &content);
		session.emit(SessionEvent::OwnTool { id, name: effective_name, input: effective_input, done: true, output, is_error });
	} else if !id.is_empty() && !turn.started_tools.contains_key(&id) {
		session.flush_text(turn);
		turn.started_tools.insert(id.clone(), (effective_name.clone(), effective_input.clone()));
		session.emit(SessionEvent::OwnTool { id, name: effective_name, input: effective_input, done: false, output: None, is_error: false });
	}
	false
}

fn resolve_own_tool(turn: &Turn, id: &str, name: String, args: Json) -> Option<(String, Json)> {
	if !name.is_empty() {
		return Some((name, args));
	}
	let (prev_name, prev_input) = turn.started_tools.get(id)?;
	let input = if args.as_obj().is_some_and(|o| !o.is_empty()) { args } else { prev_input.clone() };
	Some((prev_name.clone(), input))
}
