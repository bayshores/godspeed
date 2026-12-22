//! Space progress helpers: upcoming deadlines, day wording, names joined, and tally wording.

use gpui_kit::SharedString;
use gs_base::locale;
use gs_base::time::parse_date;
use gs_core::spaces::today_note::local_day;
use gs_core::study::Tally;

use super::dates::long_month_day;
use super::time_left::calendar_days;
use crate::records::deadlines::Deadline;

/// What each confidence level means, in the learner's words, 1 first.
pub(crate) const CONFIDENCE_WORDS: [&str; 5] = ["Guessing", "Unsure", "Somewhat sure", "Fairly sure", "Certain"];

/// When a deadline is due, for the order: one with no day comes last.
fn due_order(deadline: &Deadline) -> i64 {
	deadline.due_ms.unwrap_or(i64::MAX)
}

/// The deadlines still ahead (open, not past due), soonest first.
pub(crate) fn upcoming(open: &[&Deadline], now_ms: i64) -> Vec<Deadline> {
	let mut ahead: Vec<Deadline> = open.iter().filter(|deadline| !due_passed(deadline.due_ms, now_ms)).map(|deadline| (*deadline).clone()).collect();
	ahead.sort_by(|a, b| due_order(a).cmp(&due_order(b)).then_with(|| locale::compare(&a.name, &b.name)));
	ahead
}

/// Whether a deadline due at `due_ms` has passed; one with no moment never does.
pub(crate) fn due_passed(due_ms: Option<i64>, now_ms: i64) -> bool {
	due_ms.is_some_and(|due| due <= now_ms)
}

/// "a", "a and b", "a, b and c".
pub(crate) fn join_and(names: &[SharedString]) -> String {
	match names {
		[] => String::new(),
		[one] => one.to_string(),
		[rest @ .., last] => format!("{} and {last}", rest.iter().map(SharedString::as_ref).collect::<Vec<_>>().join(", ")),
	}
}

/// The day a chat was last worked in: "Today", "Yesterday", "3 days ago" within a week, then
/// "November 14", or "November 14, 2025" in another year; nothing for a time that does not read.
pub(crate) fn day_word(at: &str, now_ms: i64) -> String {
	let Some(ms) = parse_date(at) else { return String::new() };
	match calendar_days(ms, now_ms) {
		..=0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		days @ 2..=6 => format!("{days} days ago"),
		_ => {
			let (day, now) = (local_day(ms), local_day(now_ms));
			if day[..4] == now[..4] { long_month_day(&day) } else { format!("{}, {}", long_month_day(&day), &day[..4]) }
		}
	}
}

/// When a space was last worked in, as its quiet line says it: "Last worked today", "yesterday",
/// "3 days ago" within a week, then "on Nov 14"; nothing for a time that does not read.
pub(crate) fn last_worked_words(at: &str, now_ms: i64) -> Option<String> {
	let ms = parse_date(at)?;
	Some(match calendar_days(ms, now_ms) {
		..=0 => "Last worked today".to_owned(),
		1 => "Last worked yesterday".to_owned(),
		days @ 2..=6 => format!("Last worked {days} days ago"),
		_ => format!("Last worked on {}", day_word(at, now_ms)),
	})
}

/// "3 of 4 right", and apart the problems solved with hints and the answers graded partly right:
/// "2 of 5 right, 1 solved with hints, 1 partly right".
pub(crate) fn right_words(tally: Tally) -> String {
	let part = |count: usize, words: &str| if count > 0 { format!(", {count} {words}") } else { String::new() };
	let hinted = part(tally.hinted.saturating_sub(tally.partial), "solved with hints");
	format!("{} of {} right{hinted}{}", tally.right, tally.answered, part(tally.partial, "partly right"))
}

#[cfg(test)]
mod tests {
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
	fn names_are_joined_with_commas_and_and() {
		let names = |list: &[&str]| list.iter().map(|name| SharedString::from(*name)).collect::<Vec<_>>();
		assert_eq!([join_and(&names(&[])), join_and(&names(&["a"])), join_and(&names(&["a", "b"])), join_and(&names(&["a", "b", "c"]))], ["", "a", "a and b", "a, b and c"]);
	}

	#[test]
	fn a_lessons_day_reads_clearly() {
		let now = at(17, 12);
		assert_eq!([day_word("2026-11-17T01:00", now), day_word("2026-11-16T23:00", now), day_word("2026-11-14T12:00", now)], ["Today", "Yesterday", "3 days ago"]);
		assert_eq!([day_word("2026-11-08T12:00", now), day_word("2025-12-30T12:00", now), day_word("not a date", now)], ["November 8", "December 30, 2025", ""]);
	}

	#[test]
	fn a_spaces_last_day_says_how_long_ago_within_a_week_then_its_date() {
		let now = at(17, 12);
		let said = |at: &str| last_worked_words(at, now);
		assert_eq!([said("2026-11-17T01:00"), said("2026-11-16T23:00"), said("2026-11-14T12:00")].map(Option::unwrap), ["Last worked today", "Last worked yesterday", "Last worked 3 days ago"]);
		assert_eq!((said("2026-11-10T12:00").as_deref(), said("not a date")), (Some("Last worked on November 10"), None));
	}

	#[test]
	fn right_words_tells_hints_and_partly_right_apart() {
		let tally = |outcomes: &[&str]| Tally::of(&outcomes.iter().map(|outcome| json!({ "outcome": *outcome })).collect::<Vec<_>>());
		assert_eq!(right_words(tally(&["right", "hinted", "wrong", "dontKnow"])), "1 of 4 right, 1 solved with hints");
		let partial = json!({ "outcome": "hinted", "partial": true });
		assert_eq!(right_words(Tally::of([&partial])), "0 of 1 right, 1 partly right");
		assert_eq!(right_words(Tally::of([&json!({ "outcome": "hinted" }), &partial])), "0 of 2 right, 1 solved with hints, 1 partly right");
	}
}
