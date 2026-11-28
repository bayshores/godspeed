//! Home's picks, ported from today's browser (`home-page-model.ts`) with its tests: which deadline
//! the first starter row holds, and what its key says.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_base::time;
use gs_core::spaces::today_note::local_day;
use gs_core::study::deadline_plan::plan_days;
use gs_core::study::homework::has_problems;

use super::time_left::calendar_days;
use crate::records::deadlines::Deadline;
use crate::records::progress::DeadlineProgress;

/// The week is today and the six days after it; a deadline further away is Later.
const WEEK_AFTER_TODAY: i64 = 6;

const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTH_NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Due within the week, or overdue.
pub(crate) fn due_this_week(deadline: &Deadline, now_ms: i64) -> bool {
	deadline.due_ms.is_some_and(|due| calendar_days(now_ms, due) <= WEEK_AFTER_TODAY)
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
	let day = DAY_NAMES[usize::try_from(local.weekday().to_sunday_zero_offset()).unwrap_or(0)];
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

	fn deadline(id: &str, kind: &str, date: &str) -> Deadline {
		Deadline { id: id.into(), space_id: "c21".into(), name: id.into(), kind: kind.into(), due_ms: parse_date(&format!("{date}T23:59")) }
	}

	fn progress(id: &str, stopped: Option<&str>, ended_today: bool, topics: Vec<Json>) -> DeadlineProgress {
		let stop = stopped.map(|day| parse_date(&format!("{day}T12:00")));
		DeadlineProgress { id: id.into(), date: "2026-11-17".to_owned(), topics, continue_study: stop, study_ended_today: ended_today }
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

	#[test]
	fn the_date_in_full_and_short() {
		assert_eq!(date_words(now(), false), "Wednesday, November 11");
		assert_eq!(date_words(now(), true), "Wed, Nov 11");
	}
}
