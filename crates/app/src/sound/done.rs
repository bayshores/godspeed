//! When the teacher's reply sound plays, mirroring `src/frontend/components/teacher/done-sound-model.ts`.
//!
//! A settled reply plays the done sound only while godspeed is not the active front window, and
//! collapses replies that arrive within `DONE_GAP_MS` of the last played reply sound into one.

/// Two replies arriving this close together play only one sound.
pub(crate) const DONE_GAP_MS: i64 = 2_000;

/// Returns whether a settled teacher turn should play the done sound at `now`.
pub(crate) fn done_plays(focused: bool, last_at: Option<i64>, now: i64) -> bool {
	if last_at.is_some_and(|at| now - at < DONE_GAP_MS) {
		return false;
	}
	!focused
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn done_sound_respects_window_focus_and_gap() {
		assert!(!done_plays(true, None, 10_000), "silent while the window is active");
		assert!(done_plays(false, None, 10_000), "plays when the window is inactive");
		assert!(!done_plays(false, Some(10_000), 11_999), "suppresses a second reply inside 2000 ms");
		assert!(done_plays(false, Some(10_000), 12_000), "plays again at 2000 ms");
		assert!(!done_plays(true, Some(10_000), 20_000), "still silent when active after the gap");
	}
}
