//! Pure derivations for Home's cross-space chat rail, single-chat resume strip, relative deadlines,
//! urgent deadline tab badge, and Quick check target space.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::study::homework::has_problems;

use super::{HomeChatRow, HomeDeadline, HomeResume, SpaceRef};
use crate::derive::home::month_day;
use crate::derive::one_window::urgent_deadline_badge;
use crate::derive::search::LessonSummary;
use crate::derive::time_left::long;
use crate::records::deadlines::Deadline;
use crate::records::progress::{LessonRow, SpaceProgress};

/// Picks the newest unfinished planned chat across all open spaces and unspaced chats. Returns
/// `None` when no unfinished chat exists.
pub(super) fn pick_home_resume(
	open: &[SpaceRef],
	progress_by_space: &HashMap<SharedString, &SpaceProgress>,
	no_space: Option<&SpaceProgress>,
) -> Option<HomeResume> {
	let mut newest: Option<(&LessonRow, Option<usize>)> = None;
	for space in open {
		let Some(prog) = progress_by_space.get(&space.id) else { continue };
		for lesson in prog.lessons.iter().filter(|l| l.unfinished) {
			if newest.is_none_or(|(best, _)| lesson.updated_at > best.updated_at) {
				newest = Some((lesson, Some(space.color_index)));
			}
		}
	}
	if let Some(prog) = no_space {
		for lesson in prog.lessons.iter().filter(|l| l.unfinished) {
			if newest.is_none_or(|(best, _)| lesson.updated_at > best.updated_at) {
				newest = Some((lesson, None));
			}
		}
	}
	newest.map(|(lesson, space_color)| {
		let next_step = lesson
			.stop_next
			.clone()
			.or_else(|| lesson.in_topic.clone())
			.map(|s| SharedString::from(s.trim().to_owned()))
			.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(lesson.title.trim()));
		HomeResume {
			chat_id: lesson.chat_id.clone(),
			title: lesson.title.clone(),
			next_step,
			space_color,
		}
	})
}

/// Builds the cross-space chat list for Home's left column, merging saved sessions and progress
/// rows newest-first, filtering live when `filter_query` is non-empty (uncapped), or capping to
/// `limit` when collapsed. Returns `(shown_rows, total_unfiltered_count)`.
pub(super) fn home_chat_rows(
	sessions: &[LessonSummary],
	space_lessons: &[(Option<usize>, Option<&str>, &LessonRow)],
	known_spaces: &[SpaceRef],
	filter_query: &str,
	limit: Option<usize>,
) -> (Vec<HomeChatRow>, usize) {
	let by_chat: HashMap<&str, &LessonRow> = space_lessons.iter().map(|(_, _, row)| (row.chat_id.as_ref(), *row)).collect();
	let space_of = |space_id: &Option<SharedString>| {
		space_id.as_deref().and_then(|id| known_spaces.iter().find(|s| s.id.as_ref() == id))
	};

	let mut all: Vec<(SharedString, Option<&str>, HomeChatRow)> = Vec::new();
	let mut seen: HashSet<&str> = HashSet::new();

	for item in sessions {
		seen.insert(item.id.as_ref());
		let prog_row = by_chat.get(item.id.as_ref()).copied();
		let title = prog_row.map_or_else(|| item.title.clone(), |r| r.title.clone());
		let (steps_done, steps_total) = prog_row
			.filter(|r| r.unfinished)
			.and_then(LessonRow::blocks)
			.map_or((0, 0), |c| (c.done, c.total));
		let space = space_of(&item.space_id);
		all.push((
			item.updated_at.clone(),
			space.map(|s| s.name.as_ref()),
			HomeChatRow {
				id: item.id.clone(),
				title,
				color_index: space.map(|s| s.color_index),
				steps_done,
				steps_total,
			},
		));
	}

	for &(color_index, space_name, row) in space_lessons {
		if seen.contains(row.chat_id.as_ref()) {
			continue;
		}
		let (steps_done, steps_total) = if row.unfinished {
			row.blocks().map_or((0, 0), |c| (c.done, c.total))
		} else {
			(0, 0)
		};
		all.push((
			SharedString::from(row.updated_at.clone()),
			space_name,
			HomeChatRow {
				id: row.chat_id.clone(),
				title: row.title.clone(),
				color_index,
				steps_done,
				steps_total,
			},
		));
	}

	all.sort_by(|a, b| b.0.cmp(&a.0));
	let total = all.len();
	let needle = filter_query.trim().to_lowercase();
	if !needle.is_empty() {
		let filtered = all
			.into_iter()
			.filter(|(_, sp_name, row)| {
				row.title.to_lowercase().contains(&needle)
					|| sp_name.is_some_and(|name| name.to_lowercase().contains(&needle))
			})
			.map(|(_, _, row)| row)
			.collect();
		return (filtered, total);
	}

	let mut rows: Vec<HomeChatRow> = all.into_iter().map(|(_, _, row)| row).collect();
	if let Some(cap) = limit {
		rows.truncate(cap);
	}
	(rows, total)
}

/// Splits open cross-space deadlines into one featured next-due item, compact later rows with
/// relative due text, and an optional urgent tab badge (`"3d"`, `"today"`, `"late"`) when a
/// deadline is due within 7 days or overdue.
pub(super) fn home_deadlines(
	open_deadlines: &[Deadline],
	spaces: &[SpaceRef],
	now_ms: i64,
) -> (Option<HomeDeadline>, Vec<HomeDeadline>, Option<SharedString>) {
	if open_deadlines.is_empty() {
		return (None, Vec::new(), None);
	}
	let color_of = |space_id: &str| spaces.iter().find(|s| s.id.as_ref() == space_id).map_or(0, |s| s.color_index);
	let to_item = |dl: &Deadline| {
		let late = dl.due_ms.is_some_and(|ms| ms <= now_ms);
		let due_label: SharedString = match dl.due_ms {
			Some(due) => long(due, now_ms).into(),
			None => month_day(&dl.date).into(),
		};
		HomeDeadline {
			id: dl.id.clone(),
			space_id: dl.space_id.clone(),
			color_index: color_of(&dl.space_id),
			title: dl.name.clone(),
			due_label,
			late,
			homework: has_problems(&dl.kind),
		}
	};

	let mut sorted: Vec<&Deadline> = open_deadlines.iter().collect();
	sorted.sort_by(|a, b| {
		a.due_ms
			.unwrap_or(i64::MAX)
			.cmp(&b.due_ms.unwrap_or(i64::MAX))
			.then_with(|| a.date.cmp(&b.date))
			.then_with(|| a.id.cmp(&b.id))
	});

	let featured_idx = sorted
		.iter()
		.position(|d| d.due_ms.is_some_and(|ms| ms > now_ms))
		.unwrap_or(0);
	let featured = to_item(sorted[featured_idx]);
	let later: Vec<HomeDeadline> = sorted
		.iter()
		.enumerate()
		.filter(|(idx, _)| *idx != featured_idx)
		.map(|(_, dl)| to_item(dl))
		.collect();

	let badge = urgent_deadline_badge(&sorted, now_ms);
	(Some(featured), later, badge)
}

pub(super) fn pick_quick_check_space(
	preferred: Option<&SharedString>,
	open: &[SpaceRef],
	progress_by_space: &HashMap<SharedString, &SpaceProgress>,
) -> Option<SharedString> {
	if let Some(id) = preferred
		&& progress_by_space.get(id).is_some_and(|p| p.due_reviews > 0)
	{
		return Some(id.clone());
	}
	open.iter()
		.find(|sp| progress_by_space.get(&sp.id).is_some_and(|p| p.due_reviews > 0))
		.map(|sp| sp.id.clone())
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;
	use crate::pages::home::HOME_CHATS_PREVIEW_LIMIT;
	use crate::records::progress::Count;

	fn sp(id: &str, name: &str, color_index: usize) -> SpaceRef {
		SpaceRef { id: id.to_owned().into(), name: name.to_owned().into(), color_index }
	}

	fn lesson(chat_id: &str, title: &str, updated_at: &str, unfinished: bool, step: Option<(u32, u32)>, stop_next: Option<&str>) -> LessonRow {
		LessonRow {
			chat_id: chat_id.to_owned().into(),
			title: title.to_owned().into(),
			kind: "study".into(),
			updated_at: updated_at.to_owned(),
			unfinished,
			step: step.map(|(done, total)| Count { done, total }),
			problems: None,
			stop_next: stop_next.map(|s| SharedString::from(s.to_owned())),
			in_topic: None,
			answers: Vec::new(),
			deadline_id: None,
		}
	}

	fn dl(id: &str, space_id: &str, name: &str, kind: &str, iso: &str) -> Deadline {
		Deadline {
			id: id.to_owned().into(),
			space_id: space_id.to_owned().into(),
			space_name: space_id.to_owned().into(),
			name: name.to_owned().into(),
			kind: kind.to_owned().into(),
			date: iso[..10].to_owned(),
			time: None,
			due_ms: parse_date(iso),
			done_at: None,
		}
	}

	#[test]
	fn pick_quick_check_space_skips_spaces_with_zero_due_reviews() {
		let open = vec![sp("spc_1", "Prob", 0), sp("spc_2", "OS", 1)];
		let p1 = SpaceProgress { due_reviews: 0, ..Default::default() };
		let p2 = SpaceProgress { due_reviews: 3, ..Default::default() };
		let mut by_space = HashMap::new();
		by_space.insert(SharedString::from("spc_1"), &p1);
		by_space.insert(SharedString::from("spc_2"), &p2);

		assert_eq!(pick_quick_check_space(None, &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_1")), &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_2")), &open, &by_space), Some(SharedString::from("spc_2")));
	}

	#[test]
	fn pick_quick_check_space_prefers_composer_space_when_it_has_due_reviews() {
		let open = vec![sp("spc_1", "Prob", 0), sp("spc_2", "OS", 1)];
		let p1 = SpaceProgress { due_reviews: 2, ..Default::default() };
		let p2 = SpaceProgress { due_reviews: 1, ..Default::default() };
		let mut by_space = HashMap::new();
		by_space.insert(SharedString::from("spc_1"), &p1);
		by_space.insert(SharedString::from("spc_2"), &p2);

		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_2")), &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(None, &open, &by_space), Some(SharedString::from("spc_1")));
	}

	#[test]
	fn pick_home_resume_returns_newest_unfinished_chat_only_and_omits_duplicate_next_step() {
		let open = vec![sp("spc_prob", "Probability", 3)];
		let p_done = SpaceProgress {
			lessons: vec![lesson("c1", "Finished chat", "2026-12-06T12:00:00Z", false, None, None)],
			..Default::default()
		};
		let mut by_space = HashMap::new();
		by_space.insert(SharedString::from("spc_prob"), &p_done);
		assert_eq!(pick_home_resume(&open, &by_space, None), None);

		let p_active = SpaceProgress {
			lessons: vec![lesson("c_space", "Bayes rule", "2026-12-06T12:00:00Z", true, Some((2, 5)), Some("False positives"))],
			..Default::default()
		};
		let no_space = SpaceProgress {
			lessons: vec![lesson("c_free", "Study habits", "2026-12-06T14:00:00Z", true, Some((1, 3)), Some("Study habits"))],
			..Default::default()
		};
		by_space.insert(SharedString::from("spc_prob"), &p_active);

		let picked = pick_home_resume(&open, &by_space, Some(&no_space)).expect("should pick newer unspaced chat");
		assert_eq!(picked.chat_id.as_ref(), "c_free");
		assert_eq!(picked.space_color, None);
		assert_eq!(picked.next_step, None, "next_step matching title must be omitted");

		let spaced = pick_home_resume(&open, &by_space, None).expect("should pick space chat");
		assert_eq!(spaced.chat_id.as_ref(), "c_space");
		assert_eq!(spaced.space_color, Some(3));
		assert_eq!(spaced.next_step.as_deref(), Some("False positives"));
	}

	#[test]
	fn home_chat_rows_caps_unfiltered_list_and_filters_all_chats_by_title_or_space() {
		let spaces = vec![sp("spc_prob", "Probability", 3), sp("spc_os", "Operating Systems", 1)];
		let sessions: Vec<LessonSummary> = (0..10)
			.map(|i| LessonSummary {
				id: format!("c_{i}").into(),
				title: if i == 9 { "Old Bayes question".into() } else { format!("Topic {i}").into() },
				space_id: if i % 2 == 0 { Some("spc_prob".into()) } else { None },
				updated_at: format!("2026-12-{:02}T12:00:00Z", 20 - i).into(),
			})
			.collect();
		let active = lesson("c_0", "Topic 0", "2026-12-20T12:00:00Z", true, Some((2, 5)), None);
		let space_lessons = vec![(Some(3), Some("Probability"), &active)];

		let (capped, total) = home_chat_rows(&sessions, &space_lessons, &spaces, "", Some(HOME_CHATS_PREVIEW_LIMIT));
		assert_eq!((capped.len(), total), (8, 10));
		assert_eq!((capped[0].steps_done, capped[0].steps_total, capped[0].color_index), (2, 5, Some(3)));
		assert_eq!(capped[1].color_index, None);

		let (filtered, total_f) = home_chat_rows(&sessions, &space_lessons, &spaces, "bayes", Some(HOME_CHATS_PREVIEW_LIMIT));
		assert_eq!((filtered.len(), total_f), (1, 10));
		assert_eq!(filtered[0].id.as_ref(), "c_9");

		let (by_space, _) = home_chat_rows(&sessions, &space_lessons, &spaces, "probability", Some(HOME_CHATS_PREVIEW_LIMIT));
		assert_eq!(by_space.len(), 5);
	}

	#[test]
	fn home_deadlines_formats_relative_due_and_computes_urgent_badge() {
		let now = parse_date("2026-12-05T12:00:00.000Z").unwrap();
		let spaces = vec![sp("spc_prob", "Probability", 3), sp("spc_os", "OS", 1)];
		let late_dl = dl("dl_hw", "spc_os", "Lab 4", "homework", "2026-12-04T10:00");
		let next_dl = dl("dl_mid", "spc_prob", "Midterm 2", "exam", "2026-12-08T12:00");
		let far_dl = dl("dl_fin", "spc_os", "Final", "project", "2026-12-20T23:59");

		let (feat, later, badge) = home_deadlines(&[late_dl.clone(), next_dl, far_dl.clone()], &spaces, now);
		let feat = feat.expect("featured deadline");
		assert_eq!((feat.id.as_ref(), feat.due_label.as_ref(), feat.late, feat.homework), ("dl_mid", "in 3 days", false, false));
		assert_eq!(later.len(), 2);
		assert_eq!((later[0].id.as_ref(), later[0].late, later[0].homework), ("dl_hw", true, true));
		assert_eq!(badge.as_deref(), Some("3d"));

		let (_, _, far_badge) = home_deadlines(&[far_dl], &spaces, now);
		assert_eq!(far_badge, None);

		let (_, _, late_badge) = home_deadlines(&[late_dl], &spaces, now);
		assert_eq!(late_badge.as_deref(), Some("late"));

		let today_dl = dl("dl_today", "spc_prob", "Quiz", "quiz", "2026-12-05T23:59");
		let (_, _, today_badge) = home_deadlines(&[today_dl], &spaces, now);
		assert_eq!(today_badge.as_deref(), Some("today"));
	}

	#[test]
	fn home_deadlines_sorts_unsorted_deadlines_chronologically() {
		let now = parse_date("2026-12-05T12:00:00.000Z").unwrap();
		let spaces = vec![sp("spc_prob", "Probability", 3), sp("spc_os", "OS", 1)];
		let d12 = dl("dl_final", "spc_os", "Final project", "project", "2026-12-17T23:59");
		let d7 = dl("dl_ps5", "spc_prob", "Problem set 5", "homework", "2026-12-12T23:59");
		let d5 = dl("dl_lab4", "spc_os", "Lab 4", "homework", "2026-12-10T23:59");
		let d3 = dl("dl_mid", "spc_prob", "Midterm 2", "exam", "2026-12-08T12:00");
		let mut undated = dl("dl_tbd", "spc_os", "Optional project", "project", "2026-12-30T12:00");
		undated.due_ms = None;

		let (feat, later, badge) = home_deadlines(&[d12, d7, undated, d5, d3], &spaces, now);
		assert_eq!(feat.expect("featured").id.as_ref(), "dl_mid");
		let later_ids: Vec<&str> = later.iter().map(|d| d.id.as_ref()).collect();
		assert_eq!(later_ids, vec!["dl_lab4", "dl_ps5", "dl_final", "dl_tbd"]);
		assert_eq!(badge.as_deref(), Some("3d"));
	}
}
