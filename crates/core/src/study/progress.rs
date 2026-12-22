//! The rest of the file lives in sibling modules and is re-exported here under its TypeScript
//! names.

use gs_base::{num, time};
use gs_json::Json;

pub use super::answers::{collect_answers, facts_by_message, facts_for_answer};
pub use super::derive_progress::derive_progress;
pub use super::fact_progress::{fact_from, fact_mark};
pub use super::path_progress::{graph_topics_of, with_graph_topics};

/// The topic ramp, red to green: CSS colors, so each background keeps them readable.
const RAMP_COLORS: [&str; 5] = ["var(--lh-ramp-1)", "var(--lh-ramp-2)", "var(--lh-ramp-3)", "var(--lh-ramp-4)", "var(--lh-ramp-5)"];
/// Untested (no answers yet): the quietest ink.
const UNTESTED_COLOR: &str = "var(--lh-ink-3)";

/// The step of the topic ramp, 0 (red) to 4 (green), for a right rate (0 to 1); none when untested.
pub fn ramp_step(rate: Option<f64>) -> Option<usize> {
	let rate = rate.filter(|r| r.is_finite())?;
	Some([0.4, 0.55, 0.7, 0.85].iter().take_while(|&&limit| rate >= limit).count())
}

/// The ramp color for a right rate (0 to 1); gray when untested.
#[cfg(test)]
fn ramp_color(rate: Option<f64>) -> &'static str {
	ramp_step(rate).map_or(UNTESTED_COLOR, |step| RAMP_COLORS[step])
}

/// The ramp color capped to match a topic's derived mastery status, so a topic held back to
/// `shaky` by min-evidence or forgetting decay does not paint as strong green.
pub(crate) fn status_color(rate: Option<f64>, status: TopicStatus) -> &'static str {
	let Some(step) = ramp_step(rate) else {
		return UNTESTED_COLOR;
	};
	let capped = match status {
		TopicStatus::Untested => return UNTESTED_COLOR,
		TopicStatus::Weak => step.min(1),
		TopicStatus::Shaky => step.min(3),
		TopicStatus::Strong => step,
	};
	RAMP_COLORS[capped]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopicStatus {
	Strong,
	Shaky,
	Weak,
	Untested,
}

impl TopicStatus {
	pub fn as_str(self) -> &'static str {
		match self {
			TopicStatus::Strong => "strong",
			TopicStatus::Shaky => "shaky",
			TopicStatus::Weak => "weak",
			TopicStatus::Untested => "untested",
		}
	}

	pub fn parse(text: &str) -> Option<TopicStatus> {
		[TopicStatus::Strong, TopicStatus::Shaky, TopicStatus::Weak, TopicStatus::Untested].into_iter().find(|s| s.as_str() == text)
	}
}

/// Strong at 85% right or more, shaky from 55%, weak below, untested with no answers.
pub fn topic_status(rate: Option<f64>) -> TopicStatus {
	match rate {
		None => TopicStatus::Untested,
		Some(r) if r >= 0.85 => TopicStatus::Strong,
		Some(r) if r >= 0.55 => TopicStatus::Shaky,
		Some(_) => TopicStatus::Weak,
	}
}

/// Whole days from `today` to `date` (both `YYYY-MM-DD`), rounded like Math.round.
pub fn days_between(today: &str, date: &str) -> i64 {
	let utc = |d: &str| {
		let mut p = d.split('-').map(|x| x.parse::<i64>().unwrap_or(0));
		let (y, m, day) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
		(time::days_from_civil(y, 1, 1) + month_offset(y, m) + day - 1) as f64
	};
	num::math_round(utc(date) - utc(today)) as i64
}

/// The calendar days to write for a time `gap_ms` long that spans `days` of them. None when it is
/// written in hours: under 24 hours, or on the 25-hour day the clocks go back, when 24 hours can
/// be left before the same date ends.
pub fn days_to_write(gap_ms: i64, days: i64) -> Option<i64> {
	(gap_ms >= time::DAY_MS && days >= 1).then_some(days)
}

/// The minutes to write for a time `gap_ms` long that is under an hour: rounded up, at least 1.
pub fn minutes_to_write(gap_ms: i64) -> i64 {
	((gap_ms + time::MINUTE_MS - 1) / time::MINUTE_MS).max(1)
}

/// Days from Jan 1 to the first of month `m` (1-based; overflowing months roll into later years
/// like Date.UTC).
fn month_offset(y: i64, m: i64) -> i64 {
	let (y2, m2) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
	time::days_from_civil(y2, m2, 1) - time::days_from_civil(y, 1, 1)
}

/// A quiz answer's outcome: "right", "wrong", "dontKnow", or None (not graded or dismissed).
pub(crate) fn answer_outcome(ad: &Json) -> Option<&'static str> {
	if ad["dismissed"].truthy() || ad["kind"].as_str() != Some("quiz") {
		return None;
	}
	if ad["dontKnow"].truthy() {
		return Some("dontKnow");
	}
	ad["correct"].as_bool().map(|c| if c { "right" } else { "wrong" })
}

/// An object with a string `kind`.
pub(crate) fn is_answer_data(v: &Json) -> bool {
	v["kind"].as_str().is_some()
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn days_and_outcomes() {
		assert_eq!(days_between("2026-11-09", "2026-11-17"), 8);
		assert_eq!(days_between("2026-11-09", "2026-10-31"), -9);
		assert_eq!(days_between("2026-12-31", "2027-01-01"), 1);
		assert_eq!(answer_outcome(&json!({ "kind": "quiz", "correct": true })), Some("right"));
		assert_eq!(answer_outcome(&json!({ "kind": "quiz" })), None);
		assert_eq!(answer_outcome(&json!({ "kind": "explain", "correct": true })), None);
	}

	#[test]
	fn a_time_is_written_in_days_only_when_it_reaches_another_date() {
		assert_eq!(days_to_write(25 * time::HOUR_MS, 1), Some(1));
		assert_eq!(days_to_write(time::DAY_MS - 1, 1), None, "tomorrow, but under 24 hours away");
		assert_eq!(days_to_write(time::DAY_MS + 29 * time::MINUTE_MS, 0), None, "00:30 to 23:59 on the day the clocks go back");
	}

	#[test]
	fn statuses_and_colors_cut_at_the_same_rates() {
		let at = |r| (topic_status(Some(r)).as_str(), ramp_color(Some(r)));
		assert_eq!(at(0.85), ("strong", "var(--lh-ramp-5)"));
		assert_eq!(at(0.849), ("shaky", "var(--lh-ramp-4)"));
		assert_eq!(at(0.7), ("shaky", "var(--lh-ramp-4)"));
		assert_eq!(at(0.55), ("shaky", "var(--lh-ramp-3)"));
		assert_eq!(at(0.54), ("weak", "var(--lh-ramp-2)"));
		assert_eq!(at(0.4), ("weak", "var(--lh-ramp-2)"));
		assert_eq!(at(0.39), ("weak", "var(--lh-ramp-1)"));
		assert_eq!((topic_status(None), ramp_color(None)), (TopicStatus::Untested, "var(--lh-ink-3)"));
		assert_eq!(ramp_color(Some(f64::NAN)), "var(--lh-ink-3)");
		assert_eq!([0.39, 0.4, 0.55, 0.7, 0.85].map(|r| ramp_step(Some(r))), [Some(0), Some(1), Some(2), Some(3), Some(4)]);
		assert_eq!((ramp_step(None), ramp_step(Some(f64::NAN))), (None, None));
		assert_eq!(TopicStatus::parse("weak"), Some(TopicStatus::Weak));
	}
}
