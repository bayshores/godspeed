//! One background job on the learner's own agent: a session of its own that is not kept, the
//! job's input, godspeed's tools for the job run through a `ToolHost`, and the agent's last text
//! as what the job made. It ends with the agent's turn (after an optional follow-up turn, and one
//! that carries the learner's words on a refusal to an agent whose refusal holds none), at
//! Stop, past its model-call cap, or after 10 minutes without a word from the agent. A permission
//! question waits for the learner without a limit.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use gs_base::clock;
use gs_json::{Json, json};
use gs_runtime::{Ask, End, Part, Runtime, Session, SessionEvent, SessionSpec, ToolCall, ToolReply, Usage, Verdict, WEB_SEARCH_TOOL};
use tokio::sync::oneshot;

use super::abort::{Abort, interrupt};
use super::tool_host::ToolHost;

/// How long the agent may say nothing before the job fails.
const IDLE_MS: i64 = 10 * 60_000;

/// Why a job's run ended without a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
	/// The job's abort fired.
	Aborted,
	/// The agent or the run failed, with the message.
	Failed(String),
}

impl fmt::Display for RunError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			RunError::Aborted => f.write_str("aborted"),
			RunError::Failed(message) => f.write_str(message),
		}
	}
}

/// Called with each model call's tokens.
type OnUsage = Arc<dyn Fn(Usage) + Send + Sync>;
/// Called before a godspeed tool runs, with its name and arguments. An `Err` ends the job with
/// that failure before the tool runs.
pub type OnToolStart = Arc<dyn Fn(&str, &Json) -> Result<(), String> + Send + Sync>;
/// The learner's answer to one of the agent's permission questions.
pub type Approve = Arc<dyn Fn(Ask) -> BoxFuture<'static, Verdict> + Send + Sync>;
/// Asked once, when the first turn ends, with its last text and whether it hit `max_calls`:
/// input for one final turn, or None.
pub type FollowUp = Box<dyn FnOnce(&str, bool) -> Option<Vec<Part>> + Send>;

/// One job's session: what it opens with and sends, and what hears it run.
pub struct OneOff {
	pub instructions: String,
	pub input: Vec<Part>,
	pub host: ToolHost,
	/// Model calls allowed. Past it the agent is stopped, and the text so far is the result.
	pub max_calls: usize,
	pub abort: Abort,
	pub on_usage: Option<OnUsage>,
	pub on_tool_start: Option<OnToolStart>,
	/// None refuses every permission question.
	pub approve: Option<Approve>,
	pub follow_up: Option<FollowUp>,
	/// Built-in agent tools allowed on this job session (empty means MCP-only).
	pub builtin_tools: Vec<String>,
}

impl OneOff {
	pub fn new(instructions: String, input: Vec<Part>, host: ToolHost, max_calls: usize, abort: Abort) -> OneOff {
		OneOff {
			instructions,
			input,
			host,
			max_calls,
			abort,
			on_usage: None,
			on_tool_start: None,
			approve: None,
			follow_up: None,
			builtin_tools: Vec::new(),
		}
	}
}

/// A job's end: the agent's last text, and whether the model-call cap stopped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
	pub text: String,
	pub capped: bool,
}

/// What a running job keeps between events.
struct Run {
	job: OneOff,
	calls: usize,
	text: String,
	capped: bool,
	/// The learner's words on questions they refused, for an agent whose refusal holds none.
	notes: Vec<Part>,
	/// What the agent sent while a permission question waited for the learner, not yet handled.
	held: VecDeque<SessionEvent>,
}

/// Runs `job` in a new session on `runtime`, working in `cwd`, to its end.
pub async fn run_once(runtime: &Runtime, cwd: &Path, job: OneOff) -> Result<Finished, RunError> {
	if job.abort.is_aborted() {
		return Err(RunError::Aborted);
	}
	let spec = SessionSpec {
		cwd: cwd.to_path_buf(),
		read_dirs: Vec::new(),
		model: None,
		effort: None,
		instructions: job.instructions.clone(),
		tools: job.host.specs(),
		resume: None,
		persist: false,
		builtin_tools: Some(job.builtin_tools.clone()),
		use_own_tools: false,
		// Codex reads no list of built-in tools, so a job that lists no web search says so here.
		web_search: job.builtin_tools.iter().any(|tool| tool == WEB_SEARCH_TOOL),
	};
	let abort = job.abort.clone();
	let session = tokio::select! {
		biased;
		() = abort.aborted() => return Err(RunError::Aborted),
		opened = runtime.open(spec) => opened.map_err(RunError::Failed)?,
	};
	let mut run = Run { job, calls: 0, text: String::new(), capped: false, notes: Vec::new(), held: VecDeque::new() };
	// One limit from Stop for the whole job, so the waits in it never add up. Stop alone does not cut
	// off an input being sent: Codex can only be told to stop a turn it has begun.
	tokio::select! {
		biased;
		ended = run.converse(&session) => ended?,
		() = abort.grace_over() => return Err(RunError::Aborted),
	}
	Ok(Finished { text: run.text, capped: run.capped })
}

/// The failure of a job whose agent said nothing for `IDLE_MS`.
fn silent() -> RunError {
	RunError::Failed(format!("the agent said nothing for {} minutes", IDLE_MS / 60_000))
}

/// The failure of a job whose agent ended with no word.
fn stopped() -> RunError {
	RunError::Failed("the agent stopped".to_owned())
}

/// Runs `work` unless the job is stopped first: then the agent is stopped too. The session closes
/// when it is dropped.
async fn unless_aborted<T>(abort: &Abort, session: &Session, work: impl Future<Output = T>) -> Result<T, RunError> {
	tokio::select! {
		biased;
		() = abort.aborted() => {
			interrupt("job", session).await;
			Err(RunError::Aborted)
		}
		out = work => Ok(out),
	}
}

impl Run {
	/// The job's turns, to the end of the last.
	async fn converse(&mut self, session: &Session) -> Result<(), RunError> {
		let mut input = std::mem::take(&mut self.job.input);
		let mut follow_up = self.job.follow_up.take();
		loop {
			clock::within(IDLE_MS, session.send(&input)).await.ok_or_else(silent)?.map_err(RunError::Failed)?;
			self.turn(session).await?;
			let mut notes = std::mem::take(&mut self.notes);
			if !notes.is_empty() {
				if !self.capped {
					// The last text is what the job made, so the agent writes it again, with room for that call.
					notes.push(Part::Text("Go on with the task, then write your whole final answer again.".to_owned()));
					self.job.max_calls = self.job.max_calls.max(self.calls + 1);
					input = notes;
					continue;
				}
				eprintln!("[job] the job reached its last model call, so the agent was not sent the learner's words on what they refused");
			}
			let was_capped = self.capped;
			match follow_up.take().and_then(|follow_up| follow_up(&self.text, was_capped)) {
				Some(more) => {
					// Give the follow-up turn room for its final model call.
					self.capped = false;
					self.job.max_calls = self.job.max_calls.max(self.calls + 1);
					input = more;
				}
				None => return Ok(()),
			}
		}
	}

	/// One turn, to its end.
	async fn turn(&mut self, session: &Session) -> Result<(), RunError> {
		let abort = self.job.abort.clone();
		loop {
			let event = match self.held.pop_front() {
				Some(event) => event,
				None => {
					let Some(event) = unless_aborted(&abort, session, clock::within(IDLE_MS, session.next())).await? else {
						interrupt("job", session).await;
						return Err(silent());
					};
					event.ok_or_else(stopped)?
				}
			};
			match event {
				SessionEvent::TextDone(text) if !self.capped => self.text = text,
				SessionEvent::ToolCall { call, reply } if !self.capped => {
					let answer = self.call(session, call).await?;
					let _ = reply.send(answer);
				}
				SessionEvent::Approval { ask, mut reply } => {
					// An ask the agent no longer waits for is not shown.
					let turn_over = self.held.iter().any(|event| matches!(event, SessionEvent::Ended(_)));
					let asked = self.job.approve.as_ref().filter(|_| !self.capped && !turn_over).map(|approve| approve(ask));
					let verdict = match asked {
						Some(answer) => unless_aborted(&abort, session, self.answered(session, answer, &mut reply)).await??,
						None => Verdict { allow: false, message: None },
					};
					if !verdict.allow
						&& !session.hears_refusals()
						&& let Some(note) = verdict.message.as_deref().map(str::trim).filter(|note| !note.is_empty())
					{
						self.notes.push(Part::Text(format!("The learner did not allow that and wrote: {note}")));
					}
					let _ = reply.send(verdict);
				}
				SessionEvent::Usage(usage) => self.used(session, usage).await,
				SessionEvent::Ended(End::Completed) => return Ok(()),
				SessionEvent::Ended(End::Interrupted) if self.capped => return Ok(()),
				SessionEvent::Ended(End::Interrupted) => return Err(RunError::Aborted),
				SessionEvent::Ended(End::Failed(why)) => return Err(RunError::Failed(why)),
				_ => {}
			}
		}
	}

	/// The learner's answer to a permission question, however long it takes, unless the agent fails
	/// or stops first, or waits for no answer at `reply` any more. The question goes away with
	/// `answer`.
	async fn answered(&mut self, session: &Session, mut answer: BoxFuture<'static, Verdict>, reply: &mut oneshot::Sender<Verdict>) -> Result<Verdict, RunError> {
		loop {
			tokio::select! {
				biased;
				verdict = &mut answer => return Ok(verdict),
				() = reply.closed() => return Ok(Verdict { allow: false, message: None }),
				event = session.next() => match event.ok_or_else(stopped)? {
					SessionEvent::Ended(End::Failed(why)) => return Err(RunError::Failed(why)),
					event => self.held.push_back(event),
				},
			}
		}
	}

	/// One model call done: counted, and past the cap the agent is stopped.
	async fn used(&mut self, session: &Session, usage: Usage) {
		self.calls += 1;
		if let Some(on_usage) = &self.job.on_usage {
			on_usage(usage);
		}
		if self.calls > self.job.max_calls && !self.capped {
			self.capped = true;
			interrupt("job", session).await;
		}
	}

	/// Runs one godspeed tool call: the agent's answer.
	async fn call(&mut self, session: &Session, call: ToolCall) -> Result<ToolReply, RunError> {
		if let Some(on_tool_start) = &self.job.on_tool_start
			&& let Err(why) = on_tool_start(&call.name, &call.args)
		{
			interrupt("job", session).await;
			return Err(RunError::Failed(why));
		}
		let block = json!({ "type": "toolCall", "id": call.id, "name": call.name, "arguments": call.args });
		let abort = self.job.abort.clone();
		let out = unless_aborted(&abort, session, self.job.host.call(&block, &abort)).await?;
		Ok(out.agent_reply())
	}
}

#[cfg(test)]
#[path = "job_session_tests.rs"]
mod tests;
