//! FSRS-lite memory stability, retrievability and recency-weighted mastery over existing
//! timestamped answers. Pure and deterministic — nothing extra is written to disk.

use gs_base::time;
use gs_json::Json;

use super::progress::{TopicStatus, days_between, topic_status};
use crate::spaces::today_note::local_day;

/// Minimum graded answers before a topic can earn "strong" standing. One right answer alone stays
/// "shaky" until reinforced.
pub(crate) const MIN_STRONG_ANSWERS: usize = 2;

/// Retrievability floor for keeping "strong" standing: once estimated retention drops below this,
/// the topic softens to "shaky" so it resurfaces in Work on next.
pub(crate) const RETENTION_STRONG_FLOOR: f64 = 0.85;

/// Exponential decay weight per older answer in recency-weighted accuracy (newest = 1.0).
const RECENCY_DECAY: f64 = 0.85;

/// Maximum stability in days (~6 months).
const MAX_STABILITY_DAYS: f64 = 180.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryOutcome {
	Right,
	Hinted,
	Missed,
}

impl MemoryOutcome {
	pub(crate) fn from_answer(outcome: &str) -> Option<MemoryOutcome> {
		match outcome {
			"right" => Some(MemoryOutcome::Right),
			"hinted" => Some(MemoryOutcome::Hinted),
			"wrong" | "dontKnow" => Some(MemoryOutcome::Missed),
			_ => None,
		}
	}
}

/// Estimated FSRS-lite memory state of one topic after walking its dated answers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MemoryState {
	/// Days until estimated retrievability falls to 90%.
	pub stability: f64,
	/// Topic difficulty on a 1..=10 scale.
	pub difficulty: f64,
	/// Local calendar day (`YYYY-MM-DD`) of the latest counted answer.
	pub last_day: String,
	/// Whether the latest counted day ended on a right or hinted answer.
	pub last_right: bool,
	/// Whether the topic has ever had a right or hinted day.
	pub has_right: bool,
}

/// FSRS-4.5 power-law forgetting curve: returns 1.0 on the same day, 0.90 when `elapsed == stability`.
pub(crate) fn retrievability(elapsed_days: i64, stability: f64) -> f64 {
	if elapsed_days <= 0 {
		return 1.0;
	}
	1.0 / (1.0 + (elapsed_days as f64) / (9.0 * stability.max(0.5)))
}

/// Walks chronological `(local_day, outcome)` entries for one topic. Same-day entries collapse to
/// the day's final outcome so repeating quizzes in one sitting does not inflate multi-day stability.
pub(crate) fn memory_state(timed: &[(String, MemoryOutcome)]) -> Option<MemoryState> {
	let mut days: Vec<(&str, MemoryOutcome)> = Vec::new();
	for (day, outcome) in timed {
		match days.last_mut() {
			Some(last) if last.0 == day.as_str() => last.1 = *outcome,
			_ => days.push((day.as_str(), *outcome)),
		}
	}
	let &(first_day, first_outcome) = days.first()?;
	let (mut stability, mut difficulty, mut has_right, mut last_right) = match first_outcome {
		MemoryOutcome::Right => (2.0, 4.5, true, true),
		MemoryOutcome::Hinted => (1.2, 5.5, true, true),
		MemoryOutcome::Missed => (1.0, 7.0, false, false),
	};
	let mut last_day = first_day;
	for &(day, outcome) in &days[1..] {
		let elapsed = days_between(last_day, day).max(0);
		let r = retrievability(elapsed, stability);
		match outcome {
			MemoryOutcome::Right => {
				if elapsed >= 1 {
					if !has_right {
						stability = 2.0;
					} else {
						let gain = 1.0 + 0.5_f64.exp() * (11.0 - difficulty) * stability.powf(-0.15) * ((0.9 * (1.0 - r)).exp() - 1.0);
						stability = (stability * gain.max(1.05)).clamp(2.0, MAX_STABILITY_DAYS);
					}
					difficulty = (difficulty - 0.35).clamp(1.0, 10.0);
				}
				has_right = true;
				last_right = true;
			}
			MemoryOutcome::Hinted => {
				if elapsed >= 1 {
					stability = if !has_right { 1.2 } else { (stability * 1.15).clamp(1.0, MAX_STABILITY_DAYS) };
					difficulty = (difficulty + 0.15).clamp(1.0, 10.0);
				}
				has_right = true;
				last_right = true;
			}
			MemoryOutcome::Missed => {
				stability = (0.35 * stability.sqrt()).clamp(1.0, 4.0);
				difficulty = (difficulty + 0.85).clamp(1.0, 10.0);
				last_right = false;
			}
		}
		last_day = day;
	}
	Some(MemoryState { stability, difficulty, last_day: last_day.to_owned(), last_right, has_right })
}

/// Days until the topic's next review (90% target retention), shortened for an approaching open
/// deadline (`deadline_days >= 1`). A fresh miss comes back in 1–2 days so gaps are repaired fast.
pub(crate) fn review_interval(state: &MemoryState, deadline_days: Option<i64>) -> i64 {
	let base = if !state.last_right {
		(state.stability.round() as i64).clamp(1, 2)
	} else {
		(state.stability.round() as i64).clamp(2, MAX_STABILITY_DAYS as i64)
	};
	match deadline_days.filter(|n| *n >= 1) {
		Some(n) => base.min(2.max((n + 2) / 3)),
		None => base,
	}
}

/// Exponentially recency-weighted accuracy over chronological graded answers (newest has weight
/// 1.0, each earlier answer decays by `RECENCY_DECAY`). Early learning misses fade as the learner
/// masters the topic; recent misses show up immediately.
pub(crate) fn recency_rate(answers: &[&Json], hinted_weight: f64) -> Option<f64> {
	if answers.is_empty() {
		return None;
	}
	let mut weighted_score = 0.0;
	let mut weight_sum = 0.0;
	let mut weight = 1.0;
	for a in answers.iter().rev() {
		let score = match a["outcome"].as_str() {
			Some("right") => 1.0,
			Some("hinted") => hinted_weight,
			_ => 0.0,
		};
		weighted_score += score * weight;
		weight_sum += weight;
		weight *= RECENCY_DECAY;
	}
	Some(weighted_score / weight_sum)
}

/// Parses an ISO timestamp into its local calendar day (`YYYY-MM-DD`).
pub(crate) fn local_day_of(at: &Json) -> Option<String> {
	at.as_str().and_then(time::parse_date).map(local_day)
}

/// Derives memory state and today's retrievability from a topic's chronological graded answers.
pub(crate) fn topic_memory(answers: &[&Json], today: &str) -> Option<(MemoryState, f64)> {
	if today.is_empty() {
		return None;
	}
	let timed: Vec<(String, MemoryOutcome)> = answers
		.iter()
		.filter_map(|a| Some((local_day_of(&a["answeredAt"])?, MemoryOutcome::from_answer(a["outcome"].str_or_empty())?)))
		.collect();
	let state = memory_state(&timed)?;
	let elapsed = days_between(&state.last_day, today).max(0);
	let r = retrievability(elapsed, state.stability);
	Some((state, r))
}

/// Topic standing combining recency-weighted accuracy, minimum evidence (`MIN_STRONG_ANSWERS`),
/// and forgetting decay (`RETENTION_STRONG_FLOOR`).
pub(crate) fn mastery_status(rate: Option<f64>, answered: usize, ret: Option<f64>) -> TopicStatus {
	if answered == 0 {
		return TopicStatus::Untested;
	}
	let base = topic_status(rate);
	if base == TopicStatus::Strong && (answered < MIN_STRONG_ANSWERS || ret.is_some_and(|r| r < RETENTION_STRONG_FLOOR)) {
		return TopicStatus::Shaky;
	}
	base
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn ans(outcome: &str, day: &str) -> Json {
		json!({ "outcome": outcome, "answeredAt": format!("{day}T12:00:00") })
	}

	#[test]
	fn single_right_answer_never_reaches_strong() {
		assert_eq!(mastery_status(Some(1.0), 1, Some(1.0)), TopicStatus::Shaky);
		assert_eq!(mastery_status(Some(1.0), 2, Some(1.0)), TopicStatus::Strong);
	}

	#[test]
	fn stale_strong_topic_softens_to_shaky_when_retrievability_decays() {
		let a1 = ans("right", "2026-10-01");
		let a2 = ans("right", "2026-10-03");
		let list = [&a1, &a2];
		let (state, fresh_r) = topic_memory(&list, "2026-10-04").unwrap();
		assert!(fresh_r >= RETENTION_STRONG_FLOOR);
		assert_eq!(mastery_status(Some(1.0), 2, Some(fresh_r)), TopicStatus::Strong);

		let (_, stale_r) = topic_memory(&list, "2026-11-20").unwrap();
		assert!(stale_r < RETENTION_STRONG_FLOOR, "expected decay below 0.85, got {stale_r} (S={})", state.stability);
		assert_eq!(mastery_status(Some(1.0), 2, Some(stale_r)), TopicStatus::Shaky);
	}

	#[test]
	fn recency_weighting_lets_recovery_overcome_early_misses() {
		let items = [
			ans("wrong", "2026-10-01"),
			ans("wrong", "2026-10-01"),
			ans("right", "2026-10-03"),
			ans("right", "2026-10-05"),
			ans("right", "2026-10-09"),
			ans("right", "2026-10-15"),
			ans("right", "2026-10-25"),
		];
		let refs: Vec<&Json> = items.iter().collect();
		let recent = recency_rate(&refs, 0.6).unwrap();
		// Raw lifetime average is 5/7 = 0.714 (shaky), whereas 5 consecutive recent rights reach strong.
		assert!(recent >= 0.80, "recent={recent}");
		assert!(recent > 5.0 / 7.0);
	}

	#[test]
	fn stability_grows_on_spaced_reviews_and_drops_sharply_on_miss() {
		let spaced = [
			("2026-10-01".into(), MemoryOutcome::Right),
			("2026-10-03".into(), MemoryOutcome::Right),
			("2026-10-08".into(), MemoryOutcome::Right),
			("2026-10-20".into(), MemoryOutcome::Right),
		];
		let s = memory_state(&spaced).unwrap();
		assert!(s.stability > 10.0, "expected growing stability, got {}", s.stability);
		let mut lapsed = spaced.to_vec();
		lapsed.push(("2026-10-25".into(), MemoryOutcome::Missed));
		let after = memory_state(&lapsed).unwrap();
		assert!(after.stability <= 4.0);
		assert!(!after.last_right);
		assert!(review_interval(&after, None) <= 2);
	}

	#[test]
	fn same_day_repeats_do_not_inflate_stability() {
		let crammed = [
			("2026-10-01".into(), MemoryOutcome::Right),
			("2026-10-01".into(), MemoryOutcome::Right),
			("2026-10-01".into(), MemoryOutcome::Right),
		];
		let s = memory_state(&crammed).unwrap();
		assert!((s.stability - 2.0).abs() < 1e-6);
	}
}
