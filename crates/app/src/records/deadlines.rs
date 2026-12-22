//! Deadlines as the pages show them: the services' open deadlines, those ticked done today, and the
//! outlines of deadlines that look missing.

use gpui_kit::SharedString;
use gs_core::contracts::space::due_at;
use gs_core::spaces::space_gaps::Gap;
use gs_json::Json;

use super::JsonExt;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Deadline {
	pub(crate) id: SharedString,
	pub(crate) space_id: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) name: SharedString,
	/// The saved kind ("exam", "homework" and so on), as gs-core names them.
	pub(crate) kind: SharedString,
	/// Its due day, YYYY-MM-DD; empty with no day.
	pub(crate) date: String,
	/// Its time of day, "19:00", when it has one.
	pub(crate) time: Option<String>,
	/// The local moment it is due (a day with no time is due at its end).
	pub(crate) due_ms: Option<i64>,
	/// When it was ticked done; none while it is open.
	pub(crate) done_at: Option<i64>,
}

impl Deadline {
	pub(crate) fn from_record(record: &Json) -> Deadline {
		Deadline {
			id: record["id"].shared(),
			space_id: record["spaceId"].shared(),
			space_name: record["spaceName"].shared(),
			name: record["name"].shared(),
			kind: record["kind"].shared(),
			date: record["date"].str_or_empty().to_owned(),
			time: record["time"].non_empty().map(str::to_owned),
			due_ms: due_at(record),
			done_at: record["doneAt"].date_ms(),
		}
	}
}

/// A deadline that looks missing, drawn as its outline on the day it was expected.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Outline {
	/// The gap's key, which its answer stores.
	pub(crate) key: SharedString,
	pub(crate) space_id: SharedString,
	/// The day it was expected, YYYY-MM-DD.
	pub(crate) day: String,
	/// "HW7?"
	pub(crate) label: SharedString,
	/// "Homework in CSE 21 this week?": what asking the teacher about it asks.
	pub(crate) title: SharedString,
	/// The server's line under it.
	pub(crate) line: SharedString,
	/// The words of the key that waves it off.
	pub(crate) answer: SharedString,
}

impl Outline {
	/// The outline of a gap that names the day and the name it expected; none for another gap.
	pub(crate) fn of(gap: &Gap) -> Option<Outline> {
		let (day, label) = (gap.day.clone()?, gap.label.clone()?);
		Some(Outline { key: gap.key.clone().into(), space_id: gap.space_id.clone().into(), day, label: label.into(), title: gap.title.clone().into(), line: gap.line.clone().into(), answer: gap.answer.clone().into() })
	}
}

/// What the pages read about deadlines.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Deadlines {
	/// Every deadline not yet done in an open space, soonest first.
	pub(crate) open: Vec<Deadline>,
	/// The ones ticked done on the day of the read.
	pub(crate) done_today: Vec<Deadline>,
	pub(crate) outlines: Vec<Outline>,
	/// Every open space's missing-deadline gap, including non-rhythm gaps shown in the corner card.
	pub(crate) gaps: Vec<Gap>,
	/// The overdue deadline ids the learner already answered "Not yet" to.
	pub(crate) overdue_asked: Vec<SharedString>,
}

impl Deadlines {
	pub(crate) fn from_lists(open: &[Json], done_today: &[Json], gaps: &[Gap]) -> Deadlines {
		Deadlines {
			open: open.iter().map(Deadline::from_record).collect(),
			done_today: done_today.iter().map(Deadline::from_record).collect(),
			outlines: gaps.iter().filter_map(Outline::of).collect(),
			gaps: gaps.to_vec(),
			overdue_asked: Vec::new(),
		}
	}

	/// The deadline `id`, open or ticked done today.
	pub(super) fn find(&self, id: &str) -> Option<&Deadline> {
		self.open.iter().chain(&self.done_today).find(|deadline| deadline.id == id)
	}

	/// Attaches the overdue deadline ids the learner already answered "Not yet" to.
	pub(crate) fn with_overdue_asked(mut self, asked: Vec<String>) -> Deadlines {
		self.overdue_asked = asked.into_iter().map(SharedString::from).collect();
		self
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_deadline_keeps_what_the_pages_show_and_a_missing_day_has_no_due_time() {
		let record = json!({ "id": "dl_1", "spaceId": "spc_1", "spaceName": "CSE 21", "kind": "exam", "name": "Midterm 2", "date": "2026-12-01", "time": "19:00", "done": false });
		let deadline = Deadline::from_record(&record);
		assert_eq!((deadline.id.as_ref(), deadline.space_id.as_ref(), deadline.space_name.as_ref(), deadline.name.as_ref(), deadline.kind.as_ref()), ("dl_1", "spc_1", "CSE 21", "Midterm 2", "exam"));
		assert_eq!((deadline.date.as_str(), deadline.time.as_deref()), ("2026-12-01", Some("19:00")));
		assert_eq!(deadline.due_ms, due_at(&record));
		assert!(deadline.due_ms.is_some());
		let bare = Deadline::from_record(&json!({ "id": "dl_2", "time": "" }));
		assert_eq!((bare.due_ms, bare.time, bare.date.as_str(), bare.done_at), (None, None, "", None));
	}

	#[test]
	fn only_a_gap_that_names_its_day_and_name_has_an_outline() {
		let gap = |day: Option<&str>, label: Option<&str>| Gap {
			space_id: "spc_1".to_owned(),
			key: "spc_1:dl_6:7".to_owned(),
			title: "HW7 isn't here yet".to_owned(),
			line: "HW6 was due Friday.".to_owned(),
			kind: Some("homework".to_owned()),
			day: day.map(str::to_owned),
			name: Some("HW7".to_owned()),
			label: label.map(str::to_owned),
			answer: "No HW7".to_owned(),
			close: false,
			agent_line: String::new(),
		};
		let outline = Outline::of(&gap(Some("2026-12-04"), Some("HW7?")));
		assert_eq!(outline.map(|o| (o.day, o.label.to_string(), o.answer.to_string())), Some(("2026-12-04".to_owned(), "HW7?".to_owned(), "No HW7".to_owned())));
		assert_eq!(Outline::of(&gap(None, None)), None);
		let lists = Deadlines::from_lists(&[], &[], &[gap(None, None)]);
		assert!(lists.outlines.is_empty(), "a gap with no day makes no outline");
	}
}
