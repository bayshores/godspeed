//! Home's picks, ported from today's browser (`home-page-model.ts`) with its tests: Home's lists,
//! which deadline the first starter row holds, and the words of a deadline's card and its key.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_base::text::capitalized;
use gs_base::time::{self, parse_date};
use gs_core::spaces::today_note::{clock_label, day_label, local_day};
use gs_core::study::deadline_plan::plan_days;
use gs_core::study::homework::has_problems;

use super::lesson::stop_line;
use super::time_left::calendar_days;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::progress::DeadlineProgress;

/// The week is today and the six days after it; a deadline further away is Later.
const WEEK_AFTER_TODAY: i64 = 6;

const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTH_NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Due within the week, or overdue.
pub(crate) fn due_this_week(deadline: &Deadline, now_ms: i64) -> bool {
	deadline.due_ms.is_some_and(|due| day_in_week(due, now_ms))
}

/// `due_ms` is on today, a day of the six after it, or before today.
pub(crate) fn day_in_week(due_ms: i64, now_ms: i64) -> bool {
	calendar_days(now_ms, due_ms) <= WEEK_AFTER_TODAY
}

/// Home's three lists of deadlines, each soonest first.
pub(crate) struct HomeLists<'a> {
	/// Open, due within the week or overdue.
	pub(crate) today: Vec<&'a Deadline>,
	/// Ticked done today.
	pub(crate) done: Vec<&'a Deadline>,
	/// Open, due after the week, or with no day.
	pub(crate) later: Vec<&'a Deadline>,
}

pub(crate) fn home_lists(lists: &Deadlines, now_ms: i64) -> HomeLists<'_> {
	let (today, later) = lists.open.iter().partition(|deadline| due_this_week(deadline, now_ms));
	HomeLists { today, done: lists.done_on(now_ms), later }
}

/// What Home says in the week's place when no open space has a deadline or an outline: today's
/// sentence, with "Deadlines" said, since no heading above it does.
pub(crate) fn no_deadlines_line(teacher: &str) -> String {
	format!("No deadlines yet. {teacher} can add them from your files.")
}

/// The local weekday of `ms`, "Friday".
pub(crate) fn weekday(ms: i64) -> &'static str {
	DAY_NAMES[usize::try_from(time::local(ms).weekday().to_sunday_zero_offset()).unwrap_or(0)]
}

/// Noon on `day`, YYYY-MM-DD, which is on that day whatever the clock does that night.
fn noon(day: &str) -> Option<i64> {
	parse_date(&format!("{day}T12:00"))
}

/// "Nov 29" for 2026-11-29.
pub(crate) fn month_day(day: &str) -> String {
	noon(day).map(time::local).map(|local| format!("{} {}", &MONTH_NAMES[usize::try_from(local.month() - 1).unwrap_or(0)][..3], local.day())).unwrap_or_default()
}

/// "Sunday Nov 29" for 2026-11-29.
fn long_day(day: &str) -> String {
	noon(day).map(|ms| format!("{} {}", weekday(ms), month_day(day))).unwrap_or_default()
}

/// What a deadline that is not handed in is called in "the test is on".
fn event_word(kind: &str) -> &'static str {
	match kind {
		"quiz" => "quiz",
		"interview" => "interview",
		_ => "test",
	}
}

/// When an open deadline is due, after its space: "due Friday", "the test is on Tuesday at 7:00
/// PM", "due Sunday Nov 29" after the week, "was due Tue Oct 27". `short` drops "the test is on".
pub(crate) fn due_words(deadline: &Deadline, now_ms: i64, short: bool) -> String {
	let Some(due) = deadline.due_ms else { return String::new() };
	if due <= now_ms {
		return format!("was due {}", if deadline.date.is_empty() { String::new() } else { day_label(&deadline.date) });
	}
	let days = calendar_days(now_ms, due);
	let day = match days {
		0 => "today".to_owned(),
		1 => "tomorrow".to_owned(),
		_ if days > WEEK_AFTER_TODAY => long_day(&deadline.date),
		_ => weekday(due).to_owned(),
	};
	let at = deadline.time.as_deref().map(|time| format!(" at {}", clock_label(time))).unwrap_or_default();
	if has_problems(&deadline.kind) {
		format!("due {day}{at}")
	} else if short {
		format!("{day}{at}")
	} else {
		format!("the {} is {}{day}{at}", event_word(&deadline.kind), if days > 1 { "on " } else { "" })
	}
}

/// How far a deadline is: "2 of 7 problems done", or "19% ready" for one with no problems.
pub(crate) fn progress_words(progress: &DeadlineProgress) -> Option<String> {
	match (progress.problems, progress.ready) {
		(Some(problems), _) => Some(format!("{} of {} problems done", problems.done, problems.total)),
		(None, Some(ready)) => Some(format!("{}% ready", (ready * 100.).round())),
		(None, None) => None,
	}
}

/// A deadline's card: what to do as its title, the one line under it, how far, and its main key.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardWords {
	pub(crate) title: SharedString,
	/// "CSE 21, Thursday at 7:00 PM. 3 topics left today."
	pub(crate) line: String,
	/// "40% ready", "2 of 7 problems done".
	pub(crate) ready: Option<String>,
	/// None once it is done.
	pub(crate) key: Option<MainKey>,
}

/// The card's words. Homework and projects say how far they are; a test or quiz says where its
/// Study session stopped, the topic it is in the middle of, how many topics are left today, or
/// that nothing more is planned today. One ticked done says only its space and when. On the
/// space's own page (`in_space`) the line leaves the space's name out.
pub(crate) fn next_card(deadline: &Deadline, done: bool, progress: Option<&DeadlineProgress>, now_ms: i64, in_space: bool) -> CardWords {
	let due = due_words(deadline, now_ms, true);
	let when = if in_space { capitalized(&due) } else { format!("{}, {due}", deadline.space_name) };
	let title = deadline.name.clone();
	if done {
		return CardWords { title, line: when, ready: None, key: None };
	}
	let ready = progress.and_then(progress_words);
	if has_problems(&deadline.kind) {
		return CardWords { title, line: when, ready, key: Some(MainKey::WorkOnIt) };
	}
	let session = progress.filter(|p| p.continue_study.is_some());
	let where_ = session.and_then(|p| p.continue_next.as_ref().map(|next| capitalized(&stop_line(next))).or_else(|| p.continue_in.as_ref().map(|topic| format!("In the middle of {topic}."))));
	let topics = progress.map_or(0, |p| plan_days(&local_day(now_ms), &p.date, &p.topics).first().map_or(0, |day| day["topics"].items().len()));
	let left = where_.or_else(|| match topics {
		0 if nothing_more_today(progress, now_ms) => Some("Nothing more is planned today.".to_owned()),
		0 => None,
		1 => Some("1 topic left today.".to_owned()),
		n => Some(format!("{n} topics left today.")),
	});
	let line = left.map_or_else(|| when.clone(), |left| format!("{when}. {left}"));
	CardWords { title, line, ready, key: Some(if session.is_some() { MainKey::Continue } else { MainKey::Study }) }
}

/// Its Study session reached its end today and today's plan has no topic left, as a moved
/// deadline can give today a topic again.
fn nothing_more_today(progress: Option<&DeadlineProgress>, now_ms: i64) -> bool {
	progress.is_some_and(|p| p.study_ended_today && plan_days(&local_day(now_ms), &p.date, &p.topics).first().is_none_or(|day| day["topics"].items().is_empty()))
}

/// The deadline the first starter row holds: a session stopped before today, else the soonest. A
/// session that stopped today, or ended today with nothing more planned, is passed over, so with
/// no other deadline there is none. `deadlines` are soonest first.
pub(crate) fn main_row_id(deadlines: &[&Deadline], progress: &HashMap<&str, &DeadlineProgress>, now_ms: i64) -> Option<SharedString> {
	let today = local_day(now_ms);
	let stop_day = |deadline: &Deadline| progress.get(deadline.id.as_ref()).and_then(|p| p.continue_study.flatten()).map(local_day);
	if let Some(stopped) = deadlines.iter().find(|deadline| stop_day(deadline).is_some_and(|day| day < today)) {
		return Some(stopped.id.clone());
	}
	let fresh = |deadline: &&&Deadline| stop_day(deadline).as_ref() != Some(&today) && !nothing_more_today(progress.get(deadline.id.as_ref()).copied(), now_ms);
	deadlines.iter().find(fresh).map(|deadline| deadline.id.clone())
}

/// What a deadline's key does: "Work on it" works on an assignment's problems; the others study,
/// and "Continue" reopens an unfinished session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MainKey {
	Study,
	Continue,
	WorkOnIt,
}

impl MainKey {
	/// Today's words on the key.
	pub(crate) fn words(self) -> &'static str {
		match self {
			MainKey::Study => "Study",
			MainKey::Continue => "Continue",
			MainKey::WorkOnIt => "Work on it",
		}
	}
}

pub(crate) fn main_key(deadline: &Deadline, progress: Option<&DeadlineProgress>) -> MainKey {
	if has_problems(&deadline.kind) {
		MainKey::WorkOnIt
	} else if progress.is_some_and(|p| p.continue_study.is_some()) {
		MainKey::Continue
	} else {
		MainKey::Study
	}
}

/// A starter row's words: today's key word with the deadline's name, "Continue Midterm 2", and
/// "Work on PS4" for "Work on it".
pub(crate) fn starter_label(key: MainKey, name: &str) -> String {
	match key {
		MainKey::Study => format!("Study {name}"),
		MainKey::Continue => format!("Continue {name}"),
		MainKey::WorkOnIt => format!("Work on {name}"),
	}
}

/// Home's date, "Friday, November 27", or "Fri, Nov 27" on a narrow page.
pub(crate) fn date_words(now_ms: i64, short: bool) -> String {
	let local = time::local(now_ms);
	let day = weekday(now_ms);
	let month = MONTH_NAMES[usize::try_from(local.month() - 1).unwrap_or(0)];
	if short { format!("{}, {} {}", &day[..3], &month[..3], local.day()) } else { format!("{day}, {month} {}", local.day()) }
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;
	use gs_json::{Json, json};

	use super::*;

	/// Wed Nov 11 2026, 2:32 PM local.
	fn now() -> i64 {
		parse_date("2026-11-11T14:32").unwrap()
	}

	fn at(id: &str, kind: &str, date: &str, time: Option<&str>) -> Deadline {
		let due = parse_date(&format!("{date}T{}", time.unwrap_or("23:59")));
		Deadline { id: id.into(), space_id: "c21".into(), space_name: "CSE 21".into(), name: id.into(), kind: kind.into(), date: date.to_owned(), time: time.map(str::to_owned), due_ms: due, done_at: None }
	}

	fn deadline(id: &str, kind: &str, date: &str) -> Deadline {
		at(id, kind, date, None)
	}

	fn bare(date: &str) -> DeadlineProgress {
		DeadlineProgress {
			id: "x".into(),
			date: date.to_owned(),
			days_until: 0,
			done: false,
			has_files: false,
			topics: vec![],
			ready: None,
			problems: None,
			continue_study: None,
			continue_study_chat_id: None,
			continue_homework: None,
			continue_next: None,
			continue_in: None,
			study_ended_today: false,
			work_on_next: vec![],
		}
	}

	fn progress(id: &str, stopped: Option<&str>, ended_today: bool, topics: Vec<Json>) -> DeadlineProgress {
		let stop = stopped.map(|day| parse_date(&format!("{day}T12:00")));
		DeadlineProgress { id: id.into(), topics, continue_study: stop, study_ended_today: ended_today, ..bare("2026-11-17") }
	}

	fn pick(deadlines: &[&Deadline], progress: &[DeadlineProgress]) -> Option<String> {
		let by_id = progress.iter().map(|p| (p.id.as_ref(), p)).collect();
		main_row_id(deadlines, &by_id, now()).map(|id| id.to_string())
	}

	#[test]
	fn the_soonest_row() {
		let (quiz, hw, mid) = (deadline("quiz", "quiz", "2026-11-12"), deadline("hw", "homework", "2026-11-13"), deadline("mid", "exam", "2026-11-17"));
		assert_eq!(pick(&[&quiz, &hw, &mid], &[]).as_deref(), Some("quiz"));
		assert_eq!(pick(&[], &[]), None);
	}

	#[test]
	fn a_session_stopped_before_today_takes_it_and_one_stopped_today_never_does() {
		let (quiz, hw, mid) = (deadline("quiz", "quiz", "2026-11-12"), deadline("hw", "homework", "2026-11-13"), deadline("mid", "exam", "2026-11-17"));
		assert_eq!(pick(&[&quiz, &hw, &mid], &[progress("mid", Some("2026-11-01"), false, vec![])]).as_deref(), Some("mid"));
		assert_eq!(pick(&[&quiz, &hw, &mid], &[progress("mid", Some("2026-11-11"), false, vec![])]).as_deref(), Some("quiz"));
		assert_eq!(pick(&[&mid, &hw], &[progress("mid", Some("2026-11-11"), false, vec![])]).as_deref(), Some("hw"), "the stopped row stays off the card that day");
	}

	#[test]
	fn a_session_that_ended_today_stays_off_until_todays_plan_has_a_topic() {
		let (hw, mid) = (deadline("hw", "homework", "2026-11-13"), deadline("mid", "exam", "2026-11-17"));
		assert_eq!(pick(&[&mid, &hw], &[progress("mid", None, true, vec![])]).as_deref(), Some("hw"));
		let topics = vec![json!({ "id": "a", "name": "a", "rate": 0.2 })];
		assert_eq!(pick(&[&mid, &hw], &[progress("mid", None, true, topics)]).as_deref(), Some("mid"));
	}

	#[test]
	fn a_lone_row_that_stopped_or_ended_today_leaves_none() {
		let mid = deadline("mid", "exam", "2026-11-17");
		assert_eq!(pick(&[&mid], &[progress("mid", Some("2026-11-11"), false, vec![])]), None);
		assert_eq!(pick(&[&mid], &[progress("mid", None, true, vec![])]), None);
	}

	#[test]
	fn the_week_is_today_the_six_days_after_and_anything_overdue() {
		let due = |date: &str| due_this_week(&deadline("d", "exam", date), now());
		assert_eq!([due("2026-11-09"), due("2026-11-11"), due("2026-11-17"), due("2026-11-18")], [true, true, true, false]);
	}

	#[test]
	fn the_key_works_on_problems_continues_a_session_or_studies() {
		let stopped = progress("mid", Some("2026-11-10"), false, vec![]);
		assert_eq!(main_key(&deadline("hw", "homework", "2026-11-13"), Some(&stopped)), MainKey::WorkOnIt);
		assert_eq!(main_key(&deadline("mid", "exam", "2026-11-17"), Some(&stopped)), MainKey::Continue);
		assert_eq!(main_key(&deadline("quiz", "quiz", "2026-11-12"), None), MainKey::Study);
		assert_eq!([starter_label(MainKey::Continue, "Midterm 2"), starter_label(MainKey::WorkOnIt, "PS4")], ["Continue Midterm 2", "Work on PS4"]);
	}

	fn topics() -> Vec<Json> {
		[("a", Some(0.2)), ("b", None), ("c", None), ("s", Some(1.))].map(|(id, rate)| json!({ "id": id, "name": id, "rate": rate })).to_vec()
	}

	#[test]
	fn a_tests_card_names_its_space_and_day_with_the_topics_left_today_how_ready_and_study() {
		let mut quiz = deadline("Quiz 2", "quiz", "2026-11-13");
		quiz.space_name = "Linear Algebra".into();
		let ready = DeadlineProgress { date: "2026-11-13".to_owned(), topics: topics(), ready: Some(0.4), ..bare("") };
		assert_eq!(next_card(&quiz, false, Some(&ready), now(), false), CardWords { title: "Quiz 2".into(), line: "Linear Algebra, Friday. 2 topics left today.".to_owned(), ready: Some("40% ready".to_owned()), key: Some(MainKey::Study) });
		let one = DeadlineProgress { date: "2026-11-11".to_owned(), topics: topics()[..1].to_vec(), ..bare("") };
		assert_eq!(next_card(&quiz, false, Some(&one), now(), false).line, "Linear Algebra, Friday. 1 topic left today.");
	}

	#[test]
	fn with_nothing_to_plan_or_no_progress_yet_only_the_space_and_when() {
		let quiz = at("Quiz 2", "quiz", "2026-11-12", Some("09:00"));
		assert_eq!(next_card(&quiz, false, None, now(), false), CardWords { title: "Quiz 2".into(), line: "CSE 21, tomorrow at 9:00 AM".to_owned(), ready: None, key: Some(MainKey::Study) });
		let strong = DeadlineProgress { topics: topics()[3..].to_vec(), ..bare("2026-11-17") };
		assert_eq!(next_card(&quiz, false, Some(&strong), now(), false).line, "CSE 21, tomorrow at 9:00 AM");
		let mut onsite = at("Onsite interview", "interview", "2026-11-17", Some("14:00"));
		onsite.space_name = "Larkspur".into();
		assert_eq!(next_card(&onsite, false, None, now(), false).line, "Larkspur, Tuesday at 2:00 PM");
		assert_eq!(next_card(&deadline("Final", "exam", "2026-12-08"), false, None, now(), false).line, "CSE 21, Tuesday Dec 8", "after the week, the date");
	}

	#[test]
	fn an_unfinished_session_continues_and_says_where_it_is() {
		let mid = deadline("Midterm", "exam", "2026-11-17");
		let stopped = DeadlineProgress { topics: topics(), continue_study: Some(parse_date("2026-11-10T12:00:00.000Z")), continue_next: Some("Eigenvalues".into()), ..bare("2026-11-17") };
		assert_eq!(next_card(&mid, false, Some(&stopped), now(), false), CardWords { title: "Midterm".into(), line: "CSE 21, Tuesday. Eigenvalues is next.".to_owned(), ready: None, key: Some(MainKey::Continue) });
		let lower = DeadlineProgress { continue_next: Some("eigenvalues".into()), ..stopped };
		assert_eq!(next_card(&mid, false, Some(&lower), now(), false).line, "CSE 21, Tuesday. Eigenvalues is next.", "the line starts with a capital, as today's sentence() writes it");
		let in_topic = DeadlineProgress { continue_study: Some(None), continue_in: Some("Determinants".into()), ..bare("2026-11-17") };
		assert_eq!(next_card(&mid, false, Some(&in_topic), now(), false).line, "CSE 21, Tuesday. In the middle of Determinants.");
		let plain = DeadlineProgress { continue_study: Some(None), ..bare("2026-11-17") };
		let card = next_card(&mid, false, Some(&plain), now(), false);
		assert_eq!((card.line.as_str(), card.key), ("CSE 21, Tuesday", Some(MainKey::Continue)));
	}

	#[test]
	fn a_session_that_ended_today_with_nothing_more_says_so_and_a_topic_moved_onto_today_counts() {
		let mid = deadline("Midterm", "exam", "2026-11-17");
		let ended = DeadlineProgress { study_ended_today: true, ..bare("2026-11-17") };
		assert_eq!(next_card(&mid, false, Some(&ended), now(), false).line, "CSE 21, Tuesday. Nothing more is planned today.");
		assert_eq!(next_card(&mid, false, Some(&ended), now(), true).line, "Tuesday. Nothing more is planned today.", "on the space's page, without its name");
		let moved = DeadlineProgress { study_ended_today: true, topics: topics(), ..bare("2026-11-17") };
		assert_eq!(next_card(&mid, false, Some(&moved), now(), false).line, "CSE 21, Tuesday. 1 topic left today.");
	}

	#[test]
	fn homework_and_projects_work_on_it_with_when_and_how_far_and_one_done_has_no_key() {
		let hw = deadline("PS4", "homework", "2026-11-13");
		let two = DeadlineProgress { problems: Some(crate::records::progress::Count { done: 2, total: 7 }), ..bare("2026-11-13") };
		assert_eq!(next_card(&hw, false, Some(&two), now(), false), CardWords { title: "PS4".into(), line: "CSE 21, due Friday".to_owned(), ready: Some("2 of 7 problems done".to_owned()), key: Some(MainKey::WorkOnIt) });
		let lab = DeadlineProgress { ready: Some(0.58), ..bare("2026-11-13") };
		assert_eq!(next_card(&deadline("Lab", "project", "2026-11-13"), false, Some(&lab), now(), false).ready.as_deref(), Some("58% ready"));
		assert_eq!(next_card(&deadline("PS3", "homework", "2026-11-09"), false, None, now(), false).line, "CSE 21, was due Mon Nov 9");
		assert_eq!(next_card(&hw, true, Some(&two), now(), false), CardWords { title: "PS4".into(), line: "CSE 21, due Friday".to_owned(), ready: None, key: None });
	}

	#[test]
	fn the_long_due_words_name_what_a_test_is() {
		let words = |d: &Deadline| due_words(d, now(), false);
		assert_eq!(words(&at("Quiz 2", "quiz", "2026-11-13", Some("17:00"))), "the quiz is on Friday at 5:00 PM");
		assert_eq!(words(&deadline("Midterm", "exam", "2026-11-12")), "the test is tomorrow");
		assert_eq!(words(&deadline("project", "project", "2026-11-29")), "due Sunday Nov 29");
		assert_eq!(month_day("2026-12-08"), "Dec 8");
	}

	#[test]
	fn the_lists_split_the_week_from_later_and_keep_the_ones_done_today() {
		let open = [json!({ "id": "soon", "date": "2026-11-12" }), json!({ "id": "far", "date": "2026-12-12" }), json!({ "id": "someday" })];
		let done = [json!({ "id": "ticked", "date": "2026-11-13", "doneAt": "2026-11-11T09:00" }), json!({ "id": "yesterday", "date": "2026-11-13", "doneAt": "2026-11-10T22:00" })];
		let lists = Deadlines::from_lists(&open, &done, &[]);
		let home = home_lists(&lists, now());
		let ids = |list: &[&Deadline]| list.iter().map(|d| d.id.to_string()).collect::<Vec<_>>();
		assert_eq!((ids(&home.today), ids(&home.done), ids(&home.later)), (vec!["soon".to_owned()], vec!["ticked".to_owned()], vec!["far".to_owned(), "someday".to_owned()]));
		assert_eq!(no_deadlines_line("Halley"), "No deadlines yet. Halley can add them from your files.");
	}

	#[test]
	fn the_date_in_full_and_short() {
		assert_eq!(date_words(now(), false), "Wednesday, November 11");
		assert_eq!(date_words(now(), true), "Wed, Nov 11");
	}
}
