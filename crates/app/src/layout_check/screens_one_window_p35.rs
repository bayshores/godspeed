//! One Window single-column Lesson, teacher-working disclosure, responsive 900 px / 640 px
//! breakpoints, Paper light theme, and Pick A space-colored dialog layout checks & visual
//! verification screenshots.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{load_arrival, play_for};
use super::rules::{self, Found};
use super::screens_deadlines::prepare_deadline_detail;
use super::screens_one_window::{PROB, one_window_snapshot, shows};
use super::screens_one_window_p2::{apply_zoom, assert_clean};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::motion::moment::Moment;
use crate::pages::lesson::Work;
use crate::pages::{Place, SpacePage};

fn apply_paper(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update(|cx| {
		crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx);
	});
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.render_frame(cx);
	})
	.unwrap();
	settle(cx, window);
}

#[test]
fn one_window_lesson_single_column_working_and_zoom_pass() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson(CHAT_ID.into()));
	let lesson = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(&mut cx, window);

	// Lesson top bar has compact `...` and `Files ⌘B`, and no legacy Sessions toggle.
	assert!(shows(&mut cx, window, ctl("head", "more")), "lesson crumb should show compact More button");
	assert!(shows(&mut cx, window, ctl("head", "file-tree")), "lesson top bar should show Files ⌘B");
	assert!(!shows(&mut cx, window, ctl("head", "sessions")), "legacy Sessions button must be removed");
	assert_clean(&mut cx, window, &frame, "ow3-01 lesson 1440");
	headless::picture(&mut cx, window, "ow3-01-lesson-1440");

	// 118% text zoom keeps lesson sheet and controls clean and unclipped.
	apply_zoom(&mut cx, window, 1.18);
	assert_clean(&mut cx, window, &frame, "ow3-03 lesson 118%");
	headless::picture(&mut cx, window, "ow3-03-lesson-118");
	apply_zoom(&mut cx, window, 1.0);

	// Teacher working state: question collapses to one disclosure bar, live steps show, Stop appears.
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			let work = Work {
				turn_live: true,
				cause: TurnCause::Answer,
				number: Some(2),
				opened: Moment::now(cx),
				writing: None,
				approvals: Vec::new(),
				reading: None,
				jobs: Vec::new(),
			};
			p.set_fixture_work(
				Some(work),
				vec![
					"Reading Lecture 04: Bayes' theorem.pdf".into(),
					"Checking your worked examples in Probability".into(),
				],
				cx,
			);
		});
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("lesson", "fold")), "collapsed question disclosure missing while working");
	assert!(shows(&mut cx, window, ctl("lesson", "stop")), "Stop key missing while teacher is working");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
	assert!(breaches.is_empty(), "ow3-02 lesson working 1440:\n{}", breaches.join("\n"));
	headless::picture(&mut cx, window, "ow3-02-lesson-working-1440");

	// Paper light theme on Lesson.
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.set_fixture_work(None, Vec::new(), cx);
		});
	});
	settle(&mut cx, window);
	apply_paper(&mut cx, window);
	assert_clean(&mut cx, window, &frame, "ow5-04 paper lesson 1440");
	headless::picture(&mut cx, window, "ow5-04-paper-lesson-1440");
}

#[test]
fn one_window_responsive_900_640_paper_and_pick_a_dialog_pass() {
	let now = clock::now_ms();
	let prob_place = Place::Space { id: PROB.into(), page: SpacePage::Progress };

	// 1. 900x900 dark Space: 2 columns (Files auto-folded), single-line top bar with Files ⌘B and Graph ⌘G.
	{
		let (mut cx, window, frame) = open_in(size(px(900.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), prob_place.clone());
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("ow-files", "add")), "left Files column should auto-fold at 900 px");
		assert!(shows(&mut cx, window, ctl("head", "file-tree")), "Files ⌘B should show at 900 px");
		assert!(shows(&mut cx, window, ctl("head", "space-graph")), "Graph ⌘G should show at 900 px");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "ow5-01 900 px Space asked frames at rest");
		let mut breaches = check_frame_rules(&mut cx, window, Width::Medium, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "ow5-01 space 900:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "ow5-01-space-900");

		// Reduced motion check on Files drawer toggle at 900 px.
		cx.update(|cx| cx.set_reduce_motion(true));
		click_and_settle(&mut cx, window, ctl("head", "file-tree"));
		assert!(cx.update(|cx| frame.read(cx).file_tree().read(cx).open), "Files ⌘B should open Quick File Tree drawer at 900 px");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced motion drawer toggle asked frames at rest");
	}

	// 2. 640x900 dark Space: 2-line top bar (square-only unlit spaces) + 1-column stack + horizontal featured card.
	{
		let (mut cx, window, frame) = open_in(size(px(640.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), prob_place.clone());
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "ow5-02 640 px Space asked frames at rest");
		let mut breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "ow5-02 space 640:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "ow5-02-space-640");
	}

	// 3. 1440x900 Paper light Space (3 columns, no 2px bottom accent lines).
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), prob_place.clone());
		settle(&mut cx, window);
		apply_paper(&mut cx, window);
		assert_clean(&mut cx, window, &frame, "ow5-03 paper space 1440");
		headless::picture(&mut cx, window, "ow5-03-paper-space-1440");
	}

	// 4. 1440x900 Paper light Deadline (whole window).
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Deadline("dl_mid".into()));
		prepare_deadline_detail(&mut cx, window, &frame);
		apply_paper(&mut cx, window);
		assert_clean(&mut cx, window, &frame, "ow5-05 paper deadline 1440");
		headless::picture(&mut cx, window, "ow5-05-paper-deadline-1440");
	}

	// 5. 1440x900 dark Edit space dialog (Pick A space-colored Save button + tonal Close space plate).
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(900.)), move |_| one_window_snapshot(now, 0, false, false), prob_place);
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("nav", &format!("space-more-{PROB}")));
		click_and_settle(&mut cx, window, ctl("menu", "edit-space"));
		assert!(shows(&mut cx, window, reg("dialog:space-dialog")), "Edit space dialog did not open");
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let card = rules::within(found, "reg:dialog:space-dialog");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Edit space dialog asked frames at rest");
		let breaches = [
			rules::inside_the_window(&card, viewport),
			rules::not_covered(&card),
			rules::no_text_cut_off(&card),
			rules::hollow_boxes(&card),
		]
		.concat();
		assert!(shows(&mut cx, window, ctl("space-dialog", "save")), "Edit space Save button missing");
		assert!(shows(&mut cx, window, ctl("space-dialog", "close-space")), "Edit space Close space button missing");
		assert!(breaches.is_empty(), "ow5-06 edit space dialog:\n{}", breaches.join("\n"));
		headless::picture(&mut cx, window, "ow5-06-edit-space-dialog-1440");
	}
}
