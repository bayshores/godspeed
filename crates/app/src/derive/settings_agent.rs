//! Pure view models for agent setup (the agent card and Ask's setup card) and Settings → Teacher.

use std::collections::HashMap;

use gpui_kit::SharedString;

use gs_base::time;
use gs_core::records::teaching_areas::RULES_MAX;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj, json};

use crate::records::settings_agent::{AgentFailure, AgentHealthView, AgentLoginState, AgentUpdateState, PromptSegmentRecord};

/// A choice of this many options or fewer sits side by side; more open as a select list.
pub(crate) const SEGMENTED_MAX: usize = 4;

/// Minimum content width in logical pixels for Settings → Plugins' two columns.
pub(crate) const SETTINGS_TWO_COL_MIN: f32 = 760.;

/// Short label for the 3-way segmented agent switcher (`Claude | Codex | Antigravity`) so all
/// three options stay comfortable at 640 px and high text zoom.
pub(crate) fn agent_short_label(agent: FolderAgent) -> &'static str {
	match agent {
		FolderAgent::Claude => "Claude",
		FolderAgent::Codex => "Codex",
		FolderAgent::Antigravity => "Antigravity",
	}
}

/// The mark before one agent card row's name: a check once it passed, a spinner while it runs. A row
/// that waits for the learner has none, since its words say what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowMark {
	Tick,
	Busy,
	None,
}

/// Action key shown on an agent card row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowKey {
	Open { label: &'static str, href: String },
	Login { label: &'static str },
	Cancel,
	Update { label: &'static str },
	Check,
}

impl RowKey {
	pub(crate) fn label(&self) -> &'static str {
		match self {
			RowKey::Open { label, .. } | RowKey::Login { label } | RowKey::Update { label } => label,
			RowKey::Cancel => "Cancel",
			RowKey::Check => "Check again",
		}
	}
}

/// Sign-in waiting controls shown under the Account row while browser login is running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SigningPanel {
	pub(crate) takes_code: bool,
	pub(crate) keys: Vec<RowKey>,
}

/// One row of the setup card (`Version`, `Account`, or `Own start command`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CardRow {
	pub(crate) id: &'static str,
	pub(crate) name: &'static str,
	pub(crate) mark: RowMark,
	pub(crate) fact: Option<String>,
	pub(crate) tip: Option<String>,
	pub(crate) keys: Vec<RowKey>,
	pub(crate) note: Option<String>,
	pub(crate) signing: Option<SigningPanel>,
	pub(crate) run_command: Option<String>,
}

impl CardRow {
	fn bare(id: &'static str, name: &'static str, mark: RowMark) -> Self {
		Self { id, name, mark, fact: None, tip: None, keys: Vec::new(), note: None, signing: None, run_command: None }
	}
}

/// Compact one-sentence summary shown when the agent cannot run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompactCard {
	pub(crate) sentence: String,
	pub(crate) row: CardRow,
}

fn is_version_check(check: &str) -> bool {
	matches!(check, "installed" | "node" | "upToDate" | "helper")
}

/// True once at least one check has answered for the picked agent.
pub(crate) fn agent_answered(health: Option<&AgentHealthView>) -> bool {
	let Some(h) = health else { return false };
	!(h.checking && h.checks.iter().all(|c| c.state == "unchecked"))
}

/// True when any check failed and the agent cannot run.
#[cfg(test)]
pub(crate) fn agent_cant_run(health: Option<&AgentHealthView>) -> bool {
	health.is_some_and(|h| h.failing.is_some())
}

/// True when every check passed and the model picker should show. The learner's own start command
/// has no checks to pass, so it is ready once its check ended without a failure.
pub(crate) fn agent_ready(health: Option<&AgentHealthView>) -> bool {
	agent_answered(health) && health.is_some_and(|h| h.failing.is_none() && h.checks.iter().all(|c| c.state == "passed"))
}

fn failure_of(h: &AgentHealthView, matches_check: impl Fn(&str) -> bool) -> Option<AgentFailure> {
	for check in &h.checks {
		if matches_check(&check.check)
			&& let Some(failure) = &check.failure
		{
			return Some(failure.clone());
		}
	}
	h.failing.as_ref().filter(|f| matches_check(&f.check)).cloned()
}

const GET_NODE: &str = "Get Node.js";

/// The key that opens the page a failure is fixed on: its words and its link. The full card and
/// Ask's card both read it, so the two name the page the same way.
fn fix_page(f: &AgentFailure) -> Option<(&'static str, String)> {
	let label = match f.problem.as_str() {
		"noNode" => GET_NODE,
		"noHelper" => "Reinstall godspeed",
		"freeAccount" => "See plans",
		_ => return None,
	};
	f.link.clone().map(|link| (label, link))
}

fn fix_page_keys(f: &AgentFailure) -> Vec<RowKey> {
	fix_page(f).map(|(label, href)| RowKey::Open { label, href }).into_iter().collect()
}

fn apply_version_failed(row: &mut CardRow, f: &AgentFailure, update: Option<&AgentUpdateState>) {
	let guide = f.link.clone().map(|href| RowKey::Open { label: "Guide", href });
	match f.problem.as_str() {
		"notInstalled" => {
			let failed = update.filter(|u| u.state == "failed");
			if let Some((u, href)) = failed.and_then(|u| Some((u, u.link.clone()?))) {
				// Nothing ran: another program comes first, and only its page helps.
				row.fact = Some("Not installed".to_owned());
				row.tip = u.line.clone();
				row.keys = vec![RowKey::Open { label: GET_NODE, href }, RowKey::Update { label: "Try again" }];
			} else if let Some(u) = failed {
				row.fact = Some("Install didn't finish".to_owned());
				row.tip = u.line.clone();
				let mut keys = vec![RowKey::Update { label: "Try again" }];
				keys.extend(guide);
				row.keys = keys;
				row.run_command = Some(u.command.clone());
			} else {
				row.fact = Some("Not installed".to_owned());
				let mut keys = vec![RowKey::Update { label: "Install" }];
				keys.extend(guide);
				row.keys = keys;
			}
		}
		"tooOld" => {
			// What an install lacked says nothing about an agent that is here.
			if let Some(u) = update.filter(|u| u.state == "failed" && u.link.is_none()) {
				row.fact = Some("Update didn't finish".to_owned());
				row.tip = u.line.clone();
				row.keys = vec![RowKey::Update { label: "Try again" }];
				row.run_command = Some(u.command.clone());
			} else {
				row.fact = Some(match &f.needs {
					Some(needs) => format!("Too old, needs {needs}"),
					None => "Too old".to_owned(),
				});
				row.keys = vec![RowKey::Update { label: "Update" }];
			}
		}
		"noNode" => {
			row.fact = Some(match &f.needs {
				Some(needs) => format!("Needs Node.js {needs} or newer"),
				None => "Needs a newer Node.js".to_owned(),
			});
			row.keys = fix_page_keys(f);
		}
		"noHelper" => {
			row.fact = Some("A part of godspeed is missing".to_owned());
			row.keys = fix_page_keys(f);
		}
		_ => {
			row.fact = Some("Couldn't check".to_owned());
			row.tip = f.reason.clone();
			row.keys = vec![RowKey::Check];
		}
	}
}

/// The plans teaching runs on, for a free account; only Claude Code reports one (Codex's free plan
/// passes).
const PAID_PLANS: &str = "Pro, Max or Ultra";

fn apply_account_failed(row: &mut CardRow, f: &AgentFailure, login: Option<&AgentLoginState>) {
	if let Some(AgentLoginState::Failed { reason }) = login {
		row.fact = Some("Sign-in didn't finish".to_owned());
		row.tip = Some(reason.clone());
		row.keys = vec![RowKey::Login { label: "Try again" }];
		return;
	}
	match f.problem.as_str() {
		"signedOut" => row.keys = vec![RowKey::Login { label: "Sign in" }],
		"billsByUse" => {
			row.fact = Some("Signed in with an API key; godspeed runs on your subscription plan".to_owned());
			row.keys = vec![RowKey::Login { label: "Sign in with your plan" }];
		}
		"freeAccount" => {
			row.fact = Some("Free plan".to_owned());
			row.tip = Some(format!("Teaching needs {PAID_PLANS}."));
			row.keys = fix_page_keys(f);
			row.keys.push(RowKey::Login { label: "Use another account" });
		}
		_ => {
			row.fact = Some("Couldn't check".to_owned());
			row.tip = f.reason.clone();
			row.keys = vec![RowKey::Check];
		}
	}
}

/// What the cards call an agent's update while it runs: a missing agent is installed.
fn update_verb(installing: bool) -> &'static str {
	if installing { "Installing" } else { "Updating" }
}

/// Builds the full setup card's rows (`Version` + `Account`, or `Own start command`).
pub(crate) fn card_rows(health: Option<&AgentHealthView>, update: Option<&AgentUpdateState>) -> Vec<CardRow> {
	let answered = agent_answered(health);
	let Some(h) = health else {
		return vec![CardRow::bare("version", "Version", RowMark::Busy), CardRow::bare("account", "Account", RowMark::None)];
	};
	if h.own_command {
		if !answered {
			return vec![CardRow::bare("own", "Own start command", RowMark::Busy)];
		}
		return match failure_of(h, is_version_check) {
			Some(f) => {
				let mut row = CardRow::bare("own", "Own start command", RowMark::None);
				apply_version_failed(&mut row, &f, update);
				vec![row]
			}
			None => vec![CardRow::bare("own", "Own start command", RowMark::Tick)],
		};
	}
	if !answered {
		return vec![CardRow::bare("version", "Version", RowMark::Busy), CardRow::bare("account", "Account", RowMark::None)];
	}
	let installed = h.checks.iter().find(|c| c.check == "installed");
	let version_fail = failure_of(h, is_version_check);
	let version_row = if let Some(u) = update.filter(|u| u.state == "running") {
		let mut row = CardRow::bare("version", "Version", RowMark::Busy);
		let installing = version_fail.as_ref().is_some_and(|f| f.problem == "notInstalled");
		row.fact = Some(update_verb(installing).to_owned());
		row.tip = u.line.clone();
		row
	} else if update.is_some_and(|u| u.state == "done") && version_fail.as_ref().is_some_and(|f| matches!(f.problem.as_str(), "tooOld" | "notInstalled")) {
		let mut row = CardRow::bare("version", "Version", RowMark::Busy);
		let installing = version_fail.as_ref().is_some_and(|f| f.problem == "notInstalled");
		row.fact = Some(if installing { "Installed" } else { "Updated" }.to_owned());
		row
	} else if let Some(f) = &version_fail {
		let mut row = CardRow::bare("version", "Version", RowMark::None);
		apply_version_failed(&mut row, f, update);
		row
	} else if let Some(inst) = installed.filter(|c| c.state == "passed") {
		let mut row = CardRow::bare("version", "Version", RowMark::Tick);
		row.fact = inst.fact.clone();
		row.note = update.is_some_and(|u| u.state == "done").then(|| "Updated".to_owned());
		row
	} else {
		CardRow::bare("version", "Version", if h.checking { RowMark::Busy } else { RowMark::None })
	};

	let logged_in = h.checks.iter().find(|c| c.check == "loggedIn");
	let account_fail = failure_of(h, |c| c == "loggedIn");
	let account_row = if let Some(AgentLoginState::Running { url, .. }) = &h.login {
		let mut row = CardRow::bare("account", "Account", RowMark::None);
		row.fact = Some("Finish in your browser".to_owned());
		row.signing = Some(SigningPanel {
			takes_code: takes_code(h),
			keys: vec![RowKey::Open { label: "Open again", href: url.clone() }, RowKey::Cancel],
		});
		row
	} else if h.checking && h.login.is_none() && account_fail.is_some() {
		// The failure is the last check's, and a sign-in may have just ended: no key to sign in again
		// until this check answers.
		let mut row = CardRow::bare("account", "Account", RowMark::Busy);
		row.fact = Some("Checking…".to_owned());
		row
	} else if let Some(f) = &account_fail {
		let mut row = CardRow::bare("account", "Account", RowMark::None);
		apply_account_failed(&mut row, f, h.login.as_ref());
		row
	} else if let Some(ok) = logged_in.filter(|c| c.state == "passed") {
		let mut row = CardRow::bare("account", "Account", RowMark::Tick);
		row.fact = ok.fact.clone();
		row
	} else {
		CardRow::bare("account", "Account", RowMark::None)
	};
	vec![version_row, account_row]
}

/// The compact cards' sentence while the agent's update runs.
fn updating_words(agent: FolderAgent, installing: bool) -> String {
	format!("{} {}…", update_verb(installing), agent.label())
}

/// Compact one-sentence summary and fixing row while the agent cannot run.
pub(crate) fn compact_card(health: Option<&AgentHealthView>, update: Option<&AgentUpdateState>) -> Option<CompactCard> {
	let h = health?;
	let f = h.failing.as_ref()?;
	let rows = card_rows(Some(h), update);
	let target = if h.own_command {
		"own"
	} else if f.check == "loggedIn" {
		"account"
	} else {
		"version"
	};
	let fixes = rows.iter().find(|r| r.id == target).or_else(|| rows.first())?.clone();
	let agent = h.agent.label();
	let sentence = if fixes.signing.is_some() {
		"Finish in your browser.".to_owned()
	} else if target == "version" && update.is_some_and(|u| u.state == "running") {
		updating_words(h.agent, f.problem == "notInstalled")
	} else if fixes.mark == RowMark::Busy {
		format!("Checking {agent}…")
	} else {
		match f.problem.as_str() {
			"notInstalled" => format!("{agent} isn't installed."),
			"tooOld" => format!("{agent} is too old."),
			"noNode" => match &f.needs {
				Some(needs) => format!("{agent} needs Node.js {needs} or newer."),
				None => format!("{agent} needs a newer Node.js."),
			},
			"signedOut" => h.agent.not_signed_in(),
			"billsByUse" => format!("{agent} is billed by use."),
			"freeAccount" => format!("{agent} is on the free plan."),
			"noHelper" => "A part of godspeed is missing.".to_owned(),
			_ => format!("godspeed couldn't check {agent}."),
		}
	};
	Some(CompactCard { sentence, row: fixes })
}

/// What the primary fix button of Ask's setup card does when the agent check fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SetupFix {
	SignIn,
	Update,
	RunInstall,
	/// Opens the page the problem is fixed on.
	Open { label: &'static str, link: SharedString },
	Recheck,
}

/// Compact agent-setup state shown above the Ask writing row when the picked agent is not ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentHealthSummary {
	pub(crate) agent: SharedString,
	pub(crate) checking: bool,
	pub(crate) askable: bool,
	pub(crate) title: Option<SharedString>,
	pub(crate) detail: Option<SharedString>,
	pub(crate) fix: Option<SetupFix>,
	/// The page of what the learner installs before `fix` can work.
	pub(crate) first: Option<SetupFix>,
	pub(crate) login_url: Option<SharedString>,
	pub(crate) login_takes_code: bool,
	pub(crate) login_failed: Option<SharedString>,
	/// "Installing Codex..." while an update runs.
	pub(crate) updating: Option<SharedString>,
	pub(crate) update_line: Option<SharedString>,
	pub(crate) update_failed: Option<SharedString>,
}

impl Default for AgentHealthSummary {
	fn default() -> Self {
		Self {
			agent: "claude".into(),
			checking: false,
			askable: true,
			title: None,
			detail: None,
			fix: None,
			first: None,
			login_url: None,
			login_takes_code: false,
			login_failed: None,
			updating: None,
			update_line: None,
			update_failed: None,
		}
	}
}

fn setup_failure_copy(label: &str, fail: &AgentFailure) -> (String, Option<String>, SetupFix) {
	let open_or_recheck = || fix_page(fail).map_or(SetupFix::Recheck, |(label, link)| SetupFix::Open { label, link: link.into() });
	match fail.problem.as_str() {
		"notInstalled" => (
			format!("{label} isn't installed yet."),
			fail.reason.clone().or_else(|| Some(format!("godspeed can install {label} for you, or you can switch to another agent."))),
			SetupFix::RunInstall,
		),
		"noNode" => (
			"Node.js needs an update.".to_owned(),
			fail.needs.as_ref().map(|n| format!("Needs Node.js {n} or newer.")).or_else(|| fail.reason.clone()),
			open_or_recheck(),
		),
		"tooOld" => (format!("{label} needs an update."), fail.needs.as_ref().map(|n| format!("Version {n} or newer is required.")), SetupFix::Update),
		"signedOut" => (format!("Sign in to {label} to start."), fail.reason.clone(), SetupFix::SignIn),
		"billsByUse" => (
			format!("{label} is signed in with pay-per-use billing."),
			fail.reason.clone().or_else(|| Some("Sign in with your subscription plan instead of an API key.".to_owned())),
			SetupFix::SignIn,
		),
		"freeAccount" => (format!("{label} needs {PAID_PLANS}."), fail.reason.clone(), open_or_recheck()),
		"noHelper" => ("godspeed needs to be reinstalled.".to_owned(), fail.reason.clone(), open_or_recheck()),
		_ => (format!("{label} isn't ready."), fail.reason.clone(), SetupFix::Recheck),
	}
}

/// Whether the sign-in running now waits for the code the learner pastes from the browser.
pub(crate) fn takes_code(h: &AgentHealthView) -> bool {
	matches!(h.login, Some(AgentLoginState::Running { code: true, .. }))
}

/// Derives the summary of Ask's setup card from a live `AgentHealthView` and optional update state.
pub(crate) fn agent_health_summary(view: &AgentHealthView, update: Option<&AgentUpdateState>) -> AgentHealthSummary {
	let label = view.agent.label();
	let login_takes_code = takes_code(view);
	let (login_url, login_failed) = match &view.login {
		Some(AgentLoginState::Running { url, .. }) => ((!url.is_empty()).then(|| SharedString::from(url.clone())), None),
		Some(AgentLoginState::Failed { reason }) => (None, (!reason.is_empty()).then(|| SharedString::from(reason.clone()))),
		None => (None, None),
	};
	let update = update.or(view.update.as_ref());
	let installing = view.failing.as_ref().is_some_and(|f| f.problem == "notInstalled");
	let updating = update.filter(|u| u.state == "running").map(|_| updating_words(view.agent, installing).into());
	// What an install lacked says nothing about an agent that is here.
	let failed = update.filter(|u| u.state == "failed" && (installing || u.link.is_none()));
	let first = failed.and_then(|u| u.link.clone()).map(|link| SetupFix::Open { label: GET_NODE, link: link.into() });
	// A failed update's line shows as the failure, never a second time here.
	let update_line = update.filter(|u| u.state != "failed").and_then(|u| u.line.as_ref()).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.clone()));
	let update_failed = failed.map(|u| {
		let fallback = if installing { "Install failed." } else { "Update failed." };
		let line = u.line.as_deref().unwrap_or(fallback);
		if u.command.is_empty() { SharedString::from(line.to_owned()) } else { SharedString::from(format!("{line} Run: {}", u.command)) }
	});
	let (askable, title, detail, fix) = match &view.failing {
		None => (true, None, None, None),
		Some(fail) => {
			let (title, detail, fix) = setup_failure_copy(label, fail);
			(view.checking, Some(SharedString::from(title)), detail.map(SharedString::from), Some(fix))
		}
	};
	AgentHealthSummary {
		agent: SharedString::from(view.agent.name()),
		checking: view.checking,
		askable,
		title,
		detail,
		fix,
		first,
		login_url,
		login_takes_code,
		login_failed,
		updating,
		update_line,
		update_failed,
	}
}

// ─── Teaching model ──────────────────────────────────────────────────────────

/// Each text the full instructions can list and its name there, in their order. The services say
/// which ones are listed: the ones a new chat or lesson reads, and any the learner has changed.
const INSTRUCTION_PARTS: [(&str, &str); 28] = [
	("shared/10-voice.md", "Voice"),
	("shared/11-learner-first.md", "Your question first"),
	("system-prompt.md", "The goal"),
	("chat/10-chat.md", "Starting a chat"),
	("study/10-study.md", "Teaching with a plan"),
	("teacher/05-method.md", "Teaching method"),
	("teacher/10-planning.md", "Planning"),
	("teacher/20-teaching.md", "Step by step"),
	("teacher/28-predictions.md", "Predict, then check"),
	("shared/16-mental-model.md", "Thinking out loud"),
	("teacher/30-question-principles.md", "Good check questions"),
	("shared/20-question-tools.md", "Question tools"),
	("shared/25-confidence.md", "Confidence"),
	("practice/20-hints.md", "Hints"),
	("prober/10-probe-doctrine.md", "Finding your level"),
	("shared/15-accuracy.md", "Accuracy"),
	("teacher/40-jobs.md", "Research"),
	("teacher/50-demos.md", "Demos and figures"),
	("study/20-files.md", "Lessons on files"),
	("homework/00-base.md", "Homework"),
	("practice/00-base.md", "Practice sessions"),
	("practice/10-doctrine.md", "Practice method"),
	("shared/30-learner-files.md", "Your files"),
	("shared/40-formatting.md", "Formatting"),
	("chat/20-workspace.md", "Spaces and memory"),
	("shared/12-space-context.md", "Space context"),
	("shared/14-deadline-changes.md", "Deadline changes"),
	("shared/13-source-marks.md", "Showing sources"),
];

/// The prompt segments the full instructions list, in their order.
pub(crate) fn instruction_parts(segments: &[PromptSegmentRecord]) -> Vec<&PromptSegmentRecord> {
	INSTRUCTION_PARTS.iter().filter_map(|(path, _)| segments.iter().find(|s| s.path == *path)).collect()
}

pub(crate) fn part_display_name(path: &str) -> &str {
	INSTRUCTION_PARTS.iter().find(|(part, _)| *part == path).map_or(path, |(_, name)| *name)
}

/// The patch that turns one tool on or off. A patch names only its own field, so a rule
/// the teacher saved meanwhile is kept.
pub(crate) fn tool_patch(id: &str, on: bool) -> Json {
	let mut tools = Obj::new();
	tools.insert(id, on);
	json!({ "tools": Json::Obj(tools) })
}

/// Multiple choice (`false`) or Free recall (`true`), kept as `agent.tools.explain`.
pub(crate) fn quiz_style_patch(free_recall: bool) -> Json {
	tool_patch("explain", free_recall)
}

/// `area_id`'s whole rule list; an empty list removes the area.
pub(crate) fn rules_patch(area_id: &str, rules: &[String]) -> Json {
	let mut areas = Obj::new();
	areas.insert(area_id, if rules.is_empty() { Json::Null } else { Json::from(rules.to_vec()) });
	json!({ "rules": Json::Obj(areas) })
}

/// Appends the clean line `rule` to `existing`, enforcing `RULES_MAX` and uniqueness.
pub(crate) fn add_rule_line(existing: &[String], rule: String) -> Result<Vec<String>, &'static str> {
	if rule.is_empty() {
		return Err("Write a rule first.");
	}
	if existing.contains(&rule) {
		return Err("You already have that rule.");
	}
	if existing.len() >= RULES_MAX {
		return Err("You can add up to 20 rules here.");
	}
	let mut next = existing.to_vec();
	next.push(rule);
	Ok(next)
}

/// Short local date label for a saved rule or remembered note ("Apr 12").
pub(crate) fn saved_day_label(iso: &str) -> String {
	match time::parse_date(iso) {
		Some(ms) => time::local(ms).strftime("%b %-d").to_string(),
		None => iso.to_owned(),
	}
}

/// Tavily usage line ("of 1,000 searches used this month").
pub(crate) fn tavily_usage_line(limit: Option<u64>) -> String {
	match limit {
		None => "searches used this month".to_owned(),
		Some(n) => format!("of {} searches used this month", comma_number(n)),
	}
}

pub(crate) fn comma_number(n: u64) -> String {
	let s = n.to_string();
	let mut out = String::with_capacity(s.len() + s.len() / 3);
	for (i, ch) in s.chars().enumerate() {
		if i > 0 && (s.len() - i).is_multiple_of(3) {
			out.push(',');
		}
		out.push(ch);
	}
	out
}

/// Extracts saved-by-agent rule timestamps indexed by `(area_or_space_id, rule_text)`.
pub(crate) fn saved_rule_times_map(raw: &[Json]) -> HashMap<(String, String), String> {
	let mut map = HashMap::new();
	for item in raw {
		if let (Some(area), Some(text), Some(at)) = (item["where"]["area"].as_str(), item["text"].as_str(), item["at"].as_str()) {
			map.insert((area.to_owned(), text.to_owned()), at.to_owned());
		} else if let (Some(space_id), Some(text), Some(at)) = (item["where"]["spaceId"].as_str(), item["text"].as_str(), item["at"].as_str()) {
			map.insert((space_id.to_owned(), text.to_owned()), at.to_owned());
		}
	}
	map
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;
	use crate::records::settings_agent::{AgentCheckRow, read_prompt_segments, save_prompt_override};

	#[test]
	fn agent_card_rows_cover_checking_ready_failed_and_login_waiting() {
		let blank = card_rows(None, None);
		assert_eq!(blank.len(), 2);
		assert_eq!(blank[0].mark, RowMark::Busy);
		assert_eq!(blank[1].mark, RowMark::None);

		let ready_health = AgentHealthView {
			agent: FolderAgent::Claude,
			checking: false,
			own_command: false,
			checks: vec![
				AgentCheckRow { check: "installed".to_owned(), state: "passed".to_owned(), fact: Some("2.1.4".to_owned()), failure: None },
				AgentCheckRow { check: "loggedIn".to_owned(), state: "passed".to_owned(), fact: Some("Pro".to_owned()), failure: None },
			],
			failing: None,
			login: None,
			update: None,
		};
		assert!(agent_ready(Some(&ready_health)));
		assert!(!agent_cant_run(Some(&ready_health)));
		let rows = card_rows(Some(&ready_health), None);
		assert_eq!(rows[0].mark, RowMark::Tick);
		assert_eq!(rows[0].fact.as_deref(), Some("2.1.4"));
		assert_eq!(rows[1].mark, RowMark::Tick);

		let mut signing_health = ready_health.clone();
		signing_health.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "signedOut".to_owned(), reason: None, needs: None, link: None });
		signing_health.login = Some(AgentLoginState::Running { url: "https://example.com/login".to_owned(), code: true });
		let compact = compact_card(Some(&signing_health), None).expect("compact card shown");
		assert_eq!(compact.sentence, "Finish in your browser.");
		let signing_row = &card_rows(Some(&signing_health), None)[1];
		assert_eq!((signing_row.mark, signing_row.fact.as_deref()), (RowMark::None, Some("Finish in your browser")), "a sign-in under way says so in words alone");
		assert!(compact.row.signing.as_ref().is_some_and(|s| s.takes_code));

		let mut free_health = ready_health.clone();
		free_health.checks[1].state = "failed".to_owned();
		free_health.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "freeAccount".to_owned(), reason: None, needs: None, link: None });
		let free_row = &card_rows(Some(&free_health), None)[1];
		assert_eq!((free_row.fact.as_deref(), free_row.tip.as_deref()), (Some("Free plan"), Some("Teaching needs Pro, Max or Ultra.")));
		assert_eq!(compact_card(Some(&free_health), None).map(|card| card.sentence).as_deref(), Some("Claude Code is on the free plan."));

		let mut missing_health = ready_health.clone();
		missing_health.checks[0].state = "failed".to_owned();
		missing_health.failing = Some(AgentFailure { check: "installed".to_owned(), problem: "notInstalled".to_owned(), reason: None, needs: None, link: Some("https://claude.ai".to_owned()) });
		let missing_rows = card_rows(Some(&missing_health), None);
		assert!(matches!(missing_rows[0].keys.first(), Some(RowKey::Update { label: "Install" })));
		let installing = AgentUpdateState { state: "running".to_owned(), line: Some("Downloading…".to_owned()), command: "curl -fsSL https://claude.ai/install.sh | bash".to_owned(), link: None };
		let busy_rows = card_rows(Some(&missing_health), Some(&installing));
		assert_eq!(busy_rows[0].fact.as_deref(), Some("Installing"));
		assert_eq!(busy_rows[0].tip.as_deref(), Some("Downloading…"));
	}

	/// The check asks the learner's own start command nothing, so it ends with no rows.
	#[test]
	fn an_own_start_command_is_ready_once_its_check_ended_without_a_failure() {
		let checked = AgentHealthView { agent: FolderAgent::Codex, checking: false, own_command: true, checks: Vec::new(), failing: None, login: None, update: None };
		assert!(agent_ready(Some(&checked)));
		assert_eq!(card_rows(Some(&checked), None)[0].mark, RowMark::Tick, "the setup card says the same");
		assert!(!agent_ready(Some(&AgentHealthView { checking: true, ..checked.clone() })), "its check still runs");
		let no_helper = AgentFailure { check: "helper".to_owned(), problem: "noHelper".to_owned(), reason: None, needs: None, link: None };
		assert!(!agent_ready(Some(&AgentHealthView { failing: Some(no_helper), ..checked })), "it cannot run without the helper");
	}

	#[test]
	fn both_setup_cards_call_a_sign_in_the_same_thing() {
		let failed_with = |problem: &str, login: Option<AgentLoginState>| AgentHealthView {
			agent: FolderAgent::Claude,
			checking: false,
			own_command: false,
			checks: vec![AgentCheckRow { check: "loggedIn".to_owned(), state: "failed".to_owned(), fact: None, failure: None }],
			failing: Some(AgentFailure { check: "loggedIn".to_owned(), problem: problem.to_owned(), reason: None, needs: None, link: None }),
			login,
			update: None,
		};
		let signed_out = failed_with("signedOut", None);
		assert_eq!(agent_health_summary(&signed_out, None).title.as_deref(), Some("Sign in to Claude Code to start."));
		let card = compact_card(Some(&signed_out), None).expect("compact card shown");
		assert_eq!((card.sentence.as_str(), card.row.keys[0].label()), ("Claude Code isn't signed in.", "Sign in"));

		let by_use = failed_with("billsByUse", None);
		assert_eq!(agent_health_summary(&by_use, None).detail.as_deref(), Some("Sign in with your subscription plan instead of an API key."));
		assert_eq!(card_rows(Some(&by_use), None)[1].keys[0].label(), "Sign in with your plan");

		let stopped = failed_with("signedOut", Some(AgentLoginState::Failed { reason: "The sign-in didn't work. Try again.".to_owned() }));
		assert_eq!(card_rows(Some(&stopped), None)[1].fact.as_deref(), Some("Sign-in didn't finish"));
	}

	#[test]
	fn a_page_that_fixes_the_agent_has_one_name_on_both_cards() {
		for (check, problem, label) in [("node", "noNode", "Get Node.js"), ("helper", "noHelper", "Reinstall godspeed"), ("loggedIn", "freeAccount", "See plans")] {
			let health = AgentHealthView {
				agent: FolderAgent::Claude,
				checking: false,
				own_command: false,
				checks: vec![AgentCheckRow { check: check.to_owned(), state: "failed".to_owned(), fact: None, failure: None }],
				failing: Some(AgentFailure { check: check.to_owned(), problem: problem.to_owned(), reason: None, needs: None, link: Some("https://example.com".to_owned()) }),
				login: None,
				update: None,
			};
			let card = compact_card(Some(&health), None).expect("compact card shown");
			assert_eq!(card.row.keys[0], RowKey::Open { label, href: "https://example.com".to_owned() });
			assert_eq!(agent_health_summary(&health, None).fix, Some(SetupFix::Open { label, link: "https://example.com".into() }));
		}
	}

	/// `agent` failing its version check with `problem`, whose key opens `link`.
	fn version_failed(agent: FolderAgent, problem: &str) -> AgentHealthView {
		let failure = AgentFailure { check: "installed".to_owned(), problem: problem.to_owned(), reason: None, needs: None, link: Some("https://example.com/guide".to_owned()) };
		AgentHealthView {
			agent,
			checking: false,
			own_command: false,
			checks: vec![AgentCheckRow { check: "installed".to_owned(), state: "failed".to_owned(), fact: None, failure: Some(failure.clone()) }],
			failing: Some(failure),
			login: None,
			update: None,
		}
	}

	fn update_in(state: &str) -> AgentUpdateState {
		AgentUpdateState { state: state.to_owned(), line: None, command: "npm install".to_owned(), link: None }
	}

	#[test]
	fn the_compact_card_says_an_update_runs_even_before_its_first_line() {
		for (problem, before, running) in [("notInstalled", "Codex isn't installed.", "Installing Codex…"), ("tooOld", "Codex is too old.", "Updating Codex…")] {
			let health = version_failed(FolderAgent::Codex, problem);
			let sentence = |update: Option<AgentUpdateState>| compact_card(Some(&health), update.as_ref()).expect("compact card shown").sentence;
			assert_eq!(sentence(None), before);
			assert_eq!(sentence(Some(update_in("running"))), running);
			assert_eq!(sentence(Some(update_in("done"))), "Checking Codex…");
			assert_eq!(sentence(Some(update_in("failed"))), before);
			assert_eq!(agent_health_summary(&health, Some(&update_in("running"))).updating.as_deref(), Some(running), "Ask's card says it in the same words");
		}

		let mut signed_out = version_failed(FolderAgent::Codex, "signedOut");
		signed_out.checks[0].check = "loggedIn".to_owned();
		signed_out.failing.as_mut().unwrap().check = "loggedIn".to_owned();
		assert_eq!(compact_card(Some(&signed_out), Some(&update_in("running"))).unwrap().sentence, FolderAgent::Codex.not_signed_in(), "the account's sentence stays the account's");
	}

	/// A sign-in that ended well leaves the old failure shown while the new check runs, so neither
	/// card offers to sign in again until it answers. A sign-in that failed keeps its Try again.
	#[test]
	fn a_failed_account_shows_as_checking_while_a_new_check_runs() {
		let mut health = version_failed(FolderAgent::Claude, "signedOut");
		health.checks[0].check = "loggedIn".to_owned();
		health.failing.as_mut().unwrap().check = "loggedIn".to_owned();
		let shown = |health: &AgentHealthView| {
			let card = compact_card(Some(health), None).expect("compact card shown");
			assert_eq!(card.row, card_rows(Some(health), None)[1], "both cards show the same row");
			(card.sentence, card.row.mark, card.row.keys)
		};
		let signed_out = "Claude Code isn't signed in.".to_owned();
		assert_eq!(shown(&health), (signed_out.clone(), RowMark::None, vec![RowKey::Login { label: "Sign in" }]));
		health.checking = true;
		assert_eq!(shown(&health), ("Checking Claude Code…".to_owned(), RowMark::Busy, Vec::new()));
		health.login = Some(AgentLoginState::Failed { reason: "The sign-in didn't work. Try again.".to_owned() });
		assert_eq!(shown(&health), (signed_out, RowMark::None, vec![RowKey::Login { label: "Try again" }]));
	}

	#[test]
	fn an_install_that_needs_node_first_offers_its_page_and_no_command() {
		let reason = "Installing Codex needs Node.js. Install Node.js, then try again.";
		let needs_node = AgentUpdateState { state: "failed".to_owned(), line: Some(reason.to_owned()), command: String::new(), link: Some("https://example.com/node".to_owned()) };
		let missing = version_failed(FolderAgent::Codex, "notInstalled");
		let row = compact_card(Some(&missing), Some(&needs_node)).expect("compact card shown").row;
		assert_eq!((row.fact.as_deref(), row.tip.as_deref(), row.run_command), (Some("Not installed"), Some(reason), None));
		assert_eq!(row.keys, [RowKey::Open { label: "Get Node.js", href: "https://example.com/node".to_owned() }, RowKey::Update { label: "Try again" }]);

		let ask = agent_health_summary(&missing, Some(&needs_node));
		assert_eq!((ask.update_line, ask.update_failed.as_deref()), (None, Some(reason)), "the reason shows once");
		assert_eq!((ask.first, ask.fix), (Some(SetupFix::Open { label: "Get Node.js", link: "https://example.com/node".into() }), Some(SetupFix::RunInstall)));

		// Installed since in another way: Node.js is not what it needs.
		let old = version_failed(FolderAgent::Codex, "tooOld");
		assert_eq!(compact_card(Some(&old), Some(&needs_node)).unwrap().row.keys, [RowKey::Update { label: "Update" }]);
		let ask = agent_health_summary(&old, Some(&needs_node));
		assert_eq!((ask.first, ask.update_failed), (None, None));
	}

	#[test]
	fn a_free_account_can_be_changed_for_another_one() {
		let health = AgentHealthView {
			agent: FolderAgent::Claude,
			checking: false,
			own_command: false,
			checks: vec![AgentCheckRow { check: "loggedIn".to_owned(), state: "failed".to_owned(), fact: None, failure: None }],
			failing: Some(AgentFailure { check: "loggedIn".to_owned(), problem: "freeAccount".to_owned(), reason: None, needs: None, link: Some("https://example.com".to_owned()) }),
			login: None,
			update: None,
		};
		let keys = [RowKey::Open { label: "See plans", href: "https://example.com".to_owned() }, RowKey::Login { label: "Use another account" }];
		assert_eq!(card_rows(Some(&health), None)[1].keys, keys);
		assert_eq!(compact_card(Some(&health), None).expect("compact card shown").row.keys, keys);
	}

	#[test]
	fn agent_health_summary_derives_setup_foot_states_from_health_view() {
		use crate::records::settings_agent::parse_health_view;

		let healthy = agent_health_summary(&parse_health_view(&json!({ "agent": "claude", "checking": false, "failing": null, "login": null, "update": null })), None);
		assert!(healthy.askable);
		assert!(healthy.title.is_none());

		let not_signed_in = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "account", "problem": "signedOut", "reason": null, "needs": null, "link": null },
				"login": null,
				"update": null
			})),
			None,
		);
		assert!(!not_signed_in.askable);
		assert_eq!(not_signed_in.title.as_deref(), Some("Sign in to Claude Code to start."));
		assert_eq!(not_signed_in.fix, Some(SetupFix::SignIn));

		let no_node = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "node", "problem": "noNode", "reason": null, "needs": "22", "link": "https://nodejs.org" },
				"login": null,
				"update": null
			})),
			None,
		);
		assert!(!no_node.askable);
		assert_eq!(no_node.detail.as_deref(), Some("Needs Node.js 22 or newer."));
		assert_eq!(no_node.fix, Some(SetupFix::Open { label: "Get Node.js", link: SharedString::from("https://nodejs.org") }));

		let bills = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "account", "problem": "billsByUse", "reason": null, "needs": null, "link": null },
				"login": null,
				"update": null
			})),
			None,
		);
		assert_eq!(bills.fix, Some(SetupFix::SignIn));

		let free = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "account", "problem": "freeAccount", "reason": null, "needs": null, "link": "https://claude.ai/upgrade" },
				"login": null,
				"update": null
			})),
			None,
		);
		assert_eq!(free.fix, Some(SetupFix::Open { label: "See plans", link: SharedString::from("https://claude.ai/upgrade") }));

		let missing = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "installed", "problem": "notInstalled", "reason": null, "needs": null, "link": "https://claude.ai" },
				"login": null,
				"update": null
			})),
			None,
		);
		assert_eq!(missing.fix, Some(SetupFix::RunInstall));
		let install_failed = agent_health_summary(
			&parse_health_view(&json!({
				"agent": "claude",
				"checking": false,
				"failing": { "check": "installed", "problem": "notInstalled", "reason": null, "needs": null, "link": "https://claude.ai" },
				"login": null,
				"update": null
			})),
			Some(&AgentUpdateState { state: "failed".to_owned(), line: None, command: String::new(), link: None }),
		);
		assert_eq!(install_failed.update_failed.as_deref(), Some("Install failed."));
	}

	/// The services list each part a new session reads, and the others while they have a saved
	/// version. A listed part with no name here would be missing from the page.
	#[test]
	fn every_part_the_services_can_list_has_a_place_and_a_name() {
		let root = std::env::temp_dir().join(format!("gs-instruction-parts-{}", std::process::id()));
		std::fs::create_dir_all(&root).unwrap();
		let app = gs_services::App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		let listed = read_prompt_segments(&app);
		assert_eq!(instruction_parts(&listed).len(), listed.len(), "every part a new session reads is on the page");
		for (path, _) in INSTRUCTION_PARTS {
			save_prompt_override(&app, path, "Mine.").unwrap();
		}
		let all = read_prompt_segments(&app);
		assert_eq!((instruction_parts(&all).len(), all.len()), (INSTRUCTION_PARTS.len(), INSTRUCTION_PARTS.len()));
		let _ = std::fs::remove_dir_all(root);
	}

	#[test]
	fn teaching_patches_and_rule_limits_work_cleanly() {
		assert_eq!(stringify(&tool_patch("research", false)), r#"{"tools":{"research":false}}"#);
		assert_eq!(stringify(&quiz_style_patch(true)), r#"{"tools":{"explain":true}}"#);
		assert_eq!(stringify(&rules_patch("voice", &["Keep answers short.".to_owned()])), r#"{"rules":{"voice":["Keep answers short."]}}"#);
		assert_eq!(stringify(&rules_patch("voice", &[])), r#"{"rules":{"voice":null}}"#);
		assert_eq!(tavily_usage_line(Some(1000)), "of 1,000 searches used this month");
		assert!(add_rule_line(&["Short.".to_owned()], "Short.".to_owned()).is_err());
	}
}
