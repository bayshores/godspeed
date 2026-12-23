//! The space page's two motions, frame by frame in the drawn window: the change between the parts
//! side by side and one over the other travels and the parts never cross on the way, and a tab
//! switch slides the large words with no frame left without them. Under Reduce Motion the change of
//! layout is at once and the words do not travel. With a file open beside the page, the words, the
//! panel and the file's pane never overlap at any width; on a page under 992 points wide the open
//! file covers the page whole, holds the keys while it does, and travels in, out and across 992.

use std::time::Duration;

use gpui_kit::Focusable as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;

use super::progress_views::{FULL, ON_A_PATH, SPARSE, progress_full, two_full, two_full_one_card};
use super::reach::{region_bounds, sized_up};
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, open_in, open_whole_in, reach_tab, settle, tab_to};
use crate::headless;
use crate::kit::{ctl, popup, reg, teacher_sheet};
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;

/// One frame's step, short enough to see a 0.25 s move in several frames.
pub(super) const FRAME: Duration = Duration::from_millis(30);

/// Draws the frame one step later.
pub(super) fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(FRAME);
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// Where `id` is drawn, its page's size up and all.
fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> Bounds<Pixels> {
	let id = id.into();
	cx.update_window(window, |_, window, _| sized_up(window, &id).unwrap_or_else(|| window.find(id).bounds())).unwrap()
}

fn resize(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	let scale = cx
		.update_window(window, |_, window, _| {
			window.resize(size(px(width), px(HEIGHT)));
			window.scale_factor()
		})
		.unwrap();
	cx.simulate_window_scale_factor_change(window, scale);
}

/// The large words and the panel share no point: the space between them is more than a hair.
fn apart(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
	let across = f32::from(a.right().min(b.right())) - f32::from(a.left().max(b.left()));
	let down = f32::from(a.bottom().min(b.bottom())) - f32::from(a.top().max(b.top()));
	across <= 1. || down <= 1.
}

#[test]
fn the_page_travels_between_its_two_layouts_and_its_parts_never_cross() {
	for reduce in [false, true] {
		let (mut cx, window, _) = open_whole_in(size(px(1400.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduce));
		settle(&mut cx, window);
		for width in [1000., 1400.] {
			resize(&mut cx, window, width);
			let mut seen = Vec::new();
			for _ in 0..12 {
				next_frame(&mut cx, window);
				let (words, panel) = (bounds(&mut cx, window, reg("progress:words")), bounds(&mut cx, window, reg("progress:panel")));
				assert!(apart(words, panel), "at {width} (reduce {reduce}) the words {words:?} crossed the panel {panel:?} on the way");
				assert!(words.left() >= px(-1.) && panel.right() <= px(width + 1.), "at {width} (reduce {reduce}) a part left the window: {words:?} {panel:?}");
				seen.push(panel.origin);
			}
			settle(&mut cx, window);
			let rest = bounds(&mut cx, window, reg("progress:panel")).origin;
			if reduce {
				assert!(seen.iter().all(|at| *at == rest), "under Reduce Motion the panel moved on the way to {width}: {seen:?}");
			} else {
				assert!(seen.iter().any(|at| *at != rest), "the panel jumped to its place at {width} instead of traveling");
			}
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the page asked for frames at rest at {width} (reduce {reduce})");
		}
	}
}

#[test]
fn a_tab_switch_slides_the_large_words_and_no_frame_is_without_them() {
	let title = || ElementId::Name("txt:progress:nearest-title".into());
	// The words a switch replaces are drawn under names of their own, so no two parts share one.
	let leaving = |name: &str| name.starts_with("txt:progress-leaving-") && name.ends_with(":nearest-title");
	for reduce in [false, true] {
		let (mut cx, window, frame) = open_whole_in(size(px(1500.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduce));
		settle(&mut cx, window);
		let tab = reach_tab(&mut cx, window, ctl("nav", &format!("space-{SPARSE}")));
		cx.update_window(window, |_, window, cx| window.click(tab, cx)).unwrap();
		// Each frame's large words: the old and the new while they slide, then the new alone.
		let mut lefts = Vec::new();
		for _ in 0..12 {
			next_frame(&mut cx, window);
			let (new, old) = cx
				.update_window(window, |_, window, _| {
					let old = window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if leaving(name))).count();
					(window.find_all(title()).iter().map(|el| el.bounds().left()).collect::<Vec<Pixels>>(), old)
				})
				.unwrap();
			assert!(new.len() <= 1, "two parts of one frame (reduce {reduce}) share the large words' name");
			assert!(!new.is_empty() || old > 0, "a frame of the switch (reduce {reduce}) had no large words");
			lefts.extend(new);
		}
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPARSE.into(), page: SpacePage::Progress });
		let rest = bounds(&mut cx, window, title()).left();
		if reduce {
			assert!(lefts.iter().all(|left| *left == rest), "under Reduce Motion the words traveled: {lefts:?}");
		} else {
			let farthest = lefts.iter().map(|left| f32::from(*left - rest).abs()).fold(0., f32::max);
			assert!(farthest > 4. && farthest <= 24.5, "the new words did not slide in from up to 24 points: {lefts:?}, at rest {rest:?}");
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the switch asked for frames at rest (reduce {reduce})");
	}
}

/// From the narrowest window to the widest, at two heights, a file opens. Where the page fits beside
/// it (a page 992 points wide and wider), the pane stands at the window's right and leaves the words
/// and the panel the room at its left, and none of the three overlaps another or leaves the window;
/// with under 1200 points of room left, the words stand over the panel. On a narrower page the open
/// file covers the page's room whole, inside the window, and no part of the page is drawn under it.
/// Every width passes the layout gate and asks for no frame at rest.
#[test]
fn with_a_file_open_the_words_the_panel_and_the_pane_never_overlap() {
	for width in [720., 900., 991., 992., 1019., 1020., 1100., 1199., 1200., 1440., 1600., 2000., 2200.] {
		for height in [600., 900.] {
			let (mut cx, window, frame) = open_whole_in(size(px(width), px(height)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
			settle(&mut cx, window);
			open_first_file(&mut cx, &frame);
			// The file opens on real frames: from 1200 wide the page travels into one column, and the
			// panel's height glide starts a frame after its new measure, a chain 500 ms jumps cut short.
			for _ in 0..40 {
				next_frame(&mut cx, window);
			}
			settle(&mut cx, window);
			let pane = bounds(&mut cx, window, reg("ow-file:view"));
			let inside = |b: Bounds<Pixels>| b.left() >= px(0.) && b.right() <= px(width + 0.5) && b.top() >= px(0.) && b.bottom() <= px(height + 0.5);
			let at = format!("{width}x{height}: pane {pane:?}");
			assert!(inside(pane), "the pane left the window at {at}");
			let drawn = |cx: &mut HeadlessAppContext, part: &str| cx.update_window(window, |_, window, _| window.try_find(reg(part)).is_some_and(|found| found.visible())).unwrap();
			// The page's room is the window's whole width.
			let page_w = px(width);
			if page_w < px(992.) {
				let (words, panel) = (drawn(&mut cx, "progress:words"), drawn(&mut cx, "progress:panel"));
				assert!(!words && !panel, "a part of the page is drawn under the open file at {at}: words {words}, panel {panel}");
				let cover = cx.update_window(window, |_, window, _| region_bounds(window, "reg:progress:file-pane")).unwrap().expect("the open file covers the page");
				assert!(inside(cover) && cover.size.width >= page_w - px(50.5), "the open file {cover:?} does not take the page's room at {at}");
			} else {
				let (words, panel) = (bounds(&mut cx, window, reg("progress:words")), bounds(&mut cx, window, reg("progress:panel")));
				assert!(apart(words, panel) && apart(words, pane) && apart(panel, pane), "two parts overlap at {at}: words {words:?}, panel {panel:?}");
				assert!(words.left() >= px(0.) && panel.left() >= px(0.), "a part left the window at {at}");
			}
			let class = Width::of(page_w);
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "with a file open at {at} the page breaks the rules: {breaches:#?}");
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "with a file open at {at} the page asks for frames at rest");
		}
	}
}

fn open_first_file(cx: &mut HeadlessAppContext, frame: &gpui_kit::Entity<crate::frame::Frame>) {
	let file = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone())));
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(FULL.into(), file.expect("the full space has files"), 1, false, cx)));
}

/// A file opened by a link while the pane of the last one still leaves, as from a step in Follow's
/// slip, stays open.
#[test]
fn a_file_opened_while_the_last_ones_pane_leaves_stays_open() {
	let (mut cx, window, frame) = open_whole_in(size(px(1440.), px(900.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("ow-right", "file-close"), cx)).unwrap();
	next_frame(&mut cx, window);
	next_frame(&mut cx, window);
	assert!(pane_left(&mut cx, window).is_some(), "the pane left at once");
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	let is_open = cx.update(|cx| frame.read(cx).view_state().open_right_file(FULL).is_some());
	assert!(is_open, "the file closed with the pane that was leaving");
	assert!(pane_left(&mut cx, window).is_some(), "the file is open and not drawn");
}

/// Where the open file's pane stands from the window's left, while it is drawn.
fn pane_left(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<f32> {
	cx.update_window(window, |_, window, _| region_bounds(window, "reg:progress:file-pane").map(|pane| f32::from(pane.left()))).unwrap()
}

/// The path of the innermost focused part that shows, if any. A part laid out but not painted
/// (the page under the open file) has no focus to tell.
fn focused(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Vec<ElementId>> {
	cx.update_window(window, |_, window, _| window.elements().into_iter().filter(|el| el.visible() && el.focused() == Some(true)).max_by_key(|el| el.path().len()).map(|el| el.path().to_vec())).unwrap()
}

/// On a page under 992 points wide the open file covers it. A file opened from the sidebar with the
/// keys comes in from the window's right, traveling, and takes the focus: Tab goes into it and
/// never reaches a key of the page under it. Esc sends it out the same way and gives the focus back
/// to the bar's key, which opened the sidebar the file came from.
#[test]
fn under_992_the_open_file_covers_the_page_and_holds_the_keys() {
	let (mut cx, window, frame) = open_whole_in(size(px(720.), px(900.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let chats = ctl("head", "sidebar");
	tab_to(&mut cx, window, &chats);
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut cx, window);
	let file = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone()))).expect("the full space has files");
	tab_to(&mut cx, window, &ctl("sidebar", &format!("file-{file}")));
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	let mut lefts = Vec::new();
	for _ in 0..20 {
		next_frame(&mut cx, window);
		lefts.extend(pane_left(&mut cx, window));
	}
	settle(&mut cx, window);
	let rest = pane_left(&mut cx, window).expect("the open file is drawn");
	let on_the_way = lefts.iter().filter(|left| **left > rest + 1. && **left < 719.).count();
	assert!(on_the_way >= 3, "the open file did not travel in from the window's right: {lefts:?}, at rest {rest}");

	let in_pane = |path: &[ElementId]| path.iter().any(|part| super::rules::is_region(part, "reg:progress:file-pane"));
	let on_page = |path: &[ElementId]| path.iter().any(|part| *part == reg("progress:words") || *part == reg("progress:panel"));
	cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
	let first = focused(&mut cx, window);
	assert!(first.as_deref().is_some_and(in_pane), "the first Tab did not land in the open file: {first:?}");
	for step in 0..30 {
		cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
		let path = focused(&mut cx, window);
		assert!(path.as_deref().is_some_and(|path| !on_page(path)), "Tab {step} reached a key of the page under the open file, or one that does not show: {path:?}");
	}

	tab_to(&mut cx, window, &ctl("ow-right", "file-close"));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	let mut lefts = Vec::new();
	for _ in 0..20 {
		next_frame(&mut cx, window);
		lefts.extend(pane_left(&mut cx, window));
	}
	settle(&mut cx, window);
	assert!(pane_left(&mut cx, window).is_none(), "Esc left the open file drawn");
	assert!(lefts.iter().filter(|left| **left > rest + 1.).count() >= 3, "the open file did not travel out: {lefts:?}");
	let back = focused(&mut cx, window);
	assert!(back.as_ref().is_some_and(|path| path.contains(&chats)), "closing the file gave the focus to {back:?}, not the sidebar's key");
}

/// With a file open, a page resized across 992 points moves the open file between beside it and over
/// it, traveling through the frames, never in one.
#[test]
fn across_992_the_open_file_travels_between_beside_the_page_and_over_it() {
	let (mut cx, window, frame) = open_whole_in(size(px(1100.), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	let beside = pane_left(&mut cx, window).expect("the open file is drawn beside the page");
	resize(&mut cx, window, 900.);
	let mut lefts = Vec::new();
	for _ in 0..20 {
		next_frame(&mut cx, window);
		lefts.extend(pane_left(&mut cx, window));
	}
	settle(&mut cx, window);
	let over = pane_left(&mut cx, window).expect("the open file is drawn over the page");
	let on_the_way = lefts.iter().filter(|left| **left < beside - 1. && **left > over + 1.).count();
	assert!(beside > over + 100. && on_the_way >= 3, "the open file jumped from {beside} to {over} instead of traveling: {lefts:?}");
}

fn switch_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, space: &str) {
	let tab = reach_tab(cx, window, ctl("nav", &format!("space-{space}")));
	cx.update_window(window, |_, window, cx| window.click(tab, cx)).unwrap();
}

/// The names of the space page's parts drawn more than once in this frame.
fn named_twice(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	cx.update_window(window, |_, window, _| {
		let mut seen = std::collections::HashSet::new();
		window
			.elements()
			.into_iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if ["txt:progress", "cut:progress", "ctl:progress"].iter().any(|page| name.starts_with(page)) => Some(name.to_string()),
				_ => None,
			})
			.filter(|name| !seen.insert(name.clone()))
			.collect()
	})
	.unwrap()
}

/// A second switch while the first still slides leaves three layers of words for a moment; every
/// part of each frame still has a name of its own.
#[test]
fn a_second_switch_mid_slide_still_names_every_part_once() {
	let (mut cx, window, _) = open_whole_in(size(px(1500.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	for (to, frames) in [(SPARSE, 2), (ON_A_PATH, 10)] {
		switch_to(&mut cx, window, to);
		for _ in 0..frames {
			next_frame(&mut cx, window);
			let twice = named_twice(&mut cx, window);
			assert!(twice.is_empty(), "two parts of one frame share a name after the switch to {to}: {twice:?}");
		}
	}
}

/// A tab switch from a space with a file open to one without starts the new page where it rests:
/// the file pane's spring is not carried over, so the page neither travels nor changes layout.
#[test]
fn a_tab_switch_away_from_an_open_file_starts_the_new_page_at_rest() {
	let (mut cx, window, frame) = open_whole_in(size(px(1440.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	switch_to(&mut cx, window, SPARSE);
	next_frame(&mut cx, window);
	let first = bounds(&mut cx, window, reg("progress:panel"));
	settle(&mut cx, window);
	let rest = bounds(&mut cx, window, reg("progress:panel"));
	assert!((first.left() - rest.left()).abs() <= px(0.5) && (first.top() - rest.top()).abs() <= px(0.5), "the new page traveled on the switch: {first:?} on its first frame, {rest:?} at rest");
}

/// The full space beside a space made a moment ago, with no chat, file, lesson or deadline, and
/// no teacher's card in the corner, so both pages rest in the same room.
fn full_and_empty(now: i64) -> Snapshot {
	let mut data = progress_full(now);
	data.progress.insert(SPARSE.into(), Read::Ready(SpaceProgress::default()));
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.open.retain(|deadline| deadline.space_id != SPARSE);
		lists.gaps.clear();
	}
	if let Read::Ready(chats) = &mut data.lessons {
		chats.retain(|chat| chat.space_id.as_deref() != Some(SPARSE));
	}
	data
}

/// On a switch to a space whose panel holds only the Ask box, the lesson tile and the Quick check
/// row fade out with the words instead of vanishing in one frame, and no frame is left without
/// them until they have faded. The panel closes up and centers again in one move: what is under
/// the leaving parts travels one way, never jumping or turning back.
#[test]
fn on_a_tab_switch_the_panels_leaving_parts_fade_out() {
	let (mut cx, window, _) = open_whole_in(size(px(1440.), px(HEIGHT)), |_| full_and_empty(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let attach = || ctl("study", "attach");
	let rest = f32::from(bounds(&mut cx, window, attach()).top());
	switch_to(&mut cx, window, SPARSE);
	next_frame(&mut cx, window);
	let drawn = |cx: &mut HeadlessAppContext, part: &str| {
		cx.update_window(window, |_, window, _| window.elements().iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.contains("progress") && name.ends_with(part)))).unwrap()
	};
	for part in ["lesson-name", "quick-check"] {
		assert!(drawn(&mut cx, part), "the panel's {part} vanished on the switch's first frame");
	}
	// The parts close up as they fade, and the panel centers again on its new height on the same
	// frames: the "+" under them travels one way through the frames, from where it rested.
	let mut tops = vec![rest, f32::from(bounds(&mut cx, window, attach()).top())];
	for _ in 0..20 {
		next_frame(&mut cx, window);
		tops.push(f32::from(bounds(&mut cx, window, attach()).top()));
	}
	settle(&mut cx, window);
	for part in ["lesson-name", "quick-check"] {
		assert!(!drawn(&mut cx, part), "the panel's {part} stayed after the switch");
	}
	let to = f32::from(bounds(&mut cx, window, attach()).top());
	moved_one_way("the parts under the leaving ones", &tops, to);
}

/// `tops`, from where a part rested, then frame by frame, reach `to` through three frames or more,
/// each a step toward it, or back by half a point at most.
fn moved_one_way(what: &str, tops: &[f32], to: f32) {
	let from = tops[0];
	let way = (to - from).signum();
	let between = tops.iter().filter(|top| (**top - from) * way > 1. && (to - **top) * way > 1.).count();
	assert!((to - from).abs() > 1. && between >= 3, "{what} jumped from {from} to {to} instead of traveling: {tops:?}");
	assert!(tops.windows(2).all(|top| (top[1] - top[0]) * way >= -0.5), "{what} turned back on the way: {tops:?}");
}

/// The full space with nothing to go on with: no unfinished lesson, path, deadline or topic to work
/// on next, so its panel has no lesson tile.
fn full_with_no_lesson(now: i64) -> Snapshot {
	let mut data = progress_full(now);
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		progress.lessons.retain(|lesson| !lesson.unfinished);
		progress.path = None;
		progress.work_on_next.clear();
	}
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.open.retain(|deadline| deadline.space_id != FULL);
	}
	data
}

/// `tops` travel one way to `to` with no jump, as `moved_one_way` asks, or hold still where the
/// change leaves the part where it was.
fn one_way_or_still(what: &str, tops: &[f32], to: f32) {
	if (to - tops[0]).abs() <= 1. {
		assert!(tops.iter().all(|top| (top - to).abs() <= 1.), "{what} rests where it was, yet moved on the way: {tops:?}");
	} else {
		moved_one_way(what, tops, to);
	}
}

/// The two full spaces with the teacher's card in the probability space's corner only, and Quick
/// check on the linear algebra space only: a switch changes the page's room and a part under the
/// "+" at once, which pull the "+" opposite ways.
fn card_and_parts_differ(now: i64) -> Snapshot {
	let mut data = two_full_one_card(now);
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		progress.due_reviews = 0;
	}
	data
}

/// Test data for a switch, and what sets it apart.
type SwitchData = (fn(i64) -> Snapshot, &'static str);

/// The panel's top and the "+"'s top through a switch from `from` to `to`, side by side: at rest,
/// frame by frame, and at rest again last. The teacher's card is in `from`'s corner or in `to`'s,
/// never both.
fn film_a_switch((data, parts): SwitchData, (from, to): (&str, &str)) -> (Vec<f32>, Vec<f32>) {
	let what = format!("{parts}, {from} to {to}");
	let (mut cx, window, _) = open_whole_in(size(px(1440.), px(HEIGHT)), move |_| data(clock::now_ms()), Place::Space { id: from.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let card = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| region_bounds(window, "reg:corner-card").is_some()).unwrap();
	let tops = |cx: &mut HeadlessAppContext| (f32::from(bounds(cx, window, reg("progress:panel")).top()), f32::from(bounds(cx, window, ctl("study", "attach")).top()));
	let had_card = card(&mut cx);
	let (mut panel, mut plus) = (Vec::new(), Vec::new());
	for at in 0..27 {
		if at == 1 {
			switch_to(&mut cx, window, to);
		}
		if at == 26 {
			settle(&mut cx, window);
		} else if at > 0 {
			next_frame(&mut cx, window);
		}
		let (panel_top, plus_top) = tops(&mut cx);
		panel.push(panel_top);
		plus.push(plus_top);
	}
	assert_eq!((had_card, card(&mut cx)), (from == FULL, to == FULL), "{what}: the teacher's card is not in the probability space's corner only");
	(panel, plus)
}

/// Side by side, a switch between a space with the teacher's card and one without changes the
/// room the panel centers in while the panel's parts change: the room and the parts are one move,
/// so the panel and the "+" travel one way, never jumping, both ways, whether the parts differ or
/// not.
#[test]
fn a_switch_to_or_from_a_space_with_the_teachers_card_moves_the_panel_one_way() {
	let cases: [SwitchData; 2] = [(two_full_one_card, "the same parts"), (card_and_parts_differ, "other parts")];
	for data in cases {
		for way in [(FULL, SPARSE), (SPARSE, FULL)] {
			let what = format!("{}, {} to {}", data.1, way.0, way.1);
			let (panel, plus) = film_a_switch(data, way);
			one_way_or_still(&format!("{what}: the panel"), &panel[..panel.len() - 1], panel[panel.len() - 1]);
			one_way_or_still(&format!("{what}: the \"+\""), &plus[..plus.len() - 1], plus[plus.len() - 1]);
		}
	}
}

/// A tab switch while a part glides on a resting page carries the part on from where it was drawn:
/// on the switch's first frame no part of the panel jumps.
#[test]
fn a_switch_while_a_part_glides_carries_it_on_from_where_it_was_drawn() {
	let (mut cx, window, frame) = open_whole_in(size(px(1440.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let tops = |cx: &mut HeadlessAppContext| [ctl("study", "attach"), ctl("study", "model")].map(|id| f32::from(bounds(cx, window, id).top()));
	let resting = tops(&mut cx);
	let no_review_due = |data: &mut Snapshot| {
		if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
			progress.due_reviews = 0;
		}
	};
	cx.update(|cx| frame.read(cx).feed().clone().update(cx, |feed, cx| feed.change(no_review_due, cx)));
	next_frame(&mut cx, window);
	let gliding = tops(&mut cx);
	assert!(gliding.iter().zip(resting).any(|(now, was)| (now - was).abs() > 2.), "Quick check is not on its way out, so this check compares nothing: {resting:?} and {gliding:?}");
	switch_to(&mut cx, window, SPARSE);
	next_frame(&mut cx, window);
	let first = tops(&mut cx);
	next_frame(&mut cx, window);
	let second = tops(&mut cx);
	// The switch's clock starts at the press, so its first frame may move a little, but never more
	// than the frame after it, as a jump would.
	for part in 0..2 {
		let (step, next) = ((first[part] - gliding[part]).abs(), (second[part] - first[part]).abs());
		assert!(step <= next + 0.5, "the switch moved the panel's parts at once: {gliding:?}, then {first:?}, then {second:?}");
	}
}

/// What the panel's key named `thing` lacks on this frame: being drawn, its words named `words`, or a
/// name it is called aloud by. Nothing when it is drawn whole. Words are asked as laid out, not
/// painted: a part's closing box clips them while it is thin.
fn lacks(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str, words: &str) -> Option<String> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let ends = |path: &[ElementId], end: &str| matches!(path.last(), Some(ElementId::Name(name)) if name.ends_with(&format!(":{end}")));
		let Some(key) = elements.iter().find(|el| ends(el.path(), thing) && matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("ctl:"))) else { return Some("not drawn".to_owned()) };
		let id = key.path().last().cloned()?;
		let inside: Vec<_> = elements.iter().filter(|el| el.path().contains(&id)).collect();
		let shown = inside.iter().any(|el| ends(el.path(), words));
		let named = inside.iter().find_map(|el| el.label()).is_some_and(|label| !label.is_empty());
		(!shown || !named).then(|| format!("{id:?} drawn with its words {shown}, with a name {named}"))
	})
	.unwrap()
}

/// The "+"'s top from where it rests, frame by frame after `change` to the data, until it rests
/// again, and on each frame what the panel's key `part` (its name, then its words' name) lacks.
/// The first two frames are kept as pictures named after `shot`: on the first, a part that goes still
/// stands whole though its words have left the records; on the second it is under half its height.
fn film_a_change(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>, (part, shot): ((&str, &str), &str), change: impl FnOnce(&mut Snapshot)) -> (Vec<f32>, Vec<Option<String>>, f32) {
	let attach = || ctl("study", "attach");
	let mut tops = vec![f32::from(bounds(cx, window, attach()).top())];
	let mut lacking = vec![None];
	cx.update(|cx| frame.read(cx).feed().clone().update(cx, |feed, cx| feed.change(change, cx)));
	for at in 0..20 {
		next_frame(cx, window);
		tops.push(f32::from(bounds(cx, window, attach()).top()));
		lacking.push(lacks(cx, window, part.0, part.1));
		if at <= 1 {
			headless::save_picture(cx, window, &format!("{shot}-{at}"));
		}
	}
	settle(cx, window);
	(tops, lacking, f32::from(bounds(cx, window, attach()).top()))
}

/// On every frame the "+" is still on its way to `to`, the part that comes or goes is drawn whole.
fn whole_on_the_way(what: &str, tops: &[f32], lacking: &[Option<String>], to: f32) {
	for (at, (top, lack)) in tops.iter().zip(lacking).enumerate().skip(1) {
		if (top - to).abs() > 0.5 {
			assert!(lack.is_none(), "{what}, frame {at}: {}", lack.as_deref().unwrap_or_default());
		}
	}
}

/// With no switch, a part that comes or goes on a resting page moves the panel's other parts one
/// way, never jumping, and is drawn whole, words and name, until it is gone: the lesson tile the
/// teacher makes comes, Quick check goes when its last review is done, then the lesson tile goes
/// when its lesson is done.
#[test]
fn a_part_that_comes_or_goes_on_a_resting_page_moves_the_others_one_way() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_whole_in(size(px(1440.), px(HEIGHT)), move |_| full_with_no_lesson(now), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let has = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(!has(&mut cx, ctl("progress", "lesson")), "the page has a lesson tile before the teacher made a lesson");
	let lesson = progress_full(now).progress.get(FULL).and_then(|read| read.ready()).and_then(|progress| progress.lessons.iter().find(|lesson| lesson.unfinished).cloned()).expect("the full space has a lesson to go on with");
	let tile = ("lesson", "lesson-name");
	let (tops, lacking, to) = film_a_change(&mut cx, window, &frame, (tile, "sp-rest-lesson-comes"), |data| {
		if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
			progress.lessons.insert(0, lesson);
		}
	});
	assert!(has(&mut cx, ctl("progress", "lesson")), "the teacher's new lesson made no lesson tile");
	moved_one_way("the parts under the lesson tile as it came", &tops, to);
	whole_on_the_way("the lesson tile as it came", &tops, &lacking, to);
	let (tops, lacking, to) = film_a_change(&mut cx, window, &frame, (("quick-check", "quick-check-due"), "sp-rest-quick-check-goes"), |data| {
		if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
			progress.due_reviews = 0;
		}
	});
	assert!(!has(&mut cx, ctl("progress", "quick-check")), "Quick check stayed with no review due");
	moved_one_way("the parts above Quick check as it went", &tops, to);
	whole_on_the_way("Quick check as it went", &tops, &lacking, to);
	let (tops, lacking, to) = film_a_change(&mut cx, window, &frame, (tile, "sp-rest-lesson-goes"), |data| {
		if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
			progress.lessons.retain(|lesson| !lesson.unfinished);
		}
	});
	assert!(!has(&mut cx, ctl("progress", "lesson")), "the lesson tile stayed with no lesson to go on with");
	moved_one_way("the parts under the lesson tile as it went", &tops, to);
	whole_on_the_way("the lesson tile as it went", &tops, &lacking, to);
}

/// Over a page under 992 points wide, ⌘N closes the open file the way Esc does, so the composer it
/// focuses shows and takes the words typed.
#[test]
fn under_992_new_chat_closes_the_open_file_before_it_focuses_the_composer() {
	let (mut cx, window, frame) = open_whole_in(size(px(720.), px(900.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).progress().read(cx).file_covering()), "the open file does not cover the page under 992");
	cx.update_window(window, |_, window, cx| window.press("secondary-n", cx)).unwrap();
	settle(&mut cx, window);
	assert!(pane_left(&mut cx, window).is_none(), "⌘N left the open file over the page");
	let in_composer = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	let shown = focused(&mut cx, window);
	assert!(in_composer && shown.as_ref().is_some_and(|path| path.contains(&reg("progress:panel"))), "⌘N did not leave the focus in the composer on the page: {shown:?}");
}

/// Study in the app's menu (what ⌘N does) from another page, with a file still open on the space's
/// page, under 992 points wide: the page arrives with no part of the file in the window on any
/// frame, the file closes, and the composer holds the focus.
#[test]
fn under_992_study_from_another_page_arrives_with_no_file_over_the_page() {
	for away in [Place::Space { id: FULL.into(), page: SpacePage::Graph }, Place::Deadline("dl_mid".into())] {
		let (mut cx, window, frame) = open_whole_in(size(px(720.), px(900.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		open_first_file(&mut cx, &frame);
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |f, cx| f.go(away.clone(), cx)));
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.go_study(window, cx))).unwrap();
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: FULL.into(), page: SpacePage::Progress }, "Study from {away:?} did not go to the space's page");
		for at in 0..4 {
			next_frame(&mut cx, window);
			let left = pane_left(&mut cx, window);
			assert!(left.is_none_or(|left| left >= 720. - 0.5), "Study from {away:?} drew the open file over the page on frame {at}, from {left:?}");
		}
		settle(&mut cx, window);
		assert!(pane_left(&mut cx, window).is_none(), "Study from {away:?} left the open file over the page");
		let in_composer = cx
			.update_window(window, |_, window, cx| {
				let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
				input.focus_handle(cx).is_focused(window)
			})
			.unwrap();
		let shown = focused(&mut cx, window);
		assert!(in_composer && shown.as_ref().is_some_and(|path| path.contains(&reg("progress:panel"))), "Study from {away:?} did not leave the focus in the composer on the page: {shown:?}");
	}
}

/// Find's key opens the sidebar, which leaves the page too narrow for the file beside it. The keys
/// stay in Find as the file starts to cover the page, and go to the file once Esc leaves the field.
#[test]
fn find_keeps_the_keys_as_its_sidebar_makes_the_open_file_cover_the_page() {
	let (mut cx, window, frame) = open_whole_in(size(px(1280.), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	let covering = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).progress().read(cx).file_covering());
	assert!(pane_left(&mut cx, window).is_some() && !covering(&mut cx), "the open file does not stand beside the page at 1280");
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
	};
	press(&mut cx, "secondary-f");
	assert!(covering(&mut cx), "the sidebar left the open file beside the page, so this check proves nothing");
	cx.update_window(window, |_, window, cx| window.input("rome", cx)).unwrap();
	let find = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| {
			let find = frame.read(cx).progress().read(cx).find.read(cx);
			(find.value().to_string(), find.focus_handle(cx).is_focused(window))
		})
		.unwrap()
	};
	assert_eq!(find(&mut cx), ("rome".to_owned(), true), "the open file took the keys from Find");
	press(&mut cx, "escape");
	assert!(!find(&mut cx).1 && pane_left(&mut cx, window).is_some(), "the first Esc did not leave Find alone");
	press(&mut cx, "escape");
	assert!(pane_left(&mut cx, window).is_none(), "the second Esc did not close the open file");
}

/// The teacher's sheet stays open with the keys while the window goes to a page its open file
/// covers. Esc closes the sheet, and the next one the file.
#[test]
fn the_teachers_sheet_stays_open_as_a_page_covered_by_its_file_arrives() {
	let page = Place::Space { id: FULL.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_whole_in(size(px(720.), px(900.)), |_| progress_full(clock::now_ms()), page.clone());
	settle(&mut cx, window);
	open_first_file(&mut cx, &frame);
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, cx| popup::open(teacher_sheet::SHEET, window, cx)).unwrap(), "the teacher's sheet did not open");
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.go(page, cx)));
	settle(&mut cx, window);
	let sheet_open = |cx: &mut HeadlessAppContext| cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx));
	assert!(sheet_open(&mut cx) && pane_left(&mut cx, window).is_some(), "the page's open file closed the teacher's sheet as it arrived");
	for (closed, file) in [("the sheet alone", true), ("the open file", false)] {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!((sheet_open(&mut cx), pane_left(&mut cx, window).is_some()), (false, file), "Esc did not close {closed}: is the sheet open, is the file");
	}
}

/// Parts both spaces' pages have stay where they rest through two switches 80 ms apart: a third
/// layer of words never thins a part every layer has.
#[test]
fn parts_both_pages_have_hold_still_through_two_quick_switches() {
	let (mut cx, window, _) = open_whole_in(size(px(1440.), px(HEIGHT)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let parts = |cx: &mut HeadlessAppContext| (bounds(cx, window, ctl("progress", "lesson")).size.height, bounds(cx, window, ctl("progress", "quick-check")).top());
	let on_full = parts(&mut cx);
	switch_to(&mut cx, window, SPARSE);
	settle(&mut cx, window);
	assert_eq!(parts(&mut cx), on_full, "the two spaces' panels differ, so this check compares nothing");
	let step = |cx: &mut HeadlessAppContext| {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	};
	switch_to(&mut cx, window, FULL);
	for frame in 0..40 {
		if frame == 4 {
			switch_to(&mut cx, window, SPARSE);
		}
		step(&mut cx);
		let (lesson, quick) = parts(&mut cx);
		assert!((lesson - on_full.0).abs() <= px(0.5) && (quick - on_full.1).abs() <= px(0.5), "frame {frame}: the lesson tile is {lesson:?} tall and Quick check stands at {quick:?}, not {on_full:?}");
	}
}

/// Where the large words and the sidebar's first chat row are drawn: their left edges.
fn words_and_first_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (f32, Option<f32>) {
	let words = f32::from(bounds(cx, window, ElementId::Name("txt:progress:nearest-title".into())).left());
	let row = cx
		.update_window(window, |_, window, _| {
			window.elements().iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("ctl:sidebar:chat-"))).map(|el| f32::from(el.bounds().left()))
		})
		.unwrap();
	(words, row)
}

/// From a space whose page could not be read, which shows no words and no rows, a switch brings
/// the new space's large words and sidebar rows in as any switch does, never whole on its first
/// frame, and they travel to their places.
#[test]
fn after_a_page_that_could_not_be_read_a_switch_brings_the_words_and_rows_in() {
	let unread = |_| {
		let mut data = progress_full(clock::now_ms());
		data.progress.insert(SPARSE.into(), Read::Failed("The space could not be read.".into()));
		data
	};
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), unread, Place::Space { id: SPARSE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	switch_to(&mut cx, window, FULL);
	next_frame(&mut cx, window);
	let first = words_and_first_row(&mut cx, window);
	settle(&mut cx, window);
	let rest = words_and_first_row(&mut cx, window);
	assert!((first.0 - rest.0).abs() > 12., "the large words were whole in their place on the switch's first frame: {first:?}, {rest:?} at rest");
	let (Some(first_row), Some(rest_row)) = (first.1, rest.1) else { panic!("the sidebar's rows are not drawn: {first:?}, {rest:?} at rest") };
	assert!((first_row - rest_row).abs() > 12., "the sidebar's rows were whole in their place on the switch's first frame: {first_row} against {rest_row} at rest");
}

/// A page reached by a switch whose space is read again after a failed read, with no switch, as a
/// retry or a reread does, shows its large words and the sidebar's rows at rest at once: only a
/// switch slides them in.
#[test]
fn words_that_show_again_with_no_switch_are_at_rest_at_once() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: SPARSE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	switch_to(&mut cx, window, FULL);
	settle(&mut cx, window);
	let rest = words_and_first_row(&mut cx, window);
	let read = progress_full(clock::now_ms()).progress.remove(FULL).expect("the full space's progress");
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| _ = data.progress.insert(FULL.into(), Read::Failed("The space could not be read.".into())), cx)));
	settle(&mut cx, window);
	cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| _ = data.progress.insert(FULL.into(), read), cx)));
	next_frame(&mut cx, window);
	let first = words_and_first_row(&mut cx, window);
	assert!((first.0 - rest.0).abs() < 1., "the large words slid in with no switch: {first:?}, {rest:?} at rest");
	let (Some(first_row), Some(rest_row)) = (first.1, rest.1) else { panic!("the sidebar's rows are not drawn: {first:?}, {rest:?} at rest") };
	assert!((first_row - rest_row).abs() < 1., "the sidebar's rows slid in with no switch: {first_row} against {rest_row} at rest");
}
