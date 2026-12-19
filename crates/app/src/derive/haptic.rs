//! When a snap earns a tap on the trackpad (`os::haptic::snap`): only when something has really
//! come to rest on a mark, and once for each time it does. Also how the sidebar's edge is pulled
//! toward its first width, the snap the tap goes with.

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

/// How near its first width, in points, a dragged pane edge is held at it.
const PULL: f32 = 6.;

/// The width a dragged pane edge takes when the pointer asks for `width`, pulled toward `rest`, the
/// pane's first width: held on it within `PULL` points of it, then let go over the next `PULL`
/// points, where the edge catches up with the pointer, so the width never jumps as the pointer
/// passes.
pub(crate) fn pulled_toward(width: f32, rest: f32) -> f32 {
	let gap = width - rest;
	let away = gap.abs();
	if away <= PULL {
		rest
	} else if away < 2. * PULL {
		rest + gap.signum() * (away - PULL) * 2.
	} else {
		width
	}
}

/// A pane's edge dragged to `next` after showing `shown`: a tap when that is a different width and
/// is one of the `stops` (its first, least and greatest widths, as whole points). Staying on a
/// stop, or crossing none, is silent, so one landing taps once.
pub(crate) fn pane_lands_on_stop(shown: f32, next: f32, stops: [f32; 3]) -> bool {
	next != shown && stops.iter().any(|stop| stop.round() == next)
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

	#[test]
	fn a_pane_edge_is_held_on_its_first_width_and_let_go_without_a_jump() {
		assert_eq!(pulled_toward(296., 296.), 296.);
		assert_eq!(pulled_toward(301., 296.), 296.);
		assert_eq!(pulled_toward(290., 296.), 296.);
		assert_eq!(pulled_toward(310., 296.), 310., "beyond the pull the edge follows the pointer");
		assert_eq!(pulled_toward(250., 296.), 250.);
		let widths: Vec<f32> = (0..400).map(|i| pulled_toward(250. + i as f32 * 0.25, 296.)).collect();
		assert!(widths.windows(2).all(|pair| pair[1] >= pair[0] && pair[1] - pair[0] <= 0.5 + 1e-3), "a quarter point of pointer moves the edge at most half a point");
	}

	#[test]
	fn a_pane_edge_taps_once_when_it_comes_onto_its_first_least_or_greatest_width() {
		let stops = [296., 260., 520.];
		assert!(pane_lands_on_stop(300., 296., stops));
		assert!(pane_lands_on_stop(270., 260., stops));
		assert!(pane_lands_on_stop(500., 520., stops));
		assert!(!pane_lands_on_stop(296., 296., stops), "sitting on the stop never taps again");
		assert!(!pane_lands_on_stop(300., 301., stops), "a width that is no stop is silent");
		assert!(pane_lands_on_stop(300., 297., [296.6, 260., 520.]), "a first width of 296.6 is the whole point 297");
	}
}
