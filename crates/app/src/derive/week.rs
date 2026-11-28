//! Home's week, ported from today's browser (`week-columns-model.ts`) with its tests: seven day
//! columns from today, each with what is due that day and the outlines expected on it, then Later.

use gpui_kit::SharedString;
use gs_core::contracts::space::due_at;
use gs_core::spaces::today_note::{clock_label, local_day};
use gs_core::study::deadline_plan::add_days;
use gs_json::json;

use super::home::{HomeLists, day_in_week, month_day, weekday};
use crate::records::deadlines::{Deadline, Outline};

/// A column with more than `MOST` things shows its `FIRST` few and a key for the rest.
const MOST: usize = 4;
const FIRST: usize = 3;

/// What a block in the week stands for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Thing {
	Deadline(SharedString),
	/// An outline, by its gap's key.
	Outline(SharedString),
}

impl Thing {
	/// Its id in the test ids and the cards' map.
	pub(crate) fn id(&self) -> &SharedString {
		match self {
			Thing::Deadline(id) | Thing::Outline(id) => id,
		}
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WeekItem {
	pub(crate) thing: Thing,
	pub(crate) space_id: SharedString,
	pub(crate) name: SharedString,
	/// Past due and not done; it sits first in today's column.
	pub(crate) late: bool,
	/// Ticked done today; it sits last in today's column.
	pub(crate) done: bool,
	/// In a day, its time ("5:00 PM"), and none without one; in Later, its date ("Nov 29").
	pub(crate) detail: Option<String>,
	/// When it is due, which orders a column; `i64::MAX` with no due moment.
	due: i64,
}

impl WeekItem {
	/// When it is due, if it has a due moment.
	pub(crate) fn due_ms(&self) -> Option<i64> {
		(self.due != i64::MAX).then_some(self.due)
	}
}

#[derive(Debug, PartialEq)]
pub(crate) struct WeekColumn {
	/// "Mon", or "Later".
	pub(crate) short: String,
	/// "Monday", or "Later".
	pub(crate) long: &'static str,
	/// The day of the month beside the short name ("Mon 23"); none for Later.
	pub(crate) date: Option<u32>,
	pub(crate) today: bool,
	pub(crate) items: Vec<WeekItem>,
}

fn item(deadline: &Deadline, now_ms: i64, late: bool, done: bool, later: bool) -> WeekItem {
	let detail = if later { (!deadline.date.is_empty()).then(|| month_day(&deadline.date)) } else { deadline.time.as_deref().map(clock_label) };
	let due = deadline.due_ms.unwrap_or(i64::MAX);
	WeekItem { thing: Thing::Deadline(deadline.id.clone()), space_id: deadline.space_id.clone(), name: deadline.name.clone(), late: late && due <= now_ms, done, detail, due }
}

fn outline_due(outline: &Outline) -> i64 {
	due_at(&json!({ "date": outline.day })).unwrap_or(i64::MAX)
}

fn outline(outline: &Outline, later: bool) -> WeekItem {
	let detail = later.then(|| month_day(&outline.day));
	WeekItem { thing: Thing::Outline(outline.key.clone()), space_id: outline.space_id.clone(), name: outline.label.clone(), late: false, done: false, detail, due: outline_due(outline) }
}

/// Soonest first; on the same moment an outline before a deadline, so the deadline added for an
/// outline takes its place once the outline has faded.
fn by_time(mut items: Vec<WeekItem>) -> Vec<WeekItem> {
	items.sort_by_key(|item| item.due);
	items
}

/// The day of `day`, YYYY-MM-DD, as a column names it: "Monday", "Mon" and 16.
fn day_names(day: &str) -> (&'static str, String, u32) {
	let noon = gs_base::time::parse_date(&format!("{day}T12:00")).unwrap_or_default();
	let long = weekday(noon);
	(long, long[..3].to_owned(), gs_base::time::local(noon).day().unsigned_abs().into())
}

/// Today and the six days after it, then Later when anything is due after the week. Today's column
/// holds what is late first (oldest first), then what is still due today by time, then what was
/// ticked done today; the other days hold what is due that day by time, and Later all the rest by
/// date. An outline sits on its day, or in Later, as a deadline with no time.
pub(crate) fn week_columns(lists: &HomeLists, outlines: &[Outline], now_ms: i64) -> Vec<WeekColumn> {
	let today = local_day(now_ms);
	let mut by_due: Vec<&Deadline> = lists.today.clone();
	by_due.sort_by_key(|deadline| deadline.due_ms.unwrap_or(i64::MAX));
	let (soon, after): (Vec<&Outline>, Vec<&Outline>) = outlines.iter().partition(|o| day_in_week(outline_due(o), now_ms));
	let due_on = |day: &str| -> Vec<&Deadline> { by_due.iter().copied().filter(|d| d.due_ms.is_some_and(|due| local_day(due) == day)).collect() };
	let mut columns: Vec<WeekColumn> = (0..7)
		.map(|ahead| {
			let day = add_days(&today, ahead);
			let (long, short, date) = day_names(&day);
			let expected = soon.iter().filter(|o| o.day == day).map(|o| outline(o, false));
			if ahead > 0 {
				let items = by_time(expected.chain(due_on(&day).into_iter().map(|d| item(d, now_ms, false, false, false))).collect());
				return WeekColumn { short, long, date: Some(date), today: false, items };
			}
			let late = by_due.iter().filter(|d| d.due_ms.is_some_and(|due| due <= now_ms)).map(|d| item(d, now_ms, true, false, false));
			let still = by_time(expected.chain(due_on(&day).into_iter().filter(|d| d.due_ms.is_some_and(|due| due > now_ms)).map(|d| item(d, now_ms, false, false, false))).collect());
			let done = lists.done.iter().map(|d| item(d, now_ms, false, true, false));
			WeekColumn { short, long, date: Some(date), today: true, items: late.chain(still).chain(done).collect() }
		})
		.collect();
	let later = by_time(after.iter().map(|o| outline(o, true)).chain(lists.later.iter().map(|d| item(d, now_ms, false, false, true))).collect());
	if !later.is_empty() {
		columns.push(WeekColumn { short: "Later".to_owned(), long: "Later", date: None, today: false, items: later });
	}
	columns
}

/// The week's things in groups by day, each under the words that head it: "Late" for what is past
/// due, "Today", "Tomorrow", the day's name after that, and "Later". A group with nothing is left out.
pub(crate) fn day_groups(columns: &[WeekColumn]) -> Vec<(&'static str, Vec<&WeekItem>)> {
	let mut groups = Vec::new();
	for (ahead, column) in columns.iter().enumerate() {
		if column.today {
			let (late, today): (Vec<&WeekItem>, Vec<&WeekItem>) = column.items.iter().partition(|item| item.late);
			groups.extend([("Late", late), ("Today", today)]);
		} else {
			groups.push((if ahead == 1 && column.date.is_some() { "Tomorrow" } else { column.long }, column.items.iter().collect()));
		}
	}
	groups.retain(|(_, items)| !items.is_empty());
	groups
}

/// A column's things as shown folded, and the rest its "+N" key unfolds.
pub(crate) fn cut_column<T>(items: &[T]) -> (&[T], &[T]) {
	if items.len() <= MOST { (items, &[]) } else { items.split_at(FIRST) }
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;
	use crate::derive::home::home_lists;
	use crate::records::deadlines::Deadlines;

	/// Mon Nov 16 2026, 2:00 PM local.
	fn now() -> i64 {
		parse_date("2026-11-16T14:00").unwrap()
	}

	fn d(id: &str, date: &str, time: Option<&str>) -> gs_json::Json {
		let mut record = json!({ "id": id, "kind": "homework", "name": id, "date": date, "spaceId": "c21", "spaceName": "CSE 21" });
		if let (Some(time), Some(fields)) = (time, record.as_obj_mut()) {
			fields.insert("time", time);
		}
		record
	}

	fn gap(key: &str, day: &str) -> Outline {
		Outline { key: key.into(), space_id: "c21".into(), day: day.to_owned(), label: "HW7?".into(), title: "Homework this week?".into(), line: "It came every week.".into(), answer: "None this week".into() }
	}

	fn week(open: &[gs_json::Json], done: &[gs_json::Json], gaps: &[Outline]) -> Vec<WeekColumn> {
		let lists = Deadlines::from_lists(open, done, &[]);
		week_columns(&home_lists(&lists, now()), gaps, now())
	}

	fn ids(column: &WeekColumn) -> Vec<String> {
		column.items.iter().map(|item| match &item.thing {
			Thing::Deadline(id) | Thing::Outline(id) => id.to_string(),
		}).collect()
	}

	#[test]
	fn seven_days_from_today_today_marked_monday_to_sunday_on_a_monday() {
		let days = week(&[], &[], &[]);
		assert_eq!(days.iter().map(|day| day.short.as_str()).collect::<Vec<_>>(), ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
		assert_eq!(days.iter().map(|day| day.date).collect::<Vec<_>>(), [16, 17, 18, 19, 20, 21, 22].map(Some), "each head carries its date");
		assert_eq!(days.iter().map(|day| day.today).collect::<Vec<_>>(), [true, false, false, false, false, false, false]);
	}

	#[test]
	fn it_starts_on_today_on_any_day() {
		let sunday = parse_date("2026-11-22T09:00").unwrap();
		let lists = Deadlines::default();
		let days = week_columns(&home_lists(&lists, sunday), &[], sunday);
		assert_eq!(days.iter().map(|day| day.short.as_str()).collect::<Vec<_>>(), ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]);
	}

	#[test]
	fn each_day_holds_what_is_due_on_it_by_time() {
		let days = week(&[d("morning", "2026-11-18", Some("08:00")), d("night", "2026-11-18", Some("23:00")), d("sun", "2026-11-22", None)], &[], &[]);
		assert_eq!((ids(&days[2]), ids(&days[6]), ids(&days[1])), (vec!["morning".to_owned(), "night".to_owned()], vec!["sun".to_owned()], vec![]));
	}

	#[test]
	fn today_holds_late_first_then_what_is_still_due_today_by_time_then_what_was_done_today() {
		let open = [d("lastweek", "2026-11-12", None), d("thismorning", "2026-11-16", Some("09:00")), d("later", "2026-11-16", Some("17:00")), d("tonight", "2026-11-16", Some("21:00"))];
		let days = week(&open, &[d("ticked", "2026-11-20", None)], &[]);
		assert_eq!(ids(&days[0]), ["lastweek", "thismorning", "later", "tonight", "ticked"]);
		assert_eq!(days[0].items.iter().map(|i| (i.late, i.done)).collect::<Vec<_>>(), [(true, false), (true, false), (false, false), (false, false), (false, true)]);
		assert!(ids(&days[4]).is_empty(), "one ticked done shows only in today's column");
	}

	#[test]
	fn the_time_alone_under_the_name_in_a_day_and_none_without_one() {
		let days = week(&[d("HW 4", "2026-11-12", None), d("Quiz 2", "2026-11-19", Some("17:00"))], &[], &[]);
		assert_eq!((days[3].items[0].detail.as_deref(), days[0].items[0].detail.as_deref()), (Some("5:00 PM"), None));
	}

	#[test]
	fn later_comes_eighth_by_date_each_with_its_date_under_the_name() {
		let columns = week(&[d("soon", "2026-11-17", None), d("project", "2026-11-29", None), d("final", "2026-12-08", Some("09:00"))], &[], &[]);
		assert_eq!(columns.len(), 8);
		let later = &columns[7];
		assert_eq!((later.short.as_str(), later.date, later.today), ("Later", None, false));
		assert_eq!(ids(later), ["project", "final"]);
		assert_eq!(later.items.iter().map(|i| i.detail.clone()).collect::<Vec<_>>(), [Some("Nov 29".to_owned()), Some("Dec 8".to_owned())]);
		assert_eq!(ids(&columns[1]), ["soon"]);
		assert_eq!(week(&[d("soon", "2026-11-17", None)], &[], &[]).len(), 7, "nothing after the week, no Later column");
	}

	#[test]
	fn an_outline_sits_on_its_day_after_what_has_a_time_and_before_a_deadline_with_none() {
		let days = week(&[d("morning", "2026-11-18", Some("08:00")), d("night", "2026-11-18", None)], &[], &[gap("g", "2026-11-18")]);
		assert_eq!(ids(&days[2]), ["morning", "g", "night"]);
		let outline = &days[2].items[1];
		assert_eq!((outline.name.as_ref(), outline.detail.as_deref(), outline.late, outline.done), ("HW7?", None, false, false));
		let today = week(&[d("tonight", "2026-11-16", Some("21:00")), d("lastweek", "2026-11-12", None)], &[d("ticked", "2026-11-20", None)], &[gap("g", "2026-11-16")]);
		assert_eq!(ids(&today[0]), ["lastweek", "tonight", "g", "ticked"]);
	}

	#[test]
	fn an_outline_after_the_week_makes_later_and_counts_toward_a_days_fold() {
		let columns = week(&[d("soon", "2026-11-17", None)], &[], &[gap("g", "2026-11-25")]);
		assert_eq!((columns.len(), ids(&columns[7]), columns[7].items[0].detail.as_deref()), (8, vec!["g".to_owned()], Some("Nov 25")));
		let day = |n: u32| d(&format!("hw{n}"), "2026-11-19", Some(&format!("0{n}:00")));
		let items = &week(&[day(1), day(2), day(3), day(4)], &[], &[gap("g", "2026-11-19")])[3].items;
		assert_eq!(cut_column(items).1.iter().map(|i| i.name.to_string()).collect::<Vec<_>>(), ["hw4", "HW7?"]);
	}

	#[test]
	fn the_days_are_grouped_late_today_tomorrow_by_name_and_later() {
		let open = [d("lastweek", "2026-11-12", None), d("tonight", "2026-11-16", Some("21:00")), d("tue", "2026-11-17", None), d("thu", "2026-11-19", None), d("final", "2026-12-08", None)];
		let columns = week(&open, &[d("ticked", "2026-11-20", None)], &[]);
		let groups: Vec<(&str, Vec<String>)> = day_groups(&columns).into_iter().map(|(head, items)| (head, items.iter().map(|item| item.name.to_string()).collect())).collect();
		let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
		assert_eq!(groups, [("Late", names(&["lastweek"])), ("Today", names(&["tonight", "ticked"])), ("Tomorrow", names(&["tue"])), ("Thursday", names(&["thu"])), ("Later", names(&["final"]))]);
	}

	#[test]
	fn four_or_fewer_show_whole_and_more_show_three_with_the_rest_behind_the_key() {
		assert_eq!(cut_column(&[1, 2, 3, 4]), (&[1, 2, 3, 4][..], &[][..]));
		assert_eq!(cut_column(&[1, 2, 3, 4, 5]), (&[1, 2, 3][..], &[4, 5][..]));
	}
}
