//! When a snap earns a tap on the trackpad (`os::haptic::snap`): a slider's knob coming onto a
//! marked stop, a pane's edge landing on a stop, or a dragged graph cluster let go in a new place,
//! and once for each time it does.

/// How far a dragged graph cluster must end from where it began, in layout units, to count as
/// moved: to be saved in its new place, and to tap.
const MOVED: f32 = 1.;

/// How far a pane's edge must leave a stop it tapped on before it may tap on it again, in points,
/// so a wobble at the stop's border taps once.
const HOLD: f32 = 4.;

/// A slider's knob comes onto `next` by the pointer: a tap when that is a different stop than the
/// one it showed (`shown`, none when nothing was shown yet) and the stop is marked. Staying on a
/// stop, or passing an unmarked one, is silent, so one snap taps once however long the pointer
/// stays on it.
pub(crate) fn slider_lands_on_mark(shown: Option<usize>, next: usize, marked: bool) -> bool {
	marked && shown != Some(next)
}

/// Whether a graph cluster went from `start` to `end`, far enough to be saved there. A cluster
/// let go having moved earns a tap; one dragged out and let go back where it began, none.
pub(crate) fn cluster_moved(start: (f32, f32), end: (f32, f32)) -> bool {
	(end.0 - start.0).hypot(end.1 - start.1) > MOVED
}

/// A pane's edge dragged to the width `next`, having tapped on the stop `held` (none before it
/// has tapped, and none once it has left it by more than `HOLD`): the stop it holds now, and a tap
/// when it comes onto one of the `stops` (its first, least and greatest widths) that it does not
/// hold. Sitting on a stop, or wobbling at its border, taps once.
pub(crate) fn pane_edge_lands(held: Option<f32>, next: f32, stops: [f32; 3]) -> (Option<f32>, bool) {
	let held = held.filter(|stop| (next - stop).abs() <= HOLD);
	if held.is_some() {
		return (held, false);
	}
	let landed = stops.into_iter().find(|stop| *stop == next);
	(landed, landed.is_some())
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
	fn a_cluster_is_moved_only_when_it_ends_away_from_where_it_began() {
		assert!(cluster_moved((10., 10.), (14., 13.)));
		assert!(!cluster_moved((10., 10.), (10., 10.)), "a drop that moved nothing is silent");
		assert!(!cluster_moved((10., 10.), (10.6, 10.6)), "a drift under one unit is silent");
		assert!(cluster_moved((10., 10.), (10., 11.5)));
	}

	#[test]
	fn a_pane_edge_taps_once_on_each_landing_and_not_again_for_a_wobble_at_the_stop() {
		let stops = [296., 260., 520.];
		assert_eq!(pane_edge_lands(None, 296., stops), (Some(296.), true), "a stop reached taps");
		assert_eq!(pane_edge_lands(None, 260., stops), (Some(260.), true));
		assert_eq!(pane_edge_lands(None, 520., stops), (Some(520.), true));
		assert_eq!(pane_edge_lands(Some(296.), 296., stops), (Some(296.), false), "sitting on the stop never taps again");
		assert_eq!(pane_edge_lands(None, 301., stops), (None, false), "a width that is no stop is silent");
		// Off the stop by 1, then back on it: still the same snap.
		assert_eq!(pane_edge_lands(Some(296.), 297., stops), (Some(296.), false));
		assert_eq!(pane_edge_lands(Some(296.), 296., stops), (Some(296.), false), "back on it within the hold is silent");
		assert_eq!(pane_edge_lands(Some(296.), 300., stops), (Some(296.), false), "four points away is still the hold");
		// Past the hold the stop is free: a later landing taps again.
		assert_eq!(pane_edge_lands(Some(296.), 301., stops), (None, false));
		assert_eq!(pane_edge_lands(None, 296., stops), (Some(296.), true));
		// One stop held, another landed on.
		assert_eq!(pane_edge_lands(Some(296.), 260., stops), (Some(260.), true));
	}
}
