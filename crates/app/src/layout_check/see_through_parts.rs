//! A part over words on a see-through window cannot draw the desktop inside itself, so it is an
//! even plate: the same from side to side, never a picture that is light at one side and black at
//! the other.

use gpui_kit::{Bounds, Pixels, point, px, size};
use gs_base::clock;
use gs_core::records::settings_look::DARKNESS_MAX;

use super::looks::{Behind, Hue, Look};
use super::pixels::pixels_in;
use super::reach::region_bounds;
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{click_and_settle, open_in};
use crate::headless;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};

#[test]
fn the_sidebar_over_the_page_of_a_see_through_window_is_the_same_from_side_to_side() {
	let look = Look { name: "see-through-top-coral", behind: Behind::SeeThrough, darkness: DARKNESS_MAX as f32, hue: Hue::Quick(3) };
	let now = clock::now_ms();
	let place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	// In a window this narrow the sidebar lies over the page's words.
	let (mut cx, window, frame) = open_in(size(px(900.), px(900.)), |_| look.recolor(one_window_snapshot(now, 0, false, false)), place);
	look.apply(&mut cx, window, &frame, None);
	click_and_settle(&mut cx, window, ctl("head", "file-tree"));
	let sidebar = cx.update_window(window, |_, window, _| region_bounds(window, "reg:sidebar")).unwrap().expect("the sidebar is not drawn");
	let picture = headless::picture(&mut cx, window, "see-through-sidebar-900");
	// In the foot's padding, past the round corners: only the plate is drawn there.
	let at = |x: Pixels| pixels_in(&picture, Bounds::new(point(x, sidebar.bottom() - px(5.)), size(px(2.), px(2.))))[0];
	let (left, right) = (at(sidebar.left() + px(40.)), at(sidebar.right() - px(42.)));
	let apart = (0..3).map(|channel| left[channel].abs_diff(right[channel])).max().unwrap_or(0);
	assert!(apart <= 2, "the sidebar's plate differs from side to side: {left:?} at its left, {right:?} at its right");
}
