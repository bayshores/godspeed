//! A part over words on a see-through window cannot draw the desktop inside itself, so it is an
//! even plate: the same from side to side, never a picture that is light at one side and black at
//! the other. The plate is as dark as the page's own glass, and a part that lies on the page itself
//! never has it.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Entity, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Point, Size, point, px, size};
use gs_base::clock;
use gs_core::records::settings_look::DARKNESS_MAX;

use super::looks::{Behind, Hue, Look};
use super::pixels::{pixels_in, sample_pixel};
use super::reach::region_bounds;
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{click_and_settle, looks_screens, open_in, settle};
use crate::frame::Frame;
use crate::headless;
use crate::kit::backdrop::DESKTOP;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

#[test]
fn the_sidebar_over_the_page_of_a_see_through_window_is_the_same_from_side_to_side() {
	let look = Look { name: "see-through-top-coral", behind: Behind::SeeThrough, darkness: DARKNESS_MAX as f32, hue: Hue::Quick(3) };
	let now = clock::now_ms();
	let place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	// In a window this narrow the sidebar lies over the page's words.
	let (mut cx, window, frame) = open_in(size(px(900.), px(900.)), |_| look.recolor(one_window_snapshot(now, 0, false, false)), place);
	look.apply(&mut cx, window, &frame, None);
	click_and_settle(&mut cx, window, ctl("head", "sidebar"));
	let sidebar = cx.update_window(window, |_, window, _| region_bounds(window, "reg:sidebar")).unwrap().expect("the sidebar is not drawn");
	let picture = headless::picture(&mut cx, window, "see-through-sidebar-900");
	// In the foot's padding, past the round corners: only the plate is drawn there.
	let at = |x: Pixels| pixels_in(&picture, Bounds::new(point(x, sidebar.bottom() - px(5.)), size(px(2.), px(2.))))[0];
	let (left, right) = (at(sidebar.left() + px(40.)), at(sidebar.right() - px(42.)));
	let apart = (0..3).map(|channel| left[channel].abs_diff(right[channel])).max().unwrap_or(0);
	assert!(apart <= 2, "the sidebar's plate differs from side to side: {left:?} at its left, {right:?} at its right");
}

/// How light `at` is in `picture`, the mean of its three colors.
fn light_at(picture: &headless::Picture, at: Point<Pixels>) -> i32 {
	sample_pixel(picture, at.x, at.y).0.iter().take(3).map(|channel| i32::from(*channel)).sum::<i32>() / 3
}

/// The page of a space on a see-through window over a dark desktop, a little darker than a new
/// learner's.
fn open_over_a_dark_desktop(room: Size<Pixels>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let look = Look { name: "see-through-dark-desktop", behind: Behind::SeeThrough, darkness: 0.36, hue: Hue::Quick(3) };
	let now = clock::now_ms();
	let place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(room, |_| look.recolor(one_window_snapshot(now, 0, false, false)), place);
	DESKTOP.set(Some(gpui_kit::rgb(0x22_22_2c).into()));
	look.apply(&mut cx, window, &frame, None);
	(cx, window, frame)
}

#[test]
fn a_menu_on_a_see_through_window_is_dark_glass_and_tells_its_picked_row_from_the_pointed_one() {
	let (mut cx, window, frame) = open_over_a_dark_desktop(size(px(1440.), px(900.)));
	looks_screens::model_menu(&mut cx, window, &frame);
	let (list, picked, pointed) = cx
		.update_window(window, |_, window, _| {
			let row = |at: usize| window.find(ctl("menu", &format!("study-model-{at}"))).bounds();
			(window.find(reg("scroll:study:model-list")).bounds(), row(0), row(1))
		})
		.unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: pointed.center(), ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "see-through-model-menu-1440");
	// Between a row's words and the check at its end nothing else is drawn.
	let blank = |row: Bounds<Pixels>| light_at(&picture, point(row.right() - px(44.), row.center().y));
	let glass = light_at(&picture, point(list.left() - px(3.), list.center().y));
	let page = light_at(&picture, point(px(1440.) - px(4.), px(450.)));
	assert!((glass - page).abs() <= 14, "the menu's glass is {glass} light on a page {page} light, a slab of another tone");
	let (picked, pointed) = (blank(picked), blank(pointed));
	assert!(picked >= pointed + 6 && pointed >= glass + 10, "the picked row is {picked} light, the pointed one {pointed}, the menu's glass {glass}");
}

#[test]
fn the_sidebar_beside_the_page_of_a_see_through_window_keeps_its_tone_to_its_foot() {
	let (mut cx, window, _frame) = open_over_a_dark_desktop(size(px(1440.), px(420.)));
	super::show_sidebar(&mut cx, window);
	let list = cx.update_window(window, |_, window, _| window.find(reg("scroll:sidebar")).bounds()).unwrap();
	let picture = headless::picture(&mut cx, window, "see-through-sidebar-foot-1440x420");
	// In the padding of the rows, clear of their words: the last point of the list and one well
	// above where its fade starts.
	let at = |up: f32| light_at(&picture, point(list.left() + px(3.), list.bottom() - px(up)));
	let (foot, above) = (at(1.), at(40.));
	assert!((foot - above).abs() <= 3, "a band {foot} light lies over the foot of a sidebar {above} light");
}
