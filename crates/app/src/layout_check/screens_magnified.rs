//! Headless Mac checks of the page magnifier at 2x and 4x on a space page: the page is drawn through the
//! camera while the top bar stays as at 100%, its text is redrawn sharp, and a
//! click, typing, a drag-select, hover, a scroll and the mini-map act on what is drawn under the
//! pointer. Element bounds from the test queries are where the page lays things out; the camera
//! maps them to where they are drawn.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
	AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, PlatformInput,
	Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};
use gs_base::clock;

use super::{open, sample_pixel, settle, views};
use crate::frame::Frame;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::magnifier::{self, Camera, Room};
use crate::pages::{Place, SpacePage};
use crate::records::settings_page::{AppearanceSettingsRecord, Background};

const ZOOMS: [f32; 2] = [2., 4.];
const WIDTH: f32 = 1500.;

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// The region `name`, as `reg:page`, whatever reason it carries for stretching.
fn region(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		elements.iter().find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, name))).unwrap_or_else(|| panic!("no region {name}")).bounds()
	})
	.unwrap()
}

/// The page area in the window, which does not move as the page magnifies.
fn page_area(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Bounds<Pixels> {
	region(cx, window, "reg:page")
}

/// `zoom` with the shown part's middle on `at`, a point of the page.
fn camera_on(zoom: f32, at: Point<Pixels>, page: Bounds<Pixels>) -> Camera {
	let share = |at: Pixels, from: Pixels, along: Pixels| f32::from(at - from) / f32::from(along);
	let (fx, fy) = (share(at.x, page.origin.x, page.size.width), share(at.y, page.origin.y, page.size.height));
	magnifier::center_on(Camera { x: 0., y: 0., zoom }, fx, fy, Room::of(page.size))
}

fn magnify(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, cam: Camera) {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(cam, cx)));
	settle(cx, window);
}

fn camera(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Camera {
	cx.update(|cx| frame.read(cx).magnifier())
}

pub(super) fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, events: impl IntoIterator<Item = PlatformInput>) {
	cx.update_window(window, |_, window, cx| {
		for event in events {
			window.dispatch_event(event, cx);
			window.render_frame(cx);
		}
	})
	.unwrap();
}

pub(super) fn down(at: Point<Pixels>) -> PlatformInput {
	PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() })
}

pub(super) fn up(at: Point<Pixels>) -> PlatformInput {
	PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() })
}

pub(super) fn to(at: Point<Pixels>, held: bool) -> PlatformInput {
	PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: held.then_some(MouseButton::Left), ..Default::default() })
}

pub(super) fn scroll(at: Point<Pixels>, dy: f32) -> PlatformInput {
	PlatformInput::Scroll(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), modifiers: Modifiers::none(), touch_phase: TouchPhase::Moved, source: ScrollSource::Pointer })
}

/// The pixels inside `bounds` that differ between two pictures of one window, in points.
fn changed(a: &Picture, b: &Picture, bounds: Bounds<Pixels>) -> Vec<Point<Pixels>> {
	changed_outside(a, b, bounds, &[])
}

/// The pixels inside `bounds` and outside every box in `skip` that differ between two pictures,
/// in points.
fn changed_outside(a: &Picture, b: &Picture, bounds: Bounds<Pixels>, skip: &[Bounds<Pixels>]) -> Vec<Point<Pixels>> {
	let to_pixel = |at: Pixels| (f32::from(at) * a.scale).round() as u32;
	let (right, bottom) = (to_pixel(bounds.right()).min(a.image.width()), to_pixel(bounds.bottom()).min(a.image.height()));
	let at = |x: u32, y: u32| point(px((x as f32 + 0.5) / a.scale), px((y as f32 + 0.5) / a.scale));
	(to_pixel(bounds.top())..bottom)
		.flat_map(|y| (to_pixel(bounds.left())..right).map(move |x| (x, y)))
		.filter(|&(x, y)| !skip.iter().any(|part| part.contains(&at(x, y))) && a.image.get_pixel(x, y).0.iter().zip(b.image.get_pixel(x, y).0).any(|(p, q)| p.abs_diff(q) > 8))
		.map(|(x, y)| at(x, y))
		.collect()
}

/// How many changed pixels are named, so even a page-wide change says itself quickly.
const NAMED_PIXELS: usize = 2000;

/// A failed comparison said in words: how many pixels changed, and for the parts holding most of
/// the first `NAMED_PIXELS`, the count and first spot in each smallest visible part (its last two
/// names), so one rare failure shows its cause.
fn where_changed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, changes: &[Point<Pixels>]) -> String {
	let parts = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter(|el| el.visible())
				.map(|el| {
					let names: Vec<String> = el.path().iter().filter(|id| matches!(id, ElementId::Name(name) if !name.contains("::"))).map(ToString::to_string).collect();
					(el.bounds(), names[names.len().saturating_sub(2)..].join(" > "))
				})
				.collect::<Vec<_>>()
		})
		.unwrap();
	let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
	let named = |at: &Point<Pixels>| parts.iter().filter(|(bounds, _)| bounds.contains(at)).min_by(|(a, _), (b, _)| area(a).total_cmp(&area(b))).map_or_else(|| "no named part".to_owned(), |(_, name)| name.clone());
	let mut by_part: Vec<(String, usize, Point<Pixels>)> = Vec::new();
	for at in changes.iter().take(NAMED_PIXELS) {
		let name = named(at);
		match by_part.iter_mut().find(|(part, _, _)| *part == name) {
			Some((_, count, _)) => *count += 1,
			None => by_part.push((name, 1, *at)),
		}
	}
	by_part.sort_by_key(|(_, count, _)| std::cmp::Reverse(*count));
	let mut said: Vec<String> = by_part.iter().take(5).map(|(part, count, at)| format!("{count} in {part} from ({:.1}, {:.1})", f32::from(at.x), f32::from(at.y))).collect();
	if by_part.len() > 5 {
		said.push(format!("and {} more parts", by_part.len() - 5));
	}
	let of_first = if changes.len() > NAMED_PIXELS { format!(", of the first {NAMED_PIXELS}") } else { String::new() };
	format!("{} pixels changed{of_first}: {}", changes.len(), said.join(", "))
}

/// Of the ink inside `bounds`, the share that is a blend of ink and background: the soft edge. Text
/// drawn at its size keeps a one-pixel edge as it grows, while a stretched picture of it grows a
/// wider one.
fn soft_share(picture: &Picture, bounds: Bounds<Pixels>) -> f32 {
	let to_pixel = |at: Pixels| (f32::from(at) * picture.scale).round() as u32;
	let pixels: Vec<_> = (to_pixel(bounds.top())..to_pixel(bounds.bottom()))
		.flat_map(|y| (to_pixel(bounds.left())..to_pixel(bounds.right())).map(move |x| (x, y)))
		.map(|(x, y)| *picture.image.get_pixel(x, y))
		.collect();
	let paper = pixels[0];
	let away = |p: &image::Rgba<u8>| p.0.iter().zip(paper.0).take(3).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
	let ink = pixels.iter().map(away).max().unwrap_or(0).max(1) as f32;
	let (soft, solid) = pixels.iter().map(|p| away(p) as f32 / ink).filter(|d| *d > 0.15).fold((0, 0), |(soft, solid), d| if d < 0.85 { (soft + 1, solid) } else { (soft, solid + 1) });
	soft as f32 / (soft + solid).max(1) as f32
}

fn probability() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

/// The window at `place` with its clock pinned, so a minute passing mid-test never changes a due
/// time between two pictures.
fn open_still(place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDTH, move |_| views::with_data(now), place);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.freeze_clock(now, cx)));
	(cx, window, frame)
}

#[test]
fn the_page_draws_magnified_while_the_bar_stays() {
	let (mut cx, window, frame) = open_still(probability());
	// A plain background, so ink is told from one tone: a space's color washes the fog brighter
	// toward the window's middle, where the camera draws the words.
	let flat = AppearanceSettingsRecord::default().showing(Background::Color(0x1d2a3f));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.apply_appearance(flat, cx)));
	// The size word takes room from the tabs, which the sidebar beside the page leaves short.
	super::shut_sidebar(&mut cx, window);
	let page = page_area(&mut cx, window);
	let bar = region(&mut cx, window, "reg:top-bar");
	// A deadline row's day, as the page draws its words.
	let mark = bounds_of(&mut cx, window, ElementId::Name("txt:progress:deadline-dl_ps4-day".into()));
	let plain = headless::picture(&mut cx, window, "magnified-1x");
	// The bar changes only where it shows the page's size word.
	let moving = [ctl("head", "zoom")];
	let shown_boxes = |cx: &mut HeadlessAppContext| -> Vec<Bounds<Pixels>> {
		cx.update_window(window, |_, window, _| moving.iter().filter_map(|id| window.try_find(id.clone()).map(|found| found.bounds())).collect()).unwrap()
	};
	// At 100% the bar shows no size word.
	let plain_moving = shown_boxes(&mut cx);
	let plain_ink = headless::ink_in(&plain, mark);
	let plain_soft = soft_share(&plain, mark);

	for zoom in ZOOMS {
		let cam = camera_on(zoom, mark.center(), page);
		magnify(&mut cx, window, &frame, cam);
		let shown = headless::picture(&mut cx, window, &format!("magnified-{zoom}x"));
		let mut skip = plain_moving.clone();
		let now_moving = shown_boxes(&mut cx);
		assert_eq!(now_moving.len(), moving.len(), "the bar does not show its size word at {zoom}x");
		skip.extend(now_moving);
		let changes = changed_outside(&plain, &shown, bar, &skip);
		assert!(changes.is_empty(), "the top bar changed outside its size word at {zoom}x: {}", where_changed(&mut cx, window, &changes));
		let drawn = magnifier::transform(cam, page.origin).apply_bounds(mark);
		assert!(page.contains(&drawn.origin) && page.contains(&drawn.bottom_right()), "the key's words are outside the page at {zoom}x: {drawn:?}");
		let ink = headless::ink_in(&shown, drawn) as f32;
		let grown = ink / (plain_ink as f32 * zoom * zoom);
		assert!((0.6..1.4).contains(&grown), "the key's ink at {zoom}x is {grown} of its 100% ink grown by the zoom squared");
		let soft = soft_share(&shown, drawn);
		assert!(soft < plain_soft * 0.75, "the key's words at {zoom}x have a soft edge share of {soft}, against {plain_soft} at 100%: it is stretched, not redrawn");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("magnifier:mini-map")).is_some()).unwrap(), "no mini-map at {zoom}x");
		// The map's frame is dark glass over the dark background, never a pale slab over the page's keys.
		let map = bounds_of(&mut cx, window, reg("magnifier:mini-map"));
		let rim = sample_pixel(&shown, map.left() - px(3.), map.center().y);
		assert!(rim.0[..3].iter().all(|&channel| channel < 110), "the mini-map's frame is a pale slab at {zoom}x: {rim:?}");
	}
	magnify(&mut cx, window, &frame, magnifier::UNMAGNIFIED);
	let back = headless::picture(&mut cx, window, "magnified-back-to-1x");
	let changes = changed(&plain, &back, page);
	assert!(changes.is_empty(), "the page did not come back as it was at 100%: {}", where_changed(&mut cx, window, &changes));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("magnifier:mini-map")).is_none()).unwrap(), "the mini-map stayed at 100%");
}

/// Drags across the Study field's typed text from 24 px to 140 px in, at the points drawn there through `cam`.
fn drag_across(cx: &mut HeadlessAppContext, window: AnyWindowHandle, field: Bounds<Pixels>, cam: Camera, page: Bounds<Pixels>) {
	let t = magnifier::transform(cam, page.origin);
	let at = |offset: f32| t.apply(point(field.left() + px(offset), field.center().y));
	send(cx, window, [down(at(24.)), to(at(80.), true), to(at(140.), true), up(at(140.))]);
}

#[test]
fn a_click_typing_a_drag_select_and_hover_land_on_what_is_drawn() {
	let (mut cx, window, frame) = open_still(probability());
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let page = page_area(&mut cx, window);
	let field = bounds_of(&mut cx, window, ctl("study", "writing"));
	let focus = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, cx| ask.read(cx).field_focus(window, cx)).unwrap();

	cx.update_window(window, |_, window, cx| {
		ask.update(cx, |ask, cx| ask.focus_writing(window, cx));
		window.input("Bayes rule for priors", cx);
	})
	.unwrap();
	drag_across(&mut cx, window, field, magnifier::UNMAGNIFIED, page);
	let (_, plain_range) = focus(&mut cx);
	assert!(!plain_range.is_empty(), "a drag across the field selected nothing at 100%");

	let focus_point = point(field.left() + px(80.), field.center().y);
	for zoom in ZOOMS {
		let cam = camera_on(zoom, focus_point, page);
		magnify(&mut cx, window, &frame, cam);
		let t = magnifier::transform(cam, page.origin);
		cx.update_window(window, |_, window, cx| window.blur(cx)).unwrap();
		assert!(!focus(&mut cx).0, "the field kept the keyboard after a blur at {zoom}x");

		// The point the field is laid out at is elsewhere on screen, and a click there misses it.
		let laid_out = point(field.left() + px(8.), field.center().y);
		if !page.contains(&laid_out) || !t.apply_bounds(field).contains(&laid_out) {
			send(&mut cx, window, [down(laid_out), up(laid_out)]);
			settle(&mut cx, window);
			assert!(!focus(&mut cx).0, "a click where the field is laid out, not drawn, focused it at {zoom}x");
			// The click goes to what is drawn there, and the row of a chat drawn there opens it.
			if cx.update(|cx| frame.read(cx).place()) != probability() {
				cx.update(|cx| frame.update(cx, |f, cx| f.go(probability(), cx)));
				magnify(&mut cx, window, &frame, cam);
			}
		}
		let drawn = t.apply(point(field.left() + px(8.), field.center().y));
		send(&mut cx, window, [down(drawn), up(drawn)]);
		assert!(focus(&mut cx).0, "a click on the field as drawn did not focus it at {zoom}x");
		cx.update_window(window, |_, window, cx| {
			window.press("cmd-a", cx);
			window.input(&format!("zoom {zoom}"), cx);
		})
		.unwrap();
		assert_eq!(cx.update(|cx| ask.read(cx).typed(cx)), format!("zoom {zoom}"), "typing did not land in the field at {zoom}x");

		cx.update_window(window, |_, window, cx| {
			window.press("cmd-a", cx);
			window.input("Bayes rule for priors", cx);
		})
		.unwrap();
		drag_across(&mut cx, window, field, cam, page);
		assert_eq!(focus(&mut cx).1, plain_range, "a drag across the field selected another range at {zoom}x");
	}

	let (mut cx, window, frame) = open_still(probability());
	settle(&mut cx, window);
	let page = page_area(&mut cx, window);
	let deadline_card = bounds_of(&mut cx, window, ctl("progress", "nearest"));
	for zoom in ZOOMS {
		let cam = camera_on(zoom, deadline_card.center(), page);
		magnify(&mut cx, window, &frame, cam);
		let drawn = magnifier::transform(cam, page.origin).apply(deadline_card.center());
		send(&mut cx, window, [down(drawn), up(drawn)]);
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Deadline("dl_mid".into()), "clicking the magnified nearest deadline did not open it at {zoom}x");
		cx.update(|cx| frame.update(cx, |f, cx| f.go(probability(), cx)));
		settle(&mut cx, window);
	}
}

#[test]
fn a_scroll_pans_until_the_edge_the_mini_map_moves_the_part_and_a_pinch_over_the_bar_does_nothing() {
	let (mut cx, window, frame) = open_still(probability());
	settle(&mut cx, window);
	let page = page_area(&mut cx, window);
	let bar = region(&mut cx, window, "reg:top-bar");
	for zoom in ZOOMS {
		let cam = camera_on(zoom, page.center(), page);
		magnify(&mut cx, window, &frame, cam);
		// A scroll down (content moving up, as gpui counts it) shows a part further down.
		send(&mut cx, window, [scroll(page.center(), -120.)]);
		assert_eq!(camera(&mut cx, &frame), Camera { y: cam.y - 120., ..cam }, "a scroll down did not show more of the page below at {zoom}x");
		send(&mut cx, window, [scroll(page.center(), 120.)]);
		assert_eq!(camera(&mut cx, &frame), cam, "a scroll up did not go back at {zoom}x");

		// Far past the bottom edge, the pan stops there.
		send(&mut cx, window, (0..40).map(|_| scroll(page.center(), -400.)));
		let bottom = camera(&mut cx, &frame);
		assert_eq!(bottom.y, Room::of(page.size).h * (1. - zoom), "the pan went past the page's bottom at {zoom}x");

		let map = bounds_of(&mut cx, window, reg("magnifier:mini-map"));
		send(&mut cx, window, [down(map.origin + point(px(1.), px(1.))), up(map.origin + point(px(1.), px(1.)))]);
		assert_eq!(camera(&mut cx, &frame), Camera { x: 0., y: 0., zoom }, "a press on the mini-map's corner did not show the page's corner at {zoom}x");
		send(&mut cx, window, [down(map.center()), to(map.bottom_right() - point(px(1.), px(1.)), true), up(map.bottom_right())]);
		let far = camera(&mut cx, &frame);
		let room = Room::of(page.size);
		assert!(far.x <= room.w * (1. - zoom) + 1. && far.y <= room.h * (1. - zoom) + 1., "a drag on the mini-map did not move the part to the far corner at {zoom}x: {far:?}");

		let before = camera(&mut cx, &frame);
		send(&mut cx, window, [PlatformInput::Pinch(PinchEvent { position: bar.center(), delta: 0.5, modifiers: Modifiers::none(), phase: TouchPhase::Moved })]);
		assert_eq!(camera(&mut cx, &frame), before, "a pinch over the top bar changed the magnifier at {zoom}x");
	}
}
