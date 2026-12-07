//! Pure Activity, You asked, Recent, Graph costs, and sidebar teacher-status projections.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::time::{self, DAY_MS, MINUTE_MS, parse_date};

use crate::records::deadlines::Deadline;

/// Stable key for one background run so a later run of the same source never inherits abort state.
pub(crate) fn run_key(id: &str, started_at: i64) -> SharedString {
	format!("{id}@{started_at}").into()
}

/// What kind of background work a row in "Running in the background" represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActivityProcess {
	Job,
	Extraction,
	Request,
}

/// Last model call's token footprint vs its context limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContextFootprint {
	pub(crate) used: u64,
	pub(crate) limit: u64,
}

/// One running background item in "Running in the background", oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActivityBlob {
	pub(crate) id: SharedString,
	pub(crate) process: ActivityProcess,
	pub(crate) job_kind: Option<SharedString>,
	pub(crate) phase: Option<SharedString>,
	pub(crate) title: SharedString,
	/// The lesson's title when `title` names the job's own subject (e.g., a PDF filename).
	pub(crate) lesson_title: Option<SharedString>,
	pub(crate) chat_id: SharedString,
	pub(crate) opens_lesson: bool,
	pub(crate) started_at: i64,
	pub(crate) context: Option<ContextFootprint>,
	pub(crate) activity: SharedString,
	pub(crate) model: Option<SharedString>,
	pub(crate) steps: Option<u64>,
}

/// One background job that failed in the last 10 minutes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FailedJob {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) error: SharedString,
}

/// Merged running background feed for Activity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivityFeedData {
	pub(crate) blobs: Vec<ActivityBlob>,
	pub(crate) failed: Vec<FailedJob>,
}

/// Elapsed time as a compact ticking string: `45s`, `3m 04s`, `1h 12m`.
pub(crate) fn format_elapsed(ms: i64) -> String {
	let secs = (ms / 1000).max(0);
	if secs < 60 {
		return format!("{secs}s");
	}
	let mins = secs / 60;
	if mins < 60 {
		return format!("{mins}m {:02}s", secs % 60);
	}
	format!("{}h {:02}m", mins / 60, mins % 60)
}

/// Plain label for a background item: "Building facts", "Research", or the teacher's name.
pub(crate) fn blob_label(process: ActivityProcess, job_kind: Option<&str>, teacher: &str) -> String {
	match process {
		ActivityProcess::Extraction => "Building facts".to_owned(),
		ActivityProcess::Request => teacher.to_owned(),
		ActivityProcess::Job => match job_kind {
			Some("research") => "Research".to_owned(),
			Some("demo") => "Demo builder".to_owned(),
			Some("pdf") => "PDF reader".to_owned(),
			_ => "Job".to_owned(),
		},
	}
}

/// One plain status line for a background blob in the right-strip Peek sheet and strip tooltip,
/// delegating job status formatting to `gs_core::session::jobs::job_status_line_parts`.
pub(crate) fn background_peek_line(blob: &ActivityBlob) -> String {
	let title = blob.title.trim();
	let activity = blob.activity.trim();
	match blob.process {
		ActivityProcess::Job => gs_core::session::jobs::job_status_line_parts(blob.job_kind.as_deref(), (!title.is_empty()).then_some(title), activity),
		ActivityProcess::Extraction => {
			if title.is_empty() {
				"Building facts".to_owned()
			} else if blob.phase.as_deref() == Some("reading") {
				format!("Reading {title}")
			} else {
				format!("Building facts for {title}")
			}
		}
		ActivityProcess::Request => {
			if title.is_empty() {
				"Working".to_owned()
			} else {
				title.to_owned()
			}
		}
	}
}

/// Target of an agent action (`kind:id`, e.g. `deadline:dl_1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionTarget {
	pub(crate) kind: SharedString,
	pub(crate) id: SharedString,
}

impl ActionTarget {
	pub(crate) fn key(&self) -> SharedString {
		format!("{}:{}", self.kind, self.id).into()
	}
}

/// One action recorded by the agent, the app, or the learner (from the activity log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentActionRecord {
	pub(crate) id: SharedString,
	pub(crate) at: SharedString,
	pub(crate) at_ms: i64,
	pub(crate) agent: SharedString,
	pub(crate) label: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) target: Option<ActionTarget>,
	pub(crate) page: SharedString,
	pub(crate) removed: bool,
	pub(crate) open: bool,
	pub(crate) background: bool,
	pub(crate) stay: bool,
}

/// True when `action` came from the teacher rather than the app (`godspeed`) or learner (`you`).
pub(crate) fn is_agent_entry(action: &AgentActionRecord) -> bool {
	!matches!(action.agent.as_ref(), "godspeed" | "you")
}

/// Converts a leading present-participle verb to past tense for Recent (`Adding HW 5` -> `Added HW 5`).
pub(crate) fn past_label(label: &str) -> String {
	let trimmed = label.trim();
	let verb = trimmed.split_whitespace().next().unwrap_or("");
	let past = match verb {
		"Adding" => Some("Added"),
		"Changing" => Some("Changed"),
		"Closing" => Some("Closed"),
		"Creating" => Some("Created"),
		"Linking" => Some("Linked"),
		"Marking" => Some("Marked"),
		"Moving" => Some("Moved"),
		"Reading" => Some("Read"),
		"Removing" => Some("Removed"),
		"Reopening" => Some("Reopened"),
		"Replying" => Some("Replied"),
		"Starting" => Some("Started"),
		"Unlinking" => Some("Unlinked"),
		"Updating" => Some("Updated"),
		_ => None,
	};
	match past {
		Some(word) => format!("{word}{}", &trimmed[verb.len()..]),
		None => label.to_owned(),
	}
}

/// One collapsed row in Activity's Recent section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentRow {
	pub(crate) id: SharedString,
	pub(crate) label: SharedString,
	pub(crate) space: Option<SharedString>,
	pub(crate) at_ms: i64,
	pub(crate) action: AgentActionRecord,
	pub(crate) times: usize,
}

/// Collapses consecutive identical Recent entries into one row carrying a count and newest action.
pub(crate) fn recent_rows(actions: &[AgentActionRecord], space_name_of: impl Fn(Option<&str>) -> Option<SharedString>) -> Vec<RecentRow> {
	let mut rows: Vec<RecentRow> = Vec::new();
	for action in actions {
		let label: SharedString = past_label(&action.label).into();
		let is_space_target = action.target.as_ref().is_some_and(|t| t.kind.as_ref() == "space");
		let space = if is_space_target { None } else { space_name_of(action.space_id.as_deref()) };
		if let Some(last) = rows.last_mut()
			&& last.label == label
			&& last.space == space
		{
			last.times += 1;
		} else {
			rows.push(RecentRow { id: action.id.clone(), label, space, at_ms: action.at_ms, action: action.clone(), times: 1 });
		}
	}
	rows
}

/// How long ago something happened, as a label and in a sentence read the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ago {
	Now,
	/// `2 min`, `1 hour` or `3 days`.
	Since(String),
	Yesterday,
	/// `Nov 5`, with the year when it is not this one.
	On(String),
}

/// How long ago `at_ms` was; None for a time that was never read.
pub(crate) fn ago(at_ms: i64, now_ms: i64) -> Option<Ago> {
	if at_ms <= 0 {
		return None;
	}
	let mins = (now_ms - at_ms) / MINUTE_MS;
	if mins < 1 {
		return Some(Ago::Now);
	}
	if mins < 60 {
		return Some(Ago::Since(format!("{mins} min")));
	}
	let hours = mins / 60;
	if hours < 24 {
		return Some(Ago::Since(format!("{hours} hour{}", if hours == 1 { "" } else { "s" })));
	}
	let days = hours / 24;
	if days == 1 {
		return Some(Ago::Yesterday);
	}
	if days < 7 {
		return Some(Ago::Since(format!("{days} days")));
	}
	let at = time::local(at_ms);
	let now = time::local(now_ms);
	Some(Ago::On(if at.year() == now.year() { at.strftime("%b %-d").to_string() } else { at.strftime("%b %-d, %Y").to_string() }))
}

/// Relative time label (`now`, `2 min`, `1 hour`, `yesterday`, `3 days`, or `Nov 5`).
pub(crate) fn ago_label(at_ms: i64, now_ms: i64) -> String {
	match ago(at_ms, now_ms) {
		None => String::new(),
		Some(Ago::Now) => "now".to_owned(),
		Some(Ago::Yesterday) => "yesterday".to_owned(),
		Some(Ago::Since(span) | Ago::On(span)) => span,
	}
}

/// Status of an Ask chat listed under "You asked" in Activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskedState {
	Working,
	NeedsYou,
	Replied,
}

/// Minimal talk chat summary needed by Activity's "You asked" section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TalkSummary {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) running: bool,
	pub(crate) answered: bool,
}

/// One row in Activity's "You asked" section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) state: AskedState,
}

/// What a talk chat is doing now: waiting on an approval, running, or idle.
pub(crate) fn chat_state(chat: &TalkSummary, waiting: &[SharedString]) -> Option<AskedState> {
	if waiting.iter().any(|id| id == &chat.id) {
		Some(AskedState::NeedsYou)
	} else if chat.running {
		Some(AskedState::Working)
	} else {
		None
	}
}

/// Rows for "You asked", newest first, omitting the chat currently shown on screen.
pub(crate) fn asked_rows(chats: &[TalkSummary], waiting: &[SharedString], replied: &[SharedString], shown: Option<&str>) -> Vec<AskedRow> {
	chats
		.iter()
		.filter(|chat| shown != Some(chat.id.as_ref()))
		.filter_map(|chat| {
			let state = chat_state(chat, waiting).or_else(|| replied.iter().any(|id| id == &chat.id).then_some(AskedState::Replied))?;
			Some(AskedRow { id: chat.id.clone(), title: chat.title.clone(), state })
		})
		.collect()
}

/// Tracks plain chats that finished with a whole reply while off screen, including fast turns
/// whose `TurnSettled` arrived before an intermediate snapshot saw `running: true`.
pub(crate) fn keep_replied(
	replied: &[SharedString],
	before: &[TalkSummary],
	now: &[TalkSummary],
	settled: &[SharedString],
	shown: Option<&str>,
) -> Vec<SharedString> {
	let ran: HashSet<&str> = before.iter().filter(|c| c.running).map(|c| c.id.as_ref()).collect();
	let just_settled: HashSet<&str> = settled.iter().map(SharedString::as_ref).collect();
	now.iter()
		.filter(|c| {
			!c.running
				&& shown != Some(c.id.as_ref())
				&& (replied.iter().any(|id| id == &c.id) || ((ran.contains(c.id.as_ref()) || just_settled.contains(c.id.as_ref())) && c.answered))
		})
		.map(|c| c.id.clone())
		.collect()
}

/// One step reported by `teacher_work`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TeacherStep {
	pub(crate) id: SharedString,
	pub(crate) at_ms: i64,
	pub(crate) text: SharedString,
}

/// Live round of work from `teacher_work`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TeacherRound {
	pub(crate) live: bool,
	pub(crate) since_ms: Option<i64>,
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) writing: bool,
	pub(crate) steps: Vec<TeacherStep>,
}

/// One row of the teacher's round timeline, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TimelineRow {
	Step { id: SharedString, at_ms: i64, text: SharedString },
	Change { id: SharedString, at_ms: i64, text: SharedString, action: Box<AgentActionRecord> },
}

impl TimelineRow {
	pub(crate) fn at_ms(&self) -> i64 {
		match self {
			TimelineRow::Step { at_ms, .. } | TimelineRow::Change { at_ms, .. } => *at_ms,
		}
	}

	pub(crate) fn text(&self) -> &SharedString {
		match self {
			TimelineRow::Step { text, .. } | TimelineRow::Change { text, .. } => text,
		}
	}
}

/// Merges `round.steps` with non-background agent changes recorded since `round.since_ms`, oldest first.
pub(crate) fn round_timeline(round: &TeacherRound, recent: &[AgentActionRecord]) -> Vec<TimelineRow> {
	let Some(since) = round.since_ms else {
		return Vec::new();
	};
	let mut rows: Vec<TimelineRow> = round.steps.iter().map(|s| TimelineRow::Step { id: s.id.clone(), at_ms: s.at_ms, text: s.text.clone() }).collect();
	for action in recent {
		if is_agent_entry(action) && !action.background && action.at_ms >= since {
			rows.push(TimelineRow::Change { id: action.id.clone(), at_ms: action.at_ms, text: action.label.clone(), action: Box::new(action.clone()) });
		}
	}
	rows.sort_by_key(TimelineRow::at_ms);
	rows
}

/// One stage's token and plan summary in Graph costs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StageCost {
	pub(crate) input_tokens: u64,
	pub(crate) output_tokens: u64,
	pub(crate) unpriced_runs: u64,
	pub(crate) providers: Vec<SharedString>,
}

/// One recent extraction run in Graph costs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CostRun {
	pub(crate) title: SharedString,
	pub(crate) started_at: i64,
	pub(crate) merged_nodes: Option<u64>,
}

/// Graph cost summary for the active space (or lessons with no space).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GraphCostData {
	pub(crate) space_name: Option<SharedString>,
	pub(crate) extraction: StageCost,
	pub(crate) audit: StageCost,
	pub(crate) runs: Vec<CostRun>,
}

/// Compact token count (`45231` -> `"45.2k"`).
pub(crate) fn fmt_tokens(n: u64) -> String {
	if n < 1_000 {
		n.to_string()
	} else if n < 1_000_000 {
		format!("{:.1}k", n as f64 / 1_000.0)
	} else {
		format!("{:.2}M", n as f64 / 1_000_000.0)
	}
}

/// File path titles collapse to their base filename; lesson titles stay as written.
pub(crate) fn run_name(title: &str) -> &str {
	let looks_path = title.starts_with('/') || (title.len() >= 3 && title.as_bytes()[1] == b':' && title.as_bytes()[2] == b'\\');
	if looks_path { title.rsplit(['/', '\\']).next().unwrap_or(title) } else { title }
}

/// Plan summary sentence for Graph costs.
pub(crate) fn plan_line(costs: &GraphCostData) -> String {
	let mut seen: Vec<&str> = Vec::new();
	for provider in costs.extraction.providers.iter().chain(&costs.audit.providers) {
		if !seen.contains(&provider.as_ref()) {
			seen.push(provider.as_ref());
		}
	}
	let plans: Vec<String> = seen.into_iter().map(|p| if p == "Your agent" { "your agent's plan".to_owned() } else { format!("your {p} plan") }).collect();
	if plans.is_empty() { "Nothing is billed per use.".to_owned() } else { format!("On {}. Nothing is billed per use.", plans.join(" and ")) }
}

/// Unpriced runs across the extraction and audit stages.
pub(crate) fn display_unpriced_runs(costs: &GraphCostData) -> u64 {
	costs.extraction.unpriced_runs + costs.audit.unpriced_runs
}

/// A lesson whose reply landed while another page was open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadyLesson {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
}

/// Keeps ready lessons that still exist in `chats`, refreshing titles and appending `add` at the end.
pub(crate) fn keep_ready(ready: &[ReadyLesson], chats: &[ReadyLesson], add: Option<&str>) -> Vec<ReadyLesson> {
	let mut ids: Vec<&str> = ready.iter().map(|l| l.id.as_ref()).filter(|id| add != Some(*id)).collect();
	if let Some(added) = add {
		ids.push(added);
	}
	ids.into_iter().filter_map(|id| chats.iter().find(|c| c.id.as_ref() == id).cloned()).collect()
}

/// Soonest open deadline within its last 24 hours, hidden on Home and on its own deadline page.
pub(crate) fn due_soon<'a>(deadlines: &'a [Deadline], now_ms: i64, path: &str) -> Option<&'a Deadline> {
	if path == "/" {
		return None;
	}
	let open_id = path.strip_prefix("/space/deadline/").and_then(|rest| rest.split('/').next());
	let mut best: Option<(&Deadline, i64)> = None;
	for deadline in deadlines {
		if open_id == Some(deadline.id.as_ref()) {
			continue;
		}
		let Some(due_ms) = deadline.due_ms else { continue };
		let left = due_ms - now_ms;
		if left > 0 && left < DAY_MS && best.is_none_or(|(_, soonest)| due_ms < soonest) {
			best = Some((deadline, due_ms));
		}
	}
	best.map(|(d, _)| d)
}

/// Parses an ISO date or returns 0 when absent/invalid.
pub(crate) fn iso_ms(raw: &str) -> i64 {
	parse_date(raw).unwrap_or(0)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn action(id: &str, at_ms: i64, agent: &str, label: &str, page: &str, space_id: Option<&str>) -> AgentActionRecord {
		AgentActionRecord {
			id: id.into(),
			at: String::new().into(),
			at_ms,
			agent: agent.into(),
			label: label.into(),
			space_id: space_id.map(Into::into),
			target: None,
			page: page.into(),
			removed: false,
			open: false,
			background: false,
			stay: false,
		}
	}

	#[test]
	fn elapsed_labels_and_past_tense_match_activity_model() {
		assert_eq!(format_elapsed(-500), "0s");
		assert_eq!(format_elapsed(45_000), "45s");
		assert_eq!(format_elapsed(184_000), "3m 04s");
		assert_eq!(format_elapsed(4_320_000), "1h 12m");
		assert_eq!(blob_label(ActivityProcess::Extraction, None, "Quigley"), "Building facts");
		assert_eq!(blob_label(ActivityProcess::Request, None, "Quigley"), "Quigley");
		assert_eq!(blob_label(ActivityProcess::Job, Some("pdf"), "Quigley"), "PDF reader");
		assert_eq!(past_label("Adding HW 5"), "Added HW 5");
		assert_eq!(past_label("Opened notes"), "Opened notes");
		assert_eq!(fmt_tokens(45_231), "45.2k");
		assert_eq!(run_name("/Users/a/notes/ch3.md"), "ch3.md");
	}

	#[test]
	fn recent_rows_collapses_consecutive_identical_changes() {
		let items = vec![
			action("a1", 3000, "Claude", "Adding HW 5", "/space/deadlines", Some("s1")),
			action("a2", 2000, "Claude", "Adding HW 5", "/space/deadlines", Some("s1")),
			action("a3", 1000, "Claude", "Updating Quiz 1", "/space/deadlines", Some("s1")),
		];
		let rows = recent_rows(&items, |_| Some("Math".into()));
		assert_eq!(rows.len(), 2);
		assert_eq!(rows[0].label.as_ref(), "Added HW 5");
		assert_eq!(rows[0].times, 2);
		assert_eq!(rows[1].label.as_ref(), "Updated Quiz 1");
		assert_eq!(rows[1].times, 1);
	}

	#[test]
	fn asked_rows_and_keep_replied_track_offscreen_answers() {
		let before = vec![TalkSummary { id: "t1".into(), title: "Update Prob".into(), running: true, answered: false }];
		let now = vec![
			TalkSummary { id: "t1".into(), title: "Update Prob".into(), running: false, answered: true },
			TalkSummary { id: "t2".into(), title: "Check quiz".into(), running: true, answered: false },
		];
		let replied = keep_replied(&[], &before, &now, &[], None);
		assert_eq!(replied, vec![SharedString::from("t1")]);
		let fast_now = vec![
			TalkSummary { id: "t_fast".into(), title: "Quick ask".into(), running: false, answered: true },
			TalkSummary { id: "t_aborted".into(), title: "Stopped ask".into(), running: false, answered: false },
		];
		assert_eq!(
			keep_replied(&[], &[], &fast_now, &[SharedString::from("t_fast"), SharedString::from("t_aborted")], None),
			vec![SharedString::from("t_fast")],
			"fast plain chat that settled before any running snapshot should still appear under replied"
		);
		let rows = asked_rows(&now, &[SharedString::from("t2")], &replied, None);
		assert_eq!(rows.len(), 2);
		assert_eq!(rows[0].state, AskedState::Replied);
		assert_eq!(rows[1].state, AskedState::NeedsYou);
		let filtered = asked_rows(&now, &[], &replied, Some("t1"));
		assert_eq!(filtered.len(), 1);
		assert_eq!(filtered[0].id.as_ref(), "t2");
		assert_eq!(filtered[0].state, AskedState::Working);
	}

	#[test]
	fn round_timeline_merges_steps_and_non_background_agent_changes() {
		let round = TeacherRound {
			live: true,
			since_ms: Some(1_000),
			chat_id: Some("t1".into()),
			writing: false,
			steps: vec![TeacherStep { id: "s1".into(), at_ms: 1_500, text: "Reading syllabus".into() }],
		};
		let mut bg = action("a_bg", 1_600, "Claude", "Checked space", "/", None);
		bg.background = true;
		let recent = vec![
			action("a_old", 900, "Claude", "Old edit", "/", None),
			action("a_you", 1_700, "you", "Learner edit", "/", None),
			bg,
			action("a_new", 2_000, "Claude", "Added HW 6", "/space/deadlines", Some("s1")),
		];
		let rows = round_timeline(&round, &recent);
		assert_eq!(rows.len(), 2);
		assert_eq!(rows[0].text().as_ref(), "Reading syllabus");
		assert_eq!(rows[1].text().as_ref(), "Added HW 6");
	}

	#[test]
	fn due_soon_hides_on_home_and_picks_soonest_within_day() {
		let now = parse_date("2026-11-29T12:00:00Z").unwrap();
		let mk = |id: &str, hours: i64| Deadline {
			id: id.into(),
			space_id: "s1".into(),
			space_name: "Prob".into(),
			name: id.into(),
			kind: "exam".into(),
			date: "2026-11-29".into(),
			time: None,
			due_ms: Some(now + hours * 3_600_000),
			done_at: None,
		};
		let list = vec![mk("d_far", 30), mk("d_late", -2), mk("d_soon", 5), mk("d_sooner", 2)];
		assert!(due_soon(&list, now, "/").is_none());
		assert_eq!(due_soon(&list, now, "/space").map(|d| d.id.as_ref()), Some("d_sooner"));
		assert_eq!(due_soon(&list, now, "/space/deadline/d_sooner").map(|d| d.id.as_ref()), Some("d_soon"));
	}

	#[test]
	fn background_peek_line_names_the_running_work_plainly() {
		let base = ActivityBlob {
			id: "j1".into(),
			process: ActivityProcess::Job,
			job_kind: Some("pdf".into()),
			phase: None,
			title: "CSE29 Study Guide.pdf".into(),
			lesson_title: Some("PA5".into()),
			chat_id: "c1".into(),
			opens_lesson: true,
			started_at: 0,
			context: None,
			activity: "pdf_render: 29 @150dpi".into(),
			model: None,
			steps: Some(3),
		};
		assert_eq!(background_peek_line(&base), "Looking closely at page 29 of CSE29 Study Guide.pdf");
		let demo = ActivityBlob { job_kind: Some("demo".into()), title: "Memory layout".into(), activity: "run_demo".into(), ..base.clone() };
		assert_eq!(background_peek_line(&demo), "Building Memory layout, testing");
		let extract = ActivityBlob { process: ActivityProcess::Extraction, job_kind: None, phase: Some("reading".into()), title: "06_Counting.pdf".into(), activity: String::new().into(), ..base };
		assert_eq!(background_peek_line(&extract), "Reading 06_Counting.pdf");
	}
}
