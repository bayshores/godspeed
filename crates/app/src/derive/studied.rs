//! Home's line on studying, ported from today's browser (`studiedLine` in `studied-model.ts`) with
//! its tests: the days of the last 7 (today and the six before) with an answer in any open space or
//! in a lesson with no space, and the answers.

use std::collections::HashSet;

use gs_core::spaces::today_note::local_day;
use gs_core::study::deadline_plan::add_days;

use crate::records::progress::SpaceProgress;

const DAYS: usize = 7;

#[derive(Debug, PartialEq)]
pub(crate) struct Studied {
	/// Each of the last 7 days, oldest first: whether it has an answer.
	pub(crate) days: [bool; DAYS],
	/// "4 of 7 days".
	pub(crate) count: String,
	/// "You studied 4 of the last 7 days and answered 31 questions."
	pub(crate) line: String,
}

/// A lesson listed twice in one payload counts once.
pub(crate) fn studied(payloads: &[&SpaceProgress], now_ms: i64) -> Studied {
	let today = local_day(now_ms);
	let days: Vec<String> = (0..DAYS).rev().map(|back| add_days(&today, -(back as i64))).collect();
	let mut answers = [0_u32; DAYS];
	for payload in payloads {
		let mut seen = HashSet::new();
		for lesson in payload.lessons.iter().filter(|lesson| seen.insert(&lesson.chat_id)) {
			for at in lesson.answers.iter().filter_map(|answer| answer.at) {
				if let Some(day) = days.iter().position(|day| *day == local_day(at)) {
					answers[day] += 1;
				}
			}
		}
	}
	let lit = answers.map(|n| n > 0);
	let (studied, total) = (lit.iter().filter(|day| **day).count(), answers.iter().sum::<u32>());
	let line = if total == 0 {
		"No studying in the last 7 days.".to_owned()
	} else {
		format!("You studied {studied} of the last 7 days and answered {total} {}.", if total == 1 { "question" } else { "questions" })
	};
	Studied { days: lit, count: format!("{studied} of 7 days"), line }
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;
	use gs_base::time::parse_date;

	use super::*;
	use crate::records::progress::LessonRow;
	use crate::records::space_study::{Answered, Outcome};

	/// A local moment in Nov 2026.
	fn at(day: u32, hour: u32, minute: u32) -> i64 {
		parse_date(&format!("2026-11-{day:02}T{hour:02}:{minute:02}")).unwrap()
	}

	fn lesson(chat_id: &str, times: &[i64]) -> LessonRow {
		LessonRow { chat_id: chat_id.into(), title: chat_id.into(), kind: "study".into(), updated_at: String::new(), unfinished: false, step: None, problems: None, stop_next: None, in_topic: None, answers: times.iter().map(|at| Answered { at: Some(*at), outcome: Outcome::Right, question: SharedString::default() }).collect(), deadline_id: None }
	}

	fn space(lessons: Vec<LessonRow>) -> SpaceProgress {
		SpaceProgress { lessons, ..SpaceProgress::default() }
	}

	fn line(payloads: &[SpaceProgress], now: i64) -> String {
		studied(&payloads.iter().collect::<Vec<_>>(), now).line
	}

	#[test]
	fn it_counts_today_and_the_six_days_before_it_local_midnight_the_boundary() {
		// Friday the 13th: the window starts Saturday the 7th at 00:00.
		let payloads = [space(vec![lesson("l", &[at(6, 23, 55), at(7, 0, 5), at(13, 9, 0)])])];
		assert_eq!(line(&payloads, at(13, 12, 0)), "You studied 2 of the last 7 days and answered 2 questions.");
		let shown = studied(&payloads.iter().collect::<Vec<_>>(), at(13, 12, 0));
		assert_eq!((shown.days, shown.count.as_str()), ([true, false, false, false, false, false, true], "2 of 7 days"));
	}

	#[test]
	fn it_runs_across_a_monday() {
		assert_eq!(line(&[space(vec![lesson("l", &[at(15, 20, 0), at(10, 9, 0)])])], at(16, 8, 0)), "You studied 2 of the last 7 days and answered 2 questions.");
	}

	#[test]
	fn answers_from_several_spaces_on_one_day_count_as_one_day_and_all_count_as_answers() {
		let payloads = [space(vec![lesson("a", &[at(10, 9, 0), at(10, 10, 0)])]), space(vec![lesson("b", &[at(10, 20, 0)]), lesson("c", &[at(12, 8, 0)])])];
		assert_eq!(line(&payloads, at(13, 12, 0)), "You studied 2 of the last 7 days and answered 4 questions.");
	}

	#[test]
	fn a_day_with_an_answer_only_in_a_lesson_with_no_space_counts() {
		assert_eq!(line(&[space(vec![]), space(vec![lesson("loose", &[at(12, 9, 0)])])], at(13, 12, 0)), "You studied 1 of the last 7 days and answered 1 question.");
	}

	#[test]
	fn a_lesson_listed_twice_counts_once() {
		let twice = lesson("a", &[at(11, 12, 0)]);
		assert_eq!(line(&[space(vec![twice.clone(), twice])], at(13, 12, 0)), "You studied 1 of the last 7 days and answered 1 question.");
	}

	#[test]
	fn no_answers_in_the_last_7_days() {
		let shown = studied(&[&space(vec![lesson("old", &[at(2, 12, 0)])])], at(13, 12, 0));
		assert_eq!((shown.line.as_str(), shown.count.as_str(), shown.days), ("No studying in the last 7 days.", "0 of 7 days", [false; 7]));
	}
}
