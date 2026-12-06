//! Space progress helpers: upcoming deadlines, path layout, fact cells, day wording, and tally wording.

use gpui_kit::SharedString;
use gs_base::locale;
use gs_base::time::parse_date;
use gs_core::spaces::today_note::local_day;
use gs_core::study::Tally;
use gs_core::study::progress::ramp_step;

use super::home::month_day;
use super::time_left::calendar_days;
use crate::records::deadlines::Deadline;
use crate::records::space_study::{Fact, Path, PathTopic};

/// What each confidence level means, in the learner's words, 1 first.
pub(crate) const CONFIDENCE_WORDS: [&str; 5] = ["Guessing", "Unsure", "Somewhat sure", "Fairly sure", "Certain"];
/// Rows of the path shown after its next topic until "Show all".
const PATH_ROWS_AHEAD: usize = 3;
/// What the path keys ask the teacher.
pub(crate) const PATH_LINE: &str = "Build me a path to a goal";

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

/// The deadline shown: the picked one while it is still ahead or is ticked done, else the soonest
/// ahead; none with none.
pub(crate) fn shown_deadline(upcoming: &[Deadline], done: &[&Deadline], picked: Option<&SharedString>) -> Option<(Deadline, bool)> {
	let ahead = picked.and_then(|id| upcoming.iter().find(|deadline| &deadline.id == id)).map(|deadline| (deadline.clone(), false));
	let ticked = || picked.and_then(|id| done.iter().find(|deadline| &deadline.id == id)).map(|deadline| ((*deadline).clone(), true));
	ahead.or_else(ticked).or_else(|| upcoming.first().map(|deadline| (deadline.clone(), false)))
}

/// "a", "a and b", "a, b and c".
pub(crate) fn join_and(names: &[SharedString]) -> String {
	match names {
		[] => String::new(),
		[one] => one.to_string(),
		[rest @ .., last] => format!("{} and {last}", rest.iter().map(SharedString::as_ref).collect::<Vec<_>>().join(", ")),
	}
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
	/// Answered, at its step of the ramp.
	Answered(usize),
	/// In a lesson, and not answered yet.
	Studied,
	NotStudied,
}

/// One square per fact: the answered ones first, then the studied ones, then the rest.
pub(crate) fn fact_cells(facts: &[Fact]) -> Vec<Cell> {
	let mut cells: Vec<Cell> = facts
		.iter()
		.map(|fact| match (ramp_step(fact.tally.rate), fact.in_lessons) {
			(Some(step), _) => Cell::Answered(step),
			(None, true) => Cell::Studied,
			(None, false) => Cell::NotStudied,
		})
		.collect();
	cells.sort_by_key(|cell| match cell {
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

	/// A local moment in Nov 2026.
	fn at(day: u32, hour: u32) -> i64 {
		parse_date(&format!("2026-11-{day:02}T{hour:02}:00")).unwrap()
	}

	fn due(id: &str, day: u32, hour: u32) -> Deadline {
		Deadline::from_record(&json!({ "id": id, "name": id, "kind": "exam", "date": format!("2026-11-{day:02}"), "time": format!("{hour:02}:00") }))
	}

	#[test]
	fn upcoming_keeps_what_is_still_ahead_soonest_first() {
		let (late, tonight, later, soon) = (due("late", 9, 9), due("tonight", 11, 21), due("later", 20, 9), due("soon", 12, 9));
		let undated = Deadline::from_record(&json!({ "id": "undated", "name": "undated" }));
		let open = [&late, &tonight, &later, &undated, &soon];
		assert_eq!(upcoming(&open, at(11, 12)).iter().map(|deadline| deadline.id.as_ref()).collect::<Vec<_>>(), ["tonight", "soon", "later", "undated"]);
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
	fn names_are_joined_with_commas_and_and() {
		let names = |list: &[&str]| list.iter().map(|name| SharedString::from(*name)).collect::<Vec<_>>();
		assert_eq!([join_and(&names(&[])), join_and(&names(&["a"])), join_and(&names(&["a", "b"])), join_and(&names(&["a", "b", "c"]))], ["", "a", "a and b", "a, b and c"]);
	}

	#[test]
	fn a_lessons_day_reads_clearly() {
		let now = at(17, 12);
		assert_eq!([day_word("2026-11-17T01:00", now), day_word("2026-11-16T23:00", now), day_word("2026-11-14T12:00", now)], ["Today", "Yesterday", "Nov 14"]);
		assert_eq!([day_word("2025-12-30T12:00", now), day_word("not a date", now)], ["Dec 30, 2025", ""]);
	}

	#[test]
	fn a_fact_is_colored_by_its_rate_and_the_grid_puts_answered_then_studied_then_the_rest() {
		let tally = |outcomes: &[&str]| Tally::of(&outcomes.iter().map(|outcome| json!({ "outcome": *outcome })).collect::<Vec<_>>());
		let fact = |name: &str, in_lessons: bool, outcomes: &[&str]| Fact { name: name.into(), in_lessons, tally: tally(outcomes) };
		let cells = fact_cells(&[fact("unseen", false, &[]), fact("studied", true, &[]), fact("wrong", true, &["wrong"]), fact("right", false, &["right", "right", "right", "wrong"])]);
		assert_eq!(cells, [Cell::Answered(0), Cell::Answered(3), Cell::Studied, Cell::NotStudied]);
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
