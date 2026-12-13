//! The top bar's form: one line, or two with the page's own words on a line above the tabs. Its two
//! switch points are one rule, `two_lines`.

use super::bar_tabs::Fill;

/// How far under its room a two-line bar's switch must fall before it goes back to one line, so a
/// bar near its limit keeps its form instead of flickering between the two.
pub(crate) const DEAD_BAND: f32 = 8.;

/// Whether the bar is two lines in `room` points. While a two-line bar `waits` for the tabs (it
/// went to two lines on this page at this text size, with the page's words at rest in their look),
/// it takes one line again only with a dead band to spare past `from`, where one line also shows
/// every tab, tag and name two lines show (`one_line_from`). Otherwise (a bar on one line, a new
/// window, after a page or a tab opened, after the text size changed, or once the words rest after
/// a glide), it switches past `need`, its width with the tabs at their least. So as the window
/// widens no tab folds, no tag leaves and no name shortens, and the form changes at most once; as
/// it narrows the form changes at most once; one width may show either form, by how the window got
/// there.
pub(crate) fn two_lines(waits: bool, (need, from): (f32, f32), room: f32) -> bool {
	if waits { from > room - DEAD_BAND } else { need > room }
}

/// The least width from which one line holds the bar: from `need`, the width one line takes with
/// the tabs at their least, the first at which one line shows as much as two lines (as many tabs
/// and tags, and every name as long, `Fill::level`) at the actual switch width `width + DEAD_BAND`,
/// both with the teacher's key at its widest (leaving the tabs the width less `on_one` and
/// `on_two`) and with the key square (`extra` points wider on both lines). From there on the bar
/// keeps one line, so its form changes once as the window widens and no tab folds in either state
/// of the key.
pub(crate) fn one_line_from(need: f32, (on_one, on_two): (f32, f32), extra: f32, fill: &Fill) -> f32 {
	let extra = extra.max(0.);
	let mut widths: Vec<f32> = std::iter::once(need)
		.chain(fill.rooms().flat_map(|room| [room + on_one, room + on_one - extra]))
		.filter(|width| *width >= need)
		.collect();
	widths.sort_by(f32::total_cmp);
	let agrees = |width: f32| {
		let at = width + DEAD_BAND;
		fill.level(at - on_one, at) >= fill.level(at - on_two, at)
			&& fill.level(at - on_one + extra, at) >= fill.level(at - on_two + extra, at)
	};
	widths.into_iter().find(|&width| agrees(width)).unwrap_or(need.max(fill.wide.1 + on_one))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::derive::bar_tabs::Shows;

	#[test]
	fn one_line_holds_until_it_needs_more_than_its_room() {
		assert!(!two_lines(false, (800., 900.), 800.));
		assert!(two_lines(false, (800.5, 900.), 800.));
	}

	#[test]
	fn two_lines_go_back_to_one_only_a_dead_band_under_the_room() {
		assert!(two_lines(true, (800., 800.), 800.));
		assert!(two_lines(true, (800. - DEAD_BAND + 0.5, 800. - DEAD_BAND + 0.5), 800.));
		assert!(!two_lines(true, (800. - DEAD_BAND, 800. - DEAD_BAND), 800.));
	}

	#[test]
	fn a_need_on_the_line_keeps_whichever_form_the_bar_has() {
		for need in [799., 800., 800.5, 801., 805.] {
			let room = 800.5;
			let first = two_lines(false, (need, need), room);
			assert_eq!(two_lines(first, (need, need), room), first, "need {need} flips the form at {room}");
		}
	}

	#[test]
	fn two_lines_wait_for_the_tabs_until_the_page_or_the_text_size_changes() {
		// One line holds from 800, and shows every tab two lines show from 950.
		let (need, from) = (800., 950.);
		assert!(!two_lines(false, (need, from), 900.), "a bar on one line keeps it at 900");
		assert!(two_lines(true, (need, from), 900.), "a bar on two lines keeps them at 900");
		assert!(two_lines(true, (need, from), 950. + DEAD_BAND - 0.5));
		assert!(!two_lines(true, (need, from), 950. + DEAD_BAND));
		// Right past `need` (inside 8 points), another page or text size still matches a new window
		// and does not flicker on the next frame.
		for room in [800., 804., 900.] {
			let chosen = two_lines(false, (need, from), room);
			assert!(!chosen, "on another page at {room} it switches as one line would");
			assert_eq!(two_lines(chosen, (need, from), room), chosen, "stays one line on the next frame at {room}");
		}
		// Just under `need`, another page stays on two lines and waits on the next frame.
		let chosen = two_lines(false, (need, from), 799.5);
		assert!(chosen);
		assert!(two_lines(chosen, (need, from), 799.5));
	}

	/// Five tabs of 60 with the open one first, "N more" 70, "+" 36 and gaps of 4: the open tab
	/// shows from 174, then one more tab every 64, and all five from 356. In the wide look they show
	/// with their tags from 500, and their names are whole from 900.
	fn five_tabs() -> Fill {
		Fill { compact: Shows::of(&[60.; 5], Some(0), &|_| 70., 36., 4.), wide: (500., 900.) }
	}

	#[test]
	fn one_line_waits_until_it_shows_every_tab_two_lines_show() {
		let shows = five_tabs();
		// One line leaves the tabs the width less 600, two lines the width less 100. At 900 one line
		// would show 2 tabs and two lines all 5; from 956 one line shows all 5 too.
		assert_eq!(one_line_from(800., (600., 100.), 0., &shows), 956.);
		// With 50 more room on two lines than on one, the counts first agree at 838, one line's room
		// 238 and two lines' 288, each showing 2.
		assert_eq!(one_line_from(800., (600., 550.), 0., &shows), 838.);
	}

	#[test]
	fn from_1080_one_line_waits_until_it_shows_every_name_as_long_as_two_lines() {
		// Two lines have 400 more room. At 1100 one line shows the tabs in the wide look with their
		// names at their least (room 500) and two lines with their names whole (room 900); one line's
		// names are as long only once they are whole, from 900 + 600.
		assert_eq!(one_line_from(1100., (600., 200.), 0., &five_tabs()), 1500.);
	}

	#[test]
	fn one_line_holds_from_its_need_when_it_already_shows_as_many_tabs() {
		assert_eq!(one_line_from(1000., (600., 100.), 0., &five_tabs()), 1000., "both forms show all five");
		assert_eq!(one_line_from(800., (600., 600.), 0., &five_tabs()), 800., "the same room on both");
	}

	#[test]
	fn one_line_waits_for_a_long_tab_shown_while_the_teachers_key_is_square() {
		// Open tab 60, one short tab 60, one long tab 200: steps at 174 (1), 238 (2), 368 (all 3).
		let fill = Fill { compact: Shows::of(&[60., 60., 200.], Some(0), &|_| 70., 36., 4.), wide: (368., 368.) };
		// With the key widest, at 838 one line has 238 (2 tabs) and two lines have 338 (2 tabs).
		// With the key square (80 wider), two lines have 418 (all 3) while one line has 318 (2).
		assert_eq!(one_line_from(800., (600., 500.), 0., &fill), 838.);
		assert_eq!(one_line_from(800., (600., 500.), 80., &fill), 968.);
		// When the extra room does not cross the next step, the earlier width still holds.
		assert_eq!(one_line_from(800., (600., 560.), 40., &fill), 838.);
	}

	#[test]
	fn one_line_checks_the_levels_at_the_actual_switch_width_past_the_dead_band() {
		// At 1076 both forms are under 1080 and show Compact(5), but two_lines switches at 1076 + 8
		// = 1084 where two lines are Wide(884) and one line is still Compact(5).
		assert_eq!(one_line_from(1076., (600., 200.), 0., &five_tabs()), 1500.);
		// At 838 both forms show 2 tabs (238 and 298), but at 838 + 8 = 846 two lines cross 302 (3
		// tabs) while one line still shows 2.
		assert_eq!(one_line_from(838., (600., 540.), 0., &five_tabs()), 956.);
	}
}
