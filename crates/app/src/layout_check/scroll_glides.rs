//! The scrolls the app makes by itself, in the whole window: a cited page in the open Document
//! panel, the page asked for in the open file, Search's lit row walked out of sight, a space's page
//! and the sidebar's lists going back to their top as a switch of spaces slides its words, and the
//! Plan tab going back to its top for a new problem. Each glides over many frames on the Zen
//! spring, never a whole move in one frame, comes to rest at its place and then asks for no frames.
//! Every third frame is kept as a picture (`scroll-<what>-<frame>`) to be watched.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollHandle, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::{CHAT_ID, PAGE_BYTES, file_mark, plain_chat_record};
use super::lesson_views::load_arrival;
use super::progress_views::{FULL, SPARSE, two_full};
use super::reach::{click_in_sight, region_bounds};
use super::screens_chat_first_shots::{SLIDE_FILE, SLIDE_NAME, open_space_chat};
use super::screens_lesson_panels::seed_panels;
use super::screens_one_window::{PROB, SPAN, one_window_snapshot};
use super::screens_one_window_p2::seed_pdf_preview;
use super::screens_problem_choices::spin_problem;
use super::screens_search::{listed, with_chats};
use super::{frames_asked_at_rest, open_in, open_whole_in, reach_tab, settle, views};
use crate::headless;
use crate::kit::pixel::DITHER_BAND;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::lesson::{Block, LessonPage};
use crate::pages::{Place, SpacePage};
use crate::reading::SourceOpened;
use crate::reading::cite::Source;
use crate::records::Read;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::view_state::RightTab;

/// One 120 Hz frame: the clock moves a frame, the frames asked for are given, and the window draws.
pub(super) fn next_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_micros(8_333));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| {
		window.simulate_next_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
}

/// Plays frames until the window asks for no more, at most a second's, giving `place` read after
/// each and keeping every third as the picture `<name>-<frame>`.
pub(super) fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, mut place: impl FnMut(&mut HeadlessAppContext) -> f32) -> Vec<f32> {
	let mut places = Vec::new();
	for frame in 0..120 {
		next_frame(cx, window);
		if frame % 3 == 0 {
			headless::save_picture(cx, window, &format!("{name}-{frame:03}"));
		}
		places.push(place(cx));
		if cx.update(|cx| headless::frame_flags(window, cx).1) == 0 {
			break;
		}
	}
	places
}

/// Checks that `places`, the view's place each frame from `from`, glide one way on a spring to the
/// last of them: it starts in the first two frames, never turns back, moves no more than `most` in a
/// frame and moves over many frames. Gives where it rests.
pub(super) fn glided(what: &str, from: f32, places: &[f32], most: f32) -> f32 {
	let to = places[places.len() - 1];
	let steps: Vec<f32> = std::iter::once(from).chain(places.iter().copied()).collect::<Vec<_>>().windows(2).map(|pair| pair[1] - pair[0]).collect();
	let way = (to - from).signum();
	assert!(way != 0. && steps.iter().take(2).any(|step| step * way > 0.), "{what}: the view did not start at once: {places:?}");
	assert!(steps.iter().all(|step| step * way >= -0.01 && step.abs() <= most), "{what}: a frame jumped or turned back (at most {most} a frame): {places:?}");
	assert!(steps.iter().filter(|step| step.abs() > 0.01).count() >= 8, "{what}: the view moved in few frames: {places:?}");
	to
}

/// How far `scroll`'s view is down from its top.
pub(super) fn down(scroll: &ScrollHandle) -> f32 {
	-f32::from(scroll.offset().y)
}

/// The Zen spring's largest step in a 120 Hz frame over `distance`, with a little room: a glide
/// from rest moves at most this much in a frame.
pub(super) fn zen_step(distance: f32) -> f32 {
	0.07 * distance + 0.5
}

pub(super) fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// A turn of the wheel at `at` that scrolls `up` points toward the top (down for less than none).
pub(super) fn wheel(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>, up: f32) {
	let event = ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(up))), ..Default::default() };
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::Scroll(event), cx)).unwrap();
}

/// The teacher's first passage in the chat sends a press on its mark of `source`.
pub(super) fn cite(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, source: Source) {
	cx.update(|cx| {
		let passage = page.read(cx).blocks.iter().find_map(|block| if let Block::Passage { text, .. } = block { Some(text.clone()) } else { None }).expect("the chat has no passage");
		passage.update(cx, |_, cx| cx.emit(SourceOpened(source)));
	});
}

#[test]
fn a_cited_page_in_the_open_document_panel_glides_into_sight() {
	let (mut cx, window, frame) = open_whole_in(size(px(880.), px(460.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "document"));
	settle(&mut cx, window);
	let scroll = cx.update(|cx| page.read(cx).panels.doc_scroll.clone());
	let (room, screen) = (f32::from(scroll.max_offset().y), f32::from(scroll.bounds().size.height));
	assert!(room > 150., "the Document panel's pages do not scroll ({room})");

	cite(&mut cx, &page, file_mark("f_slides", "p. 2", "Week 6 slides.pdf"));
	let places = film(&mut cx, window, "scroll-doc", |_| down(&scroll));
	let to = places[places.len() - 1];
	let second = cx.update_window(window, |_, window, _| window.find(reg("doc-panel:page-2")).bounds().top() - scroll.bounds().top()).unwrap();
	assert!(to > 100. && second >= px(0.) && second < px(40.), "the cited page is not at the panel's top: the view rests at {to}, the page at {second:?}");
	glided("the cited page", 0., &places, 0.07 * to.min(screen));
	assert_eq!(cx.update(|cx| page.read(cx).panels.doc_page), 2);
	// Words that change where they stand slide on the Zen spring, which outlasts the glide.
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the Document panel asks for frames once its pages rest");

	// Under Reduce Motion the pages are at the cited one at once.
	cx.update(|cx| cx.set_reduce_motion(true));
	cite(&mut cx, &page, file_mark("f_slides", "p. 1", "Week 6 slides.pdf"));
	next_frame(&mut cx, window);
	next_frame(&mut cx, window);
	assert_eq!(down(&scroll), 0., "under Reduce Motion the pages glided back to the first");
	// Words that change where they stand fade briefly under Reduce Motion.
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// The open file opens on its page. Previous page, Next page and a mark in the chat each glide its
/// view to the page they ask for, which is the one the count shows, though that page had no card
/// yet. The learner's wheel takes the view over, and the same page asked for again brings it back.
#[test]
fn a_page_asked_for_in_the_open_file_glides_into_sight() {
	const PREV: &str = "prev-page";
	const NEXT: &str = "next-page";
	for reduce in [false, true] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(560.)), move |_| one_window_snapshot(now, 4, true, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduce));
		let mark = |cx: &mut HeadlessAppContext, page: usize| cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(PROB.into(), "f_l1".into(), page, true, cx)));
		mark(&mut cx, 5);
		seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04.pdf", (5, 31), &[1, 2, 3, 5, 6, 7, 8, 9]);
		settle(&mut cx, window);
		let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).file_place.scroll.clone());
		// How far the top of a page's card is over the view's.
		let over = |cx: &mut HeadlessAppContext, page: usize| f32::from(scroll.bounds().top() - bounds(cx, window, reg(&format!("ow-file:page-head-{page}"))).top());
		let opened = over(&mut cx, 5);
		assert!(opened.abs() < 1., "the file did not open on its page: it is {opened} over the view's top");

		// Page 4 has no card until it is asked for, and page 5 stays where it is as that one comes.
		for (by, to) in [(PREV, 4), (NEXT, 5), ("mark", 6)] {
			let from = over(&mut cx, 5);
			if by == "mark" {
				mark(&mut cx, to);
			} else {
				cx.update_window(window, |_, window, cx| window.click(ctl("ow-file", by), cx)).unwrap();
			}
			let places = film(&mut cx, window, &format!("scroll-file-{to}{}", if reduce { "-reduced" } else { "" }), |cx| over(cx, 5));
			let rests = places[places.len() - 1];
			if reduce {
				assert!(places.iter().skip(1).all(|place| (place - rests).abs() < 0.01), "{by}: under Reduce Motion the file's view was not there at once: {places:?}");
			} else {
				glided(by, from, &places, zen_step((rests - from).abs()));
			}
			let under = -over(&mut cx, to);
			assert!((0. ..=17.).contains(&under), "{by}: page {to} rests {under} under the view's top");
			assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), to, "{by}: the count shows another page");
			// The page's picture arrives, so its card stays once another page is asked for.
			seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04.pdf", (to, 31), &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{by}: the open file asks for frames at rest (reduce {reduce})");
		}
		if reduce {
			continue;
		}

		cx.update_window(window, |_, window, cx| window.click(ctl("ow-file", NEXT), cx)).unwrap();
		for _ in 0..5 {
			next_frame(&mut cx, window);
		}
		let middle = scroll.bounds().center();
		wheel(&mut cx, window, middle, 30.);
		let left = down(&scroll);
		let after = film(&mut cx, window, "scroll-file-taken", |_| down(&scroll));
		assert!(after.iter().all(|place| (place - left).abs() < 0.5), "the file's view was pulled back from the learner at {left}: {after:?}");
		assert!(-over(&mut cx, 7) > 17., "the wheel did not stop the view short of its page");
		mark(&mut cx, 7);
		settle(&mut cx, window);
		let under = -over(&mut cx, 7);
		assert!((0. ..=17.).contains(&under), "the page asked for again rests {under} under the view's top");
	}
}

/// Pointing at a mark for an earlier page shows that page as a strip, so the page being read hardly
/// moves. The mark clicked, the view still reaches the page, though it had only the strip to go by.
#[test]
fn a_page_pointed_at_does_not_push_away_the_page_being_read() {
	let (mut cx, window, frame) = open_space_chat(1440., 560., clock::now_ms(), None);
	let open = |cx: &mut HeadlessAppContext, page: usize| cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(PROB.into(), SLIDE_FILE.into(), page, true, cx)));
	open(&mut cx, 12);
	seed_pdf_preview(&mut cx, &frame, SLIDE_FILE, SLIDE_NAME, (12, 31), &[12]);
	settle(&mut cx, window);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let head = |cx: &mut HeadlessAppContext, page: usize| f32::from(bounds(cx, window, reg(&format!("ow-file:page-head-{page}"))).top());
	let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).file_place.scroll.clone());
	let view_top = f32::from(scroll.bounds().top());
	let read = head(&mut cx, 12);
	for (page, words) in [(2, "p. 2"), (20, "p. 20")] {
		cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(cx.entity_id(), Some(&file_mark(SLIDE_FILE, words, SLIDE_NAME)), cx)));
		settle(&mut cx, window);
		let moved = head(&mut cx, 12) - read;
		assert!((0. ..=120.).contains(&moved), "pointing at page {page} moved the page being read by {moved}");
		open(&mut cx, page);
		settle(&mut cx, window);
		let under = head(&mut cx, page) - view_top;
		// The last page may be too short to reach the top.
		let at_end = page == 20 && (down(&scroll) - f32::from(scroll.max_offset().y)).abs() < 0.5;
		assert!((0. ..=17.).contains(&under) || at_end, "page {page} rests {under} under the view's top, short of the end");
		cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(cx.entity_id(), None, cx)));
		open(&mut cx, 12);
		settle(&mut cx, window);
	}
}

/// A mark for page 30 of a long document opens the panel there before any page has loaded. The
/// pages around it then load one by one, and the view stays on page 30.
#[test]
fn a_cited_page_stays_in_view_as_the_pages_around_it_load() {
	let (mut cx, window, frame) = open_whole_in(size(px(880.), px(460.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, _| {
			page.panels.documents[0].aspects = Some([1200. / 640.; 40].into());
			page.panels.doc_pages.clear();
		});
	});
	settle(&mut cx, window);
	cite(&mut cx, &page, file_mark("f_slides", "p. 30", "Week 6 slides.pdf"));
	settle(&mut cx, window);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			for near in 24..=35 {
				page.panels.insert_doc_page(("f_slides".into(), near), Arc::from(PAGE_BYTES));
			}
			cx.notify();
		});
	});
	settle(&mut cx, window);
	let scroll = cx.update(|cx| page.read(cx).panels.doc_scroll.clone());
	let from_top = f32::from(bounds(&mut cx, window, reg("doc-panel:page-30")).top() - scroll.bounds().top());
	assert!((0. ..40.).contains(&from_top), "page 30 left the panel's top as pages loaded: it is {from_top} from it");

	// The page count is worked out from the scroll's place, so a small turn of the wheel keeps it.
	wheel(&mut cx, window, scroll.bounds().center(), -4.);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).panels.doc_page), 30);
}

/// The page count and a jump to a page go by each page's own shape, so slides after a tall title
/// page are not taken for tall pages too.
#[test]
fn a_cited_page_stays_in_view_in_a_document_with_pages_of_two_shapes() {
	let (mut cx, window, frame) = open_whole_in(size(px(880.), px(460.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, _| {
			let mut aspects = [1200. / 640.; 12];
			aspects[0] = 612. / 792.;
			page.panels.documents[0].aspects = Some(aspects.into());
			page.panels.doc_pages.clear();
		});
	});
	settle(&mut cx, window);
	cite(&mut cx, &page, file_mark("f_slides", "p. 8", "Week 6 slides.pdf"));
	settle(&mut cx, window);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			for near in 2..=12 {
				page.panels.insert_doc_page(("f_slides".into(), near), Arc::from(PAGE_BYTES));
			}
			cx.notify();
		});
	});
	settle(&mut cx, window);
	let scroll = cx.update(|cx| page.read(cx).panels.doc_scroll.clone());
	let from_top = f32::from(bounds(&mut cx, window, reg("doc-panel:page-8")).top() - scroll.bounds().top());
	assert!((0. ..40.).contains(&from_top), "page 8 left the panel's top as pages loaded: it is {from_top} from it");
	let heights = [1, 8].map(|at| f32::from(bounds(&mut cx, window, reg(&format!("doc-panel:page-{at}"))).size.height));
	assert!(heights[0] > 2. * heights[1], "the tall page and a wide one are {heights:?} tall");

	wheel(&mut cx, window, scroll.bounds().center(), -4.);
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).panels.doc_page), 8, "the page count names another page than the one in view");
}

/// How far the rows of Search's list have scrolled up: the first row's top, laid out above the list
/// once it scrolls, less where it stood at rest.
fn rows_top(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| {
		let row = |id: &ElementId| matches!(id, ElementId::Name(name) if name.starts_with("ctl:search:lesson-"));
		window.elements().iter().filter(|el| el.path().last().is_some_and(row)).map(|el| f32::from(el.bounds().top())).fold(f32::MAX, f32::min)
	})
	.unwrap()
}

#[test]
fn searchs_lit_row_walked_out_of_sight_glides_into_it() {
	let ids = listed(&with_chats(40)(Instant::now()));
	let (mut cx, window, _frame) = open_in(size(px(720.), px(560.)), with_chats(40), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("secondary-shift-f", cx)).unwrap();
	settle(&mut cx, window);
	let (at_rest, row) = (rows_top(&mut cx, window), cx.update(|cx| f32::from(cx.look().tokens.menu.row)));
	// Down until the lit row leaves the list's sight: the list then glides up until it is whole.
	// After `press` presses the chat `lit` is lit.
	for (press, lit) in ids.iter().enumerate().skip(1) {
		let before = at_rest - rows_top(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.press("down", cx)).unwrap();
		next_frame(&mut cx, window);
		let first = at_rest - rows_top(&mut cx, window);
		if (first - before).abs() < 0.01 {
			settle(&mut cx, window);
			continue;
		}
		let mut places = vec![first];
		places.extend(film(&mut cx, window, "scroll-search", |cx| at_rest - rows_top(cx, window)));
		// Drawn rows stand on half points, so a frame's place is off by up to half a point.
		let to = glided(&format!("Search's list at Down {press}"), before, &places, 0.07 * row + 0.5);
		let (lit_row, list) = cx.update_window(window, |_, window, _| (window.find(ctl("search", &format!("lesson-{lit}"))).bounds(), window.find(reg("scroll:search")).bounds())).unwrap();
		let clear = list.bottom() - px(DITHER_BAND);
		assert!((lit_row.bottom() - clear).abs() <= px(0.5) && to > before, "the lit row {lit} rests at {:?}, not clear of the fade at the list's foot, at {clear:?}", lit_row.bottom());
		headless::save_picture(&mut cx, window, "search-walked-down");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Search asks for frames once its list rests");
		return;
	}
	panic!("Down never walked the lit row out of the list's sight");
}

/// How far the space's page has scrolled down: the top of what it lays out above its view's top.
fn page_scrolled(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| f32::from(region_bounds(window, "reg:scroll:progress").unwrap().top() - region_bounds(window, "reg:progress:laid").unwrap().top())).unwrap()
}

#[test]
fn a_space_page_scrolled_down_glides_to_its_top_as_a_switch_slides_its_words() {
	for reduce in [false, true] {
		let (mut cx, window, _frame) = open_whole_in(size(px(1100.), px(420.)), |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduce));
		settle(&mut cx, window);
		let page = cx.update_window(window, |_, window, _| region_bounds(window, "reg:scroll:progress").unwrap()).unwrap();
		wheel(&mut cx, window, page.center(), -120.);
		settle(&mut cx, window);
		let from = page_scrolled(&mut cx, window);
		assert!(from > 60., "the space's page did not scroll down ({from})");
		let tab = reach_tab(&mut cx, window, ctl("nav", &format!("space-{SPARSE}")));
		cx.update_window(window, |_, window, cx| window.click(tab, cx)).unwrap();
		let places = film(&mut cx, window, if reduce { "scroll-space-reduced" } else { "scroll-space" }, |cx| page_scrolled(cx, window));
		if reduce {
			assert_eq!(places[0], 0., "under Reduce Motion the space's page did not go to its top at once: {places:?}");
		} else {
			let to = glided("the space's page", from, &places, zen_step(from));
			assert_eq!(to, 0., "the space's page did not come back to its top: {places:?}");
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the space's page asks for frames once it rests (reduce {reduce})");
	}
}

/// The Plan tab scrolled down a tall problem when a new problem comes: the tab glides back to its
/// top, where the new problem's card stands. Under Reduce Motion it is there at once.
#[test]
fn a_new_problem_glides_the_plan_tab_to_its_top() {
	for reduce in [false, true] {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(460.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		cx.update(|cx| cx.set_reduce_motion(reduce));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(spin_problem()), cx)));
		settle(&mut cx, window);
		let card = |cx: &mut HeadlessAppContext| f32::from(bounds(cx, window, reg("ow-right:problem")).top());
		let at_top = card(&mut cx);
		let tab = bounds(&mut cx, window, reg("scroll:ow-right"));
		wheel(&mut cx, window, tab.center(), -160.);
		settle(&mut cx, window);
		let from = at_top - card(&mut cx);
		assert!(from > 60., "the Plan tab did not scroll down ({from})");
		let mut next = spin_problem();
		next.tool_call_id = "p_spin_next".into();
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(next), cx)));
		let places = film(&mut cx, window, if reduce { "scroll-plan-reduced" } else { "scroll-plan" }, |cx| at_top - card(cx));
		if reduce {
			assert!(places.iter().all(|place| place.abs() < 0.5), "under Reduce Motion the Plan tab did not go to its top at once: {places:?}");
		} else {
			let to = glided("the Plan tab", from, &places, zen_step(from));
			assert!(to.abs() < 0.5, "the Plan tab did not come back to its top: {places:?}");
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the Plan tab asks for frames at rest (reduce {reduce})");
	}
}

/// The right column scrolled down in one tab shows another tab from its top, and another chat's tab
/// from its top too, not from as far down as the list before it was read.
#[test]
fn another_tab_or_chat_opens_the_right_column_at_its_top() {
	const SPACE: &str = "spc_prob";
	const OTHER: &str = "talk_syllabus";
	let many = |_: Instant| {
		let name = "Introduction to probability";
		let open: Vec<_> = (1..=12).map(|n| json!({ "id": format!("dl_{n}"), "spaceId": SPACE, "spaceName": name, "name": format!("Problem set {n}"), "kind": "homework", "date": format!("2099-03-{n:02}") })).collect();
		Snapshot { deadlines: Read::Ready(Deadlines::from_lists(&open, &[], &[])), ..views::with_data(clock::now_ms()) }
	};
	let (mut cx, window, frame) = open_in(size(px(1440.), px(460.)), many, Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(spin_problem()), cx)));
	settle(&mut cx, window);
	let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).side_scroll.clone());
	let wheel_down = |cx: &mut HeadlessAppContext, what: &str| {
		let column = bounds(cx, window, reg("scroll:ow-right"));
		wheel(cx, window, column.center(), -160.);
		settle(cx, window);
		assert!(down(&scroll) > 60., "{what} did not scroll down ({})", down(&scroll));
	};
	let deadlines_at_top = |cx: &mut HeadlessAppContext, what: &str| {
		settle(cx, window);
		assert!(scroll.max_offset().y > px(60.), "{what}: Deadlines is too short to scroll");
		assert_eq!(down(&scroll), 0., "{what}: Deadlines opened scrolled down");
	};

	wheel_down(&mut cx, "the Plan tab");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.select_right_tab(SPACE.into(), RightTab::Deadlines, cx)));
	deadlines_at_top(&mut cx, "after the Plan tab");

	wheel_down(&mut cx, "Deadlines");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(OTHER.into()), cx)));
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(plain_chat_record(OTHER, "Check Probability syllabus", Some(SPACE), false), false, cx)));
	deadlines_at_top(&mut cx, "in another chat");
}

/// The sidebar's lists scrolled down as a switch of spaces begins glide to their top with it, and
/// the learner's wheel on the way takes them over at once: early in the switch, while the rows of
/// the space left still hold them, and late, when only the lists' own room does. The draw that
/// takes the wheel shows them where it left them; from then they go only toward their top, never a
/// fifth of that far in a frame, as the room they no longer need goes with the rest of the slide,
/// and rest where the new space's lists end.
#[test]
fn a_wheel_on_the_sidebar_as_it_glides_to_its_top_takes_it_over() {
	for turned_at in [4, 12] {
		let now = clock::now_ms();
		let (mut cx, window, frame) = open_in(size(px(1440.), px(560.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let lists = bounds(&mut cx, window, reg("scroll:sidebar"));
		wheel(&mut cx, window, lists.center(), -250.);
		settle(&mut cx, window);
		let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).files_scroll.clone());
		let from = down(&scroll);
		assert!(from > 100., "the sidebar's lists did not scroll down ({from})");
		click_in_sight(&mut cx, window, ctl("nav", &format!("space-{SPAN}")));
		for _ in 0..turned_at {
			next_frame(&mut cx, window);
		}
		let before = down(&scroll);
		assert!(before < from - 1., "the sidebar's lists did not start for their top: {from}, then {before}");
		// The window draws as the wheel's turn ends, so this is where that draw shows the lists.
		wheel(&mut cx, window, lists.center(), -40.);
		let left = down(&scroll);
		assert!(left > before + 0.5, "wheel at frame {turned_at}: the lists did not stay where the wheel took them, from {before}, but are at {left}");
		let after = film(&mut cx, window, &format!("scroll-sidebar-taken-{turned_at:02}"), |_| down(&scroll));
		let places: Vec<f32> = std::iter::once(left).chain(after.iter().copied()).collect();
		let steps: Vec<f32> = places.windows(2).map(|pair| pair[1] - pair[0]).collect();
		assert!(steps.iter().all(|step| *step <= 0.01 && *step >= -(0.2 * left + 0.5)), "wheel at frame {turned_at}: the lists jumped or went back down from {left}: {after:?}");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sidebar asks for frames at rest (wheel at frame {turned_at})");
	}
}
