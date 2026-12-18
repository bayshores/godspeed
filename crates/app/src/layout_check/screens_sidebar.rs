//! The space's sidebar on a space's page and beside a chat, open and closed, from the smallest
//! window to a very wide one: every layout rule, every key in reach, nothing asking for frames at
//! rest, and a picture of each. And a window dragged across the width where the sidebar fits
//! beside the page: the sidebar and the page travel there.

use std::time::Duration;

use gpui_kit::{AnyWindowHandle, HeadlessAppContext, px, size};
use gs_base::clock;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{load_arrival, play_for};
use super::reach::region_bounds;
use super::screens_one_window::{PROB, one_window_snapshot};
use super::space_page_motion::next_frame;
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, resize, settle, sidebar_shown, tab_order};
use crate::headless;
use crate::kit::space_page::PAGE;
use crate::kit::ctl;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};

#[test]
fn the_sidebar_keeps_the_rules_open_and_closed_at_every_width() {
	let now = clock::now_ms();
	for width in [720., 950., 1100., 1340., 1440., 1728.] {
		for in_chat in [false, true] {
			let place = if in_chat { Place::SavedLesson(CHAT_ID.into()) } else { Place::Space { id: PROB.into(), page: SpacePage::Progress } };
			let (mut cx, window, frame) = open_in(size(px(width), px(900.)), move |_| one_window_snapshot(now, 0, false, false), place);
			if in_chat {
				load_arrival(&mut cx, &frame);
				play_for(&mut cx, window, 400);
				cx.background_executor.advance_clock(Duration::from_secs(2));
				cx.run_until_parked();
			}
			settle(&mut cx, window);
			// As the window opens it, then turned once by its key: both states are checked.
			let mut seen = Vec::new();
			for _ in 0..2 {
				let open = sidebar_shown(&mut cx, window);
				seen.push(open);
				let what = format!("sidebar-{}-{width}-{}", if in_chat { "chat" } else { "space" }, if open { "open" } else { "closed" });
				let mut breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
				headless::save_picture(&mut cx, window, &what);
				breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
				assert!(breaches.is_empty(), "{what}:\n{}", breaches.join("\n"));
				// The walk with the keys leaves a ring gliding: it rests before the frames are counted.
				cx.background_executor.advance_clock(Duration::from_secs(4));
				cx.run_until_parked();
				settle(&mut cx, window);
				assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{what} asked for frames at rest");
				click_and_settle(&mut cx, window, ctl("head", "sidebar"));
			}
			assert_ne!(seen[0], seen[1], "the bar's key did not turn the sidebar at {width}, in a chat: {in_chat}");
		}
	}
}

/// The sidebar's right edge, 0 while it is not drawn, and the left edge of the page's large words.
fn edges(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (f32, f32) {
	cx.update_window(window, |_, window, _| {
		let sidebar = region_bounds(window, "reg:sidebar").map_or(0., |sidebar| f32::from(sidebar.right()).max(0.));
		let words = region_bounds(window, &format!("reg:{PAGE}:words")).expect("the space's page draws its large words");
		(sidebar, f32::from(words.left()))
	})
	.unwrap()
}

/// The frames after the window took the width `to`, then its rest.
fn film_resize(cx: &mut HeadlessAppContext, window: AnyWindowHandle, to: f32) -> (Vec<(f32, f32)>, (f32, f32)) {
	resize(cx, window, size(px(to), px(900.)));
	let mut frames = Vec::new();
	for _ in 0..20 {
		next_frame(cx, window);
		frames.push(edges(cx, window));
	}
	settle(cx, window);
	(frames, edges(cx, window))
}

/// How many of `frames` lie between `from` and `to`, and whether they go one way.
fn travel(frames: &[f32], from: f32, to: f32) -> (usize, bool) {
	let (low, high) = (from.min(to), from.max(to));
	let between = frames.iter().filter(|at| **at > low + 1. && **at < high - 1.).count();
	let one_way = frames.windows(2).all(|pair| if to > from { pair[1] >= pair[0] - 0.5 } else { pair[1] <= pair[0] + 0.5 });
	(between, one_way)
}

/// A window dragged narrower than the sidebar and the page fit side by side, and back: the sidebar
/// slides out and in, and the page takes and gives its room, through the frames, each one way.
#[test]
fn across_the_width_where_it_fits_the_sidebar_and_the_page_travel() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1100.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let beside = edges(&mut cx, window);
	assert!(beside.0 > 250., "the sidebar does not stand beside the page at 1100: {beside:?}");
	for (to, what) in [(1000., "leaving"), (1100., "coming back")] {
		let from = edges(&mut cx, window);
		let (frames, rest) = film_resize(&mut cx, window, to);
		let (sidebar, words): (Vec<f32>, Vec<f32>) = frames.into_iter().unzip();
		let (sidebar_between, sidebar_one_way) = travel(&sidebar, from.0, rest.0);
		assert!((from.0 - rest.0).abs() > 250. && sidebar_between >= 3 && sidebar_one_way, "{what}, the sidebar jumped from {} to {}: {sidebar:?}", from.0, rest.0);
		// The words' first frame follows the window's edge; the rest of their way is the page's.
		let (words_between, words_one_way) = travel(&words, words[0], rest.1);
		assert!(words_between >= 3 && words_one_way, "{what}, the page jumped from {} to {}: {words:?}", from.1, rest.1);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{what}, the window asks for frames at rest");
	}
	assert_eq!(edges(&mut cx, window), beside, "the sidebar and the page did not come back to where they stood");
}

/// The rows of the picture's column at `x` (points) whose pixel differs from `rest`'s.
fn lit_rows(picture: &crate::headless::Picture, rest: &crate::headless::Picture, x: f32) -> Vec<f32> {
	let column = (x * picture.scale).round() as u32;
	(0..picture.image.height())
		.filter(|&y| picture.image.get_pixel(column, y) != rest.image.get_pixel(column, y))
		.map(|y| y as f32 / picture.scale)
		.collect()
}

/// The panel's edge lights under the pointer along its straight part only, never past the rounded
/// corners, and goes dark when the pointer leaves the window, which sends no last move.
#[test]
fn the_sidebars_edge_lights_inside_its_corners_and_goes_dark_when_the_pointer_leaves() {
	use gpui_kit::{Modifiers, MouseExitEvent, PlatformInput, point};

	use super::hover_contrast::hover_at;
	use crate::look::ActiveLook as _;

	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1100.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window), "the sidebar is open at 1100");
	let (panel, radius) = cx
		.update_window(window, |_, window, cx| (region_bounds(window, "reg:sidebar").expect("the sidebar is drawn"), f32::from(cx.look().tokens.glass.panel.radius)))
		.unwrap();
	let rest = crate::headless::picture(&mut cx, window, "sidebar-edge-rest");
	let edge_x = f32::from(panel.right());
	hover_at(&mut cx, window, point(px(edge_x), panel.center().y));
	let lit = crate::headless::picture(&mut cx, window, "sidebar-edge-hovered");
	let rows: Vec<f32> = [edge_x - 1., edge_x].into_iter().flat_map(|x| lit_rows(&lit, &rest, x)).collect();
	assert!(!rows.is_empty(), "the edge does not light under the pointer");
	let (top, bottom) = (rows.iter().copied().fold(f32::MAX, f32::min), rows.iter().copied().fold(0., f32::max));
	let (straight_top, straight_bottom) = (f32::from(panel.top()) + radius, f32::from(panel.bottom()) - radius);
	assert!(top >= straight_top - 1. && bottom <= straight_bottom + 1., "the lit edge runs {top}..{bottom}, past the panel's straight part {straight_top}..{straight_bottom}");

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseExited(MouseExitEvent { position: point(px(-40.), panel.center().y), pressed_button: None, modifiers: Modifiers::default() }), cx);
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_secs(2));
	settle(&mut cx, window);
	let left = crate::headless::picture(&mut cx, window, "sidebar-edge-left");
	let still: Vec<f32> = [edge_x - 1., edge_x].into_iter().flat_map(|x| lit_rows(&left, &rest, x)).collect();
	assert!(still.is_empty(), "the edge stays lit after the pointer left the window ({} pixels)", still.len());
}

/// Dragging external files over the sidebar shows Quiet's drop overlay and submitting clears it
/// without breaking layout or leaving idle redraws.
#[test]
fn the_sidebar_accepts_dropped_files_and_shows_overlay_only_while_dragging() {
	use std::path::PathBuf;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{ElementId, ExternalPaths, FileDropEvent, PlatformInput};

	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1100.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window), "the sidebar is open at 1100");

	let drop_label = ElementId::Name("txt:sidebar:files-drop".into());
	let (panel, files_head, drop_bounds, rest_has_overlay) = cx
		.update_window(window, |_, window, _| {
			(
				region_bounds(window, "reg:sidebar").expect("the sidebar is drawn"),
				region_bounds(window, "reg:sidebar:head").expect("the Files header is drawn"),
				region_bounds(window, "reg:sidebar:drop").expect("the sidebar drop zone is drawn"),
				window.try_find(drop_label.clone()).is_some(),
			)
		})
		.unwrap();
	assert!(!rest_has_overlay, "drop overlay should not mount at rest");
	assert!(
		(f32::from(drop_bounds.top()) - f32::from(files_head.top())).abs() < 2.,
		"drop zone should start at the Files section (drop top {}, files head top {})",
		f32::from(drop_bounds.top()),
		f32::from(files_head.top())
	);
	assert!(
		f32::from(drop_bounds.top()) > f32::from(panel.top()) + 80.,
		"drop zone should not cover Find, Space overview, or Chats"
	);
	assert!(
		f32::from(panel.bottom()) - f32::from(drop_bounds.bottom()) < 30.,
		"drop zone should span all the way down to the bottom of the sidebar"
	);

	let center = drop_bounds.center();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(
			PlatformInput::FileDrop(FileDropEvent::Entered { position: center, paths: ExternalPaths(vec![PathBuf::from("/nowhere/notes.pdf")].into()) }),
			cx,
		);
	})
	.unwrap();
	settle(&mut cx, window);
	let hover_has_overlay = cx.update_window(window, |_, window, _| window.try_find(drop_label.clone()).is_some()).unwrap();
	assert!(hover_has_overlay, "drop overlay should appear while dragging files over the sidebar");

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position: center }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	let after_has_overlay = cx.update_window(window, |_, window, _| window.try_find(drop_label).is_some()).unwrap();
	assert!(!after_has_overlay, "drop overlay should clear after drop");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "sidebar asked for frames at rest after drop");
}

/// Clicking a sidebar folder glides its file list smoothly shut and back open (zero frames at rest),
/// and snaps immediately under Reduce Motion.
#[test]
fn a_folder_glides_smoothly_closed_and_open_and_snaps_under_reduce_motion() {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::ElementId;

	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window), "the sidebar is open at 1440");

	let group_btn = ctl("sidebar", "group-lecture");
	let glide_id = ElementId::Name(format!("glide:sidebar-folder:{PROB}:lecture").into());
	let height = |cx: &mut HeadlessAppContext| -> f32 {
		cx.update_window(window, |_, window, _| f32::from(window.find(glide_id.clone()).bounds().size.height)).unwrap()
	};

	let open_h = height(&mut cx);
	assert!(open_h > 80., "expanded Lecture folder should hold its two files, got {open_h}");

	// Close the folder: height glides monotonically down to 0 across multiple frames.
	cx.update_window(window, |_, window, cx| window.click(group_btn.clone(), cx)).unwrap();
	let mut closing = Vec::new();
	for _ in 0..20 {
		next_frame(&mut cx, window);
		closing.push(height(&mut cx));
	}
	settle(&mut cx, window);
	let closed_h = height(&mut cx);
	let (close_between, close_one_way) = travel(&closing, open_h, closed_h);
	assert!(closed_h <= 0.5, "collapsed folder must reach 0 px, got {closed_h}");
	assert!(close_between >= 3 && close_one_way, "closing folder did not glide smoothly from {open_h} to {closed_h}: {closing:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "collapsed folder asked for frames at rest");
	assert!(check_frame_rules(&mut cx, window, Width::Wide).is_empty(), "collapsed folder broke a layout rule");

	// Re-open the folder: height glides monotonically back up to its full height.
	cx.update_window(window, |_, window, cx| window.click(group_btn.clone(), cx)).unwrap();
	let mut opening = Vec::new();
	for _ in 0..20 {
		next_frame(&mut cx, window);
		opening.push(height(&mut cx));
	}
	settle(&mut cx, window);
	let reopened_h = height(&mut cx);
	let (open_between, open_one_way) = travel(&opening, closed_h, reopened_h);
	assert!((reopened_h - open_h).abs() <= 1., "reopened folder height {reopened_h} did not match {open_h}");
	assert!(open_between >= 3 && open_one_way, "opening folder did not glide smoothly from {closed_h} to {reopened_h}: {opening:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reopened folder asked for frames at rest");
	assert!(check_frame_rules(&mut cx, window, Width::Wide).is_empty(), "reopened folder broke a layout rule");

	// Under Reduce Motion, closing and opening settle immediately with no intermediate glide.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, window, cx| window.click(group_btn.clone(), cx)).unwrap();
	next_frame(&mut cx, window);
	assert!(height(&mut cx) <= 0.5, "under reduce motion, folder must close immediately");
	cx.update_window(window, |_, window, cx| window.click(group_btn, cx)).unwrap();
	next_frame(&mut cx, window);
	next_frame(&mut cx, window);
	assert!((height(&mut cx) - open_h).abs() <= 1., "under reduce motion, folder must reopen immediately");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced-motion folder toggle asked for frames at rest");
}
