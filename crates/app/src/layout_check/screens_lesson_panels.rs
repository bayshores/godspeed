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
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::pages::lesson::{Block, Waits};
use crate::reading::SourceOpened;
use crate::records::lesson_panels::{LessonStatsData, SheetDeadline, SheetSection, SheetViewData};
use crate::records::lesson_sheets::{OpenProblem, ProblemPiece};
use crate::view_state::RightTab;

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
	// The dialog's glass shades a little from its top to its foot, so a fill is a lift past that.
	assert_eq!(headless::differing(&shot, blank, card, 12), 0, "the row with the keys wears a fill");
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

	// 3. Lesson More menu: Skip lives on the in-stream check card (not More) + arrow walk + screenshot.
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "skip")).is_some()).unwrap(), "in-stream check card Skip button missing");
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "More menu missing");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "lesson-skip")).is_none()).unwrap(), "Skip question should not duplicate in More menu");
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
	let cases = [
		(WIDTHS[0].0, WIDTHS[0].1),
		(880., crate::look::compose::Width::of(px(880.))),
		(WIDTHS[1].0, WIDTHS[1].1),
		(WIDTHS[2].0, WIDTHS[2].1),
		(WIDTHS[3].0, WIDTHS[3].1),
	];
	for (window_width, expected_width) in cases {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		settle(&mut cx, window);

		if window_width < TWO_COL_AT {
			// Narrow (< 960 pt): Document and Cheat sheet open in the docked lesson panel.
			click_in_sight(&mut cx, window, ctl("head", "document"));
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("doc-panel", "close")).is_some()).unwrap(), "Document panel missing at {window_width}");
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "Document panel breaches at {window_width}:\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Document panel asks frames at rest ({window_width})");
			if (window_width - 880.).abs() < 1. {
				headless::picture(&mut cx, window, "lesson-document-dock-880");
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
			if (window_width - 880.).abs() < 1. {
				headless::picture(&mut cx, window, "lesson-cheat-sheet-dock-880");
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
		} else {
			// Wide (>= 960 pt) Space chat: top-bar Document word is omitted because File lives in
			// the right switcher; clicking a citation opens the right File tab directly.
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "document")).is_none()).unwrap(), "wide Space chat should omit top-bar Document word at {window_width}");
			cx.update(|cx| {
				let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
				if let Some(passage) = passage {
					passage.update(cx, |_, cx| cx.emit(SourceOpened("Week 6 slides.pdf, p. 1".to_owned())));
				}
			});
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::File, "citation did not open right File tab at {window_width}");
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap(), "right File viewer missing at {window_width}");
			let breaches = check_frame_rules(&mut cx, window, expected_width, false);
			assert!(breaches.is_empty(), "right File tab breaches at {window_width}:\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "right File tab asks frames at rest ({window_width})");
			if (window_width - 1500.).abs() < 1. {
				headless::picture(&mut cx, window, "lesson-right-file-1500");
			}

			// Emitting SourceOpened from a TeacherText passage jumps the right-column File tab to page 2.
			cx.update(|cx| {
				let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
				if let Some(passage) = passage {
					passage.update(cx, |_, cx| cx.emit(SourceOpened("Week 6 slides.pdf, p. 2".to_owned())));
				}
			});
			settle(&mut cx, window);
			let (tab, open_page) = cx.update(|cx| {
				let vs = frame.read(cx).view_state();
				(vs.right_tab("spc_prob"), vs.open_right_file("spc_prob").map(|f| f.page))
			});
			assert_eq!(tab, RightTab::File, "citation click did not select right File tab at {window_width}");
			assert_eq!(open_page, Some(2), "citation click did not jump right File tab to page 2 at {window_width}");
		}
	}
}

/// With the Document panel docked at its narrowest, the lesson room is its narrowest (about 490
/// points: a room of 820 less the panel's 320 and its gap). "Whole problem" shows exactly when the
/// folded excerpt cuts the part as drawn: a part of 191 characters fills its four lines there, and
/// one of 205 wraps to five, though at 56 characters a line it would be guessed to fit.
#[test]
fn whole_problem_shows_when_the_drawn_part_is_taller_than_the_folded_excerpt() {
	let width = 880.;
	let short = "(a) A ball is thrown straight up from a balcony twenty meters above the ground at fifteen meters per second; find when it reaches its highest point.";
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

fn portrait_hw_fixture() -> (Arc<[u8]>, Arc<[u8]>) {
	use std::io::Cursor;
	use image::{ImageFormat, Rgba, RgbaImage};

	// Portrait US Letter page (612x792) with crisp dark problem bars at y=[0.28..0.48], x=[0.08..0.92]
	// and a cropped PNG of just that band (514x158, aspect ~3.25) carrying the whole page's aspect
	// in `ProblemPiece::aspect` (matching what `gs-pdf` sends).
	let mut full_page = RgbaImage::from_pixel(612, 792, Rgba([255, 255, 255, 255]));
	for y in 222..380 {
		for x in 49..563 {
			if (y - 222) % 24 < 8 {
				full_page.put_pixel(x, y, Rgba([20, 20, 20, 255]));
			}
		}
	}
	let mut full_bytes = Vec::new();
	full_page.write_to(&mut Cursor::new(&mut full_bytes), ImageFormat::Png).unwrap();
	let crop_img = image::imageops::crop_imm(&full_page, 49, 222, 514, 158).to_image();
	let mut crop_bytes = Vec::new();
	crop_img.write_to(&mut Cursor::new(&mut crop_bytes), ImageFormat::Png).unwrap();
	(Arc::from(full_bytes), Arc::from(crop_bytes))
}

#[test]
fn homework_pdf_problem_doc_panel_and_folded_strip_render_cleanly() {
	let (full_arc, crop_arc) = portrait_hw_fixture();

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let docs = vec![LessonDocument {
		id: SharedString::from("f_hw_portrait"),
		name: SharedString::from("HW 3 Portrait"),
		path: Some(SharedString::from("HW 3.pdf")),
		pdf: true,
		pages: Some(2),
		aspect: Some(612.0 / 792.0),
	}];
	let pages = HashMap::from([
		((SharedString::from("f_hw_portrait"), 1), full_arc.clone()),
		((SharedString::from("f_hw_portrait"), 2), full_arc.clone()),
	]);
	let make_problem = |sent_after_open: bool| OpenProblem {
		tool_call_id: SharedString::from("p_crop"),
		number: Some(SharedString::from("1")),
		statement: SharedString::from("Problem 1 statement."),
		part: None,
		piece: Some(ProblemPiece {
			file_id: SharedString::from("f_hw_portrait"),
			page: 1,
			crop: [49.0 / 612.0, 222.0 / 792.0, 563.0 / 612.0, 380.0 / 792.0],
			aspect: 612.0 / 792.0,
			bytes: Some(crop_arc.clone()),
			caption: SharedString::from("Page 1"),
		}),
		choices: None,
		figure: None,
		sent_after_open,
	};
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_panels(docs, pages, sample_sheet_deadlines(), Some(sample_sheet_view()), sample_stats(), cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(make_problem(false)), cx);
		});
	});
	settle(&mut cx, window);

	// 1. Wide mode (1500): cropped image uses its natural ~3.25 ratio, top bar omits Document,
	// and opening the source opens the right File tab cleanly beside the problem.
	let wide_img = cx.update_window(window, |_, window, _| window.find(reg("lesson:problem-piece-image")).bounds()).unwrap();
	let wide_pic = headless::picture(&mut cx, window, "hw-wide-card-1500");
	assert!(wide_img.size.width > wide_img.size.height * 2.5, "wide problem piece kept page aspect: {wide_img:?}");
	assert!(headless::ink_in(&wide_pic, wide_img) > 500, "wide problem piece rendered blank");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "document")).is_none()).unwrap(), "wide Space chat should omit top-bar Document word");
	cx.update(|cx| page.update(cx, |page, cx| page.open_source("HW 3 Portrait, p. 1", cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap(), "wide source open did not open right File tab");
	let wide_open_breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(wide_open_breaches.is_empty(), "wide open problem + right File tab breaches:\n{}", wide_open_breaches.join("\n"));

	// 2. Narrow side-by-side doc_panel mode (880 < TWO_COL_AT): open strip + portrait doc-panel:page-1.
	let (mut cx_d, win_d, frame_d) = open_in(size(px(880.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page_d = load_arrival(&mut cx_d, &frame_d);
	let docs_d = vec![LessonDocument {
		id: SharedString::from("f_hw_portrait"),
		name: SharedString::from("HW 3 Portrait"),
		path: Some(SharedString::from("HW 3.pdf")),
		pdf: true,
		pages: Some(2),
		aspect: Some(612.0 / 792.0),
	}];
	let pages_d = HashMap::from([
		((SharedString::from("f_hw_portrait"), 1), full_arc.clone()),
		((SharedString::from("f_hw_portrait"), 2), full_arc),
	]);
	cx_d.update(|cx| {
		page_d.update(cx, |page, cx| {
			page.set_fixture_panels(docs_d, pages_d, sample_sheet_deadlines(), Some(sample_sheet_view()), sample_stats(), cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(make_problem(false)), cx);
		});
	});
	settle(&mut cx_d, win_d);
	click_in_sight(&mut cx_d, win_d, ctl("head", "document"));
	settle(&mut cx_d, win_d);
	let (strip_img, doc_page1) = cx_d
		.update_window(win_d, |_, window, _| (window.find(reg("lesson:problem-piece-image")).bounds(), window.find(reg("doc-panel:page-1")).bounds()))
		.unwrap();
	let open_pic = headless::picture(&mut cx_d, win_d, "hw-doc-strip-open-880");
	assert!(strip_img.size.width > strip_img.size.height * 2.5, "strip problem piece stretched vertically: {strip_img:?}");
	assert!(headless::ink_in(&open_pic, strip_img) > 500, "strip problem piece rendered blank when Document panel opened");
	let page_ratio = f32::from(doc_page1.size.height) / f32::from(doc_page1.size.width).max(1.0);
	assert!((page_ratio - 792.0 / 612.0).abs() < 0.08, "doc-panel:page-1 shrank out of portrait aspect (ratio {page_ratio:.2}, bounds {doc_page1:?})");
	let open_breaches = check_frame_rules(&mut cx_d, win_d, crate::look::compose::Width::of(px(880.)), false);
	assert!(open_breaches.is_empty(), "open strip + doc panel breaches:\n{}", open_breaches.join("\n"));

	// 3. Folded strip mode (`sent_after_open = true`) beside Document panel still draws crisp ink.
	cx_d.update(|cx| page_d.update(cx, |p, cx| p.set_fixture_open_problem(Some(make_problem(true)), cx)));
	settle(&mut cx_d, win_d);
	let folded_strip = cx_d.update_window(win_d, |_, window, _| window.find(reg("lesson:problem-strip")).bounds()).unwrap();
	let folded_img = cx_d.update_window(win_d, |_, window, _| window.find(reg("lesson:problem-piece-image")).bounds()).unwrap();
	let visible_crop = folded_img.intersect(&folded_strip);
	let folded_pic = headless::picture(&mut cx_d, win_d, "hw-doc-strip-folded-880");
	assert!(visible_crop.size.height >= px(40.), "folded strip hid the cropped problem image: {visible_crop:?}");
	assert!(headless::ink_in(&folded_pic, visible_crop) > 500, "folded strip problem piece rendered blank");
}

#[test]
fn collapsed_answered_matrix_and_svg_right_edge_render_unclipped() {
	use crate::derive::lesson::Verdict;
	use crate::pages::lesson::AnsweredBlock;
	use crate::records::lesson_sheets::VisualFigure;

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let svg_clip = r##"<svg width="360" height="140" viewBox="0 0 360 140" xmlns="http://www.w3.org/2000/svg"><line x1="20" y1="70" x2="260" y2="70" stroke="var(--ink)" stroke-width="2"/><text x="245" y="75" font-size="16" fill="var(--ink)">E₃ = span{(-1, 1), (2, 0)}</text></svg>"##;
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(None, cx);
			let blocks = std::rc::Rc::make_mut(&mut page.blocks);
			blocks.clear();
			blocks.push(Block::Answered(AnsweredBlock {
				tool_call_id: SharedString::from("q_mat"),
				question: SharedString::from(r"Find the eigenvalues of $A = \begin{pmatrix} 4 & 1 \\ -1 & 2 \end{pmatrix}$."),
				options: Vec::new(),
				answer_text: Some(SharedString::from(r"$\lambda = 3$")),
				right_text: None,
				typed_answer: None,
				typed_right: None,
				dont_know: false,
				verdict: Some(Verdict::Right),
				thinking: None,
			}));
			blocks.push(Block::Visual(VisualFigure {
				tool_call_id: SharedString::from("v_clip"),
				svg: SharedString::from(svg_clip),
				failed: None,
			}));
		});
	});
	settle(&mut cx, window);
	let (row_b, clip_b, fig_b, math_boxes) = cx
		.update_window(window, |_, window, _| {
			let row = window.find(reg("lesson:answered-0")).bounds();
			let clip = window.find(reg("clip:lesson:answered-0-q")).bounds();
			let fig = window.find(reg("lesson:visual-1-image")).bounds();
			let maths: Vec<_> = window
				.elements()
				.into_iter()
				.filter(|el| el.path().last().is_some_and(|id| id.to_string() == "txt:math"))
				.map(|el| el.bounds())
				.filter(|b| b.top() >= row.top() - px(4.) && b.bottom() <= row.bottom() + px(24.) && b.left() < clip.right())
				.collect();
			(row, clip, fig, maths)
		})
		.unwrap();
	let _ = headless::picture(&mut cx, window, "matrix-and-svg-unclipped-1500");
	assert!(!math_boxes.is_empty(), "expected at least one inline math box in collapsed answered row");
	for mb in &math_boxes {
		assert!(mb.top() >= clip_b.top() - px(1.) && mb.bottom() <= clip_b.bottom() + px(1.), "collapsed matrix {mb:?} clipped vertically by {clip_b:?}");
		assert!(mb.top() >= row_b.top() - px(1.) && mb.bottom() <= row_b.bottom() + px(1.), "collapsed matrix {mb:?} overflowed row {row_b:?}");
	}
	assert!(fig_b.size.width > px(360.), "teacher SVG with right-edge label did not expand beyond 360px: {fig_b:?}");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(breaches.is_empty(), "matrix + SVG lesson breaches:\n{}", breaches.join("\n"));
}
