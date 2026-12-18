//! One Window "Things that open" layout gate, interaction checks, 118% text zoom checks, motion
//! checks, and visual verification screenshots:
//! 1. A file opened from the sidebar, in the pane beside the space's page
//!    (`ow2-01-file-opened-1440`, `ow2-01-file-opened-118`)
//! 2. Graph whole window (`ow2-03-graph-1440`) + file chip opens the file beside the space's page
//! 3. Deadline whole window (`ow2-04-deadline-1440`, `ow2-04-deadline-118`)
//! 4. Mock exam whole window (`ow2-05-mock-exam-1440`, `ow2-05-mock-exam-118`)
//! 5. The sidebar's motion (slides in, 0 frames at rest, reduced motion)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::PAGE_BYTES;
use super::screens_deadlines::prepare_deadline_detail;
use super::screens_graph::prepare_space_graph;
use super::screens_mock::prepare_running_text;
use super::screens_one_window::{PROB, one_window_snapshot, shows};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, hide_sidebar, open_in, settle, show_sidebar, sidebar_shown, tab_order};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::AppearanceSpec;
use crate::pages::{Place, SpacePage};
use crate::records::files::FilePreviewData;
use crate::view_state::PdfViewMode;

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
	let mut breaches = check_frame_rules(cx, window, Width::Wide);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	breaches.extend(tab_order::check_reach(cx, window, frame));
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	settle(cx, window);
}

fn seed_pdf_preview(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, file_id: &str, name: &str, page: usize, total: usize) {
	let target = SharedString::from(file_id.to_owned());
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

#[test]
fn one_window_phase_2_screens_interactions_zoom_and_motion() {
	let now = clock::now_ms();
	check_file_pane_screen_and_flows(now);
	check_graph_whole_window_and_file_chip(now);
	check_deadline_whole_window(now);
	check_mock_exam_whole_window(now);
	check_sidebar_motion(now);
	check_1280_file_pane_and_leave_reset(now);
}

fn check_file_pane_screen_and_flows(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);

	// A file pressed in the sidebar opens in the pane, and the sidebar beside the page stays.
	click_and_settle(&mut cx, window, ctl("sidebar", "file-f_l1"));
	cx.update(|cx| frame.update(cx, |f, cx| f.set_right_file_page(PROB.into(), 12, cx)));
	seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04: Conditional Probability and Bayes' Rule.pdf", 12, 31);
	settle(&mut cx, window);

	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place, "Opening a file must stay on Space");
	assert!(sidebar_shown(&mut cx, window), "Opening a file must leave the sidebar beside the page");
	assert!(shows(&mut cx, window, reg("ow-file:view")), "File pane missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "prev-page")), "PDF prev stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "next-page")), "PDF next stepper missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "view-mode")), "PDF View mode menu button missing");
	assert!(shows(&mut cx, window, ctl("ow-file", "reveal")), "Show in Finder button missing");
	assert!(shows(&mut cx, window, ctl("ow-right", "file-close")), "Close button missing");
	assert!(shows(&mut cx, window, ctl("study", "ask")), "The space's Ask box missing beside the file");
	// Single page is the default: only page 12 is rendered even though pages 1, 11, 12, 13 are cached.
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().pdf_view_mode), PdfViewMode::SinglePage);
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-12")), "Active PDF page 12 missing");
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-11")), "Single page mode must not render cached neighbor page 11");
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-13")), "Single page mode must not render cached neighbor page 13");
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-1440");
	headless::save_picture(&mut cx, window, "ow2-01-file-opened-1440");

	// Step PDF page forward and back in Single page mode: swaps displayed page in place.
	click_and_settle(&mut cx, window, ctl("ow-file", "next-page"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 13, "PDF next page did not advance");
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-13")), "PDF page 13 did not render after clicking Next");
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-12")), "Single page mode must replace page 12 instead of stacking");
	// Stepping to an uncached page (14) holds the currently viewable slide (13) until 14 finishes loading.
	click_and_settle(&mut cx, window, ctl("ow-file", "next-page"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 14, "PDF next page did not request page 14");
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-13")), "Single page mode must keep page 13 visible while uncached page 14 loads");
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-14")), "Uncached page 14 must not show before its image loads");
	click_and_settle(&mut cx, window, ctl("ow-file", "prev-page"));
	click_and_settle(&mut cx, window, ctl("ow-file", "prev-page"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 12, "PDF prev page did not step back");
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-12")), "PDF page 12 did not render after clicking Previous");
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-13")), "Single page mode must replace page 13 on Previous");

	// Clicking the page counter opens an inline numeric jump input; typing "11" + Enter jumps to page 11.
	click_and_settle(&mut cx, window, ctl("ow-file", "page-jump"));
	assert!(shows(&mut cx, window, ctl("ow-file", "page-jump-input")), "Page jump input did not open on click");
	cx.update_window(window, |_, window, cx| {
		window.press("1", cx);
		window.press("1", cx);
		window.press("enter", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 11, "Typing page 11 did not jump to page 11");
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-11")), "Page 11 did not render after page jump");
	assert!(shows(&mut cx, window, ctl("ow-file", "page-jump")), "Page jump input did not close after Enter");
	click_and_settle(&mut cx, window, ctl("ow-file", "next-page"));
	assert_eq!(cx.update(|cx| frame.read(cx).files().read(cx).preview_pdf_page), 12);

	// Check 118% text zoom in Single page mode.
	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-118");
	headless::save_picture(&mut cx, window, "ow2-01-file-opened-118");
	apply_zoom(&mut cx, window, 1.0);

	// Switch to Continuous mode via View menu and verify multi-page rendering + clean layout at 100% and 118%.
	click_and_settle(&mut cx, window, ctl("ow-file", "view-mode"));
	assert!(shows(&mut cx, window, ctl("menu", "ow-file-view-single")), "Single page menu option missing");
	assert!(shows(&mut cx, window, ctl("menu", "ow-file-view-continuous")), "Continuous menu option missing");
	click_and_settle(&mut cx, window, ctl("menu", "ow-file-view-continuous"));
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().pdf_view_mode), PdfViewMode::Continuous);
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-12")), "Continuous mode missing current page 12");
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-13")), "Continuous mode missing adjacent page 13");
	assert_clean(&mut cx, window, &frame, "ow2-file-continuous-1440");

	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-file-continuous-118");
	apply_zoom(&mut cx, window, 1.0);

	// Switch back to Single page via View menu.
	click_and_settle(&mut cx, window, ctl("ow-file", "view-mode"));
	click_and_settle(&mut cx, window, ctl("menu", "ow-file-view-single"));
	assert_eq!(cx.update(|cx| frame.read(cx).view_state().pdf_view_mode), PdfViewMode::SinglePage);
	assert!(shows(&mut cx, window, reg("ow-file:pdf-page-12")));
	assert!(!shows(&mut cx, window, reg("ow-file:pdf-page-13")));

	// Double-clicking a PDF slide enlarges it, and Esc closes the enlarged overlay.
	let slide_center = cx.update_window(window, |_, window, _| window.find(reg("ow-file:pdf-page-12")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: slide_center, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: slide_center, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("file-focus", "close")), "Double-clicking a PDF slide did not enlarge it");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("file-focus", "close")), "Esc did not close the enlarged PDF slide");

	// Closing by × gives the page its room back: the pane leaves first, still showing its file.
	cx.update_window(window, |_, window, cx| window.click(ctl("ow-right", "file-close"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(120));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(shows(&mut cx, window, reg("ow-file:view")), "the file pane vanished instead of leaving");
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).view_state().open_right_file(PROB).is_none()), "× did not close the file");
	assert!(!shows(&mut cx, window, reg("ow-file:view")), "File pane stayed after closing");
	assert!(shows(&mut cx, window, ctl("progress", "lesson")), "The space's page must stay");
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
	assert!(shows(&mut cx, window, ctl("head", "sidebar")), "Files ⌘B top-bar control missing on Graph");
	assert!(shows(&mut cx, window, ctl("graph", "study-topic")), "Study button missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "topic-note-open")), "Open in Obsidian plate missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "topic-build-facts")), "Build facts plate missing on Graph slip");
	assert!(shows(&mut cx, window, ctl("graph", "all-facts")), "All facts control missing in Graph status bar while zoomed");
	assert!(shows(&mut cx, window, ctl("graph", "whole-space")), "Whole space control missing in Graph status bar");
	assert_clean(&mut cx, window, &frame, "ow2-graph-1440");
	headless::save_picture(&mut cx, window, "ow2-03-graph-1440");

	// Clicking a file chip on the Graph slip opens that file in the pane beside the space's page.
	click_and_settle(&mut cx, window, ctl("graph", "topic-file-chip-0"));
	assert_eq!(
		cx.update(|cx| frame.read(cx).place()),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
		"Graph file chip must open the space's page"
	);
	assert!(shows(&mut cx, window, reg("ow-file:view")), "Graph file chip did not open the file in the pane");

	// Returning to Graph and clicking Graph ⌘G returns to Space landing.
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Progress });
}

fn check_deadline_whole_window(now: i64) {
	let dl_place = Place::Deadline("dl_mid".into());
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), dl_place);
	prepare_deadline_detail(&mut cx, window, &frame);
	settle(&mut cx, window);

	assert!(shows(&mut cx, window, ctl("head", "edit-deadline")), "Edit deadline word missing in top bar");
	assert!(shows(&mut cx, window, ctl("deadline", "study")), "Study button missing on Deadline");
	assert!(!shows(&mut cx, window, ctl("deadline", "mock-take")), "Take a mock button should not show on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "head-mark-done")), "Mark done plate missing on Deadline");
	assert!(shows(&mut cx, window, ctl("deadline", "covers-pick")), "Pick files plate missing on Deadline");
	assert_clean(&mut cx, window, &frame, "ow2-deadline-1440");
	headless::save_picture(&mut cx, window, "ow2-04-deadline-1440");

	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-deadline-118");
	headless::save_picture(&mut cx, window, "ow2-04-deadline-118");
	apply_zoom(&mut cx, window, 1.0);

	// The way back: the space's name, lit in the bar before the deadline's name, opens its page.
	click_and_settle(&mut cx, window, ctl("nav", &format!("space-{PROB}")));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Progress }, "the space's tab did not lead back from its deadline");
}

fn check_mock_exam_whole_window(now: i64) {
	let mock_place = Place::Mock { space: PROB.into(), mock: "mock_11223344".into() };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), mock_place);
	prepare_running_text(&mut cx, window, &frame);
	// Step to question 3, which has nothing written, so Next question is the lit key (Pick A space color).
	click_and_settle(&mut cx, window, ctl("mock", "q-3"));
	settle(&mut cx, window);

	assert!(!shows(&mut cx, window, reg("mock:bar")), "Legacy secondary exam_bar must be removed");
	assert!(!shows(&mut cx, window, ctl("head", "sidebar")), "Files ⌘B must stay hidden during a mock exam");
	assert!(shows(&mut cx, window, ctl("mock", "pause")), "Pause bar word missing in top bar");
	assert!(shows(&mut cx, window, ctl("mock", "end")), "End mock bar word missing in top bar");
	assert!(shows(&mut cx, window, reg("mock:pills")), "Question number pills missing");
	assert!(shows(&mut cx, window, ctl("mock", "next")), "Next question key missing");
	assert_clean(&mut cx, window, &frame, "ow2-mock-exam-1440");
	headless::save_picture(&mut cx, window, "ow2-05-mock-exam-1440");

	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow2-mock-exam-118");
	headless::save_picture(&mut cx, window, "ow2-05-mock-exam-118");
}

fn check_sidebar_motion(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the space's page asked for frames at rest");

	// Partway through its slide out the sidebar is still there, and gone once the slide ends.
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(60));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(sidebar_shown(&mut cx, window), "the sidebar vanished instead of sliding out");
	settle(&mut cx, window);
	assert!(!sidebar_shown(&mut cx, window), "the sidebar stayed after its key");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the closed sidebar asked for frames at rest");

	// Under Reduce motion it opens cleanly with 0 frames at rest.
	cx.update(|cx| cx.set_reduce_motion(true));
	click_and_settle(&mut cx, window, ctl("head", "sidebar"));
	assert!(sidebar_shown(&mut cx, window), "the sidebar did not open under Reduce motion");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the open sidebar asked for frames at rest");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place);
}

fn check_1280_file_pane_and_leave_reset(now: i64) {
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1280.), px(900.)), |_| one_window_snapshot(now, 4, true, false), prob_place.clone());
	settle(&mut cx, window);

	// A PDF fits the pane's fixed 368 pt beside the page without clipping. A file stands beside a
	// page 992 wide or wider, so the sidebar is closed for it.
	hide_sidebar(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(PROB.into(), "f_l1".into(), 12, false, cx)));
	seed_pdf_preview(&mut cx, &frame, "f_l1", "Lecture 04: Conditional Probability and Bayes' Rule.pdf", 12, 31);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("ow-file", "print")), "a PDF in the pane has no Print key");
	assert_clean(&mut cx, window, &frame, "ow2-file-opened-1280");
	headless::save_picture(&mut cx, window, "ow2-06-file-opened-1280");
	click_and_settle(&mut cx, window, ctl("ow-right", "file-close"));

	// The sidebar stays beside the space's Graph, and is there on the way back.
	show_sidebar(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window));
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	assert!(sidebar_shown(&mut cx, window), "the sidebar left the space's Graph");
	click_and_settle(&mut cx, window, ctl("head", "space-graph"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), prob_place);
	assert!(sidebar_shown(&mut cx, window), "the sidebar did not stay on the way back from the Graph");
	assert!(shows(&mut cx, window, ctl("progress", "lesson")), "the space's page did not show after returning from Graph");
}
