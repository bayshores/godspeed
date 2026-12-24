//! Flows that found sidebar rows jumping: the list changing under Find, a group head leaving, the
//! Find field's clear key, and Show all.

use std::collections::BTreeMap;

use super::*;
use crate::kit::ROW_GAP;

/// Every row named under `prefix` on each frame of a film, as its top and height.
type Tops = Vec<BTreeMap<String, (f32, f32)>>;

/// The rows under `prefix`: the frame drawn before the last action, then `frames` frames, the first
/// the one the action drew, the rest only the frames the window asks for (a frame not drawn
/// repeats the one before). So the action's first frame is compared with the one before it.
fn track(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str, frames: usize) -> Tops {
	track_by(cx, window, prefix, frames, false)
}

/// As `track`, drawing every frame when `every`, as a film of the window does.
fn track_by(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str, frames: usize, every: bool) -> Tops {
	let tops = |cx: &mut HeadlessAppContext| drawn(cx, window, prefix).into_iter().map(|(name, at)| (name, (f32::from(at.top()), f32::from(at.size.height)))).collect();
	let mut film: Tops = vec![tops(cx)];
	for at in 0..frames {
		let drew = if at == 0 || every {
			step_frame(cx, window);
			true
		} else {
			step_asked(cx, window)
		};
		if !drew && let Some(last) = film.last().cloned() {
			film.push(last);
			continue;
		}
		film.push(tops(cx));
	}
	film
}

/// That no row that stays drawn moves more than 0.15 of its whole way (36 points at least) in a
/// frame: it glides and never jumps.
fn none_jumps(what: &str, film: &Tops) {
	let mut ways: BTreeMap<&String, (f32, f32)> = BTreeMap::new();
	for frame in film {
		for (name, (top, _)) in frame {
			let way = ways.entry(name).or_insert((*top, *top));
			way.0 = way.0.min(*top);
			way.1 = way.1.max(*top);
		}
	}
	for pair in film.windows(2) {
		for (name, (top, height)) in &pair[1] {
			let Some((before, _)) = pair[0].get(name) else { continue };
			let (low, high) = ways[name];
			let step = (top - before).abs();
			assert!(step <= 0.15 * 36_f32.max(high - low) + 0.5, "{what}: {name} jumped {step:.1} points in a frame (it is {height:.1} high): {before:.1} to {top:.1}");
		}
	}
}

/// Find narrows the lists, the lists change while it does (a chat comes, a file goes), and Find is
/// cleared, by Backspace or by its clear key: the rows come back in their places and never jump.
/// The query is read back, so the test always clears it.
#[test]
fn rows_never_jump_when_find_is_cleared_after_the_lists_changed_under_it() {
	for (width, height) in [(1100., 600.), (2200., 1200.)] {
		for by_key in [false, true] {
			let now = clock::now_ms();
			let (mut cx, window, frame) = open_in(size(px(width), px(height)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
			settle(&mut cx, window);
			show_sidebar(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
			cx.update_window(window, |_, window, cx| window.input("Lec", cx)).unwrap();
			for _ in 0..3 {
				step_frame(&mut cx, window);
			}
			let now = clock::now_ms();
			change_chats(&mut cx, &frame, |chats| chats.push(LessonSummary { title: "Lecture questions".into(), ..chat("chat_lq", PROB, now) }));
			change_files(&mut cx, &frame, |files| files.retain(|file| file.id.as_ref() != "f_l2"));
			for _ in 0..3 {
				step_frame(&mut cx, window);
			}
			let found = count_named(&mut cx, window, "glide:comes:sidebar:find-clear");
			assert_eq!(found, 1, "Find has no clear key before it is cleared");
			if by_key {
				// On the part of the key that shows, a press clears Find from the first frame of its coming.
				cx.update_window(window, |_, window, cx| window.click_at(ctl("sidebar", "find-clear"), gpui_kit::point(px(2.), px(20.)), cx)).unwrap();
			} else {
				for _ in 0..3 {
					cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap();
				}
			}
			let film = track_by(&mut cx, window, "room:sidebar:", 200, true);
			let what = format!("Find cleared {} at {width}x{height}", if by_key { "by its key" } else { "by Backspace" });
			none_jumps(&what, &film);
			settle(&mut cx, window);
			assert_eq!(count_named(&mut cx, window, "glide:comes:sidebar:find-clear"), 0, "{what}: Find was not cleared");
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{what}: the sidebar asks for frames at rest");
		}
	}
}

/// How many frames from the first until the series `at` is within half a point of where it ends.
fn frames_to_rest(at: &[f32]) -> usize {
	let end = at[at.len() - 1];
	at.iter().rposition(|value| (value - end).abs() > 0.5).map_or(0, |last| last + 1)
}

/// Show all: the five chats already shown stay still and keep their ink every frame, only the
/// sixth comes in. Two runs, as a picture of the window draws a frame of its own, which would
/// hide how the rows glide: one reads where the rows below stand on each frame the window asks
/// for, the other reads the shown chats' ink.
#[test]
fn show_all_keeps_the_chats_shown_still_and_glides_what_is_below_evenly() {
	for width in WIDTHS {
		let head = reg("sidebar:head");
		let (mut cx, window, _) = open_space(width);
		click(&mut cx, window, ctl("sidebar", "all-sessions"));
		// The frame before the press heads both, so the first frame after it is compared with it.
		let (mut below, mut drew) = (vec![top(&mut cx, window, head.clone())], vec![true]);
		for at in 0..80 {
			drew.push(if at == 0 {
				step_frame(&mut cx, window);
				true
			} else {
				step_asked(&mut cx, window)
			});
			below.push(top(&mut cx, window, head.clone()));
		}
		let moved: Vec<usize> = below.windows(2).enumerate().filter(|(_, pair)| (pair[1] - pair[0]).abs() > 0.05).map(|(at, _)| at).collect();
		let (first, last) = (moved[0], moved[moved.len() - 1]);
		assert!(last - first > 10, "the Files head moved in {} frames", last - first);
		let (from, to) = (first + (last - first) / 4, last - (last - first) / 4);
		for at in from..to {
			assert!(drew[at + 1], "the window stood still on frame {} while the Files head was on its way: {below:.1?}", at + 1);
			assert!((below[at + 1] - below[at]).abs() > 0.3, "the Files head stood still on frame {} while on its way: {below:.1?}", at + 1);
		}
		glides("the Files head under Show all", &below);

		let (mut cx, window, _) = open_space(width);
		let shown: Vec<String> = drawn(&mut cx, window, "room:sidebar:").into_keys().filter(|name| name.contains(":chat-")).collect();
		assert_eq!(shown.len(), 5, "the sample space does not show five chats: {shown:?}");
		let names: Vec<&str> = shown.iter().map(String::as_str).collect();
		let rest = inks(&mut cx, window, &names);
		let tops: Vec<f32> = shown.iter().map(|name| drawn(&mut cx, window, name)[name].top().into()).collect();
		click(&mut cx, window, ctl("sidebar", "all-sessions"));
		for at in 0..80 {
			if at == 0 {
				step_frame(&mut cx, window);
			} else if !step_asked(&mut cx, window) {
				continue;
			}
			let now = inks(&mut cx, window, &names);
			for (row, name) in shown.iter().enumerate() {
				let top: f32 = drawn(&mut cx, window, name)[name].top().into();
				assert!((top - tops[row]).abs() < 0.5, "{name} moved from {:.1} to {top:.1} as Show all opened (frame {at})", tops[row]);
				assert!(now[row] > 0.9 * rest[row], "{name} blinked on frame {at}: ink {:.1} of {:.1} at rest", now[row], rest[row]);
			}
		}
	}
}

/// A group shuts quickly: from the click until its rows are gone and the rows below at rest takes
/// under 0.35 s (it took 0.47 s when the fade and the closing ran one after the other at the
/// coming's pace), and a part's whole leave is shorter than its coming (`room::tests`).
#[test]
fn a_group_shuts_in_under_a_third_of_a_second() {
	for width in WIDTHS {
		let (mut cx, window, _) = open_space(width);
		let (first, second) = first_two_groups(&mut cx, window);
		let second = format!(":{}", second.trim_start_matches("ctl:sidebar:"));
		click(&mut cx, window, ctl("sidebar", first.trim_start_matches("ctl:sidebar:")));
		let film = track(&mut cx, window, "room:sidebar:", 150);
		let under: Vec<f32> = film.iter().map(|frame| frame.iter().find(|(name, _)| name.ends_with(&second)).map_or(0., |(_, (top, _))| *top)).collect();
		let shut = frames_to_rest(&under);
		assert!(shut > 5, "the rows below did not move: {shut} frames");
		assert!(shut <= 42, "at {width} the group took {shut} frames (over 0.35 s) to shut");
	}
}

/// Find's clear key comes in with its room and goes with it, so the field glides narrower and wider
/// and the key never appears or vanishes whole in a frame.
#[test]
fn the_find_clear_key_comes_and_goes_with_its_room_and_the_field_glides() {
	for width in WIDTHS {
		let (mut cx, window, _) = open_space(width);
		cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
		settle(&mut cx, window);
		let field = |cx: &mut HeadlessAppContext| drawn(cx, window, "ctl:sidebar:find").get("ctl:sidebar:find").map_or(0., |at| f32::from(at.size.width));
		let key_width = |cx: &mut HeadlessAppContext| drawn(cx, window, "glide:comes:sidebar:find-clear").get("glide:comes:sidebar:find-clear").map_or(0., |at| f32::from(at.size.width));
		let wide = field(&mut cx);
		let film_of = |cx: &mut HeadlessAppContext| -> (Vec<f32>, Vec<f32>) {
			let (mut fields, mut keys) = (Vec::new(), Vec::new());
			fields.push(field(cx));
			keys.push(key_width(cx));
			for at in 0..60 {
				if at == 0 {
					step_frame(cx, window);
				} else {
					step_asked(cx, window);
				}
				fields.push(field(cx));
				keys.push(key_width(cx));
			}
			(fields, keys)
		};
		cx.update_window(window, |_, window, cx| window.input("L", cx)).unwrap();
		let (typed, key) = film_of(&mut cx);
		let narrow = typed[typed.len() - 1];
		assert!(wide - narrow > 20., "the field did not narrow for the key: {wide:.1} to {narrow:.1}");
		assert!(key[1] < 3., "the clear key came at {:.1} points wide on its first frame", key[1]);
		glides("the Find field narrowing", &typed);
		settle(&mut cx, window);
		click(&mut cx, window, ctl("sidebar", "find-clear"));
		let (cleared, key) = film_of(&mut cx);
		assert!(cleared[cleared.len() - 1] > wide - 1., "the field did not widen again: {:.1}", cleared[cleared.len() - 1]);
		assert!(key.iter().take(3).all(|width| *width > 10.), "the clear key was gone on its first frames: {key:.1?}");
		glides("the Find field widening", &cleared);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sidebar asks for frames at rest after Find was cleared");
	}
}

/// A switch from a space with files to one with none takes the Files list's 6 point gap away with
/// the new space at once. With the gap's glide shared between the two spaces' lists, the Files box
/// was 3.5 points taller than it is here, 15 frames into the switch (117.5 points against 121).
#[test]
fn a_switch_to_a_space_with_no_files_takes_the_files_gap_with_the_switch() {
	let (mut cx, window, frame) = open_space(1440.);
	let files = reg("sidebar:files");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: crate::layout_check::screens_one_window::SPAN.into(), page: SpacePage::Progress }, cx)));
	let mut heights = Vec::new();
	for at in 0..40 {
		if at == 0 {
			step_frame(&mut cx, window);
		} else {
			step_asked(&mut cx, window);
		}
		heights.push(cx.update_window(window, |_, window, _| f32::from(window.find(files.clone()).bounds().size.height)).unwrap());
	}
	assert!(heights[15] < 119.2, "the Files box was {} points high 15 frames into the switch: the gap of the old space was still on it", heights[15]);
}

/// How many frames from the press until the lists and the words of `watch` last change: the
/// whole of a coming or a going, its fade as well as its room.
fn frames_changing(film: &[Shot]) -> usize {
	let changed = |one: &Shot, other: &Shot| one.rows != other.rows || (one.ink - other.ink).abs() > 0.5;
	film.windows(2).rposition(|pair| changed(&pair[0], &pair[1])).map_or(0, |last| last + 2)
}

/// A group of files shuts in no more frames than it takes to open, from the press to the last
/// frame its files or their words change.
#[test]
fn a_group_of_files_shuts_in_no_more_frames_than_it_takes_to_open() {
	for width in WIDTHS {
		let (mut cx, window, _) = open_space(width);
		let (first, second) = first_two_groups(&mut cx, window);
		let toggle = ctl("sidebar", first.trim_start_matches("ctl:sidebar:"));
		let head = top(&mut cx, window, ElementId::Name(first.into()));
		let watch = drawn(&mut cx, window, "room:sidebar:").into_iter().filter(|(name, at)| name.contains(":file-") && f32::from(at.top()) > head).min_by(|one, other| f32::from(one.1.top()).total_cmp(&f32::from(other.1.top()))).map(|(name, _)| name).expect("the first group holds no file");
		let under = ElementId::Name(second.into());
		click(&mut cx, window, toggle.clone());
		let shutting = frames_changing(&film_watching(&mut cx, window, ("fold-shut", &watch), "room:sidebar:", under.clone(), 150));
		click(&mut cx, window, toggle);
		let opening = frames_changing(&film_watching(&mut cx, window, ("fold-open", &watch), "room:sidebar:", under, 150));
		assert!(shutting <= opening, "{width}: a group shut in {shutting} frames and opened in {opening}");
	}
}

/// A chat that moves up the list (it was written in last) glides to its place while the chats it
/// passes make room, and none of them jumps.
#[test]
fn a_chat_that_moves_up_the_list_glides_there_and_the_chats_it_passes_make_room() {
	for width in WIDTHS {
		let (mut cx, window, frame) = open_space(width);
		let prefix = "room:sidebar:spc_prob:chat-";
		let before = drawn(&mut cx, window, prefix);
		let now = clock::now_ms();
		change_chats(&mut cx, &frame, |chats| {
			if let Some(chat) = chats.iter_mut().find(|chat| chat.id.as_ref() == "chat_ind") {
				chat.updated_at = iso(now).into();
			}
		});
		let film = track(&mut cx, window, prefix, 90);
		let moved = "room:sidebar:spc_prob:chat-chat_ind";
		let (old_top, new_top) = (f32::from(before[moved].top()), film[film.len() - 1][moved].0);
		assert!(old_top - new_top > 20., "{width}: the chat did not move up the list: {old_top} to {new_top}");
		assert!(film[1][moved].0 > new_top + (old_top - new_top) * 0.7, "{width}: the chat did not start where it stood: {} on its first frame", film[0][moved].0);
		none_jumps("a chat that moves up the list", &film);
	}
}

/// A press on the Find well just before its clear key, a frame or two after the first letter when
/// the key has hardly begun to come and the field still stands where the key will, lands on the
/// sidebar and never falls through to the page behind it, which would close a sidebar that lies
/// over the page.
#[test]
fn a_press_where_the_clear_key_will_stand_does_not_close_the_sidebar() {
	let (mut cx, window, _) = open_space(720.);
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("L", cx)).unwrap();
	for _ in 0..2 {
		step_frame(&mut cx, window);
	}
	let field = bounds_of(&mut cx, window, "ctl:sidebar:find").expect("Find has no field");
	cx.update_window(window, |_, window, cx| window.click_at(ctl("sidebar", "find"), gpui_kit::point(field.size.width - px(4.), px(20.)), cx)).unwrap();
	for _ in 0..40 {
		step_frame(&mut cx, window);
	}
	let panel = drawn(&mut cx, window, "reg:sidebar|").into_values().next().expect("the sidebar is not drawn");
	assert!(f32::from(panel.right()) > 100., "a press where the clear key will stand closed the sidebar: its panel ends at {}", f32::from(panel.right()));
}

/// A long Files list under many chats, at the usual and at larger text sizes: as the lists scroll
/// 100 points at a time, the rows in sight stand a gap apart with no empty stretch between or under
/// them, and each moves by just what was scrolled, whatever rows above it come and go.
#[test]
fn a_long_files_list_has_no_empty_stretch_and_never_jumps_as_it_scrolls() {
	const STEP: f32 = 100.;
	for (text_size, chats) in [(1., 40), (1.5, 40), (2., 20)] {
		let (mut cx, window, frame) = open_space(1440.);
		click(&mut cx, window, ctl("sidebar", "all-sessions"));
		let now = clock::now_ms();
		change_chats(&mut cx, &frame, |list| list.extend((0..chats).map(|n| chat(&format!("chat_x{n}"), PROB, now - n * DAY_MS))));
		change_files(&mut cx, &frame, |files| files.extend((10..70).map(|n| parse_space_file(&file_json(&format!("f_x{n}"), &format!("Lecture {n}: Variance.pdf"), "lecture", false, now)))));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(text_size, cx)));
		settle(&mut cx, window);
		show_sidebar(&mut cx, window);

		let sight = cx.update_window(window, |_, window, _| window.find(reg("scroll:sidebar")).bounds()).unwrap();
		let (above, under) = (f32::from(sight.top()), f32::from(sight.bottom()));
		let start = top(&mut cx, window, reg("sidebar:head")) - above;
		let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).files_scroll.clone());
		let mut before: BTreeMap<String, f32> = BTreeMap::new();
		for step in 0..14 {
			scroll.set_offset(gpui_kit::point(px(0.), px(-start - step as f32 * STEP)));
			step_frame(&mut cx, window);
			let what = format!("at text size {text_size}, {} points down the files", step as f32 * STEP);
			let mut rows: Vec<(String, f32, f32)> = drawn(&mut cx, window, &format!("room:sidebar:{PROB}:"))
				.into_iter()
				.filter(|(name, _)| name.contains(":file-") || name.contains(":group-"))
				.map(|(name, at)| (name, f32::from(at.top()), f32::from(at.bottom())))
				.collect();
			rows.sort_by(|one, other| one.1.total_cmp(&other.1));
			for pair in rows.windows(2) {
				let ((upper, _, end), (lower, next, _)) = (&pair[0], &pair[1]);
				if *next > above && *end < under {
					assert!(next - end <= ROW_GAP + 0.5, "{what}: {:.1} empty points between {upper} and {lower}", next - end);
				}
			}
			assert!(rows.last().is_some_and(|(_, _, end)| *end >= under), "{what}: the rows end above the foot of the sidebar: {:?}", rows.last());
			for (name, now, _) in &rows {
				if let Some(was) = before.get(name) {
					assert!((was - now - STEP).abs() < 0.5, "{what}: {name} moved {:.1} points as the lists scrolled {STEP}", was - now);
				}
			}
			before = rows.into_iter().map(|(name, at, _)| (name, at)).collect();
		}
	}
}

/// What is typed in Find shows its first matches, however far down the lists were scrolled.
#[test]
fn typing_in_find_brings_the_lists_to_their_top() {
	let (mut cx, window, frame) = open_space(1440.);
	let now = clock::now_ms();
	change_files(&mut cx, &frame, |files| files.extend((10..70).map(|n| parse_space_file(&file_json(&format!("f_x{n}"), &format!("Lecture {n}: Variance.pdf"), "lecture", false, now)))));
	settle(&mut cx, window);
	let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).files_scroll.clone());
	scroll.set_offset(gpui_kit::point(px(0.), px(-800.)));
	settle(&mut cx, window);
	assert_eq!(scroll.offset().y, px(-800.), "the lists are too short to scroll");
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("Lec", cx)).unwrap();
	step_frame(&mut cx, window);
	assert_eq!(scroll.offset().y, px(0.), "the first matches are out of sight");
	assert!(scroll.max_offset().y > px(0.), "the matches all fit, so nothing was out of sight");
}
