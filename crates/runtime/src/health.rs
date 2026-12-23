//! Whether an agent can run in godspeed: each check of the setup card, in the card's order, with
//! the fact it found (a version, the plan) and why it failed. A check makes no model call and,
//! once `PATH` is resolved, takes 15 seconds at most; a `PATH` that changed since starts it again.

use std::ffi::OsString;
use std::path::Path;

use gs_base::clock;
use gs_core::spaces::agent_folder::FolderAgent;

use crate::codex::wire::{self, Account};
use crate::process::{AgentEnv, Launch, antigravity_vars, binary_name, printed, printed_status};
use crate::session::{HelperLaunch, Runtime, codex_vars, helper_file};

/// The oldest Claude Code the pinned Agent SDK was built with.
const CLAUDE_FLOOR: &str = "2.1.331";
/// The oldest Codex whose app-server has client tools as godspeed uses them.
const CODEX_FLOOR: &str = "0.169.0";
/// The oldest Antigravity CLI with ACP HTTP MCP, `agy login --status`, and saved permissions fix.
const ANTIGRAVITY_FLOOR: &str = "1.5.30";
/// The oldest version of `agent` godspeed runs.
pub(crate) fn floor(agent: FolderAgent) -> &'static str {
	match agent {
		FolderAgent::Claude => CLAUDE_FLOOR,
		FolderAgent::Codex => CODEX_FLOOR,
		FolderAgent::Antigravity => ANTIGRAVITY_FLOOR,
	}
}

/// The oldest Node.js the Claude helper runs on.
const NODE_FLOOR: &str = "18.0.0";

/// The pages the card's keys open for a problem the learner fixes outside godspeed.
const CLAUDE_INSTALL: &str = "https://code.claude.com/docs/en/setup";
const CODEX_INSTALL: &str = "https://developers.openai.com/codex/cli";
const ANTIGRAVITY_INSTALL: &str = "https://antigravity.google/docs/get-started";
pub(crate) const NODE_DOWNLOAD: &str = "https://nodejs.org/en/download";
const CLAUDE_PLANS: &str = "https://claude.com/pricing";
const GODSPEED_DOWNLOAD: &str = "https://learnatgodspeed.com";

/// The checks themselves (after `PATH` is resolved) take at most this long.
const CHECK_MS: i64 = 15_000;

/// One check, in the order the card shows them. `Helper` is godspeed's own part and has no row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
	Installed,
	/// Node.js runs godspeed's Claude helper; Claude Code only.
	Node,
	UpToDate,
	LoggedIn,
	Helper,
}

impl Check {
	pub fn name(self) -> &'static str {
		match self {
			Check::Installed => "installed",
			Check::Node => "node",
			Check::UpToDate => "upToDate",
			Check::LoggedIn => "loggedIn",
			Check::Helper => "helper",
		}
	}
}

/// Why a check failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
	NotInstalled,
	NoNode,
	TooOld,
	SignedOut,
	/// Signed in a way that bills by use (a Console account's key, a cloud platform, an API key)
	/// instead of a plan.
	BillsByUse,
	/// A free Claude account, which Claude Code does not run on.
	FreeAccount,
	NoHelper,
	/// The check could not run; the text says why.
	Failed(String),
}

impl Problem {
	pub fn name(&self) -> &'static str {
		match self {
			Problem::NotInstalled => "notInstalled",
			Problem::NoNode => "noNode",
			Problem::TooOld => "tooOld",
			Problem::SignedOut => "signedOut",
			Problem::BillsByUse => "billsByUse",
			Problem::FreeAccount => "freeAccount",
			Problem::NoHelper => "noHelper",
			Problem::Failed(_) => "failed",
		}
	}

	pub fn reason(&self) -> Option<&str> {
		match self {
			Problem::Failed(why) => Some(why),
			_ => None,
		}
	}

	/// The version it needs: the agent's floor when too old, Node.js's major one when Node.js is.
	pub fn needs(&self, agent: FolderAgent) -> Option<&'static str> {
		match self {
			Problem::TooOld => Some(floor(agent)),
			Problem::NoNode => NODE_FLOOR.split('.').next(),
			_ => None,
		}
	}

	/// The page the learner fixes it on, outside godspeed.
	pub fn link(&self, agent: FolderAgent) -> Option<&'static str> {
		match (self, agent) {
			(Problem::NotInstalled, FolderAgent::Claude) => Some(CLAUDE_INSTALL),
			(Problem::NotInstalled, FolderAgent::Codex) => Some(CODEX_INSTALL),
			(Problem::NotInstalled, FolderAgent::Antigravity) => Some(ANTIGRAVITY_INSTALL),
			(Problem::NoNode, _) => Some(NODE_DOWNLOAD),
			(Problem::FreeAccount, _) => Some(CLAUDE_PLANS),
			(Problem::NoHelper, _) => Some(GODSPEED_DOWNLOAD),
			_ => None,
		}
	}
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
	Passed,
	Failed(Problem),
	/// Not checked: an earlier check failed in a way that leaves it nothing to ask.
	Unchecked,
}

/// One row of the card. `fact` is the version found, or the plan's words.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
	pub check: Check,
	pub outcome: Outcome,
	pub fact: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentHealth {
	pub agent: FolderAgent,
	/// The learner starts the agent with their own command, which is asked nothing.
	pub own_command: bool,
	pub rows: Vec<Row>,
	pub helper_missing: bool,
}

/// The card's rows for `agent`, in order. The learner's own command is asked nothing; Claude Code
/// checks Node.js only when its helper runs as a `.mjs` script rather than a standalone binary.
fn checks_of(agent: FolderAgent, own_command: bool, needs_node: bool) -> &'static [Check] {
	match (agent, own_command, needs_node) {
		(FolderAgent::Claude, false, true) => &[Check::Installed, Check::Node, Check::UpToDate, Check::LoggedIn],
		(FolderAgent::Claude, false, false) => &[Check::Installed, Check::UpToDate, Check::LoggedIn],
		(FolderAgent::Claude, true, true) => &[Check::Node],
		(FolderAgent::Claude, true, false) => &[],
		(FolderAgent::Codex | FolderAgent::Antigravity, false, _) => &[Check::Installed, Check::UpToDate, Check::LoggedIn],
		(FolderAgent::Codex | FolderAgent::Antigravity, true, _) => &[],
	}
}

impl AgentHealth {
	/// The first check that failed, in the card's order, and why.
	pub fn failing(&self) -> Option<(Check, Problem)> {
		let row = self.rows.iter().find_map(|row| match &row.outcome {
			Outcome::Failed(problem) => Some((row.check, problem.clone())),
			_ => None,
		});
		row.or_else(|| self.helper_missing.then_some((Check::Helper, Problem::NoHelper)))
	}

	/// The agent or Node.js was not found, or only a version that is too old was.
	fn lacks_a_program(&self) -> bool {
		self.rows.iter().any(|row| matches!(row.outcome, Outcome::Failed(Problem::NotInstalled | Problem::NoNode | Problem::TooOld)))
	}
}

fn row(check: Check, outcome: Outcome, fact: Option<String>) -> Row {
	Row { check, outcome, fact }
}

fn unchecked(check: Check) -> Row {
	row(check, Outcome::Unchecked, None)
}

/// The time left of the check's 15 seconds.
struct Deadline(i64);

impl Deadline {
	fn left(&self) -> i64 {
		(self.0 - clock::now_ms()).max(0)
	}
}

impl Runtime {
	/// The setup card before any check has run for this runtime.
	pub fn unchecked_health(&self) -> AgentHealth {
		let agent = self.agent();
		let own_command = self.own_command().is_some();
		let rows = checks_of(agent, own_command, self.needs_node()).iter().map(|check| unchecked(*check)).collect();
		AgentHealth { agent, own_command, rows, helper_missing: false }
	}

	/// Checks the agent. When a program is missing or too old, the learner may have installed it
	/// since the login shell was asked for its `PATH`, in a folder that is new to it: the shell is
	/// asked again then, and with a new answer the agent is checked once more.
	pub async fn health(&self) -> AgentHealth {
		let Some(env) = self.env() else { return self.check_once().await };
		let held = env.is_ready().await;
		let health = self.check_once().await;
		if held && health.lacks_a_program() && env.refresh().await { self.check_once().await } else { health }
	}

	async fn check_once(&self) -> AgentHealth {
		let mut health = self.ask_agent().await;
		if let Some(row) = health.rows.iter_mut().find(|row| row.check == Check::LoggedIn) {
			match row.outcome {
				Outcome::Passed if self.trouble.is_refused() => (row.outcome, row.fact) = (Outcome::Failed(Problem::SignedOut), None),
				// The agent says so itself now, so the next account it names is a new sign-in.
				Outcome::Failed(Problem::SignedOut) => {
					self.trouble.forget_refusal();
				}
				_ => {}
			}
		}
		health
	}

	/// What the agent's own programs say.
	async fn ask_agent(&self) -> AgentHealth {
		let agent = self.agent();
		let own_command = self.own_command().is_some();
		let Some(env) = self.env() else {
			// The fake agent is ready, unless it was made signed out.
			let outcome = |check: Check| match check {
				Check::LoggedIn if self.fake_signed_out() => Outcome::Failed(Problem::SignedOut),
				_ => Outcome::Passed,
			};
			let rows = checks_of(agent, own_command, self.needs_node()).iter().map(|check| row(*check, outcome(*check), None)).collect();
			return AgentHealth { agent, own_command, rows, helper_missing: false };
		};
		// Resolve the login shell's PATH before the check timer starts, so a slow shell profile on
		// first launch does not eat the time left for version and sign-in checks.
		let _ = env.vars().await;
		let deadline = Deadline(clock::now_ms() + CHECK_MS);
		let (rows, helper_missing) = match agent {
			FolderAgent::Claude => {
				let resolved = self.claude_helper().map(|helper| helper_file(helper));
				let helper_missing = !matches!(resolved, Some(Ok(_)));
				let needs_node = !matches!(resolved, Some(Ok(HelperLaunch::Binary(_))));
				(claude_rows(env, own_command, needs_node, &deadline).await, helper_missing)
			}
			FolderAgent::Codex => (if own_command { Vec::new() } else { codex_rows(self, env, &deadline).await }, false),
			FolderAgent::Antigravity => (if own_command { Vec::new() } else { antigravity_rows(env, &deadline).await }, false),
		};
		AgentHealth { agent, own_command, rows, helper_missing }
	}
}

/// Claude Code's rows, in `checks_of`'s order.
async fn claude_rows(env: &AgentEnv, own_command: bool, needs_node: bool, deadline: &Deadline) -> Vec<Row> {
	let node = if needs_node { Some(node_row(env, deadline).await) } else { None };
	if own_command {
		return node.into_iter().collect();
	}
	let launch = match installed(env, FolderAgent::Claude).await {
		Ok(launch) => launch,
		Err(failed) => {
			let rest = |check: &Check| match check {
				Check::Installed => failed.clone(),
				Check::Node => node.clone().unwrap_or_else(|| unchecked(Check::Node)),
				_ => unchecked(*check),
			};
			return checks_of(FolderAgent::Claude, false, needs_node).iter().map(rest).collect();
		}
	};
	let vars = env.vars().await;
	let (installed, up_to_date) = version_rows(found_version(&launch, &vars, deadline.left(), "claude").await, floor(FolderAgent::Claude));
	let logged_in = if installed.outcome == Outcome::Passed {
		// Read whatever its exit code: `auth status` ends with 1 when signed out.
		let (outcome, fact) = match printed(&launch, &["auth", "status"], &vars, deadline.left()).await.map_err(Problem::Failed).and_then(|out| claude_login(&out)) {
			Ok(plan) => (Outcome::Passed, plan),
			Err(problem) => (Outcome::Failed(problem), None),
		};
		row(Check::LoggedIn, outcome, fact)
	} else {
		unchecked(Check::LoggedIn)
	};
	let mut rows = vec![installed];
	if let Some(node) = node {
		rows.push(node);
	}
	rows.push(up_to_date);
	rows.push(logged_in);
	rows
}

async fn node_row(env: &AgentEnv, deadline: &Deadline) -> Row {
	let Some(node) = env.find("node").await else { return row(Check::Node, Outcome::Failed(Problem::NoNode), None) };
	match found_version(&Launch { program: node, args: Vec::new() }, &env.vars().await, deadline.left(), "node").await {
		Ok(found) => {
			let outcome = if at_least(&found, NODE_FLOOR) { Outcome::Passed } else { Outcome::Failed(Problem::NoNode) };
			row(Check::Node, outcome, Some(found))
		}
		Err(why) => row(Check::Node, Outcome::Failed(Problem::Failed(why)), None),
	}
}

/// Codex's rows, in `checks_of`'s order. Its sign-in is read from godspeed's own Codex settings
/// folder, where the learner signs in through godspeed; an app-server older than the floor is
/// not asked.
async fn codex_rows(runtime: &Runtime, env: &AgentEnv, deadline: &Deadline) -> Vec<Row> {
	let Some(home) = runtime.codex_home() else { return Vec::new() };
	let launch = match installed(env, FolderAgent::Codex).await {
		Ok(launch) => launch,
		Err(failed) => {
			let rest = |check: &Check| if *check == Check::Installed { failed.clone() } else { unchecked(*check) };
			return checks_of(FolderAgent::Codex, false, false).iter().map(rest).collect();
		}
	};
	let (installed, up_to_date) = version_rows(found_version(&launch, &codex_vars(&env.vars().await, home), deadline.left(), "codex").await, floor(FolderAgent::Codex));
	if up_to_date.outcome != Outcome::Passed {
		return vec![installed, up_to_date, unchecked(Check::LoggedIn)];
	}
	let logged_in = match clock::within(deadline.left(), runtime.codex_account()).await {
		None => row(Check::LoggedIn, Outcome::Failed(Problem::Failed("Codex took too long to say who is signed in".to_owned())), None),
		Some(Err(err)) => row(Check::LoggedIn, Outcome::Failed(Problem::Failed(err)), None),
		Some(Ok(result)) => match wire::account(&result) {
			Account::None => row(Check::LoggedIn, Outcome::Failed(Problem::SignedOut), None),
			Account::ByUse => row(Check::LoggedIn, Outcome::Failed(Problem::BillsByUse), None),
			Account::Plan(plan) => row(Check::LoggedIn, Outcome::Passed, plan.as_deref().and_then(plan_words)),
		},
	};
	vec![installed, up_to_date, logged_in]
}

/// Antigravity's rows, in `checks_of`'s order. Any signed-in Google OAuth account (Free, AI Plus,
/// Pro, Ultra, Workspace) passes; API-key billing (`"modelProvider": "gemini"` in settings.json or
/// `agy usage --json` exiting 2) fails with `BillsByUse`.
async fn antigravity_rows(env: &AgentEnv, deadline: &Deadline) -> Vec<Row> {
	let launch = match installed(env, FolderAgent::Antigravity).await {
		Ok(launch) => launch,
		Err(failed) => {
			let rest = |check: &Check| if *check == Check::Installed { failed.clone() } else { unchecked(*check) };
			return checks_of(FolderAgent::Antigravity, false, false).iter().map(rest).collect();
		}
	};
	let vars = antigravity_vars(&env.vars().await);
	let (installed, up_to_date) = version_rows(found_version(&launch, &vars, deadline.left(), "agy").await, floor(FolderAgent::Antigravity));
	if up_to_date.outcome != Outcome::Passed {
		return vec![installed, up_to_date, unchecked(Check::LoggedIn)];
	}
	if antigravity_uses_api_key_settings(&vars) {
		return vec![installed, up_to_date, row(Check::LoggedIn, Outcome::Failed(Problem::BillsByUse), None)];
	}
	let logged_in = match printed_status(&launch, &["login", "--status"], &vars, deadline.left()).await {
		Err(err) => row(Check::LoggedIn, Outcome::Failed(Problem::Failed(err)), None),
		Ok((status, _)) if !status.success() => row(Check::LoggedIn, Outcome::Failed(Problem::SignedOut), None),
		Ok(_) => {
			// `agy usage --json` exits 2 on API-key billing and 0 on subscription accounts. A
			// transient offline/network error still passes once OAuth status succeeded and
			// settings.json does not select `"modelProvider": "gemini"`.
			match printed_status(&launch, &["usage", "--json"], &vars, deadline.left()).await {
				Ok((status, _)) if status.code() == Some(2) => row(Check::LoggedIn, Outcome::Failed(Problem::BillsByUse), None),
				_ => row(Check::LoggedIn, Outcome::Passed, Some("Google account".to_owned())),
			}
		}
	};
	vec![installed, up_to_date, logged_in]
}

/// True when `~/.gemini/antigravity-cli/settings.json` explicitly configures pay-per-use Gemini API
/// key mode (`"modelProvider": "gemini"`). Falls back from `HOME` to `USERPROFILE` on Windows.
fn antigravity_uses_api_key_settings(vars: &[(OsString, OsString)]) -> bool {
	let home = vars
		.iter()
		.find(|(key, _)| key.to_str().is_some_and(|k| k.eq_ignore_ascii_case("HOME")))
		.or_else(|| vars.iter().find(|(key, _)| key.to_str().is_some_and(|k| k.eq_ignore_ascii_case("USERPROFILE"))))
		.map(|(_, value)| value.to_string_lossy().into_owned())
		.filter(|dir| !dir.is_empty());
	let Some(home) = home else { return false };
	let path = Path::new(&home).join(".gemini").join("antigravity-cli").join("settings.json");
	let Ok(text) = std::fs::read_to_string(path) else { return false };
	gs_json::parse(&text)
		.ok()
		.and_then(|json| json["modelProvider"].as_str().map(|provider| provider.eq_ignore_ascii_case("gemini")))
		.unwrap_or(false)
}

/// How to start the agent, or its Installed row saying why it can't be.
async fn installed(env: &AgentEnv, agent: FolderAgent) -> Result<Launch, Row> {
	let failed = |problem| row(Check::Installed, Outcome::Failed(problem), None);
	let program = env.find(binary_name(agent)).await.ok_or_else(|| failed(Problem::NotInstalled))?;
	env.launch(program).await.map_err(|err| failed(Problem::Failed(err)))
}

/// The Installed and Up to date rows from the version the agent said, or why it said none.
fn version_rows(found: Result<String, String>, floor: &str) -> (Row, Row) {
	match found {
		Ok(found) => {
			let new_enough = at_least(&found, floor);
			let up_to_date = if new_enough { row(Check::UpToDate, Outcome::Passed, None) } else { row(Check::UpToDate, Outcome::Failed(Problem::TooOld), Some(found.clone())) };
			(row(Check::Installed, Outcome::Passed, Some(found)), up_to_date)
		}
		Err(why) => (row(Check::Installed, Outcome::Failed(Problem::Failed(why)), None), unchecked(Check::UpToDate)),
	}
}

/// The version `<name> --version` prints, within `ms`, or why there is none.
pub(crate) async fn found_version(launch: &Launch, vars: &[(OsString, OsString)], ms: i64, name: &str) -> Result<String, String> {
	let out = printed(launch, &["--version"], vars, ms).await?;
	version(&out).ok_or_else(|| format!("{name} --version printed no version"))
}

/// The first `x.y.z` in a program's version line.
fn version(text: &str) -> Option<String> {
	text.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|word| {
		let parts: Vec<&str> = word.split('.').take(3).collect();
		(parts.len() == 3 && parts.iter().all(|part| !part.is_empty())).then(|| parts.join("."))
	})
}

pub(crate) fn at_least(version: &str, floor: &str) -> bool {
	let numbers = |text: &str| text.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
	numbers(version) >= numbers(floor)
}

/// The words for each plan the agents name; another plan passes with no words. Claude's Max 20x
/// tier is called Ultra and its Max 5x tier Max.
const PLAN_WORDS: [(&str, &str); 11] = [
	("free", "Free plan"),
	("go", "Go plan"),
	("plus", "Plus plan"),
	("pro", "Pro plan"),
	("max", "Max plan"),
	("max_5x", "Max plan"),
	("max_20x", "Ultra plan"),
	("team", "Team plan"),
	("business", "Business plan"),
	("enterprise", "Enterprise plan"),
	("edu", "Edu plan"),
];

fn plan_words(plan: &str) -> Option<String> {
	PLAN_WORDS.iter().find(|(name, _)| *name == plan).map(|(_, words)| (*words).to_owned())
}

/// The plan's words from `claude auth status`'s JSON, or why Claude Code can't run on it. Its
/// `planTier` tells Max's two tiers apart, which `subscriptionType` calls both "max".
fn claude_login(out: &str) -> Result<Option<String>, Problem> {
	let status = gs_json::parse(out.trim()).map_err(|_| Problem::Failed("claude auth status printed no JSON".to_owned()))?;
	if status["loggedIn"].as_bool() != Some(true) {
		return Err(Problem::SignedOut);
	}
	match status["authMethod"].as_str() {
		Some("claude.ai") => match status["subscriptionType"].as_str() {
			None | Some("free") => Err(Problem::FreeAccount),
			Some(plan) => Ok(status["planTier"].as_str().and_then(plan_words).or_else(|| plan_words(plan))),
		},
		// A key from a Console account, a key helper, or a cloud platform such as Bedrock.
		Some("api_key" | "api_key_helper" | "third_party") => Err(Problem::BillsByUse),
		// CLAUDE_CODE_OAUTH_TOKEN, a plan's long-lived token, which names no plan.
		_ => Ok(None),
	}
}

#[cfg(test)]
mod tests;
