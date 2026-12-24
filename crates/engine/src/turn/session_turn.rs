//! One lesson turn on the learner's own agent: it opens (or goes on with) the lesson's agent
//! session, sends the turn's input, runs each godspeed tool call through the `ToolHost`, and turns
//! the session's events into the record's messages and the turn stream's events
//! (`TranscriptBuilder`). Steers, Stop and the learner's answers to permission questions reach the
//! running turn through it.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_base::{clock, tasks};
use gs_core::messages::native_messages::turn_input;
use gs_core::messages::pending::is_question_tool;
use gs_core::session::tool_activity::{TOOL_REFUSED, TOOL_STOPPED};
use gs_json::{Json, json};
use gs_runtime::{Ask, End, Part, Session, SessionEvent, ToolReply, Verdict};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot, watch};

use super::abort::{Abort, interrupt};
use super::call_queue::CallQueue;
use super::events::{AgentEvent, Listener};
use super::job_session::Approve;
use super::messages::{parts_of, tool_result_message};
use super::record::TranscriptBuilder;
use super::tool_host::{HostReply, ToolHost};

/// Which session a turn asks for: the lesson's own, or a new one that starts from the record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opening {
	GoOn,
	New,
}

/// An open session and what the turn sends it first. `knew` is true when the session already
/// held the lesson, so when it is lost before the turn wrote or ran anything, the turn is tried
/// once more on a new session (a resume Claude Code or Codex could not do).
pub struct Opened {
	pub session: Arc<Session>,
	pub input: Vec<Part>,
	pub knew: bool,
}

pub type OpenFn = Box<dyn Fn(Opening) -> BoxFuture<'static, Result<Opened, String>> + Send + Sync>;
/// The words of one message, checked; what comes back is stored and shown. The words so far are
/// checked each time a source mark may have closed, then the whole, finished message once (`true`).
pub type TextCheck = Box<dyn Fn(&str, bool) -> String + Send + Sync>;

/// What the lesson's desk hears that the turn stream does not carry.
#[derive(Clone, Debug, PartialEq)]
pub enum DeskEvent {
	/// One of the agent's own tools started (a command, a file read, a web search).
	OwnTool { name: String, input: Json },
}

pub type DeskListener = Arc<dyn Fn(&DeskEvent) + Send + Sync>;
/// Says whether a permission ask from the agent is allowed with no word from the learner.
pub type AskRule = Arc<dyn Fn(&Ask) -> bool + Send + Sync>;

pub struct SessionTurnSpec {
	pub open: OpenFn,
	pub host: ToolHost,
	pub check_text: TextCheck,
	/// The model record the assistant messages carry.
	pub model: Json,
	/// Every tool-call id the chat record already holds, so reused provider ids get fresh suffixes.
	pub used_tool_call_ids: Vec<String>,
	/// When set, every permission ask from the agent is refused at once with this message instead
	/// of waiting for the learner (used for turns woken by a background job).
	pub refuse_asks: Option<String>,
	/// When set, a permission ask it says yes to is allowed at once and never reaches the learner
	/// (a file change inside the folder a chat works in).
	pub allow_asks: Option<AskRule>,
	/// How a permission ask waits for the learner when neither `refuse_asks` nor `allow_asks`
	/// answers it. None denies every ask immediately.
	pub approve: Option<Approve>,
}

/// Maximum time to wait for the agent's first event after starting a turn (catches a hung MCP
/// server that blocks before `system/init` while still giving slow legitimate servers room).
const FIRST_EVENT_TIMEOUT_MS: i64 = 60_000;
/// Grace window after Stop arrives before the first turn event, so a responsive agent still
/// delivers `Ended(Interrupted)` cleanly while a hung startup unwinds promptly.
const POST_ABORT_GRACE_MS: i64 = 1_000;
/// Maximum time a live `turn/steer` RPC may take before falling back to `state.held`.
const STEER_TIMEOUT_MS: i64 = 10_000;

/// Error substrings indicating the resumed native session was lost or its host process died, so
/// retrying once on a fresh session can recover. Transient API or auth failures stay on the warm session.
const LOST_SESSION_MARKERS: [&str; 14] = [
	"no conversation found",
	"conversation not found",
	"session not found",
	"thread not found",
	"could not resume",
	"failed to resume",
	"invalid session",
	"session expired",
	"stopped; open the session again",
	"the claude helper stopped",
	"claude code stopped",
	"codex stopped",
	"antigravity stopped",
	"the agent stopped",
];

fn is_lost_session_error(message: &str) -> bool {
	let lower = message.to_ascii_lowercase();
	LOST_SESSION_MARKERS.iter().any(|marker| lower.contains(marker))
}

#[derive(Default)]
struct State {
	session: Option<Arc<Session>>,
	/// Between the session's open and the turn's end.
	running: bool,
	/// A native turn runs on the session now.
	native: bool,
	/// The current session accepted at least one `send` during this turn.
	received: bool,
	/// Why the turn ended in `End::Failed`, if it did.
	end_error: Option<String>,
	/// Hand-overs of `held` to the running native turn that have not finished.
	steers_in_flight: usize,
	/// Steers the agent has not taken, in the order they were sent.
	held: Vec<Json>,
	/// The reply ended with nothing held, so no native turn follows that could take a line.
	closed: bool,
	/// A question for the learner ended the turn; held steers wait for his answer.
	ended_by_tool: bool,
	/// The tool that ended the turn was a question of the chat, which waits for its answer only while
	/// no message stands after it.
	ended_by_question: bool,
	/// The reply's finished texts as the agent wrote them, each with its checked words, by which the
	/// record finds one the agent takes back.
	finished: Vec<(String, String)>,
	/// The session compacted its own history; the lesson rolls over at its next turn.
	compacted: bool,
	/// The turn was left before the agent said its native turn was over, so that end may still
	/// come on the session.
	left_unfinished: bool,
	/// Child of `self.abort` (and of the active drain's abort), cancelled when a drain or turn ends
	/// so waiting permission asks always unwind cleanly.
	approval_abort: Abort,
}

pub struct SessionTurn {
	open: OpenFn,
	host: Arc<ToolHost>,
	check_text: TextCheck,
	refuse_asks: Option<String>,
	allow_asks: Option<AskRule>,
	approve: Option<Approve>,
	first_event_timeout_ms: i64,
	builder: Mutex<TranscriptBuilder>,
	state: Mutex<State>,
	listeners: Mutex<Vec<Listener>>,
	desk: Mutex<Vec<DeskListener>>,
	abort: Abort,
	/// Counts the model's calls (each reply to a tool) and the turn's end, for `next_model_call`.
	model_calls: watch::Sender<u64>,
	/// Tracks live in-flight steers so `native_turn` settles them before finishing.
	steers_idle: watch::Sender<usize>,
	/// Held by the one hand-over that talks to the agent, so no steer passes an earlier one.
	handing_over: tokio::sync::Mutex<()>,
}

/// Tells the agent to stop on a task of its own, so an agent that hangs never holds the turn.
fn interrupt_beside(session: Arc<Session>) {
	tasks::detach("lesson turn", async move { interrupt("lesson turn", &session).await });
}

struct SteerGuard(Arc<SessionTurn>);

impl Drop for SteerGuard {
	fn drop(&mut self) {
		let mut state = self.0.state.lock();
		state.steers_in_flight = state.steers_in_flight.saturating_sub(1);
		self.0.steers_idle.send_replace(state.steers_in_flight);
	}
}

/// The input a list of record messages makes: what the session has not seen past `seen`, or all
/// of it from the last cut, which opens with its summary.
pub fn input_of(messages: &[Json], seen: Option<&str>) -> Vec<Part> {
	parts_of(&turn_input(messages, seen))
}

/// A permission question as the lesson's desk reads it.
pub fn ask_json(ask: &Ask) -> Json {
	match ask {
		Ask::Tool { name, input } => json!({ "kind": "tool", "name": name, "input": input.clone() }),
		Ask::Command { command, cwd, reason } => json!({ "kind": "command", "command": command, "cwd": cwd, "reason": reason.clone() }),
		Ask::FileChange { reason } => json!({ "kind": "fileChange", "reason": reason.clone() }),
		Ask::Permissions { reason, permissions } => json!({ "kind": "permissions", "reason": reason.clone(), "permissions": permissions.clone() }),
		Ask::Question { questions } => json!({ "kind": "question", "questions": questions.clone() }),
		Ask::Elicitation { server, message } => json!({ "kind": "elicitation", "server": server, "message": message }),
	}
}

/// A tool call that came in, waiting to start.
struct Call {
	block: Json,
	answer: oneshot::Sender<ToolReply>,
}

/// What comes back to the loop from a call that ran on its own task.
struct Ran {
	block: Json,
	reply: HostReply,
	answer: oneshot::Sender<ToolReply>,
}

impl SessionTurn {
	pub fn new(spec: SessionTurnSpec) -> Arc<SessionTurn> {
		SessionTurn::with_first_event_timeout(spec, FIRST_EVENT_TIMEOUT_MS)
	}

	fn with_first_event_timeout(spec: SessionTurnSpec, first_event_timeout_ms: i64) -> Arc<SessionTurn> {
		let abort = Abort::new();
		let state = State { approval_abort: abort.child(), ..State::default() };
		Arc::new(SessionTurn {
			open: spec.open,
			host: Arc::new(spec.host),
			check_text: spec.check_text,
			refuse_asks: spec.refuse_asks,
			allow_asks: spec.allow_asks,
			approve: spec.approve,
			first_event_timeout_ms,
			builder: Mutex::new(TranscriptBuilder::new(spec.model, spec.used_tool_call_ids)),
			state: Mutex::new(state),
			listeners: Mutex::default(),
			desk: Mutex::default(),
			abort,
			model_calls: watch::Sender::new(0),
			steers_idle: watch::Sender::new(0),
			handing_over: tokio::sync::Mutex::default(),
		})
	}

	pub fn subscribe(&self, listener: Listener) {
		self.listeners.lock().push(listener);
	}

	pub fn on_desk(&self, listener: DeskListener) {
		self.desk.lock().push(listener);
	}

	/// The turn's new messages so far, as the record keeps them.
	pub fn messages(&self) -> Vec<Json> {
		self.builder.lock().messages().to_vec()
	}

	/// The agent's own id for the session the turn ran on.
	pub fn native_id(&self) -> Option<String> {
		self.state.lock().session.as_ref().map(|s| s.native_id().to_owned())
	}

	/// The session compacted its own history during the turn.
	pub fn compacted(&self) -> bool {
		self.state.lock().compacted
	}

	/// Whether the turn was left before the agent said it was over. The late end would end the next
	/// turn on the same session, so the session cannot go on.
	pub fn left_unfinished(&self) -> bool {
		self.state.lock().left_unfinished
	}

	/// Whether the session this turn ended on accepted its input (`send` succeeded).
	pub fn received_input(&self) -> bool {
		self.state.lock().received
	}

	/// Whether the agent hears the words of a refusal with it (`Session::hears_refusals`).
	pub fn hears_refusals(&self) -> bool {
		self.state.lock().session.as_ref().is_none_or(|session| session.hears_refusals())
	}

	/// Why the turn ended in `End::Failed`, if it did.
	pub fn end_error(&self) -> Option<String> {
		self.state.lock().end_error.clone()
	}

	pub fn is_running(&self) -> bool {
		self.state.lock().running
	}

	/// Resolves once the agent next calls the model (after a tool's reply) or the turn ends. A job
	/// a tool call starts waits for it, so what it delivers lands after that call's step.
	pub fn next_model_call(&self) -> impl Future<Output = ()> + Send + use<> {
		let mut calls = self.model_calls.subscribe();
		async move {
			let _ = calls.changed().await;
		}
	}

	fn tell(&self, events: Vec<AgentEvent>) {
		let listeners = self.listeners.lock().clone();
		for event in &events {
			for listener in &listeners {
				listener(event);
			}
		}
	}

	fn tell_desk(&self, event: DeskEvent) {
		let listeners = self.desk.lock().clone();
		for listener in listeners {
			listener(&event);
		}
	}

	/// Changes the record being built; its events go out once the lock is let go.
	fn build<T>(&self, change: impl FnOnce(&mut TranscriptBuilder, &mut dyn FnMut(AgentEvent)) -> T) -> T {
		let mut events = Vec::new();
		let out = change(&mut self.builder.lock(), &mut |event| events.push(event));
		self.tell(events);
		out
	}

	/// A message for the running turn: a marker or the learner's words. Codex reads it in the
	/// turn it runs; otherwise it goes as the session's next native turn, once this one ends.
	/// False when the reply has ended and the agent will not hear it: the message is not kept.
	pub fn steer(self: &Arc<Self>, message: Json) -> bool {
		{
			let mut state = self.state.lock();
			if state.closed {
				return false;
			}
			state.held.push(message);
		}
		self.hand_over_held();
		true
	}

	/// The session, while the native turn on it takes steers.
	fn folding(&self, state: &State) -> Option<Arc<Session>> {
		state.session.clone().filter(|session| session.folds_steers() && state.native && !state.ended_by_tool && !self.abort.is_aborted())
	}

	/// Hands every held steer to the running native turn, when it takes steers. The ones the agent
	/// did not take go back in front of those sent since.
	fn hand_over_held(self: &Arc<Self>) {
		{
			let mut state = self.state.lock();
			if self.folding(&state).is_none() {
				return;
			}
			state.steers_in_flight += 1;
			self.steers_idle.send_replace(state.steers_in_flight);
		}
		// Build the guard before detaching so a task dropped before first poll still decrements.
		let guard = SteerGuard(self.clone());
		tasks::detach("lesson turn", async move {
			let turn = &guard.0;
			let _one_at_a_time = turn.handing_over.lock().await;
			let (session, mut lines) = {
				let mut state = turn.state.lock();
				let Some(session) = turn.folding(&state) else { return };
				(session, std::mem::take(&mut state.held))
			};
			if lines.is_empty() {
				return;
			}
			let input = input_of(&lines, None);
			let outcome = clock::within(STEER_TIMEOUT_MS, async {
				tokio::select! {
					biased;
					() = turn.abort.aborted() => Err("turn aborted before steer completed".to_owned()),
					res = session.steer(&input) => res,
				}
			})
			.await
			.unwrap_or_else(|| Err("timed out waiting for the agent to accept a steer".to_owned()));
			match outcome {
				Ok(()) => {
					let mut builder = turn.builder.lock();
					for line in lines {
						builder.steer(line);
					}
				}
				Err(err) => {
					eprintln!("[lesson turn] a steer did not reach the agent: {err}");
					let mut state = turn.state.lock();
					lines.append(&mut state.held);
					state.held = lines;
				}
			}
		});
	}

	async fn wait_for_steers(&self) {
		let mut rx = self.steers_idle.subscribe();
		let _ = rx.wait_for(|count| *count == 0).await;
	}

	/// Stop: the running tools see the abort, the agent is interrupted, and every permission
	/// question still waiting is denied.
	pub fn abort(&self) {
		self.abort.abort();
		let session = self.state.lock().session.clone();
		if let Some(session) = session {
			interrupt_beside(session);
		}
	}

	/// Opens a session, or None when Stop comes first, so a slow start never holds the chat.
	async fn open_unless_stopped(&self, opening: Opening) -> Option<Result<Opened, String>> {
		tokio::select! {
			biased;
			() = self.abort.aborted() => None,
			opened = (self.open)(opening) => Some(opened),
		}
	}

	/// Runs the turn to its end. Err only when no session could be opened.
	pub async fn run(self: &Arc<Self>) -> Result<(), String> {
		self.state.lock().running = true;
		let ran = match self.open_unless_stopped(Opening::GoOn).await {
			Some(Ok(opened)) => Ok(self.converse(opened).await),
			Some(Err(err)) => Err(err),
			None => Ok(End::Interrupted),
		};
		let ran = ran.map(|end| {
			if let End::Failed(why) = &end {
				self.state.lock().end_error = Some(why.clone());
			}
			self.state.lock().approval_abort.abort();
			self.finish(&end);
		});
		self.state.lock().running = false;
		self.model_calls.send_modify(|n| *n += 1);
		ran
	}

	/// The turn's native turns on `opened`, and on a new session when that one was lost.
	async fn converse(self: &Arc<Self>, mut opened: Opened) -> End {
		let mut retried = false;
		loop {
			{
				let mut state = self.state.lock();
				state.session = Some(opened.session.clone());
				state.received = false;
				state.end_error = None;
			}
			let end = if self.abort.is_aborted() { End::Interrupted } else { self.native_turn(&opened.session, &opened.input).await };
			let nothing = !self.builder.lock().wrote_anything();
			if let End::Failed(why) = &end
				&& is_lost_session_error(why)
				&& opened.knew
				&& nothing
				&& !retried
				&& !self.abort.is_aborted()
			{
				retried = true;
				eprintln!("[lesson turn] the lesson's session failed ({why}); going on in a new one");
				// Drop the dead resumed session before retrying so a failed fresh open cannot leak it.
				{
					let mut state = self.state.lock();
					state.session = None;
					state.received = false;
				}
				match self.open_unless_stopped(Opening::New).await {
					Some(Ok(fresh)) => {
						opened = self.with_lines_sent(fresh);
						continue;
					}
					Some(Err(err)) => return End::Failed(err),
					None => return End::Interrupted,
				}
			}
			let held = {
				let mut state = self.state.lock();
				if end == End::Completed && !state.ended_by_tool && !self.abort.is_aborted() {
					// In one hold of the lock with the last look at `held`, so no line falls between.
					state.closed = state.held.is_empty();
					std::mem::take(&mut state.held)
				} else {
					Vec::new()
				}
			};
			if held.is_empty() {
				return end;
			}
			opened.input = input_of(&held, None);
			self.build(|b, emit| {
				b.end_reply(emit);
				for message in held {
					b.steer(message);
				}
			});
		}
	}

	/// `fresh`, whose input also holds every line sent during the turn so far, in the order sent: it
	/// never heard the ones the lost session took, and those were sent before the held ones.
	fn with_lines_sent(&self, mut fresh: Opened) -> Opened {
		let mut lines = self.builder.lock().take_steered();
		lines.append(&mut self.state.lock().held);
		fresh.input.extend(input_of(&lines, None));
		let mut builder = self.builder.lock();
		for line in lines {
			builder.steer(line);
		}
		fresh
	}

	/// One native turn on `session`, to its end, or to the end of the time the agent has after Stop.
	/// That is one limit for the whole turn, so the waits in it never add up.
	async fn native_turn(self: &Arc<Self>, session: &Arc<Session>, input: &[Part]) -> End {
		let mut grace_over = pin!(self.abort.grace_over());
		// Stop alone does not cut this off: Codex can only be told to stop a turn it has begun.
		let sent = tokio::select! {
			biased;
			sent = session.send(input) => sent,
			() = &mut grace_over => {
				self.state.lock().left_unfinished = true;
				return End::Interrupted;
			}
		};
		match sent {
			Ok(()) => {
				{
					let mut state = self.state.lock();
					state.received = true;
					if !self.abort.is_aborted() {
						state.native = true;
					}
				}
				// Stop may have arrived before the runtime had a turn id to interrupt.
				if self.abort.is_aborted() {
					self.state.lock().native = false;
					interrupt_beside(session.clone());
				}
				let end = self.drain(session, grace_over).await;
				self.state.lock().native = false;
				self.wait_for_steers().await;
				end
			}
			Err(err) => End::Failed(err),
		}
	}

	/// Waits for the turn's first event, bounded by `first_event_timeout_ms` normally and by
	/// `POST_ABORT_GRACE_MS` once Stop arrives so a hung startup unwinds promptly.
	async fn wait_first_event(&self, session: &Session) -> Option<Option<SessionEvent>> {
		let grace = self.first_event_timeout_ms.min(POST_ABORT_GRACE_MS);
		if self.abort.is_aborted() {
			return clock::within(grace, session.next()).await;
		}
		let first = clock::within(self.first_event_timeout_ms, async {
			tokio::select! {
				biased;
				event = session.next() => Some(event),
				() = self.abort.aborted() => None,
			}
		})
		.await;
		match first {
			None => None,
			Some(Some(event)) => Some(event),
			Some(None) => clock::within(grace, session.next()).await,
		}
	}

	/// Takes the turn's events to its end, or until `grace_over`: an agent that hangs in the middle
	/// of a reply never says the turn is over.
	async fn drain(self: &Arc<Self>, session: &Arc<Session>, mut grace_over: Pin<&mut impl Future<Output = ()>>) -> End {
		let (ran_tx, mut ran_rx) = mpsc::unbounded_channel::<Ran>();
		let mut calls = CallQueue::new();
		let drain_abort = self.abort.child();
		let approval_abort = drain_abort.child();
		self.state.lock().approval_abort = approval_abort.clone();
		let end = match self.wait_first_event(session).await {
			None => {
				self.state.lock().left_unfinished = true;
				interrupt_beside(session.clone());
				if self.abort.is_aborted() { End::Interrupted } else { End::Failed("The agent took too long to start responding.".to_owned()) }
			}
			Some(None) => End::Failed("the agent stopped".to_owned()),
			Some(Some(SessionEvent::Ended(end))) => end,
			Some(Some(first)) => {
				// The agent may refuse a steer until its turn has begun, so the lines sent while the
				// session opened go in now.
				self.hand_over_held();
				self.take(first, &mut calls);
				self.start_calls_with(&mut calls, &ran_tx, &drain_abort);
				loop {
					tokio::select! {
						// An end that has already come wins over the limit, so the session can go on.
						biased;
						event = session.next() => match event {
							None => break End::Failed("the agent stopped".to_owned()),
							Some(SessionEvent::Ended(end)) => break end,
							Some(event) => self.take(event, &mut calls),
						},
						Some(ran) = ran_rx.recv() => {
							calls.done();
							self.ran(ran);
						}
						() = &mut grace_over => {
							self.state.lock().left_unfinished = true;
							break End::Interrupted;
						}
					}
					self.start_calls_with(&mut calls, &ran_tx, &drain_abort);
				}
			}
		};
		// Abort this drain's child signal on abnormal exit so running or queued tool calls stop
		// instead of hanging drain, without marking the whole turn learner-aborted before retry.
		if !matches!(end, End::Completed) {
			drain_abort.abort();
		}
		approval_abort.abort();
		// A call still running or waiting was stopped with the turn; its result is kept.
		loop {
			self.start_calls_with(&mut calls, &ran_tx, &drain_abort);
			if calls.running() == 0 {
				break;
			}
			let Some(ran) = ran_rx.recv().await else { break };
			calls.done();
			self.ran(ran);
		}
		end
	}

	/// Starts every waiting call that may run now, each on its own task.
	fn start_calls_with(self: &Arc<Self>, calls: &mut CallQueue<Call>, ran: &mpsc::UnboundedSender<Ran>, abort: &Abort) {
		while let Some(Call { block, answer }) = calls.start() {
			let (host, abort, ran) = (self.host.clone(), abort.clone(), ran.clone());
			tasks::detach("lesson tool", async move {
				let reply = host.call(&block, &abort).await;
				let _ = ran.send(Ran { block, reply, answer });
			});
		}
	}

	/// One message's whole words, checked, in place of what streamed.
	fn text_done(&self, text: &str) {
		let checked = (self.check_text)(text, true);
		self.state.lock().finished.push((text.to_owned(), checked.clone()));
		self.build(|b, emit| b.text_done(checked, emit));
	}

	/// Ends the turn's record. The agent never sends the whole text of a message it was cut off in,
	/// so the words that came are checked as the finished ones: the teacher is told of a mark they lost.
	/// A question waits for its answer only while no message stands after it, so a turn it ended
	/// leaves no message of a stop or a failure that came later.
	fn finish(&self, end: &End) {
		let cut_off = self.builder.lock().open_words().map(str::to_owned);
		if let Some(words) = cut_off {
			self.text_done(&words);
		}
		let (by_tool, by_question) = {
			let state = self.state.lock();
			(state.ended_by_tool, state.ended_by_question)
		};
		if by_question && let End::Failed(why) = end {
			eprintln!("[lesson turn] failed after a question: {why}");
		}
		self.build(|b, emit| {
			b.end_own_tools(end, emit);
			if by_question || (by_tool && *end == End::Completed) {
				b.drop_steered();
			}
			b.finish(if by_question { &End::Completed } else { end }, emit);
		});
	}

	/// One event; a tool call joins `calls`.
	fn take(&self, event: SessionEvent, calls: &mut CallQueue<Call>) {
		let has_question = self.state.lock().ended_by_question;
		if has_question && self.builder.lock().is_new(&event) {
			// Claude Code writes its reply to the end, also past a question in it. A call's reply is
			// dropped with it, which tells the agent that the tool did not run.
			return;
		}
		match event {
			SessionEvent::TurnStarted => {}
			SessionEvent::TextDelta(text) => {
				// Checked as its mark closes, not only at the message's end, so the words shown only
				// grow: a terminal cannot take back what it printed. A mark in code or math that is
				// still open is the exception: it comes back once the code or math closes.
				let checked = text.contains(']').then(|| {
					let words = self.builder.lock().open_words().unwrap_or_default().to_owned() + &text;
					(self.check_text)(&words, false)
				});
				self.build(|b, emit| b.delta(&text, checked, emit));
			}
			SessionEvent::TextRestart => self.build(|b, emit| b.restart_text(emit)),
			SessionEvent::TextBlockEnd => self.tell(vec![AgentEvent::TextEnd]),
			SessionEvent::TextDone(text) => {
				self.text_done(&text);
				self.tell(vec![AgentEvent::TextEnd]);
			}
			SessionEvent::TakenBack { texts, calls } => {
				let checked = {
					let state = self.state.lock();
					let shown = |text: &String| state.finished.iter().rev().find(|(written, _)| written == text).map(|(_, checked)| checked.clone());
					texts.iter().filter_map(shown).collect::<Vec<_>>()
				};
				self.build(|b, emit| b.take_back(&checked, &calls, emit));
			}
			SessionEvent::OwnTool { id, name, input, done: false, .. } => {
				self.tell_desk(DeskEvent::OwnTool { name: name.clone(), input: input.clone() });
				self.build(|b, emit| {
					emit(AgentEvent::TextEnd);
					b.own_tool_start(&id, &name, &input, emit);
				});
			}
			SessionEvent::OwnTool { id, output, is_error, done: true, .. } => {
				let output = if is_error { self.own_tool_error(output) } else { output };
				self.build(|b, emit| b.own_tool_end(&id, output, is_error, emit));
			}
			// The step's calls go in first, so they share one message.
			SessionEvent::Calls(calls) => {
				// Settled before the build, since a tool may read the lesson to prepare its arguments.
				let settled: Vec<Json> = calls.iter().map(|call| self.host.settled_arguments(&call.name, &call.args)).collect();
				self.build(|b, emit| {
					for (call, args) in calls.iter().zip(&settled) {
						b.announce_call(&call.id, &call.name, args, emit);
					}
				});
			}
			SessionEvent::ToolCall { call, reply } => {
				let args = self.host.settled_arguments(&call.name, &call.args);
				let block = self.build(|b, emit| {
					let block = b.tool_call(&call.id, &call.name, &args, emit);
					emit(AgentEvent::TextEnd);
					emit(AgentEvent::ToolExecutionStart { tool_call_id: block["id"].str_or_empty().to_owned(), tool_name: call.name.clone(), args });
					block
				});
				let alone = self.host.runs_alone(&call.name);
				calls.push(Call { block, answer: reply }, alone);
			}
			SessionEvent::Approval { ask, mut reply } => {
				if self.abort.is_aborted() {
					let _ = reply.send(Verdict { allow: false, message: None });
					return;
				}
				if let Some(reason) = &self.refuse_asks {
					let _ = reply.send(Verdict { allow: false, message: Some(reason.clone()) });
					return;
				}
				if self.allow_asks.as_ref().is_some_and(|allows| allows(&ask)) {
					let _ = reply.send(Verdict { allow: true, message: None });
					return;
				}
				let Some(approve) = self.approve.clone() else {
					let _ = reply.send(Verdict { allow: false, message: None });
					return;
				};
				// Start the approval synchronously so its card is visible before `take` returns.
				let wait = approve(ask);
				let cancel = self.state.lock().approval_abort.clone();
				tasks::detach("lesson approval", async move {
					let verdict = tokio::select! {
						biased;
						() = cancel.aborted() => Verdict { allow: false, message: None },
						// The agent waits for no answer any more: the card goes with `wait`.
						() = reply.closed() => return,
						verdict = wait => verdict,
					};
					let _ = reply.send(verdict);
				});
			}
			SessionEvent::Usage(usage) => self.builder.lock().usage(usage),
			SessionEvent::Compacted => self.state.lock().compacted = true,
			SessionEvent::Ended(_) => {}
		}
	}

	/// The output of the agent's own tool that ended in an error. Stop and a turn that asks nobody
	/// refuse the agent's requests too, and neither may be saved as the learner's refusal.
	fn own_tool_error(&self, output: Option<Json>) -> Option<Json> {
		if self.abort.is_aborted() {
			return Some(Json::Str(TOOL_STOPPED.to_owned()));
		}
		match &self.refuse_asks {
			Some(reason) if output.as_ref().and_then(Json::as_str) == Some(TOOL_REFUSED) => Some(Json::Str(reason.clone())),
			_ => output,
		}
	}

	/// A call's result: recorded, shown, and answered to the agent.
	fn ran(&self, ran: Ran) {
		let Ran { block, reply, answer } = ran;
		self.build(|b, emit| {
			let result_msg = tool_result_message(&block, &reply.result, reply.is_error, reply.duration_ms);
			emit(AgentEvent::ToolExecutionEnd {
				tool_call_id: block["id"].str_or_empty().to_owned(),
				tool_name: block["name"].str_or_empty().to_owned(),
				output: Some(result_msg.clone()),
				is_error: reply.is_error,
			});
			b.tool_result(result_msg, emit);
		});
		if reply.ends_turn {
			let mut state = self.state.lock();
			state.ended_by_tool = true;
			state.ended_by_question |= is_question_tool(block["name"].str_or_empty());
		}
		let _ = answer.send(reply.agent_reply());
		self.model_calls.send_modify(|n| *n += 1);
	}
}

#[cfg(test)]
#[path = "session_turn_tests.rs"]
mod tests;
