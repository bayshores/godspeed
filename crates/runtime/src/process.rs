//! Starting the learner's agent programs: the environment they get (the app's own variables and
//! any API key taken out, the learner's login-shell PATH put in), finding a program on
//! that PATH (through an npm or pnpm `.cmd` shim on Windows), and a child process whose whole tree
//! ends when godspeed drops it, save for the browser a sign-in opened.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use gs_base::child_env::{self, HOMEBREW_BIN_DIRS, find_in, hide_window, login_shell, program_vars};
use gs_base::{clock, tasks};
use gs_core::spaces::agent_folder::FolderAgent;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::outputs::{drain, until_ended};

/// What the learner reads when a program godspeed starts is not on this computer.
const NO_CODEX: &str = "godspeed couldn't find Codex on this computer.";
pub(crate) const NO_CLAUDE: &str = "godspeed couldn't find Claude Code on this computer.";
const NO_ANTIGRAVITY: &str = "godspeed couldn't find Antigravity on this computer.";
pub(crate) const NO_NODE: &str = "godspeed couldn't find Node.js on this computer.";

/// The executable name for each folder agent (`Antigravity` runs `agy`).
pub(crate) fn binary_name(agent: FolderAgent) -> &'static str {
	match agent {
		FolderAgent::Claude => "claude",
		FolderAgent::Codex => "codex",
		FolderAgent::Antigravity => "agy",
	}
}

/// API keys and pay-per-use cloud credentials the agents would bill instead of the learner's plan;
/// godspeed runs on plans only.
const API_KEYS: [&str; 13] = [
	"ANTHROPIC_API_KEY",
	"OPENAI_API_KEY",
	"CODEX_API_KEY",
	"GEMINI_API_KEY",
	"GOOGLE_API_KEY",
	"GOOGLE_GEMINI_BASE_URL",
	"AGY_ADC_AUTH",
	"GOOGLE_GENAI_USE_VERTEXAI",
	"GOOGLE_GENAI_USE_ENTERPRISE",
	"GOOGLE_APPLICATION_CREDENTIALS",
	"GOOGLE_CLOUD_PROJECT",
	"GOOGLE_CLOUD_LOCATION",
	"GOOGLE_CLOUD_QUOTA_PROJECT",
];

/// Environment variables for `agy` runtime, health, and login processes (never used on `agy update`):
/// disables background auto-updater lock contention.
pub(crate) fn antigravity_vars(vars: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
	let mut out: Vec<_> = vars.iter().filter(|(key, _)| !key.eq_ignore_ascii_case("AGY_CLI_DISABLE_AUTO_UPDATE")).cloned().collect();
	out.push(("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()));
	out
}

/// The agent's environment: what any program gets (`program_vars`), less godspeed's own
/// (`GODSPEED_`) and any API key.
fn agent_vars(base: impl IntoIterator<Item = (OsString, OsString)>, os: &str) -> Vec<(OsString, OsString)> {
	let dropped = |key: &str| {
		let upper = key.to_ascii_uppercase();
		upper.starts_with("GODSPEED_") || API_KEYS.contains(&upper.as_str())
	};
	program_vars(base, os).into_iter().filter(|(key, _)| !key.to_str().is_some_and(dropped)).collect()
}

/// Marks the PATH in the login shell's output, which may also hold what the learner's profile
/// prints.
const PATH_MARK: &str = "__GODSPEED_PATH__";

/// A profile that waits for input must not hold the agent's start for long, while slow shell
/// profiles (nvm, brew, keychain helpers) under load need more than a few seconds.
const PROBE_MS: i64 = 10_000;

/// Wait before trying a failed login-shell PATH probe again, so one turn or health check does not
/// repeat a timed-out probe while later turns still recover without restarting the app.
const RETRY_PROBE_MS: i64 = 30_000;

fn marked_path(output: &str) -> Option<&str> {
	let start = output.find(PATH_MARK)? + PATH_MARK.len();
	let end = output[start..].find(PATH_MARK)? + start;
	Some(&output[start..end]).filter(|path| !path.is_empty())
}

/// The PATH the learner's login shell sets up, as a terminal would have it: an app opened from
/// the Dock gets only the system's folders.
async fn login_path(vars: &[(OsString, OsString)], os: &str) -> Result<String, String> {
	let shell = vars.iter().find(|(key, _)| key == "SHELL").and_then(|(_, value)| value.to_str()).unwrap_or_default();
	let args = ["-l", "-i", "-c", &format!("printf '{PATH_MARK}%s{PATH_MARK}' \"$PATH\"")].map(OsString::from);
	let launch = Launch { program: login_shell(shell, os).into(), args: args.into() };
	let (_, stdout) = collect_output(AgentProcess::start_apart(&launch, vars), PROBE_MS).await.ok_or("it took too long")??;
	marked_path(&stdout).map(str::to_owned).ok_or_else(|| "it printed no PATH".to_owned())
}

/// A variable's value, whatever the letter case of its name: Windows writes `Path`.
pub fn env_value(vars: &[(OsString, OsString)], name: &str) -> Option<String> {
	vars.iter()
		.find(|(key, _)| key.to_str().is_some_and(|key| key.eq_ignore_ascii_case(name)))
		.map(|(_, value)| value.to_string_lossy().into_owned())
}

/// Folders searched after `PATH` on Unix: `~/.local/bin` (where Claude Code's native installer
/// puts `claude`) and Homebrew's prefixes. `HOME` is read from `vars` so fixed test environments
/// stay isolated from the developer's home folder.
fn extra_bin_dirs(vars: &[(OsString, OsString)]) -> Vec<String> {
	let mut dirs = Vec::new();
	if let Some(home) = env_value(vars, "HOME").filter(|home| !home.is_empty()) {
		dirs.push(format!("{}/.local/bin", home.trim_end_matches('/')));
	}
	dirs.extend(HOMEBREW_BIN_DIRS.iter().map(|dir| (*dir).to_owned()));
	dirs
}

/// Folders searched after `PATH` on Windows: `%USERPROFILE%\.local\bin` (where Claude Code's
/// native PowerShell installer puts `claude.exe`), `%LOCALAPPDATA%\agy\bin` (where Antigravity's
/// installer puts `agy.exe`), and the folders of Node.js's installer and of npm's own installs.
fn win_extra_bin_dirs(vars: &[(OsString, OsString)]) -> Vec<String> {
	let mut dirs = Vec::new();
	if let Some(profile) = env_value(vars, "USERPROFILE").filter(|profile| !profile.is_empty()) {
		dirs.push(format!("{}\\.local\\bin", profile.trim_end_matches(['\\', '/'])));
	}
	if let Some(local) = env_value(vars, "LOCALAPPDATA").filter(|local| !local.is_empty()) {
		dirs.push(format!("{}\\agy\\bin", local.trim_end_matches(['\\', '/'])));
	}
	for (name, folder) in [("ProgramFiles", "nodejs"), ("APPDATA", "npm")] {
		if let Some(base) = env_value(vars, name).filter(|base| !base.is_empty()) {
			dirs.push(format!("{}\\{folder}", base.trim_end_matches(['\\', '/'])));
		}
	}
	dirs
}

/// Appends the fallback folders missing from `PATH`, so child processes also find tools in
/// `~/.local/bin` or Homebrew when the login-shell probe fails, and on Windows, where a running
/// app keeps the `PATH` it started with, Node.js and npm installed since.
fn with_fallback_path(vars: &mut Vec<(OsString, OsString)>, os: &str) {
	let (separator, extras) = if os == "windows" { (";", win_extra_bin_dirs(vars)) } else { (":", extra_bin_dirs(vars)) };
	let current = env_value(vars, "PATH").unwrap_or_default();
	let mut parts: Vec<String> = current.split(separator).filter(|dir| !dir.is_empty()).map(str::to_owned).collect();
	for dir in extras {
		if !parts.iter().any(|existing| existing == &dir) {
			parts.push(dir);
		}
	}
	if parts.is_empty() {
		return;
	}
	let joined = parts.join(separator);
	vars.retain(|(key, _)| !key.to_str().is_some_and(|key| key.eq_ignore_ascii_case("PATH")));
	vars.push(("PATH".into(), joined.into()));
}

/// How to start a program: itself, Node with a script, or the learner's own command.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
	pub program: PathBuf,
	pub args: Vec<OsString>,
}

impl Launch {
	/// A command line run by the system's shell as a terminal would run it: the learner's own
	/// start command (such as `standardcompute launch codex -- app-server`), or an update, whose
	/// npm is on Windows a `.cmd` file only cmd can run.
	pub fn shell(line: &str) -> Launch {
		if cfg!(windows) {
			let cmd = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
			// `/s` takes the outer quotes off and runs the rest as written.
			return Launch { program: cmd.into(), args: vec!["/d".into(), "/s".into(), "/c".into(), format!("\"{line}\"").into()] };
		}
		Launch { program: "/bin/sh".into(), args: vec!["-c".into(), line.into()] }
	}
}

type Vars = Arc<[(OsString, OsString)]>;

#[derive(Default)]
enum EnvCache {
	#[default]
	Unset,
	/// `terminal_path` is the login shell's own `PATH`: None on Windows, which has no such shell.
	Ready { vars: Vars, terminal_path: Option<String> },
	Fallback { vars: Vars, failed_at: i64 },
	#[cfg(any(test, feature = "fake"))]
	Fixed(Vars),
}

impl EnvCache {
	/// The login shell's own `PATH`, while the shell's answer is held.
	fn terminal_path(&self) -> Option<String> {
		match self {
			EnvCache::Ready { terminal_path, .. } => terminal_path.clone(),
			_ => None,
		}
	}
}

/// The environment every agent program starts with. The login shell is asked on first use; a
/// successful read is kept until `refresh`, while a failed one falls back and tries again later.
#[derive(Default)]
pub struct AgentEnv {
	cache: Mutex<EnvCache>,
	/// The variables a test starts from instead of the app's own.
	#[cfg(test)]
	base: Option<Vec<(OsString, OsString)>>,
}

impl AgentEnv {
	pub async fn vars(&self) -> Vars {
		let os = std::env::consts::OS;
		self.resolve_with(os, clock::now_ms, || self.base(os), |vars, os| async move { login_path(&vars, &os).await }).await
	}

	fn base(&self, os: &str) -> Vec<(OsString, OsString)> {
		#[cfg(test)]
		if let Some(base) = &self.base {
			return base.clone();
		}
		agent_vars(std::env::vars_os(), os)
	}

	async fn resolve_with<F, Fut>(&self, os: &str, now: impl Fn() -> i64, base: impl FnOnce() -> Vec<(OsString, OsString)>, probe: F) -> Vars
	where
		F: FnOnce(Vec<(OsString, OsString)>, String) -> Fut,
		Fut: Future<Output = Result<String, String>>,
	{
		let mut cache = self.cache.lock().await;
		match &*cache {
			EnvCache::Ready { vars, .. } => return vars.clone(),
			#[cfg(any(test, feature = "fake"))]
			EnvCache::Fixed(vars) => return vars.clone(),
			EnvCache::Fallback { vars, failed_at } if now().saturating_sub(*failed_at) < RETRY_PROBE_MS => return vars.clone(),
			EnvCache::Unset | EnvCache::Fallback { .. } => {}
		}
		let mut vars = base();
		// Windows apps get the account's PATH, and there is no login shell to ask.
		if os == "windows" {
			with_fallback_path(&mut vars, os);
			let ready: Vars = Arc::from(vars);
			*cache = EnvCache::Ready { vars: ready.clone(), terminal_path: None };
			return ready;
		}
		match probe(vars.clone(), os.to_owned()).await {
			Ok(path) => {
				vars.retain(|(key, _)| !key.to_str().is_some_and(|key| key.eq_ignore_ascii_case("PATH")));
				vars.push(("PATH".into(), path.clone().into()));
				with_fallback_path(&mut vars, os);
				let ready: Vars = Arc::from(vars);
				*cache = EnvCache::Ready { vars: ready.clone(), terminal_path: Some(path) };
				ready
			}
			Err(err) => {
				eprintln!("[agent-env] the login shell's PATH could not be read ({err}), so the app's own is used");
				with_fallback_path(&mut vars, os);
				let fallback: Vars = Arc::from(vars);
				*cache = EnvCache::Fallback { vars: fallback.clone(), failed_at: now() };
				fallback
			}
		}
	}

	/// The folders the learner's terminal searches for a command, `:` between them. On the Mac a
	/// terminal starts a login shell, so it is that shell's own `PATH`, without the folders `vars`
	/// adds for the agent: None while the shell could not be asked. Elsewhere a terminal takes the
	/// desktop session's `PATH` as the app did, which a folder a login shell would add may not be
	/// in yet.
	pub(crate) async fn terminal_path(&self) -> Option<String> {
		self.terminal_path_on(std::env::consts::OS).await
	}

	async fn terminal_path_on(&self, os: &str) -> Option<String> {
		if os != "macos" {
			return std::env::var("PATH").ok();
		}
		// Only the shell's first answer is waited for. One that failed is asked again by the next
		// agent start, never by a look at the answer.
		if matches!(*self.cache.lock().await, EnvCache::Unset) {
			self.vars().await;
		}
		self.cache.lock().await.terminal_path()
	}

	/// Whether a login shell's answer is held, which a program installed since may have outdated.
	pub(crate) async fn is_ready(&self) -> bool {
		matches!(*self.cache.lock().await, EnvCache::Ready { .. })
	}

	/// Asks the login shell again, so a program installed into a folder that is new to the shell's
	/// `PATH` is found without restarting. True when the environment changed. A shell that does not
	/// answer leaves the one held, and programs may start on that one meanwhile. Fixed test
	/// environments stay untouched.
	pub(crate) async fn refresh(&self) -> bool {
		#[cfg(any(test, feature = "fake"))]
		if matches!(*self.cache.lock().await, EnvCache::Fixed(_)) {
			return false;
		}
		let fresh = AgentEnv {
			cache: Mutex::default(),
			#[cfg(test)]
			base: self.base.clone(),
		};
		let vars = fresh.vars().await;
		let found = fresh.cache.into_inner();
		if !matches!(found, EnvCache::Ready { .. }) {
			return false;
		}
		let mut cache = self.cache.lock().await;
		let changed = !matches!(&*cache, EnvCache::Ready { vars: held, .. } if *held == vars);
		*cache = found;
		changed
	}

	/// `vars` for a look at the programs on its `PATH`, which `has_all` answers. When one is
	/// missing, the learner may have installed it since the login shell gave the answer held, so the
	/// shell is asked again.
	pub(crate) async fn vars_with(&self, has_all: impl Fn(&[(OsString, OsString)]) -> bool) -> Vars {
		let held = self.is_ready().await;
		let vars = self.vars().await;
		if held && !has_all(&vars) && self.refresh().await { self.vars().await } else { vars }
	}

	/// A program on the agent's PATH, then in `~/.local/bin` and Homebrew's folders on Unix, or the
	/// folders of `win_extra_bin_dirs` on Windows. On Windows an npm or pnpm install is a `.cmd`
	/// shim, which only cmd can run, so the program it runs is returned instead.
	pub async fn find(&self, name: &str) -> Option<PathBuf> {
		let file = command_file(name, &self.vars().await, std::env::consts::OS)?;
		let shim = file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"));
		if shim { shim_program(&file) } else { Some(file) }
	}

	/// Whether `Launch::shell` can run `name`. The `npm.cmd` that comes with Node.js is no shim, so
	/// `find` has no program to give for it, yet cmd runs it.
	pub(crate) async fn has_command(&self, name: &str) -> bool {
		command_file(name, &self.vars().await, std::env::consts::OS).is_some()
	}

	/// The agent's own program, or the words that say it is not on this computer.
	pub(crate) async fn find_agent(&self, agent: FolderAgent) -> Result<PathBuf, &'static str> {
		let missing = match agent {
			FolderAgent::Claude => NO_CLAUDE,
			FolderAgent::Codex => NO_CODEX,
			FolderAgent::Antigravity => NO_ANTIGRAVITY,
		};
		self.find(binary_name(agent)).await.ok_or(missing)
	}

	/// How to start `program`: a Node script (what an npm shim on Windows may run) runs with Node.
	pub async fn launch(&self, program: PathBuf) -> Result<Launch, String> {
		let script = program.extension().and_then(OsStr::to_str).is_some_and(|ext| ["js", "mjs", "cjs"].contains(&ext));
		if !script {
			return Ok(Launch { program, args: Vec::new() });
		}
		let node = self.find("node").await.ok_or(NO_NODE)?;
		Ok(Launch { program: node, args: vec![program.into()] })
	}
}

/// Drains both outputs of a program that was `started`, and returns its exit status and what it
/// printed to stdout within `ms`. Its end, a timeout or a drop kills the whole process tree, so a
/// program it left running does not hold up the answer.
async fn collect_output(started: Result<Reading, String>, ms: i64) -> Option<Result<(std::process::ExitStatus, String), String>> {
	let (process, stdout, stderr) = match started {
		Ok(started) => started,
		Err(err) => return Some(Err(err)),
	};
	let mut out = Vec::new();
	let read = async {
		tokio::join!(drain(stdout, |chunk| out.extend_from_slice(chunk)), drain(stderr, |_| ()));
	};
	let status = until_ended(ms, process.run_to_end(), read).await?;
	Some(status.map(|status| (status, String::from_utf8_lossy(&out).into_owned())))
}

/// What a program prints with `args`, along with its exit status, within `ms`. Its input is closed.
pub(crate) async fn printed_status(launch: &Launch, args: &[&str], vars: &[(OsString, OsString)], ms: i64) -> Result<(std::process::ExitStatus, String), String> {
	let name = Path::new(&launch.program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
	let said = format!("{name} {}", args.join(" "));
	let mut full = launch.clone();
	full.args.extend(args.iter().map(OsString::from));
	collect_output(AgentProcess::start_reading(&full, vars, None), ms)
		.await
		.ok_or_else(|| format!("{said} took too long"))?
		.map_err(|err| format!("{said}: {err}"))
}

/// What a program prints with `args`, whatever its exit code, within `ms`. Its input is closed.
pub(crate) async fn printed(launch: &Launch, args: &[&str], vars: &[(OsString, OsString)], ms: i64) -> Result<String, String> {
	printed_status(launch, args, vars, ms).await.map(|(_, out)| out)
}

/// `launch` with `vars` as its whole environment, its outputs piped, ended when dropped.
fn command(launch: &Launch, vars: &[(OsString, OsString)], stdin: Stdio) -> Command {
	let mut command = Command::new(&launch.program);
	add_args(&mut command, launch);
	command.env_clear().envs(vars.iter().map(|(key, value)| (key, value)));
	command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
	hide_window(&mut command);
	command
}

/// The file a command line on `os` runs for `name`: on Windows an `.exe`, else a `.cmd` file.
fn command_file(name: &str, vars: &[(OsString, OsString)], os: &str) -> Option<PathBuf> {
	let path = env_value(vars, "PATH");
	let extras = if os == "windows" { win_extra_bin_dirs(vars) } else { extra_bin_dirs(vars) };
	let refs: Vec<&str> = extras.iter().map(String::as_str).collect();
	if os != "windows" {
		return find_in(name, path.as_deref(), &refs, &|_| true);
	}
	// npm also writes an extensionless shell script beside its shims, which Windows cannot run.
	let exe = |file: &Path| file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
	find_in(name, path.as_deref(), &refs, &exe).or_else(|| find_in(&format!("{name}.cmd"), path.as_deref(), &refs, &|_| true))
}

/// The program a `.cmd` shim runs, which the shim names last by its path from the shim's own
/// folder: npm writes `"%dp0%\<path>"`, and pnpm `"%~dp0\<path>"`.
fn shim_target(text: &str, dir: &Path) -> Option<PathBuf> {
	const STARTS: [&str; 2] = ["\"%dp0%\\", "\"%~dp0\\"];
	let start = STARTS.iter().filter_map(|start| Some(text.rfind(*start)? + start.len())).max()?;
	let end = text[start..].find('"')? + start;
	Some(text[start..end].split('\\').filter(|part| !part.is_empty()).fold(dir.to_path_buf(), |path, part| path.join(part)))
}

fn shim_program(shim: &Path) -> Option<PathBuf> {
	let text = std::fs::read_to_string(shim).ok()?;
	shim_target(&text, shim.parent()?).filter(|target| target.is_file())
}

/// What becomes of the programs a program started, once it has ended or is dropped.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftRunning {
	/// They end with it.
	Ends,
	/// They live on: a sign-in may have started the learner's browser.
	Stays,
}

/// A running agent program. Dropping it ends the program and everything it started, unless that
/// stays: on macOS and Linux it leads its own process group, on Windows a job object holds it.
pub(crate) struct AgentProcess {
	child: Child,
	/// The leader of the group to end, none when what it started stays.
	#[cfg(unix)]
	pid: Option<u32>,
	#[cfg(windows)]
	_job: Option<win32job::Job>,
}

/// A program started with its input closed, and its two outputs.
type Reading = (AgentProcess, ChildStdout, ChildStderr);

/// `command`, to start in a session of its own, which also makes it lead its process group.
#[cfg(unix)]
#[expect(unsafe_code, reason = "what runs between fork and exec may only make system calls, which the compiler cannot check")]
fn in_own_session(mut command: Command) -> Command {
	// SAFETY: the closure makes one system call and allocates nothing.
	unsafe {
		command.pre_exec(|| Ok(rustix::process::setsid().map(drop)?));
	}
	command
}

impl AgentProcess {
	/// Starts `launch` with `vars` as its whole environment, its output piped and its input piped
	/// or closed. It runs from `folder`, or from the app's own folder without one.
	fn spawn(launch: &Launch, vars: &[(OsString, OsString)], stdin: Stdio, folder: Option<&Path>, left: LeftRunning) -> Result<(AgentProcess, Option<ChildStdin>, ChildStdout, ChildStderr), String> {
		let mut command = command(launch, vars, stdin);
		if let Some(folder) = folder {
			command.current_dir(folder);
		}
		#[cfg(unix)]
		command.process_group(0);
		AgentProcess::run(launch, command, left)
	}

	/// Starts `command`, made from `launch`, and holds its whole tree unless what it started stays.
	fn run(launch: &Launch, mut command: Command, left: LeftRunning) -> Result<(AgentProcess, Option<ChildStdin>, ChildStdout, ChildStderr), String> {
		#[cfg(windows)]
		let job = (left == LeftRunning::Ends).then(make_job).transpose()?;
		let mut child = child_env::start(&mut command).map_err(|err| format!("cannot start {}: {err}", launch.program.display()))?;
		#[cfg(windows)]
		let job = job.map(|job| hold(&mut child, job)).transpose()?.flatten();
		let (stdin, Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
			return Err(format!("{} started without its pipes", launch.program.display()));
		};
		let process = AgentProcess {
			#[cfg(unix)]
			pid: child.id().filter(|_| left == LeftRunning::Ends),
			child,
			#[cfg(windows)]
			_job: job,
		};
		Ok((process, stdin, stdout, stderr))
	}

	/// Starts `launch` with `vars` as its whole environment; what it writes to stderr is logged
	/// under `label`.
	pub fn start(label: &'static str, launch: &Launch, vars: &[(OsString, OsString)]) -> Result<(AgentProcess, ChildStdin, ChildStdout), String> {
		let (process, stdin, stdout, stderr) = AgentProcess::spawn(launch, vars, Stdio::piped(), None, LeftRunning::Ends)?;
		let stdin = stdin.ok_or_else(|| format!("{label} started without its input"))?;
		tasks::detach(label, async move {
			let mut lines = BufReader::new(stderr).lines();
			while let Ok(Some(line)) = lines.next_line().await {
				eprintln!("[{label}] {line}");
			}
		});
		Ok((process, stdin, stdout))
	}

	/// Starts `launch` with `vars` as its whole environment and returns stdin, stdout, and stderr.
	pub fn start_both(label: &'static str, launch: &Launch, vars: &[(OsString, OsString)], left: LeftRunning) -> Result<(AgentProcess, ChildStdin, ChildStdout, ChildStderr), String> {
		let (process, stdin, stdout, stderr) = AgentProcess::spawn(launch, vars, Stdio::piped(), None, left)?;
		let stdin = stdin.ok_or_else(|| format!("{label} started without its input"))?;
		Ok((process, stdin, stdout, stderr))
	}

	/// Starts `launch` with its input closed, from `folder` when given, and gives both its outputs.
	pub fn start_reading(launch: &Launch, vars: &[(OsString, OsString)], folder: Option<&Path>) -> Result<Reading, String> {
		let (process, _, stdout, stderr) = AgentProcess::spawn(launch, vars, Stdio::null(), folder, LeftRunning::Ends)?;
		Ok((process, stdout, stderr))
	}

	/// Starts `launch`, an interactive shell, away from any terminal. In the session of the terminal
	/// the app was started from, the shell would stop until that terminal gave it the keyboard.
	fn start_apart(launch: &Launch, vars: &[(OsString, OsString)]) -> Result<Reading, String> {
		let command = command(launch, vars, Stdio::null());
		#[cfg(unix)]
		let command = in_own_session(command);
		let (process, _, stdout, stderr) = AgentProcess::run(launch, command, LeftRunning::Ends)?;
		Ok((process, stdout, stderr))
	}

	/// The program's process id, until its end was waited for.
	pub fn id(&self) -> Option<u32> {
		self.child.id()
	}

	/// Waits for the program to end, and says how it ended.
	pub async fn ended(&mut self) -> String {
		match self.status().await {
			Ok(status) => status.to_string(),
			Err(err) => err,
		}
	}

	/// Waits for the program to end.
	pub async fn status(&mut self) -> Result<std::process::ExitStatus, String> {
		self.child.wait().await.map_err(|err| format!("its end could not be read: {err}"))
	}

	/// Waits for the program to end, then drops it, which ends what it left running unless that
	/// stays: it may still hold the program's outputs open.
	pub(crate) async fn run_to_end(mut self) -> Result<std::process::ExitStatus, String> {
		self.status().await
	}
}

impl Drop for AgentProcess {
	fn drop(&mut self) {
		#[cfg(unix)]
		kill_group(self.pid);
	}
}

/// Ends the process group that `leader` leads.
#[cfg(unix)]
pub(crate) fn kill_group(leader: Option<u32>) {
	// Never 1: kill(-1) reaches every process of the account.
	if let Some(pid) = leader.and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 1).and_then(rustix::process::Pid::from_raw) {
		// A group that already ended is no error.
		let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
	}
}

/// Windows has no process groups. A quit there drops the services' runtime, which ends the programs.
#[cfg(not(unix))]
pub(crate) fn kill_group(_leader: Option<u32>) {}

/// cmd does not split its command line the way other Windows programs do, so it gets its
/// arguments as written (see `Launch::shell`).
#[cfg(windows)]
fn add_args(command: &mut Command, launch: &Launch) {
	let cmd = launch.program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"));
	for arg in &launch.args {
		if cmd {
			command.raw_arg(arg);
		} else {
			command.arg(arg);
		}
	}
}

#[cfg(not(windows))]
fn add_args(command: &mut Command, launch: &Launch) {
	command.args(&launch.args);
}

/// A job configured to end every assigned process when its handle closes.
#[cfg(windows)]
fn make_job() -> Result<win32job::Job, String> {
	let failed = |err: win32job::JobError| format!("cannot hold the agent's processes: {err}");
	win32job::Job::create_with_limit_info(win32job::ExtendedLimitInfo::new().limit_kill_on_job_close()).map_err(failed)
}

/// Assigns `child` to `job`, returning `None` when a short-lived probe already exited before assignment.
#[cfg(windows)]
fn hold(child: &mut Child, job: win32job::Job) -> Result<Option<win32job::Job>, String> {
	let failed = |err: win32job::JobError| format!("cannot hold the agent's processes: {err}");
	let Some(handle) = child.raw_handle() else {
		return if matches!(child.try_wait(), Ok(Some(_))) { Ok(None) } else { Err("cannot hold the agent's processes: no process handle".to_owned()) };
	};
	match job.assign_process(handle as isize) {
		Ok(()) => Ok(Some(job)),
		Err(_) if matches!(child.try_wait(), Ok(Some(_))) => Ok(None),
		Err(err) => Err(failed(err)),
	}
}

#[cfg(any(test, feature = "fake"))]
impl AgentEnv {
	/// An environment that is not read from the app's, for tests with stand-in programs.
	pub fn fixed(vars: Vec<(OsString, OsString)>) -> AgentEnv {
		AgentEnv {
			cache: Mutex::new(EnvCache::Fixed(Arc::from(vars))),
			#[cfg(test)]
			base: None,
		}
	}

	/// An environment that asks the login shell `vars` names, and starts from `vars`.
	#[cfg(all(test, unix))]
	pub(crate) fn asking(vars: Vec<(OsString, OsString)>) -> AgentEnv {
		AgentEnv { cache: Mutex::default(), base: Some(vars) }
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
		pairs.iter().map(|(key, value)| (OsString::from(key), OsString::from(value))).collect()
	}

	/// Whether the process `pid` ends within 5 seconds.
	#[cfg(unix)]
	async fn ends(pid: i32) -> bool {
		let pid = rustix::process::Pid::from_raw(pid).unwrap();
		let gone = async {
			while rustix::process::test_kill_process(pid).is_ok() {
				clock::sleep(20).await;
			}
		};
		clock::within(5_000, gone).await.is_some()
	}

	#[test]
	fn the_agent_gets_the_apps_environment_without_godspeeds_variables_or_an_api_key() {
		let base = vars(&[
			("PATH", "/usr/bin"),
			("LH_DATA_DIR", "/secret"),
			("TAURI_ENV_DEBUG", "1"),
			("GODSPEED_MCP_URL", "http://x"),
			("godspeed_terminal", "x"),
			("ANTHROPIC_API_KEY", "sk"),
			("OPENAI_API_KEY", "sk"),
			("codex_api_key", "sk"),
			("GEMINI_API_KEY", "gk"),
			("GOOGLE_API_KEY", "gk"),
			("GOOGLE_GEMINI_BASE_URL", "https://x"),
			("AGY_ADC_AUTH", "1"),
			("GOOGLE_GENAI_USE_VERTEXAI", "true"),
			("GOOGLE_GENAI_USE_ENTERPRISE", "true"),
			("GOOGLE_APPLICATION_CREDENTIALS", "/tmp/creds.json"),
			("GOOGLE_CLOUD_PROJECT", "proj"),
			("GOOGLE_CLOUD_LOCATION", "us-central1"),
			("GOOGLE_CLOUD_QUOTA_PROJECT", "quota"),
			("ANTHROPIC_MODEL", "m"),
			("APPDIR", "/tmp/.mount_g"),
			("PYTHONHOME", "/tmp/.mount_g/usr/"),
			("HOME", "/h"),
		]);
		let kept = |os: &str| agent_vars(base.clone(), os).into_iter().map(|(key, _)| key.into_string().unwrap()).collect::<Vec<_>>();
		assert_eq!(kept("linux"), ["PATH", "ANTHROPIC_MODEL", "HOME"]);
		assert_eq!(kept("macos"), ["PATH", "ANTHROPIC_MODEL", "APPDIR", "PYTHONHOME", "HOME"], "only Linux runs from an AppImage");
	}

	#[test]
	fn the_path_is_read_between_its_marks_whatever_the_profile_prints() {
		assert_eq!(marked_path(&format!("Welcome back!\n{PATH_MARK}/a:/b{PATH_MARK}")), Some("/a:/b"));
		assert_eq!(marked_path(&format!("{PATH_MARK}{PATH_MARK}")), None);
		assert_eq!(marked_path("no marks"), None);
	}

	/// The test program runs itself once more under `script`, which gives it a terminal of its own.
	#[cfg(unix)]
	#[tokio::test]
	async fn a_login_shell_gives_its_path_to_an_app_started_from_a_terminal() {
		const IN_TERMINAL: &str = "GS_TEST_IN_TERMINAL";
		const NAME: &str = "process::tests::a_login_shell_gives_its_path_to_an_app_started_from_a_terminal";
		let mac = cfg!(target_os = "macos");
		if std::env::var_os(IN_TERMINAL).is_some() {
			let shell = if mac { "/bin/zsh" } else { "/bin/bash" };
			let env = vars(&[("SHELL", shell), ("PATH", "/usr/bin:/bin"), ("HOME", "/nonexistent-gs-runtime")]);
			login_path(&env, std::env::consts::OS).await.unwrap();
			return;
		}
		let exe = std::env::current_exe().unwrap();
		let mut script = Command::new("script");
		if mac {
			script.args(["-q", "/dev/null"]).arg(exe).args([NAME, "--exact"]);
		} else {
			script.args(["-qec", &format!("'{}' {NAME} --exact", exe.display()), "/dev/null"]);
		}
		script.env(IN_TERMINAL, "1").stdin(Stdio::null()).kill_on_drop(true);
		let out = clock::within(PROBE_MS * 3, script.output()).await.unwrap().unwrap();
		let said = String::from_utf8_lossy(&out.stdout);
		assert!(out.status.success() && said.contains("1 passed"), "{said}");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_login_shell_gives_its_path() {
		let path = login_path(&vars(&[("SHELL", "/bin/sh"), ("PATH", "/usr/bin:/bin"), ("HOME", "/nonexistent-gs-runtime")]), std::env::consts::OS).await.unwrap();
		assert!(path.contains("/bin"), "{path}");
	}

	#[test]
	fn an_npm_shim_is_followed_to_the_program_it_runs() {
		// What npm's cmd-shim writes for a native program and for a Node script.
		let native = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n";
		let script = "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";
		let dir = Path::new("/npm");
		assert_eq!(shim_target(native, dir), Some(dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe")));
		assert_eq!(shim_target(script, dir), Some(dir.join("node_modules").join("@openai").join("codex").join("bin").join("codex.js")), "the program, not the Node it may run with");
		assert_eq!(shim_target("@echo off\r\nclaude %*\r\n", dir), None);
	}

	#[test]
	fn a_pnpm_shim_is_followed_to_the_program_it_runs() {
		// What pnpm writes for a Node script and for a native program.
		let script = "@SETLOCAL\r\n@IF NOT DEFINED NODE_PATH (\r\n  @SET \"NODE_PATH=C:\\pnpm\\global\\5\\node_modules\"\r\n)\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\..\\global\\codex\\bin\\codex.js\" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\..\\global\\codex\\bin\\codex.js\" %*\r\n)\r\n";
		let native = "@SETLOCAL\r\n@\"%~dp0\\..\\global\\claude-code\\bin\\claude.exe\"   %*\r\n";
		let dir = Path::new("/pnpm");
		let global = dir.join("..").join("global");
		assert_eq!(shim_target(script, dir), Some(global.join("codex").join("bin").join("codex.js")), "the program, not the Node it may run with");
		assert_eq!(shim_target(native, dir), Some(global.join("claude-code").join("bin").join("claude.exe")));
	}

	#[tokio::test]
	async fn the_npm_that_comes_with_node_is_a_command_though_it_is_no_shim() {
		let dir = std::env::temp_dir().join(format!("gs-runtime-node-npm-{}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		let add = |name: &str, text: &str| {
			let file = dir.join(name);
			gs_base::fsx::write_text_atomic(&file, text).unwrap();
			#[cfg(unix)]
			std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
			file
		};
		let path = vars(&[("PATH", dir.to_str().unwrap())]);
		add("npm", "#!/usr/bin/env bash\n");
		assert_eq!(command_file("npm", &path, "windows"), None, "Windows cannot run the shell script beside it");
		let npm = add(
			"npm.cmd",
			"@ECHO OFF\r\nSETLOCAL\r\nSET \"NODE_EXE=%~dp0\\node.exe\"\r\nSET \"NPM_CLI_JS=%~dp0\\node_modules\\npm\\bin\\npm-cli.js\"\r\n\"%NODE_EXE%\" \"%NPM_CLI_JS%\" %*\r\n",
		);
		assert_eq!(command_file("npm", &path, "windows"), Some(npm.clone()));
		assert_eq!(shim_program(&npm), None, "it names no program to start by itself");
		assert!(AgentEnv::fixed(path).has_command("npm").await);
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_node_script_starts_with_node_and_a_program_by_itself() {
		use std::os::unix::fs::PermissionsExt;
		let dir = std::env::temp_dir().join(format!("gs-runtime-launch-{}", std::process::id()));
		std::fs::create_dir_all(&dir).unwrap();
		let node = dir.join("node");
		gs_base::fsx::write_text_atomic(&node, "#!/bin/sh\n").unwrap();
		std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
		let env = AgentEnv::fixed(vars(&[("PATH", dir.to_str().unwrap())]));
		let program = PathBuf::from("/x/codex");
		assert_eq!(env.launch(program.clone()).await.unwrap(), Launch { program, args: Vec::new() });
		assert_eq!(env.launch("/x/codex.js".into()).await.unwrap(), Launch { program: node, args: vec!["/x/codex.js".into()] });
		std::fs::remove_dir_all(dir).unwrap();
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_command_line_runs_as_a_terminal_runs_it() {
		let launch = Launch::shell("printf '%s|' launch codex -- app-server");
		let (_process, _stdin, stdout) = AgentProcess::start("test launcher", &launch, &vars(&[("PATH", "/usr/bin:/bin")])).unwrap();
		let printed = BufReader::new(stdout).lines().next_line().await.unwrap().unwrap();
		assert_eq!(printed, "launch|codex|--|app-server|");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn dropping_a_process_ends_everything_it_started() {
		let launch = Launch { program: "/bin/sh".into(), args: vec!["-c".into(), "sleep 30 & echo $!; wait".into()] };
		let (process, _stdin, stdout) = AgentProcess::start("test sleeper", &launch, &vars(&[("PATH", "/usr/bin:/bin")])).unwrap();
		let child = BufReader::new(stdout).lines().next_line().await.unwrap().unwrap().parse::<i32>().unwrap();
		assert!(rustix::process::test_kill_process(rustix::process::Pid::from_raw(child).unwrap()).is_ok());
		drop(process);
		assert!(ends(child).await, "the shell's own child ended with it");
	}

	#[test]
	fn fallback_path_appends_user_local_bin_and_homebrew_without_duplicates() {
		let mut env = vars(&[("HOME", "/Users/ada"), ("PATH", "/usr/bin:/opt/homebrew/bin:/bin")]);
		with_fallback_path(&mut env, "macos");
		assert_eq!(env_value(&env, "PATH").as_deref(), Some("/usr/bin:/opt/homebrew/bin:/bin:/Users/ada/.local/bin:/usr/local/bin"));
	}

	#[tokio::test]
	async fn a_windows_path_holds_the_folders_of_node_and_npm_before_they_are_installed() {
		let base = || vars(&[("Path", r"C:\Windows;C:\Program Files\nodejs"), ("ProgramFiles", r"C:\Program Files"), ("APPDATA", r"C:\Users\ada\AppData\Roaming\")]);
		let env = AgentEnv::default();
		let ready = env.resolve_with("windows", || 0, base, |_, _| async { Err("Windows has no login shell to ask".to_owned()) }).await;
		assert_eq!(env_value(&ready, "PATH").as_deref(), Some(r"C:\Windows;C:\Program Files\nodejs;C:\Users\ada\AppData\Roaming\npm"));
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn find_checks_home_local_bin_when_path_only_has_system_dirs() {
		use std::os::unix::fs::PermissionsExt;
		let home = std::env::temp_dir().join(format!("gs-runtime-local-bin-{}", std::process::id()));
		let local_bin = home.join(".local").join("bin");
		std::fs::create_dir_all(&local_bin).unwrap();
		let tool = local_bin.join("gs-test-local-tool");
		gs_base::fsx::write_text_atomic(&tool, "#!/bin/sh\n").unwrap();
		std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
		let env = AgentEnv::fixed(vars(&[("PATH", "/usr/bin:/bin"), ("HOME", home.to_str().unwrap())]));
		assert_eq!(env.find("gs-test-local-tool").await, Some(tool));
		std::fs::remove_dir_all(home).unwrap();
	}

	#[tokio::test]
	async fn a_failed_login_shell_probe_uses_fallback_path_and_retries_after_cooldown() {
		use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
		let env = AgentEnv::default();
		let now = AtomicI64::new(1_000);
		let probes = AtomicUsize::new(0);
		let base = || vars(&[("HOME", "/Users/ada"), ("PATH", "/usr/bin:/bin")]);

		// First probe fails: fallback PATH includes ~/.local/bin and Homebrew.
		let first = env
			.resolve_with("macos", || now.load(Ordering::SeqCst), base, |_, _| {
				probes.fetch_add(1, Ordering::SeqCst);
				async { Err("it took too long".to_owned()) }
			})
			.await;
		assert_eq!(probes.load(Ordering::SeqCst), 1);
		assert!(env_value(&first, "PATH").unwrap().contains("/Users/ada/.local/bin"));
		assert_eq!(env.terminal_path_on("macos").await, None, "not known after a shell that failed, and the look asks no shell again");
		assert_eq!(env.terminal_path_on("linux").await, std::env::var("PATH").ok(), "off the Mac, the app's own");

		// Inside the cooldown window, the fallback is reused without probing again.
		now.store(1_000 + RETRY_PROBE_MS - 1, Ordering::SeqCst);
		let during_cooldown = env
			.resolve_with("macos", || now.load(Ordering::SeqCst), base, |_, _| {
				probes.fetch_add(1, Ordering::SeqCst);
				async { Ok("/should/not/run".to_owned()) }
			})
			.await;
		assert_eq!(probes.load(Ordering::SeqCst), 1);
		assert_eq!(env_value(&during_cooldown, "PATH"), env_value(&first, "PATH"));

		// After the cooldown, a retry succeeds (with fallback dirs appended) and is cached permanently.
		now.store(1_000 + RETRY_PROBE_MS, Ordering::SeqCst);
		let recovered = env
			.resolve_with("macos", || now.load(Ordering::SeqCst), base, |_, _| {
				probes.fetch_add(1, Ordering::SeqCst);
				async { Ok("/custom/bin:/usr/bin".to_owned()) }
			})
			.await;
		assert_eq!(probes.load(Ordering::SeqCst), 2);
		assert_eq!(env_value(&recovered, "PATH").as_deref(), Some("/custom/bin:/usr/bin:/Users/ada/.local/bin:/opt/homebrew/bin:/usr/local/bin"));
		assert_eq!(env.terminal_path_on("macos").await.as_deref(), Some("/custom/bin:/usr/bin"), "the shell's own folders, without the ones added for the agent");

		// Once resolved, later calls never probe again.
		now.store(1_000 + RETRY_PROBE_MS * 10, Ordering::SeqCst);
		let cached = env
			.resolve_with("macos", || now.load(Ordering::SeqCst), base, |_, _| {
				probes.fetch_add(1, Ordering::SeqCst);
				async { Err("should not run".to_owned()) }
			})
			.await;
		assert_eq!(probes.load(Ordering::SeqCst), 2);
		assert_eq!(env_value(&cached, "PATH").as_deref(), Some("/custom/bin:/usr/bin:/Users/ada/.local/bin:/opt/homebrew/bin:/usr/local/bin"));
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_timed_out_probe_kills_its_grandchildren() {
		let pid_file = std::env::temp_dir().join(format!("gs-runtime-probe-pid-{}", gs_base::ids::uuid()));
		let tmp_file = pid_file.with_extension("tmp");
		let script = format!("sleep 30 & echo $! > '{}' && mv '{}' '{}'; wait", tmp_file.display(), tmp_file.display(), pid_file.display());
		let launch = Launch::shell(&script);
		let err = printed(&launch, &[], &vars(&[("PATH", "/usr/bin:/bin")]), 400).await.unwrap_err();
		assert!(err.contains("took too long"), "{err}");
		let pid = std::fs::read_to_string(&pid_file).unwrap().trim().parse::<i32>().unwrap();
		let _ = std::fs::remove_file(&pid_file);
		assert!(ends(pid).await, "grandchild {pid} should be killed on probe timeout");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_program_the_profile_leaves_running_does_not_lose_the_login_shells_path() {
		let shell = crate::stand_ins::Programs::new("profile-job");
		let dir = shell.0.display().to_string();
		// It is started as `sh -l -i -c <what prints the PATH>`. The sleep holds the shell's output open.
		let shell = shell.add("sh", &format!("sleep 30 &\necho $! > '{dir}/left'\nPATH=/first/bin\nexport PATH\nexec /bin/sh -c \"$4\"\n"));
		let env = AgentEnv::asking(vars(&[("SHELL", &format!("{dir}/sh")), ("PATH", "/usr/bin:/bin"), ("HOME", &dir)]));
		let path = env_value(&env.vars().await, "PATH").unwrap();
		assert!(env.is_ready().await && path.starts_with("/first/bin:"), "the shell's answer was thrown away: {path}");
		let left = std::fs::read_to_string(shell.0.join("left")).unwrap().trim().parse().unwrap();
		assert!(ends(left).await, "the program the profile started ({left}) outlived the look at the PATH");
	}

	#[test]
	fn windows_searches_the_agents_own_install_folders() {
		assert_eq!(
			win_extra_bin_dirs(&vars(&[("USERPROFILE", r"C:\Users\ada\"), ("LOCALAPPDATA", r"C:\Users\ada\AppData\Local\")])),
			vec![r"C:\Users\ada\.local\bin", r"C:\Users\ada\AppData\Local\agy\bin"]
		);
		assert_eq!(win_extra_bin_dirs(&vars(&[("USERPROFILE", r"C:\Users\ada\")])), vec![r"C:\Users\ada\.local\bin"]);
		assert_eq!(win_extra_bin_dirs(&vars(&[("LOCALAPPDATA", r"C:\Users\ada\AppData\Local")])), vec![r"C:\Users\ada\AppData\Local\agy\bin"]);
		assert_eq!(binary_name(FolderAgent::Antigravity), "agy");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn refresh_takes_the_login_shells_new_path_and_keeps_the_one_held_when_it_gives_none() {
		let shell = crate::stand_ins::Programs::new("refresh");
		let env = shell.login_shell("/first/bin");
		let path = async || env_value(&env.vars().await, "PATH").unwrap();
		assert!(path().await.starts_with("/first/bin:"));
		assert!(!env.refresh().await, "nothing changed");
		shell.login_shell("/second/bin");
		assert!(path().await.starts_with("/first/bin:"), "the held answer, until it is asked again");
		assert!(env.refresh().await);
		assert!(path().await.starts_with("/second/bin:"));
		shell.login_shell("");
		assert!(!env.refresh().await);
		assert!(path().await.starts_with("/second/bin:"));

		let fixed = AgentEnv::fixed(vars(&[("PATH", "/fixed")]));
		assert!(!fixed.refresh().await);
		assert_eq!(env_value(&fixed.vars().await, "PATH").as_deref(), Some("/fixed"), "fixed test env stays untouched");
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn a_program_missing_from_the_held_path_has_the_login_shell_asked_once_more() {
		let shell = crate::stand_ins::Programs::new("vars-with");
		let env = shell.login_shell("/first/bin");
		let asked = || std::fs::read_to_string(shell.0.join("asked")).unwrap().lines().count();
		let holds = |dir: &'static str| move |vars: &[(OsString, OsString)]| env_value(vars, "PATH").unwrap().contains(dir);
		env.vars_with(holds("/second/bin")).await;
		assert_eq!(asked(), 1, "an answer just given is not asked for twice");
		shell.login_shell("/second/bin");
		assert!(holds("/first/bin")(&env.vars_with(holds("/first/bin")).await));
		assert_eq!(asked(), 1, "nothing is missing");
		assert!(holds("/second/bin")(&env.vars_with(holds("/second/bin")).await));
		assert_eq!(asked(), 2);
	}
}
