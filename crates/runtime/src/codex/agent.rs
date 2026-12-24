//! One `codex app-server` and its threads: each godspeed session is one thread. Notifications
//! and requests are routed to their thread's session by thread id.

use std::collections::HashMap;
use std::sync::Arc;

use gs_base::config::VERSION;
use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, stringify};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};

use super::helpers::Helpers;
use super::wire::{self, Item, Note, ServerRequest, TurnStatus};
use crate::event::{End, Part, SessionEvent, ToolReply, Verdict};
use crate::jsonrpc::{CancelledOpens, Incoming, Rpc, RpcAsk, Taken, UNKNOWN_METHOD, finish_request};
use crate::models::Model;
use crate::pending::Pending;
use crate::pipes::{self, Reader, Started};
use crate::session::{Session, SessionSpec, Trouble};

const LABEL: &str = "codex app-server";

pub(crate) struct Connection {
	state: Arc<State>,
	reader: Reader,
}

struct State {
	rpc: Rpc,
	threads: Mutex<HashMap<String, Arc<Thread>>>,
	helpers: Mutex<Helpers>,
	/// Sign-ins waiting to end, by login id.
	logins: Pending<String, ()>,
	/// Permission questions the learner has not answered, by request id, until Codex settles them.
	questions: Pending<String, ()>,
	/// Cancelled `thread/start` RPC ids so a late reply can still be unsubscribed.
	cancelled_opens: CancelledOpens,
	trouble: Trouble,
}

/// A ChatGPT sign-in started in godspeed's own Codex folder: the learner finishes it on `url`.
pub(crate) struct CodexLogin {
	pub id: String,
	pub url: String,
	/// How it ended; an error says why (cancelled, failed, or Codex stopped).
	pub ended: oneshot::Receiver<Result<(), String>>,
}

/// One open thread: where its events go, and the turn it runs.
struct Thread {
	events: mpsc::UnboundedSender<SessionEvent>,
	turn: Mutex<Turn>,
	/// A model picked since the last turn started, sent with the next.
	model: Mutex<Option<String>>,
	/// An effort picked since the last turn started, or the one the thread opened with, sent with
	/// the next: a thread takes no effort when it starts.
	effort: Mutex<Option<String>>,
}

#[derive(Default)]
struct Turn {
	id: Option<String>,
	/// The message whose words are coming, by item id, until Codex says it is whole.
	writing: Option<String>,
	/// Calls whose reply ends the turn, by call id and tool: the turn is interrupted once Codex
	/// has recorded the call as completed, since an earlier interrupt cancels it.
	ending: Vec<(String, String)>,
	/// The turn was interrupted to end it after a question, so it counts as completed and
	/// nothing more of it is passed on.
	ended_by_tool: bool,
	error: Option<String>,
	/// `error` says Codex's sign-in was refused.
	signed_out: bool,
}

impl Connection {
	/// Starts talking to an app-server on `started`'s pipes and waits for its handshake. A refused
	/// sign-in is told to `trouble`.
	pub async fn start(started: Started, trouble: Trouble) -> Result<Arc<Connection>, String> {
		let state = Arc::new(State {
			rpc: Rpc::new(pipes::writer(LABEL, started.writer)),
			threads: Mutex::new(HashMap::new()),
			helpers: Mutex::default(),
			logins: Pending::new(),
			questions: Pending::new(),
			cancelled_opens: CancelledOpens::default(),
			trouble,
		});
		let (reading, ending) = (state.clone(), state.clone());
		let reader = pipes::serve(LABEL, started.reader, started.process, move |line| reading.take(&line), move |why| ending.end(why));
		let connection = Arc::new(Connection { state, reader });
		connection.state.rpc.request(wire::INITIALIZE, wire::initialize(VERSION)).await?;
		connection.state.rpc.notify(wire::INITIALIZED);
		Ok(connection)
	}

	pub fn alive(&self) -> bool {
		self.reader.alive()
	}

	/// Starts a thread, or resumes the one `spec.resume` names.
	pub async fn open(self: &Arc<Self>, spec: SessionSpec) -> Result<Session, String> {
		let (method, params) = match &spec.resume {
			Some(thread) => (wire::THREAD_RESUME, wire::thread_resume(thread, &spec)),
			None => (wire::THREAD_START, wire::thread_start(&spec)),
		};
		let (request_id, answer) = self.state.rpc.send_request(method, params)?;
		let mut guard = OpenGuard { state: self.state.clone(), request_id, answer, thread_id: spec.resume.clone(), armed: true };
		let result = match finish_request(method, &mut guard.answer).await {
			Ok(result) => result,
			Err(err) => {
				// Codex itself refused or the connection closed; nothing was opened to unsubscribe.
				guard.armed = false;
				return Err(err);
			}
		};
		let id = match wire::thread_id(&result) {
			Some(id) => id,
			None => {
				guard.armed = false;
				return Err("Codex started a thread without an id".to_owned());
			}
		};
		let (events, rx) = mpsc::unbounded_channel();
		// What Codex still told of the thread after it was closed made it look like a helper's.
		self.state.helpers.lock().opened(&id);
		self.state.threads.lock().insert(id.clone(), Arc::new(Thread { events, turn: Mutex::new(Turn::default()), model: Mutex::new(None), effort: Mutex::new(spec.effort) }));
		guard.armed = false;
		Ok(Session::new(id.clone(), rx, crate::session::Link::Codex(ThreadLink { connection: self.clone(), id })))
	}

	pub async fn account(&self) -> Result<Json, String> {
		self.state.rpc.request(wire::ACCOUNT_READ, wire::account_read()).await
	}

	pub async fn login_start(&self) -> Result<CodexLogin, String> {
		let result = self.state.rpc.request(wire::LOGIN_START, wire::login_start()).await?;
		let (id, url) = wire::login_started(&result).ok_or("Codex started a sign-in without a page to open")?;
		let wait = self.state.logins.ask(id.clone())?;
		let (mut tx, ended) = oneshot::channel();
		tasks::detach(LABEL, async move {
			tokio::select! {
				biased;
				() = tx.closed() => {}
				answer = wait => {
					if let Ok(answer) = answer {
						let _ = tx.send(answer);
					}
				}
			}
		});
		Ok(CodexLogin { id, url, ended })
	}

	/// Ends the sign-in; its `ended` then says it was cancelled.
	pub async fn login_cancel(&self, login: &str) -> Result<(), String> {
		self.state.rpc.request(wire::LOGIN_CANCEL, wire::login_cancel(login)).await.map(drop)
	}

	/// Every model the picker lists, page by page.
	pub async fn models(&self) -> Result<Vec<Model>, String> {
		let (mut all, mut cursor) = (Vec::new(), None);
		loop {
			let result = self.state.rpc.request(wire::MODEL_LIST, wire::model_list(cursor.as_deref())).await?;
			let (page, next) = wire::models(&result);
			all.extend(page);
			match next {
				Some(next) => cursor = Some(next),
				None => return Ok(all),
			}
		}
	}
}

/// A session's hold on its thread.
pub(crate) struct ThreadLink {
	connection: Arc<Connection>,
	id: String,
}

impl ThreadLink {
	fn thread(&self) -> Result<Arc<Thread>, String> {
		self.connection.state.threads.lock().get(&self.id).cloned().ok_or_else(|| "Codex stopped; open the session again".to_owned())
	}

	pub async fn send(&self, parts: &[Part]) -> Result<(), String> {
		let thread = self.thread()?;
		let (model, effort) = (thread.model.lock().clone(), thread.effort.lock().clone());
		let result = self.connection.state.rpc.request(wire::TURN_START, wire::turn_start(&self.id, parts, model.as_deref(), effort.as_deref())).await?;
		if model.is_some() {
			let mut pending = thread.model.lock();
			if *pending == model {
				pending.take();
			}
		}
		if effort.is_some() {
			let mut pending = thread.effort.lock();
			if *pending == effort {
				pending.take();
			}
		}
		if let Some(turn) = wire::turn_id(&result) {
			thread.turn.lock().id.get_or_insert(turn);
		}
		Ok(())
	}

	pub async fn steer(&self, parts: &[Part]) -> Result<(), String> {
		let turn = self.thread()?.turn.lock().id.clone().ok_or("no turn is running")?;
		self.connection.state.rpc.request(wire::TURN_STEER, wire::turn_steer(&self.id, &turn, parts)).await.map(drop)
	}

	/// Interrupts the turn, and every helper it started: Codex stops only the turn it is told to.
	pub async fn interrupt(&self) -> Result<(), String> {
		let thread = self.thread()?;
		self.connection.state.stop_helpers(&self.id);
		let turn = thread.turn.lock().id.clone().ok_or("no turn is running")?;
		self.connection.state.rpc.request(wire::TURN_INTERRUPT, wire::turn_interrupt(&self.id, &turn)).await.map(drop)
	}

	pub fn set_model(&self, model: &str) -> Result<(), String> {
		*self.thread()?.model.lock() = Some(model.to_owned());
		Ok(())
	}

	pub fn set_effort(&self, effort: &str) -> Result<(), String> {
		*self.thread()?.effort.lock() = Some(effort.to_owned());
		Ok(())
	}

	/// Stops routing the thread's events and lets app-server unload it, its helpers with it.
	pub fn close(&self) {
		let state = &self.connection.state;
		if state.threads.lock().remove(&self.id).is_none() {
			return;
		}
		state.stop_helpers(&self.id);
		let helpers = state.helpers.lock().forget(&self.id);
		for thread in helpers.iter().chain([&self.id]) {
			state.unsubscribe(thread);
		}
	}
}

/// Cleans up a Codex thread open if cancelled or timed out before a `Session` takes ownership.
struct OpenGuard {
	state: Arc<State>,
	request_id: u64,
	answer: RpcAsk,
	thread_id: Option<String>,
	armed: bool,
}

impl Drop for OpenGuard {
	fn drop(&mut self) {
		if !self.armed {
			return;
		}
		if self.thread_id.is_none() {
			// Record before cancelling so a concurrent reply seeing a closed receiver still unsubscribes.
			self.state.cancelled_opens.note(self.request_id);
			if let Some(ans) = self.answer.cancel() {
				self.state.cancelled_opens.take(self.request_id);
				if let Ok(Ok(result)) = ans {
					self.thread_id = wire::thread_id(&result);
				}
			}
		} else {
			let _ = self.answer.cancel();
		}
		if let Some(id) = self.thread_id.take() {
			self.state.unsubscribe(&id);
		}
	}
}

impl State {
	fn thread(&self, id: &str) -> Option<Arc<Thread>> {
		self.threads.lock().get(id).cloned()
	}

	/// Writes a request now and waits for its answer elsewhere: only an error matters, and is
	/// logged as what `doing` says failed.
	fn send(&self, doing: String, method: &'static str, params: Json) {
		let sent = self.rpc.send_request(method, params);
		tasks::detach(LABEL, async move {
			let answered = match sent {
				Ok((_, mut answer)) => finish_request(method, &mut answer).await.map(drop),
				Err(err) => Err(err),
			};
			if let Err(err) = answered {
				eprintln!("[{LABEL}] {doing}: {err}");
			}
		});
	}

	fn unsubscribe(&self, id: &str) {
		self.send(format!("closing thread {id}"), wire::THREAD_UNSUBSCRIBE, wire::thread_unsubscribe(id));
	}

	/// Interrupts every running helper under `thread`. Codex answers only once a helper has
	/// stopped, so nobody waits for it.
	fn stop_helpers(&self, thread: &str) {
		let running = self.helpers.lock().running(thread);
		for (helper, turn) in running {
			self.send(format!("stopping helper {helper}"), wire::TURN_INTERRUPT, wire::turn_interrupt(&helper, &turn));
		}
	}

	/// The turn `id` runs now, whether godspeed opened the thread or it is a helper's.
	fn running_turn(&self, id: &str) -> Option<String> {
		match self.thread(id) {
			Some(thread) => thread.turn.lock().id.clone(),
			None => self.helpers.lock().turn(id),
		}
	}

	fn take(self: &Arc<Self>, line: &str) {
		match self.rpc.take_line(line) {
			Taken::Handled => {}
			Taken::Incoming(Incoming::Notification { method, params }) => self.on_note(wire::note(&method, &params)),
			Taken::Incoming(Incoming::Request { id, method, params }) => self.on_request(id, &method, &params),
			Taken::Unmatched { id, result } => {
				if self.cancelled_opens.take(id) {
					if let Ok(result) = result
						&& let Some(thread_id) = wire::thread_id(&result)
					{
						self.unsubscribe(&thread_id);
					}
				} else {
					eprintln!("[jsonrpc] an answer to no request: {id}");
				}
			}
		}
	}

	fn on_note(self: &Arc<Self>, note: Note) {
		match &note {
			Note::TurnCompleted { signed_out: true, .. } | Note::Error { signed_out: true, will_retry: false, .. } => self.trouble.refuse(),
			// Codex tries again and may get through, so this is no refusal yet.
			Note::Error { signed_out: true, .. } => self.trouble.tell(),
			_ => {}
		}
		let thread_id = match &note {
			Note::TurnStarted { thread, .. } | Note::TextDelta { thread, .. } | Note::Item { thread, .. } | Note::Usage { thread, .. } | Note::Compacted { thread } | Note::TurnCompleted { thread, .. } | Note::Error { thread, .. } => thread.clone(),
			Note::LoginEnded { login, result } => {
				if result.is_ok() {
					// Before the sign-in's end is known, which starts a check.
					self.trouble.forget_refusal();
				}
				self.logins.settle(login, result.clone());
				return;
			}
			Note::Settled { request } => {
				self.questions.settle(request, Ok(()));
				return;
			}
			Note::Other => return,
		};
		if let Note::Item { helpers, .. } = &note {
			for helper in helpers.iter().filter(|helper| self.thread(helper).is_none()) {
				self.helpers.lock().link(helper, &thread_id);
			}
		}
		let Some(thread) = self.thread(&thread_id) else {
			match note {
				Note::TurnStarted { turn, .. } => self.helpers.lock().turn_started(&thread_id, turn),
				Note::TurnCompleted { .. } => self.helpers.lock().turn_ended(&thread_id),
				Note::Error { message, .. } => eprintln!("[{LABEL}] {message}"),
				_ => {}
			}
			return;
		};
		let emit = |event: SessionEvent| {
			// A dropped session no longer listens.
			let _ = thread.events.send(event);
		};
		let quiet = thread.turn.lock().ended_by_tool;
		match note {
			Note::TurnStarted { turn, .. } => {
				*thread.turn.lock() = Turn { id: Some(turn), ..Turn::default() };
				emit(SessionEvent::TurnStarted);
			}
			Note::TextDelta { item, text, .. } if !quiet => {
				// Codex never ends a message its connection was lost in: it writes it again as a new
				// one. Only that one's first words void the old ones, since none may come.
				let restarts = !text.is_empty() && thread.turn.lock().writing.replace(item.clone()).is_some_and(|cut| cut != item);
				if restarts {
					emit(SessionEvent::TextRestart);
				}
				emit(SessionEvent::TextDelta(text));
			}
			Note::Item { item: Item::Message { text }, done: true, .. } if !quiet => {
				thread.turn.lock().writing = None;
				emit(SessionEvent::TextDone(text));
			}
			Note::Item { item: Item::Own { id, kind, item }, done, .. } if !quiet => {
				let (output, is_error) = if done { wire::own_tool_result(&kind, &item) } else { (None, false) };
				emit(SessionEvent::OwnTool { id, name: kind, input: item, done, output, is_error });
			}
			Note::Item { turn, item: Item::ToolCall { id, tool }, done: true, .. } => self.end_after(&thread, &thread_id, &turn, &id, &tool),
			Note::Item { item: Item::Compaction, done: true, .. } => emit(SessionEvent::Compacted),
			Note::Usage { usage, .. } => emit(SessionEvent::Usage(usage)),
			Note::Compacted { .. } => emit(SessionEvent::Compacted),
			Note::TurnCompleted { status, error, signed_out, .. } => {
				let turn = std::mem::take(&mut *thread.turn.lock());
				let end = match status {
					TurnStatus::Completed => End::Completed,
					TurnStatus::Interrupted if turn.ended_by_tool => End::Completed,
					TurnStatus::Interrupted => End::Interrupted,
					TurnStatus::Failed => {
						let error = turn.error.or(error).unwrap_or_else(|| "the turn failed".to_owned());
						if turn.signed_out || signed_out {
							eprintln!("[{LABEL}] thread {thread_id}: the sign-in was refused: {error}");
							End::Failed(FolderAgent::Codex.not_signed_in())
						} else {
							End::Failed(error)
						}
					}
				};
				if end == End::Completed {
					self.trouble.turn_completed();
				}
				emit(SessionEvent::Ended(end));
			}
			Note::Error { message, will_retry, signed_out, .. } => {
				eprintln!("[{LABEL}] thread {thread_id}: {message}{}", if will_retry { " (retrying)" } else { "" });
				if !will_retry {
					let mut turn = thread.turn.lock();
					(turn.error, turn.signed_out) = (Some(message), signed_out);
				}
			}
			_ => {}
		}
	}

	/// A godspeed tool call is completed in Codex's record: if its reply ends the turn, the turn
	/// is interrupted now. Its helpers work on: the learner stopped nothing, and the next turn hears
	/// what they found.
	fn end_after(&self, thread: &Thread, thread_id: &str, turn_id: &str, call: &str, tool: &str) {
		{
			let mut turn = thread.turn.lock();
			let Some(at) = turn.ending.iter().position(|(id, name)| if call.is_empty() || id.is_empty() { name == tool } else { id == call }) else { return };
			turn.ending.remove(at);
			turn.ended_by_tool = true;
		}
		self.send("ending the turn after a question".to_owned(), wire::TURN_INTERRUPT, wire::turn_interrupt(thread_id, turn_id));
	}

	fn on_request(self: &Arc<Self>, id: Json, method: &str, params: &Json) {
		let request = wire::server_request(method, params);
		let thread_id = match &request {
			ServerRequest::ToolCall { thread, .. } | ServerRequest::Approval { thread, .. } => thread.clone(),
			ServerRequest::Unknown => {
				eprintln!("[{LABEL}] a request godspeed does not answer: {method}");
				return self.rpc.respond_error(id, UNKNOWN_METHOD, "godspeed does not handle this request");
			}
		};
		// A helper asks the learner through the lesson it works for. godspeed's own tools are the
		// teacher's alone. The item that names a helper always comes before its first question, which
		// needs an answer of the model first.
		let asks_for = match &request {
			ServerRequest::Approval { .. } => self.helpers.lock().root(&thread_id).to_owned(),
			_ => thread_id.clone(),
		};
		let Some(thread) = self.thread(&asks_for) else {
			return self.rpc.respond_error(id, UNKNOWN_METHOD, "this thread is closed in godspeed");
		};
		let state = self.clone();
		match request {
			// Between turns no card can show, so nobody could answer the helper.
			ServerRequest::Approval { form, .. } if asks_for != thread_id && self.running_turn(&asks_for).is_none() => {
				self.rpc.respond(id, wire::approval_answer(&form, &Verdict::refused()));
			}
			ServerRequest::ToolCall { call, .. } => {
				let (reply, answer) = oneshot::channel();
				let (call_id, tool) = (call.id.clone(), call.name.clone());
				let _ = thread.events.send(SessionEvent::ToolCall { call, reply });
				tasks::detach(LABEL, async move {
					let reply = answer.await.unwrap_or_else(|_| ToolReply::dropped());
					// Marked before the answer goes, so Codex cannot complete the call first.
					if reply.ends_turn {
						thread.turn.lock().ending.push((call_id, tool));
					}
					state.rpc.respond(id, wire::tool_result(&reply));
				});
			}
			ServerRequest::Approval { ask, form, .. } => {
				// Closed: Codex has stopped, and its sessions with it.
				let Ok(settled) = self.questions.ask(stringify(&id)) else { return };
				let (reply, answer) = oneshot::channel();
				let _ = thread.events.send(SessionEvent::Approval { ask, reply });
				tasks::detach(LABEL, async move {
					let answered = tokio::select! {
						biased;
						answered = answer => answered,
						// Settled without the learner: with nobody to hear `answer`, the card goes.
						_ = settled => return,
					};
					let (verdict, steer_note) = match answered {
						Ok(verdict) => {
							let note = (!verdict.allow)
								.then(|| verdict.message.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned))
								.flatten();
							(verdict, note)
						}
						Err(_) => (Verdict::refused(), None),
					};
					// Capture the live turn id before sending the decline so a concurrent
					// `turn/completed` cannot clear it before the refusal steer goes out.
					let turn_id = steer_note.as_ref().and_then(|_| state.running_turn(&thread_id));
					state.rpc.respond(id, wire::approval_answer(&form, &verdict));
					// Codex's decline response carries no message slot, so steer a refusal note
					// into the live turn so `Verdict.message` reaches Codex just as it reaches Claude.
					let Some(note) = steer_note else { return };
					let Some(turn_id) = turn_id else {
						eprintln!("[{LABEL}] approval steer did not reach Codex: no turn is running");
						return;
					};
					if let Err(err) = state.rpc.request(wire::TURN_STEER, wire::turn_steer(&thread_id, &turn_id, &[Part::Text(format!("Approval declined: {note}"))])).await {
						eprintln!("[{LABEL}] approval steer did not reach Codex: {err}");
					}
				});
			}
			ServerRequest::Unknown => {}
		}
	}

	/// app-server stopped: every open session ends, and the next open starts a new one.
	fn end(&self, why: &str) {
		eprintln!("[{LABEL}] stopped: {why}");
		self.rpc.close();
		self.cancelled_opens.clear();
		*self.helpers.lock() = Helpers::default();
		let why = format!("Codex stopped: {why}");
		for (_, thread) in self.threads.lock().drain() {
			let _ = thread.events.send(SessionEvent::Ended(End::Failed(why.clone())));
		}
		self.logins.close(&why);
		self.questions.close(&why);
	}
}

#[cfg(test)]
impl Connection {
	pub(crate) fn pending_counts(&self) -> (usize, usize, usize) {
		(self.state.rpc.pending_len(), self.state.threads.lock().len(), self.state.logins.len())
	}
}
