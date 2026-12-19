//! The trackpad's tap when something snaps into place: on the Mac, the system's alignment haptic;
//! on Windows and Linux, nothing. `derive::haptic` decides when a snap has happened.

/// Taps the trackpad once. Tests count the taps instead, so a test run never buzzes the laptop it
/// runs on.
pub(crate) fn snap() {
	if cfg!(test) {
		#[cfg(test)]
		taps::count();
	} else {
		play();
	}
}

/// The real tap: the Mac's, and nothing on Windows and Linux.
fn play() {
	#[cfg(target_os = "macos")]
	super::mac::haptic::snap();
}

#[cfg(test)]
pub(crate) mod taps {
	use std::cell::Cell;

	thread_local! {
		static TAPS: Cell<usize> = const { Cell::new(0) };
	}

	pub(super) fn count() {
		TAPS.with(|taps| taps.set(taps.get() + 1));
	}

	/// How many taps this thread has asked for so far. Only the Mac's window tests read it.
	#[cfg(target_os = "macos")]
	pub(crate) fn so_far() -> usize {
		TAPS.with(Cell::get)
	}
}
