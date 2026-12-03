//! What Home offers to do next, with no look in it: the starter rows. They wait for the spaces, the
//! deadlines, every open space's progress and the lessons with no space, so they never change under
//! the reader. In this order, and never two that lead to the same lesson: the deadline Home picks,
//! the newest unfinished lesson, the first topic to work on.

use gpui_kit::SharedString;
use gs_core::study::homework::has_problems;

use super::home::{SpaceRef, color_index_of, deadline_progress};
use crate::derive::home::{MainKey, due_this_week, main_key, main_row_id, starter_label};
use crate::derive::next::{Source, all_unfinished_across, continue_key_label, left_when, topics_to_work_on, unfinished_across};
use crate::derive::time_left;
use crate::kit::home_continue::ContinueLesson;
use crate::records::Read;
use crate::records::deadlines::Deadline;
use crate::records::feed::Snapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StarterKind {
	/// The deadline Home picks.
	Deadline,
	/// The newest unfinished lesson.
	Lesson,
	/// The first topic to work on next.
	Topic,
}

/// What pressing a starter row opens or starts.
#[derive(Clone)]
pub(crate) enum StarterAction {
	Deadline { space_id: SharedString, deadline_id: SharedString, homework: bool },
	Lesson { chat_id: SharedString },
	Topic { space_id: Option<SharedString>, topic_id: String },
}

#[derive(Clone)]
pub(crate) struct Starter {
	pub(crate) kind: StarterKind,
	/// "Continue Midterm 2", "Continue Recursion trees", "Study Graph coloring".
	pub(crate) label: String,
	/// "in 2 days", "2 of 5", "weak".
	pub(crate) detail: String,
	pub(crate) late: bool,
	/// A deadline ticked done on the card, which stays on it with its stamp and Undo.
	pub(crate) done: bool,
	/// Its space's color; none for a lesson with no space.
	pub(crate) color_index: Option<usize>,
	/// What pressing this row starts or opens.
	pub(crate) action: StarterAction,
}

/// The starter rows. The deadline is `held` (picked in the week, or ticked done on Home's card)
/// while it is listed, else the one Home picks.
pub(crate) fn starters(data: &Snapshot, open: &[SpaceRef], held: Option<&SharedString>, continued: &[ContinueLesson], now_ms: i64) -> Read<Vec<Starter>> {
	let progress_since = open.iter().filter_map(|space| data.progress.get(&space.id)).chain([&data.no_space]).find_map(|read| match read {
		Read::Waiting { since } => Some(*since),
		_ => None,
	});
	let lists = match (&data.spaces, &data.deadlines, progress_since) {
		(_, Read::Failed(why), _) => return Read::Failed(why.clone()),
		(Read::Waiting { since }, _, _) | (_, Read::Waiting { since }, _) => return Read::Waiting { since: *since },
		(_, _, Some(since)) => return Read::Waiting { since },
		(_, Read::Ready(lists), None) => lists,
	};
	let progress = deadline_progress(data);
	let this_week: Vec<&Deadline> = lists.open.iter().filter(|deadline| due_this_week(deadline, now_ms)).collect();
	let held = held.and_then(|id| lists.open.iter().map(|d| (d, false)).chain(lists.done_today.iter().map(|d| (d, true))).find(|(d, _)| &d.id == id));
	let picked = held.or_else(|| main_row_id(&this_week, &progress, now_ms).and_then(|id| this_week.into_iter().find(|deadline| deadline.id == id)).map(|d| (d, false)));
	// A deadline done is no longer continued from the card, so its lessons show below.
	let picked_deadline = picked.filter(|(_, done)| !done).map(|(d, _)| d);
	let mut starters = Vec::new();
	if let Some(((deadline, done), due)) = picked.and_then(|picked| Some((picked, picked.0.due_ms?))) {
		let key = main_key(deadline, progress.get(&*deadline.id).copied());
		starters.push(Starter {
			kind: StarterKind::Deadline,
			label: starter_label(key, &deadline.name),
			detail: time_left::long(due, now_ms),
			late: due <= now_ms,
			done,
			color_index: Some(color_index_of(open, &deadline.space_id)),
			action: StarterAction::Deadline { space_id: deadline.space_id.clone(), deadline_id: deadline.id.clone(), homework: key == MainKey::WorkOnIt },
		});
	}
	let sources: Vec<Source> = open
		.iter()
		.filter_map(|space| data.progress.get(&space.id).and_then(Read::ready).map(|progress| Source { id: Some(&space.id), color_index: Some(space.color_index), progress }))
		.chain(data.no_space.ready().map(|progress| Source { id: None, color_index: None, progress }))
		.collect();
	let picked_id = picked_deadline.map(|deadline| &deadline.id);
	// A lesson the Continue card already shows is not offered a second time.
	let elsewhere = |chat_id: &SharedString| continued.iter().any(|lesson| &lesson.chat_id == chat_id);
	if let Some(lesson) = unfinished_across(&sources).into_iter().find(|row| (picked_id.is_none() || row.lesson.deadline_id.as_ref() != picked_id) && !elsewhere(&row.lesson.chat_id)) {
		starters.push(Starter {
			kind: StarterKind::Lesson,
			label: lesson.label(),
			detail: lesson.detail(),
			late: false,
			done: false,
			color_index: lesson.color_index,
			action: StarterAction::Lesson { chat_id: lesson.lesson.chat_id.clone() },
		});
	}
	if let Some(topic) = topics_to_work_on(&sources).first() {
		starters.push(Starter {
			kind: StarterKind::Topic,
			label: topic.label(),
			detail: topic.detail().to_owned(),
			late: false,
			done: false,
			color_index: Some(topic.color_index),
			action: StarterAction::Topic { space_id: topic.space.map(SharedString::from), topic_id: topic.topic.topic_id.to_string() },
		});
	}
	Read::Ready(starters)
}

/// The unfinished lessons shown in Home's Continue card under deadlines, newest first, omitting
/// any lesson already continued by Home's picked deadline.
pub(crate) fn continue_lessons(data: &Snapshot, open: &[SpaceRef], now_ms: i64) -> Vec<ContinueLesson> {
	let progress = deadline_progress(data);
	let picked_chat = data.deadlines.ready().and_then(|lists| {
		let this_week: Vec<&Deadline> = lists.open.iter().filter(|deadline| due_this_week(deadline, now_ms)).collect();
		let picked_id = main_row_id(&this_week, &progress, now_ms)?;
		let deadline = this_week.into_iter().find(|d| d.id == picked_id)?;
		let found = progress.get(deadline.id.as_ref()).copied()?;
		if has_problems(&deadline.kind) { found.continue_homework.as_ref() } else { found.continue_study_chat_id.as_ref() }
	});
	let sources: Vec<Source> = open
		.iter()
		.filter_map(|space| data.progress.get(&space.id).and_then(Read::ready).map(|p| Source { id: Some(&space.id), color_index: Some(space.color_index), progress: p }))
		.chain(data.no_space.ready().map(|p| Source { id: None, color_index: None, progress: p }))
		.collect();
	let space_name = |id: &str| open.iter().find(|space| space.id == id).map(|space| space.name.clone());
	all_unfinished_across(&sources)
		.into_iter()
		.filter(|row| picked_chat.is_none_or(|chat_id| chat_id != &row.lesson.chat_id))
		.map(|row| ContinueLesson {
			chat_id: row.lesson.chat_id.clone(),
			title: row.lesson.title.clone(),
			space_name: row.space.and_then(space_name),
			color_index: row.color_index,
			when: left_when(row.lesson, now_ms),
			blocks: row.blocks,
			is_homework: row.lesson.problems.is_some(),
			key_label: continue_key_label(row.lesson),
		})
		.collect()
}
