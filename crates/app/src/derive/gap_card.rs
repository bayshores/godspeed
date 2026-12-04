//! Pure rules for the corner cards that wait for the learner: which missing-deadline gap shows on
//! which page, and
//! which overdue deadlines ask "Done?" / "Not yet".

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_base::time::DAY_MS;
use gs_core::spaces::space_gaps::Gap;

use crate::pages::{Place, SpacePage};
use crate::records::deadlines::Deadline;

/// An overdue deadline is asked about for this many days after its due moment.
pub(crate) const OVERDUE_ASK_DAYS: i64 = 7;

/// Whether `gap` is a rhythm gap that appears as a week outline on Home and its Deadlines tab.
pub(crate) fn is_rhythm_gap(gap: &Gap) -> bool {
	gap.day.is_some() && gap.label.is_some()
}

/// Whether corner upkeep cards wait on `place` (focused writing/exam/canvas pages whose pinned
/// bottom controls would sit behind a corner card: lessons, mocks, Ask, cheat sheets, and Graph).
pub(crate) fn corner_cards_held(place: &Place) -> bool {
	matches!(
		place,
		Place::SavedLesson(_)
			| Place::Mock { .. }
			| Place::Ask(_)
			| Place::CheatSheet(_)
			| Place::Space { page: SpacePage::Graph, .. }
			| Place::NoSpace(SpacePage::Graph)
	)
}

/// The line sent to the teacher when the learner asks to update `space_name`.
pub(crate) fn update_line(space_name: &str) -> String {
	format!("Update {space_name}")
}

/// The one missing-deadline gap whose corner card shows on `place`: the first of `gaps` whose
/// space is in `open_spaces`, not already handed to the teacher (`updated`), at home on `place`
/// (Home, or a tab of the gap's own space; a deadline's own page shows none) and not drawn inline
/// by `place` itself. A rhythm gap is an outline on Home and its own space's Deadlines tab.
pub(crate) fn gap_to_show<'a>(
	gaps: &'a [Gap],
	place: &Place,
	open_spaces: &HashSet<&str>,
	updated: &HashSet<SharedString>,
) -> Option<&'a Gap> {
	if corner_cards_held(place) {
		return None;
	}
	let at_home = |gap: &Gap| match place {
		Place::Home => true,
		Place::Space { id, .. } | Place::Plugin { space: id, .. } => id.as_ref() == gap.space_id.as_str(),
		_ => false,
	};
	// Where a rhythm gap is an outline in the page, at home there by the test above.
	let outline_here = matches!(place, Place::Home | Place::Space { page: SpacePage::Deadlines, .. });
	gaps.iter()
		.find(|gap| open_spaces.contains(gap.space_id.as_str()) && !updated.contains(gap.key.as_str()) && at_home(gap) && !(outline_here && is_rhythm_gap(gap)))
}

/// The overdue deadlines to ask about: open, past due by at most a week, and not answered "Not
/// yet", oldest first.
pub(crate) fn overdue_to_ask<'a>(open: &'a [Deadline], asked: &[SharedString], now_ms: i64) -> Vec<&'a Deadline> {
	let mut due: Vec<&Deadline> = open
		.iter()
		.filter(|deadline| {
			let Some(due_ms) = deadline.due_ms else { return false };
			let late = now_ms - due_ms;
			deadline.done_at.is_none() && late > 0 && late <= OVERDUE_ASK_DAYS * DAY_MS && !asked.iter().any(|id| id == &deadline.id)
		})
		.collect();
	due.sort_by_key(|deadline| deadline.due_ms.unwrap_or(i64::MAX));
	due
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;

	fn rhythm(space_id: &str, key: &str) -> Gap {
		Gap {
			space_id: space_id.to_owned(),
			key: key.to_owned(),
			title: "Homework in CSE 21 this week?".to_owned(),
			line: "It came every week. None is on record after HW6.".to_owned(),
			kind: Some("homework".to_owned()),
			day: Some("2026-11-23".to_owned()),
			name: Some("HW7".to_owned()),
			label: Some("HW7?".to_owned()),
			answer: "None this week".to_owned(),
			close: false,
			agent_line: String::new(),
		}
	}

	fn quiet_space(space_id: &str, key: &str, close: bool) -> Gap {
		Gap {
			space_id: space_id.to_owned(),
			key: key.to_owned(),
			title: if close { "Is CSE 29 over?" } else { "Nothing coming up in CSE 29" }.to_owned(),
			line: "Test 2 was the last, 2 days ago.".to_owned(),
			kind: None,
			day: None,
			name: None,
			label: None,
			answer: if close { "Still going" } else { "Nothing new" }.to_owned(),
			close,
			agent_line: String::new(),
		}
	}

	fn deadline(id: &str, due: &str, done_at: Option<i64>) -> Deadline {
		Deadline {
			id: id.into(),
			space_id: "spc_21".into(),
			space_name: "CSE 21".into(),
			name: id.into(),
			kind: "homework".into(),
			date: due[..10].to_owned(),
			time: None,
			due_ms: parse_date(due),
			done_at,
		}
	}

	#[test]
	fn a_gap_shows_on_home_and_its_own_spaces_pages_but_a_rhythm_gap_not_where_it_is_an_outline() {
		let open: HashSet<&str> = ["spc_21", "spc_29"].into_iter().collect();
		let none = HashSet::new();
		let gaps = [rhythm("spc_21", "spc_21:hw6:1"), quiet_space("spc_29", "spc_29:t2:recent", false)];
		// On Home, the rhythm gap is skipped so the non-rhythm gap surfaces.
		assert_eq!(gap_to_show(&gaps, &Place::Home, &open, &none).map(|g| g.key.as_str()), Some("spc_29:t2:recent"));
		// On CSE 21's Deadlines tab its rhythm gap is an outline, and CSE 29's gap is not at home.
		let own_dl = Place::Space { id: "spc_21".into(), page: SpacePage::Deadlines };
		assert_eq!(gap_to_show(&gaps, &own_dl, &open, &none), None);
		// Each space's other pages show that space's gap, never the other's.
		let other_dl = Place::Space { id: "spc_29".into(), page: SpacePage::Deadlines };
		let own_prog = Place::Space { id: "spc_21".into(), page: SpacePage::Progress };
		assert_eq!(gap_to_show(&gaps, &other_dl, &open, &none).map(|g| g.key.as_str()), Some("spc_29:t2:recent"));
		assert_eq!(gap_to_show(&gaps, &own_prog, &open, &none).map(|g| g.key.as_str()), Some("spc_21:hw6:1"));
		let plugin = Place::Plugin { space: "spc_29".into(), plugin: "p".into() };
		assert_eq!(gap_to_show(&gaps, &plugin, &open, &none).map(|g| g.key.as_str()), Some("spc_29:t2:recent"));
		// Pages of no space show none.
		assert_eq!(gap_to_show(&gaps, &Place::Settings, &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Study, &open, &none), None);
		// Focused pages (lessons, mocks, Ask, cheat sheets) hold corner cards back.
		assert_eq!(gap_to_show(&gaps, &Place::SavedLesson("chat_1".into()), &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Mock { space: "spc_21".into(), mock: "m1".into() }, &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Ask(None), &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::CheatSheet("dl_1".into()), &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::Space { id: "spc_21".into(), page: SpacePage::Graph }, &open, &none), None);
		assert_eq!(gap_to_show(&gaps, &Place::NoSpace(SpacePage::Graph), &open, &none), None);
		// Gaps already handed to the teacher stay hidden for this run.
		let updated: HashSet<SharedString> = ["spc_21:hw6:1".into()].into_iter().collect();
		assert_eq!(gap_to_show(&gaps, &own_prog, &open, &updated), None);
		assert_eq!(update_line("CSE 29"), "Update CSE 29");
	}

	#[test]
	fn overdue_to_ask_keeps_open_deadlines_within_a_week_oldest_first_and_skips_asked() {
		let now = parse_date("2026-11-11T14:00").unwrap();
		let list = [
			deadline("newer", "2026-11-10T23:59", None),
			deadline("older", "2026-11-08T23:59", None),
			deadline("too_old", "2026-11-02T23:59", None),
			deadline("ahead", "2026-11-12T23:59", None),
			deadline("done", "2026-11-10T12:00", Some(now)),
			deadline("asked", "2026-11-09T23:59", None),
		];
		let asked = [SharedString::from("asked")];
		let ids: Vec<&str> = overdue_to_ask(&list, &asked, now).into_iter().map(|d| d.id.as_ref()).collect();
		assert_eq!(ids, ["older", "newer"]);
	}
}
