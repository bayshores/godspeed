//! The sidebar's rows come and go in their places: a group of files folds shut and open, a chat row
//! that leaves the list fades where it stands and then its room closes, and the rows below glide.
//! None jumps or vanishes in a frame, and nothing asks for frames at rest.

use std::collections::BTreeMap;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, px, size};
use gs_base::clock;

use super::screens_one_window::{PROB, file_json, one_window_snapshot};
use super::{frames_asked_at_rest, open_in, settle, show_sidebar, step_frame};
use crate::kit::ctl;
use crate::frame::Frame;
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
	let image = cx.capture_screenshot(window).unwrap();
	let scale = image.width() as f32 / cx.update_window(window, |_, window, _| f32::from(window.viewport_size().width)).unwrap().max(1.);
	let (x, y, w, h) = ((0. * scale) as u32, (from * scale) as u32, (330. * scale) as u32, (420. * scale) as u32);
	std::fs::create_dir_all(&dir).unwrap();
	image::imageops::crop_imm(&image, x, y, w.min(image.width()), h.min(image.height() - y)).to_image().save(dir.join(format!("{film}-{frame:03}.png"))).unwrap();
}

/// One frame of a film of the rows boxed by `Room` whose names start with `prefix` (a row's height
/// in its box), the top of the part under them, and the words of `label`.
struct Shot {
	rows: BTreeMap<String, f32>,
	under: f32,
}

fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, prefix: &str, under: ElementId, frames: usize) -> Vec<Shot> {
	let mut film = Vec::new();
	for at in 0..frames {
		step_frame(cx, window);
		snap(cx, window, name, at);
		let rows = drawn(cx, window, prefix).into_iter().map(|(name, at)| (name, f32::from(at.size.height))).collect();
		film.push(Shot { rows, under: top(cx, window, under.clone()) });
	}
	film
}

/// That what is under the rows moved from `from` to `to` one way, none of its frames more than a
/// tenth of the way (and a hair), and over more than ten frames.
fn travelled(what: &str, film: &[Shot]) {
	let unders: Vec<f32> = film.iter().map(|frame| frame.under).collect();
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
	assert!(kept >= 20, "the rows did not stay while they faded: {kept} frames: {:?}", shutting.iter().map(|frame| frame.rows.len()).collect::<Vec<_>>());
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
	let mut shutting = Vec::new();
	for at in 0..150 {
		step_frame(&mut cx, window);
		snap(&mut cx, window, &format!("chat-leaves-{width}"), at);
		shutting.push(Shot { rows: heights(&mut cx, window, "room:sidebar:"), under: top(&mut cx, window, toggle.clone()) });
	}
	let left = before.keys().find(|name| !shutting.last().unwrap().rows.contains_key(*name) && name.contains(":chat-")).expect("no chat row left").clone();
	let stood = shutting.iter().take_while(|frame| frame.rows.get(&left).is_some_and(|height| *height > 30.)).count();
	assert!(stood >= 20, "{left} did not stay whole while it faded: {stood} frames: {:?}", shutting.iter().map(|frame| frame.rows.get(&left).copied()).collect::<Vec<_>>());
	assert!(shutting.iter().take(stood.min(20)).all(|frame| (frame.under - shutting[0].under).abs() < 0.5), "the rows below moved while the chat still faded");
	travelled("a chat leaving", &shutting);
	none_pops("a chat leaving", &before, &shutting);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest");
}

/// "Show all N" and "Show fewer" swap their words with the old and the new drawn together, so no
/// frame is empty.
#[test]
fn show_all_changes_its_words_with_none_empty_for_a_frame() {
	let (mut cx, window, _) = open_space(1440.);
	let toggle = ctl("sidebar", "all-sessions");
	let words = |cx: &mut HeadlessAppContext| drawn(cx, window, "txt:sidebar").keys().filter(|name| name.ends_with(":all-sessions")).count();
	assert_eq!(words(&mut cx), 1, "the toggle's words are not drawn once");
	click(&mut cx, window, toggle);
	let mut crossed = false;
	for _ in 0..60 {
		step_frame(&mut cx, window);
		let drawn_words = words(&mut cx);
		assert!(drawn_words >= 1, "the toggle's words were empty for a frame");
		crossed |= drawn_words > 1;
	}
	assert!(crossed, "the old words and the new were never drawn together");
	settle(&mut cx, window);
	assert_eq!(words(&mut cx), 1, "the old words are still drawn once the change is over");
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
	for _ in 0..3 {
		step_frame(&mut cx, window);
	}
	assert_eq!(heights(&mut cx, window, "room:sidebar:").len(), before.len(), "the group's files were gone 25 ms after it shut, with no fade");
	for _ in 0..17 {
		step_frame(&mut cx, window);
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
	let adding = film(&mut cx, window, &format!("file-added-{width}"), "room:sidebar:", second.clone(), 150);
	assert!(adding.last().is_some_and(|frame| frame.rows.get(ADDED).is_some_and(|height| *height > 30.)), "the added file did not come whole: {:?}", adding.last().map(|frame| frame.rows.get(ADDED)));
	travelled("a file added", &adding);
	none_pops("a file added", &before, &adding);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a file came");

	let added = heights(&mut cx, window, "room:sidebar:");
	change_files(&mut cx, &frame, |files| files.retain(|file| file.id.as_ref() != "f_l2"));
	let removing = film(&mut cx, window, &format!("file-removed-{width}"), "room:sidebar:", second, 150);
	let stood = removing.iter().take_while(|frame| frame.rows.get(GONE).is_some_and(|height| *height > 30.)).count();
	assert!(stood >= 20, "the removed file did not stay whole while it faded: {stood} frames: {:?}", removing.iter().map(|frame| frame.rows.get(GONE).copied()).collect::<Vec<_>>());
	assert!(removing.iter().take(stood.min(20)).all(|frame| (frame.under - removing[0].under).abs() < 0.5), "the group under it moved while the file still faded");
	assert!(removing.last().is_some_and(|frame| !frame.rows.contains_key(GONE)), "the removed file is still drawn once it has left");
	travelled("a file removed", &removing);
	none_pops("a file removed", &added, &removing);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the list asks for frames at rest after a file left");
}
