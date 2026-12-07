//! Pure view derivations shared by One Window's Space and Home screens:
//! teacher headline, featured Continue hero, merged Earlier sessions, right-column deadlines,
//! unified Made list (cheat sheets, mocks, Obsidian/Notes), and grouped/filtered left Files list.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::file_groups::file_groups;
use gs_core::study::homework::has_problems;
use gs_core::study::progress::TopicStatus;
use gs_json::Json;

use super::home::{month_day, weekday};
use super::progress::day_word;
use super::search::LessonSummary;
use super::time_left::{self, calendar_days};
use crate::pages::home::SpaceRef;
use crate::records::deadlines::Deadline;
use crate::records::files::SpaceFile;
use crate::records::progress::{Count, DeadlineProgress, LessonRow, SpaceProgress};
use crate::records::space_study::Outcome;

/// Default number of earlier sessions shown on Space at rest before clicking "All N sessions".
pub(crate) const SPACE_EARLIER_LIMIT: usize = 3;
/// Default number of chats shown in Space's left `Chats` rail before clicking "All N chats".
pub(crate) const SPACE_LEFT_CHATS_LIMIT: usize = 5;

/// What pressing the hero `Continue` button opens or starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContinueTarget {
	Lesson { chat_id: SharedString },
	Deadline { space_id: SharedString, deadline_id: SharedString, homework: bool },
	Topic { space_id: SharedString, topic_id: String },
	PathTopic { space_id: SharedString, topic_id: String },
}

/// The featured Continue action row under the headline on Space and Home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContinueHero {
	pub(crate) button_label: &'static str,
	pub(crate) title: SharedString,
	pub(crate) space_color: usize,
	pub(crate) show_space_square: bool,
	pub(crate) blocks: Option<Count>,
	pub(crate) target: ContinueTarget,
}

impl ContinueHero {
	/// Chat id of the featured lesson when this hero continues an existing lesson, so Earlier skips it.
	pub(crate) fn chat_id(&self) -> Option<&str> {
		match &self.target {
			ContinueTarget::Lesson { chat_id } => Some(chat_id.as_ref()),
			_ => None,
		}
	}
}

/// Visual suffix of one row in the `Earlier` sessions list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EarlierKind {
	/// Unfinished lesson showing step/problem squares and `done of total` in spot ink.
	InProgress { done: u32, total: u32 },
	/// Settled session showing optional colored answer squares and a date word (`Yesterday`, `Dec 3`).
	Finished { answers: Vec<Outcome>, day: SharedString },
}

/// One row in the `Earlier` sessions list on Space or Home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EarlierRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) color_index: Option<usize>,
	pub(crate) kind: EarlierKind,
}

/// What clicking a row in the right-column `Made` list opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MadeKind {
	CheatSheet { space_id: SharedString, deadline_id: SharedString },
	Mock { space_id: SharedString, mock_id: SharedString },
	Note { space_id: SharedString, path: Option<SharedString>, obsidian: bool },
}

/// One row in the right-column `Made` list (cheat sheets, mocks, Obsidian/Notes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MadeItem {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) meta: SharedString,
	pub(crate) kind: MadeKind,
}

/// Featured next deadline card at the top of the right column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FeaturedDeadline {
	pub(crate) id: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) color_index: usize,
	pub(crate) title: SharedString,
	/// Large numeral or short word in the colored top banner (e.g. `"3"`, `"today"`).
	pub(crate) count_num: SharedString,
	/// Unit beside the numeral in the colored top banner (e.g. `"days"`, `"day late"`, `""`).
	pub(crate) count_unit: SharedString,
	/// Compact day label on the supporting line (e.g. `"Tuesday"`, `"Dec 15"`).
	pub(crate) day_label: SharedString,
	/// Weakest-first topic readiness squares for this deadline.
	pub(crate) statuses: Vec<TopicStatus>,
	/// Readiness text beside the squares (e.g. `"65% ready"`, `"2 of 7 done"`).
	pub(crate) ready_label: Option<SharedString>,
	/// Short relative due phrase (e.g. `"in 3 days"`, `"today"`, `"1 day late"`).
	pub(crate) relative_due: SharedString,
	pub(crate) homework: bool,
	pub(crate) late: bool,
}

/// One chat row in a left `Chats` rail: a space's, or Home's (the chats with no space).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeftChatRow {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) steps_done: u32,
	pub(crate) steps_total: u32,
}

/// One compact row in the later deadlines list below the featured deadline card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaterDeadline {
	pub(crate) id: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) color_index: usize,
	pub(crate) title: SharedString,
	/// Short right-aligned date (`"Wed 9"`, `"Dec 15"`, `"Fri 4"`).
	pub(crate) date_label: SharedString,
	pub(crate) late: bool,
}

/// One file row inside the Space left `Files` column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeftFileRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) is_new: bool,
}

/// One collapsible group inside the Space left `Files` column (`Lectures`, `Assignments`, etc.).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeftFileGroup {
	pub(crate) key: SharedString,
	pub(crate) label: SharedString,
	pub(crate) files: Vec<LeftFileRow>,
}

/// Grouped and filtered files for the Space left `Files` column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LeftFilesView {
	pub(crate) groups: Vec<LeftFileGroup>,
	pub(crate) root_files: Vec<LeftFileRow>,
}

impl LeftFilesView {
	pub(crate) fn is_empty(&self) -> bool {
		self.groups.is_empty() && self.root_files.is_empty()
	}
}

/// Picks the teacher's one-sentence headline on a Space: saved teacher note first, else next-up
/// weak topic / upcoming deadline sentence, else a clean plain fallback.
pub(crate) fn teacher_headline(progress: &SpaceProgress, open_deadlines: &[&Deadline]) -> SharedString {
	if let Some(note) = &progress.note
		&& !note.text.trim().is_empty()
	{
		return note.text.clone();
	}
	let next_deadline = open_deadlines.first().copied();
	if let Some(topic) = progress.work_on_next.first() {
		if let Some(dl) = next_deadline {
			return format!("Focus on {} ahead of {}.", topic.name, dl.name).into();
		}
		return format!("Start with {}.", topic.name).into();
	}
	if let Some(dl) = next_deadline {
		return format!("{} is coming up next.", dl.name).into();
	}
	if let Some(next_up) = &progress.next_up {
		return format!("Next on your path is {next_up}.").into();
	}
	SharedString::from("What do you want to work on?")
}

/// Picks the featured Continue row for one Space.
pub(crate) fn space_continue_hero(
	space: &SpaceRef,
	progress: &SpaceProgress,
	open_deadlines: &[&Deadline],
) -> Option<ContinueHero> {
	if let Some(lesson) = progress.lessons.iter().find(|l| l.unfinished) {
		return Some(ContinueHero {
			button_label: "Continue",
			title: lesson.title.clone(),
			space_color: space.color_index,
			show_space_square: false,
			blocks: lesson.blocks(),
			target: ContinueTarget::Lesson { chat_id: lesson.chat_id.clone() },
		});
	}
	if let Some(path) = &progress.path
		&& let Some(next_id) = &path.next_id
		&& let Some(topic) = path.topics.iter().find(|t| &t.id == next_id)
	{
		return Some(ContinueHero {
			button_label: "Continue",
			title: topic.name.clone(),
			space_color: space.color_index,
			show_space_square: false,
			blocks: None,
			target: ContinueTarget::PathTopic { space_id: space.id.clone(), topic_id: topic.id.to_string() },
		});
	}
	if let Some(dl) = open_deadlines.first().copied() {
		return Some(ContinueHero {
			button_label: "Study",
			title: dl.name.clone(),
			space_color: space.color_index,
			show_space_square: false,
			blocks: None,
			target: ContinueTarget::Deadline {
				space_id: space.id.clone(),
				deadline_id: dl.id.clone(),
				homework: has_problems(&dl.kind),
			},
		});
	}
	progress.work_on_next.first().map(|topic| ContinueHero {
		button_label: "Study",
		title: topic.name.clone(),
		space_color: space.color_index,
		show_space_square: false,
		blocks: None,
		target: ContinueTarget::Topic { space_id: space.id.clone(), topic_id: topic.topic_id.to_string() },
	})
}

/// Merges lessons and quick Talk chats into `Earlier` rows, excluding `exclude_chat_id` (the
/// featured `Continue` lesson), filtered to `space_filter` when inside a Space, and capped to
/// `limit` when collapsed. Returns `(shown_rows, total_matching_count)`.
pub(crate) fn earlier_rows(
	sessions: &[LessonSummary],
	progress_lessons: &[&LessonRow],
	known_spaces: &[SpaceRef],
	space_filter: Option<&str>,
	exclude_chat_id: Option<&str>,
	limit: Option<usize>,
	now_ms: i64,
) -> (Vec<EarlierRow>, usize) {
	let by_chat: HashMap<&str, &LessonRow> = progress_lessons.iter().map(|row| (row.chat_id.as_ref(), *row)).collect();
	let color_of = |space_id: &Option<SharedString>| {
		space_id.as_deref().and_then(|id| known_spaces.iter().find(|s| s.id.as_ref() == id).map(|s| s.color_index))
	};

	let mut all: Vec<(SharedString, EarlierRow)> = Vec::new();
	let mut seen: HashSet<&str> = HashSet::new();

	// Start from `sessions` (all saved sessions), sorted newest first.
	for item in sessions {
		if exclude_chat_id == Some(item.id.as_ref()) {
			continue;
		}
		if let Some(target_space) = space_filter
			&& item.space_id.as_deref() != Some(target_space)
		{
			continue;
		}
		seen.insert(item.id.as_ref());
		let kind = if let Some(row) = by_chat.get(item.id.as_ref()) {
			row_earlier_kind(row, now_ms)
		} else {
			EarlierKind::Finished { answers: Vec::new(), day: day_word(&item.updated_at, now_ms).into() }
		};
		let title = by_chat.get(item.id.as_ref()).map_or_else(|| item.title.clone(), |row| row.title.clone());
		all.push((
			item.updated_at.clone(),
			EarlierRow {
				id: item.id.clone(),
				title,
				space_id: item.space_id.clone(),
				color_index: color_of(&item.space_id),
				kind,
			},
		));
	}

	// Include any `progress_lessons` not yet present in `sessions` (e.g. fixed-feed tests where
	// `Snapshot::lessons` is empty while `SpaceProgress::lessons` holds rows).
	for row in progress_lessons {
		if seen.contains(row.chat_id.as_ref()) || exclude_chat_id == Some(row.chat_id.as_ref()) {
			continue;
		}
		let sp_id = space_filter.map(|id| SharedString::from(id.to_owned()));
		let color = sp_id.as_deref().and_then(|id| known_spaces.iter().find(|s| s.id.as_ref() == id).map(|s| s.color_index));
		all.push((
			SharedString::from(row.updated_at.clone()),
			EarlierRow {
				id: row.chat_id.clone(),
				title: row.title.clone(),
				space_id: sp_id,
				color_index: color,
				kind: row_earlier_kind(row, now_ms),
			},
		));
	}

	all.sort_by(|a, b| b.0.cmp(&a.0));
	let mut rows: Vec<EarlierRow> = all.into_iter().map(|(_, r)| r).collect();
	let total = rows.len();
	if let Some(cap) = limit {
		rows.truncate(cap);
	}
	(rows, total)
}

fn row_earlier_kind(row: &LessonRow, now_ms: i64) -> EarlierKind {
	if row.unfinished
		&& let Some(blocks) = row.blocks()
	{
		return EarlierKind::InProgress { done: blocks.done, total: blocks.total };
	}
	let answers = row.answers.iter().map(|a| a.outcome).collect();
	EarlierKind::Finished { answers, day: day_word(&row.updated_at, now_ms).into() }
}

/// Builds unified `Made` entries (cheat sheets, mocks, Obsidian/Notes) for one Space or across all
/// open spaces on Home.
pub(crate) fn made_rows(
	spaces: &[SpaceRef],
	progress_by_space: &HashMap<SharedString, &SpaceProgress>,
	space_filter: Option<&str>,
) -> Vec<MadeItem> {
	let mut items = Vec::new();
	for space in spaces {
		if let Some(target) = space_filter
			&& space.id.as_ref() != target
		{
			continue;
		}
		let Some(prog) = progress_by_space.get(&space.id) else { continue };
		for sheet in &prog.made_sheets {
			let meta: SharedString = if sheet.running {
				"Making".into()
			} else if sheet.pages == 1 {
				"1 page".into()
			} else {
				format!("{} pages", sheet.pages).into()
			};
			items.push(MadeItem {
				id: format!("sheet:{}:{}", space.id, sheet.deadline_id).into(),
				title: sheet.title.clone(),
				meta,
				kind: MadeKind::CheatSheet { space_id: space.id.clone(), deadline_id: sheet.deadline_id.clone() },
			});
		}
		for mock in &prog.made_mocks {
			let meta: SharedString = match mock.state {
				MockState::Graded => format!("{} of {} right", mock.solved, mock.total).into(),
				MockState::Running | MockState::Paused => "In progress".into(),
				MockState::Grading => "Grading".into(),
				MockState::Writing => "Writing".into(),
				MockState::Ready => "Ready".into(),
			};
			items.push(MadeItem {
				id: format!("mock:{}:{}", space.id, mock.id).into(),
				title: mock.title.clone(),
				meta,
				kind: MadeKind::Mock { space_id: space.id.clone(), mock_id: mock.id.clone() },
			});
		}
		let notes_word = if prog.notes_is_obsidian { "Obsidian" } else { "Notes" };
		for note in &prog.notes {
			let title: SharedString = if note.name.to_lowercase().ends_with("notes") {
				note.name.clone()
			} else {
				format!("{} notes", note.name).into()
			};
			items.push(MadeItem {
				id: format!("note:{}:{}", space.id, note.name).into(),
				title,
				meta: notes_word.into(),
				kind: MadeKind::Note { space_id: space.id.clone(), path: note.path.clone(), obsidian: prog.notes_is_obsidian },
			});
		}
	}
	items
}

/// Splits open deadlines into one featured card (soonest upcoming, or first overdue if none are
/// upcoming) and the remaining later/other deadlines list.
pub(crate) fn right_deadlines(
	open_deadlines: &[&Deadline],
	spaces: &[SpaceRef],
	deadline_progress: &HashMap<&str, &DeadlineProgress>,
	now_ms: i64,
) -> (Option<FeaturedDeadline>, Vec<LaterDeadline>) {
	if open_deadlines.is_empty() {
		return (None, Vec::new());
	}
	let color_of = |space_id: &str| spaces.iter().find(|s| s.id.as_ref() == space_id).map_or(0, |s| s.color_index);

	// Prefer the soonest upcoming deadline (due_ms > now_ms) for the featured top card so overdue
	// items appear with their red `late` pill in the list below.
	let featured_idx = open_deadlines
		.iter()
		.position(|d| d.due_ms.is_some_and(|ms| ms > now_ms))
		.unwrap_or(0);

	let feat_dl = open_deadlines[featured_idx];
	let feat_prog = deadline_progress.get(feat_dl.id.as_ref()).copied();
	let featured = build_featured_deadline(feat_dl, color_of(&feat_dl.space_id), feat_prog, now_ms);

	let later: Vec<LaterDeadline> = open_deadlines
		.iter()
		.enumerate()
		.filter(|(idx, _)| *idx != featured_idx)
		.map(|(_, dl)| {
			let late = dl.due_ms.is_some_and(|ms| ms <= now_ms);
			LaterDeadline {
				id: dl.id.clone(),
				space_id: dl.space_id.clone(),
				color_index: color_of(&dl.space_id),
				title: dl.name.clone(),
				date_label: compact_deadline_date(dl, now_ms).into(),
				late,
			}
		})
		.collect();

	(Some(featured), later)
}

fn build_featured_deadline(
	dl: &Deadline,
	color_index: usize,
	prog: Option<&DeadlineProgress>,
	now_ms: i64,
) -> FeaturedDeadline {
	let late = dl.due_ms.is_some_and(|ms| ms <= now_ms);
	let (count_num, count_unit) = match dl.due_ms {
		Some(due) => {
			let detail = time_left::long(due, now_ms);
			let trimmed = detail.strip_prefix("in ").unwrap_or(&detail);
			match trimmed.split_once(' ') {
				Some((num, unit)) => (SharedString::from(num.to_owned()), SharedString::from(unit.to_owned())),
				None => (SharedString::from(trimmed.to_owned()), SharedString::default()),
			}
		}
		None => (SharedString::from("soon"), SharedString::default()),
	};
	let day_label: SharedString = match dl.due_ms {
		Some(due) => {
			let days = calendar_days(now_ms, due);
			if days == 0 {
				"Today".into()
			} else if days == 1 {
				"Tomorrow".into()
			} else if (2..=6).contains(&days) {
				weekday(due).into()
			} else {
				month_day(&dl.date).into()
			}
		}
		None => month_day(&dl.date).into(),
	};
	let statuses = prog.map(DeadlineProgress::statuses).unwrap_or_default();
	let ready_label = prog.and_then(|p| match (p.problems, p.ready) {
		(Some(prob), _) if prob.total > 0 => Some(format!("{} of {} done", prob.done, prob.total).into()),
		(_, Some(ready)) => Some(format!("{}% ready", (ready * 100.).round()).into()),
		_ => None,
	});
	let relative_due: SharedString = match dl.due_ms {
		Some(due) => time_left::long(due, now_ms).into(),
		None => month_day(&dl.date).into(),
	};
	FeaturedDeadline {
		id: dl.id.clone(),
		space_id: dl.space_id.clone(),
		color_index,
		title: dl.name.clone(),
		count_num,
		count_unit,
		day_label,
		statuses,
		ready_label,
		relative_due,
		homework: has_problems(&dl.kind),
		late,
	}
}

/// Compact badge for the right switcher's `Deadlines` tab when a deadline is overdue or due within
/// 7 days (`"today"`, `"3d"`, `"late"`), or `None` when none are urgent.
pub(crate) fn urgent_deadline_badge(open_deadlines: &[&Deadline], now_ms: i64) -> Option<SharedString> {
	let mut soonest_upcoming: Option<i64> = None;
	let mut has_late = false;
	for dl in open_deadlines {
		let Some(due) = dl.due_ms else { continue };
		let days = calendar_days(now_ms, due);
		if days < 0 {
			has_late = true;
		} else if days <= 7 {
			soonest_upcoming = Some(soonest_upcoming.map_or(days, |best| best.min(days)));
		}
	}
	if let Some(days) = soonest_upcoming {
		return Some(if days == 0 { "today".into() } else { format!("{days}d").into() });
	}
	has_late.then(|| SharedString::from("late"))
}

/// Merges the saved sessions and progress lesson rows of one space (`None` is the chats with no
/// space, which Home lists) for a left `Chats` rail, sorted newest-first, live-filtered by
/// `filter`, and capped to `limit` when not filtering.
pub(crate) fn left_chats(
	sessions: &[LessonSummary],
	progress_lessons: &[&LessonRow],
	space_id: Option<&str>,
	filter: &str,
	limit: Option<usize>,
) -> (Vec<LeftChatRow>, usize) {
	let needle = filter.trim().to_lowercase();
	let by_chat: HashMap<&str, &LessonRow> = progress_lessons.iter().map(|row| (row.chat_id.as_ref(), *row)).collect();
	let mut all: Vec<(SharedString, LeftChatRow)> = Vec::new();
	let mut seen: HashSet<&str> = HashSet::new();

	let steps_of = |row: Option<&&LessonRow>| -> (u32, u32) {
		row.filter(|r| r.unfinished)
			.and_then(|r| r.blocks())
			.map_or((0, 0), |b| (b.done, b.total))
	};

	for item in sessions {
		if item.space_id.as_deref() != space_id {
			continue;
		}
		seen.insert(item.id.as_ref());
		let matched = by_chat.get(item.id.as_ref());
		let title = matched.map_or_else(|| item.title.clone(), |r| r.title.clone());
		if !needle.is_empty() && !title.to_lowercase().contains(&needle) {
			continue;
		}
		let (steps_done, steps_total) = steps_of(matched);
		all.push((item.updated_at.clone(), LeftChatRow { id: item.id.clone(), title, steps_done, steps_total }));
	}
	for row in progress_lessons {
		if seen.contains(row.chat_id.as_ref()) {
			continue;
		}
		if !needle.is_empty() && !row.title.to_lowercase().contains(&needle) {
			continue;
		}
		let (steps_done, steps_total) = steps_of(Some(row));
		all.push((SharedString::from(row.updated_at.clone()), LeftChatRow { id: row.chat_id.clone(), title: row.title.clone(), steps_done, steps_total }));
	}
	all.sort_by(|a, b| b.0.cmp(&a.0));
	let mut rows: Vec<LeftChatRow> = all.into_iter().map(|(_, r)| r).collect();
	let total = rows.len();
	if needle.is_empty()
		&& let Some(cap) = limit
	{
		rows.truncate(cap);
	}
	(rows, total)
}

/// Compact right-aligned date for later deadlines: `"Wed 9"` within a week or late, `"Dec 15"` further out.
fn compact_deadline_date(dl: &Deadline, now_ms: i64) -> String {
	let Some(due) = dl.due_ms else {
		return month_day(&dl.date);
	};
	let days = calendar_days(now_ms, due);
	if (-6..=6).contains(&days) {
		let local = gs_base::time::local(due);
		let wd = &weekday(due)[..3];
		format!("{wd} {}", local.day())
	} else {
		month_day(&dl.date)
	}
}

/// Groups a space's files via `gs_core::spaces::file_groups` into collapsible groups + root
/// ungrouped files, filtering live when `filter` is non-empty.
pub(crate) fn space_file_groups(files: &[SpaceFile], filter: &str, new_ids: &HashSet<&str>) -> LeftFilesView {
	if files.is_empty() {
		return LeftFilesView::default();
	}
	let needle = filter.trim().to_lowercase();
	let raw: Vec<Json> = files.iter().map(|f| f.raw.clone()).collect();
	let grouped = file_groups(&raw);
	let mut groups = Vec::new();
	let mut root_files = Vec::new();

	for g in grouped {
		let group_matches = !needle.is_empty() && g.label.to_lowercase().contains(&needle);
		let mut rows = Vec::new();
		for item in &g.items {
			for f in &item.files {
				let id = f["id"].str_or_empty();
				let name = f["name"].str_or_empty();
				if name.is_empty() {
					continue;
				}
				if !needle.is_empty() && !group_matches && !name.to_lowercase().contains(&needle) {
					continue;
				}
				rows.push(LeftFileRow {
					id: SharedString::from(id.to_owned()),
					name: SharedString::from(name.to_owned()),
					is_new: new_ids.contains(id),
				});
			}
		}
		if rows.is_empty() {
			continue;
		}
		if g.key == "other" {
			root_files.extend(rows);
		} else {
			groups.push(LeftFileGroup {
				key: SharedString::from(g.key),
				label: SharedString::from(g.label),
				files: rows,
			});
		}
	}

	LeftFilesView { groups, root_files }
}

#[cfg(test)]
mod tests {
	use gs_base::time::{DAY_MS, parse_date};
	use gs_json::json;

	use super::*;
	use crate::records::files::parse_space_file;
	use crate::records::progress::{MadeMock, MadeSheet, WorkItem};
	use crate::records::space_study::{Answered, Note, NotePage};

	fn space_ref(id: &str, name: &str, color_index: usize) -> SpaceRef {
		SpaceRef { id: id.into(), name: name.into(), color_index }
	}

	fn sample_deadline(id: &str, space_id: &str, name: &str, due_iso: &str) -> Deadline {
		Deadline {
			id: id.into(),
			space_id: space_id.into(),
			space_name: "Probability".into(),
			name: name.into(),
			kind: "exam".into(),
			date: due_iso[..10].to_owned(),
			time: None,
			due_ms: parse_date(due_iso),
			done_at: None,
		}
	}

	#[test]
	fn teacher_headline_prefers_note_then_weak_topic_then_deadline_then_fallback() {
		let dl = sample_deadline("dl_1", "spc_1", "Midterm 2", "2026-12-08T12:00");
		let mut prog = SpaceProgress {
			note: Some(Note { text: "Bayes' rule still slips.".into(), at: None }),
			..SpaceProgress::default()
		};
		assert_eq!(teacher_headline(&prog, &[&dl]).as_ref(), "Bayes' rule still slips.");

		prog.note = None;
		prog.work_on_next.push(WorkItem {
			topic_id: "t1".into(),
			name: "Bayes' rule".into(),
			status: TopicStatus::Weak,
			rate: Some(0.3),
			right: 1,
			hinted: 0,
			answered: 3,
		});
		assert_eq!(teacher_headline(&prog, &[&dl]).as_ref(), "Focus on Bayes' rule ahead of Midterm 2.");
		assert_eq!(teacher_headline(&prog, &[]).as_ref(), "Start with Bayes' rule.");

		prog.work_on_next.clear();
		assert_eq!(teacher_headline(&prog, &[&dl]).as_ref(), "Midterm 2 is coming up next.");
		assert_eq!(teacher_headline(&prog, &[]).as_ref(), "What do you want to work on?");
	}

	#[test]
	fn earlier_rows_excludes_featured_continue_caps_at_three_and_keeps_total_count() {
		let now = parse_date("2026-12-05T15:00:00.000Z").unwrap();
		let spaces = vec![space_ref("spc_1", "Probability", 2)];
		let sessions = vec![
			LessonSummary { id: "c_hero".into(), title: "Bayes' rule".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T14:00:00.000Z".into() },
			LessonSummary { id: "c_ps4".into(), title: "Problem set 4".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T12:00:00.000Z".into() },
			LessonSummary { id: "c_rec".into(), title: "Recursion trees".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-04T12:00:00.000Z".into() },
			LessonSummary { id: "c_talk".into(), title: "Why does P(A|B) differ?".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-03T12:00:00.000Z".into() },
			LessonSummary { id: "c_old".into(), title: "Counting".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-01T12:00:00.000Z".into() },
		];
		let row_ps4 = LessonRow {
			chat_id: "c_ps4".into(),
			title: "Problem set 4".into(),
			kind: "homework".into(),
			updated_at: "2026-12-05T12:00:00.000Z".into(),
			unfinished: true,
			step: None,
			problems: Some(Count { done: 1, total: 4 }),
			stop_next: None,
			in_topic: None,
			answers: Vec::new(),
			deadline_id: None,
		};
		let row_rec = LessonRow {
			chat_id: "c_rec".into(),
			title: "Recursion trees".into(),
			kind: "study".into(),
			updated_at: "2026-12-04T12:00:00.000Z".into(),
			unfinished: false,
			step: None,
			problems: None,
			stop_next: None,
			in_topic: None,
			answers: vec![Answered { at: None, outcome: Outcome::Right, question: "q1".into() }],
			deadline_id: None,
		};
		let (capped, total) = earlier_rows(&sessions, &[&row_ps4, &row_rec], &spaces, Some("spc_1"), Some("c_hero"), Some(SPACE_EARLIER_LIMIT), now);
		assert_eq!(total, 4);
		assert_eq!(capped.len(), 3);
		assert_eq!(capped[0].kind, EarlierKind::InProgress { done: 1, total: 4 });
		assert!(matches!(capped[1].kind, EarlierKind::Finished { ref answers, .. } if answers == &[Outcome::Right]));
		assert!(matches!(capped[2].kind, EarlierKind::Finished { ref answers, .. } if answers.is_empty()));

		let (expanded, total_all) = earlier_rows(&sessions, &[&row_ps4, &row_rec], &spaces, Some("spc_1"), Some("c_hero"), None, now);
		assert_eq!((expanded.len(), total_all), (4, 4));
	}

	#[test]
	fn made_rows_formats_sheets_mocks_and_obsidian_vs_notes() {
		let spaces = vec![space_ref("spc_1", "Probability", 2), space_ref("spc_2", "Spanish", 5)];
		let p1 = SpaceProgress {
			made_sheets: vec![MadeSheet { deadline_id: "dl_mid".into(), title: "Midterm 2 cheat sheet".into(), pages: 2, running: false }],
			made_mocks: vec![MadeMock { id: "m1".into(), deadline_id: Some("dl_mid".into()), n: 1, title: "Midterm 2 mock 1".into(), solved: 6, total: 8, state: MockState::Graded }],
			notes: vec![NotePage { name: "Bayes' rule".into(), path: Some("Prob/Bayes.md".into()) }],
			notes_is_obsidian: true,
			..SpaceProgress::default()
		};
		let p2 = SpaceProgress {
			notes: vec![NotePage { name: "Preterite verbs notes".into(), path: None }],
			notes_is_obsidian: false,
			..SpaceProgress::default()
		};
		let mut map = HashMap::new();
		map.insert(SharedString::from("spc_1"), &p1);
		map.insert(SharedString::from("spc_2"), &p2);

		let all = made_rows(&spaces, &map, None);
		assert_eq!(all.len(), 4);
		assert_eq!((all[0].title.as_ref(), all[0].meta.as_ref()), ("Midterm 2 cheat sheet", "2 pages"));
		assert_eq!((all[1].title.as_ref(), all[1].meta.as_ref()), ("Midterm 2 mock 1", "6 of 8 right"));
		assert_eq!((all[2].title.as_ref(), all[2].meta.as_ref()), ("Bayes' rule notes", "Obsidian"));
		assert_eq!((all[3].title.as_ref(), all[3].meta.as_ref()), ("Preterite verbs notes", "Notes"));
	}

	#[test]
	fn space_file_groups_groups_and_filters_live() {
		let files = vec![
			parse_space_file(&json!({ "id": "f1", "name": "Lecture 1 - Bayes Rule.pdf", "kind": "study", "origin": "copied", "path": "Lecture 1 - Bayes Rule.pdf" })),
			parse_space_file(&json!({ "id": "f2", "name": "Lecture 2 - Conditional Independence.md", "kind": "study", "origin": "copied", "path": "Lecture 2 - Conditional Independence.md" })),
			parse_space_file(&json!({ "id": "f3", "name": "Syllabus.pdf", "kind": "info", "origin": "copied", "path": "Syllabus.pdf" })),
		];
		let new_ids: HashSet<&str> = ["f2"].into_iter().collect();
		let full = space_file_groups(&files, "", &new_ids);
		assert_eq!(full.groups.len(), 1);
		assert_eq!(full.groups[0].files.len(), 2);
		assert!(full.groups[0].files[1].is_new);
		assert_eq!(full.root_files.len(), 1);
		assert_eq!(full.root_files[0].name.as_ref(), "Syllabus.pdf");

		let filtered = space_file_groups(&files, "bayes", &new_ids);
		assert_eq!(filtered.groups.len(), 1);
		assert_eq!(filtered.groups[0].files.len(), 1);
		assert_eq!(filtered.groups[0].files[0].id.as_ref(), "f1");
		assert!(filtered.root_files.is_empty());
	}

	#[test]
	fn right_deadlines_features_soonest_upcoming_and_marks_overdue_later() {
		let now = parse_date("2026-12-05T12:00:00.000Z").unwrap();
		let spaces = vec![space_ref("spc_1", "Probability", 2)];
		let late_dl = sample_deadline("dl_hw", "spc_1", "Homework 5", "2026-12-04T23:59");
		let next_dl = sample_deadline("dl_mid", "spc_1", "Midterm 2", "2026-12-08T12:00");
		let far_dl = sample_deadline("dl_fin", "spc_1", "Final project", "2026-12-15T23:59");
		let (feat, later) = right_deadlines(&[&late_dl, &next_dl, &far_dl], &spaces, &HashMap::new(), now);
		let feat = feat.expect("featured deadline");
		assert_eq!(feat.id.as_ref(), "dl_mid");
		assert!(!feat.late);
		assert!(now + 2 * DAY_MS < next_dl.due_ms.unwrap());
		assert_eq!(later.len(), 2);
		assert_eq!((later[0].id.as_ref(), later[0].late), ("dl_hw", true));
		assert_eq!((later[1].id.as_ref(), later[1].late), ("dl_fin", false));

		assert_eq!(urgent_deadline_badge(&[&late_dl, &next_dl, &far_dl], now).as_deref(), Some("3d"));
		assert_eq!(urgent_deadline_badge(&[&far_dl], now), None);
		assert_eq!(urgent_deadline_badge(&[&late_dl], now).as_deref(), Some("late"));
		assert_eq!(urgent_deadline_badge(&[], now), None);
	}

	#[test]
	fn left_chats_filters_live_and_reports_active_plan_steps() {
		let sessions = vec![
			LessonSummary { id: "c1".into(), title: "Bayes rule".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T14:00:00Z".into() },
			LessonSummary { id: "c2".into(), title: "Other space".into(), space_id: Some("spc_2".into()), updated_at: "2026-12-05T13:00:00Z".into() },
			LessonSummary { id: "c3".into(), title: "Counting".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T12:00:00Z".into() },
		];
		let active = LessonRow {
			chat_id: "c1".into(),
			title: "Bayes rule".into(),
			kind: "study".into(),
			updated_at: "2026-12-05T14:00:00Z".into(),
			unfinished: true,
			step: Some(Count { done: 2, total: 5 }),
			problems: None,
			stop_next: None,
			in_topic: None,
			answers: Vec::new(),
			deadline_id: None,
		};
		let (all, total) = left_chats(&sessions, &[&active], Some("spc_1"), "", Some(1));
		assert_eq!((all.len(), total), (1, 2));
		assert_eq!((all[0].id.as_ref(), all[0].steps_done, all[0].steps_total), ("c1", 2, 5));

		let (filtered, f_total) = left_chats(&sessions, &[&active], Some("spc_1"), "count", Some(1));
		assert_eq!((filtered.len(), f_total), (1, 1));
		assert_eq!(filtered[0].id.as_ref(), "c3");
	}

	#[test]
	fn a_chat_is_listed_once_in_its_spaces_rail_and_never_in_homes_rail() {
		let chat = |id: &str, title: &str, space: Option<&str>, at: &str| LessonSummary {
			id: id.into(),
			title: title.into(),
			space_id: space.map(Into::into),
			updated_at: at.into(),
		};
		let sessions = vec![
			chat("c_space", "Bayes rule", Some("spc_1"), "2026-12-05T14:00:00Z"),
			chat("c_loose", "Study habits", None, "2026-12-05T13:00:00Z"),
			chat("c_closed", "Old course", Some("spc_closed"), "2026-12-05T12:00:00Z"),
		];
		let ids = |rows: &[LeftChatRow]| rows.iter().map(|row| row.id.to_string()).collect::<Vec<_>>();

		let (home, home_total) = left_chats(&sessions, &[], None, "", None);
		assert_eq!((ids(&home), home_total), (vec!["c_loose".to_owned()], 1));
		let (space, _) = left_chats(&sessions, &[], Some("spc_1"), "", None);
		assert_eq!(ids(&space), vec!["c_space".to_owned()]);

		let (found, _) = left_chats(&sessions, &[], None, "bayes", None);
		assert!(found.is_empty(), "Home's filter searches only its own chats");
		let (found, _) = left_chats(&sessions, &[], None, "habits", None);
		assert_eq!(ids(&found), vec!["c_loose".to_owned()]);
	}
}
