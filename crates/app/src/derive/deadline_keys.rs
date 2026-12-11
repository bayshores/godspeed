//! What a deadline's own keys can start, decided once for its page and for Ideas. Pure.

use gs_core::mocks::mock::takes_mocks;
use gs_json::Json;

/// Whether `kind` takes practice mocks (`exam`, `quiz`, `interview`).
pub(crate) fn kind_takes_mocks(kind: &str) -> bool {
	takes_mocks(&Json::from(kind))
}

/// Homework is worked on until it is ticked done, past its day too.
pub(crate) fn can_work_on(homework: bool, done: bool) -> bool {
	homework && !done
}

/// A deadline is studied until it is ticked done or its moment has passed.
pub(crate) fn can_study(done: bool, past: bool) -> bool {
	!done && !past
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn an_open_deadline_is_studied_until_its_moment_and_homework_is_worked_on_until_done() {
		assert!(can_study(false, false));
		assert!(!can_study(false, true), "past");
		assert!(!can_study(true, false), "done");
		assert!(can_work_on(true, false));
		assert!(!can_work_on(true, true) && !can_work_on(false, false));
	}
}
