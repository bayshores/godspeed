//! How sheets and menus under the top bar come and go: a menu fades whole in place and never cuts
//! its rows, a sheet closed while it grows leaves from where it is drawn, under Reduce Motion both
//! fade in and out, a menu's row lights over the pointer's tenth of a second, a menu key opens on
//! the press and a sheet key on the release. Every frame is one the window asks for.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Pixels, Point, point, px};
use gs_base::clock;

use super::scroll_glides_lesson::{LATEST, scrolled_up_chat};
use super::{HEIGHT, frames_asked_at_rest, open, sample_pixel, settle, step_asked, step_frame, views};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

const FRAMES: usize = 30;
/// What a frame may change a thing coming or going by, as a share of its change, with a little for rounding.
const TENTH: f32 = 0.115;

thread_local! {
	/// The frames this test has read the light of, to name its pictures.
	static SEEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn probability() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

fn opened() -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, _frame) = open(1440., |_| views::with_data(clock::now_ms()), probability());
	settle(&mut cx, window);
	(cx, window)
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(id).map(|found| found.bounds())).unwrap()
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

fn click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	cx.update_window(window, |_, window, cx| window.click(control, cx)).unwrap();
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, event: PlatformInput) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
}

fn mouse(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>, action: Option<bool>) {
	send(cx, window, PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }));
	match action {
		Some(true) => send(cx, window, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() })),
		Some(false) => send(cx, window, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() })),
		None => {}
	}
}

/// How bright the window is at `at`: the three colors summed. Every third frame it reads is kept as
/// the picture `popup-motion-<test>-<n>`, to be watched.
fn light(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) -> f32 {
	let picture = headless::capture(cx, window);
	let seen = SEEN.replace(SEEN.get() + 1);
	if seen.is_multiple_of(3) {
		let test = std::thread::current().name().unwrap_or("test").rsplit("::").next().unwrap_or("test").chars().take(40).collect::<String>();
		headless::keep(&picture.image, &format!("popup-motion-{test}-{seen:03}"));
	}
	sample_pixel(&picture, at.x, at.y).0.iter().take(3).map(|channel| f32::from(*channel)).sum()
}

/// The size of `id` and a point in its left padding, where nothing but its glass is drawn.
fn glass_spot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> (Bounds<Pixels>, Point<Pixels>) {
	let bounds = bounds_of(cx, window, id).expect("the part is not drawn");
	(bounds, point(bounds.left() + px(2.), bounds.top() + bounds.size.height / 2.))
}

/// Presses the key `open_key`, lets the part rest and lets it go with Esc, then gives the bounds of
/// the part `id` and a spot in its glass.
fn measured(cx: &mut HeadlessAppContext, window: AnyWindowHandle, open_key: ElementId, id: &ElementId) -> (Bounds<Pixels>, Point<Pixels>) {
	click(cx, window, open_key.clone());
	settle(cx, window);
	let seen = glass_spot(cx, window, id.clone());
	press(cx, window, "escape");
	settle(cx, window);
	seen
}

/// Breaker 4: a sheet closed while it grows leaves from the height it had reached, fading, never
/// jumping to its full height first.
#[test]
fn a_sheet_closed_while_it_grows_leaves_from_the_height_it_had_reached() {
	let (mut cx, window) = opened();
	let sheet = reg("sheet:search");
	click(&mut cx, window, ctl("nav", "search"));
	for _ in 0..6 {
		step_frame(&mut cx, window);
	}
	let reached = bounds_of(&mut cx, window, sheet.clone()).expect("the sheet is not growing").size.height;
	press(&mut cx, window, "escape");
	step_frame(&mut cx, window);
	let heights: Vec<f32> = (0..FRAMES)
		.map_while(|_| step_asked(&mut cx, window).then(|| bounds_of(&mut cx, window, sheet.clone()).map(|found| f32::from(found.size.height))).flatten())
		.collect();
	assert!(!heights.is_empty(), "the sheet left in one frame");
	assert!(heights.iter().all(|height| *height <= f32::from(reached) + 1.), "the sheet grew past the {reached:?} it had reached while it left: {heights:?}");
}

/// Critic 3 and 7: a hanging menu fades whole where it stands, in the pop-up's own 240 ms and 200 ms,
/// so no frame of it has its rows cut by a box that is still growing or closing. No frame changes it
/// by more than a tenth (and a little for how the pixels round).
#[test]
fn a_hanging_menu_fades_in_and_out_at_its_full_size_and_never_cuts_its_rows() {
	let (mut cx, window) = opened();
	let menu = reg("menu:app-menu");
	let (rest, spot) = measured(&mut cx, window, ctl("nav", "app"), &menu);
	let before = light(&mut cx, window, spot);
	click(&mut cx, window, ctl("nav", "app"));
	step_frame(&mut cx, window);
	let mut coming = vec![];
	let mut sizes = vec![bounds_of(&mut cx, window, menu.clone()).expect("the menu is not drawn").size.height];
	for _ in 0..FRAMES {
		if !step_asked(&mut cx, window) {
			break;
		}
		coming.push(light(&mut cx, window, spot));
		sizes.extend(bounds_of(&mut cx, window, menu.clone()).map(|found| found.size.height));
	}
	let after = light(&mut cx, window, spot);
	let way = (after - before).abs().max(1.);
	assert!(sizes.iter().all(|height| (*height - rest.size.height).abs() < px(1.)), "the menu changed size while it came: {sizes:?}");
	assert!(coming.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= way * TENTH), "the menu came in with a step over a tenth of its change: {coming:?}");
	assert!(coming.iter().filter(|light| (**light - before).abs() > way * 0.15 && (**light - after).abs() > way * 0.15).count() >= 8, "the menu did not fade in: {coming:?}");
	press(&mut cx, window, "escape");
	step_frame(&mut cx, window);
	let mut going = vec![];
	let mut sizes = vec![];
	for _ in 0..FRAMES {
		if !step_asked(&mut cx, window) {
			break;
		}
		going.push(light(&mut cx, window, spot));
		sizes.extend(bounds_of(&mut cx, window, menu.clone()).map(|found| found.size.height));
	}
	assert!(sizes.iter().all(|height| (*height - rest.size.height).abs() < px(1.)), "the menu changed size while it left: {sizes:?}");
	assert!(going.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= way * TENTH), "the menu left with a step over a tenth of its change: {going:?}");
	assert!(going.len() >= 18 && going.len() <= 28, "the menu's leave took {} frames", going.len());
}

/// A sheet or a menu opened again while it leaves comes back from what was drawn, with the usual
/// motion or under Reduce Motion: the first frame after the key is pressed again is no further from
/// the last one than a frame of the way in is, and the sheet does not drop from its height.
#[test]
fn a_sheet_and_a_menu_opened_again_while_they_leave_come_back_from_what_was_drawn() {
	for reduce in [false, true] {
		for (open_key, id) in [(ctl("nav", "search"), reg("sheet:search")), (ctl("nav", "app"), reg("menu:app-menu"))] {
			let (mut cx, window) = opened();
			let (_, spot) = measured(&mut cx, window, open_key.clone(), &id);
			cx.update(|cx| cx.set_reduce_motion(reduce));
			let ground = light(&mut cx, window, spot);
			click(&mut cx, window, open_key.clone());
			settle(&mut cx, window);
			let whole = light(&mut cx, window, spot);
			press(&mut cx, window, "escape");
			for _ in 0..12 {
				step_frame(&mut cx, window);
			}
			let (leaving, height) = (light(&mut cx, window, spot), bounds_of(&mut cx, window, id.clone()).map_or(px(0.), |found| found.size.height));
			click(&mut cx, window, open_key);
			step_frame(&mut cx, window);
			let (again, grown) = (light(&mut cx, window, spot), bounds_of(&mut cx, window, id.clone()).map_or(px(0.), |found| found.size.height));
			let way = (whole - ground).abs().max(1.);
			assert!((again - leaving).abs() <= way * if reduce { 1. / 6. } else { TENTH }, "{id:?} (reduce motion {reduce}) jumped from {leaving} to {again} when it was opened again, between {ground} and {whole}");
			assert!(grown >= height - px(8.), "{id:?} (reduce motion {reduce}) dropped from {height:?} to {grown:?} when it was opened again");
		}
	}
}

/// Opened again while it leaves and closed again a moment later, a sheet and a menu go on from what
/// was drawn on every frame, however often it is done in a row.
#[test]
fn a_sheet_and_a_menu_closed_again_soon_after_they_were_opened_again_never_drop_in_one_frame() {
	for reduce in [false, true] {
		for (open_key, id) in [(ctl("nav", "search"), reg("sheet:search")), (ctl("nav", "app"), reg("menu:app-menu"))] {
			let (mut cx, window) = opened();
			let (_, spot) = measured(&mut cx, window, open_key.clone(), &id);
			cx.update(|cx| cx.set_reduce_motion(reduce));
			let ground = light(&mut cx, window, spot);
			click(&mut cx, window, open_key.clone());
			settle(&mut cx, window);
			let whole = light(&mut cx, window, spot);
			let whole_h = bounds_of(&mut cx, window, id.clone()).map_or(px(1.), |found| found.size.height);
			let mut seen = vec![(whole, Some(whole_h))];
			let mut frame = |cx: &mut _| {
				step_frame(cx, window);
				let height = bounds_of(cx, window, id.clone()).map(|found| found.size.height);
				seen.push((light(cx, window, spot), height));
				height.is_some()
			};
			// Out, back in, and out again five times in a row, then out for good, each a few frames
			// after the one before, so a chain of quick toggles never drops or loses its history.
			for (gap, closes) in [(3, true), (2, false), (3, true), (2, false), (3, true), (2, false), (3, true), (2, false), (3, true), (2, false), (4, true)] {
				if closes {
					press(&mut cx, window, "escape");
				} else {
					click(&mut cx, window, open_key.clone());
				}
				for _ in 0..gap {
					frame(&mut cx);
				}
			}
			for _ in 0..40 {
				if !frame(&mut cx) {
					break;
				}
			}
			let way = (whole - ground).abs().max(1.);
			let limit = if reduce { 1. / 6. } else { TENTH };
			assert!(seen.last().is_some_and(|(_, height)| height.is_none()), "{id:?} (reduce motion {reduce}) never finished leaving");
			for pair in seen.windows(2) {
				assert!((pair[1].0 - pair[0].0).abs() <= way * limit, "{id:?} (reduce motion {reduce}) stepped from {} to {} in one frame, between {ground} and {whole}", pair[0].0, pair[1].0);
				match (pair[0].1, pair[1].1) {
					(Some(before), Some(after)) => assert!((after - before).abs() <= whole_h * limit, "{id:?} (reduce motion {reduce}) changed from {before:?} to {after:?} in one frame"),
					(Some(_), None) => assert!((pair[0].0 - ground).abs() <= way * limit, "{id:?} (reduce motion {reduce}) vanished while still lit at {}, between {ground} and {whole}", pair[0].0),
					_ => {}
				}
			}
		}
	}
}

/// A menu opens on the press of its key; the press let go over one of its rows picks that row, and
/// let go anywhere else leaves the menu open.
#[test]
fn a_menu_pressed_open_and_let_go_over_a_row_picks_that_row_and_off_the_menu_stays_open() {
	let (mut cx, window) = opened();
	let menu = reg("menu:app-menu");
	let key = bounds_of(&mut cx, window, ctl("nav", "app")).expect("no Menu key").center();
	mouse(&mut cx, window, key, Some(true));
	settle(&mut cx, window);
	let away = point(px(700.), px(620.));
	mouse(&mut cx, window, away, None);
	mouse(&mut cx, window, away, Some(false));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, menu.clone()).is_some(), "the menu closed when the press was let go off it");
	let row = bounds_of(&mut cx, window, ctl("menu", "settings")).expect("no row").center();
	mouse(&mut cx, window, key, None);
	press(&mut cx, window, "escape");
	settle(&mut cx, window);

	mouse(&mut cx, window, key, Some(true));
	settle(&mut cx, window);
	mouse(&mut cx, window, row, None);
	mouse(&mut cx, window, row, Some(false));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, menu).is_none(), "the menu stayed open after the press was let go over a row");
}

/// Breaker 13 under Reduce Motion: a sheet and a menu come and go with the same brief fade, never in
/// one frame either way.
#[test]
fn under_reduce_motion_a_sheet_and_a_menu_fade_in_and_out_instead_of_appearing_at_once() {
	for (open_key, id) in [(ctl("nav", "search"), reg("sheet:search")), (ctl("nav", "app"), reg("menu:app-menu"))] {
		let (mut cx, window) = opened();
		let (_, spot) = measured(&mut cx, window, open_key.clone(), &id);
		cx.update(|cx| cx.set_reduce_motion(true));
		let before = light(&mut cx, window, spot);
		click(&mut cx, window, open_key.clone());
		step_frame(&mut cx, window);
		// The series starts from the light before, then the first frame the action drew.
		let mut coming = vec![before, light(&mut cx, window, spot)];
		for _ in 0..FRAMES {
			if !step_asked(&mut cx, window) {
				break;
			}
			coming.push(light(&mut cx, window, spot));
		}
		let after = *coming.last().expect("no frames");
		let way = (after - before).abs().max(1.);
		assert!(coming.len() >= 8, "{id:?} came in a frame or two under Reduce Motion: {coming:?}");
		assert!(coming.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= way / 6.), "{id:?} came in with a step over a sixth of its change: {coming:?}");
		press(&mut cx, window, "escape");
		step_frame(&mut cx, window);
		let mut going = vec![after, light(&mut cx, window, spot)];
		for _ in 0..FRAMES {
			if !step_asked(&mut cx, window) {
				break;
			}
			going.push(light(&mut cx, window, spot));
		}
		assert!(going.len() >= 8, "{id:?} left in a frame or two under Reduce Motion: {going:?}");
		assert!(going.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= way / 6.), "{id:?} left with a step over a sixth of its change: {going:?}");
	}
}

/// Breaker 14: a menu's key opens it on the press, as the system's menus do; a sheet's key acts on the
/// release, and a press dragged off it opens nothing.
#[test]
fn a_menu_opens_on_the_press_and_a_sheet_on_the_release_and_a_press_dragged_off_a_sheet_key_opens_nothing() {
	let (mut cx, window) = opened();
	let (menu_key, sheet_key) = (bounds_of(&mut cx, window, ctl("nav", "app")).expect("no Menu key"), bounds_of(&mut cx, window, ctl("nav", "search")).expect("no Search key"));
	mouse(&mut cx, window, menu_key.center(), Some(true));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("menu:app-menu")).is_some(), "a press on the Menu key did not open it");
	mouse(&mut cx, window, menu_key.center(), Some(false));
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	mouse(&mut cx, window, sheet_key.center(), Some(true));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("sheet:search")).is_none(), "the sheet opened on the press, before its release");
	mouse(&mut cx, window, point(px(600.), px(500.)), Some(false));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("sheet:search")).is_none(), "a press dragged off the Search key opened it");
	mouse(&mut cx, window, sheet_key.center(), Some(true));
	mouse(&mut cx, window, sheet_key.center(), Some(false));
	settle(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("sheet:search")).is_some(), "a press and release on the Search key did not open it");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "an open sheet asks for frames at rest");
}

/// Critic 14: the first row the pointer comes onto lights over the pointer's tenth of a second, as a
/// key's hover does, not in one frame.
#[test]
fn a_menu_row_lights_over_a_tenth_of_a_second_when_the_pointer_first_comes_onto_it() {
	let (mut cx, window) = opened();
	click(&mut cx, window, ctl("nav", "app"));
	settle(&mut cx, window);
	let row = bounds_of(&mut cx, window, ctl("menu", "keyboard-shortcuts")).expect("no row");
	let spot = point(row.left() + px(2.), row.center().y);
	let before = light(&mut cx, window, spot);
	mouse(&mut cx, window, row.center(), None);
	step_frame(&mut cx, window);
	let mut lights = vec![light(&mut cx, window, spot)];
	for _ in 0..20 {
		if !step_asked(&mut cx, window) {
			break;
		}
		lights.push(light(&mut cx, window, spot));
	}
	let way = (lights.last().copied().unwrap_or(before) - before).abs().max(1.);
	assert!(way > 4., "the row did not light: {before} to {lights:?}");
	assert!((lights[0] - before).abs() <= way / 3., "the row lit by more than a third of its light in its first frame: {before} to {lights:?}");
	assert!(lights.windows(2).all(|pair| (pair[1] - pair[0]).abs() <= way / 3.), "the row lit in a step over a third of its change: {lights:?}");
}

/// Critic 4: a press on the Latest key takes its tip away, and the key as it fades out, still holding
/// its place under the pointer, names nothing: no tip comes where the key was.
#[test]
fn no_tip_opens_on_the_latest_key_after_it_was_pressed() {
	let (mut cx, window, _page, _column) = scrolled_up_chat(HEIGHT, false, 2.);
	let key = bounds_of(&mut cx, window, ctl("lesson", LATEST)).expect("no Latest key").center();
	mouse(&mut cx, window, key, None);
	for _ in 0..20 {
		step_frame(&mut cx, window);
	}
	mouse(&mut cx, window, key, Some(true));
	mouse(&mut cx, window, key, Some(false));
	for frame in 0..120 {
		step_frame(&mut cx, window);
		assert!(bounds_of(&mut cx, window, ElementId::Name("cut-tip:card".into())).is_none(), "a tip came up on the Latest key at frame {frame}, after it was pressed");
	}
}

