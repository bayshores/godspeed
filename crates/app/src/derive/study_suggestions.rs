//! The Study page's "Coming up" deadlines and "Suggested for <space>" rows, ported from
//! `src/frontend/components/study-page/suggestions-model.ts`. Pure.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_core::study::Tally;

use super::progress::right_words;
use crate::records::progress::{DeadlineProgress, LessonRow, NextUpFile, SpaceProgress, WorkItem};

/// How many deadlines the Study page shows in "Coming up" before "All N".
pub(crate) const COMING_UP_ROWS: usize = 3;
/// How many "Work on next" rows the Study page shows.
pub(crate) const WORK_ON_NEXT_ROWS: usize = 2;

/// One row of "Suggested for <space>" on the Study page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Suggestion {
	Continue(LessonRow),
	NextUp(NextUpFile),
	Path { topic_id: SharedString, name: SharedString, position: usize, total: usize },
	WorkOnNext(WorkItem),
}

/// The open deadlines ahead, soonest first: the Study page's "Coming up".
pub(crate) fn coming_up(data: &SpaceProgress) -> Vec<&DeadlineProgress> {
	data.deadlines.iter().filter(|d| d.days_until >= 0 && !d.done).collect()
}

/// The soonest deadline that hasn't passed, isn't done, and covers files.
pub(crate) fn upcoming_deadline(deadlines: &[DeadlineProgress]) -> Option<&DeadlineProgress> {
	deadlines.iter().find(|d| d.days_until >= 0 && !d.done && d.has_files)
}

/// The "Work on next" list the Study page draws from: the soonest open deadline with files,
/// else the space-wide list.
pub(crate) fn work_on_next_list(data: &SpaceProgress) -> &[WorkItem] {
	upcoming_deadline(&data.deadlines).map_or(data.work_on_next.as_slice(), |d| d.work_on_next.as_slice())
}

/// Builds "Suggested for <space>" rows: Continue (deduplicated against `shown_deadlines`),
/// Next up (the path's next topic, else the earliest unstudied file), and up to two Work on next
/// topics.
pub(crate) fn study_page_suggestions(data: &SpaceProgress, shown_deadlines: &[&DeadlineProgress]) -> Vec<Suggestion> {
	let mut out = Vec::new();
	let in_rows: HashSet<&str> = shown_deadlines.iter().filter_map(|d| d.continue_study_chat_id.as_deref()).collect();
	if let Some(unfinished) = data.lessons.iter().find(|l| l.unfinished && !in_rows.contains(l.chat_id.as_ref())) {
		out.push(Suggestion::Continue(unfinished.clone()));
	}
	if let Some(path) = &data.path
		&& let Some(next_id) = &path.next_id
		&& let Some(pos) = path.topics.iter().position(|t| &t.id == next_id)
	{
		let topic = &path.topics[pos];
		out.push(Suggestion::Path { topic_id: topic.id.clone(), name: topic.name.clone(), position: pos + 1, total: path.topics.len() });
	} else if let Some(file) = &data.next_up_file {
		out.push(Suggestion::NextUp(file.clone()));
	}
	for item in work_on_next_list(data).iter().take(WORK_ON_NEXT_ROWS) {
		out.push(Suggestion::WorkOnNext(item.clone()));
	}
	out
}

/// Subtitle line under a suggestion's name, matching `suggestionLine` in `suggestions-model.ts`.
pub(crate) fn suggestion_line(suggestion: &Suggestion) -> String {
	match suggestion {
		Suggestion::Continue(lesson) => {
			if let Some(problems) = lesson.problems.filter(|p| p.total > 0) {
				format!("Continue, {} of {} problems done", problems.done, problems.total)
			} else if let Some(step) = lesson.step.filter(|s| s.total > 0 && s.done > 0) {
				format!("Continue, step {} of {}", step.done, step.total)
			} else {
				"Continue".to_owned()
			}
		}
		Suggestion::NextUp(file) => {
			let unit = if file.facts == 1 { "fact" } else { "facts" };
			format!("Next up, {} {unit}", file.facts)
		}
		Suggestion::Path { position, total, .. } => format!("Next up, {position} of {total} on the path"),
		Suggestion::WorkOnNext(item) => {
			let label = if item.answered > 0 {
				right_words(Tally { right: item.right as usize, hinted: item.hinted as usize, wrong: 0, dont_know: 0, answered: item.answered as usize, rate: item.rate })
			} else {
				"not tested".to_owned()
			};
			format!("Work on next, {label}")
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn deduplicates_continue_against_shown_deadlines_prefers_path_and_caps_work_on_next() {
		let payload = json!({
			"overall": {
				"counts": { "strong": 1, "shaky": 1, "weak": 2, "untested": 1 },
				"workOnNext": [
					{ "topicId": "t1", "name": "Bayes", "status": "weak" },
					{ "topicId": "t2", "name": "Sets", "status": "shaky" },
					{ "topicId": "t3", "name": "Graphs", "status": "untested" }
				]
			},
			"topics": [
				{ "id": "t1", "rate": 0.2, "right": 1, "hinted": 0, "answered": 5 },
				{ "id": "t2", "rate": 0.5, "right": 2, "hinted": 1, "answered": 4 },
				{ "id": "t3", "rate": null, "right": 0, "hinted": 0, "answered": 0 }
			],
			"nextUp": { "fileId": "f2", "displayName": "Week 3.pdf", "facts": 12 },
			"path": {
				"goal": "Probability",
				"nextId": "p2",
				"topics": [
					{ "id": "p1", "name": "Counting", "covers": "Rules" },
					{ "id": "p2", "name": "Bayes", "covers": "Conditioning" }
				]
			},
			"deadlines": [
				{ "id": "dl_past", "date": "2026-01-01", "daysUntil": -2, "done": false, "files": [{ "id": "f0" }] },
				{ "id": "dl_1", "date": "2026-12-01", "daysUntil": 2, "done": false, "files": [{ "id": "f1" }], "continueStudy": { "chatId": "c_dl" }, "workOnNext": [{ "topicId": "t1", "name": "Bayes", "status": "weak" }, { "topicId": "t3", "name": "Graphs", "status": "untested" }, { "topicId": "t2", "name": "Sets", "status": "shaky" }] }
			],
			"lessons": [
				{ "chatId": "c_dl", "title": "In deadline", "kind": "study", "updatedAt": "2026-11-29T12:00:00Z", "unfinished": true, "step": { "done": 2, "total": 4 } },
				{ "chatId": "c_other", "title": "Conditional", "kind": "study", "updatedAt": "2026-11-28T12:00:00Z", "unfinished": true, "step": { "done": 2, "total": 4 } }
			]
		});
		let progress = SpaceProgress::from_payload(&payload);
		let up = coming_up(&progress);
		assert_eq!(up.len(), 1);
		assert_eq!(up[0].id.as_ref(), "dl_1");

		let rows = study_page_suggestions(&progress, &up);
		assert_eq!(rows.len(), 4);
		assert_eq!(suggestion_line(&rows[0]), "Continue, step 2 of 4");
		assert_eq!(suggestion_line(&rows[1]), "Next up, 2 of 2 on the path");
		assert_eq!(suggestion_line(&rows[2]), "Work on next, 1 of 5 right");
		assert_eq!(suggestion_line(&rows[3]), "Work on next, not tested");

		// Without a path, NextUp falls back to the earliest unstudied file.
		let mut no_path = progress;
		no_path.path = None;
		let rows_no_path = study_page_suggestions(&no_path, &[]);
		assert_eq!(suggestion_line(&rows_no_path[0]), "Continue, step 2 of 4");
		assert_eq!(suggestion_line(&rows_no_path[1]), "Next up, 12 facts");
	}
}
