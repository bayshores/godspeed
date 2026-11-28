//! Deadlines as Home shows them, from the services' list of open deadlines.

use gpui_kit::SharedString;
use gs_core::contracts::space::due_at;
use gs_json::Json;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Deadline {
	pub(crate) id: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) name: SharedString,
	/// The saved kind ("exam", "homework" and so on), as gs-core names them.
	pub(crate) kind: SharedString,
	/// The local moment it is due (a day with no time is due at its end).
	pub(crate) due_ms: Option<i64>,
}

impl Deadline {
	pub(crate) fn from_record(record: &Json) -> Deadline {
		let text = |key: &str| SharedString::from(record[key].str_or_empty().to_owned());
		Deadline { id: text("id"), space_id: text("spaceId"), name: text("name"), kind: text("kind"), due_ms: due_at(record) }
	}
}

/// What Home reads about deadlines.
#[derive(Clone, Debug, Default)]
pub(crate) struct Deadlines {
	/// Every deadline not yet done in an open space, soonest first.
	pub(crate) open: Vec<Deadline>,
}

impl Deadlines {
	pub(crate) fn from_open(open: &[Json]) -> Deadlines {
		Deadlines { open: open.iter().map(Deadline::from_record).collect() }
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_deadline_keeps_what_home_shows_and_a_missing_day_has_no_due_time() {
		let record = json!({ "id": "dl_1", "spaceId": "spc_1", "spaceName": "CSE 21", "kind": "exam", "name": "Midterm 2", "date": "2026-12-01", "time": "19:00", "done": false });
		let deadline = Deadline::from_record(&record);
		assert_eq!((deadline.id.as_ref(), deadline.space_id.as_ref(), deadline.name.as_ref(), deadline.kind.as_ref()), ("dl_1", "spc_1", "Midterm 2", "exam"));
		assert_eq!(deadline.due_ms, due_at(&record));
		assert!(deadline.due_ms.is_some());
		assert_eq!(Deadline::from_record(&json!({ "id": "dl_2" })).due_ms, None);
	}
}
