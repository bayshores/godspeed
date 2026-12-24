//! The sidebar's rows come and go in their places: a group of files folds shut and open, a chat row
//! that leaves the list fades where it stands and then its room closes, and the rows below glide.
//! None jumps or vanishes in a frame, and nothing asks for frames at rest.

use std::collections::BTreeMap;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, SharedString, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, iso};

use super::pixels::{max_channel_diff, pixels_in};
use super::reach::click_in_sight;
use super::screens_one_window::{PROB, SPAN, file_json, one_window_snapshot};
use super::screens_search_motion::{MOST_BACK, walks};
use super::{frames_asked_at_rest, open_in, settle, show_sidebar, step_asked, step_frame};
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::files::{SpaceFile, parse_space_file};

/// A narrow window, where the sidebar lies over the page, and a wide one, where it stands beside it.
const WIDTHS: [f32; 2] = [720., 1440.];

fn open_space(width: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(width), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	(cx, window, frame)
}

/// What is drawn whose name starts with `prefix`, by name, with where it is.
fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> BTreeMap<String, Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with(prefix) => Some((name.to_string(), el.bounds())),
				_ => None,
			})
			.collect()
	})
	.unwrap()
}

fn top(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> f32 {
	cx.update_window(window, |_, window, _| f32::from(window.find(id).bounds().top())).unwrap()
}

fn click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) {
	cx.update_window(window, |_, window, cx| window.click(id, cx)).unwrap();
}

/// Where a film of the sidebar's frames is written when the check is run with it set, for looking
/// at them.
const FILM_ENV: &str = "GS_SIDEBAR_FILM_DIR";

/// The sidebar's rows as one frame of `film` shows them, written when `FILM_ENV` is set.
fn snap(cx: &mut HeadlessAppContext, window: AnyWindowHandle, film: &str, frame: usize) {
	let from = if film.starts_with("group") || film.starts_with("file") { 470. } else { 110. };
	let Some(dir) = std::env::var_os(FILM_ENV).map(std::path::PathBuf::from) else { return };
	if !frame.is_multiple_of(3) {
		return;
	}
	let Picture { image, scale } = headless::capture(cx, window);
	let (x, y, w, h) = ((0. * scale) as u32, (from * scale) as u32, (330. * scale) as u32, (420. * scale) as u32);
	std::fs::create_dir_all(&dir).unwrap();
	image::imageops::crop_imm(&image, x, y, w.min(image.width()), h.min(image.height() - y)).to_image().save(dir.join(format!("{film}-{frame:03}.png"))).unwrap();
}

/// One frame of a film of the rows boxed by `Presence` whose names start with `prefix` (a row's height
/// in its box), the top of the part under them, and the words of `label`.
#[derive(Clone)]
struct Shot {
	rows: BTreeMap<String, f32>,
	under: f32,
	/// The ink of the row `film_watching` watches.
	ink: f32,
	/// The top of the part under the rows on the frame drawn just before the film's first, which
	/// that frame is compared with.
	from: f32,
}

fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, prefix: &str, under: ElementId, frames: usize) -> Vec<Shot> {
	film_watching(cx, window, (name, ""), prefix, under, frames)
}

/// As `film`, with the ink of the row named `watch` on each frame drawn.
fn film_watching(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (name, watch): (&str, &str), prefix: &str, under: ElementId, frames: usize) -> Vec<Shot> {
	let mut film: Vec<Shot> = Vec::new();
	let from = top(cx, window, under.clone());
	for at in 0..frames {
		// The first frame is the one the press itself draws; after it only the frames asked for.
		let drew = if at == 0 {
			step_frame(cx, window);
			true
		} else {
			step_asked(cx, window)
		};
		if !drew && let Some(last) = film.last().cloned() {
			film.push(last);
			continue;
		}
		snap(cx, window, name, at);
		let rows = drawn(cx, window, prefix).into_iter().map(|(name, at)| (name, f32::from(at.size.height))).collect();
		let ink = if watch.is_empty() { 0. } else { ink(cx, window, watch) };
		film.push(Shot { rows, under: top(cx, window, under.clone()), ink, from });
	}
	film
}

/// How much of the row boxed under `name` shows: the spread of the brightness of its pixels, which
/// falls as the row fades and is zero for a bare background.
fn ink(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> f32 {
	inks(cx, window, &[name])[0]
}

/// As `ink`, for each of `names` from one picture of the window.
fn inks(cx: &mut HeadlessAppContext, window: AnyWindowHandle, names: &[&str]) -> Vec<f32> {
	let Picture { image, scale } = headless::capture(cx, window);
	names
		.iter()
		.map(|name| {
			let Some(at) = drawn(cx, window, name).get(*name).copied() else { return 0. };
			let (x, y) = ((f32::from(at.left()) * scale) as u32, (f32::from(at.top()) * scale) as u32);
			let (w, h) = (((f32::from(at.size.width)) * scale) as u32, ((f32::from(at.size.height)) * scale) as u32);
			let luma: Vec<f32> = (y..(y + h).min(image.height()))
				.flat_map(|row| (x..(x + w).min(image.width())).map(move |col| (row, col)))
				.map(|(row, col)| {
					let [r, g, b, _] = image.get_pixel(col, row).0;
					0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
				})
				.collect();
			let mean = luma.iter().sum::<f32>() / luma.len().max(1) as f32;
			(luma.iter().map(|value| (value - mean).powi(2)).sum::<f32>() / luma.len().max(1) as f32).sqrt()
		})
		.collect()
}

/// That the row named `name` is seen fading: its ink does not fall to nothing or rise from it in a
/// frame (no frame changes it by more than `0.15` of its largest), and the first frames show it
/// about as it was. `ink_at` is the row's ink on each of the frames since it began to go or come.
fn seen_fading(what: &str, name: &str, ink_at: &[f32]) {
	let most = ink_at.iter().copied().fold(0., f32::max);
	assert!(most > 1., "{what}: {name} showed no ink at all: {ink_at:.1?}");
	let steps: Vec<f32> = ink_at.windows(2).map(|pair| (pair[1] - pair[0]).abs() / most).collect();
	assert!(steps.iter().all(|step| *step <= 0.15), "{what}: {name} changed its ink by more than 0.15 in a frame: {ink_at:.1?}");
	assert!(ink_at.first().zip(ink_at.last()).is_some_and(|(first, last)| (first - last).abs() > 0.7 * most), "{what}: {name} did not fade all the way: {ink_at:.1?}");
}

/// Where the row named `name` is drawn, or nothing.
fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Option<Bounds<Pixels>> {
	drawn(cx, window, name).get(name).copied()
}

/// That every step of `what`'s places is a tenth of the way it goes, or less, and a hair: it glides
/// where it goes and never jumps.
fn glides(what: &str, places: &[f32]) {
	let (low, high) = places.iter().fold((f32::MAX, f32::MIN), |(low, high), at| (low.min(*at), high.max(*at)));
	let steps: Vec<f32> = places.windows(2).map(|pair| (pair[1] - pair[0]).abs()).collect();
	assert!(steps.iter().all(|step| *step <= 0.1 * 36_f32.max(high - low) + 0.5), "{what}: it jumped in a frame: {places:.1?}");
}

/// Where the part under the rows stood on the frame before the film and on each of its frames.
fn unders(film: &[Shot]) -> Vec<f32> {
	film.first().map(|frame| frame.from).into_iter().chain(film.iter().map(|frame| frame.under)).collect()
}

/// That what is under the rows moved from `from` to `to` one way, none of its frames more than a
/// tenth of the way (and a hair), and over more than ten frames.
fn travelled(what: &str, film: &[Shot]) {
	let unders = unders(film);
	let (first, last) = (unders[0], unders[unders.len() - 1]);
	let way = last - first;
	assert!(way.abs() > 20., "{what}: the part under the rows did not move enough: {unders:.1?}");
	let steps: Vec<f32> = unders.windows(2).map(|pair| (pair[1] - pair[0]) * way.signum()).collect();
	assert!(steps.iter().all(|step| *step >= -0.5), "{what}: the part under the rows turned back: {unders:.1?}");
	assert!(steps.iter().all(|step| *step <= 0.1 * way.abs() + 0.5), "{what}: the part under the rows jumped more than a tenth of its way in a frame: {unders:.1?}");
	assert!(steps.iter().filter(|step| step.abs() > 0.05).count() > 10, "{what}: the part under the rows moved in too few frames: {unders:.1?}");
}

/// That no row appears or vanishes at size: it is under 3 points high on the frame it first shows
/// and on the last frame it shows.
fn none_pops(what: &str, before: &BTreeMap<String, f32>, film: &[Shot]) {
	let mut was = before.clone();
	for (at, frame) in film.iter().enumerate() {
		for (name, height) in &frame.rows {
			let new = !was.contains_key(name);
			assert!(!new || *height < 3., "{what}: {name} appeared {height:.1} points high on frame {at}");
		}
		for (name, height) in &was {
			let gone = !frame.rows.contains_key(name);
			assert!(!gone || *height < 3., "{what}: {name} vanished {height:.1} points high on frame {at}");
		}
		was = frame.rows.clone();
	}
}

/// The first group's header and the next one's, as the sidebar draws them.
fn first_two_groups(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (String, String) {
	let mut groups: Vec<(String, f32)> = drawn(cx, window, "ctl:sidebar:group-").into_iter().map(|(name, at)| (name, f32::from(at.top()))).collect();
	groups.sort_by(|one, other| one.1.total_cmp(&other.1));
	assert!(groups.len() >= 2, "the sidebar shows fewer than two file groups: {groups:?}");
	(groups[0].0.clone(), groups[1].0.clone())
}

fn heights(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> BTreeMap<String, f32> {
	drawn(cx, window, prefix).into_iter().map(|(name, at)| (name, f32::from(at.size.height))).collect()
}

/// A group of files folds shut and open: its rows stay while they fade and then close, the group
/// under it glides up and back, and no row pops.
#[test]
fn a_group_of_files_folds_shut_and_open_with_the_rows_under_it_gliding() {
	for width in WIDTHS {
		group_folds(width);
	}
}

fn group_folds(width: f32) {
	let (mut cx, window, _) = open_space(width);
	let (first, second) = first_two_groups(&mut cx, window);
	let (first_key, second_id) = (first.trim_start_matches("ctl:").to_owned(), ElementId::Name(second.into()));
	let before = heights(&mut cx, window, "room:sidebar:");
	let files = before.keys().filter(|name| name.contains(":file-")).count();
	assert!(files > 0, "the first group holds no files: {before:?}");
	let (_, group) = first_key.split_once(':').expect("a group's name has its page");
	let toggle = ctl("sidebar", group);

	click(&mut cx, window, toggle.clone());
	let shutting = film(&mut cx, window, &format!("group-shut-{width}"), "room:sidebar:", second_id.clone(), 150);
	let kept = shutting.iter().take_while(|frame| frame.rows.len() == before.len()).count();
	assert!(kept >= 8, "the rows did not stay while they faded: {kept} frames: {:?}", shutting.iter().map(|frame| frame.rows.len()).collect::<Vec<_>>());
	travelled("a group shutting", &shutting);
	none_pops("a group shutting", &before, &shutting);
	assert!(shutting.last().is_some_and(|frame| frame.rows.len() < before.len()), "the group's rows are still drawn once it is shut");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a shut group asks for frames at rest");

	let shut = heights(&mut cx, window, "room:sidebar:");
	click(&mut cx, window, toggle);
	let opening = film(&mut cx, window, &format!("group-open-{width}"), "room:sidebar:", second_id, 150);
	travelled("a group opening", &opening);
	none_pops("a group opening", &shut, &opening);
	settle(&mut cx, window);
	assert_eq!(heights(&mut cx, window, "room:sidebar:").len(), before.len(), "the group's rows did not come back");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "an open group asks for frames at rest");
}

/// While Find holds text each group it lists is open, so a press on a group's head then does
/// nothing, now or once Find is cleared.
#[test]
fn a_group_pressed_while_finding_is_as_it_was_once_find_is_cleared() {
	let (mut cx, window, _) = open_space(1440.);
	let (group, _) = first_two_groups(&mut cx, window);
	let before = heights(&mut cx, window, "room:sidebar:");
	cx.update_window(window, |_, window, cx| {
		window.press("cmd-f", cx);
		window.input("Lec", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(heights(&mut cx, window, "room:sidebar:").len() < before.len(), "Find left no row out");
	click(&mut cx, window, ElementId::Name(group.into()));
	settle(&mut cx, window);
	click(&mut cx, window, ctl("sidebar", "find-clear"));
	settle(&mut cx, window);
	assert_eq!(heights(&mut cx, window, "room:sidebar:"), before, "the group's files went once Find was cleared");
}

/// A chat row that leaves the list (here, past the fifth, folded away) fades where it stands, then
/// its room closes and the rows below glide up.
#[test]
fn a_chat_that_leaves_fades_in_place_then_its_room_closes_and_the_rows_below_glide_up() {
	for width in WIDTHS {
		chat_leaves(width);
	}
}

fn chat_leaves(width: f32) {
	let (mut cx, window, _) = open_space(width);
	let toggle = ctl("sidebar", "all-sessions");
	click(&mut cx, window, toggle.clone());
	settle(&mut cx, window);
	let before = heights(&mut cx, window, "room:sidebar:");
	let chats = before.keys().filter(|name| name.contains(":chat-")).count();
	assert!(chats > 5, "the list did not open past five chats: {before:?}");

	click(&mut cx, window, toggle.clone());
	let mut chats_by_top: Vec<(String, f32)> = drawn(&mut cx, window, "room:sidebar:").into_iter().filter(|(name, _)| name.contains(":chat-")).map(|(name, at)| (name, f32::from(at.top()))).collect();
	chats_by_top.sort_by(|one, other| one.1.total_cmp(&other.1));
	let last_chat = chats_by_top.last().expect("no chat row").0.clone();
	let shutting = film_watching(&mut cx, window, (&format!("chat-leaves-{width}"), &last_chat), "room:sidebar:", toggle.clone(), 150);
	let left = before.keys().find(|name| !shutting.last().unwrap().rows.contains_key(*name) && name.contains(":chat-")).expect("no chat row left").clone();
	let stood = shutting.iter().take_while(|frame| frame.rows.get(&left).is_some_and(|height| *height > 30.)).count();
	assert!(stood >= 8, "{left} did not stay whole while it faded: {stood} frames: {:?}", shutting.iter().map(|frame| frame.rows.get(&left).copied()).collect::<Vec<_>>());
	assert!(shutting.iter().take(stood.min(8)).all(|frame| (frame.under - shutting[0].under).abs() < 0.5), "the rows below moved while the chat still faded");
	travelled("a chat leaving", &shutting);
	none_pops("a chat leaving", &before, &shutting);
	let fading: Vec<f32> = shutting.iter().take_while(|frame| frame.rows.get(&last_chat).is_some_and(|height| *height > 0.98 * before[&last_chat])).map(|frame| frame.ink).collect();
	seen_fading("a chat leaving", &last_chat, &fading);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest");
}

/// "Show all N" and "Show fewer" swap their words with the old and the new drawn together, so no
/// frame is empty: the toggle's ink never falls to a fraction of what it rests with, and a frame on
/// the way shows neither the old words nor the new alone.
#[test]
fn show_all_changes_its_words_with_none_empty_for_a_frame() {
	let (mut cx, window, _) = open_space(1440.);
	let toggle = ctl("sidebar", "all-sessions");
	let words = |cx: &mut HeadlessAppContext| drawn(cx, window, "txt:sidebar").keys().filter(|name| name.ends_with(":all-sessions")).count();
	assert_eq!(words(&mut cx), 1, "the toggle's words are not drawn once");
	let at = cx.update_window(window, |_, window, _| window.find(toggle.clone()).bounds()).unwrap();
	let ink = |picture: &Picture| pixels_in(picture, at).iter().filter(|pixel| max_channel_diff(**pixel, *picture.image.get_pixel(0, 0)) > 12).count();
	let start_picture = headless::capture(&mut cx, window);
	let (start, first) = (ink(&start_picture), pixels_in(&start_picture, at));
	click(&mut cx, window, toggle);
	let mut inks = Vec::new();
	let mut films = Vec::new();
	for _ in 0..60 {
		step_frame(&mut cx, window);
		let picture = headless::capture(&mut cx, window);
		inks.push(ink(&picture));
		films.push(pixels_in(&picture, at));
	}
	settle(&mut cx, window);
	assert_eq!(words(&mut cx), 1, "the old words are still drawn once the change is over");
	let end = *inks.last().unwrap();
	let least = *inks.iter().min().unwrap();
	assert!(least * 10 >= start.min(end) * 4, "a frame of the toggle's change is nearly empty: {least} inked pixels against {start} and {end}: {inks:?}");
	let last = films.last().unwrap();
	let differs = |one: &[image::Rgba<u8>], other: &[image::Rgba<u8>]| one.iter().zip(other).any(|(a, b)| max_channel_diff(*a, *b) > 8);
	assert!(films.iter().any(|film| differs(film, &first) && differs(film, last)), "the old words and the new were never drawn together");
}

/// A space switch from a chat leaves the new space's list with no lit row: the open chat's fill
/// stays with the list it lit, and is not drawn again in the new list's place.
#[test]
fn a_space_switch_lights_no_row_of_the_new_spaces_list() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson("chat_bayes".into()));
	settle(&mut cx, window);
	let live_fills = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("lit:sidebar-chats")))
				.count()
		})
		.unwrap()
	};
	assert_eq!(live_fills(&mut cx), 1, "the open chat's row is not lit at rest");
	click_in_sight(&mut cx, window, ctl("nav", &format!("space-{SPAN}")));
	for frame in 0..60 {
		step_frame(&mut cx, window);
		assert_eq!(live_fills(&mut cx), 0, "the new space's list lights a row on frame {frame}, where the old space's open chat stood");
	}
}

/// Under Reduce Motion a group's files fade out briefly and the room is shut at once after, and
/// nothing asks for frames once it has.
#[test]
fn under_reduce_motion_a_group_shuts_after_a_brief_fade_and_asks_for_no_frames_after() {
	let (mut cx, window, _) = open_space(1440.);
	cx.update(|cx| cx.set_reduce_motion(true));
	let (first, _) = first_two_groups(&mut cx, window);
	let before = heights(&mut cx, window, "room:sidebar:");
	click(&mut cx, window, ctl("sidebar", first.trim_start_matches("ctl:sidebar:")));
	step_frame(&mut cx, window);
	for _ in 0..2 {
		step_asked(&mut cx, window);
	}
	assert_eq!(heights(&mut cx, window, "room:sidebar:").len(), before.len(), "the group's files were gone 25 ms after it shut, with no fade");
	for _ in 0..17 {
		step_asked(&mut cx, window);
	}
	let after = heights(&mut cx, window, "room:sidebar:");
	assert!(after.len() < before.len(), "the group's files are still drawn 160 ms after it shut: {after:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a group shut under Reduce Motion asks for frames at rest");
}

/// Changes the files the sample space holds, as a reread of its record would.
fn change_files(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, change: impl FnOnce(&mut Vec<SpaceFile>)) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| {
			feed.change(
				|data| {
					if let Some(Read::Ready(progress)) = data.progress.get_mut(&SharedString::from(PROB)) {
						change(&mut progress.space_files);
					}
				},
				cx,
			);
		});
	});
}

/// A file removed from a group fades where it stands and then its room closes, and the group under
/// it glides up; a file added to it opens its room and then fades in, the group under it gliding
/// down. No row pops in either.
#[test]
fn a_file_removed_from_a_group_or_added_to_it_comes_and_goes_in_its_place() {
	for width in WIDTHS {
		file_goes_and_comes(width);
	}
}

fn file_goes_and_comes(width: f32) {
	const GONE: &str = "room:sidebar:spc_prob:file-f_l2";
	const ADDED: &str = "room:sidebar:spc_prob:file-f_l9";
	let (mut cx, window, frame) = open_space(width);
	let (_, second) = first_two_groups(&mut cx, window);
	let second = ElementId::Name(second.into());
	let before = heights(&mut cx, window, "room:sidebar:");
	assert!(before.contains_key(GONE), "the sample group does not hold {GONE}: {before:?}");

	// A group of two lectures that loses one is no group (a series of one goes under Other), so the
	// third comes first.
	let now = clock::now_ms();
	change_files(&mut cx, &frame, |files| files.push(parse_space_file(&file_json("f_l9", "Lecture 05: Variance.pdf", "lecture", false, now))));
	let adding = film_watching(&mut cx, window, (&format!("file-added-{width}"), ADDED), "room:sidebar:", second.clone(), 150);
	assert!(adding.last().is_some_and(|frame| frame.rows.get(ADDED).is_some_and(|height| *height > 30.)), "the added file did not come whole: {:?}", adding.last().map(|frame| frame.rows.get(ADDED)));
	travelled("a file added", &adding);
	none_pops("a file added", &before, &adding);
	let opened = adding.iter().position(|frame| frame.rows.contains_key(ADDED)).expect("the added file's room never opened");
	let coming: Vec<f32> = adding[opened..].iter().map(|frame| frame.ink).collect();
	let peak = coming.iter().position(|ink| *ink >= coming.iter().copied().fold(0., f32::max) * 0.999).unwrap_or(0);
	seen_fading("a file added", ADDED, &coming[..=peak]);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a file came");

	let added = heights(&mut cx, window, "room:sidebar:");
	change_files(&mut cx, &frame, |files| files.retain(|file| file.id.as_ref() != "f_l2"));
	let removing = film_watching(&mut cx, window, (&format!("file-removed-{width}"), GONE), "room:sidebar:", second, 150);
	let stood = removing.iter().take_while(|frame| frame.rows.get(GONE).is_some_and(|height| *height > 30.)).count();
	assert!(stood >= 8, "the removed file did not stay whole while it faded: {stood} frames: {:?}", removing.iter().map(|frame| frame.rows.get(GONE).copied()).collect::<Vec<_>>());
	assert!(removing.iter().take(stood.min(8)).all(|frame| (frame.under - removing[0].under).abs() < 0.5), "the group under it moved while the file still faded");
	assert!(removing.last().is_some_and(|frame| !frame.rows.contains_key(GONE)), "the removed file is still drawn once it has left");
	travelled("a file removed", &removing);
	none_pops("a file removed", &added, &removing);
	let fading: Vec<f32> = removing.iter().take_while(|frame| frame.rows.get(GONE).is_some_and(|height| *height > 0.98 * added[GONE])).map(|frame| frame.ink).collect();
	seen_fading("a file removed", GONE, &fading);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a file left");
}

/// Changes the lessons (the chats) the sample holds, as a reread of them would.
fn change_chats(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, change: impl FnOnce(&mut Vec<LessonSummary>)) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| {
			feed.change(
				|data| {
					if let Read::Ready(chats) = &mut data.lessons {
						change(chats);
					}
				},
				cx,
			);
		});
	});
}

fn chat(id: &str, space: &str, updated: i64) -> LessonSummary {
	LessonSummary { id: id.into(), title: format!("A chat called {id}").into(), space_id: Some(space.into()), updated_at: iso(updated).into(), folder: None }
}

/// How many drawn elements are named `name`.
fn count_named(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> usize {
	cx.update_window(window, |_, window, _| window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(found)) if found == name)).count()).unwrap()
}

/// A file that changes group is drawn once and moves: adding "Lecture 02" moves "Lecture 01" into a
/// new group, and taking it away moves it back to the root. No frame draws the file twice, and the
/// window stops drawing once the move is over.
#[test]
fn a_file_that_changes_group_is_drawn_once_and_the_window_stops_asking_for_frames() {
	for width in WIDTHS {
		file_changes_group(width);
	}
}

fn file_changes_group(width: f32) {
	const MOVED: &str = "ctl:sidebar:file-f_l1";
	let (mut cx, window, frame) = open_space(width);
	let now = clock::now_ms();
	let run = |cx: &mut HeadlessAppContext, what: &str| {
		let mut last_drawn = 0;
		for at in 0..240 {
			let drew = if at == 0 {
				step_frame(cx, window);
				true
			} else {
				step_asked(cx, window)
			};
			if drew {
				last_drawn = at;
				assert!(count_named(cx, window, MOVED) <= 1, "{what}: the moved file was drawn twice on frame {at}");
			}
		}
		assert!(last_drawn < 120, "{what}: the window was still drawing on frame {last_drawn}");
	};
	// Two lectures make a group; one alone sits under Other, at the root.
	change_files(&mut cx, &frame, |files| files.retain(|file| file.id.as_ref() != "f_l2"));
	run(&mut cx, "a group losing its second file");
	change_files(&mut cx, &frame, |files| files.push(parse_space_file(&file_json("f_l2", "Lecture 03: Independence and Counting.pdf", "lecture", false, now))));
	run(&mut cx, "a group coming back");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a file moved");
}

/// A file row on its way out takes no hover, so the pointer over it brings up no `···`.
#[test]
fn a_file_row_on_its_way_out_takes_no_hover_menu_or_key() {
	let (mut cx, window, _) = open_space(1440.);
	let (first, _) = first_two_groups(&mut cx, window);
	click(&mut cx, window, ctl("sidebar", first.trim_start_matches("ctl:sidebar:")));
	step_frame(&mut cx, window);
	for _ in 0..6 {
		step_asked(&mut cx, window);
	}
	let leaving = heights(&mut cx, window, "room:sidebar:").into_iter().find(|(name, height)| name.contains(":file-f_l") && *height > 30.).expect("no file is leaving").0;
	let id = leaving.rsplit(":file-").next().expect("a file row's name has its id").to_owned();
	let row = bounds_of(&mut cx, window, &format!("ctl:sidebar:file-{id}")).expect("the leaving file's key is not drawn");
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: row.center(), ..Default::default() }), cx)).unwrap();
	step_frame(&mut cx, window);
	step_frame(&mut cx, window);
	let more = cx.update_window(window, |_, window, _| window.try_find(ctl("sidebar", &format!("more-{id}"))).is_some()).unwrap();
	assert!(!more, "the pointer over a file on its way out brought up its ···");
}

/// A chat new to a list of more than five comes in as the fifth leaves, so the Files head glides
/// and never jumps.
#[test]
fn a_new_chat_in_a_long_list_comes_in_and_the_files_head_glides() {
	for width in WIDTHS {
		let (mut cx, window, frame) = open_space(width);
		let before = heights(&mut cx, window, "room:sidebar:");
		let now = clock::now_ms();
		change_chats(&mut cx, &frame, |chats| chats.push(chat("chat_new", PROB, now)));
		let coming = film(&mut cx, window, &format!("chat-comes-{width}"), "room:sidebar:", reg("sidebar:head"), 150);
		glides("the Files head under a new chat", &unders(&coming));
		none_pops("a new chat", &before, &coming);
		assert!(coming.last().is_some_and(|frame| frame.rows.get("room:sidebar:spc_prob:chat-chat_new").is_some_and(|height| *height > 30.)), "the new chat did not come whole");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a chat came");
	}
}

/// Find narrows the chats, files and group heads, and clearing it brings them back, each by fading
/// in its place; a Find that finds no chat fades its words in, and none of it moves the Files head
/// in a jump.
#[test]
fn find_narrows_and_widens_the_lists_with_nothing_popping_and_says_none_found_by_fading_in() {
	let (mut cx, window, _) = open_space(1440.);
	let head = reg("sidebar:head");
	let mut places: Vec<f32> = Vec::new();
	let mut step = |cx: &mut HeadlessAppContext, what: &str, name: &str| {
		let before = heights(cx, window, "room:sidebar:");
		let shots = film(cx, window, name, "room:sidebar:", head.clone(), 150);
		none_pops(what, &before, &shots);
		places.extend(unders(&shots));
		settle(cx, window);
		assert_eq!(frames_asked_at_rest(cx, window), 0, "{what}: the list asks for frames at rest");
	};
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	step(&mut cx, "Find narrowing", "find-narrow");
	click(&mut cx, window, ctl("sidebar", "find-clear"));
	step(&mut cx, "Find cleared", "find-clear");
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("zzzz", cx)).unwrap();
	step(&mut cx, "Find finding no chat", "find-none");
	let none = heights(&mut cx, window, "room:sidebar:");
	assert!(none.get("room:sidebar:spc_prob:no-chats").is_some_and(|height| *height > 20.), "no words say that no chat matches: {none:?}");
	assert!(none.get("room:sidebar:spc_prob:no-files").is_some_and(|height| *height > 20.), "no words say that no file matches: {none:?}");
	glides("the Files head through Find", &places);
}

/// A row that stays when Find narrows the lists or clears it moves by the net change only, one way
/// and never back, as the rows that go fade first and then their rooms shut as the rooms of the
/// rows that come open.
#[test]
fn a_sidebar_row_that_stays_through_find_never_reverses() {
	let (mut cx, window, _) = open_space(1440.);
	let mut breaches = Vec::new();
	let mut watch = |cx: &mut HeadlessAppContext, what: &str| {
		let mut frames: Vec<BTreeMap<String, (f32, f32)>> = Vec::new();
		for at in 0..150 {
			let drew = if at == 0 {
				step_frame(cx, window);
				true
			} else {
				step_asked(cx, window)
			};
			match (drew, frames.last().cloned()) {
				(false, Some(last)) => frames.push(last),
				_ => frames.push(drawn(cx, window, "room:sidebar:").into_iter().map(|(name, at)| (name, (f32::from(at.top()), f32::from(at.size.height)))).collect()),
			}
		}
		let tallest: BTreeMap<&String, f32> = frames.iter().flatten().fold(BTreeMap::new(), |mut tallest, (name, (_, height))| {
			let most = tallest.entry(name).or_insert(0.);
			*most = most.max(*height);
			tallest
		});
		for (name, most) in tallest.into_iter().filter(|(_, most)| *most > 20.) {
			let series: Vec<Option<(f32, bool)>> = frames.iter().map(|rows| rows.get(name).filter(|(_, height)| *height >= most - 0.6).map(|(top, _)| (*top, true))).collect();
			for run in walks(name, &series).iter().filter(|run| run.back() > MOST_BACK) {
				breaches.push(format!("{what}, frame {}: {} went {:.0} points one way and back; steps {:?}", run.start, run.id, run.back(), run.steps.iter().map(|step| step.round()).collect::<Vec<_>>()));
			}
		}
		settle(cx, window);
	};
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	watch(&mut cx, "Find narrowing");
	click(&mut cx, window, ctl("sidebar", "find-clear"));
	watch(&mut cx, "Find cleared");
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("cmd-a", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.input("Trees", cx)).unwrap();
	watch(&mut cx, "Find changed to other words");
	assert!(breaches.is_empty(), "{} reversals:\n{}", breaches.len(), breaches.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

/// The lit fill follows its row where the row glides, within a point, when a group above the open
/// file folds shut.
#[test]
fn the_lit_fill_follows_a_row_that_glides_without_trailing() {
	let (mut cx, window, _) = open_space(1440.);
	let (first, _) = first_two_groups(&mut cx, window);
	click(&mut cx, window, ctl("sidebar", "file-f_a1"));
	settle(&mut cx, window);
	let row = "room:sidebar:spc_prob:file-f_a1";
	let place = |cx: &mut HeadlessAppContext| bounds_of(cx, window, &format!("lit:sidebar-files:{PROB}")).zip(bounds_of(cx, window, row)).map(|(lit, row)| (f32::from(lit.top()), f32::from(row.top())));
	let (lit, at_rest) = place(&mut cx).expect("the open file has no lit fill beside its row");
	assert!((lit - at_rest).abs() < 1., "the fill does not sit on its row at rest: {lit} against {at_rest}");
	click(&mut cx, window, ctl("sidebar", first.trim_start_matches("ctl:sidebar:")));
	let mut trailing = 0_f32;
	let mut moved = (at_rest, at_rest);
	for at in 0..150 {
		let drew = if at == 0 {
			step_frame(&mut cx, window);
			true
		} else {
			step_asked(&mut cx, window)
		};
		if drew {
			snap(&mut cx, window, "file-fill", at);
		}
		if let (true, Some((lit, row))) = (drew, place(&mut cx)) {
			trailing = trailing.max((lit - row).abs());
			moved = (moved.0.min(row), moved.1.max(row));
		}
	}
	assert!(moved.1 - moved.0 > 20., "the open file's row did not glide: {moved:?}");
	assert!(trailing < 2.5, "the fill trailed its row by {trailing:.1} points");
}

/// "Show all N" crosses its words only for a count that changes in its own space: a switch to
/// another space shows that space's count, never the last one's fading out over it. Each space's
/// crossing is keyed by the space (its slide clip is named with it), so the new space's toggle
/// starts settled on its own count, and the spaces' counts differ so a shared one would cross.
#[test]
fn a_space_switch_shows_the_new_spaces_count_with_no_old_one_crossing_over_it() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(900.)),
		move |_| {
			let mut snap = one_window_snapshot(now, 0, false, false);
			if let Read::Ready(chats) = &mut snap.lessons {
				chats.extend((0..8).map(|n| chat(&format!("chat_os{n}"), super::screens_one_window::OS, now - n * DAY_MS)));
			}
			snap
		},
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	let clip = |space: &str| format!("reg:clip:sidebar:all-sessions-words-{space}-slide");
	assert_eq!(count_named(&mut cx, window, "txt:sidebar:all-sessions"), 1, "the first space does not show its count");
	assert_eq!(count_named(&mut cx, window, &clip(PROB)), 1, "the first space's crossing is not keyed by the space");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: super::screens_one_window::OS.into(), page: SpacePage::Progress }, cx)));
	for at in 0..60 {
		step_frame(&mut cx, window);
		let live = count_named(&mut cx, window, "txt:sidebar:all-sessions");
		assert!(live <= 1, "frame {at}: the new space's count was drawn {live} times, an old one crossing over it");
		assert_eq!(count_named(&mut cx, window, &clip(super::screens_one_window::OS)), 1, "frame {at}: the new space's toggle does not cross in a clip of its own");
		assert_eq!(count_named(&mut cx, window, "reg:clip:sidebar:all-sessions-words-slide"), 0, "frame {at}: a crossing shared between spaces is drawn");
		let names: Vec<String> = cx
			.update_window(window, |_, window, _| window.elements().iter().filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("txt:sidebar") && name.ends_with(":all-sessions") => Some(name.to_string()),
				_ => None,
			}).collect())
			.unwrap();
		let mut unique = names.clone();
		unique.sort();
		unique.dedup();
		assert_eq!(unique.len(), names.len(), "frame {at}: two parts share a name: {names:?}");
	}
}

/// A root file that is removed takes the 8 points the first group's head stood under it away with
/// its room, so the head glides up as one.
#[test]
fn the_first_group_head_glides_when_the_files_above_it_leave() {
	let (mut cx, window, frame) = open_space(1440.);
	let (first, _) = first_two_groups(&mut cx, window);
	let before = heights(&mut cx, window, "room:sidebar:");
	change_files(&mut cx, &frame, |files| files.retain(|file| file.id.as_ref() != "f_r1"));
	let leaving = film(&mut cx, window, "root-leaves", "room:sidebar:", ElementId::Name(first.into()), 150);
	travelled("the root file leaving", &leaving);
	none_pops("the root file leaving", &before, &leaving);
}

/// A space that loses every one of its files, with Find not open, lets its rows leave as any rows
/// do: each fades where it stands, the list closes up over many frames, and nothing pops. The
/// window draws only the frames it asks for, and none once the list is empty.
#[test]
fn a_space_that_loses_all_its_files_lets_them_leave_as_rows_and_pops_nothing() {
	const FILE: &str = "room:sidebar:spc_prob:file-f_r1";
	let (mut cx, window, frame) = open_space(1440.);
	let head = reg("sidebar:head");
	let before = heights(&mut cx, window, "room:sidebar:");
	assert!(before.contains_key(FILE), "the sample space does not hold {FILE}: {before:?}");
	change_files(&mut cx, &frame, Vec::clear);
	let leaving = film_watching(&mut cx, window, ("files-empty", FILE), "room:sidebar:", head, 150);
	let stood = leaving.iter().take_while(|shot| shot.rows.get(FILE).is_some_and(|height| *height > 30.)).count();
	assert!(stood >= 8, "the file did not stay whole while it faded: {stood} frames");
	assert!(leaving.last().is_some_and(|shot| !shot.rows.contains_key(FILE)), "the file is still drawn once it has left");
	none_pops("every file leaving", &before, &leaving);
	let fading: Vec<f32> = leaving.iter().take_while(|shot| shot.rows.get(FILE).is_some_and(|height| *height > 0.98 * before[FILE])).map(|shot| shot.ink).collect();
	seen_fading("every file leaving", FILE, &fading);
	let listed = |rows: &BTreeMap<String, f32>| rows.iter().filter(|(name, _)| name.contains(":file-") || name.contains(":group-")).map(|(_, height)| *height).sum::<f32>();
	let sums: Vec<f32> = std::iter::once(listed(&before)).chain(leaving.iter().map(|shot| listed(&shot.rows))).collect();
	glides("the files list closing", &sums);
	assert!(sums[0] > 100. && sums[sums.len() - 1] < 1., "the files list did not close: {sums:.1?}");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the window asks for frames at rest once every file has left");
}

mod fixes;
