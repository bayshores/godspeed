//! Time left to a deadline in words, ported from today's Home (`countLeft` in
//! `home-page-model.ts`), with its tests.

use gs_base::time::{DAY_MS, HOUR_MS, MINUTE_MS, parse_date};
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

/// `long` cut around its number, "in 2 days" into "in ", "2" and " days", for a look that sets the
/// number apart.
pub(crate) fn around_number(long: &str) -> (&str, &str, &str) {
	let start = long.find(|letter: char| letter.is_ascii_digit()).unwrap_or(long.len());
	let end = long[start..].find(|letter: char| !letter.is_ascii_digit()).map_or(long.len(), |at| start + at);
	(&long[..start], &long[start..end], &long[end..])
}

/// "2d", "5h" or "12m", the short form a narrow row writes; "late" once it is due.
pub(crate) fn short(due_ms: i64, now_ms: i64) -> String {
	if due_ms <= now_ms {
		return "late".to_owned();
	}
	let (count, unit) = count_left(due_ms, now_ms);
	format!("{count}{}", &unit[..1])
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
	fn the_number_is_cut_out_of_the_long_form() {
		assert_eq!(around_number("in 12 days"), ("in ", "12", " days"));
		assert_eq!(around_number("2 days late"), ("", "2", " days late"));
		assert_eq!(around_number("soon"), ("soon", "", ""));
	}

	#[test]
	fn the_short_form_keeps_the_count_and_the_units_first_letter() {
		assert_eq!([short(at(13, 23, 59), now()), short(at(11, 19, 40), now()), short(at(11, 14, 44), now())], ["2d", "5h", "12m"]);
		assert_eq!(short(at(9, 23, 59), now()), "late");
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
