//! Each open space's nearest open deadline, for a look's frame: a space's own row may name it, and
//! the soonest of all may stay in view on every page. A late one is the nearest.

use gpui_kit::SharedString;
use gs_base::time::DAY_MS;

use super::home::due_this_week;
use super::time_left;
use crate::records::deadlines::Deadline;
use crate::records::spaces::Space;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Nearest {
	pub(crate) space_id: SharedString,
	pub(crate) colour: usize,
	pub(crate) name: SharedString,
	/// "in 2 days", "2 days late".
	pub(crate) long: String,
	/// "2d", "late".
	pub(crate) short: String,
	pub(crate) late: bool,
	/// Due within the week, or late.
	pub(crate) this_week: bool,
	/// Due within the next day, and not late yet.
	pub(crate) last_day: bool,
}

/// One for each of `spaces` with an open deadline that has a due moment, the soonest first.
pub(crate) fn nearest(open: &[Deadline], spaces: &[Space], now_ms: i64) -> Vec<Nearest> {
	let mut found: Vec<(i64, Nearest)> = spaces
		.iter()
		.filter_map(|space| {
			let deadline = open.iter().filter(|deadline| deadline.space_id == space.id).filter_map(|deadline| Some((deadline.due_ms?, deadline))).min_by_key(|(due, _)| *due)?;
			let (due, deadline) = deadline;
			let near = Nearest {
				space_id: space.id.clone(),
				colour: space.colour,
				name: deadline.name.clone(),
				long: time_left::long(due, now_ms),
				short: time_left::short(due, now_ms),
				late: due <= now_ms,
				this_week: due_this_week(deadline, now_ms),
				last_day: due > now_ms && due - now_ms <= DAY_MS,
			};
			Some((due, near))
		})
		.collect();
	found.sort_by_key(|(due, _)| *due);
	found.into_iter().map(|(_, near)| near).collect()
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;

	/// Wed Nov 11 2026, 2:32 PM local.
	fn now() -> i64 {
		parse_date("2026-11-11T14:32").unwrap()
	}

	fn space(id: &str, colour: usize) -> Space {
		Space { id: id.into(), name: id.into(), colour, closed: false, found: Vec::new() }
	}

	fn due(id: &str, space: &str, at: Option<&str>) -> Deadline {
		let due_ms = at.map(|at| parse_date(at).unwrap());
		Deadline { id: id.into(), space_id: space.into(), space_name: space.into(), name: id.into(), kind: "quiz".into(), date: String::new(), time: None, due_ms }
	}

	#[test]
	fn each_space_names_its_soonest_and_the_late_one_comes_first() {
		let open = [due("quiz", "a", Some("2026-11-13T23:59")), due("exam", "a", Some("2026-11-25T09:00")), due("hw", "b", Some("2026-11-10T23:59")), due("someday", "c", None)];
		let found = nearest(&open, &[space("a", 0), space("b", 3), space("c", 5)], now());
		let names: Vec<(&str, &str, bool, bool)> = found.iter().map(|near| (&*near.name, near.short.as_str(), near.late, near.this_week)).collect();
		assert_eq!(names, [("hw", "late", true, true), ("quiz", "2d", false, true)]);
		assert_eq!((found[0].colour, found[1].long.as_str()), (3, "in 2 days"));
	}

	#[test]
	fn a_deadline_after_the_week_is_named_but_not_this_week() {
		let found = nearest(&[due("exam", "a", Some("2026-11-25T09:00"))], &[space("a", 0)], now());
		assert_eq!((found[0].short.as_str(), found[0].this_week), ("14d", false));
	}

	#[test]
	fn only_a_deadline_due_within_the_next_day_is_in_its_last_day() {
		let open = [due("tonight", "a", Some("2026-11-11T23:59")), due("friday", "b", Some("2026-11-13T23:59")), due("late", "c", Some("2026-11-10T23:59"))];
		let found = nearest(&open, &[space("a", 0), space("b", 1), space("c", 2)], now());
		let last: Vec<(&str, bool)> = found.iter().map(|near| (&*near.name, near.last_day)).collect();
		assert_eq!(last, [("late", false), ("tonight", true), ("friday", false)]);
	}
}
