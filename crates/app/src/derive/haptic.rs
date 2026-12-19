//! When a snap earns a tap on the trackpad (`os::haptic::snap`): only when something has really
//! come to rest on a mark, and once for each time it does.

/// How far a dragged cluster must end from where it began, in layout units, to count as moved.
/// The same distance the graph uses to save a neighbor's new place.
const SETTLE_MOVE: f32 = 1.;

/// A slider's knob comes onto `next` by the pointer: a tap when that is a different stop than the
/// one it showed (`shown`, none when nothing was shown yet) and the stop is marked. Staying on a
/// stop, or passing an unmarked one, is silent, so one snap taps once however long the pointer
/// stays on it.
pub(crate) fn slider_lands_on_mark(shown: Option<usize>, next: usize, marked: bool) -> bool {
	marked && shown != Some(next)
}

/// A dragged graph cluster is let go: a tap when it ends away from where it began, and none when
/// it was dragged and brought back, so a drop that moved nothing is silent.
pub(crate) fn cluster_settles(start: (f32, f32), end: (f32, f32)) -> bool {
	(end.0 - start.0).hypot(end.1 - start.1) > SETTLE_MOVE
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_slider_taps_only_when_the_knob_comes_onto_a_different_marked_stop() {
		assert!(slider_lands_on_mark(Some(2), 3, true), "a new marked stop taps");
		assert!(slider_lands_on_mark(None, 0, true), "the first stop shown taps when it is marked");
		assert!(!slider_lands_on_mark(Some(3), 3, true), "staying on a stop never taps twice");
		assert!(!slider_lands_on_mark(Some(2), 3, false), "an unmarked stop is silent");
		assert!(!slider_lands_on_mark(None, 3, false), "an unmarked first stop is silent");
	}

	#[test]
	fn a_cluster_taps_only_when_it_settles_away_from_where_it_began() {
		assert!(cluster_settles((10., 10.), (14., 13.)));
		assert!(!cluster_settles((10., 10.), (10., 10.)), "a drop that moved nothing is silent");
		assert!(!cluster_settles((10., 10.), (10.6, 10.6)), "a drift under one unit is silent");
		assert!(cluster_settles((10., 10.), (10., 11.5)));
	}
}
