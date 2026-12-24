//! Pure view derivations shared by a space's page and its chats: what the lesson tile goes on
//! with, the right column's deadlines, the Made list (the teacher's files, mocks, Obsidian or
//! Notes), and the files grouped and found.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_base::text::searched;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::file_groups::file_groups;
use gs_core::spaces::new_files::is_recent;
use gs_core::study::homework::has_problems;
use gs_core::study::progress::TopicStatus;
use gs_json::Json;

use super::dates::{month_day, weekday};
use super::progress::due_passed;
use super::search::LessonSummary;
use super::time_left::{self, calendar_days};
use crate::records::spaces::SpaceRef;
use crate::records::deadlines::Deadline;
use crate::records::files::{FileOrigin, SpaceFile};
use crate::records::progress::{Count, DeadlineProgress, LessonRow, SpaceProgress};

/// How many chats the sidebar's Chats list shows before its "Show all N" row unfolds the rest.
pub(crate) const SPACE_LEFT_CHATS_LIMIT: usize = 5;

/// What pressing the hero `Continue` button opens or starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContinueTarget {
	Lesson { chat_id: SharedString },
	Deadline { space_id: SharedString, deadline_id: SharedString, homework: bool },
	Topic { space_id: SharedString, topic_id: String },
	PathTopic { space_id: SharedString, topic_id: String },
}

/// What a space's lesson tile goes on with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContinueHero {
	pub(crate) button_label: &'static str,
	pub(crate) title: SharedString,
	pub(crate) space_color: usize,
	pub(crate) show_space_square: bool,
	pub(crate) blocks: Option<Count>,
	pub(crate) target: ContinueTarget,
}

/// What clicking a row in the right-column `Made` list opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MadeKind {
	File { file_id: SharedString },
	Mock { space_id: SharedString, mock_id: SharedString },
	Note { space_id: SharedString, path: Option<SharedString>, obsidian: bool },
}

/// One row in the right-column `Made` list (the teacher's files, mocks, Obsidian/Notes).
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
	/// The unfinished chat its Study key goes on with; without one the key starts a new lesson.
	pub(crate) continues: Option<SharedString>,
}

/// One chat row in a space's left `Chats` rail.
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
	/// Its path inside the linked folder, for a file that lives there.
	pub(crate) path: SharedString,
	pub(crate) linked: bool,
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

/// Picks the featured Continue row for one Space. A deadline whose moment passed is offered only
/// when it is homework and nothing is still to come: the teacher starts no lesson for the others.
pub(crate) fn space_continue_hero(
	space: &SpaceRef,
	progress: &SpaceProgress,
	open_deadlines: &[&Deadline],
	now_ms: i64,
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
	let mut open = open_deadlines.iter().copied();
	let to_come = open.clone().find(|dl| !due_passed(dl.due_ms, now_ms));
	if let Some(dl) = to_come.or_else(|| open.find(|dl| has_problems(&dl.kind))) {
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

/// Builds unified `Made` entries (the teacher's files newest first, mocks, Obsidian/Notes) for
/// each of `spaces`.
pub(crate) fn made_rows(spaces: &[SpaceRef], progress_by_space: &HashMap<SharedString, &SpaceProgress>) -> Vec<MadeItem> {
	let mut items = Vec::new();
	for space in spaces {
		let Some(prog) = progress_by_space.get(&space.id) else { continue };
		let mut written: Vec<&SpaceFile> = prog.space_files.iter().filter(|f| f.written).collect();
		written.sort_by(|a, b| b.added_at.cmp(&a.added_at));
		for file in written {
			items.push(MadeItem {
				id: format!("file:{}:{}", space.id, file.id).into(),
				title: file.name.clone(),
				meta: SharedString::default(),
				kind: MadeKind::File { file_id: file.id.clone() },
			});
		}
		for mock in &prog.made_mocks {
			let meta: SharedString = match mock.state {
				MockState::Graded => format!("{} of {} right", mock.solved, mock.total).into(),
				MockState::Running | MockState::Paused => "In progress".into(),
				MockState::Grading if mock.failed => "Couldn't grade".into(),
				MockState::Writing if mock.failed => "Couldn't write".into(),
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
		// The row's name already ends in "notes", so only a page in Obsidian says more.
		let notes_word = if prog.notes_is_obsidian { "Obsidian" } else { "" };
		for note in &prog.notes {
			let title: SharedString = if note.name.to_lowercase().ends_with("notes") {
				note.name.clone()
			} else {
				format!("{} notes", note.name).into()
			};
			items.push(MadeItem {
				// Two notes in two folders may have one name, and rows that share an id share their presses.
				id: format!("note:{}:{}", space.id, note.path.as_ref().unwrap_or(&note.name)).into(),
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
	// Overdue items appear with their red `late` pill in the list below the featured one.
	let Some(featured_idx) = time_left::nearest_at(open_deadlines, now_ms) else {
		return (None, Vec::new());
	};
	let color_of = |space_id: &str| spaces.iter().find(|s| s.id.as_ref() == space_id).map_or(0, |s| s.color_index);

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
	let late = due_passed(dl.due_ms, now_ms);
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
	let homework = has_problems(&dl.kind);
	let continues = prog.and_then(|p| if homework { p.continue_homework.clone() } else { p.continue_study_chat_id.clone() });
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
		homework,
		late,
		continues,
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
		if due_passed(dl.due_ms, now_ms) {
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

/// The typed `filter` as `holds` looks for it.
fn needle_of(filter: &str) -> String {
	searched(filter.trim())
}

/// Whether `name` holds `needle`, in any case and however the name keeps its accents and quotes.
fn holds(name: &str, needle: &str) -> bool {
	searched(name).contains(needle)
}

/// Merges the saved sessions and progress lesson rows of one space for a left `Chats` rail, sorted
/// newest-first, live-filtered by `filter`, and capped to `limit` when not filtering.
pub(crate) fn left_chats(
	sessions: &[LessonSummary],
	progress_lessons: &[&LessonRow],
	space_id: &str,
	filter: &str,
	limit: Option<usize>,
) -> (Vec<LeftChatRow>, usize) {
	let needle = needle_of(filter);
	let by_chat: HashMap<&str, &LessonRow> = progress_lessons.iter().map(|row| (row.chat_id.as_ref(), *row)).collect();
	let mut all: Vec<(SharedString, LeftChatRow)> = Vec::new();
	let mut seen: HashSet<&str> = HashSet::new();

	let steps_of = |row: Option<&&LessonRow>| -> (u32, u32) {
		row.filter(|r| r.unfinished)
			.and_then(|r| r.blocks())
			.map_or((0, 0), |b| (b.done, b.total))
	};

	for item in sessions {
		if item.space_id.as_deref() != Some(space_id) {
			continue;
		}
		seen.insert(item.id.as_ref());
		let matched = by_chat.get(item.id.as_ref());
		let title = matched.map_or_else(|| item.title.clone(), |r| r.title.clone());
		if !needle.is_empty() && !holds(&title, &needle) {
			continue;
		}
		let (steps_done, steps_total) = steps_of(matched);
		all.push((item.updated_at.clone(), LeftChatRow { id: item.id.clone(), title, steps_done, steps_total }));
	}
	for row in progress_lessons {
		if seen.contains(row.chat_id.as_ref()) {
			continue;
		}
		if !needle.is_empty() && !holds(&row.title, &needle) {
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

/// True when a file arrived via a later linked-folder scan in the last few days.
pub(crate) fn is_new_folder_file(file: &SpaceFile, now_ms: i64) -> bool {
	file.found_by_scan && is_recent(Some(&file.added_at), now_ms)
}

/// Groups a space's files via `gs_core::spaces::file_groups` into collapsible groups + root
/// ungrouped files, filtering live when `filter` is non-empty. The teacher's files are under Made
/// instead.
pub(crate) fn space_file_groups(files: &[SpaceFile], filter: &str, new_ids: &HashSet<&str>) -> LeftFilesView {
	let needle = needle_of(filter);
	let raw: Vec<Json> = files.iter().filter(|f| !f.written).map(|f| f.raw.clone()).collect();
	if raw.is_empty() {
		return LeftFilesView::default();
	}
	let by_id: HashMap<&str, &SpaceFile> = files.iter().map(|file| (file.id.as_ref(), file)).collect();
	let grouped = file_groups(&raw);
	let mut groups = Vec::new();
	let mut root_files = Vec::new();

	for g in grouped {
		let group_matches = !needle.is_empty() && holds(&g.label, &needle);
		let mut rows = Vec::new();
		for item in &g.items {
			for f in &item.files {
				let id = f["id"].str_or_empty();
				let name = f["name"].str_or_empty();
				if name.is_empty() {
					continue;
				}
				if !needle.is_empty() && !group_matches && !holds(name, &needle) {
					continue;
				}
				rows.push(LeftFileRow {
					id: SharedString::from(id.to_owned()),
					name: SharedString::from(name.to_owned()),
					path: by_id.get(id).map(|file| file.path.clone()).unwrap_or_default(),
					linked: by_id.get(id).is_some_and(|file| file.origin == FileOrigin::Linked),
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
	use crate::records::progress::{MadeMock, WorkItem};
	use crate::records::space_study::NotePage;

	fn space_ref(id: &str, name: &str, color_index: usize) -> SpaceRef {
		SpaceRef { id: id.into(), name: name.into(), color_index, unnamed: false }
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
	fn made_rows_list_the_teachers_files_newest_first_then_mocks_and_obsidian_vs_notes() {
		let spaces = vec![space_ref("spc_1", "Probability", 2), space_ref("spc_2", "Spanish", 5)];
		let file = |id: &str, name: &str, added: &str, written: bool| {
			parse_space_file(&json!({ "id": id, "name": name, "kind": "info", "origin": "copied", "path": name, "addedAt": added, "written": written }))
		};
		let p1 = SpaceProgress {
			space_files: vec![
				file("f_old", "Midterm 2 cheat sheet.pdf", "2026-11-01T10:00:00.000Z", true),
				file("f_syl", "Syllabus.pdf", "2026-11-02T10:00:00.000Z", false),
				file("f_new", "Bayes summary.pdf", "2026-12-01T10:00:00.000Z", true),
			],
			made_mocks: vec![MadeMock { id: "m1".into(), deadline_id: Some("dl_mid".into()), n: 1, title: "Midterm 2 mock 1".into(), solved: 6, total: 8, state: MockState::Graded, failed: false }],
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

		let all = made_rows(&spaces, &map);
		let rows: Vec<(&str, &str)> = all.iter().map(|item| (item.title.as_ref(), item.meta.as_ref())).collect();
		assert_eq!(
			rows,
			[
				("Bayes summary.pdf", ""),
				("Midterm 2 cheat sheet.pdf", ""),
				("Midterm 2 mock 1", "6 of 8 right"),
				("Bayes' rule notes", "Obsidian"),
				("Preterite verbs notes", "")
			]
		);
		assert_eq!(all[0].kind, MadeKind::File { file_id: "f_new".into() });
		// The teacher's files are listed under Made only, never again under Files.
		let listed = space_file_groups(&p1.space_files, "", &HashSet::new());
		let names: Vec<&str> = listed.groups.iter().flat_map(|g| &g.files).chain(&listed.root_files).map(|f| f.name.as_ref()).collect();
		assert_eq!(names, ["Syllabus.pdf"]);
	}

	#[test]
	fn two_notes_of_one_name_in_two_folders_are_two_rows() {
		let note = |path: &str| NotePage { name: "Trees".into(), path: Some(path.to_owned().into()) };
		let progress = SpaceProgress { notes: vec![note("/vault/Trees.md"), note("/vault/Biology/Trees.md")], ..SpaceProgress::default() };
		let rows = made_rows(&[space_ref("spc_1", "Probability", 2)], &HashMap::from([(SharedString::from("spc_1"), &progress)]));
		assert_eq!(rows.len(), 2);
		assert_ne!(rows[0].id, rows[1].id, "a press on one row would act on the other");
	}

	#[test]
	fn a_mock_the_teacher_could_not_write_or_grade_says_so() {
		let mock = |id: &str, state: &str| json!({ "id": id, "n": 1, "state": state, "working": false, "error": "Usage limit reached", "format": { "questions": 5 } });
		let made_mocks = MadeMock::from_summaries(&[mock("m1", "writing"), mock("m2", "grading")], &HashMap::new(), "Probability");
		let progress = SpaceProgress { made_mocks, ..SpaceProgress::default() };
		let rows = made_rows(&[space_ref("spc_1", "Probability", 2)], &HashMap::from([(SharedString::from("spc_1"), &progress)]));
		let words: Vec<&str> = rows.iter().map(|row| row.meta.as_ref()).collect();
		assert_eq!(words, ["Couldn't write", "Couldn't grade"]);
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
	fn names_with_separate_accents_are_found_by_the_typed_word() {
		let file = |id: &str, name: &str| parse_space_file(&json!({ "id": id, "name": name, "kind": "study", "origin": "copied", "path": name }));
		let files = [file("f1", "Re\u{301}sume\u{301}.pdf"), file("f2", "Notes.pdf")];
		for typed in ["r\u{e9}sum\u{e9}", "re\u{301}sume\u{301}"] {
			let found = space_file_groups(&files, typed, &HashSet::new());
			let names: Vec<&str> = found.groups.iter().flat_map(|g| &g.files).chain(&found.root_files).map(|f| f.name.as_ref()).collect();
			assert_eq!(names, ["Re\u{301}sume\u{301}.pdf"], "the name is drawn as it is stored");
		}
		let chat = LessonSummary { id: "c1".into(), title: "Re\u{301}visions".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T14:00:00Z".into(), folder: None };
		assert_eq!(left_chats(&[chat], &[], "spc_1", "r\u{e9}vis", None).1, 1);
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
	fn the_badge_calls_a_deadline_late_from_its_moment_not_from_the_next_day() {
		let now = parse_date("2026-12-05T14:00").unwrap();
		let passed = sample_deadline("dl_quiz", "spc_1", "Quiz 3", "2026-12-05T09:00");
		let tonight = sample_deadline("dl_hw", "spc_1", "Homework 5", "2026-12-05T18:00");
		let ahead = sample_deadline("dl_mid", "spc_1", "Midterm 2", "2026-12-08T12:00");
		assert_eq!(urgent_deadline_badge(&[&passed, &ahead], now).as_deref(), Some("3d"));
		assert_eq!(urgent_deadline_badge(&[&passed], now).as_deref(), Some("late"));
		assert_eq!(urgent_deadline_badge(&[&passed, &tonight], now).as_deref(), Some("today"));
	}

	#[test]
	fn the_lesson_tile_never_offers_a_passed_deadline_the_teacher_would_refuse() {
		let now = parse_date("2026-12-05T14:00").unwrap();
		let space = space_ref("spc_1", "Probability", 2);
		let quiz = sample_deadline("dl_quiz", "spc_1", "Quiz 3", "2026-12-04T09:00");
		let homework = Deadline { kind: "homework".into(), ..sample_deadline("dl_hw", "spc_1", "Homework 5", "2026-12-04T23:59") };
		let exam = sample_deadline("dl_mid", "spc_1", "Midterm 2", "2026-12-08T12:00");
		let progress = SpaceProgress {
			work_on_next: vec![WorkItem { topic_id: "t1".into(), name: "Bayes' rule".into(), status: TopicStatus::Weak, rate: Some(0.25), right: 1, hinted: 0, answered: 4 }],
			..SpaceProgress::default()
		};
		let title = |open: &[&Deadline]| space_continue_hero(&space, &progress, open, now).map(|hero| hero.title);
		assert_eq!(title(&[&quiz, &homework, &exam]).as_deref(), Some("Midterm 2"));
		assert_eq!(title(&[&quiz, &homework]).as_deref(), Some("Homework 5"), "passed homework is still worked on");
		assert_eq!(title(&[&quiz]).as_deref(), Some("Bayes' rule"));
	}

	#[test]
	fn left_chats_filters_live_and_reports_active_plan_steps() {
		let sessions = vec![
			LessonSummary { id: "c1".into(), title: "Bayes rule".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T14:00:00Z".into(), folder: None },
			LessonSummary { id: "c2".into(), title: "Other space".into(), space_id: Some("spc_2".into()), updated_at: "2026-12-05T13:00:00Z".into(), folder: None },
			LessonSummary { id: "c3".into(), title: "Counting".into(), space_id: Some("spc_1".into()), updated_at: "2026-12-05T12:00:00Z".into(), folder: None },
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
		let (all, total) = left_chats(&sessions, &[&active], "spc_1", "", Some(1));
		assert_eq!((all.len(), total), (1, 2));
		assert_eq!((all[0].id.as_ref(), all[0].steps_done, all[0].steps_total), ("c1", 2, 5));

		let (filtered, f_total) = left_chats(&sessions, &[&active], "spc_1", "count", Some(1));
		assert_eq!((filtered.len(), f_total), (1, 1));
		assert_eq!(filtered[0].id.as_ref(), "c3");
	}

	#[test]
	fn a_chat_is_listed_only_in_its_own_spaces_rail() {
		let chat = |id: &str, title: &str, space: Option<&str>, at: &str| LessonSummary {
			id: id.into(),
			title: title.into(),
			space_id: space.map(Into::into),
			updated_at: at.into(),
			folder: None,
		};
		let sessions = vec![
			chat("c_space", "Bayes rule", Some("spc_1"), "2026-12-05T14:00:00Z"),
			chat("c_loose", "Study habits", None, "2026-12-05T13:00:00Z"),
			chat("c_closed", "Old course", Some("spc_closed"), "2026-12-05T12:00:00Z"),
		];
		let ids = |rows: &[LeftChatRow]| rows.iter().map(|row| row.id.to_string()).collect::<Vec<_>>();

		let (space, total) = left_chats(&sessions, &[], "spc_1", "", None);
		assert_eq!((ids(&space), total), (vec!["c_space".to_owned()], 1));

		let (found, _) = left_chats(&sessions, &[], "spc_1", "habits", None);
		assert!(found.is_empty(), "a space's filter searches only its own chats");
		let (found, _) = left_chats(&sessions, &[], "spc_1", "bayes", None);
		assert_eq!(ids(&found), vec!["c_space".to_owned()]);
	}
}
