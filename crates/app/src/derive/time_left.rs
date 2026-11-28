//! Time left to a deadline in words, ported from today's Home (`countLeft` in
//! `home-page-model.ts`), with its tests.

use gs_base::time::{DAY_MS, HOUR_MS, MINUTE_MS};
use gs_core::spaces::today_note::local_day;
use gs_core::study::progress::days_between;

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
	if gap >= DAY_MS {
		count(calendar_days(from, to), "day", "days")
	} else if gap >= HOUR_MS {
		count(gap / HOUR_MS, "hour", "hours")
	} else {
		count(((gap + MINUTE_MS - 1) / MINUTE_MS).max(1), "min", "min")
	}
}

/// "in 2 days", "in 5 hours", or "2 days late": the long form the looks write beside a deadline.
pub(crate) fn long(due_ms: i64, now_ms: i64) -> String {
	let (count, unit) = count_left(due_ms, now_ms);
	if due_ms <= now_ms { format!("{count} {unit}") } else { format!("in {count} {unit}") }
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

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
}
