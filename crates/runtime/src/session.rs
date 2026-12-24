//! A runtime per agent: it starts the agent's program on first use, again after it stopped, and
//! opens sessions on it. A session takes the learner's input and gives back events.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gs_base::clock;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::Json;
use tokio::sync::{Mutex, mpsc};

/// Maximum wait for starting an agent connection or opening a session.
const CONNECT_MS: i64 = 30_000;
const OPEN_MS: i64 = 30_000;

use crate::antigravity::agent::{AgyConnection, AgySessionLink};
use crate::claude::agent::{Connection as ClaudeConnection, SessionLink};
use crate::claude::protocol::ClaudeProgram;
use crate::codex::agent::{Connection as CodexConnection, ThreadLink};
use crate::event::{Change, Part, SessionEvent};
use crate::models::Model;
use crate::pipes::Started;
use crate::process::{AgentEnv, AgentProcess, Launch, NO_NODE, antigravity_vars};

/// A godspeed tool as the agent sees it: its input is described by a JSON Schema.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
	pub name: String,
	pub description: String,
	pub input_schema: Json,
}

/// Claude Code's name for its own web search, as `SessionSpec::builtin_tools` lists it.
pub const WEB_SEARCH_TOOL: &str = "WebSearch";

/// What a session opens with.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSpec {
	/// The folder the agent works in.
	pub cwd: PathBuf,
	/// Folders besides `cwd` the agent reads without asking: those holding files the learner sent.
	/// Claude Code takes them as added folders; Codex's sandbox reads every folder already.
	pub read_dirs: Vec<PathBuf>,
	/// None is the agent's own default.
	pub model: Option<String>,
	/// The reasoning effort, one the model offers; None is the model's own default.
	pub effort: Option<String>,
	/// godspeed's instructions, added to the agent's own.
	pub instructions: String,
	pub tools: Vec<ToolSpec>,
	/// The agent's own id of a session to go on with (`Session::native_id`).
	pub resume: Option<String>,
	/// Whether the agent keeps the session, so it can be resumed later.
	pub persist: bool,
	/// Explicit Claude Code built-in tools allowed on this session when in isolated mode (e.g.
	/// `Some(vec![])` for MCP-only jobs or `Some(vec!["WebSearch"])` for the researcher). `None`
	/// uses the helper's default for the session mode (isolated lesson allow-list, or Claude
	/// Code's full built-in toolset when `use_own_tools` is true). Applies to Claude Code only.
	pub builtin_tools: Option<Vec<String>>,
	/// Whether to load the learner's own agent skills, plugins, and MCP servers in this session.
	/// Kept false for one-off background jobs and overridden to false when `GODSPEED_ISOLATE_AGENT`
	/// is set in automated tests or sandboxes.
	pub use_own_tools: bool,
	/// Whether the agent may use its own web search. Off, Claude Code and Codex run without the
	/// tool. Antigravity has no setting for it, so there only the instructions say it is off.
	pub web_search: bool,
}

/// Environment variable that forces every agent session into isolated mode (no user skills,
/// plugins, or MCP servers), used by automated tests and sandboxes.
const ISOLATE_ENV: &str = "GODSPEED_ISOLATE_AGENT";

/// Whether `value` enables agent isolation (`"1"`, `"true"`, or `"yes"`, case-insensitive).
fn is_isolated_flag(value: Option<&str>) -> bool {
	value.map(str::trim).is_some_and(|v| v.eq_ignore_ascii_case("1") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
}

/// True when `GODSPEED_ISOLATE_AGENT` forces isolated sessions across all runtimes.
pub(crate) fn isolated_agent_env() -> bool {
	is_isolated_flag(std::env::var(ISOLATE_ENV).ok().as_deref())
}

/// `own_command` is the learner's own start command for the agent, if they set one.
enum Start {
	Codex { env: Arc<AgentEnv>, home: PathBuf, own_command: Option<String> },
	Claude { env: Arc<AgentEnv>, helper: PathBuf, own_command: Option<String> },
	Antigravity { env: Arc<AgentEnv>, own_command: Option<String> },
	/// Pipes made by the caller: tests and the fake agent. A fake made signed out fails its
	/// sign-in check.
	#[cfg(any(test, feature = "fake"))]
	Pipes { start: Box<dyn Fn() -> Started + Send + Sync>, signed_out: bool },
}

#[derive(Clone)]
pub(crate) enum Connection {
	Codex(Arc<CodexConnection>),
	Claude(Arc<ClaudeConnection>),
	Antigravity(Arc<AgyConnection>),
}

impl Connection {
	fn alive(&self) -> bool {
		match self {
			Connection::Codex(codex) => codex.alive(),
			Connection::Claude(claude) => claude.alive(),
			Connection::Antigravity(agy) => agy.alive(),
		}
	}
}

/// What godspeed is told when the agent may need setting up again: a session that could not
/// start, or a sign-in the agent refused.
type Notice = Arc<dyn Fn() + Send + Sync>;

/// The notice, shared with the connections, which see the refused sign-ins.
#[derive(Clone, Default)]
pub(crate) struct Trouble {
	notice: Arc<parking_lot::Mutex<Option<Notice>>>,
	/// The agent refused its sign-in since it last took one. Codex and Antigravity go on naming an
	/// account they can no longer use, so the check reads this too.
	refused: Arc<AtomicBool>,
}

impl Trouble {
	pub(crate) fn tell(&self) {
		let notice = self.notice.lock().clone();
		if let Some(notice) = notice {
			notice();
		}
	}

	/// The agent refused its sign-in and gave up on what it was asked.
	pub(crate) fn refuse(&self) {
		self.refused.store(true, Ordering::Release);
		self.tell();
	}

	pub(crate) fn is_refused(&self) -> bool {
		self.refused.load(Ordering::Acquire)
	}

	/// Forgets a refusal; true when there was one.
	pub(crate) fn forget_refusal(&self) -> bool {
		self.refused.swap(false, Ordering::AcqRel)
	}

	/// A turn completed, so the agent takes its sign-in: a check that said otherwise runs again.
	pub(crate) fn turn_completed(&self) {
		if self.forget_refusal() {
			self.tell();
		}
	}
}

pub struct Runtime {
	agent: FolderAgent,
	start: Start,
	/// Held while the agent starts, which waits on its handshake, so two opens never start two.
	connection: Mutex<Option<Connection>>,
	pub(crate) trouble: Trouble,
	/// The agent's last answer to a model list: its models, or why it gave none.
	pub(crate) listed: parking_lot::Mutex<Option<Result<Vec<Model>, String>>>,
}

impl Runtime {
	/// `home` is godspeed's own Codex settings folder, which holds its sign-in and threads; the
	/// learner's own (`~/.codex`) is never read. `own_command` is the learner's own command for
	/// Codex, if they set one; `app-server` follows it.
	pub fn codex(env: Arc<AgentEnv>, home: PathBuf, own_command: Option<String>) -> Runtime {
		Runtime { agent: FolderAgent::Codex, start: Start::Codex { env, home, own_command }, connection: Mutex::new(None), trouble: Trouble::default(), listed: parking_lot::Mutex::new(None) }
	}

	/// `helper` is the bundled `claude-helper.mjs`; `own_command` is the learner's own command
	/// for Claude Code, if they set one.
	pub fn claude(env: Arc<AgentEnv>, helper: PathBuf, own_command: Option<String>) -> Runtime {
		Runtime { agent: FolderAgent::Claude, start: Start::Claude { env, helper, own_command }, connection: Mutex::new(None), trouble: Trouble::default(), listed: parking_lot::Mutex::new(None) }
	}

	/// `own_command` is the learner's own command for Antigravity, if they set one; `acp` follows it.
	pub fn antigravity(env: Arc<AgentEnv>, own_command: Option<String>) -> Runtime {
		Runtime { agent: FolderAgent::Antigravity, start: Start::Antigravity { env, own_command }, connection: Mutex::new(None), trouble: Trouble::default(), listed: parking_lot::Mutex::new(None) }
	}

	#[cfg(any(test, feature = "fake"))]
	pub(crate) fn from_pipes(agent: FolderAgent, start: impl Fn() -> Started + Send + Sync + 'static) -> Runtime {
		Runtime { agent, start: Start::Pipes { start: Box::new(start), signed_out: false }, connection: Mutex::new(None), trouble: Trouble::default(), listed: parking_lot::Mutex::new(None) }
	}

	/// This fake runtime, signed out.
	#[cfg(any(test, feature = "fake"))]
	pub(crate) fn signed_out(mut self) -> Runtime {
		if let Start::Pipes { signed_out, .. } = &mut self.start {
			*signed_out = true;
		}
		self
	}

	/// True for a fake runtime made signed out.
	pub(crate) fn fake_signed_out(&self) -> bool {
		#[cfg(any(test, feature = "fake"))]
		if let Start::Pipes { signed_out, .. } = &self.start {
			return *signed_out;
		}
		false
	}

	pub fn agent(&self) -> FolderAgent {
		self.agent
	}

	/// The folders the learner's terminal searches for a command, `:` between them. None when
	/// they are not known (`AgentEnv::terminal_path`), and for a stand-in agent.
	pub async fn terminal_path(&self) -> Option<String> {
		self.env()?.terminal_path().await
	}

	/// The variables the agent's programs start with, for finding and running the learner's own
	/// (`AgentEnv::vars_with`). None for a stand-in agent.
	pub async fn vars_with(&self, has_all: impl Fn(&[(OsString, OsString)]) -> bool) -> Option<Arc<[(OsString, OsString)]>> {
		Some(self.env()?.vars_with(has_all).await)
	}

	pub(crate) fn env(&self) -> Option<&AgentEnv> {
		match &self.start {
			Start::Codex { env, .. } | Start::Claude { env, .. } | Start::Antigravity { env, .. } => Some(env),
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { .. } => None,
		}
	}

	pub(crate) fn env_arc(&self) -> Option<Arc<AgentEnv>> {
		match &self.start {
			Start::Codex { env, .. } | Start::Claude { env, .. } | Start::Antigravity { env, .. } => Some(env.clone()),
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { .. } => None,
		}
	}

	pub(crate) fn own_command(&self) -> Option<&str> {
		match &self.start {
			Start::Codex { own_command, .. } | Start::Claude { own_command, .. } | Start::Antigravity { own_command, .. } => own_command.as_deref(),
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { .. } => None,
		}
	}

	pub(crate) fn codex_home(&self) -> Option<&Path> {
		match &self.start {
			Start::Codex { home, .. } => Some(home),
			_ => None,
		}
	}

	/// Whether lessons play on a stand-in teacher, never the account's agent: the caller's pipes, or
	/// Claude with the helper `LH_CLAUDE_HELPER` names, which only a debug build reads. Codex has
	/// no stand-in.
	pub fn plays_on_stand_in(&self) -> bool {
		match &self.start {
			Start::Claude { .. } => stand_in(debug_helper()).is_some(),
			Start::Codex { .. } | Start::Antigravity { .. } => false,
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { .. } => true,
		}
	}

	/// Whether starting this runtime needs Node.js on the learner's machine. Packaged Claude builds
	/// ship a standalone helper binary and need no Node.js; dev checkouts and `.mjs` stand-ins still
	/// run the helper script on Node.js.
	pub(crate) fn needs_node(&self) -> bool {
		match &self.start {
			Start::Claude { helper, .. } => !matches!(helper_file(helper), Ok(HelperLaunch::Binary(_))),
			Start::Codex { .. } | Start::Antigravity { .. } => false,
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { .. } => self.agent == FolderAgent::Claude,
		}
	}

	pub(crate) fn claude_helper(&self) -> Option<&PathBuf> {
		match &self.start {
			Start::Claude { helper, .. } => Some(helper),
			_ => None,
		}
	}

	/// `notice` is called when the agent may need setting up again: a session that could not
	/// start, or a sign-in the agent refused during a turn.
	pub fn on_trouble(&self, notice: impl Fn() + Send + Sync + 'static) {
		*self.trouble.notice.lock() = Some(Arc::new(notice));
	}

	pub async fn open(&self, spec: SessionSpec) -> Result<Session, String> {
		self.open_within(spec, OPEN_MS).await
	}

	pub(crate) async fn open_within(&self, spec: SessionSpec, ms: i64) -> Result<Session, String> {
		let opened = match self.connection_within(ms).await {
			Ok(Connection::Codex(codex)) => clock::within(ms, codex.open(spec))
				.await
				.unwrap_or_else(|| Err(format!("{} took too long to open a session", self.agent.label()))),
			Ok(Connection::Claude(claude)) => clock::within(ms, claude.open(spec))
				.await
				.unwrap_or_else(|| Err(format!("{} took too long to open a session", self.agent.label()))),
			Ok(Connection::Antigravity(agy)) => clock::within(ms, agy.open(spec))
				.await
				.unwrap_or_else(|| Err(format!("{} took too long to open a session", self.agent.label()))),
			Err(err) => Err(err),
		};
		if opened.is_err() {
			self.trouble.tell();
		}
		opened
	}

	pub(crate) async fn codex_connection(&self) -> Result<Arc<CodexConnection>, String> {
		match self.connection().await? {
			Connection::Codex(codex) => Ok(codex),
			Connection::Claude(_) | Connection::Antigravity(_) => Err("not Codex".to_owned()),
		}
	}

	/// Codex's `account/read`, for the health check.
	pub(crate) async fn codex_account(&self) -> Result<Json, String> {
		self.codex_connection().await?.account().await
	}

	/// The running connection, or a new one when there is none or the last one can open no session.
	pub(crate) async fn connection(&self) -> Result<Connection, String> {
		self.connection_within(CONNECT_MS).await
	}

	pub(crate) async fn connection_within(&self, ms: i64) -> Result<Connection, String> {
		let mut held = self.connection.lock().await;
		if let Some(connection) = held.as_ref().filter(|connection| connection.alive()) {
			return Ok(connection.clone());
		}
		let connection = clock::within(ms, self.connect())
			.await
			.ok_or_else(|| format!("{} took too long to start", self.agent.label()))??;
		*held = Some(connection.clone());
		Ok(connection)
	}

	/// The next session starts a new connection, and the next one that needs the models asks for them
	/// again. Sessions open now keep their connection.
	pub async fn forget_connection(&self) {
		self.connection.lock().await.take();
		self.listed.lock().take();
	}

	/// A sign-in to this agent ended well on another runtime: what was opened before it, and a
	/// refusal from before it, no longer count.
	pub async fn signed_in_elsewhere(&self) {
		self.forget_connection().await;
		self.trouble.forget_refusal();
	}

	async fn connect(&self) -> Result<Connection, String> {
		match &self.start {
			Start::Codex { env, home, own_command } => {
				let launch = match own_command {
					Some(command) => Launch::shell(&format!("{command} {}", APP_SERVER.join(" "))),
					None => {
						let mut launch = env.launch(env.find_agent(FolderAgent::Codex).await?).await?;
						launch.args.extend(APP_SERVER.map(Into::into));
						launch
					}
				};
				std::fs::create_dir_all(home).map_err(|err| format!("cannot make godspeed's Codex folder {}: {err}", home.display()))?;
				let started = spawn("codex app-server", &launch, &codex_vars(&env.vars().await, home))?;
				Ok(Connection::Codex(CodexConnection::start(started, self.trouble.clone()).await?))
			}
			Start::Claude { env, helper, own_command } => {
				let program = match own_command {
					Some(command) => ClaudeProgram::Command(command.clone()),
					None => ClaudeProgram::Path(env.find_agent(FolderAgent::Claude).await?.to_string_lossy().into_owned()),
				};
				let launch = match helper_file(helper).map_err(|missing| format!("godspeed's Claude helper is missing: {}", missing.display()))? {
					HelperLaunch::Binary(binary) => Launch { program: binary, args: Vec::new() },
					HelperLaunch::Script(script) => {
						let node = env.find("node").await.ok_or(NO_NODE)?;
						Launch { program: node, args: vec![script.into_os_string()] }
					}
				};
				let started = spawn("claude helper", &launch, &env.vars().await)?;
				Ok(Connection::Claude(ClaudeConnection::start(started, program, self.trouble.clone())))
			}
			Start::Antigravity { env, own_command } => {
				let launch = match own_command {
					Some(command) => Launch::shell(&format!("{command} {}", AGY_ACP.join(" "))),
					None => {
						let mut launch = env.launch(env.find_agent(FolderAgent::Antigravity).await?).await?;
						launch.args.extend(AGY_ACP.map(Into::into));
						launch
					}
				};
				let started = spawn("antigravity acp", &launch, &antigravity_vars(&env.vars().await))?;
				Ok(Connection::Antigravity(AgyConnection::start(started, self.trouble.clone()).await?))
			}
			#[cfg(any(test, feature = "fake"))]
			Start::Pipes { start, .. } => Ok(match self.agent {
				FolderAgent::Codex => Connection::Codex(CodexConnection::start(start(), self.trouble.clone()).await?),
				FolderAgent::Claude => Connection::Claude(ClaudeConnection::start(start(), ClaudeProgram::Path("claude".to_owned()), self.trouble.clone())),
				FolderAgent::Antigravity => Connection::Antigravity(AgyConnection::start(start(), self.trouble.clone()).await?),
			}),
		}
	}
}

/// Standalone packaged Claude helper executable name beside `claude-helper.mjs`.
pub(crate) const HELPER_BINARY: &str = if cfg!(windows) { "claude-helper.exe" } else { "claude-helper" };

/// How godspeed starts its Claude helper: a standalone packaged executable with Node embedded, or
/// a JavaScript script run on the learner's Node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HelperLaunch {
	Binary(PathBuf),
	Script(PathBuf),
}

/// The helper that runs, from the bundled `.mjs` path: prefers a debug `LH_CLAUDE_HELPER` stand-in,
/// then a sibling standalone executable (`claude-helper` / `claude-helper.exe`), then the `.mjs`
/// script itself.
pub(crate) fn helper_file(bundled: &Path) -> Result<HelperLaunch, PathBuf> {
	if let Some(named) = stand_in(debug_helper()) {
		return if named.is_file() { Ok(classify_helper(named)) } else { Err(named) };
	}
	let standalone = standalone_helper(bundled);
	if standalone.is_file() {
		return Ok(HelperLaunch::Binary(standalone));
	}
	if bundled.is_file() {
		return Ok(classify_helper(bundled.to_path_buf()));
	}
	Err(bundled.to_path_buf())
}

fn standalone_helper(bundled: &Path) -> PathBuf {
	bundled.with_file_name(HELPER_BINARY)
}

fn classify_helper(path: PathBuf) -> HelperLaunch {
	let is_script = path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| matches!(ext, "mjs" | "js" | "cjs"));
	if is_script { HelperLaunch::Script(path) } else { HelperLaunch::Binary(path) }
}

/// The helper `LH_CLAUDE_HELPER` names (the stand-in teacher of the gpui self-test), so lessons play with no real agent. A release build never reads it: a variable
/// in the learner's environment must not swap the helper that runs their agent.
fn debug_helper() -> Option<OsString> {
	#[cfg(debug_assertions)]
	{
		std::env::var_os("LH_CLAUDE_HELPER")
	}
	#[cfg(not(debug_assertions))]
	{
		None
	}
}

/// The stand-in helper `named`, unless the name is empty.
fn stand_in(named: Option<OsString>) -> Option<PathBuf> {
	named.filter(|file| !file.is_empty()).map(PathBuf::from)
}

/// How Codex is started: its app server, with Codex's own memories off, so godspeed's remember and
/// forget notes are the teacher's only memory and no chat becomes material for Codex's.
const APP_SERVER: [&str; 7] = ["app-server", "--disable", "memories", "-c", "memories.generate_memories=false", "-c", "memories.use_memories=false"];

/// How Antigravity is started: ACP stdio server with default CLI meta-skills and telemetry off.
const AGY_ACP: [&str; 3] = ["acp", "--include-default-customizations=false", "--disable-telemetry"];

/// Codex's environment: the agent's, with godspeed's own settings folder in place of the learner's.
pub(crate) fn codex_vars(vars: &[(OsString, OsString)], home: &Path) -> Vec<(OsString, OsString)> {
	let mut vars: Vec<_> = vars.iter().filter(|(key, _)| !key.eq_ignore_ascii_case("CODEX_HOME")).cloned().collect();
	vars.push(("CODEX_HOME".into(), home.into()));
	vars
}

fn spawn(label: &'static str, launch: &Launch, vars: &[(OsString, OsString)]) -> Result<Started, String> {
	let (process, stdin, stdout) = AgentProcess::start(label, launch, vars)?;
	Ok(Started { reader: Box::new(stdout), writer: Box::new(stdin), process: Some(process) })
}

pub(crate) enum Link {
	Codex(ThreadLink),
	Claude(SessionLink),
	Antigravity(AgySessionLink),
}

/// An open session. Every method takes `&self`, so one task can wait on events while another
/// sends, steers or stops. Dropping it closes it.
pub struct Session {
	native_id: String,
	events: Mutex<mpsc::UnboundedReceiver<SessionEvent>>,
	link: Link,
}

impl Session {
	pub(crate) fn new(native_id: String, events: mpsc::UnboundedReceiver<SessionEvent>, link: Link) -> Session {
		Session { native_id, events: Mutex::new(events), link }
	}

	/// The agent's own id for the session (Claude Code's session id, Codex's thread id,
	/// Antigravity's ACP session id).
	pub fn native_id(&self) -> &str {
		&self.native_id
	}

	/// The next event; None once the session is closed or its agent stopped.
	pub async fn next(&self) -> Option<SessionEvent> {
		self.events.lock().await.recv().await
	}

	/// Closes the session's event channel cleanly (so `next()` returns `None`), for tests that
	/// exercise channel-EOF handling in `SessionTurn::drain`.
	#[cfg(any(test, feature = "fake"))]
	pub async fn close_events(&self) {
		self.events.lock().await.close();
	}

	/// Starts a turn with the learner's input.
	pub async fn send(&self, input: &[Part]) -> Result<(), String> {
		match &self.link {
			Link::Codex(thread) => thread.send(input).await,
			Link::Claude(session) => session.send(input),
			Link::Antigravity(session) => session.send(input).await,
		}
	}

	/// Whether this session folds steers into a running turn (Codex) rather than taking new input
	/// only as the next turn (Claude Code and Antigravity).
	pub fn folds_steers(&self) -> bool {
		matches!(self.link, Link::Codex(_))
	}

	/// Whether the words of a refusal (`Verdict::message`) reach the agent with it. Antigravity is
	/// told only which option was picked, so godspeed sends it the learner's words as new input.
	pub fn hears_refusals(&self) -> bool {
		!matches!(self.link, Link::Antigravity(_))
	}

	/// Adds input to the running turn: Codex folds it into that turn (`turn/steer`). Claude Code
	/// and Antigravity take new input only as their next turn, so godspeed sends it then.
	pub async fn steer(&self, input: &[Part]) -> Result<(), String> {
		match &self.link {
			Link::Codex(thread) => thread.steer(input).await,
			Link::Claude(_) => Err("Claude Code takes new input only as its next turn".to_owned()),
			Link::Antigravity(_) => Err("Antigravity takes new input only as its next turn".to_owned()),
		}
	}

	/// Stops the running turn; it ends with `End::Interrupted`.
	pub async fn interrupt(&self) -> Result<(), String> {
		match &self.link {
			Link::Codex(thread) => thread.interrupt().await,
			Link::Claude(session) => session.interrupt(),
			Link::Antigravity(session) => session.interrupt(),
		}
	}

	/// The model for the next turns.
	pub fn set_model(&self, model: &str) -> Result<(), String> {
		match &self.link {
			Link::Codex(thread) => thread.set_model(model),
			Link::Claude(session) => session.set_model(model),
			Link::Antigravity(session) => session.set_model(model),
		}
	}

	/// The reasoning effort for the next turns. None goes back to the model's own default, which
	/// Claude Code and Antigravity can do: Codex keeps a turn's effort for the turns after it, so
	/// its default is named instead.
	pub fn set_effort(&self, effort: Option<&str>) -> Result<(), String> {
		match &self.link {
			Link::Codex(thread) => thread.set_effort(effort.ok_or("Codex goes back to a default effort only by its name")?),
			Link::Claude(session) => session.set_effort(effort),
			Link::Antigravity(session) => session.set_effort(effort),
		}
	}

	/// Whether the agent refused `change` after `set_model` or `set_effort` gave it, since this was
	/// last asked. Only Claude Code answers a change after the call: Codex and Antigravity get it
	/// with the next input, and hold on to one they refused.
	pub fn take_refused(&self, change: Change) -> bool {
		match &self.link {
			Link::Claude(session) => session.take_refused(change),
			Link::Codex(_) | Link::Antigravity(_) => false,
		}
	}
}

impl Drop for Session {
	fn drop(&mut self) {
		match &self.link {
			Link::Codex(thread) => thread.close(),
			Link::Claude(session) => session.close(),
			Link::Antigravity(session) => session.close(),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_named_helper_replaces_the_bundled_one() {
		assert_eq!(stand_in(None), None);
		assert_eq!(stand_in(Some(OsString::new())), None);
		assert_eq!(stand_in(Some("/lab/layout-helper.mjs".into())), Some(PathBuf::from("/lab/layout-helper.mjs")));
		assert_eq!(classify_helper(PathBuf::from("/lab/layout-helper.mjs")), HelperLaunch::Script(PathBuf::from("/lab/layout-helper.mjs")));
		assert_eq!(classify_helper(PathBuf::from("/app/agent/claude-helper")), HelperLaunch::Binary(PathBuf::from("/app/agent/claude-helper")));
	}

	#[test]
	fn helper_file_prefers_standalone_binary_over_script() {
		let dir = std::env::temp_dir().join(format!("gs-helper-resolve-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let script = dir.join("claude-helper.mjs");
		let binary = dir.join(HELPER_BINARY);
		assert_eq!(helper_file(&script), Err(script.clone()));
		gs_base::fsx::write_text_atomic(&script, "export {};").unwrap();
		assert_eq!(helper_file(&script), Ok(HelperLaunch::Script(script.clone())));
		gs_base::fsx::write_text_atomic(&binary, "bin").unwrap();
		assert_eq!(helper_file(&script), Ok(HelperLaunch::Binary(binary)));
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(unix)]
	#[test]
	fn codex_never_plays_on_a_stand_in_and_the_callers_pipes_always_do() {
		let programs = crate::stand_ins::Programs::new("stand-in-codex");
		assert!(!programs.codex_runtime(None).plays_on_stand_in());
		assert!(crate::fake::FakeAgent::default().codex_runtime().plays_on_stand_in());
		assert!(crate::fake::FakeAgent::default().runtime().plays_on_stand_in());
	}

	#[test]
	fn isolated_flag_parses_truthy_env_values_only() {
		for truthy in ["1", "true", "TRUE", " yes "] {
			assert!(is_isolated_flag(Some(truthy)), "{truthy}");
		}
		for falsy in [None, Some(""), Some("0"), Some("false"), Some("no")] {
			assert!(!is_isolated_flag(falsy), "{falsy:?}");
		}
	}
}
