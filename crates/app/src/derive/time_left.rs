//! Time left to a deadline in words.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::SharedString;
use gs_base::time::{DAY_MS, HOUR_MS, MINUTE_MS, local, parse_date};
use gs_core::spaces::today_note::local_day;
use gs_core::study::progress::{days_between, days_to_write, minutes_to_write};

use crate::records::deadlines::Deadline;

/// Calendar days from `from_ms`'s local day to `to_ms`'s.
pub(crate) fn calendar_days(from_ms: i64, to_ms: i64) -> i64 {
	days_between(&local_day(from_ms), &local_day(to_ms))
}

/// The count and its unit: whole days left, hours on the last day, minutes in the last hour.
/// Once it is due, the same count of how late it is ("2", "days late").
fn count_left(due_ms: i64, now_ms: i64) -> (String, String) {
	let late = due_ms <= now_ms;
	let (from, to) = if late { (due_ms, now_ms) } else { (now_ms, due_ms) };
	let gap = to - from;
	let count = |n: i64, one: &str, many: &str| (n.to_string(), format!("{}{}", if n == 1 { one } else { many }, if late { " late" } else { "" }));
	if let Some(days) = days_to_write(gap, calendar_days(from, to)) {
		count(days, "day", "days")
	} else if gap >= HOUR_MS {
		count(gap / HOUR_MS, "hour", "hours")
	} else {
		count(minutes_to_write(gap), "min", "min")
	}
}

/// "in 2 days", "in 5 hours", or "2 days late": the long form written beside a deadline.
pub(crate) fn long(due_ms: i64, now_ms: i64) -> String {
	let (count, unit) = count_left(due_ms, now_ms);
	if due_ms <= now_ms { format!("{count} {unit}") } else { format!("in {count} {unit}") }
}

/// A deadline's day in a line or a row: "today", "tomorrow", "in 3 days", or once missed "3 days
/// late".
pub(crate) fn day_words(due_ms: i64, now_ms: i64) -> String {
	if due_ms <= now_ms {
		return long(due_ms, now_ms);
	}
	match days_words(due_ms, now_ms) {
		days if days.ends_with("days") => format!("in {days}"),
		day => day,
	}
}

/// The calendar days to a deadline as bare words, as its space's tab shows them: "today",
/// "tomorrow" or "3 days".
fn days_words(due_ms: i64, now_ms: i64) -> String {
	match calendar_days(now_ms, due_ms) {
		..=0 => "today".to_owned(),
		1 => "tomorrow".to_owned(),
		days => format!("{days} days"),
	}
}

/// A space's nearest open deadline still to come: which deadline it is, and how near in
/// `days_words` ("3 days").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NearestDays {
	pub(crate) deadline: SharedString,
	pub(crate) words: SharedString,
}

/// Each space's nearest open deadline still to come, by the space's id. A late deadline is left
/// out: the tab says how near the next one is. Of two due together it names the first in the list,
/// as `nearest_at` does, so the space's page and its tab mean the same one.
pub(crate) fn nearest_days(open: &[Deadline], now_ms: i64) -> HashMap<SharedString, NearestDays> {
	let mut nearest: HashMap<SharedString, (i64, &SharedString)> = HashMap::new();
	for (deadline, due) in open.iter().filter_map(|deadline| Some((deadline, deadline.due_ms.filter(|due| *due > now_ms)?))) {
		nearest.entry(deadline.space_id.clone()).and_modify(|soonest| if due < soonest.0 { *soonest = (due, &deadline.id) }).or_insert((due, &deadline.id));
	}
	nearest.into_iter().map(|(space, (due, deadline))| (space, NearestDays { deadline: deadline.clone(), words: days_words(due, now_ms).into() })).collect()
}

/// The next local midnight after `now_ms`. Noon plus a day is always the next day, however a
/// daylight-saving change moves the clock.
fn next_midnight(now_ms: i64) -> i64 {
	let tomorrow = parse_date(&format!("{}T12:00", local_day(now_ms))).map(|noon| local_day(noon + DAY_MS));
	// A day `local_day` wrote always parses; one day on is the nearest guess if it did not.
	tomorrow.and_then(|day| parse_date(&format!("{day}T00:00"))).unwrap_or(now_ms + DAY_MS)
}

/// When the words `long` gives for any of `dues`, or the date, next change: the next local
/// midnight, when the last day before a deadline starts, and within a day either side of one, its
/// next whole minute counted from the due moment, a millisecond past it, since every count in hours
/// and minutes changes just after such a minute.
pub(crate) fn next_wake(dues: &[i64], now_ms: i64) -> i64 {
	let changes = dues.iter().filter_map(|&due| {
		if due - now_ms > DAY_MS {
			Some(due - DAY_MS + 1)
		} else if now_ms - due < DAY_MS {
			Some(now_ms + MINUTE_MS - (now_ms - due - 1).rem_euclid(MINUTE_MS))
		} else {
			None
		}
	});
	changes.fold(next_midnight(now_ms), i64::min)
}

/// How long to wait before looking at the clock again on the way to `next_change`: a minute at
/// most, since a wait stands still while the Mac sleeps, and never nothing.
pub(crate) fn clock_step(next_change: i64, now_ms: i64) -> Duration {
	Duration::from_millis((next_change - now_ms).clamp(1, MINUTE_MS).unsigned_abs())
}

/// The learner's day and how far their clock is from UTC. When either is another one, what was
/// read for this one is out of date: reads count days, and turn a deadline's local time into a
/// moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalDay {
	day: String,
	utc_offset_s: i32,
}

impl LocalDay {
	pub(crate) fn at(now_ms: i64) -> LocalDay {
		LocalDay { day: local_day(now_ms), utc_offset_s: local(now_ms).offset().seconds() }
	}
}

/// Which of `open`, a space's open deadlines in the order they are due, its page names first: the
/// nearest still to come, or with every one missed the first of them.
pub(crate) fn nearest_at(open: &[&Deadline], now_ms: i64) -> Option<usize> {
	open.iter().position(|deadline| deadline.due_ms.is_some_and(|due| due > now_ms)).or((!open.is_empty()).then_some(0))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A local moment in November 2026.
	fn at(day: u32, hour: u32, minute: u32) -> i64 {
		parse_date(&format!("2026-11-{day:02}T{hour:02}:{minute:02}")).unwrap()
	}

	/// Wed Nov 11 2026, 2:32 PM local, as the browser's tests have it.
	fn now() -> i64 {
		at(11, 14, 32)
	}

	fn left(due: i64) -> (String, String) {
		count_left(due, now())
	}

	fn pair(count: &str, unit: &str) -> (String, String) {
		(count.to_owned(), unit.to_owned())
	}

	#[test]
	fn whole_calendar_days_while_more_than_24_hours_are_left() {
		assert_eq!(left(at(17, 23, 59)), pair("6", "days"));
		assert_eq!(left(at(12, 23, 59)), pair("1", "day"));
	}

	#[test]
	fn hours_on_the_last_day_minutes_in_the_last_hour() {
		assert_eq!(left(at(11, 19, 40)), pair("5", "hours"));
		assert_eq!(left(at(11, 15, 40)), pair("1", "hour"));
		assert_eq!(left(at(11, 14, 44)), pair("12", "min"));
	}

	#[test]
	fn once_due_how_late_in_the_same_units() {
		assert_eq!(left(now()), pair("1", "min late"));
		assert_eq!(left(now() - 3 * HOUR_MS - MINUTE_MS), pair("3", "hours late"));
		assert_eq!(left(at(9, 23, 59)), pair("2", "days late"));
		assert_eq!(left(at(10, 9, 0)), pair("1", "day late"));
	}

	#[test]
	fn the_long_form_says_in_before_a_count_still_to_come() {
		assert_eq!(long(at(13, 23, 59), now()), "in 2 days");
		assert_eq!(long(at(9, 23, 59), now()), "2 days late");
	}

	#[test]
	fn a_line_says_today_tomorrow_or_in_so_many_days_and_how_late_once_missed() {
		assert_eq!(day_words(at(11, 19, 40), now()), "today");
		assert_eq!(day_words(at(12, 9, 0), now()), "tomorrow");
		assert_eq!(day_words(at(14, 9, 0), now()), "in 3 days");
		assert_eq!(day_words(at(9, 23, 59), now()), "2 days late");
	}

	fn quiz(id: &str, space: &str, due: i64) -> Deadline {
		Deadline {
			id: id.to_owned().into(),
			space_id: space.to_owned().into(),
			space_name: space.to_owned().into(),
			name: "Quiz".into(),
			kind: "exam".into(),
			date: String::new(),
			time: None,
			due_ms: Some(due),
			done_at: None,
		}
	}

	#[test]
	fn of_two_due_together_a_tab_means_the_one_its_space_names() {
		let open = [quiz("ddl_b", "a", at(14, 9, 0)), quiz("ddl_a", "a", at(14, 9, 0))];
		let named = nearest_at(&open.iter().collect::<Vec<_>>(), now()).map(|index| open[index].id.clone());
		assert_eq!(named.as_deref(), Some("ddl_b"), "the first in the list");
		assert_eq!(nearest_days(&open, now()).get("a").map(|days| days.deadline.clone()), named);
	}

	#[test]
	fn a_tab_says_how_many_calendar_days_to_its_spaces_nearest_deadline_still_to_come() {
		let deadline = |space: &str, due: i64| quiz(&format!("{space}-{due}"), space, due);
		let open = [deadline("a", at(17, 9, 0)), deadline("a", at(14, 9, 0)), deadline("b", at(12, 9, 0)), deadline("c", at(11, 20, 0)), deadline("d", at(10, 9, 0))];
		let days = nearest_days(&open, now());
		let word = |space: &str| days.get(space).map(|days| days.words.to_string());
		assert_eq!(word("a").as_deref(), Some("3 days"), "the nearest of two");
		assert_eq!(days.get("a").map(|days| days.deadline.to_string()), Some(format!("a-{}", at(14, 9, 0))), "the days name the nearest deadline");
		assert_eq!(word("b").as_deref(), Some("tomorrow"));
		assert_eq!(word("c").as_deref(), Some("today"));
		assert_eq!(word("d"), None, "a late deadline says nothing");
	}

	#[test]
	fn the_clock_wakes_at_midnight_with_nothing_near() {
		assert_eq!(next_wake(&[], now()), at(12, 0, 0));
		assert_eq!(next_wake(&[at(20, 9, 0)], now()), at(12, 0, 0));
		assert_eq!(next_wake(&[at(1, 9, 0)], now()), at(12, 0, 0), "ten days late counts whole days");
	}

	#[test]
	fn the_clock_wakes_when_the_last_day_starts() {
		let due = at(12, 15, 0);
		assert_eq!(next_wake(&[due], now()), due - DAY_MS + 1);
		assert_eq!(count_left(due, due - DAY_MS), pair("1", "day"));
		assert_eq!(count_left(due, due - DAY_MS + 1), pair("23", "hours"));
	}

	#[test]
	fn the_clock_never_waits_over_a_minute_at_a_time_nor_not_at_all() {
		assert_eq!(clock_step(now() + 23 * HOUR_MS, now()), Duration::from_secs(60));
		assert_eq!(clock_step(now() + 20, now()), Duration::from_millis(20));
		assert_eq!(clock_step(now() - HOUR_MS, now()), Duration::from_millis(1), "its moment passed while the Mac slept");
	}

	#[test]
	fn another_day_or_time_zone_is_another_local_day() {
		let day = LocalDay::at(now());
		assert_eq!(day, LocalDay::at(at(11, 23, 59)));
		assert_ne!(day, LocalDay::at(at(12, 0, 0)), "midnight passed");
		assert_ne!(day, LocalDay { utc_offset_s: day.utc_offset_s + 3600, ..day.clone() }, "the same date in another time zone");
	}

	#[test]
	fn within_a_day_the_clock_wakes_on_each_minute_counted_from_the_due_moment() {
		let due = at(11, 14, 44) + 20 * 1000;
		let wake = next_wake(&[due], now());
		assert_eq!(wake, at(11, 14, 32) + 20 * 1000 + 1);
		assert_eq!((count_left(due, now()), count_left(due, wake)), (pair("13", "min"), pair("12", "min")));
		let late = at(11, 13, 0) + 5 * 1000;
		let late_wake = next_wake(&[late], now());
		assert_eq!(late_wake, at(11, 14, 32) + 5 * 1000 + 1);
		assert_eq!(next_wake(&[due, late], now()), late_wake, "the nearer change");
	}
}
