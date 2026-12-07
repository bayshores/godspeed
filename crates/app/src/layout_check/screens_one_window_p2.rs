//! One Window "Things that open" layout gate, interaction checks, 118% text zoom checks,
//! middle-sheet swap motion checks, and visual verification screenshots:
//! 1. File opened inline in Space's middle sheet (`ow2-01-file-opened-1440`, `ow2-01-file-opened-118`)
//! 2. Cheat sheet opened inline in Space's middle sheet (`ow2-02-cheat-sheet-opened-1440`, `ow2-02-cheat-sheet-opened-118`)
//! 3. Graph whole window (`ow2-03-graph-1440`) + file chip opens file inline in Space
//! 4. Deadline whole window (`ow2-04-deadline-1440`, `ow2-04-deadline-118`) + Cheat sheet opens inline
//! 5. Mock exam whole window (`ow2-05-mock-exam-1440`, `ow2-05-mock-exam-118`)
//! 6. Middle-sheet swap motion (110 ms leave / 160 ms arrive, 0 frames at rest, reduced motion)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::PAGE_BYTES;
use super::screens_cheat_sheet::{sample_pages_png, studio_fixture};
use super::screens_deadlines::prepare_deadline_detail;
use super::screens_graph::prepare_space_graph;
use super::screens_mock::prepare_running_text;
use super::screens_one_window::{PROB, one_window_snapshot, shows};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::AppearanceSpec;
use crate::pages::progress::MiddleInline;
use crate::pages::{Place, SpacePage};
use crate::records::files::{FilePreviewData, PreviewTarget};

pub(super) fn apply_zoom(cx: &mut HeadlessAppContext, window: AnyWindowHandle, zoom: f32) {
	cx.update(|cx| {
		crate::look::apply_appearance(&AppearanceSpec { text_size: zoom, ..Default::default() }, cx);
	});
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.render_frame(cx);
	})
	.unwrap();
	settle(cx, window);
}

pub(super) fn assert_clean(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, label: &str) {
	let mut breaches = check_frame_rules(cx, window, Width::Wide, false);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	breaches.extend(tab_order::check_reach(cx, window, frame));
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	settle(cx, window);
}

fn seed_pdf_preview(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, file_id: &str, name: &str, page: usize, total: usize) {
	let target = PreviewTarget::FileId(SharedString::from(file_id.to_owned()));
	let bytes: Arc<[u8]> = Arc::from(PAGE_BYTES);
	let mut pages = HashMap::new();
	for p in 1..=total.min(total) {
		if p == page || p == page.saturating_sub(1) || p == page + 1 || p == 1 {
			pages.insert((target.clone(), p), bytes.clone());
		}
	}
	cx.update(|cx| {
		let files = frame.read(cx).files().clone();
		files.update(cx, |f, cx| {
			f.set_preview_fixture(
				PROB.into(),
				file_id.to_owned().into(),
				FilePreviewData::Pdf { name: name.to_owned().into(), page_count: total, aspect: 1.875 },
				page,
				pages,
				cx,
			);
		});
	});
}

fn seed_sheet_fixture(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let sheet = frame.read(cx).cheat_sheet().clone();
		sheet.update(cx, |p, cx| p.set_fixture(studio_fixture(), sample_pages_png(), None, cx));
	});
}

#[test]
fn one_window_phase_2_screens_interactions_zoom_and_motion() {
	let now = clock::now_ms();
	check_inline_file_screen_and_flows(now);
	check_inline_cheat_sheet_screen_and_flows(now);
	check_graph_whole_window_and_file_chip(now);
	check_deadline_whole_window_and_sheet_link(now);
	check_mock_exam_whole_window(now);
	check_middle_sheet_swap_motion(now);
	check_1280_inline_fit_and_leave_reset(now);
}

fn check_inline_file_screen_and_flows(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);

	// Clicking a file in the left Files column opens it inline in Space's middle sheet.
	click_and_settle(&mut cx, window, ctl("ow-files", "file-f_l1"));
	seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04: Conditional Probability and Bayes' Rule.pdf", 12, 31);
	settle(&mut cx, window);

	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place, "Opening a file must stay on Space");
	assert!(shows(&mut cx, window, reg("ow-file:view")), "Inline file view missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "pdf-prev")), "PDF prev stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "pdf-next")), "PDF next stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "show-in-finder")), "Show in Finder button missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "close")), "Close button missing");
	assert!(shows(&mut cx, window, ctl("study", "start")), "Pinned file composer Study button missing");
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-1440");
	headless::picture(&mut cx, window, "ow2-01-file-opened-1440");

	// Step PDF page forward and back.
	click_and_settle(&mut cx, window, ctl("ow-file", "pdf-next"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 13, "PDF next page did not advance");
	click_and_settle(&mut cx, window, ctl("ow-file", "pdf-prev"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 12, "PDF prev page did not step back");

	// Check 118% text zoom.
	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-118");
	headless::picture(&mut cx, window, "ow2-01-file-opened-118");
	apply_zoom(&mut cx, window, 1.0);

	// Closing via × swaps back to the default middle sheet.
	click_and_settle(&mut cx, window, ctl("ow-file", "close"));
	assert_eq!(cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()), MiddleInline::None, "× did not close inline file");
	assert!(shows(&mut cx, window, ctl("progress", "continue")), "Space default middle sheet did not return after closing file");

	// Re-open and close via Escape.
	click_and_settle(&mut cx, window, ctl("ow-files", "file-f_l1"));
	assert!(shows(&mut cx, window, reg("ow-file:view")), "Re-opening inline file failed");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()), MiddleInline::None, "Escape did not close inline file");

	// Re-open and close by clicking the active Space tab.
	click_and_settle(&mut cx, window, ctl("ow-files", "file-f_l1"));
	assert!(shows(&mut cx, window, reg("ow-file:view")));
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_prob"));
	assert_eq!(cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()), MiddleInline::None, "Clicking active Space tab did not close inline file");
}

fn check_inline_cheat_sheet_screen_and_flows(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);

	// Clicking a cheat sheet in Space's right Made column opens it inline in the middle sheet.
	click_and_settle(&mut cx, window, ctl("progress", "made-sheet:spc_prob:dl_mid"));
	seed_sheet_fixture(&mut cx, &frame);
	settle(&mut cx, window);

	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place, "Opening a cheat sheet must stay on Space");
	assert!(shows(&mut cx, window, reg("ow-sheet:view")), "Inline cheat sheet view missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "ver-prev")), "Version prev stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "ver-next")), "Version next stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "print")), "Print button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "show-in-finder")), "Show in Finder button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "close")), "Close button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "zoom-out")), "Zoom out button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "zoom-in")), "Zoom in button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "zoom-fit")), "Fit button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "rules-toggle")), "This sheet's rules disclosure missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "point")), "Point at the sheet button missing");
	assert!(shows(&mut cx, window, ctl("ow-sheet", "ask")), "Ask teacher button missing");
	assert_clean(&mut cx, window, &frame, "ow2-cheat-sheet-opened-1440");
	headless::picture(&mut cx, window, "ow2-02-cheat-sheet-opened-1440");

	// Expand rules disclosure and verify rule chip appears cleanly.
	click_and_settle(&mut cx, window, ctl("ow-sheet", "rules-toggle"));
	assert!(shows(&mut cx, window, reg("ow-sheet:rule-0")), "Expanding rules did not show rule chips");
	assert_clean(&mut cx, window, &frame, "ow2-cheat-sheet-rules-open");
	click_and_settle(&mut cx, window, ctl("ow-sheet", "rules-toggle"));

	// Point at the sheet: Escape cancels pointing first without closing the sheet.
	click_and_settle(&mut cx, window, ctl("ow-sheet", "point"));
	assert!(cx.update(|cx| frame.read(cx).cheat_sheet().read(cx).pointing), "Point at the sheet did not enter pointing mode");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).cheat_sheet().read(cx).pointing), "Escape did not cancel pointing mode");
	assert!(shows(&mut cx, window, reg("ow-sheet:view")), "Escape while pointing must keep inline sheet open");

	// Step version back to v1 and forward to v2.
	click_and_settle(&mut cx, window, ctl("ow-sheet", "ver-prev"));
	assert_eq!(cx.update(|cx| frame.read(cx).cheat_sheet().read(cx).viewing_version), Some(1));
	click_and_settle(&mut cx, window, ctl("ow-sheet", "ver-next"));
	assert_eq!(cx.update(|cx| frame.read(cx).cheat_sheet().read(cx).viewing_version), Some(2));

	// Check 118% text zoom.
	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-cheat-sheet-opened-118");
	headless::picture(&mut cx, window, "ow2-02-cheat-sheet-opened-118");
	apply_zoom(&mut cx, window, 1.0);

	// Switching from cheat sheet to a file swaps cleanly (only one inline item open at a time).
	click_and_settle(&mut cx, window, ctl("ow-files", "file-f_l1"));
	assert!(shows(&mut cx, window, reg("ow-file:view")), "Switching from sheet to file failed");
	assert!(!shows(&mut cx, window, reg("ow-sheet:view")), "Sheet stayed visible after switching to file");

	// Opening a cheat sheet from Home's Made column navigates to Space and opens it inline.
	click_and_settle(&mut cx, window, ctl("nav", "home"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Home);
	click_and_settle(&mut cx, window, ctl("home", "made-sheet:spc_prob:dl_mid"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place, "Home Made cheat sheet did not navigate to its Space");
	assert!(shows(&mut cx, window, reg("ow-sheet:view")), "Home Made cheat sheet did not open inline in Space");
}

fn check_graph_whole_window_and_file_chip(now: i64) {
	let graph_place = Place::Space { id: PROB.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), graph_place);
	prepare_space_graph(&mut cx, window, &frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
	});
	settle(&mut cx, window);

	assert!(!shows(&mut cx, window, reg("head:tabs")), "Space sub-tab bar must stay hidden on Graph");
	assert!(shows(&mut cx, window, ctl("head", "space-graph")), "Graph ⌘G top-bar control missing");
	assert!(shows(&mut cx, window, ctl("head", "file-tree")), "Files ⌘B top-bar control missing on Graph");
	assert!(shows(&mut cx, window, ctl("graph", "study-topic")), "Study button missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "topic-note-open")), "Open in Obsidian plate missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "topic-build-facts")), "Build facts plate missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "all-facts")), "All facts control missing in Graph status bar while zoomed");
	assert!(shows(&mut cx, window, ctl("graph", "whole-space")), "Whole space control missing in Graph status bar");
	assert_clean(&mut cx, window, &frame, "ow2-graph-1440");
	headless::picture(&mut cx, window, "ow2-03-graph-1440");

	// Clicking a file chip on the Graph slip opens that file inline in Space's middle sheet.
	click_and_settle(&mut cx, window, ctl("graph", "topic-file-chip-0"));
	assert_eq!(
		cx.update(|cx| frame.read(cx).place()),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
		"Graph file chip must open the Space inline view"
	);
	assert!(shows(&mut cx, window, reg("ow-file:view")), "Graph file chip did not open the file inline");

	// Returning to Graph and clicking Graph ⌘G returns to Space landing.
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Progress });
}

fn check_deadline_whole_window_and_sheet_link(now: i64) {
	let dl_place = Place::Deadline("dl_mid".into());
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), dl_place);
	prepare_deadline_detail(&mut cx, window, &frame);
	settle(&mut cx, window);

	assert!(shows(&mut cx, window, ctl("head", "edit-deadline")), "Edit deadline word missing in top bar");
	assert!(!shows(&mut cx, window, ctl("head", "deadline-sheet")), "Duplicate Cheat sheet word must not appear in top bar");
	assert!(shows(&mut cx, window, ctl("deadline", "study")), "Study button missing on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "mock-take")), "Take a mock plate missing on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "cheat-sheet")), "Cheat sheet plate missing on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "head-mark-done")), "Mark done plate missing on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "covers-pick")), "Pick files plate missing on Deadline");
	assert_clean(&mut cx, window, &frame, "ow2-deadline-1440");
	headless::picture(&mut cx, window, "ow2-04-deadline-1440");

	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-deadline-118");
	headless::picture(&mut cx, window, "ow2-04-deadline-118");
	apply_zoom(&mut cx, window, 1.0);

	// Clicking Cheat sheet on Deadline opens that deadline's cheat sheet inline in Space.
	click_and_settle(&mut cx, window, ctl("deadline", "cheat-sheet"));
	assert_eq!(
		cx.update(|cx| frame.read(cx).place()),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
		"Deadline Cheat sheet button did not open Space"
	);
	assert!(shows(&mut cx, window, reg("ow-sheet:view")), "Deadline Cheat sheet button did not open inline cheat sheet");
}

fn check_mock_exam_whole_window(now: i64) {
	let mock_place = Place::Mock { space: PROB.into(), mock: "mock_11223344".into() };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), mock_place);
	prepare_running_text(&mut cx, window, &frame);
	// Step to question 2 or unsubmitted question 3 so Submit answer is active (Pick A space color).
	click_and_settle(&mut cx, window, ctl("mock", "q-3"));
	settle(&mut cx, window);

	assert!(!shows(&mut cx, window, reg("mock:bar")), "Legacy secondary exam_bar must be removed");
	assert!(!shows(&mut cx, window, ctl("head", "file-tree")), "Files ⌘B must stay hidden during a mock exam");
	assert!(shows(&mut cx, window, ctl("mock", "pause")), "Pause bar word missing in top bar");
	assert!(shows(&mut cx, window, ctl("mock", "end")), "End mock bar word missing in top bar");
	assert!(shows(&mut cx, window, reg("mock:pills")), "Question number pills missing");
	assert!(shows(&mut cx, window, ctl("mock", "skip")), "Next question plate missing");
	assert!(shows(&mut cx, window, ctl("mock", "submit")), "Submit answer button missing");
	assert_clean(&mut cx, window, &frame, "ow2-mock-exam-1440");
	headless::picture(&mut cx, window, "ow2-05-mock-exam-1440");

	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-mock-exam-118");
	headless::picture(&mut cx, window, "ow2-05-mock-exam-118");
}

fn check_middle_sheet_swap_motion(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Space landing asked for frames at rest before swap");

	// Trigger swap from Space landing -> Inline file.
	cx.update_window(window, |_, window, cx| window.click(ctl("ow-files", "file-f_l1"), cx)).unwrap();

	// At 55 ms (midway through 110 ms leave): old content (Space landing) is still fading out.
	cx.background_executor.advance_clock(Duration::from_millis(55));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(shows(&mut cx, window, ctl("progress", "continue")), "Old middle-sheet content disappeared before 110 ms leave finished");

	// At 180 ms (past 110 ms leave, midway through 160 ms arrive): new inline file is arriving.
	cx.background_executor.advance_clock(Duration::from_millis(125));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(shows(&mut cx, window, reg("ow-file:view")), "New inline file content did not start arriving after 110 ms leave");

	// After settling: swap is finished and 0 frames are requested at rest.
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("ow-file:view")));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Middle sheet swap asked for frames at rest after settling");

	// Under Reduce motion: swapping back settles cleanly with 0 frames at rest.
	cx.update(|cx| cx.set_reduce_motion(true));
	click_and_settle(&mut cx, window, ctl("ow-file", "close"));
	assert!(shows(&mut cx, window, ctl("progress", "continue")));
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Reduced-motion middle sheet swap asked for frames at rest");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place);
}

fn check_1280_inline_fit_and_leave_reset(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1280.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);

	// 1280px 3-column window: inline PDF must fit inside the narrower middle sheet without horizontal clipping.
	click_and_settle(&mut cx, window, ctl("ow-files", "file-f_l1"));
	seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04: Conditional Probability and Bayes' Rule.pdf", 12, 31);
	settle(&mut cx, window);
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-1280");
	headless::picture(&mut cx, window, "ow2-06-file-opened-1280");

	// Leaving Space to Graph and returning to the same Space clears stale inline state cleanly.
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place);
	assert_eq!(
		cx.update(|cx| frame.read(cx).progress().read(cx).inline_shown().clone()),
		MiddleInline::None,
		"Returning to Space after leaving with an inline file open must reset inline state"
	);
	assert!(shows(&mut cx, window, ctl("progress", "continue")), "Space default middle sheet did not show after returning from Graph");

	// 1280px 3-column window: inline cheat sheet must fit cleanly at fit zoom and stay unclipped when zoomed in.
	click_and_settle(&mut cx, window, ctl("progress", "made-sheet:spc_prob:dl_mid"));
	seed_sheet_fixture(&mut cx, &frame);
	settle(&mut cx, window);
	assert_clean(&mut cx, window, &frame, "ow2-cheat-sheet-opened-1280");
	headless::picture(&mut cx, window, "ow2-07-cheat-sheet-opened-1280");

	// Zooming in beyond the sheet width must keep Front's left edge at or right of the scroll container's left edge.
	click_and_settle(&mut cx, window, ctl("ow-sheet", "zoom-in"));
	click_and_settle(&mut cx, window, ctl("ow-sheet", "zoom-in"));
	let (container_left, page_left) = cx
		.update_window(window, |_, window, _| {
			let c = window.find(reg("ow-sheet:pages")).bounds().left();
			let p = window.find(reg("ow-sheet:page-2-1")).bounds().left();
			(c, p)
		})
		.unwrap();
	assert!(page_left >= container_left - px(1.), "Zoomed inline cheat sheet pushed Front left of scroll start: page={page_left:?} container={container_left:?}");
}
