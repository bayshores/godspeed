//! Pure view models for agent setup (the agent card and Ask's setup card), Teaching, and Plugins.

use std::collections::HashMap;

use gpui_kit::SharedString;

use gs_base::time;
use gs_core::records::teaching_areas::{RULE_MAX_CHARS, RULES_MAX, TEACHING_AREAS, clean_line};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, Obj, json};

use crate::records::settings_agent::{AgentFailure, AgentHealthView, AgentLoginState, AgentUpdateState, PromptSegmentRecord};
use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord};

/// A choice of this many options or fewer sits side by side; more open as a select list.
pub(crate) const SEGMENTED_MAX: usize = 4;

/// Minimum content width in logical pixels for Settings two-column sections (Teaching, Plugins).
pub(crate) const SETTINGS_TWO_COL_MIN: f32 = 760.;

/// Plain label for a folder agent.
pub(crate) fn agent_label(agent: FolderAgent) -> &'static str {
	match agent {
		FolderAgent::Claude => "Claude Code",
		FolderAgent::Codex => "Codex",
	}
}

/// Visual status mark on one agent card row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowMark {
	Tick,
	Need,
	Wait,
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

/// True when every check passed and the model picker should show.
pub(crate) fn agent_ready(health: Option<&AgentHealthView>) -> bool {
	health.is_some_and(|h| h.failing.is_none() && !h.checks.is_empty() && h.checks.iter().all(|c| c.state == "passed"))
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

fn apply_version_failed(row: &mut CardRow, f: &AgentFailure, update: Option<&AgentUpdateState>) {
	let open = |label: &'static str| f.link.clone().map_or_else(Vec::new, |href| vec![RowKey::Open { label, href }]);
	match f.problem.as_str() {
		"notInstalled" => {
			row.fact = Some("Not installed".to_owned());
			row.keys = open("Get it");
		}
		"tooOld" => {
			if let Some(u) = update.filter(|u| u.state == "failed") {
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
			row.keys = open("Get Node.js");
		}
		"noHelper" => {
			row.fact = Some("A part of godspeed is missing".to_owned());
			row.keys = open("Reinstall godspeed");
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
		row.fact = Some("Login didn't finish".to_owned());
		row.tip = Some(reason.clone());
		row.keys = vec![RowKey::Login { label: "Try again" }];
		return;
	}
	match f.problem.as_str() {
		"signedOut" => row.keys = vec![RowKey::Login { label: "Log in" }],
		"billsByUse" => {
			row.fact = Some("Console account, billed by use".to_owned());
			row.keys = vec![RowKey::Login { label: "Log in with your plan" }];
		}
		"freeAccount" => {
			row.fact = Some(format!("Free account; teaching needs {PAID_PLANS}"));
			row.keys = f.link.clone().map_or_else(Vec::new, |href| vec![RowKey::Open { label: "See plans", href }]);
		}
		_ => {
			row.fact = Some("Couldn't check".to_owned());
			row.tip = f.reason.clone();
			row.keys = vec![RowKey::Check];
		}
	}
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
				let mut row = CardRow::bare("own", "Own start command", RowMark::Need);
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
	let version_row = if update.is_some_and(|u| u.state == "running") {
		let mut row = CardRow::bare("version", "Version", RowMark::Busy);
		row.fact = Some("Updating".to_owned());
		row
	} else if update.is_some_and(|u| u.state == "done") && version_fail.as_ref().is_some_and(|f| f.problem == "tooOld") {
		let mut row = CardRow::bare("version", "Version", RowMark::Busy);
		row.fact = Some("Updated".to_owned());
		row
	} else if let Some(f) = &version_fail {
		let mut row = CardRow::bare("version", "Version", RowMark::Need);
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
	let account_row = if let Some(AgentLoginState::Running { url, code }) = &h.login {
		let mut row = CardRow::bare("account", "Account", RowMark::Wait);
		row.fact = Some("Finish in your browser".to_owned());
		row.signing = Some(SigningPanel {
			takes_code: *code,
			keys: vec![RowKey::Open { label: "Open again", href: url.clone() }, RowKey::Cancel],
		});
		row
	} else if let Some(f) = &account_fail {
		let mut row = CardRow::bare("account", "Account", RowMark::Need);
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
	let agent = agent_label(h.agent);
	let sentence = if fixes.signing.is_some() {
		"Finish in your browser.".to_owned()
	} else {
		match f.problem.as_str() {
			"notInstalled" => format!("{agent} isn't installed."),
			"tooOld" => format!("{agent} is too old."),
			"noNode" => match &f.needs {
				Some(needs) => format!("{agent} needs Node.js {needs} or newer."),
				None => format!("{agent} needs a newer Node.js."),
			},
			"signedOut" => format!("{agent} isn't logged in."),
			"billsByUse" => format!("{agent} is billed by use."),
			"freeAccount" => format!("{agent} needs {PAID_PLANS}."),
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
	Install { link: SharedString },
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
	pub(crate) login_url: Option<SharedString>,
	pub(crate) login_takes_code: bool,
	pub(crate) login_failed: Option<SharedString>,
	pub(crate) updating: bool,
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
			login_url: None,
			login_takes_code: false,
			login_failed: None,
			updating: false,
			update_line: None,
			update_failed: None,
		}
	}
}

fn setup_failure_copy(label: &str, fail: &AgentFailure) -> (String, Option<String>, SetupFix) {
	let install_or_recheck = || fail.link.as_deref().map_or(SetupFix::Recheck, |link| SetupFix::Install { link: SharedString::from(link.to_owned()) });
	match fail.problem.as_str() {
		"notInstalled" => (format!("{label} isn't installed."), fail.reason.clone(), install_or_recheck()),
		"noNode" => (
			"Node.js needs an update.".to_owned(),
			fail.needs.as_ref().map(|n| format!("Needs Node.js {n} or newer.")).or_else(|| fail.reason.clone()),
			install_or_recheck(),
		),
		"tooOld" => (format!("{label} needs an update."), fail.needs.as_ref().map(|n| format!("Version {n} or newer is required.")), SetupFix::Update),
		"signedOut" => (format!("Sign in to {label} to ask."), fail.reason.clone(), SetupFix::SignIn),
		"billsByUse" => (
			format!("{label} is signed in with pay-per-use billing."),
			fail.reason.clone().or_else(|| Some("Sign in with a subscription plan to avoid per-use API billing.".to_owned())),
			SetupFix::SignIn,
		),
		"freeAccount" => (format!("{label} needs a paid plan."), fail.reason.clone(), install_or_recheck()),
		"noHelper" => ("godspeed needs to be reinstalled.".to_owned(), fail.reason.clone(), install_or_recheck()),
		_ => (format!("{label} isn't ready."), fail.reason.clone(), SetupFix::Recheck),
	}
}

/// Derives the summary of Ask's setup card from a live `AgentHealthView` and optional update state.
pub(crate) fn agent_health_summary(view: &AgentHealthView, update: Option<&AgentUpdateState>) -> AgentHealthSummary {
	let label = agent_label(view.agent);
	let (login_url, login_takes_code, login_failed) = match &view.login {
		Some(AgentLoginState::Running { url, code }) => ((!url.is_empty()).then(|| SharedString::from(url.clone())), *code, None),
		Some(AgentLoginState::Failed { reason }) => (None, false, (!reason.is_empty()).then(|| SharedString::from(reason.clone()))),
		None => (None, false, None),
	};
	let update = update.or(view.update.as_ref());
	let updating = update.is_some_and(|u| u.state == "running");
	let update_line = update.and_then(|u| u.line.as_ref()).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.clone()));
	let update_failed = update.filter(|u| u.state == "failed").map(|u| {
		let line = u.line.as_deref().unwrap_or("Update failed.");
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
		login_url,
		login_takes_code,
		login_failed,
		updating,
		update_line,
		update_failed,
	}
}

// ─── Teaching model ──────────────────────────────────────────────────────────

/// Metadata for one of the six teaching areas, aligned with `TEACHING_AREAS`.
#[derive(Clone, Copy)]
pub(crate) struct TeachingAreaMeta {
	pub(crate) id: &'static str,
	pub(crate) label: &'static str,
	pub(crate) about: &'static str,
	pub(crate) parts: &'static [&'static str],
}

pub(crate) fn teaching_areas() -> Vec<TeachingAreaMeta> {
	TEACHING_AREAS
		.iter()
		.map(|area| {
			let (about, parts): (&'static str, &'static [&'static str]) = match area.id {
				"voice" => ("How {teacher} talks: plain, direct, no praise", &["shared/10-voice.md", "shared/11-learner-first.md"]),
				"teaching" => (
					"Planning the lesson, one step at a time, predict then check",
					&[
						"system-prompt.md",
						"teacher/05-method.md",
						"teacher/10-planning.md",
						"teacher/20-teaching.md",
						"teacher/28-predictions.md",
						"shared/16-mental-model.md",
						"shared/35-work-plan.md",
					],
				),
				"questions" => (
					"How {teacher} checks what you know",
					&["teacher/30-question-principles.md", "shared/20-question-tools.md", "shared/25-confidence.md", "prober/10-probe-doctrine.md"],
				),
				"facts" => ("Never guessing, checking on the web and in what you learned before", &["shared/15-accuracy.md", "teacher/40-jobs.md"]),
				"demos" => ("Interactive demos and exact diagrams", &["teacher/50-demos.md"]),
				_ => (
					"Reading your PDFs and laying out answers",
					&["shared/30-learner-files.md", "shared/40-formatting.md", "shared/12-space-context.md", "shared/14-deadline-changes.md", "shared/13-source-marks.md"],
				),
			};
			TeachingAreaMeta { id: area.id, label: area.label, about, parts }
		})
		.collect()
}

pub(crate) fn part_display_name(path: &str) -> &str {
	match path {
		"shared/10-voice.md" => "Voice",
		"shared/11-learner-first.md" => "Your question first",
		"system-prompt.md" => "The goal",
		"teacher/05-method.md" => "Teaching method",
		"teacher/10-planning.md" => "Planning",
		"teacher/20-teaching.md" => "Step by step",
		"teacher/28-predictions.md" => "Predict, then check",
		"shared/16-mental-model.md" => "Thinking out loud",
		"shared/35-work-plan.md" => "Work plan",
		"teacher/30-question-principles.md" => "Good check questions",
		"shared/20-question-tools.md" => "Question tools",
		"shared/25-confidence.md" => "Confidence",
		"prober/10-probe-doctrine.md" => "Finding your level",
		"shared/15-accuracy.md" => "Accuracy",
		"teacher/40-jobs.md" => "Research",
		"teacher/50-demos.md" => "Demos and figures",
		"shared/30-learner-files.md" => "Your files",
		"shared/40-formatting.md" => "Formatting",
		"shared/12-space-context.md" => "Space context",
		"shared/14-deadline-changes.md" => "Deadline changes",
		"shared/13-source-marks.md" => "Showing sources",
		other => other,
	}
}

pub(crate) fn tool_switch_label(id: &str) -> &'static str {
	match id {
		"research" => "Web search",
		"demo" => "Demos",
		"visual" => "Figures",
		"pdf" => "PDF reading",
		_ => "Tool",
	}
}

/// The Teaching patch that turns one tool on or off. A patch names only its own field, so a rule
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

pub(crate) fn graph_tools_patch(on: bool) -> Json {
	json!({ "graphTools": { "enabled": on } })
}

/// `area_id`'s whole rule list; an empty list removes the area.
pub(crate) fn rules_patch(area_id: &str, rules: &[String]) -> Json {
	let mut areas = Obj::new();
	areas.insert(area_id, if rules.is_empty() { Json::Null } else { Json::from(rules.to_vec()) });
	json!({ "rules": Json::Obj(areas) })
}

/// Appends one cleaned rule to `existing`, enforcing `RULE_MAX_CHARS`, `RULES_MAX`, and uniqueness.
pub(crate) fn add_rule_line(existing: &[String], raw: &str) -> Result<Vec<String>, &'static str> {
	let cleaned = clean_line(raw, RULE_MAX_CHARS);
	if cleaned.is_empty() {
		return Err("Write a rule first.");
	}
	if existing.contains(&cleaned) {
		return Err("You already have that rule.");
	}
	if existing.len() >= RULES_MAX {
		return Err("You can keep up to 20 rules in one area.");
	}
	let mut next = existing.to_vec();
	next.push(cleaned);
	Ok(next)
}

/// Returns the prompt segments belonging to `area`, in panel order.
pub(crate) fn area_parts<'a>(area: &TeachingAreaMeta, segments: &'a [PromptSegmentRecord]) -> Vec<&'a PromptSegmentRecord> {
	area.parts.iter().filter_map(|path| segments.iter().find(|s| s.path == *path)).collect()
}

/// True when any part of `area` has a learner-saved override.
pub(crate) fn area_edited(area: &TeachingAreaMeta, segments: &[PromptSegmentRecord]) -> bool {
	area_parts(area, segments).iter().any(|s| s.override_text.is_some())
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

// ─── Plugins model ───────────────────────────────────────────────────────────

fn join_words(words: &[String]) -> String {
	match words.len() {
		0 => String::new(),
		1 => words[0].clone(),
		n => format!("{} and {}", words[..n - 1].join(", "), words[n - 1]),
	}
}

/// What godspeed states about a plugin from its manifest ("Uses Quigley and the space's facts.").
pub(crate) fn plugin_facts(network: &[String], uses: &[String], agent_name: &str) -> String {
	let mut parts = Vec::new();
	if uses.iter().any(|u| u == "agent") {
		parts.push(agent_name.to_owned());
	}
	if uses.iter().any(|u| u == "space") {
		parts.push("the space's facts".to_owned());
	}
	parts.extend(network.iter().cloned());
	if parts.is_empty() { String::new() } else { format!("Uses {}.", join_words(&parts)) }
}

/// The description line under a plugin's name: its sentence followed by godspeed's facts.
pub(crate) fn plugin_line(description: &str, network: &[String], uses: &[String], agent_name: &str) -> String {
	let trimmed = description.trim();
	let about = if trimmed.ends_with(['.', '!', '?']) { trimmed.to_owned() } else { format!("{trimmed}.") };
	let facts = plugin_facts(network, uses, agent_name);
	if facts.is_empty() { about } else { format!("{about} {facts}") }
}

/// Listed plugins that are not yet installed, in catalog order.
pub(crate) fn addable_plugins<'a>(listed: &'a [ListedPluginRecord], installed: &[InstalledPluginRecord]) -> Vec<&'a ListedPluginRecord> {
	listed.iter().filter(|entry| !installed.iter().any(|p| p.id == entry.id)).collect()
}

/// Returns the catalog entry if an installed plugin came from the catalog and a newer tag/repo/path exists.
pub(crate) fn update_for_plugin<'a>(plugin: &InstalledPluginRecord, listed: &'a [ListedPluginRecord]) -> Option<&'a ListedPluginRecord> {
	let InstalledPluginState::Loaded(loaded) = &plugin.state else { return None };
	let source = loaded.source.as_ref()?;
	listed.iter().find(|e| e.id == plugin.id && (e.repo != source.repo || e.tag != source.tag || e.path != source.path))
}

/// Extracts saved-by-agent rule timestamps indexed by `(area_id, rule_text)`.
pub(crate) fn saved_rule_times_map(raw: &[Json]) -> HashMap<(String, String), String> {
	let mut map = HashMap::new();
	for item in raw {
		if let (Some(area), Some(text), Some(at)) = (item["where"]["area"].as_str(), item["text"].as_str(), item["at"].as_str()) {
			map.insert((area.to_owned(), text.to_owned()), at.to_owned());
		}
	}
	map
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;
	use crate::records::settings_agent::AgentCheckRow;
	use crate::records::settings_plugins::{LoadedPlugin, PluginSourceRecord};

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
		assert!(compact.row.signing.as_ref().is_some_and(|s| s.takes_code));

		let mut free_health = ready_health.clone();
		free_health.checks[1].state = "failed".to_owned();
		free_health.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "freeAccount".to_owned(), reason: None, needs: None, link: None });
		assert_eq!(card_rows(Some(&free_health), None)[1].fact.as_deref(), Some("Free account; teaching needs Pro, Max or Ultra"));
		assert_eq!(compact_card(Some(&free_health), None).map(|card| card.sentence).as_deref(), Some("Claude Code needs Pro, Max or Ultra."));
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
		assert_eq!(not_signed_in.title.as_deref(), Some("Sign in to Claude Code to ask."));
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
		assert_eq!(no_node.fix, Some(SetupFix::Install { link: SharedString::from("https://nodejs.org") }));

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
		assert_eq!(free.fix, Some(SetupFix::Install { link: SharedString::from("https://claude.ai/upgrade") }));
	}

	#[test]
	fn teaching_patches_and_rule_limits_work_cleanly() {
		assert_eq!(stringify(&tool_patch("demo", false)), r#"{"tools":{"demo":false}}"#);
		assert_eq!(stringify(&quiz_style_patch(true)), r#"{"tools":{"explain":true}}"#);
		assert_eq!(stringify(&graph_tools_patch(false)), r#"{"graphTools":{"enabled":false}}"#);
		assert_eq!(stringify(&rules_patch("voice", &["Keep answers short.".to_owned()])), r#"{"rules":{"voice":["Keep answers short."]}}"#);
		assert_eq!(stringify(&rules_patch("voice", &[])), r#"{"rules":{"voice":null}}"#);
		assert_eq!(tavily_usage_line(Some(1000)), "of 1,000 searches used this month");
		assert!(add_rule_line(&["Short.".to_owned()], "Short.").is_err());
	}

	#[test]
	fn plugin_line_addable_and_update_detection_match_spec() {
		assert_eq!(
			plugin_line("Flashcards for spaced review", &["anki.example".to_owned()], &["agent".to_owned(), "space".to_owned()], "Quigley"),
			"Flashcards for spaced review. Uses Quigley, the space's facts and anki.example."
		);
		let installed = vec![InstalledPluginRecord {
			id: "cards".to_owned(),
			folder: "/tmp/cards".to_owned(),
			state: InstalledPluginState::Loaded(Box::new(LoadedPlugin {
				name: "Cards".to_owned(),
				description: "Cards".to_owned(),
				version: "1.0.0".to_owned(),
				author: "Team".to_owned(),
				network: Vec::new(),
				uses: Vec::new(),
				enabled: true,
				values: HashMap::new(),
				settings: Vec::new(),
				source: Some(PluginSourceRecord { repo: "org/cards".to_owned(), tag: "v1.0.0".to_owned(), path: None }),
			})),
		}];
		let listed = vec![
			ListedPluginRecord { id: "cards".to_owned(), repo: "org/cards".to_owned(), tag: "v1.1.0".to_owned(), path: None, name: "Cards".to_owned(), description: "Cards".to_owned(), network: Vec::new(), uses: Vec::new() },
			ListedPluginRecord { id: "quiz".to_owned(), repo: "org/quiz".to_owned(), tag: "v1.0.0".to_owned(), path: None, name: "Quiz".to_owned(), description: "Quiz".to_owned(), network: Vec::new(), uses: Vec::new() },
		];
		assert_eq!(addable_plugins(&listed, &installed).len(), 1);
		assert!(update_for_plugin(&installed[0], &listed).is_some());
	}
}
