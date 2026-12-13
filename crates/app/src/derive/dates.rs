//! Date wording shared by One Window and space pages.

use gs_base::time::{self, parse_date};

const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTH_NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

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
	named_day(day, 3)
}

/// "December 8" for `2026-12-08`.
pub(crate) fn long_month_day(day: &str) -> String {
	named_day(day, usize::MAX)
}

/// The day's month cut to `letters`, then its day of the month.
fn named_day(day: &str, letters: usize) -> String {
	noon(day)
		.map(time::local)
		.map(|local| {
			let month = MONTH_NAMES[usize::try_from(local.month() - 1).unwrap_or(0)];
			format!("{} {}", &month[..letters.min(month.len())], local.day())
		})
		.unwrap_or_default()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn month_day_and_weekday_format_dates() {
		assert_eq!(month_day("2026-12-08"), "Dec 8");
		assert_eq!(long_month_day("2026-12-08"), "December 8");
		assert_eq!(weekday(parse_date("2026-11-11T14:32").unwrap()), "Wednesday");
	}
}
