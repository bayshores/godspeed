//! Immutable per-frame view model of the unified Study hub (`AskModel`), computed from `AskPage`
//! and `Feed` for `quiet::ask` and `quiet::ask_chats`.

use std::collections::HashSet;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, ScrollHandle, SharedString};
use gs_services::app::agent_models::Model;

use super::ask::AskPage;
use super::ask_actions::SessionFilter;
use crate::derive::activity::{Ago, ago, ago_label};
use crate::derive::ideas::{IdeaFacts, IdeaGroup, Starter, everything, starters_for};
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::{FailLine, agent_label};
use crate::frame::Frame;
use crate::pages::home::{SpaceRef, open_refs};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::ask::{AgentHealthSummary, AskDesk, SessionSummary};
use crate::records::feed::{Feed, Snapshot};
use crate::records::lesson_start::LessonStartState;
use crate::writing::WritingBox;

/// One precomputed row in the Study hub's Sessions sidebar (filtered, with resolved space color,
/// display title, `derive_progress` unfinished state, and relative age label).
#[derive(Clone)]
pub(crate) struct SessionRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) display_title: SharedString,
	pub(crate) is_lesson: bool,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) color_index: Option<usize>,
	pub(crate) running: bool,
	pub(crate) asking: bool,
	pub(crate) unfinished: bool,
	pub(crate) age: SharedString,
}

/// One rendered message block in the active Study quick-chat thread.
#[derive(Clone)]
pub(crate) enum AskThreadItem {
	You {
		text: SharedString,
		files: Vec<LearnerFile>,
	},
	Teacher {
		text: Entity<TeacherText>,
	},
}

/// Immutable snapshot of the unified Study hub passed to `quiet::ask` for one render.
pub(crate) struct AskModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) ask: Entity<AskPage>,
	pub(crate) teacher: SharedString,
	pub(crate) chat_id: Option<SharedString>,
	/// Filtered, precomputed rows for the Sessions list.
	pub(crate) sessions: Read<Vec<SessionRow>>,
	/// True when the learner has at least one session overall (even if the active filter hides it).
	pub(crate) has_sessions: bool,
	/// Active filter after falling back to `All` when a filtered space was deleted.
	pub(crate) filter: SessionFilter,
	pub(crate) thread: Vec<AskThreadItem>,
	pub(crate) asks_date: bool,
	pub(crate) running: bool,
	pub(crate) desk: Option<AskDesk>,
	pub(crate) failure: Option<FailLine>,
	pub(crate) lesson_error: Option<SharedString>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	pub(crate) can_study: bool,
	pub(crate) can_ask: bool,
	pub(crate) models: Vec<Model>,
	pub(crate) current_model_id: Option<SharedString>,
	pub(crate) current_effort: Option<SharedString>,
	pub(crate) has_facts: bool,
	pub(crate) pick_count: usize,
	pub(crate) quick_check_due: usize,
	pub(crate) quick_check_open: bool,
	pub(crate) starters: Vec<Starter>,
	pub(crate) all_ideas: Vec<IdeaGroup>,
	pub(crate) all_ideas_open: bool,
	pub(crate) health: AgentHealthSummary,
	pub(crate) setup_busy: bool,
	pub(crate) setup_error: Option<SharedString>,
	pub(crate) login_code_input: Entity<InputState>,
	pub(crate) thread_scroll: ScrollHandle,
	pub(crate) chats_scroll: ScrollHandle,
	/// The open spaces, for the picker and sidebar filter.
	pub(crate) open: Vec<SpaceRef>,
	/// Every space, closed ones too, for the color square of a session or idea about one.
	pub(crate) known: Vec<SpaceRef>,
	/// The space a new session is about: the picked one, or else the one whose page was open last.
	pub(crate) space: Option<SpaceRef>,
	/// The italic line beside the page title.
	pub(crate) line: SharedString,
}

impl AskModel {
	/// Builds the view model from `AskPage` and `Feed` for one frame.
	pub(crate) fn new(
		feed: &Feed,
		frame: Entity<Frame>,
		ask: Entity<AskPage>,
		active_space: Option<&SharedString>,
		start: &LessonStartState,
		now_ms: i64,
		cx: &App,
	) -> AskModel {
		let page = ask.read(cx);
		let data = feed.data();
		let teacher = data.teacher_name();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let deadlines = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let gaps = data.deadlines.ready().map(|d| d.gaps.as_slice()).unwrap_or(&[]);
		let open = open_refs(data);
		let known: Vec<SpaceRef> = spaces.iter().map(SpaceRef::of).collect();
		let space = new_chat_space(page.space.as_ref(), active_space, &open).cloned();
		let space_id = space.as_ref().map(|space| &space.id);
		let space_files = space_id.and_then(|id| data.progress.get(id)).and_then(|r| r.ready()).map_or(0, |p| p.files);
		let facts = IdeaFacts::from_feed(spaces, space_id, space_files, deadlines, gaps, page.notes_folder);
		let starters = starters_for(&facts);
		let all_ideas = everything(&facts);

		let filter = match &page.actions.filter {
			SessionFilter::Space(id) if !known.iter().any(|s| &s.id == id) => SessionFilter::All,
			other => other.clone(),
		};
		let has_sessions = page.chats.ready().is_some_and(|list| !list.is_empty());
		let unfinished = unfinished_lessons(data);
		let sessions = page.chats.map(|list| {
			let mixed = chats_are_mixed(list);
			build_session_rows(list, &filter, &known, &unfinished, mixed, now_ms)
		});

		let agent_models = &data.models;
		let current_model_id = if page.chat_id.is_some() {
			page.chat_model.clone()
		} else {
			agent_models.default_model.clone()
		};
		let current_effort = if page.chat_id.is_some() {
			page.chat_effort.clone()
		} else {
			agent_models.default_effort.clone()
		};

		let writing = page.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let has_picks = !page.facts.picks.is_empty();
		let lesson_busy = start.busy_on.is_some();
		let lesson_error = start.error.clone();
		let can_ask = !loading_files && page.health.askable && !page.sending && !lesson_busy && !has_picks && (has_text || has_files);
		let can_study = !loading_files && page.health.askable && !page.sending && !lesson_busy && (has_text || has_files || has_picks || page.inline_file.is_some());
		let can_send = if loading_files {
			false
		} else if page.running && page.chat_id.is_some() {
			page.health.askable && !page.sending && has_text && !has_files
		} else {
			page.health.askable && !page.sending && (has_text || has_files)
		};

		let desk = page.desk.as_ref().filter(|d| d.live || !d.approvals.is_empty() || !d.jobs.is_empty()).cloned();
		// Never repeat the active chat's title in the page head since the top bar displays Study › <Title>.
		let line = match &page.chats {
			Read::Ready(list) => sessions_line(list.len(), list.iter().map(|chat| chat.updated_at).max(), now_ms).into(),
			_ => SharedString::default(),
		};

		let setup = page.setup.read(cx);
		AskModel {
			frame,
			ask,
			teacher,
			chat_id: page.chat_id.clone(),
			sessions,
			has_sessions,
			filter,
			thread: page.thread.clone(),
			asks_date: page.asks_date,
			running: page.running,
			desk,
			failure: page.failure.clone(),
			lesson_error,
			writing: page.writing.clone(),
			can_send,
			can_study,
			can_ask,
			models: agent_models.models.clone(),
			current_model_id,
			current_effort,
			has_facts: !page.facts.facts.is_empty(),
			pick_count: page.facts.picks.len(),
			quick_check_due: page.quick_check.remaining(),
			quick_check_open: page.quick_check.open && page.quick_check.current().is_some(),
			starters,
			all_ideas,
			all_ideas_open: page.all_ideas_open,
			health: page.health.clone(),
			setup_busy: setup.busy,
			setup_error: setup.error.clone(),
			login_code_input: setup.code_input.clone(),
			thread_scroll: page.thread_scroll.clone(),
			chats_scroll: page.chats_scroll.clone(),
			open,
			known,
			space,
			line,
		}
	}
}

/// Collects the ids of every lesson marked `unfinished` by `derive_progress` across all loaded
/// spaces and No-space progress, keeping the Sessions rail in lockstep with Home and Progress.
fn unfinished_lessons(data: &Snapshot) -> HashSet<&str> {
	data.progress
		.values()
		.chain(std::iter::once(&data.no_space))
		.filter_map(Read::ready)
		.flat_map(|progress| progress.lessons.iter())
		.filter(|lesson| lesson.unfinished)
		.map(|lesson| lesson.chat_id.as_ref())
		.collect()
}

/// True only when at least two sessions have started on different agents; unstarted sessions
/// (`agent: None`) never flip the mixed flag.
fn chats_are_mixed(list: &[SessionSummary]) -> bool {
	let mut first: Option<&str> = None;
	for chat in list {
		let Some(agent) = chat.agent.as_deref() else { continue };
		match first {
			None => first = Some(agent),
			Some(other) if other != agent => return true,
			_ => {}
		}
	}
	false
}

fn build_session_rows(
	list: &[SessionSummary],
	filter: &SessionFilter,
	known: &[SpaceRef],
	unfinished: &HashSet<&str>,
	mixed: bool,
	now_ms: i64,
) -> Vec<SessionRow> {
	list.iter()
		.filter(|session| filter.matches(session.space_id.as_ref()))
		.map(|session| {
			let color_index = session.space_id.as_ref().and_then(|id| known.iter().find(|space| &space.id == id)).map(|space| space.color_index);
			let display_title: SharedString = match (mixed, &session.agent) {
				(true, Some(agent)) => format!("{}, {}", session.title, agent_label(agent)).into(),
				_ => session.title.clone(),
			};
			let is_lesson = session.is_lesson();
			SessionRow {
				id: session.id.clone(),
				title: session.title.clone(),
				display_title,
				is_lesson,
				space_id: session.space_id.clone(),
				color_index,
				running: session.running,
				asking: session.asking,
				unfinished: is_lesson && unfinished.contains(session.id.as_ref()),
				age: ago_label(session.updated_at, now_ms).into(),
			}
		})
		.collect()
}

/// The space a new session is about: the one picked on the page (`Some(None)` is "No space"), or
/// else `last` (the space whose page was open last), while it is open.
pub(crate) fn new_chat_space<'a>(picked: Option<&Option<SharedString>>, last: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	let named = |id: &SharedString| open.iter().find(|space| &space.id == id);
	match picked {
		Some(picked) => picked.as_ref().and_then(named),
		None => last.and_then(named),
	}
}

/// "14 sessions, the last one 2 days ago." from the session count and newest activity time.
/// Empty when zero so the Sessions empty card states it once without repeating in the header.
fn sessions_line(count: usize, newest_ms: Option<i64>, now_ms: i64) -> String {
	if count == 0 {
		return String::new();
	}
	let sessions = format!("{count} session{}", if count == 1 { "" } else { "s" });
	let when = match newest_ms.and_then(|newest| ago(newest, now_ms)) {
		None => return format!("{sessions}."),
		Some(Ago::Now) => "just now".to_owned(),
		Some(Ago::Yesterday) => "yesterday".to_owned(),
		Some(Ago::Since(span)) => format!("{span} ago"),
		Some(Ago::On(date)) => format!("on {date}"),
	};
	format!("{sessions}, the last one {when}.")
}

#[cfg(test)]
mod tests {
	use super::*;

	const DAY: i64 = 86_400_000;

	fn space(id: &str) -> SpaceRef {
		SpaceRef { id: id.into(), name: id.into(), color_index: 0 }
	}

	#[test]
	fn the_sessions_line_counts_sessions_and_says_how_long_ago_the_last_was() {
		let now = 100 * DAY;
		assert_eq!(sessions_line(0, None, now), "");
		assert_eq!(sessions_line(1, Some(now), now), "1 session, the last one just now.");
		assert_eq!(sessions_line(3, Some(now - 3 * DAY), now), "3 sessions, the last one 3 days ago.");
		assert_eq!(sessions_line(2, Some(now - DAY), now), "2 sessions, the last one yesterday.");
		assert_eq!(sessions_line(2, Some(0), now), "2 sessions.");
	}

	#[test]
	fn a_new_chat_follows_the_last_space_until_the_learner_picks_one_or_no_space() {
		let open = [space("a"), space("b")];
		let (a, b, gone) = (SharedString::from("a"), SharedString::from("b"), SharedString::from("gone"));
		let id = |found: Option<&SpaceRef>| found.map(|space| space.id.to_string());
		assert_eq!(id(new_chat_space(None, Some(&a), &open)), Some("a".to_owned()));
		assert_eq!(id(new_chat_space(None, None, &open)), None);
		assert_eq!(id(new_chat_space(None, Some(&gone), &open)), None);
		assert_eq!(id(new_chat_space(Some(&Some(b.clone())), Some(&a), &open)), Some("b".to_owned()));
		assert_eq!(id(new_chat_space(Some(&None), Some(&a), &open)), None);
		assert_eq!(id(new_chat_space(Some(&Some(gone)), Some(&a), &open)), None);
	}

	#[test]
	fn codex_only_and_unstarted_sessions_never_flip_mixed_flag_and_rows_follow_derive_progress_unfinished() {
		use gs_core::contracts::chat::ChatKind;

		let row = |id: &str, kind: ChatKind, agent: Option<&str>, space: Option<&str>| SessionSummary {
			id: id.into(),
			title: id.into(),
			kind,
			updated_at: 99 * DAY,
			agent: agent.map(Into::into),
			model: None,
			space_id: space.map(Into::into),
			running: false,
			asking: false,
		};
		let codex_only = vec![
			row("lsn_codex", ChatKind::Study, Some("codex"), Some("a")),
			row("lsn_unstarted", ChatKind::Study, None, None),
			row("talk_codex", ChatKind::Talk, Some("codex"), Some("a")),
		];
		assert!(!chats_are_mixed(&codex_only), "Codex lessons + unstarted sessions must not flip chats_mixed");

		let mixed_list = vec![
			row("lsn_codex", ChatKind::Study, Some("codex"), Some("a")),
			row("lsn_unstarted", ChatKind::Study, None, None),
			row("talk_claude", ChatKind::Talk, Some("claude"), Some("a")),
		];
		assert!(chats_are_mixed(&mixed_list));
		let unfinished = HashSet::from(["lsn_codex", "talk_claude"]);
		let rows = build_session_rows(&mixed_list, &SessionFilter::All, &[space("a")], &unfinished, true, 100 * DAY);
		assert_eq!(rows[0].display_title.as_ref(), "lsn_codex, Codex");
		assert_eq!(rows[1].display_title.as_ref(), "lsn_unstarted", "unstarted session keeps plain title");
		assert_eq!(rows[2].display_title.as_ref(), "talk_claude, Claude Code");
		assert!(rows[0].unfinished, "lesson flagged by derive_progress shows open");
		assert!(!rows[1].unfinished);
		assert!(!rows[2].unfinished, "talk chats never show lesson unfinished flag");
		assert_eq!(rows[0].color_index, Some(0));
		assert_eq!(rows[1].color_index, None);
	}
}
