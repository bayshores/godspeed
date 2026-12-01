//! The parts of a space's Progress page, each worked out from the space's progress and the
//! deadlines: the Now object, the lessons in their groups and the side column's sections.

use gpui_kit::SharedString;
use gs_base::time::HOUR_MS;

use super::home::meter_of;
use super::progress::{Bar, Confidence, ContinueData, ContinueRow, DeadlineNow, Detail, Facts, Group, Kept, Lessons, Marks, Needed, Now, PathMark, PathNow, PathSide, Row, TeacherNote, Tone};
use crate::derive::home::next_card;
use crate::derive::next::{continue_key_label, left_when};
use crate::derive::progress::{Cell, day_groups, day_word, deadline_after, fact_cells, has_calibration, is_overconfident, join_and, lesson_tip, level_words, most_needed, note_when, path_view, shown_deadline, shown_rows, split_lessons, takeaway, upcoming};
use crate::derive::spaces::{status_segments, status_word};
use crate::derive::time_left;
use crate::records::deadlines::Deadline;
use crate::records::progress::{LessonRow, SpaceProgress};
use crate::records::space_study::Path;
use crate::view_state::progress_fold_key;

/// Rows a day group shows before "Show all".
const GROUP_ROWS: usize = 8;
/// Older unfinished rows shown in Continue before "Show all" (1 hero + 3 older = 4).
const CONTINUE_OLDER: usize = 3;
/// The newest day groups start open; the older ones start folded.
const OPEN_GROUPS: usize = 2;

/// Now: the deadline ahead (or the one "Next" turned to, or one ticked done here), else the
/// path's next topic, else that every deadline is past, else the topic to work on.
pub(super) fn now_of(progress: &SpaceProgress, (open, done): (&[&Deadline], &[&Deadline]), any_deadline: bool, kept: &Kept, now_ms: i64) -> Now {
	let ahead = upcoming(open, now_ms);
	if let Some((deadline, ticked)) = shown_deadline(&ahead, done, kept.picked) {
		return Now::Deadline(deadline_now(progress, &ahead, &deadline, ticked, now_ms));
	}
	if let Some(now) = progress.path.as_ref().and_then(path_now) {
		return Now::Path(now);
	}
	if any_deadline {
		return Now::AllPast;
	}
	match progress.work_on_next.first() {
		Some(topic) => Now::Topic { topic_id: topic.topic_id.clone(), name: topic.name.clone(), status: status_word(topic.status), meter: status_segments(progress) },
		None => Now::NoTopic,
	}
}

fn deadline_now(progress: &SpaceProgress, ahead: &[Deadline], deadline: &Deadline, done: bool, now_ms: i64) -> DeadlineNow {
	let found = progress.deadlines.iter().find(|each| each.id == deadline.id);
	let (left, tone) = match deadline.due_ms {
		Some(due) if due <= now_ms => (time_left::long(due, now_ms), Tone::Late),
		Some(due) => (time_left::long(due, now_ms), if due - now_ms < HOUR_MS { Tone::Soon } else { Tone::Ahead }),
		None => (String::new(), Tone::Ahead),
	};
	DeadlineNow {
		id: deadline.id.clone(),
		words: next_card(deadline, done, found, now_ms, true),
		left,
		tone,
		meter: meter_of(found),
		done,
		next: deadline_after(ahead, deadline).filter(|_| !done).map(|next| (next.id.clone(), next.name.clone())),
	}
}

/// The path's next topic, with where it sits; none once no topic is next.
fn path_now(path: &Path) -> Option<PathNow> {
	let view = path_view(path, false);
	let (next, count) = (view.next?, view.count?);
	let at = path.topics.iter().position(|topic| topic.id == next.id)?;
	let marks = (0..path.topics.len()).map(|index| if index < at { PathMark::Done } else if index == at { PathMark::Here } else { PathMark::Ahead }).collect();
	Some(PathNow { id: next.id.clone(), name: next.name.clone(), count, covers: next.covers.clone(), marks })
}

/// The Continue card (unfinished lessons, newest large + older rows) and the finished lessons in
/// their day groups; only the newest finished groups start open.
pub(super) fn lessons_and_continue(space_id: &str, lessons: &[LessonRow], kept: &Kept, now_ms: i64) -> (Option<ContinueData>, Lessons) {
	let (unfinished, finished) = split_lessons(lessons);
	let continue_card = unfinished.first().map(|newest| {
		let to_row = |lesson: &&LessonRow| ContinueRow {
			chat_id: lesson.chat_id.clone(),
			title: lesson.title.clone(),
			when: left_when(lesson, now_ms),
			blocks: lesson.blocks(),
			is_homework: lesson.kind.as_ref() == "homework",
			key_label: continue_key_label(lesson),
			tip: lesson_tip(lesson),
		};
		let hero = to_row(newest);
		let rest = &unfinished[1..];
		let (shown_rest, show_all_rest) = shown_rows(rest.len(), CONTINUE_OLDER, kept.continue_whole);
		let older = rest.iter().take(shown_rest).map(to_row).collect();
		let show_all = show_all_rest.map(|_| unfinished.len());
		ContinueData { newest: hero, older, show_all }
	});
	let mut groups = Vec::new();
	for (at, ((name, key), rows)) in day_groups(&finished, now_ms).into_iter().enumerate() {
		groups.push(group(space_id, (name.into(), key.into()), &rows, at < OPEN_GROUPS, kept));
	}
	(continue_card, Lessons { count: finished.len(), total_count: lessons.len(), groups })
}

fn group(space_id: &str, (name, key): (SharedString, SharedString), rows: &[&LessonRow], starts_open: bool, kept: &Kept) -> Group {
	let (shown, show_all) = shown_rows(rows.len(), GROUP_ROWS, kept.whole.contains(&key));
	let count = rows.len();
	let rows: Vec<Row> = rows.iter().take(shown).map(|lesson| row(lesson, kept)).collect();
	let open = kept.folds.get(&progress_fold_key(space_id, &key)).copied().unwrap_or(starts_open);
	Group { open, count, name, key, rows, show_all }
}

fn row(lesson: &LessonRow, kept: &Kept) -> Row {
	let marks = match (lesson.unfinished, lesson.blocks()) {
		(true, Some(blocks)) => Marks::Blocks(blocks),
		(false, _) if !lesson.answers.is_empty() => Marks::Answers(lesson.answers.iter().map(|answer| answer.outcome).collect()),
		_ => Marks::None,
	};
	Row { chat_id: lesson.chat_id.clone(), title: lesson.title.clone(), marks, tip: lesson_tip(lesson), unfinished: lesson.unfinished, picked: kept.detail == Some(&lesson.chat_id) }
}

/// The teacher's note, signed with the teacher's name and when it was written.
pub(super) fn note(progress: &SpaceProgress, teacher: &SharedString, now_ms: i64) -> Option<TeacherNote> {
	let note = progress.note.as_ref()?;
	Some(TeacherNote { text: note.text.clone(), by: note.at.map(|at| format!("{teacher}, {}", note_when(at, now_ms))) })
}

pub(super) fn facts(progress: &SpaceProgress) -> Facts {
	if progress.files == 0 {
		return Facts::NoFiles;
	}
	if progress.facts.is_empty() {
		return Facts::NotRead;
	}
	let cells = fact_cells(&progress.facts);
	let studied = cells.iter().filter(|cell| cell.cell != Cell::NotStudied).count();
	Facts::Grid { cells, studied }
}

/// The topic most needed on the deadlines ahead, with them named.
pub(super) fn needed(progress: &SpaceProgress, open: &[&Deadline], now_ms: i64) -> Option<Needed> {
	let ahead: Vec<(SharedString, &[gs_json::Json])> = upcoming(open, now_ms)
		.iter()
		.filter_map(|deadline| progress.deadlines.iter().find(|each| each.id == deadline.id).map(|found| (deadline.name.clone(), found.topics.as_slice())))
		.collect();
	let needed = most_needed(&ahead)?;
	Some(Needed { topic_id: needed.topic_id, name: needed.name, line: format!("Most needed for {}", join_and(&needed.deadlines)) })
}

pub(super) fn path_side(path: &Path, whole: bool) -> PathSide {
	let view = path_view(path, whole);
	PathSide {
		head: view.count.as_ref().map_or_else(|| "Path".to_owned(), |count| format!("Path, {count}")),
		next: view.next.filter(|_| !view.all_strong).map(|next| (next.id.clone(), next.name.clone())),
		rows: view.rows.iter().map(|topic| topic.name.clone()).collect(),
		show_all: view.show_all,
	}
}

/// The five confidence levels, once any has an answer.
pub(super) fn confidence(progress: &SpaceProgress) -> Option<Confidence> {
	has_calibration(&progress.levels).then(|| Confidence {
		takeaway: takeaway(&progress.levels),
		bars: progress.levels.iter().map(|level| Bar { level: level.level, share: level.rate.unwrap_or(0.) as f32, target: (level.target / 100.) as f32, short: is_overconfident(level), tip: level_words(level) }).collect(),
		sure_but_wrong: progress.sure_but_wrong.iter().map(|answer| (answer.chat_id.clone(), answer.question.clone(), answer.tool_call_id.clone())).collect(),
	})
}

/// The finished lesson `chat_id`'s detail: its title, its day and how many questions it asked,
/// and each question's first line with how it went.
pub(super) fn detail(lessons: &[LessonRow], chat_id: &SharedString, now_ms: i64) -> Option<Detail> {
	let lesson = lessons.iter().find(|lesson| &lesson.chat_id == chat_id && !lesson.unfinished)?;
	let day = day_word(&lesson.updated_at, now_ms);
	let asked = lesson.answers.len();
	let line = match asked {
		0 => day,
		1 => format!("{day}, 1 question"),
		_ => format!("{day}, {asked} questions"),
	};
	let questions = lesson.answers.iter().map(|answer| (answer.outcome, answer.question.lines().next().unwrap_or_default().to_owned().into())).collect();
	Some(Detail { chat_id: lesson.chat_id.clone(), title: lesson.title.clone(), line, questions })
}
