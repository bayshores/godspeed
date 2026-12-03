//! Headless Mac checks for the lesson head, inline rename, Lesson More menu, Lesson stats card,
//! Move/Delete/Skip/Discard dialogs, docked Document panel (with citation jump + width resize),
//! and docked Cheat sheet panel across all four widths.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, SharedString, point, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, PAGE_BYTES};
use super::lesson_views::load_arrival;
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, settle, tab_order, tab_to, views};
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY, DockPanelKind, LessonDocument};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::pages::lesson::{Block, Waits};
use crate::reading::SourceOpened;
use crate::records::lesson_panels::{LessonStatsData, SheetDeadline, SheetSection, SheetViewData};
use crate::records::lesson_sheets::{OpenProblem, ProblemPiece};

fn sample_documents() -> Vec<LessonDocument> {
	vec![
		LessonDocument {
			id: SharedString::from("f_slides"),
			name: SharedString::from("Week 6 slides"),
			path: Some(SharedString::from("Week 6 slides.pdf")),
			pdf: true,
			pages: Some(3),
			aspect: Some(1200. / 640.),
		},
		LessonDocument {
			id: SharedString::from("f_hw"),
			name: SharedString::from("Problem set 6"),
			path: Some(SharedString::from("Problem set 6.pdf")),
			pdf: true,
			pages: Some(2),
			aspect: Some(1200. / 640.),
		},
	]
}

fn sample_pages() -> HashMap<(SharedString, usize), Arc<[u8]>> {
	let bytes: Arc<[u8]> = Arc::from(PAGE_BYTES);
	HashMap::from([
		((SharedString::from("f_slides"), 1), bytes.clone()),
		((SharedString::from("f_slides"), 2), bytes.clone()),
		((SharedString::from("f_slides"), 3), bytes.clone()),
		((SharedString::from("f_hw"), 1), bytes.clone()),
		((SharedString::from("f_hw"), 2), bytes),
	])
}

fn sample_sheet_deadlines() -> Vec<SheetDeadline> {
	vec![
		SheetDeadline { id: SharedString::from("dl_mid"), name: SharedString::from("Midterm 1") },
		SheetDeadline { id: SharedString::from("dl_final"), name: SharedString::from("Final exam") },
	]
}

fn sample_sheet_view() -> SheetViewData {
	SheetViewData {
		deadline_id: SharedString::from("dl_mid"),
		deadline_name: SharedString::from("Midterm 1"),
		date: Some(SharedString::from("2026-12-10")),
		version_count: 2,
		rules: vec![
			SharedString::from("Include Bayes' rule and law of total probability with one screening example."),
			SharedString::from("Keep formulas compact in two columns with clear conditional notation."),
		],
		sections: vec![
			SheetSection {
				heading: SharedString::from("Bayes' rule"),
				body: SharedString::from("Flip conditionals with $P(D \\mid +) = \\frac{P(+ \\mid D)P(D)}{P(+)}$ where $P(+) = P(+ \\mid D)P(D) + P(+ \\mid \\neg D)P(\\neg D)$."),
			},
			SheetSection {
				heading: SharedString::from("Base-rate check"),
				body: SharedString::from("When the disease rate is $1\\%$ and sensitivity/specificity are $99\\%$, a positive test still yields $P(D \\mid +) \\approx 50\\%$."),
			},
		],
		running: false,
		error: None,
	}
}

fn sample_stats() -> LessonStatsData {
	LessonStatsData {
		replies: 6,
		context_tokens: Some(18_500.0),
		summarize_at: Some(40_000.0),
		providers: vec!["Claude Pro".to_owned()],
		covered_count: 10,
		total_messages: 12,
		extracting: false,
	}
}

fn seed_panels(cx: &mut HeadlessAppContext, frame: &gpui_kit::Entity<crate::frame::Frame>) -> gpui_kit::Entity<crate::pages::lesson::LessonPage> {
	let page = load_arrival(cx, frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_panels(sample_documents(), sample_pages(), sample_sheet_deadlines(), Some(sample_sheet_view()), sample_stats(), cx);
		});
	});
	page
}

/// Move holds until another space is picked. Tab reaches the group at its picked row, and Up moves
/// the pick round to "No space", the last row, as in a radio group.
fn pick_no_space_from_the_keys(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let group = cx.update_window(window, |_, window, _| {
		let group = window.find(gpui_kit::ElementId::Name("move-lesson:spaces".into()));
		(group.role(), group.label().map(str::to_owned))
	});
	assert_eq!(group.unwrap(), (Some(gpui_kit::Role::RadioGroup), Some("Space".to_owned())), "the rows are not one radio group named Space");
	let rows = cx.update_window(window, |_, window, _| (0..).take_while(|at| window.try_find(ctl("move-lesson", &format!("space-{at}"))).is_some()).count()).unwrap();
	let picked = cx.update_window(window, |_, window, _| (0..rows).find(|at| window.find(ctl("move-lesson", &format!("space-{at}"))).checked() == Some(true))).unwrap().expect("no row is picked");
	tab_to(cx, window, &ctl("move-lesson", &format!("space-{picked}")));
	cx.update_window(window, |_, window, cx| window.press("up", cx)).unwrap();
	settle(cx, window);
	let last = ctl("move-lesson", &format!("space-{}", rows - 1));
	let (checked, focused) = cx.update_window(window, |_, window, _| (window.find(last.clone()).checked(), window.find(last.clone()).focused())).unwrap();
	assert_eq!((checked, focused), (Some(true), Some(true)), "Up did not move the pick and the keys round to the last row");
	// With the keys, the row wears no fill: only its box is ringed, as Tauri's label is drawn.
	let row = cx.update_window(window, |_, window, _| window.find(last).bounds()).unwrap();
	let shot = headless::picture(cx, window, "lesson-move-lesson-1500");
	let card = *shot.image.get_pixel(((f32::from(row.right()) - 8.) * shot.scale) as u32, ((f32::from(row.bottom()) + 7.) * shot.scale) as u32);
	let blank = Bounds::from_corners(point(row.right() - px(120.), row.top() + px(2.)), point(row.right() - px(4.), row.bottom() - px(2.)));
	assert_eq!(headless::differing(&shot, blank, card, 3), 0, "the row with the keys wears a fill");
}

fn check_dialog_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str) {
	let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let card = rules::within(found, region);
	assert!(!card.is_empty(), "{region} did not draw");
	let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
	breaches.extend(tab_order::check_dialog_reach(cx, window, region));
	assert!(breaches.is_empty(), "{region} breaches:\n{}", breaches.join("\n"));
}

#[test]
pub(super) fn lesson_panels_head_more_and_docks_pass_at_all_four_widths() {
	check_inline_rename_and_more_dialogs();
	check_docks_citation_jump_and_resize_across_widths();
}

fn check_inline_rename_and_more_dialogs() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	settle(&mut cx, window);

	// 1. Inline rename via click -> Enter saves.
	click_in_sight(&mut cx, window, ctl("head", "title"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "rename-field")).is_some()).unwrap(), "rename field missing");
	cx.update_window(window, |_, window, cx| {
		window.input("Bayes and screening", cx);
		window.press("enter", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).title().as_ref().to_owned()), "Bayes and screening", "Enter did not save renamed title");
	assert!(!cx.update(|cx| page.read(cx).is_renaming()), "rename field stayed open after Enter");

	// 2. Inline rename via F2 -> Esc cancels without saving.
	cx.update_window(window, |_, window, cx| window.press("f2", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).is_renaming()), "F2 did not open inline rename");
	cx.update_window(window, |_, window, cx| {
		window.input("Discarded title", cx);
		window.press("escape", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| page.read(cx).is_renaming()), "Esc did not cancel inline rename");
	assert_eq!(cx.update(|cx| page.read(cx).title().as_ref().to_owned()), "Bayes and screening", "Esc modified title");

	// 3. Lesson More menu: Skip question first when a question waits + arrow walk + screenshot.
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "More menu missing");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "lesson-skip")).is_some()).unwrap(), "Skip question missing");
	cx.update_window(window, |_, window, cx| {
		window.press("down", cx);
		window.press("up", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "lesson-more-menu-1500");

	// 4. Lesson stats pop-up card.
	click_in_sight(&mut cx, window, ctl("menu", "lesson-stats"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("card:lesson-stats")).is_some()).unwrap(), "Lesson stats card missing");
	headless::picture(&mut cx, window, "lesson-stats-card-1500");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("card:lesson-stats")).is_none()).unwrap(), "Esc did not close stats card");

	// 5. Move to space dialog (Cancel leaves space unchanged).
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "lesson-move"));
	settle(&mut cx, window);
	pick_no_space_from_the_keys(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:move-lesson");
	click_in_sight(&mut cx, window, ctl("move-lesson", "cancel"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| page.read(cx).space().map(|s| s.as_ref().to_owned())).as_deref(), Some("spc_prob"));

	// 6. Delete lesson red danger dialog (Cancel changes nothing).
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "lesson-delete"));
	settle(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:lesson-delete");
	click_in_sight(&mut cx, window, ctl("lesson-delete", "cancel"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(CHAT_ID.into()));

	// 7. Open homework problem -> More shows Discard problem just above Delete.
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(
				Some(OpenProblem {
					tool_call_id: SharedString::from("p_1"),
					number: Some(SharedString::from("1")),
					statement: SharedString::from("Compute $P(D \\mid +)$."),
					part: None,
					piece: Some(ProblemPiece {
						file_id: SharedString::from("f_slides"),
						page: 1,
						crop: [0.05, 0.1, 0.95, 0.45],
						aspect: 1200. / 640.,
						bytes: Some(Arc::from(PAGE_BYTES)),
						caption: SharedString::from("Page 1"),
					}),
					choices: None,
					figure: None,
					sent_after_open: false,
				}),
				cx,
			);
		});
	});
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "lesson-discard")).is_some()).unwrap(), "Discard problem missing");
	let rows = cx.update(|cx| crate::kit::lesson::more::lesson_more_items(&page, cx).into_iter().map(|item| item.id.to_string()).collect::<Vec<_>>());
	assert_eq!(rows[rows.len() - 2..], ["lesson-discard", "lesson-delete"], "Discard problem sits just above Delete");
	click_in_sight(&mut cx, window, ctl("menu", "lesson-discard"));
	settle(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:lesson-discard");
	click_in_sight(&mut cx, window, ctl("lesson-discard", "cancel"));
	settle(&mut cx, window);
}

fn check_docks_citation_jump_and_resize_across_widths() {
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		settle(&mut cx, window);

		// Open Document panel via head toggle key.
		click_in_sight(&mut cx, window, ctl("head", "document"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("doc-panel", "close")).is_some()).unwrap(), "Document panel missing at {window_width}");
		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "Document panel breaches at {window_width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Document panel asks frames at rest ({window_width})");
		if window_width == 1500. {
			headless::picture(&mut cx, window, "lesson-document-dock-1500");
			// Tab to the pane handle and narrow it with Right arrow; verify persistence in view_state.
			cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
			tab_to(&mut cx, window, &ctl("doc-panel", "resize"));
			cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
			settle(&mut cx, window);
			let saved = cx.update(|cx| frame.read(cx).view_state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 960.));
			assert!(saved.is_some(), "resizing lesson dock did not persist width in view_state");
		}

		// Swap directly to Cheat sheet panel (closes Document).
		click_in_sight(&mut cx, window, ctl("head", "cheat-sheet"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("sheet-panel", "close")).is_some()).unwrap(), "Cheat sheet panel missing at {window_width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("doc-panel", "close")).is_none()).unwrap(), "Document panel stayed open after swapping to Cheat sheet");
		let sheet_breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(sheet_breaches.is_empty(), "Cheat sheet panel breaches at {window_width}:\n{}", sheet_breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Cheat sheet panel asks frames at rest ({window_width})");
		if window_width == 1500. {
			headless::picture(&mut cx, window, "lesson-cheat-sheet-dock-1500");
		}

		// Emitting SourceOpened from a TeacherText passage opens Document panel on the cited page.
		cx.update(|cx| {
			let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
			if let Some(passage) = passage {
				passage.update(cx, |_, cx| cx.emit(SourceOpened("Week 6 slides.pdf, p. 2".to_owned())));
			}
		});
		settle(&mut cx, window);
		let (active_dock, doc_page) = cx.update(|cx| {
			let p = page.read(cx);
			(p.panels.active_dock(), p.panels.doc_page)
		});
		assert_eq!(active_dock, Some(DockPanelKind::Document), "citation click did not open Document panel at {window_width}");
		assert_eq!(doc_page, 2, "citation click did not jump to cited page 2 at {window_width}");
	}
}

/// With the Document panel docked at its narrowest, the lesson room is its narrowest (about 490
/// points: a room of 820 less the panel's 320 and its gap). "Whole problem" shows exactly when the
/// folded excerpt cuts the part as drawn: a part of 191 characters fills its four lines there, and
/// one of 205 wraps to five, though at 56 characters a line it would be guessed to fit.
#[test]
fn whole_problem_shows_when_the_drawn_part_is_taller_than_the_folded_excerpt() {
	let width = 880.;
	let short = "(a) A ball is thrown straight up from a balcony twenty meters above the ground at fifteen meters per second; find when it reaches its highest point, how high that is, and when it lands below.";
	let long = "(a) A ball is thrown straight up from a balcony twenty meters above the ground at fifteen meters per second; find when it reaches its highest point, how high that is, and when it lands, with g as 9.8 m/s².";
	for (part, cut) in [(short, false), (long, true)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		let problem = OpenProblem { tool_call_id: SharedString::from("p_long_part"), number: Some(SharedString::from("1")), statement: SharedString::from(part), part: Some(SharedString::from("a")), piece: None, choices: None, figure: None, sent_after_open: true };
		cx.update(|cx| page.update(cx, |page, cx| page.set_fixture_open_problem(Some(problem), cx)));
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, ctl("head", "document"));
		settle(&mut cx, window);
		let (strip, excerpt, key) = cx
			.update_window(window, |_, window, _| {
				(window.find(reg("lesson:problem-strip")).bounds(), window.find(reg("clip:lesson:problem-excerpt")).bounds(), window.try_find(ctl("lesson", "turn-whole")).is_some())
			})
			.unwrap();
		headless::picture(&mut cx, window, &format!("strip-part-{}-beside-document", part.len()));
		assert!(strip.size.width < px(480.), "the lesson room is at its narrowest beside the Document panel: the strip is {:?} wide", strip.size.width);
		assert_eq!(key, cut, "a part of {} characters in an excerpt {:?} tall: \"Whole problem\" shows only when the excerpt cuts it", part.len(), excerpt.size.height);
		let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::of(px(width)), false);
		assert!(breaches.is_empty(), "{}", breaches.join("\n"));
	}
}
