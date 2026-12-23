//! Updating the learner's agent from the setup card, the way it was installed: Claude Code updates
//! itself; Codex through npm or Homebrew, whichever folder it sits in. The update runs as a
//! terminal would run its command, each line it prints is told as it comes, and it has done its
//! job only once the agent says it is new enough.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use gs_base::{fsx, tasks};
use gs_core::spaces::agent_folder::FolderAgent;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::{mpsc, oneshot};

use crate::health::{NODE_DOWNLOAD, at_least, floor, found_version};
use crate::outputs::until_ended;
use crate::process::{AgentEnv, AgentProcess, Launch, binary_name, printed};
use crate::session::Runtime;

const CLAUDE_UPDATE: &str = "claude update";
const CLAUDE_INSTALL_UNIX: &str = "curl -fsSL https://claude.ai/install.sh | bash";
const CLAUDE_INSTALL_WIN: &str = "powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm https://claude.ai/install.ps1 | iex\"";
const CODEX_NPM: &str = "npm install -g @openai/codex@latest";
const CODEX_BREW: &str = "brew upgrade codex";
const CODEX_BREW_INSTALL: &str = "brew install codex";
const AGY_UPDATE: &str = "agy update";
const AGY_INSTALL_UNIX: &str = "curl -fsSL https://antigravity.google/cli/install.sh | bash";
const AGY_INSTALL_WIN: &str = "powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm https://antigravity.google/cli/install.ps1 | iex\"";
/// What the card says when nothing on this computer can install Codex. Node.js brings npm.
const CODEX_NEEDS_NODE: &str = "Installing Codex needs Node.js. Install Node.js, then try again.";
/// How long the install or update may take; Homebrew first updates itself, which can be slow.
const UPDATE_MS: i64 = 10 * 60_000;
/// How long npm or Homebrew may take to say where its folder is, and the agent its version.
const ASK_MS: i64 = 15_000;
/// How many of the last lines of each output are kept to find what went wrong.
const KEPT_LINES: usize = 200;
/// The lines of an npm error that only give a detail of it, by their first word.
const NPM_DETAILS: [&str; 6] = ["code", "syscall", "file", "path", "dest", "errno"];
/// How the lines begin with which npm ends every failed run: they only tell of its log file.
const NPM_LOG: [&str; 3] = ["A complete log of this run", "Log files were not written", "You can rerun the command with"];

/// What an update refused answers while the learner starts the agent with their own command,
/// which godspeed asks nothing of.
const OWN_COMMAND: &str = "godspeed starts this agent with your own command, so it doesn't update it.";

pub enum Update {
	/// `command` runs and `lines` gives each line it prints, closing when it stops printing;
	/// `ended` is Ok once the agent is installed and new enough, else what it said went wrong or why it stopped.
	Running { command: &'static str, lines: mpsc::UnboundedReceiver<String>, ended: oneshot::Receiver<Result<(), String>> },
	/// godspeed can't tell how the agent was installed, or can't run its installer, so the learner
	/// runs `command` themselves.
	Unknown { command: &'static str },
	/// No command could install the agent yet: `reason` says what to install first, from the page
	/// at `link`.
	Missing { reason: &'static str, link: &'static str },
}

impl Runtime {
	pub async fn update(&self) -> Result<Update, String> {
		if self.own_command().is_some() {
			return Err(OWN_COMMAND.to_owned());
		}
		let env = self.env_arc().ok_or("the stand-in agent has no update")?;
		let agent = self.agent();
		let existing = env.find_agent(agent).await.ok();
		let command = match (&existing, agent) {
			(Some(_), FolderAgent::Claude) => CLAUDE_UPDATE,
			(Some(program), FolderAgent::Codex) => match codex_way(&env, program).await {
				Some(command) => command,
				None => return Ok(Update::Unknown { command: CODEX_NPM }),
			},
			(Some(_), FolderAgent::Antigravity) => AGY_UPDATE,
			(None, FolderAgent::Claude) => match script_install_way(&env, CLAUDE_INSTALL_UNIX, CLAUDE_INSTALL_WIN).await {
				Some(command) => command,
				None => return Ok(Update::Unknown { command: if cfg!(windows) { CLAUDE_INSTALL_WIN } else { CLAUDE_INSTALL_UNIX } }),
			},
			(None, FolderAgent::Codex) => {
				let brew = !cfg!(windows) && env.find("brew").await.is_some();
				match codex_install_way(brew, env.has_command("npm").await) {
					Ok(command) => command,
					Err(missing) => return Ok(missing),
				}
			}
			(None, FolderAgent::Antigravity) => match script_install_way(&env, AGY_INSTALL_UNIX, AGY_INSTALL_WIN).await {
				Some(command) => command,
				None => return Ok(Update::Unknown { command: if cfg!(windows) { AGY_INSTALL_WIN } else { AGY_INSTALL_UNIX } }),
			},
		};
		let existing_launch = match existing {
			Some(program) => Some(env.launch(program).await?),
			None => None,
		};
		// A Codex app-server kept for the next session runs the old program, and on Windows
		// keeps its file from being replaced.
		self.forget_connection().await;
		let vars = env.vars().await;
		let (process, stdout, stderr) = AgentProcess::start_reading(&Launch::shell(command), &vars, None)?;
		let (done, ended) = oneshot::channel();
		let (told, lines) = mpsc::unbounded_channel();
		let env_after = env.clone();
		let checked = async move {
			let launch = match existing_launch {
				Some(launch) => launch,
				None => {
					env_after.refresh().await;
					let program = env_after.find_agent(agent).await?;
					env_after.launch(program).await?
				}
			};
			let vars_after = env_after.vars().await;
			new_enough(binary_name(agent), &launch, &vars_after, floor(agent)).await
		};
		tasks::detach("agent update", watch(process, (stdout, stderr), told, checked, done));
		Ok(Update::Running { command, lines, ended })
	}
}

/// How to install an agent that ships official curl/bash (Unix) and PowerShell (Windows) scripts.
/// Returns None if the host lacks the shell helper so the learner sees the command to run
/// themselves instead of a broken shell error.
async fn script_install_way(env: &AgentEnv, unix: &'static str, win: &'static str) -> Option<&'static str> {
	if cfg!(windows) {
		env.find("powershell").await.map(|_| win)
	} else if env.find("curl").await.is_some() && env.find("bash").await.is_some() {
		Some(unix)
	} else {
		None
	}
}

/// How to install Codex when it is not installed yet: with Homebrew when this computer has it, else
/// with npm. With neither, npm's command could not run in a terminal either, so Node.js comes first.
fn codex_install_way(brew: bool, npm: bool) -> Result<&'static str, Update> {
	match (brew, npm) {
		(true, _) => Ok(CODEX_BREW_INSTALL),
		(false, true) => Ok(CODEX_NPM),
		(false, false) => Err(Update::Missing { reason: CODEX_NEEDS_NODE, link: NODE_DOWNLOAD }),
	}
}

/// The command that updates Codex the way it was installed: npm's when it sits in npm's global
/// folder, Homebrew's when in Homebrew's; None when godspeed can't tell.
async fn codex_way(env: &AgentEnv, codex: &Path) -> Option<&'static str> {
	let codex = fsx::real_path(codex)?;
	let vars = env.vars().await;
	if folder("npm root -g", &vars).await.is_some_and(|root| codex.starts_with(root)) {
		return Some(CODEX_NPM);
	}
	if !cfg!(windows)
		&& let Some(prefix) = folder("brew --prefix", &vars).await
		&& ["Cellar", "Caskroom"].iter().any(|dir| codex.starts_with(prefix.join(dir)))
	{
		return Some(CODEX_BREW);
	}
	None
}

/// The folder a command prints, as a real path; None when it can't run or prints none.
async fn folder(line: &str, vars: &[(OsString, OsString)]) -> Option<PathBuf> {
	let out = printed(&Launch::shell(line), &[], vars, ASK_MS).await.ok()?;
	let out = out.trim();
	(!out.is_empty()).then(|| fsx::real_path(Path::new(out))).flatten()
}

/// Ok when the agent now says a version at least `floor`; else what it says.
async fn new_enough(name: &str, launch: &Launch, vars: &[(OsString, OsString)], floor: &str) -> Result<(), String> {
	let found = found_version(launch, vars, ASK_MS, name).await?;
	if at_least(&found, floor) { Ok(()) } else { Err(format!("{name} is still {found}")) }
}

/// Waits for the update to end, or the 10 minutes to pass, then ends it if it still runs (by its
/// own process group or job) and says how it ended. A failure shows the `reason` in its error
/// output, or else in its output (`outputs` is its output, then its error output).
async fn watch(process: AgentProcess, outputs: (ChildStdout, ChildStderr), told: mpsc::UnboundedSender<String>, checked: impl Future<Output = Result<(), String>>, done: oneshot::Sender<Result<(), String>>) {
	let (mut out, mut err) = (VecDeque::new(), VecDeque::new());
	let (kept_out, kept_err) = (&mut out, &mut err);
	let read = async move {
		tokio::join!(read_lines(outputs.0, &told, kept_out), read_lines(outputs.1, &told, kept_err));
	};
	let result = match until_ended(UPDATE_MS, process.run_to_end(), read).await {
		None => Err(format!("the update didn't finish within {} minutes", UPDATE_MS / 60_000)),
		Some(status) => {
			let said = reason(&err).or_else(|| reason(&out));
			match status {
				Ok(status) if status.success() => checked.await.map_err(|why| said.unwrap_or(why)),
				Ok(status) => Err(said.unwrap_or_else(|| format!("the update ended with {status}"))),
				Err(err) => Err(err),
			}
		}
	};
	// Whoever started it may have stopped waiting.
	let _ = done.send(result);
}

/// Tells each line a program prints, and keeps the last ones. A progress line redrawn with carriage
/// returns counts as what it last shows. A letter that is not UTF-8, as Windows PowerShell writes an
/// accent, shows as a replacement sign.
async fn read_lines(out: impl AsyncRead + Unpin, told: &mpsc::UnboundedSender<String>, kept: &mut VecDeque<String>) {
	let mut out = BufReader::new(out);
	let mut bytes = Vec::new();
	loop {
		bytes.clear();
		match out.read_until(b'\n', &mut bytes).await {
			Ok(0) => return,
			Ok(_) => {}
			Err(err) => {
				eprintln!("[agent update] its output could not be read: {err}");
				return;
			}
		}
		let text = String::from_utf8_lossy(&bytes);
		let Some(line) = text.split('\r').map(str::trim).rfind(|part| !part.is_empty()) else { continue };
		// Whoever started it may have stopped listening.
		let _ = told.send(line.to_owned());
		if kept.len() == KEPT_LINES {
			kept.pop_front();
		}
		kept.push_back(line.to_owned());
	}
}

/// The line that names what went wrong. npm says it first and ends with advice and its log file, and
/// PowerShell says it first and ends with where in the script it was. Any other program says it last.
fn reason(lines: &VecDeque<String>) -> Option<String> {
	let says_something = |line: &&String| {
		let is_aside = ["npm notice", "npm warn", "npm WARN"].into_iter().any(|sign| line.starts_with(sign));
		!is_aside && npm_error(line).is_none_or(|words| !words.is_empty() && !NPM_LOG.into_iter().any(|start| words.starts_with(start)))
	};
	let lines: Vec<&String> = lines.iter().filter(says_something).collect();
	let is_detail = |words: &str| words.split_whitespace().next().is_some_and(|first| NPM_DETAILS.contains(&first));
	let npm = lines.iter().find(|line| npm_error(line).is_some_and(|words| !is_detail(words)));
	let is_powershell = lines.iter().any(|line| line.starts_with("+ FullyQualifiedErrorId"));
	let other = if is_powershell { lines.first() } else { lines.last() };
	npm.or(other).map(|line| (*line).clone())
}

/// The words of a line of npm's error, after the sign that older versions of npm write another way.
fn npm_error(line: &str) -> Option<&str> {
	["npm error", "npm ERR!"].into_iter().find_map(|sign| line.strip_prefix(sign)).map(str::trim)
}

#[cfg(all(test, unix))]
mod tests;
