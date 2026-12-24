//! When background work on the graph that failed is asked for again.

use std::collections::HashMap;

/// How long after a failure the work is asked for again. Each failure in a row doubles the wait, up
/// to the most: a run can send a lot of text, and one that always fails would use up the learner's
/// plan.
pub(crate) const FIRST_RETRY_MS: i64 = 10 * 60_000;
pub(crate) const MOST_RETRY_MS: i64 = 4 * 60 * 60_000;

struct Retry {
	due: i64,
	/// How long the wait is in all.
	wait: i64,
}

/// The work whose last run failed, by the space or lesson it is for.
#[derive(Default)]
pub(crate) struct Retries(HashMap<String, Retry>);

impl Retries {
	/// A run for `key` ended at `now_ms`: a failure waits to be asked for again, anything else does not.
	pub(crate) fn ended(&mut self, key: &str, failed: bool, now_ms: i64) {
		let last = self.0.remove(key);
		if failed {
			let wait = last.map_or(FIRST_RETRY_MS, |last| (last.wait * 2).min(MOST_RETRY_MS));
			self.0.insert(key.to_owned(), Retry { due: now_ms + wait, wait });
		}
	}

	pub(crate) fn forget(&mut self, key: &str) {
		self.0.remove(key);
	}

	/// What waits no longer at `now_ms`.
	pub(crate) fn due(&self, now_ms: i64) -> Vec<String> {
		self.0.iter().filter(|(_, retry)| now_ms >= retry.due).map(|(key, _)| key.clone()).collect()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_wait_doubles_with_each_failure_in_a_row_up_to_the_most() {
		let mut retries = Retries::default();
		for wait in [FIRST_RETRY_MS, 2 * FIRST_RETRY_MS, 4 * FIRST_RETRY_MS, 8 * FIRST_RETRY_MS, 16 * FIRST_RETRY_MS, MOST_RETRY_MS, MOST_RETRY_MS] {
			retries.ended("chat_1", true, 1_000);
			assert!(retries.due(1_000 + wait - 1).is_empty(), "asked before {wait} ms are over");
			assert_eq!(retries.due(1_000 + wait), ["chat_1"]);
		}
		retries.ended("chat_1", false, 1_000);
		assert!(retries.due(i64::MAX).is_empty(), "a run that worked is not asked for again");
		retries.ended("chat_1", true, 1_000);
		assert_eq!(retries.due(1_000 + FIRST_RETRY_MS), ["chat_1"], "the wait starts over after a run that worked");
	}
}
