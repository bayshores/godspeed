//! Pure projections of the teacher's work for its sheet: what it asked, runs, changed and readied.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::time::{self, DAY_MS, MINUTE_MS, parse_date};
use gs_core::study::progress::days_to_write;
use gs_services::turns::turn_work::StepOpens;

use super::time_left::calendar_days;
use crate::records::deadlines::Deadline;

/// Stable key for one background run so a later run of the same source never inherits abort state.
pub(crate) fn run_key(id: &str, started_at: i64) -> SharedString {
	format!("{id}@{started_at}").into()
}

/// What kind of background work a job row of the teacher's sheet stands for.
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

/// One piece of background work that runs, a job row of the teacher's sheet, oldest first.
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

/// What the teacher runs in the background, merged for its sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivityFeedData {
	pub(crate) blobs: Vec<ActivityBlob>,
	pub(crate) failed: Vec<FailedJob>,
}

/// How long something has run, in words: `12 seconds`, `3 minutes`, `1 hour 12 minutes`.
pub(crate) fn format_elapsed(ms: i64) -> String {
	let secs = (ms / 1000).max(0);
	if secs < 60 {
		return count(secs, "second");
	}
	let mins = secs / 60;
	if mins < 60 {
		return count(mins, "minute");
	}
	match mins % 60 {
		0 => count(mins / 60, "hour"),
		rest => format!("{} {}", count(mins / 60, "hour"), count(rest, "minute")),
	}
}

/// `n` of `unit`, the unit plural past one: `1 second`, `12 seconds`.
fn count(n: i64, unit: &str) -> String {
	format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// One plain line for a job in the background, in the teacher's sheet and its key's tip,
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
		"Opening" => Some("Opened"),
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

/// One folded row of what the teacher did, in its sheet.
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

/// How long ago `at_ms` was: `now`, `2 minutes ago`, `1 hour ago`, `yesterday`, `3 days ago`
/// inside a week, and the date after (`December 2`, with the year when it is not this one). Days
/// are counted on the calendar. Empty for a time that was never read.
pub(crate) fn ago_label(at_ms: i64, now_ms: i64) -> String {
	if at_ms <= 0 {
		return String::new();
	}
	let mins = (now_ms - at_ms) / MINUTE_MS;
	let hours = mins / 60;
	if mins < 1 {
		"now".to_owned()
	} else if mins < 60 {
		format!("{} ago", count(mins, "minute"))
	} else {
		match days_to_write(now_ms - at_ms, calendar_days(at_ms, now_ms)) {
			None => format!("{} ago", count(hours, "hour")),
			Some(1) => "yesterday".to_owned(),
			Some(days) if days < 7 => format!("{days} days ago"),
			Some(_) => {
				let (at, now) = (time::local(at_ms), time::local(now_ms));
				at.strftime(if at.year() == now.year() { "%B %-d" } else { "%B %-d, %Y" }).to_string()
			}
		}
	}
}

/// What a chat the learner asked in is doing, as the teacher's sheet shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskedState {
	Working,
	NeedsYou,
	/// Its last turn did not go through.
	Failed,
	Replied,
}

/// The little the teacher's sheet needs to know of a plain chat or a lesson.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatSummary {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) running: bool,
	/// Its last reply came whole: it neither failed nor was stopped.
	pub(crate) answered: bool,
	/// Its last turn did not go through.
	pub(crate) failed: bool,
	/// A terminal shows it now (the services' `inTerminal`).
	pub(crate) in_terminal: bool,
}

/// One chat the learner asked in, as the teacher's sheet lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) state: AskedState,
}

/// What is said of a chat that waits for the learner.
pub(crate) fn needs_you_line(teacher: &str) -> SharedString {
	format!("{teacher} needs you").into()
}

/// The chats the learner asked in, newest first, leaving out the one in front of them: what waits
/// on an approval, what runs, and what ended while off screen (`ended`, as `keep_ended` keeps it).
pub(crate) fn asked_rows(chats: &[ChatSummary], waiting: &[SharedString], ended: &[SharedString], shown: Option<&str>) -> Vec<AskedRow> {
	let state_of = |chat: &ChatSummary| {
		if waiting.contains(&chat.id) {
			Some(AskedState::NeedsYou)
		} else if chat.running {
			Some(AskedState::Working)
		} else if !ended.contains(&chat.id) {
			None
		} else if chat.failed {
			Some(AskedState::Failed)
		} else {
			Some(AskedState::Replied)
		}
	};
	chats
		.iter()
		.filter(|chat| !in_front(chat, shown))
		.filter_map(|chat| Some(AskedRow { id: chat.id.clone(), title: chat.title.clone(), state: state_of(chat)? }))
		.collect()
}

/// Keeps the chats whose turn ended off screen, with a whole reply or a failure, until the learner
/// opens them or they run again: those kept so far (`ended`), those that ran `before`, those that
/// `settled` before any snapshot saw them run, and those that failed since `before` or that it does
/// not know. A chat the learner stopped is not kept.
pub(crate) fn keep_ended(ended: &[SharedString], before: &[ChatSummary], now: &[ChatSummary], settled: &[SharedString], shown: Option<&str>) -> Vec<SharedString> {
	let ran: HashSet<&SharedString> = before.iter().filter(|c| c.running).map(|c| &c.id).collect();
	now.iter()
		.filter(|c| !c.running && (c.answered || c.failed) && !in_front(c, shown))
		.filter(|c| ended.contains(&c.id) || ran.contains(&c.id) || settled.contains(&c.id) || (c.failed && !before.iter().any(|b| b.failed && b.id == c.id)))
		.map(|c| c.id.clone())
		.collect()
}

/// Whether the learner has the chat in front of them, in the window or in a terminal, so its
/// reply is read as it comes.
pub(crate) fn in_front(chat: &ChatSummary, shown: Option<&str>) -> bool {
	chat.in_terminal || shown == Some(chat.id.as_ref())
}

/// One step reported by `teacher_work`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TeacherStep {
	pub(crate) id: SharedString,
	pub(crate) at_ms: i64,
	pub(crate) text: SharedString,
	/// The file it read, which its row in Follow's slip opens.
	pub(crate) opens: Option<StepOpens>,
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
	Step { id: SharedString, at_ms: i64, text: SharedString, opens: Option<StepOpens> },
	Change { id: SharedString, at_ms: i64, text: SharedString, action: Box<AgentActionRecord> },
}

impl TimelineRow {
	pub(crate) fn at_ms(&self) -> i64 {
		match self {
			TimelineRow::Step { at_ms, .. } | TimelineRow::Change { at_ms, .. } => *at_ms,
		}
	}

	pub(crate) fn id(&self) -> &SharedString {
		match self {
			TimelineRow::Step { id, .. } | TimelineRow::Change { id, .. } => id,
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
	let mut rows: Vec<TimelineRow> = round.steps.iter().map(|s| TimelineRow::Step { id: s.id.clone(), at_ms: s.at_ms, text: s.text.clone(), opens: s.opens.clone() }).collect();
	for action in recent {
		if is_agent_entry(action) && !action.background && action.at_ms >= since {
			rows.push(TimelineRow::Change { id: action.id.clone(), at_ms: action.at_ms, text: action.label.clone(), action: Box::new(action.clone()) });
		}
	}
	rows.sort_by_key(TimelineRow::at_ms);
	rows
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

/// Soonest open deadline within its last 24 hours, hidden on the "+" page and on its own deadline
/// page.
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
	fn times_and_past_tense_read_as_words() {
		assert_eq!(format_elapsed(-500), "0 seconds");
		assert_eq!(format_elapsed(1_000), "1 second");
		assert_eq!(format_elapsed(45_000), "45 seconds");
		assert_eq!(format_elapsed(184_000), "3 minutes");
		assert_eq!(format_elapsed(3_600_000), "1 hour");
		assert_eq!(format_elapsed(4_320_000), "1 hour 12 minutes");
		let now = parse_date("2026-11-29T12:00:00Z").unwrap();
		assert_eq!(ago_label(0, now), "");
		assert_eq!(ago_label(now - 30_000, now), "now");
		assert_eq!(ago_label(now - MINUTE_MS, now), "1 minute ago");
		assert_eq!(ago_label(now - 2 * 3_600_000, now), "2 hours ago");
		assert_eq!(ago_label(now - DAY_MS, now), "yesterday");
		assert_eq!(ago_label(now - 3 * DAY_MS, now), "3 days ago");
		assert_eq!(ago_label(now - 10 * DAY_MS, now), "November 19");
		let wednesday = parse_date("2026-11-25T10:00").unwrap();
		assert_eq!(ago_label(parse_date("2026-11-23T23:00").unwrap(), wednesday), "2 days ago", "35 hours can hold two midnights");
		assert_eq!(ago_label(parse_date("2026-11-24T09:00").unwrap(), wednesday), "yesterday");
		assert_eq!(past_label("Adding HW 5"), "Added HW 5");
		assert_eq!(past_label("Opening Midterm"), "Opened Midterm");
		assert_eq!(past_label("Opened notes"), "Opened notes");
		assert_eq!(fmt_tokens(45_231), "45.2k");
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
	fn a_chat_a_terminal_shows_is_in_front_until_its_last_terminal_leaves() {
		let talk = |running, answered, in_terminal| ChatSummary { id: "t1".into(), title: "Pointers".into(), running, answered, failed: false, in_terminal };
		// A reply that settles while a terminal shows the chat was read there.
		assert!(keep_ended(&[], &[talk(true, false, true)], &[talk(false, true, true)], &[], None).is_empty());
		assert!(asked_rows(&[talk(false, true, true)], &[], &["t1".into()], None).is_empty());
		// Once the last terminal left, a reply that settles needs the learner again.
		assert_eq!(keep_ended(&[], &[talk(true, false, false)], &[talk(false, true, false)], &[], None), [SharedString::from("t1")]);
		assert_eq!(asked_rows(&[talk(false, true, false)], &[], &["t1".into()], None).len(), 1);
		// A permission card waiting in it needs the learner too, once no terminal shows the chat.
		assert!(asked_rows(&[talk(true, false, true)], &["t1".into()], &[], None).is_empty());
		assert_eq!(asked_rows(&[talk(true, false, false)], &["t1".into()], &[], None)[0].state, AskedState::NeedsYou);
	}

	/// A chat that does not run, with whether its last reply came whole or failed.
	fn at_rest(id: &'static str, answered: bool, failed: bool) -> ChatSummary {
		ChatSummary { id: id.into(), title: id.into(), running: false, answered, failed, in_terminal: false }
	}

	#[test]
	fn a_turn_that_ended_off_screen_is_listed_until_its_chat_is_opened_or_runs_again() {
		let running = |id| ChatSummary { running: true, ..at_rest(id, false, false) };
		let now = [at_rest("t1", true, false), running("t2")];
		let ended = keep_ended(&[], &[running("t1")], &now, &[], None);
		assert_eq!(ended, [SharedString::from("t1")]);
		let states = |waiting: &[SharedString], shown| asked_rows(&now, waiting, &ended, shown).into_iter().map(|row| (row.id, row.state)).collect::<Vec<_>>();
		assert_eq!(states(&["t2".into()], None), [("t1".into(), AskedState::Replied), ("t2".into(), AskedState::NeedsYou)]);
		assert_eq!(states(&[], Some("t1")), [("t2".into(), AskedState::Working)]);
		assert_eq!(keep_ended(&ended, &now, &now, &[], None), ended, "it stays while nothing changes");
		assert!(keep_ended(&ended, &now, &now, &[], Some("t1")).is_empty(), "the learner opened it");
		assert!(keep_ended(&ended, &now, &[running("t1")], &[], None).is_empty(), "it works again");
	}

	#[test]
	fn a_failure_is_listed_as_one_and_a_stop_is_not_listed() {
		let now = [at_rest("quick", true, false), at_rest("stopped", false, false), at_rest("failed", false, true), at_rest("failed_before", false, true)];
		let settled = ["quick", "stopped", "failed"].map(SharedString::from);
		let ended = keep_ended(&[], &now, &now, &settled, None);
		let rows: Vec<_> = asked_rows(&now, &[], &ended, None).into_iter().map(|row| (row.id, row.state)).collect();
		assert_eq!(rows, [("quick".into(), AskedState::Replied), ("failed".into(), AskedState::Failed)], "turns that no snapshot saw run");
		let first = keep_ended(&[], &[], &now, &[], None);
		assert_eq!(first, ["failed", "failed_before"].map(SharedString::from), "a window's first snapshot: what failed while none was open");
		let closed_with = [at_rest("quick", true, false), at_rest("failed", true, false), at_rest("failed_before", false, true)];
		assert_eq!(keep_ended(&[], &closed_with, &now, &[], None), [SharedString::from("failed")], "what failed since the window that closed, not what it knew already");
	}

	#[test]
	fn round_timeline_merges_steps_and_non_background_agent_changes() {
		let round = TeacherRound {
			live: true,
			since_ms: Some(1_000),
			chat_id: Some("t1".into()),
			writing: false,
			steps: vec![TeacherStep { id: "s1".into(), at_ms: 1_500, text: "Reading syllabus".into(), opens: None }],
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
