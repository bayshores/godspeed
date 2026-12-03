//! Home's next things after its deadline, ported from today's browser (`home-next-model.ts`) with
//! its tests: the newest unfinished lessons and the topics to work on next, each across every open
//! space, and the words of their starter rows.

use gs_base::time::{MINUTE_MS, parse_date};
use gs_core::spaces::today_note::local_day;
use gs_core::study::progress::TopicStatus;

use super::home::month_day;
use super::spaces::status_word;
use crate::records::progress::{Count, LessonRow, SpaceProgress, WorkItem};

/// Rows in each list.
const ROWS: usize = 3;

/// A space whose progress was read, or the lessons with no space.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
	/// The space's id and color; none for the lessons with no space.
	pub(crate) id: Option<&'a str>,
	pub(crate) color_index: Option<usize>,
	pub(crate) progress: &'a SpaceProgress,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Unfinished<'a> {
	pub(crate) lesson: &'a LessonRow,
	/// Its space's id and color; none with no space.
	pub(crate) space: Option<&'a str>,
	pub(crate) color_index: Option<usize>,
	/// The lesson's problems, or its steps.
	pub(crate) blocks: Option<Count>,
}

impl Unfinished<'_> {
	/// "Continue Recursion trees", or "Work on PS4" for homework.
	pub(crate) fn label(&self) -> String {
		let verb = if self.lesson.kind == "homework" { "Work on" } else { "Continue" };
		format!("{verb} {}", self.lesson.title)
	}

	/// "2 of 5"; nothing with no steps or problems.
	pub(crate) fn detail(&self) -> String {
		self.blocks.map(|blocks| format!("{} of {}", blocks.done, blocks.total)).unwrap_or_default()
	}
}

/// The newest unfinished lessons across `sources`, newest first, at most three.
pub(crate) fn unfinished_across<'a>(sources: &[Source<'a>]) -> Vec<Unfinished<'a>> {
	let mut rows = all_unfinished_across(sources);
	rows.truncate(ROWS);
	rows
}

/// All unfinished lessons across `sources`, newest first, for Home's Continue card.
pub(crate) fn all_unfinished_across<'a>(sources: &[Source<'a>]) -> Vec<Unfinished<'a>> {
	let mut rows: Vec<Unfinished<'a>> = sources
		.iter()
		.flat_map(|source| source.progress.lessons.iter().filter(|lesson| lesson.unfinished).map(|lesson| Unfinished { lesson, space: source.id, color_index: source.color_index, blocks: lesson.blocks() }))
		.collect();
	rows.sort_by(|a, b| b.lesson.updated_at.cmp(&a.lesson.updated_at));
	rows
}

/// An unfinished lesson's action label: "Work on it" for homework, else "Continue".
pub(crate) fn continue_key_label(lesson: &LessonRow) -> &'static str {
	if lesson.kind == "homework" { "Work on it" } else { "Continue" }
}

/// A lesson's age matching `lessonAge` in `lessons-model.ts`: "now", "5 minutes ago", "yesterday",
/// "3 days ago", then its date ("Nov 5", or "Nov 5, 2025" in another year).
pub(crate) fn lesson_age(iso: &str, now_ms: i64) -> String {
	let Some(at_ms) = parse_date(iso) else { return String::new() };
	let ms = now_ms - at_ms;
	if ms < MINUTE_MS {
		return "now".to_owned();
	}
	let min = ms / MINUTE_MS;
	if min < 60 {
		return format!("{min} {} ago", if min == 1 { "minute" } else { "minutes" });
	}
	let hours = min / 60;
	if hours < 24 {
		return format!("{hours} {} ago", if hours == 1 { "hour" } else { "hours" });
	}
	let days = hours / 24;
	if days == 1 {
		return "yesterday".to_owned();
	}
	if days < 7 {
		return format!("{days} days ago");
	}
	let (day, now) = (local_day(at_ms), local_day(now_ms));
	if day[..4] == now[..4] { month_day(&day) } else { format!("{}, {}", month_day(&day), &day[..4]) }
}

/// When an unfinished lesson was last worked in and where it stands, matching `leftWhen` in
/// `lesson-record-model.ts`: "2 hours ago, in the middle of Recursion", "Yesterday, Recursion is
/// next", or "Just now".
pub(crate) fn left_when(lesson: &LessonRow, now_ms: i64) -> String {
	let age = lesson_age(&lesson.updated_at, now_ms);
	let when = if age == "now" {
		"Just now".to_owned()
	} else {
		let mut chars = age.chars();
		chars.next().map_or_else(String::new, |first| format!("{}{}", first.to_uppercase(), chars.as_str()))
	};
	let place = lesson
		.stop_next
		.as_ref()
		.map(|next| format!("{next} is next"))
		.or_else(|| lesson.in_topic.as_ref().map(|topic| format!("in the middle of {topic}")));
	match (when.is_empty(), place) {
		(true, Some(place)) => place,
		(false, Some(place)) => format!("{when}, {place}"),
		(_, None) => when,
	}
}

#[derive(Debug, PartialEq)]
pub(crate) struct TopicItem<'a> {
	/// Its space's id and color.
	pub(crate) space: Option<&'a str>,
	pub(crate) color_index: usize,
	pub(crate) topic: &'a WorkItem,
}

impl TopicItem<'_> {
	/// "Study Graph coloring".
	pub(crate) fn label(&self) -> String {
		format!("Study {}", self.topic.name)
	}

	/// Its status word: "weak", "shaky", "not tested".
	pub(crate) fn detail(&self) -> &'static str {
		status_word(self.topic.status)
	}
}

/// The "Work on next" list a space's Study page draws from: its upcoming deadline's, else the whole
/// space's.
fn work_on_next(progress: &SpaceProgress) -> &[WorkItem] {
	let upcoming = progress.deadlines.iter().find(|deadline| deadline.days_until >= 0 && !deadline.done && deadline.has_files);
	upcoming.map_or(&progress.work_on_next, |deadline| &deadline.work_on_next)
}

/// Weak first, then shaky, then the rest.
fn status_order(status: TopicStatus) -> u8 {
	match status {
		TopicStatus::Weak => 0,
		TopicStatus::Shaky => 1,
		TopicStatus::Untested | TopicStatus::Strong => 2,
	}
}

/// The topics each space's Study page offers to work on next, merged: weak, then shaky, then the
/// rest, the lowest rate first (untested counts as 0). A tie keeps the space order.
pub(crate) fn topics_to_work_on<'a>(sources: &[Source<'a>]) -> Vec<TopicItem<'a>> {
	let mut items: Vec<TopicItem<'a>> =
		sources.iter().filter_map(|source| source.color_index.map(|color_index| (source.id, color_index, source.progress))).flat_map(|(space, color_index, progress)| work_on_next(progress).iter().map(move |topic| TopicItem { space, color_index, topic })).collect();
	items.sort_by(|a, b| status_order(a.topic.status).cmp(&status_order(b.topic.status)).then(a.topic.rate.unwrap_or(0.).total_cmp(&b.topic.rate.unwrap_or(0.))));
	items.truncate(ROWS);
	items
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::progress::DeadlineProgress;

	fn lesson(chat_id: &str, updated_at: &str, unfinished: bool) -> LessonRow {
		let step = Some(Count { done: 1, total: 3 });
		LessonRow { chat_id: chat_id.into(), title: chat_id.into(), kind: "study".into(), updated_at: updated_at.to_owned(), unfinished, step, problems: None, stop_next: None, in_topic: None, answers: vec![], deadline_id: None }
	}

	fn item(id: &str, status: TopicStatus, rate: Option<f64>) -> WorkItem {
		WorkItem { topic_id: id.into(), name: id.into(), status, rate, right: 0, hinted: 0, answered: 0 }
	}

	fn space(lessons: Vec<LessonRow>, work_on_next: Vec<WorkItem>) -> SpaceProgress {
		SpaceProgress { lessons, work_on_next, ..SpaceProgress::default() }
	}

	#[test]
	fn it_merges_the_spaces_and_the_lessons_with_no_space_newest_first_at_most_three() {
		let a = space(vec![lesson("a1", "2026-11-01", true), lesson("a2", "2026-11-05", true)], vec![]);
		let b = space(vec![lesson("b1", "2026-11-03", true), lesson("b2", "2026-11-02", true)], vec![]);
		let none = space(vec![lesson("n1", "2026-11-04", true)], vec![]);
		let sources = [Source { id: None, color_index: Some(1), progress: &a }, Source { id: None, color_index: Some(4), progress: &b }, Source { id: None, color_index: None, progress: &none }];
		let out = unfinished_across(&sources);
		assert_eq!(out.iter().map(|row| row.lesson.chat_id.as_ref()).collect::<Vec<_>>(), ["a2", "n1", "b1"]);
		assert_eq!(out.iter().map(|row| row.color_index).collect::<Vec<_>>(), [Some(1), None, Some(4)]);
		assert_eq!((out[0].label(), out[0].detail()), ("Continue a2".to_owned(), "1 of 3".to_owned()));
	}

	#[test]
	fn it_skips_finished_lessons_and_gives_homework_its_problems_as_blocks() {
		let done = space(vec![lesson("done", "2026-11-05", false)], vec![]);
		assert!(unfinished_across(&[Source { id: None, color_index: Some(1), progress: &done }]).is_empty());
		let homework = LessonRow { kind: "homework".into(), problems: Some(Count { done: 3, total: 4 }), title: "PS4".into(), ..lesson("hw", "2026-11-05", true) };
		let with = space(vec![homework, lesson("st", "2026-11-04", true)], vec![]);
		let out = unfinished_across(&[Source { id: None, color_index: Some(1), progress: &with }]);
		assert_eq!(out.iter().map(|row| row.blocks).collect::<Vec<_>>(), [Some(Count { done: 3, total: 4 }), Some(Count { done: 1, total: 3 })]);
		assert_eq!(out[0].label(), "Work on PS4");
	}

	#[test]
	fn it_puts_weak_before_shaky_before_the_rest_the_lowest_rate_first_across_spaces() {
		let a = space(vec![], vec![item("a-shaky", TopicStatus::Shaky, Some(0.6)), item("a-weak", TopicStatus::Weak, Some(0.4)), item("a-new", TopicStatus::Untested, None)]);
		let b = space(vec![], vec![item("b-shaky", TopicStatus::Shaky, Some(0.56)), item("b-weak", TopicStatus::Weak, Some(0.1))]);
		let out = topics_to_work_on(&[Source { id: None, color_index: Some(1), progress: &a }, Source { id: None, color_index: Some(4), progress: &b }]);
		assert_eq!(out.iter().map(|t| t.topic.topic_id.as_ref()).collect::<Vec<_>>(), ["b-weak", "a-weak", "b-shaky"]);
		assert_eq!(out.iter().map(|t| t.color_index).collect::<Vec<_>>(), [4, 1, 4]);
		assert_eq!((out[0].label(), out[0].detail()), ("Study b-weak".to_owned(), "weak"));
	}

	#[test]
	fn an_untested_topic_counts_as_0_and_a_tie_keeps_the_space_order() {
		let a = space(vec![], vec![item("a-new", TopicStatus::Untested, None)]);
		let b = space(vec![], vec![item("b-new", TopicStatus::Untested, None)]);
		let out = topics_to_work_on(&[Source { id: None, color_index: Some(1), progress: &a }, Source { id: None, color_index: Some(4), progress: &b }]);
		assert_eq!(out.iter().map(|t| t.topic.topic_id.as_ref()).collect::<Vec<_>>(), ["a-new", "b-new"]);
		assert_eq!(out[0].detail(), "not tested");
	}

	#[test]
	fn an_upcoming_deadline_with_files_gives_its_own_list() {
		let mut progress = space(vec![], vec![item("whole", TopicStatus::Weak, None)]);
		let deadline = DeadlineProgress { id: "d".into(), date: String::new(), days_until: 2, done: false, has_files: true, topics: vec![], ready: None, problems: None, continue_study: None, continue_study_chat_id: None, continue_homework: None, continue_next: None, continue_in: None, study_ended_today: false, work_on_next: vec![item("ahead", TopicStatus::Shaky, None)] };
		progress.deadlines.push(deadline);
		assert_eq!(topics_to_work_on(&[Source { id: None, color_index: Some(1), progress: &progress }])[0].topic.topic_id.as_ref(), "ahead");
	}

	#[test]
	fn left_when_and_key_label_format_age_and_stopping_place() {
		let now = parse_date("2026-11-11T14:00").unwrap();
		let fresh = lesson("a", "2026-11-11T13:59:40", true);
		assert_eq!(left_when(&fresh, now), "Just now");
		assert_eq!(continue_key_label(&fresh), "Continue");
		let mut stopped = lesson("b", "2026-11-10T10:00", true);
		stopped.stop_next = Some("Bayes' rule".into());
		assert_eq!(left_when(&stopped, now), "Yesterday, Bayes' rule is next");
		let mut mid = lesson("c", "2026-11-11T12:00", true);
		mid.in_topic = Some("Recursion".into());
		mid.kind = "homework".into();
		assert_eq!(left_when(&mid, now), "2 hours ago, in the middle of Recursion");
		assert_eq!(continue_key_label(&mid), "Work on it");
		let older = lesson("d", "2026-11-01T12:00", true);
		assert_eq!(left_when(&older, now), "Nov 1");
	}
}
