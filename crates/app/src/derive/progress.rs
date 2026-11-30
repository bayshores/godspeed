//! Progress's picks and words, ported from today's browser with their tests: the deadline Now
//! shows and where "Next" goes (`overview-model.ts`), the most needed topic, the confidence
//! takeaway and the words of a level (`confidence-line.tsx`), when the teacher's note was
//! written, the lessons in day groups (`lesson-record-model.ts`), the fact grid's order
//! (`fact-cells.ts`) and the path's next topic and rows (`path-block-model.ts`).

use gpui_kit::SharedString;
use gs_base::locale;
use gs_base::time::parse_date;
use gs_core::spaces::today_note::local_day;
use gs_core::study::Tally;
use gs_core::study::progress::ramp_step;
use gs_json::Json;

use super::home::{month_day, weekday};
use super::time_left::calendar_days;
use crate::records::deadlines::Deadline;
use crate::records::progress::LessonRow;
use crate::records::space_study::{Fact, Level, Outcome, Path, PathTopic};

/// What each confidence level means, in the learner's words, 1 first.
pub(crate) const CONFIDENCE_WORDS: [&str; 5] = ["Guessing", "Unsure", "Somewhat sure", "Fairly sure", "Certain"];
/// Rows of the path shown after its next topic until "Show all".
const PATH_ROWS_AHEAD: usize = 3;
/// What the path keys ask the teacher, as today's starter rows ask it.
pub(crate) const PATH_LINE: &str = "Build me a path to a goal";
pub(crate) const CHANGE_PATH_LINE: &str = "I want to change my path";
/// The lines beside a new space's ways to start: files, a deadline, a path, something new.
pub(crate) const START_LINES: [&str; 4] = ["Notes, readings, recordings or a syllabus.", "An exam, homework, quiz, project or interview.", "No syllabus? The topics toward your goal, in order.", "One lesson on any topic, right now."];
/// The path's line once every topic on it is strong.
pub(crate) const ALL_STRONG: &str = "Every topic is strong. Study them to keep it that way.";

/// When a deadline is due, for the order: one with no day comes last.
fn due_order(deadline: &Deadline) -> i64 {
	deadline.due_ms.unwrap_or(i64::MAX)
}

/// The deadlines still ahead (open, not past due), soonest first.
pub(crate) fn upcoming(open: &[&Deadline], now_ms: i64) -> Vec<Deadline> {
	let mut ahead: Vec<Deadline> = open.iter().filter(|deadline| deadline.due_ms.is_none_or(|due| due > now_ms)).map(|deadline| (*deadline).clone()).collect();
	ahead.sort_by(|a, b| due_order(a).cmp(&due_order(b)).then_with(|| locale::compare(&a.name, &b.name)));
	ahead
}

/// The deadline Now shows: the picked one while it is still ahead or is ticked done, else the
/// soonest ahead; none with none.
pub(crate) fn shown_deadline(upcoming: &[Deadline], done: &[&Deadline], picked: Option<&SharedString>) -> Option<(Deadline, bool)> {
	let ahead = picked.and_then(|id| upcoming.iter().find(|deadline| &deadline.id == id)).map(|deadline| (deadline.clone(), false));
	let ticked = || picked.and_then(|id| done.iter().find(|deadline| &deadline.id == id)).map(|deadline| ((*deadline).clone(), true));
	ahead.or_else(ticked).or_else(|| upcoming.first().map(|deadline| (deadline.clone(), false)))
}

/// Where "Next" goes from `current`: the one ahead due after it, around to the soonest after the
/// last; none with no other one ahead.
pub(crate) fn deadline_after<'a>(upcoming: &'a [Deadline], current: &'a Deadline) -> Option<&'a Deadline> {
	let mut order: Vec<&Deadline> = upcoming.iter().collect();
	if !order.iter().any(|deadline| deadline.id == current.id) {
		order.push(current);
		order.sort_by(|a, b| due_order(a).cmp(&due_order(b)).then_with(|| locale::compare(&a.name, &b.name)));
	}
	let at = order.iter().position(|deadline| deadline.id == current.id)?;
	let next = order[(at + 1) % order.len()];
	(next.id != current.id).then_some(next)
}

/// The topic most needed on the deadlines ahead, and those deadlines, soonest first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MostNeeded {
	pub(crate) topic_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) deadlines: Vec<SharedString>,
}

/// The topic of the deadlines ahead with the lowest right rate (untested counts as 0); a tie goes
/// to the topic more deadlines cover, then by name. `ahead` is each deadline's name with its
/// topics as the progress payload lists them.
pub(crate) fn most_needed(ahead: &[(SharedString, &[Json])]) -> Option<MostNeeded> {
	let mut topics: Vec<(MostNeeded, f64)> = Vec::new();
	for (deadline, listed) in ahead {
		for topic in listed.iter() {
			let id = topic["id"].str_or_empty();
			match topics.iter_mut().find(|(found, _)| found.topic_id == id) {
				Some((found, _)) if !found.deadlines.contains(deadline) => found.deadlines.push(deadline.clone()),
				Some(_) => {}
				None => topics.push((MostNeeded { topic_id: id.to_owned().into(), name: topic["name"].str_or_empty().to_owned().into(), deadlines: vec![deadline.clone()] }, topic["rate"].as_f64().unwrap_or(0.))),
			}
		}
	}
	topics.into_iter().reduce(|best, next| if needs_more(&next, &best) { next } else { best }).map(|(needed, _)| needed)
}

fn needs_more((a, a_rate): &(MostNeeded, f64), (b, b_rate): &(MostNeeded, f64)) -> bool {
	a_rate < b_rate || (a_rate == b_rate && (a.deadlines.len() > b.deadlines.len() || (a.deadlines.len() == b.deadlines.len() && locale::compare(&a.name, &b.name).is_lt())))
}

/// "a", "a and b", "a, b and c".
pub(crate) fn join_and(names: &[SharedString]) -> String {
	match names {
		[] => String::new(),
		[one] => one.to_string(),
		[rest @ .., last] => format!("{} and {last}", rest.iter().map(SharedString::as_ref).collect::<Vec<_>>().join(", ")),
	}
}

/// A sure level (4 or 5) that was right less often than it claims.
pub(crate) fn is_overconfident(level: &Level) -> bool {
	level.level >= 4 && level.rate.is_some_and(|rate| rate * 100. < level.target)
}

/// "At 4 and 5 you're right less often than you think."; none with no level overconfident.
pub(crate) fn takeaway(levels: &[Level]) -> Option<String> {
	let red: Vec<SharedString> = levels.iter().filter(|level| is_overconfident(level)).map(|level| level.level.to_string().into()).collect();
	(!red.is_empty()).then(|| format!("At {} you're right less often than you think.", join_and(&red)))
}

/// The confidence bars have something to show once any level has an answer.
pub(crate) fn has_calibration(levels: &[Level]) -> bool {
	levels.iter().any(|level| level.answered > 0)
}

/// A bar's tooltip, "Fairly sure: 6 of 9 right", or only the level's word before an answer.
pub(crate) fn level_words(level: &Level) -> String {
	let word = CONFIDENCE_WORDS.get(usize::from(level.level).wrapping_sub(1)).copied().unwrap_or_default();
	if level.answered == 0 { word.to_owned() } else { format!("{word}: {} of {} right", level.right, level.answered) }
}

/// When the teacher's note was written, as "after … lesson": today's, yesterday's, a weekday's
/// within the week, then the date.
pub(crate) fn note_when(at_ms: i64, now_ms: i64) -> String {
	match calendar_days(at_ms, now_ms) {
		..=0 => "after today's lesson".to_owned(),
		1 => "after yesterday's lesson".to_owned(),
		2..=6 => format!("after {}'s lesson", weekday(at_ms)),
		_ => format!("after the {} lesson", month_day(&local_day(at_ms))),
	}
}

/// The unfinished lessons and the finished ones, each newest first.
pub(crate) fn split_lessons(lessons: &[LessonRow]) -> (Vec<&LessonRow>, Vec<&LessonRow>) {
	let mut newest: Vec<&LessonRow> = lessons.iter().collect();
	newest.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
	newest.into_iter().partition(|lesson| lesson.unfinished)
}

/// The day group a finished lesson goes in, "Today", "Yesterday", a weekday of this week, "Last
/// week", then "Earlier", and the key its fold is kept by: a day's group is keyed by its date, so
/// a fold stays with its lessons when the day turns.
fn day_group(lesson: &LessonRow, now_ms: i64) -> (String, String) {
	let named = |name: &str| (name.to_owned(), name.to_owned());
	let Some(at) = parse_date(&lesson.updated_at) else { return named("Earlier") };
	let name = match calendar_days(at, now_ms) {
		..=0 => "Today",
		1 => "Yesterday",
		2..=6 => weekday(at),
		7..=13 => return named("Last week"),
		_ => return named("Earlier"),
	};
	(name.to_owned(), local_day(at))
}

/// The finished lessons in their day groups, newest first, each with its name and its key, a group
/// with nothing left out.
pub(crate) fn day_groups<'a>(finished: &[&'a LessonRow], now_ms: i64) -> Vec<((String, String), Vec<&'a LessonRow>)> {
	let mut groups: Vec<((String, String), Vec<&LessonRow>)> = Vec::new();
	for lesson in finished {
		let group = day_group(lesson, now_ms);
		match groups.last_mut() {
			Some(((_, key), rows)) if *key == group.1 => rows.push(lesson),
			_ => groups.push((group, vec![lesson])),
		}
	}
	groups
}

/// How many of `rows` a list shows, and the count "Show all" names (none when none is hidden).
/// One hidden row is shown instead of hidden.
pub(crate) fn shown_rows(rows: usize, limit: usize, shown_all: bool) -> (usize, Option<usize>) {
	if shown_all || rows <= limit + 1 { (rows, None) } else { (limit, Some(rows)) }
}

/// The counts a lesson's marks draw, for its tooltip: "2 of 7 problems done" or "Step 2 of 5" for
/// an unfinished one, "5 of 7 right" for a finished one; none with nothing drawn.
pub(crate) fn lesson_tip(lesson: &LessonRow) -> Option<String> {
	if lesson.unfinished {
		let blocks = lesson.blocks()?;
		return Some(if lesson.problems.is_some() { format!("{} of {} problems done", blocks.done, blocks.total) } else { format!("Step {} of {}", blocks.done, blocks.total) });
	}
	let right = lesson.answers.iter().filter(|answer| answer.outcome == Outcome::Right).count();
	(!lesson.answers.is_empty()).then(|| format!("{right} of {} right", lesson.answers.len()))
}

/// The day a lesson was last worked in: "Today", "Yesterday", "Nov 14", or "Nov 14, 2025" in
/// another year; nothing for a time that does not read.
pub(crate) fn day_word(at: &str, now_ms: i64) -> String {
	let Some(ms) = parse_date(at) else { return String::new() };
	match calendar_days(ms, now_ms) {
		..=0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		_ => {
			let (day, now) = (local_day(ms), local_day(now_ms));
			if day[..4] == now[..4] { month_day(&day) } else { format!("{}, {}", month_day(&day), &day[..4]) }
		}
	}
}

/// "3 of 4 right", and the problems solved with hints apart: "2 of 4 right, 1 solved with hints".
pub(crate) fn right_words(tally: Tally) -> String {
	let hinted = if tally.hinted > 0 { format!(", {} solved with hints", tally.hinted) } else { String::new() };
	format!("{} of {} right{hinted}", tally.right, tally.answered)
}

/// A fact's square in the grid.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cell {
	/// Answered, at its step of the ramp.
	Answered(usize),
	/// In a lesson, and not answered yet.
	Studied,
	NotStudied,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FactCell {
	pub(crate) cell: Cell,
	pub(crate) name: SharedString,
	/// "3 of 4 right" for an answered fact.
	pub(crate) right: Option<String>,
}

/// One square per fact: the answered ones first, then the studied ones, then the rest.
pub(crate) fn fact_cells(facts: &[Fact]) -> Vec<FactCell> {
	let mut cells: Vec<FactCell> = facts
		.iter()
		.map(|fact| {
			let counted = fact.tally;
			let cell = match (ramp_step(counted.rate), fact.in_lessons) {
				(Some(step), _) => Cell::Answered(step),
				(None, true) => Cell::Studied,
				(None, false) => Cell::NotStudied,
			};
			FactCell { right: matches!(cell, Cell::Answered(_)).then(|| right_words(counted)), cell, name: fact.name.clone() }
		})
		.collect();
	cells.sort_by_key(|cell| match cell.cell {
		Cell::Answered(_) => 0,
		Cell::Studied => 1,
		Cell::NotStudied => 2,
	});
	cells
}

/// The path's next topic and where it sits, "3 of 7"; the next three after it, or every other one
/// once shown all; and the count "Show all" names.
#[derive(Debug, PartialEq)]
pub(crate) struct PathView<'a> {
	pub(crate) count: Option<String>,
	/// Every topic is strong.
	pub(crate) all_strong: bool,
	pub(crate) next: Option<&'a PathTopic>,
	pub(crate) rows: Vec<&'a PathTopic>,
	pub(crate) show_all: Option<usize>,
}

pub(crate) fn path_view(path: &Path, shown_all: bool) -> PathView<'_> {
	let at = path.next_id.as_ref().and_then(|id| path.topics.iter().position(|topic| &topic.id == id));
	let total = path.topics.len();
	let all_strong = path.topics.iter().all(|topic| topic.status == gs_core::study::progress::TopicStatus::Strong);
	let from = at.map_or(0, |at| at + 1);
	let ahead: Vec<&PathTopic> = path.topics.iter().skip(from).take(PATH_ROWS_AHEAD).collect();
	let others: Vec<&PathTopic> = path.topics.iter().enumerate().filter(|(index, _)| Some(*index) != at).map(|(_, topic)| topic).collect();
	let left_out = others.len() > ahead.len();
	PathView {
		count: at.filter(|_| !all_strong).map(|at| format!("{} of {total}", at + 1)),
		all_strong,
		next: at.map(|at| &path.topics[at]),
		rows: if shown_all { others } else { ahead },
		show_all: (left_out && !shown_all).then_some(total),
	}
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;
	use gs_core::study::progress::TopicStatus;
	use gs_json::json;

	use super::*;
	use crate::records::progress::Count;

	/// A local moment in Nov 2026.
	fn at(day: u32, hour: u32) -> i64 {
		parse_date(&format!("2026-11-{day:02}T{hour:02}:00")).unwrap()
	}

	fn due(id: &str, day: u32, hour: u32) -> Deadline {
		Deadline::from_record(&json!({ "id": id, "name": id, "kind": "exam", "date": format!("2026-11-{day:02}"), "time": format!("{hour:02}:00") }))
	}

	fn level(level: u8, right: u32, answered: u32) -> Level {
		Level { level, target: f64::from(level) * 20., answered, right, rate: (answered > 0).then(|| f64::from(right) / f64::from(answered)) }
	}

	#[test]
	fn upcoming_keeps_what_is_still_ahead_soonest_first() {
		let (late, tonight, later, soon) = (due("late", 9, 9), due("tonight", 11, 21), due("later", 20, 9), due("soon", 12, 9));
		let undated = Deadline::from_record(&json!({ "id": "undated", "name": "undated" }));
		let open = [&late, &tonight, &later, &undated, &soon];
		assert_eq!(upcoming(&open, at(11, 12)).iter().map(|deadline| deadline.id.as_ref()).collect::<Vec<_>>(), ["tonight", "soon", "later", "undated"]);
		// Due at one moment, they go by name as today's localeCompare puts them, whatever the case.
		let (banana, apple) = (due("Banana", 12, 9), due("apple", 12, 9));
		assert_eq!(upcoming(&[&banana, &apple], at(11, 12)).iter().map(|deadline| deadline.id.as_ref()).collect::<Vec<_>>(), ["apple", "Banana"]);
	}

	#[test]
	fn now_shows_the_soonest_or_the_picked_one_while_it_is_ahead_or_ticked_done() {
		let (a, b, ticked) = (due("a", 12, 9), due("b", 13, 9), due("ticked", 12, 10));
		let ahead = [a.clone(), b.clone()];
		let shown = |picked: Option<&str>| shown_deadline(&ahead, &[&ticked], picked.map(SharedString::from).as_ref()).map(|(deadline, done)| (deadline.id, done));
		assert_eq!(shown(None), Some(("a".into(), false)));
		assert_eq!(shown(Some("b")), Some(("b".into(), false)));
		assert_eq!(shown(Some("ticked")), Some(("ticked".into(), true)), "one just ticked done stays, for Undo");
		assert_eq!(shown(Some("removed")), Some(("a".into(), false)));
		assert_eq!(shown_deadline(&[], &[], Some(&"a".into())), None);
	}

	#[test]
	fn next_goes_to_the_one_due_after_around_to_the_soonest_and_nowhere_with_no_other() {
		let (a, b, c) = (due("a", 12, 9), due("b", 13, 9), due("c", 14, 9));
		let ahead = [a.clone(), b.clone(), c.clone()];
		assert_eq!(deadline_after(&ahead, &a).map(|next| next.id.as_ref()), Some("b"));
		assert_eq!(deadline_after(&ahead, &c).map(|next| next.id.as_ref()), Some("a"));
		assert_eq!(deadline_after(std::slice::from_ref(&a), &a), None);
		let ticked = due("ticked", 12, 10);
		assert_eq!(deadline_after(&ahead, &ticked).map(|next| next.id.as_ref()), Some("b"), "from a ticked one, the one due after it");
		assert_eq!(deadline_after(&[], &ticked), None);
	}

	#[test]
	fn most_needed_is_the_lowest_rate_with_untested_as_0_and_ties_to_more_deadlines_then_the_name() {
		let topics = |list: &[(&str, Option<f64>)]| list.iter().map(|(id, rate)| json!({ "id": id, "name": id, "rate": rate })).collect::<Vec<_>>();
		let (hw, final_) = (topics(&[("sets", Some(0.6)), ("trees", Some(0.2))]), topics(&[("graphs", None)]));
		let needed = most_needed(&[("HW".into(), &hw), ("Final".into(), &final_)]).unwrap();
		assert_eq!((needed.topic_id.as_ref(), needed.deadlines), ("graphs", vec!["Final".into()]));
		let (hw, final_) = (topics(&[("b", Some(0.2)), ("a", Some(0.2))]), topics(&[("b", Some(0.2))]));
		let needed = most_needed(&[("HW".into(), &hw), ("Final".into(), &final_)]).unwrap();
		assert_eq!((needed.topic_id.as_ref(), needed.deadlines), ("b", vec!["HW".into(), "Final".into()]));
		assert_eq!(most_needed(&[("HW".into(), &hw)]).map(|needed| needed.topic_id), Some("a".into()));
		assert_eq!(most_needed(&[("HW".into(), &[])]), None);
	}

	#[test]
	fn names_are_joined_with_commas_and_and() {
		let names = |list: &[&str]| list.iter().map(|name| SharedString::from(*name)).collect::<Vec<_>>();
		assert_eq!([join_and(&names(&[])), join_and(&names(&["a"])), join_and(&names(&["a", "b"])), join_and(&names(&["a", "b", "c"]))], ["", "a", "a and b", "a, b and c"]);
	}

	#[test]
	fn only_a_sure_level_below_its_target_is_overconfident_and_the_takeaway_lists_them() {
		assert!(is_overconfident(&level(4, 7, 12)) && is_overconfident(&level(5, 5, 6)));
		assert!(!is_overconfident(&level(5, 6, 6)) && !is_overconfident(&level(4, 4, 5)), "exactly on target is fine");
		assert!(!is_overconfident(&level(2, 0, 4)) && !is_overconfident(&level(4, 0, 0)));
		let base = [level(1, 0, 0), level(2, 0, 0), level(3, 0, 0)];
		assert_eq!(takeaway(&[base.as_slice(), &[level(4, 1, 2), level(5, 1, 2)]].concat()).as_deref(), Some("At 4 and 5 you're right less often than you think."));
		assert_eq!(takeaway(&[base.as_slice(), &[level(4, 2, 2), level(5, 1, 2)]].concat()).as_deref(), Some("At 5 you're right less often than you think."));
		assert_eq!(takeaway(&[level(4, 2, 2), level(5, 2, 2)]), None);
		assert!(!has_calibration(&[level(1, 0, 0), level(5, 0, 0)]) && has_calibration(&[level(1, 0, 0), level(5, 0, 1)]));
		assert_eq!([level_words(&level(4, 6, 9)), level_words(&level(1, 0, 0))], ["Fairly sure: 6 of 9 right", "Guessing"]);
	}

	#[test]
	fn the_note_says_when_it_was_written_by_the_lesson() {
		let now = at(11, 12);
		assert_eq!([note_when(at(11, 9), now), note_when(at(10, 23), now), note_when(at(8, 12), now)], ["after today's lesson", "after yesterday's lesson", "after Sunday's lesson"]);
		assert_eq!(note_when(parse_date("2026-10-20T12:00").unwrap(), now), "after the Oct 20 lesson");
	}

	fn row(id: &str, updated_at: &str, unfinished: bool) -> LessonRow {
		LessonRow { chat_id: id.into(), title: id.into(), kind: "study".into(), updated_at: updated_at.to_owned(), unfinished, step: None, problems: None, stop_next: None, in_topic: None, answers: vec![], deadline_id: None }
	}

	#[test]
	fn lessons_split_newest_first_and_finished_ones_group_by_day() {
		let lessons = [row("old", "2026-10-25T10:00", false), row("going", "2026-11-11T08:00", true), row("today", "2026-11-11T09:00", false), row("mon", "2026-11-09T09:00", false), row("prev", "2026-11-03T09:00", false)];
		let (unfinished, finished) = split_lessons(&lessons);
		assert_eq!(unfinished.iter().map(|lesson| lesson.chat_id.as_ref()).collect::<Vec<_>>(), ["going"]);
		let groups: Vec<(String, Vec<&str>)> = day_groups(&finished, at(11, 12)).into_iter().map(|((name, _), rows)| (name, rows.iter().map(|lesson| lesson.chat_id.as_ref()).collect())).collect();
		let names = |name: &str, ids: &[&'static str]| (name.to_owned(), ids.to_vec());
		assert_eq!(groups, [names("Today", &["today"]), names("Monday", &["mon"]), names("Last week", &["prev"]), names("Earlier", &["old"])]);
	}

	#[test]
	fn a_days_group_keeps_its_key_when_the_day_turns_and_its_name_changes() {
		let lessons = [row("evening", "2026-11-11T21:00", false), row("prev", "2026-11-03T09:00", false)];
		let (_, finished) = split_lessons(&lessons);
		let keys = |now: i64| day_groups(&finished, now).into_iter().map(|(group, _)| group).collect::<Vec<_>>();
		let (tonight, tomorrow) = (keys(at(11, 22)), keys(at(12, 9)));
		assert_eq!((tonight[0].0.as_str(), tomorrow[0].0.as_str()), ("Today", "Yesterday"));
		assert_eq!(tonight[0].1, tomorrow[0].1, "the evening's group changed its key");
		assert_eq!(tomorrow[1], ("Last week".to_owned(), "Last week".to_owned()));
	}

	#[test]
	fn a_lessons_day_and_its_counts_read_as_today() {
		let now = at(17, 12);
		assert_eq!([day_word("2026-11-17T01:00", now), day_word("2026-11-16T23:00", now), day_word("2026-11-14T12:00", now)], ["Today", "Yesterday", "Nov 14"]);
		assert_eq!([day_word("2025-12-30T12:00", now), day_word("not a date", now)], ["Dec 30, 2025", ""]);
		let mut lesson = row("a", "", true);
		lesson.step = Some(Count { done: 2, total: 5 });
		assert_eq!(lesson_tip(&lesson).as_deref(), Some("Step 2 of 5"));
		lesson.problems = Some(Count { done: 2, total: 7 });
		assert_eq!(lesson_tip(&lesson).as_deref(), Some("2 of 7 problems done"));
		let answer = |outcome| crate::records::space_study::Answered { at: None, outcome, question: SharedString::default() };
		let finished = LessonRow { unfinished: false, answers: vec![answer(Outcome::Right), answer(Outcome::Wrong), answer(Outcome::Right)], ..row("b", "", false) };
		assert_eq!([lesson_tip(&finished), lesson_tip(&row("c", "", false))], [Some("2 of 3 right".to_owned()), None]);
	}

	#[test]
	fn one_hidden_row_is_shown_and_more_wait_behind_show_all() {
		assert_eq!([shown_rows(9, 8, false), shown_rows(10, 8, false), shown_rows(10, 8, true)], [(9, None), (8, Some(10)), (10, None)]);
		let mut lesson = row("a", "", true);
		lesson.step = Some(Count { done: 1, total: 3 });
		assert_eq!(lesson.blocks(), Some(Count { done: 1, total: 3 }));
		lesson.problems = Some(Count { done: 0, total: 0 });
		assert_eq!(lesson.blocks(), None, "problems with none posted are no blocks");
	}

	#[test]
	fn a_fact_is_colored_by_its_rate_and_the_grid_puts_answered_then_studied_then_the_rest() {
		let tally = |outcomes: &[&str]| Tally::of(&outcomes.iter().map(|outcome| json!({ "outcome": *outcome })).collect::<Vec<_>>());
		let fact = |name: &str, in_lessons: bool, outcomes: &[&str]| Fact { name: name.into(), in_lessons, tally: tally(outcomes) };
		let cells = fact_cells(&[fact("unseen", false, &[]), fact("studied", true, &[]), fact("wrong", true, &["wrong"]), fact("right", false, &["right", "right", "right", "wrong"])]);
		assert_eq!(cells.iter().map(|cell| cell.cell.clone()).collect::<Vec<_>>(), [Cell::Answered(0), Cell::Answered(3), Cell::Studied, Cell::NotStudied]);
		assert_eq!(cells[1].right.as_deref(), Some("3 of 4 right"));
		assert_eq!(right_words(tally(&["right", "hinted", "wrong", "dontKnow"])), "1 of 4 right, 1 solved with hints");
	}

	#[test]
	fn the_path_shows_its_next_topic_where_it_sits_and_the_three_after() {
		let topic = |id: &str, status: TopicStatus| PathTopic { id: id.into(), name: id.into(), covers: SharedString::default(), status };
		let topics = ["a", "b", "c", "d", "e", "f"].map(|id| topic(id, if id == "a" { TopicStatus::Strong } else { TopicStatus::Weak })).to_vec();
		let path = Path { goal: "backend".into(), topics, next_id: Some("b".into()) };
		let view = path_view(&path, false);
		assert_eq!((view.count.as_deref(), view.next.map(|next| next.id.as_ref()), view.show_all), (Some("2 of 6"), Some("b"), Some(6)));
		assert_eq!(view.rows.iter().map(|row| row.id.as_ref()).collect::<Vec<_>>(), ["c", "d", "e"]);
		assert_eq!(path_view(&path, true).rows.len(), 5);
		let strong = Path { next_id: None, topics: vec![topic("a", TopicStatus::Strong)], ..path };
		let view = path_view(&strong, false);
		assert_eq!((view.all_strong, view.count, view.next), (true, None, None));
	}
}
