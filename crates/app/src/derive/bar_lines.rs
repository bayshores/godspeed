//! The top bar's form: one line, or two with the page's own words on a line above the tabs.

/// How far under its room one line's need must fall before a two-line bar goes back to one, so a
/// bar near its limit keeps its form instead of flickering between the two.
pub(crate) const DEAD_BAND: f32 = 8.;

/// Whether the bar is two lines: once one line needs more than the room, and until its need falls
/// a dead band under the room.
pub(crate) fn two_lines(was_two: bool, need: f32, room: f32) -> bool {
	if was_two { need > room - DEAD_BAND } else { need > room }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn one_line_holds_until_it_needs_more_than_its_room() {
		assert!(!two_lines(false, 800., 800.));
		assert!(two_lines(false, 800.5, 800.));
	}

	#[test]
	fn two_lines_go_back_to_one_only_a_dead_band_under_the_room() {
		assert!(two_lines(true, 800., 800.));
		assert!(two_lines(true, 800. - DEAD_BAND + 0.5, 800.));
		assert!(!two_lines(true, 800. - DEAD_BAND, 800.));
	}

	#[test]
	fn a_need_on_the_line_keeps_whichever_form_the_bar_has() {
		for need in [799., 800., 801., 805.] {
			let room = 800.5;
			let first = two_lines(false, need, room);
			assert_eq!(two_lines(first, need, room), first, "need {need} flips the form at {room}");
		}
	}
}
