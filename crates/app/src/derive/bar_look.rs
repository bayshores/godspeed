//! The top bar's look: the wide look, with the tabs' tags, their long names and the wider crumbs,
//! or the compact one. Crowded, the wide look shortens its names first; the bar takes the compact
//! look once they are at their least, and before any tab folds (`bar_tabs`).

use super::bar_lines::DEAD_BAND;

/// From this width the bar may take its wide look, and the page's words theirs.
pub(crate) const WIDE_FROM: f32 = 1080.;

/// Whether the bar takes its wide look at `width`: from `WIDE_FROM`, while the wide look shows
/// every tab, which takes `every_tab` points with every name at its least, in the `room` its row
/// has. A compact bar takes it
/// only with a dead band to spare, so a bar at the limit keeps its look. With no room known yet the
/// bar keeps the look it `was` in, or takes the wide one from `WIDE_FROM`.
pub(crate) fn wide(was: Option<bool>, width: f32, every_tab: f32, room: Option<f32>) -> bool {
	if width < WIDE_FROM {
		return false;
	}
	match (room, was) {
		(Some(room), Some(true)) => every_tab <= room,
		(Some(room), _) => every_tab <= room - DEAD_BAND,
		(None, was) => was.unwrap_or(true),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn under_its_width_the_bar_is_compact() {
		assert!(!wide(Some(true), WIDE_FROM - 1., 100., Some(2000.)));
	}

	#[test]
	fn a_crowded_bar_keeps_the_compact_look() {
		assert!(wide(Some(false), 1200., 800., Some(800. + DEAD_BAND)));
		assert!(!wide(Some(false), 1200., 800., Some(800. + DEAD_BAND - 0.5)), "a compact bar waits for the dead band");
		assert!(wide(Some(true), 1200., 800., Some(800.)), "a wide bar keeps its look while every tab fits");
		assert!(!wide(Some(true), 1200., 800., Some(799.5)));
	}

	#[test]
	fn with_no_room_known_the_bar_keeps_its_look() {
		assert!(!wide(Some(false), 1200., 800., None));
		assert!(wide(None, 1200., 800., None));
	}
}
