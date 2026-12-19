//! The Latest key comes and goes as every key does: coming, its room under the chat opens first and
//! it fades in once the room is nearly open; going, it fades out where it stands and only then does
//! its room shut, so it is never cut off while it shows; turned back on the way, it goes back from
//! where it is. Its light is read from its pixels, at the point brightest once it rests. Every
//! third frame is kept as a picture (`latest-key-<what>-<frame>`) to be watched.

use std::collections::HashMap;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, Point, point, px};

use super::frames_asked_at_rest;
use super::pixels::sample_pixel;
use super::reach::click_in_sight;
use super::scroll_glides::{bounds, next_frame, wheel};
use super::scroll_glides_lesson::{LATEST, chat, scrolled_up_chat, shows};
use super::{HEIGHT, settle};
use crate::headless::{self, Picture};
use crate::kit::ctl;

fn room() -> ElementId {
	ElementId::Name("room:lesson:jump-end".into())
}

/// The window as drawn now, kept only in memory.
fn capture(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Picture {
	let width = cx.update_window(window, |_, window, _| window.viewport_size().width).unwrap();
	let image = cx.capture_screenshot(window).unwrap();
	Picture { scale: image.width() as f32 / f32::from(width), image }
}

/// How bright `picture` is at `at`: its three colors summed.
fn light_at(picture: &Picture, at: Point<Pixels>) -> u32 {
	sample_pixel(picture, at.x, at.y).0.iter().take(3).map(|channel| u32::from(*channel)).sum()
}

/// How bright the key is drawn at each whole point inside it that its room shows, by how far the
/// point is from the key's corner; none while it is not drawn.
fn lights(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> HashMap<(i32, i32), u32> {
	let drawn = cx
		.update_window(window, |_, window, _| Some((window.try_find(ctl("lesson", LATEST))?.bounds(), window.try_find(room())?.bounds())))
		.unwrap();
	let Some((key, room)) = drawn else { return HashMap::new() };
	let picture = capture(cx, window);
	let mut shown = HashMap::new();
	for down in 1..(f32::from(key.size.height) as i32 - 1) {
		for along in 1..(f32::from(key.size.width) as i32 - 1) {
			let point = key.origin + point(px(along as f32), px(down as f32));
			if room.contains(&point) && point.y < room.bottom() - px(1.) {
				shown.insert((along, down), light_at(&picture, point));
			}
		}
	}
	shown
}

/// The key's room's height, none once it is gone.
fn room_height(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| window.try_find(room()).map_or(0., |room| f32::from(room.bounds().size.height))).unwrap()
}

/// The key's resting point brightest, how bright it is, and how bright the room's backdrop is
/// beside the key.
fn resting_light(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> ((i32, i32), u32, u32) {
	let (&at, &lit) = lights(cx, window).iter().max_by_key(|(_, light)| **light).expect("the key is not drawn at rest");
	let key: Bounds<Pixels> = bounds(cx, window, ctl("lesson", LATEST));
	let dark = light_at(&capture(cx, window), point(key.left() - px(6.), key.center().y));
	assert!(lit > dark + 100, "the key's brightest point ({lit}) is hardly brighter than the room's backdrop ({dark})");
	(at, lit, dark)
}

/// One frame of the key: its room's height, how bright the point asked for is where the room shows
/// it, and how bright every point the room shows is.
struct Seen {
	room: f32,
	at: Option<u32>,
	lights: HashMap<(i32, i32), u32>,
}

/// Plays `frames` frames, turning the wheel `up` points at the frame `turn` names, and gives what
/// each shows of the key, its light read at `at`.
fn play(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (name, frames): (&str, usize), at: Option<(i32, i32)>, turn: Option<(usize, f32)>) -> Vec<Seen> {
	(0..frames)
		.map(|frame| {
			if let Some((_, up)) = turn.filter(|(when, _)| *when == frame) {
				let center = bounds(cx, window, ElementId::Name("reg:scroll:lesson:column".into())).center();
				wheel(cx, window, center, up);
			}
			next_frame(cx, window);
			if frame % 3 == 0 {
				headless::save_picture(cx, window, &format!("latest-key-{name}-{frame:03}"));
			}
			let lights = lights(cx, window);
			Seen { room: room_height(cx, window), at: at.and_then(|at| lights.get(&at).copied()), lights }
		})
		.collect()
}

/// The learner scrolls a long chat up: the key's room opens over several frames, never a fifth of
/// its height in one, and the key shows no light until its room is nearly open; then it fades in
/// over several frames, never a tenth of its way from the backdrop in one.
#[test]
fn the_latest_key_opens_its_room_before_it_fades_in() {
	let (mut cx, window, _page, column) = chat(HEIGHT, false);
	let screen = f32::from(column.bounds().size.height);
	let frames = play(&mut cx, window, ("comes", 90), None, Some((0, 2. * screen)));
	let (at, lit, dark) = resting_light(&mut cx, window);
	let full = f32::max(room_height(&mut cx, window), 1.);
	let heights: Vec<f32> = frames.iter().map(|frame| frame.room).collect();
	assert!(full > 20. && heights.iter().filter(|height| **height > 0.5 && **height < full - 0.5).count() >= 6, "the room did not open over several frames: {heights:?}");
	assert!(heights.windows(2).all(|pair| pair[1] - pair[0] <= full / 5. && pair[1] >= pair[0] - 0.01), "the room jumped open or shut on the way: {heights:?}");
	let way = lit - dark;
	let seen: Vec<(f32, Option<u32>)> = frames.iter().map(|frame| (frame.room, frame.lights.get(&at).copied())).collect();
	for (height, light) in &seen {
		assert!(light.is_none_or(|light| light * 10 <= dark * 10 + way || *height >= 0.85 * full), "the key showed before its room was nearly open ({dark} to {lit}): {seen:?}");
	}
	let lights: Vec<u32> = seen.iter().filter_map(|(_, light)| *light).collect();
	assert!(lights.windows(2).all(|pair| pair[1].abs_diff(pair[0]) * 10 <= way + 10), "the key faded in more than a tenth of its way in a frame ({dark} to {lit}): {lights:?}");
	assert!(lights.iter().filter(|light| **light * 10 > dark * 10 + way && **light * 10 + way < lit * 10).count() >= 4, "the key popped in ({dark} to {lit}): {lights:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the Latest key asks for frames at rest");
}

/// Pressed, the key fades out where it stands, in its room still whole, and only once it shows no
/// light does its room shut.
#[test]
fn the_latest_key_fades_out_before_its_room_shuts() {
	let (mut cx, window, _page, _column) = scrolled_up_chat(HEIGHT, false, 2.);
	let (at, lit, dark) = resting_light(&mut cx, window);
	let full = room_height(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", LATEST));
	let frames = play(&mut cx, window, ("goes", 60), Some(at), None);
	let way = lit - dark;
	let seen: Vec<(f32, Option<u32>)> = frames.iter().map(|frame| (frame.room, frame.at)).collect();
	for (height, light) in &seen {
		assert!(*height >= full - 0.5 || light.is_none_or(|light| light * 10 <= dark * 10 + way), "the room shut on the key while it still showed ({dark} to {lit}, room {full}): {seen:?}");
	}
	assert!(seen.iter().filter(|(height, light)| *height >= full - 0.5 && light.is_some_and(|light| light * 10 > dark * 10 + way && light * 10 + way < lit * 10)).count() >= 4, "the key did not fade out in its room ({dark} to {lit}): {seen:?}");
	assert!(!shows(&mut cx, window, room()), "the key's room did not go: {seen:?}");
}

/// The learner scrolls back to the end, and up again before the key has gone: it turns back from
/// where it is, its brightest point never more than a tenth of its way from the backdrop in a frame.
#[test]
fn the_latest_key_turns_back_without_a_blink() {
	let (mut cx, window, _page, column) = scrolled_up_chat(HEIGHT, false, 2.);
	let (at, lit, dark) = resting_light(&mut cx, window);
	let screen = f32::from(column.bounds().size.height);
	wheel(&mut cx, window, column.bounds().center(), -3. * screen);
	let frames = play(&mut cx, window, ("back", 40), Some(at), Some((4, screen)));
	let seen: Vec<Option<u32>> = frames.iter().map(|frame| frame.at).collect();
	assert!(seen[1..4].iter().any(|light| light.is_some_and(|light| light + 10 < lit)), "the key did not start to go at the end: {seen:?}");
	assert!(seen[2..7].iter().all(Option::is_some), "the key's brightest point was hidden as it turned back: {seen:?}");
	let way = lit - dark;
	for pair in seen.windows(2) {
		if let [Some(was), Some(now)] = pair {
			assert!(was.abs_diff(*now) * 10 <= way + 10, "the key blinked as it turned back ({dark} to {lit}): {seen:?}");
		}
	}
	assert!(seen[seen.len() - 1].is_some_and(|light| light.abs_diff(lit) <= 10), "the key did not come back lit: {seen:?}");
	settle(&mut cx, window);
}
