//! A part over words on a see-through window cannot draw the desktop inside itself, so it is an
//! even plate: the same from side to side, never a picture that is light at one side and black at
//! the other. The plate is as dark as the page's own glass, and a part that lies on the page itself
//! never has it. A menu tells its picked row from the pointed one on every background.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Point, Size, point, px, size};
use gs_base::clock;
use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_MAX};

use super::hover_contrast::PANEL_WORDS_FLOOR;
use super::looks::{Behind, Hue, Look, Shot};
use super::pixels::{contrast_span, pixels_in, sample_pixel};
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

fn point_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx)).unwrap();
	settle(cx, window);
}

/// How light `at` is in `picture`, the mean of its three colors.
fn light_at(picture: &headless::Picture, at: Point<Pixels>) -> i32 {
	sample_pixel(picture, at.x, at.y).0.iter().take(3).map(|channel| i32::from(*channel)).sum::<i32>() / 3
}

/// The page of a space on a see-through window over a dark desktop, a little darker than a new
/// learner's.
fn open_over_a_dark_desktop(room: Size<Pixels>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	DESKTOP.set(Some(gpui_kit::rgb(0x22_22_2c).into()));
	open_space_in(&Look { name: "see-through-dark-desktop", behind: Behind::SeeThrough, darkness: 0.36, hue: Hue::Quick(3) }, room)
}

/// The page of a space in `look`.
fn open_space_in(look: &Look, room: Size<Pixels>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(room, |_| look.recolor(one_window_snapshot(now, 0, false, false)), place);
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
	point_at(&mut cx, window, pointed.center());
	let picture = headless::picture(&mut cx, window, "see-through-model-menu-1440");
	DESKTOP.set(None);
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
	DESKTOP.set(None);
	// In the padding of the rows, clear of their words: the last point of the list and one well
	// above where its fade starts.
	let at = |up: f32| light_at(&picture, point(list.left() + px(3.), list.bottom() - px(up)));
	let (foot, above) = (at(1.), at(40.));
	assert!((foot - above).abs() <= 3, "a band {foot} light lies over the foot of a sidebar {above} light");
}

#[test]
fn the_picked_row_of_a_menu_over_a_bright_picture_reads_and_lights_under_the_pointer() {
	let look = Look { name: "picture-bright-least", behind: Behind::Picture(Shot::Bright), darkness: DARKNESS_LEAST as f32, hue: Hue::Quick(2) };
	let (mut cx, window, frame) = open_space_in(&look, size(px(1440.), px(900.)));
	looks_screens::model_menu(&mut cx, window, &frame);
	let (row, words) = cx
		.update_window(window, |_, window, _| (window.find(ctl("menu", "study-model-0")).bounds(), window.find(ElementId::Name("cut:menu:study-model-0".into())).bounds()))
		.unwrap();
	// The looks sweep leaves this row's words out, since a list fades near its top.
	let mut light = |state: &str| {
		let picture = headless::picture(&mut cx, window, &format!("picture-model-menu-{state}-1440"));
		let (ratio, ink, ground) = contrast_span(&picture, words).unwrap();
		assert!(ratio >= PANEL_WORDS_FLOOR, "the picked row's words read at {ratio:.2} to 1 {state}, {ink:?} on {ground:?}");
		point_at(&mut cx, window, row.center());
		light_at(&picture, point(row.right() - px(44.), row.center().y))
	};
	let (rest, pointed) = (light("at-rest"), light("pointed-at"));
	assert!(pointed >= rest + 4, "the picked row is {rest} light at rest and {pointed} under the pointer");
}
