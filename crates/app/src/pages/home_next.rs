//! What Home offers to do next, with no look in it: the starter rows, the lead a look may put first
//! (the deadline Home picks, or one picked in the week), and the unfinished lessons and topics to
//! work on. They wait for the spaces, the deadlines and every open space's progress, so they never
//! change under the reader.

use gpui_kit::SharedString;
use gs_core::study::progress::TopicStatus;

use super::home::{Card, SpaceRef, Week, colour_of, deadline_progress};
use crate::derive::home::{MainKey, due_this_week, main_key, main_row_id, starter_label};
use crate::derive::next::{Source, topics_to_work_on, unfinished_across};
use crate::derive::time_left;
use crate::records::Read;
use crate::records::deadlines::Deadline;
use crate::records::feed::Snapshot;
use crate::records::progress::Count;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StarterKind {
	/// The deadline Home picks.
	Deadline,
	/// The newest unfinished lesson.
	Lesson,
	/// The first topic to work on next.
	Topic,
}

#[derive(Clone)]
pub(crate) struct Starter {
	pub(crate) kind: StarterKind,
	/// "Continue Midterm 2", "Continue Recursion trees", "Study Graph coloring".
	pub(crate) label: String,
	/// "in 2 days", "2 of 5", "weak".
	pub(crate) detail: String,
	pub(crate) late: bool,
	/// Its space's colour; none for a lesson with no space.
	pub(crate) colour: Option<usize>,
}

/// The one thing to do now, for a look that puts it first.
#[derive(Clone)]
pub(crate) enum Lead {
	/// A deadline or an outline from the week, with its card's words and its time left.
	Week {
		card: Card,
		colour: usize,
		/// "in 2 days", "2 days late"; none with no due moment.
		left: Option<String>,
		late: bool,
	},
	/// With no deadline this week, the newest unfinished lesson, else the first topic to work on;
	/// or a topic the learner picked. `from` says which row of Home's lists it is.
	Next { colour: Option<usize>, title: SharedString, detail: String, key: MainKey, from: Listed },
	/// Nothing due, and no lesson or topic.
	Nothing,
}

/// A row of Home's lists, by its place in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listed {
	Lesson(usize),
	Topic(usize),
}

impl Lead {
	/// The row of Home's lists it stands for, if it is one.
	pub(crate) fn listed(&self) -> Option<Listed> {
		match self {
			Lead::Next { from, .. } => Some(*from),
			Lead::Week { .. } | Lead::Nothing => None,
		}
	}

	/// What it stands for, which a look's swap compares: a week thing's id, or a lesson's or
	/// topic's title.
	pub(crate) fn names(&self) -> Option<&SharedString> {
		match self {
			Lead::Week { card: Card::Deadline { id, .. } | Card::Outline { key: id, .. }, .. } => Some(id),
			Lead::Next { title, .. } => Some(title),
			Lead::Nothing => None,
		}
	}
}

/// An unfinished lesson, for a look's list of them.
#[derive(Clone)]
pub(crate) struct LessonItem {
	pub(crate) colour: Option<usize>,
	pub(crate) title: SharedString,
	/// Its problems or steps.
	pub(crate) steps: Option<Count>,
	/// "2 of 5".
	pub(crate) detail: String,
}

/// A topic to work on, for a look's list of them.
#[derive(Clone)]
pub(crate) struct TopicRow {
	pub(crate) id: SharedString,
	pub(crate) colour: usize,
	pub(crate) name: SharedString,
	pub(crate) status: TopicStatus,
}

pub(crate) struct Next {
	pub(crate) starters: Vec<Starter>,
	pub(crate) lead: Lead,
	/// The unfinished lessons and the topics; the lead's `listed` says which one it holds.
	pub(crate) unfinished: Vec<LessonItem>,
	pub(crate) topics: Vec<TopicRow>,
}

/// What Home offers next. `picked` is a week thing or a topic the learner turned the lead to, and
/// `week` the week, which is read whenever these are.
pub(crate) fn next(data: &Snapshot, open: &[SpaceRef], week: Option<&Week>, picked: Option<&SharedString>, now_ms: i64) -> Read<Next> {
	let progress_since = open.iter().find_map(|space| match data.progress.get(&space.id) {
		Some(Read::Waiting { since }) => Some(*since),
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
	let picked_deadline = main_row_id(&this_week, &progress, now_ms).and_then(|id| this_week.into_iter().find(|deadline| deadline.id == id));
	let mut starters = Vec::new();
	if let Some((deadline, due)) = picked_deadline.and_then(|deadline| Some((deadline, deadline.due_ms?))) {
		let key = main_key(deadline, progress.get(&*deadline.id).copied());
		starters.push(Starter { kind: StarterKind::Deadline, label: starter_label(key, &deadline.name), detail: time_left::long(due, now_ms), late: due <= now_ms, colour: Some(colour_of(open, &deadline.space_id)) });
	}
	let sources: Vec<Source> = open
		.iter()
		.filter_map(|space| data.progress.get(&space.id).and_then(Read::ready).map(|progress| Source { colour: Some(space.colour), progress }))
		.chain(data.no_space.ready().map(|progress| Source { colour: None, progress }))
		.collect();
	let picked_id = picked_deadline.map(|deadline| &deadline.id);
	let unfinished = unfinished_across(&sources);
	let topics = topics_to_work_on(&sources);
	if let Some(lesson) = unfinished.iter().find(|row| picked_id.is_none() || row.lesson.deadline_id.as_ref() != picked_id) {
		starters.push(Starter { kind: StarterKind::Lesson, label: lesson.label(), detail: lesson.detail(), late: false, colour: lesson.colour });
	}
	if let Some(topic) = topics.first() {
		starters.push(Starter { kind: StarterKind::Topic, label: topic.label(), detail: topic.detail().to_owned(), late: false, colour: Some(topic.colour) });
	}
	let lessons: Vec<LessonItem> = unfinished.iter().map(|row| LessonItem { colour: row.colour, title: row.lesson.title.clone(), steps: row.blocks, detail: row.detail() }).collect();
	let topic_rows: Vec<TopicRow> = topics.iter().map(|item| TopicRow { id: item.topic.topic_id.clone(), colour: item.colour, name: item.topic.name.clone(), status: item.topic.status }).collect();
	let topic_lead = |at: usize| Lead::Next { colour: Some(topics[at].colour), title: topics[at].topic.name.clone(), detail: topics[at].detail().to_owned(), key: MainKey::Study, from: Listed::Topic(at) };
	let picked_topic = picked.and_then(|id| topic_rows.iter().position(|topic| &topic.id == id)).map(topic_lead);
	let from_week = week.and_then(|week| picked.and_then(|id| week_lead(week, id, open, now_ms)).or_else(|| picked_id.and_then(|id| week_lead(week, id, open, now_ms))));
	let lead = match picked_topic.or(from_week) {
		Some(lead) => lead,
		None if !unfinished.is_empty() => Lead::Next { colour: lessons[0].colour, title: lessons[0].title.clone(), detail: lessons[0].detail.clone(), key: unfinished[0].key(), from: Listed::Lesson(0) },
		None if !topic_rows.is_empty() => topic_lead(0),
		None => Lead::Nothing,
	};
	Read::Ready(Next { starters, lead, unfinished: lessons, topics: topic_rows })
}

/// The lead for the week's thing `id`, from its card and its block; none if the week has no such
/// thing.
fn week_lead(week: &Week, id: &SharedString, open: &[SpaceRef], now_ms: i64) -> Option<Lead> {
	let card = week.cards.get(id)?;
	let item = week.columns.iter().flat_map(|column| &column.items).find(|item| item.thing.id() == id)?;
	Some(Lead::Week { card: card.clone(), colour: colour_of(open, &item.space_id), left: item.due_ms().map(|due| time_left::long(due, now_ms)), late: item.late })
}
