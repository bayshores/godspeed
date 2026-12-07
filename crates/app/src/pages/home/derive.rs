//! Pure derivations for Home's single-chat resume strip, relative deadlines, urgent deadline tab
//! badge, and Quick check target space.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_core::study::homework::has_problems;

use super::{HomeDeadline, HomeResume, SpaceRef};
use crate::derive::home::month_day;
use crate::derive::one_window::urgent_deadline_badge;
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

pub(super) fn pick_quick_check_space(open: &[SpaceRef], progress_by_space: &HashMap<SharedString, &SpaceProgress>) -> Option<SharedString> {
	open.iter()
		.find(|sp| progress_by_space.get(&sp.id).is_some_and(|p| p.due_reviews > 0))
		.map(|sp| sp.id.clone())
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;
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

		assert_eq!(pick_quick_check_space(&open, &by_space), Some(SharedString::from("spc_2")));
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
