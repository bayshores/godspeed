//! Headless regression tests for workspace chat edge cases:
//! narrow-window citation/Document routing, an unsorted chat's PDF dock routing, synchronous draft
//! persistence on rapid chat switch, Space-switch filter
//! clearing + whitespace Clear button, + New chat / Cmd+N composer focus, optimistic Skipped check
//! glide continuity, single BrightKey with inline Quick check, and FilesPage cleanup on leave.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::Focusable as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, ScrollHandle, SharedString, point, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use super::lesson_fixture::{CHAT_ID, PAGE_BYTES, choice_question, file_mark, plain_chat_record, typed_question};
use super::screens_chat_first_shots::{SLIDE_FILE, bounds_of, has_ancestor, open_space_chat};
use super::screens_one_window::{OS, PROB, one_window_snapshot, shows};
use super::scroll_glides::{bounds, cite, wheel};
use super::{click_and_settle, frames_asked_at_rest, max_channel_diff, open_in, resize, sample_pixel, settle};
use crate::derive::lesson::Verdict;
use crate::derive::lesson_dock::LessonDocument;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::motion::moment::Moment;
use crate::pages::lesson::{Block, LessonPage, Work};
use crate::pages::{Place, SpacePage};
use crate::reading::SourceOpened;
use crate::reading::cite::Source;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::records::lesson::{ChoiceOption, PendingQuestion, QuestionKind};
use crate::records::lesson_questions::ChoiceSpec;
use crate::view_state::RightTab;

pub(super) fn quick_check_question(multi: bool) -> PendingQuestion {
	PendingQuestion {
		tool_call_id: if multi { "qc_multi" } else { "qc_single" }.into(),
		opener_call_id: None,
		question: "Which statement about Bayes' rule holds?".into(),
		kind: QuestionKind::MultiChoice(Box::new(ChoiceSpec {
			choices: vec![
				ChoiceOption { label: "Base rate matters".into(), value: "a".into() },
				ChoiceOption { label: "Likelihood alone suffices".into(), value: "b".into() },
			],
			descriptions: vec![None, None],
			right: vec![0],
			multi,
			allow_other: false,
			show_confidence: false,
			details: None,
			tag: "Review",
			tool: "review",
			question_type: None,
			explanation: Some("Posterior depends on both prior and likelihood.".into()),
			review_of: None,
			review_topic: Some("Bayes' rule".into()),
			review_raw: None,
		})),
	}
}

/// How much lighter than its panel beside it the lesson tile's face is, in levels: at rest it wears
/// the lesson glass, quieted a plain tile's. The panel is read halfway across its padding, as the
/// padding is narrower than the room a ring takes.
fn tile_lift(cx: &mut gpui_kit::HeadlessAppContext, window: gpui_kit::AnyWindowHandle, tag: &str) -> i32 {
	let bounds = bounds_of(cx, window, ctl("progress", "lesson")).expect("the lesson tile is drawn");
	let panel = bounds_of(cx, window, reg("progress:panel")).expect("the space's panel is drawn");
	let pic = headless::picture(cx, window, tag);
	let level = |x: f32, y: f32| {
		let [r, g, b, _] = pic.image.get_pixel(((x * pic.scale).round() as u32).min(pic.image.width() - 1), ((y * pic.scale).round() as u32).min(pic.image.height() - 1)).0;
		(i32::from(r) + i32::from(g) + i32::from(b)) / 3
	};
	let y = f32::from(bounds.center().y);
	level(f32::from(bounds.left()) + 6., y) - level(f32::from(panel.left() + bounds.left()) / 2., y)
}

#[test]
fn a_narrow_window_routes_citations_and_document_to_dock() {
	let now = clock::now_ms();
	// Under 960 pt the space chat has no right column, so a citation opens the docked Document panel.
	let (mut cx, window, frame) = open_space_chat(900., 900., now, None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.panels.doc_pages.insert((SLIDE_FILE.into(), 2), Arc::from(PAGE_BYTES));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(!cx.update(|cx| lesson.read(cx).in_wide_workspace.get()), "a narrow window must set in_wide_workspace = false");
	assert!(shows(&mut cx, window, ctl("head", "document")), "a narrow Space chat must show the top bar's Document button");

	// Citation click opens the chat's docked Document panel at page 2 (not a hidden right column).
	cx.update(|cx| {
		let passage = lesson.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
		if let Some(passage) = passage {
			passage.update(cx, |_, cx| cx.emit(SourceOpened(file_mark(SLIDE_FILE, "p. 2", "Lecture 04 Slides.pdf"))));
		}
	});
	settle(&mut cx, window);
	let (dock, page) = cx.update(|cx| {
		let p = lesson.read(cx);
		(p.panels.document_open(), p.panels.doc_page)
	});
	assert!(dock, "a citation in a narrow window must open the Document dock");
	assert_eq!(page, 2, "a citation in a narrow window must jump to page 2");
}

/// The marks name a lecture and the notes by their ids, under another file's name and an old one: the
/// id decides, and any kind of file opens beside the chat.
#[test]
fn a_mark_opens_the_file_of_its_id_beside_the_chat_whatever_its_kind_or_name() {
	let (mut cx, _, frame) = open_space_chat(1440., 900., clock::now_ms(), None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	for (mark, file_id, page) in [
		(file_mark("f_l2", "p. 3", "Lecture 04: Conditional Probability and Bayes' Rule.pdf"), "f_l2", 3),
		(file_mark("f_n1", "lines 1\u{2013}22", "Old notes.md"), "f_n1", 1),
	] {
		cite(&mut cx, &lesson, mark);
		cx.run_until_parked();
		let (place, tab, open) = cx.update(|cx| {
			let frame = frame.read(cx);
			let view = frame.view_state();
			(frame.place(), view.right_tab(PROB), view.open_right_file(PROB).map(|file| (file.file_id.clone(), file.page)))
		});
		assert_eq!(place, Place::SavedLesson(CHAT_ID.into()), "the mark of {file_id} left the chat");
		assert_eq!(tab, RightTab::File, "the mark of {file_id} did not show the File tab");
		assert_eq!(open, Some((file_id.into(), page)), "the mark opened another file or page");
	}
}

/// A page cited while the window is wide opens in the right column. Once the window is too narrow
/// for the column, the Document panel opens at that page, not at the top under that page's number.
/// A cited file the lesson does not hold leaves the panel's own page alone.
#[test]
fn the_document_panel_opens_at_the_page_cited_while_the_window_was_wide() {
	let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	assert!(cx.update(|cx| lesson.read(cx).in_wide_workspace.get()), "the window has no room for the right column");
	cite(&mut cx, &lesson, file_mark(SLIDE_FILE, "p. 20", "Lecture 04 Slides.pdf"));
	settle(&mut cx, window);
	cite(&mut cx, &lesson, file_mark("f_l2", "p. 3", "Lecture 03: Independence and Counting.pdf"));
	settle(&mut cx, window);
	let (picked, page) = cx.update(|cx| {
		let panels = &lesson.read(cx).panels;
		(panels.picked_doc_id.clone(), panels.doc_page)
	});
	assert_eq!((picked.as_deref(), page), (Some(SLIDE_FILE), 20), "another file's page became the lesson's document's");

	resize(&mut cx, window, size(px(900.), px(900.)));
	settle(&mut cx, window);
	cx.update(|cx| lesson.update(cx, |p, cx| p.toggle_document(cx)));
	settle(&mut cx, window);
	let (scroll, page) = cx.update(|cx| {
		let panels = &lesson.read(cx).panels;
		(panels.doc_scroll.clone(), panels.doc_page)
	});
	let from_top = f32::from(bounds(&mut cx, window, reg("doc-panel:page-20")).top() - scroll.bounds().top());
	assert_eq!(page, 20, "the panel names another page than the cited one");
	assert!((0. ..40.).contains(&from_top), "page 20 is not at the panel's top: it is {from_top} from it");
}

/// A mark of the slides' page 12 that quotes words from it.
fn quoting_mark() -> Source {
	Source::File { file_id: SLIDE_FILE.into(), range: "p. 12".into(), name: "Lecture 04 Slides.pdf".into(), quote: Some("healthy positives outnumber".into()) }
}

/// How much the middle of the quoted words changes on the drawn `page` once they are found there.
fn marker_change(cx: &mut HeadlessAppContext, window: AnyWindowHandle, lesson: &Entity<LessonPage>, page: ElementId) -> u8 {
	let before = headless::capture(cx, window);
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			assert!(p.panels.quoted.is_some(), "the quoted words did not reach the opened page");
			p.quoted_words_found(vec![[0.25, 0.4, 0.5, 0.1]], cx);
		});
	});
	settle(cx, window);
	let after = headless::capture(cx, window);
	let at = bounds(cx, window, page);
	let (x, y) = (at.left() + at.size.width * 0.5, at.top() + at.size.height * 0.45);
	max_channel_diff(sample_pixel(&before, x, y), sample_pixel(&after, x, y))
}

/// Finds the quoted words near the foot of `page`, a sheet several times as tall as `scroll`'s view,
/// and says whether they came into its sight.
fn found_at_the_foot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, lesson: &Entity<LessonPage>, scroll: &ScrollHandle, page: ElementId) -> bool {
	let sheet = bounds(cx, window, page.clone());
	assert!(sheet.size.height > scroll.bounds().size.height * 1.5, "the page fits its view: {sheet:?} in {:?}", scroll.bounds());
	cx.update(|cx| lesson.update(cx, |p, cx| p.quoted_words_found(vec![[0.1, 0.8, 0.5, 0.02], [0.1, 0.83, 0.3, 0.02]], cx)));
	settle(cx, window);
	assert_eq!(frames_asked_at_rest(cx, window), 0, "the found words ask for frames at rest");
	let (sheet, view) = (bounds(cx, window, page), scroll.bounds());
	sheet.top() + sheet.size.height * 0.8 >= view.top() && sheet.top() + sheet.size.height * 0.85 <= view.bottom()
}

/// How the learner moves the view before the quoted words are found.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moved {
	Not,
	Wheel,
	Scrollbar,
}

/// Moves `scroll`'s view a little down its page.
fn move_a_little(cx: &mut HeadlessAppContext, window: AnyWindowHandle, scroll: &ScrollHandle, moved: Moved) {
	match moved {
		Moved::Not => return,
		Moved::Wheel => wheel(cx, window, scroll.bounds().center(), -20.),
		// A dragged scrollbar tells nobody: it moves the handle and has the window drawn.
		Moved::Scrollbar => {
			scroll.set_offset(scroll.offset() - point(px(0.), px(20.)));
			cx.update_window(window, |_, window, _| window.refresh()).unwrap();
		}
	}
	settle(cx, window);
}

/// The words are found after their page opened, so a long page would stay at its top without them.
#[test]
fn a_long_page_in_the_file_tab_goes_on_to_the_words_a_mark_quotes_unless_the_learner_scrolled() {
	let mut tall = Vec::new();
	image::RgbImage::from_pixel(100, 400, image::Rgb([250; 3])).write_to(&mut std::io::Cursor::new(&mut tall), image::ImageFormat::Png).unwrap();
	let tall: Arc<[u8]> = tall.into();
	for moved in [Moved::Not, Moved::Wheel, Moved::Scrollbar] {
		let (mut cx, window, frame) = open_space_chat(1440., 600., clock::now_ms(), None);
		let (lesson, files) = cx.update(|cx| (frame.read(cx).lesson().clone(), frame.read(cx).files().clone()));
		cite(&mut cx, &lesson, quoting_mark());
		cx.update(|cx| {
			files.update(cx, |files, cx| {
				let long = FilePreviewData::Pdf { name: "Lecture 04 Slides.pdf".into(), page_count: 31, aspect: 0.25 };
				let page = ((SharedString::from(SLIDE_FILE), 12), tall.clone());
				files.set_preview_fixture(PROB.into(), SLIDE_FILE.into(), long, 12, HashMap::from([page]), cx);
			});
		});
		settle(&mut cx, window);
		let scroll = cx.update(|cx| frame.read(cx).progress().read(cx).file_place.scroll.clone());
		move_a_little(&mut cx, window, &scroll, moved);
		let came = found_at_the_foot(&mut cx, window, &lesson, &scroll, reg("ow-file:pdf-page-12"));
		assert_eq!(came, moved == Moved::Not, "moved by the learner first: {moved:?}");
	}
}

#[test]
fn a_long_page_in_the_document_panel_goes_on_to_the_words_a_mark_quotes_unless_the_learner_scrolled() {
	for moved in [Moved::Not, Moved::Wheel, Moved::Scrollbar] {
		let (mut cx, window, frame) = open_space_chat(900., 600., clock::now_ms(), None);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| {
			lesson.update(cx, |p, _| {
				p.panels.documents.iter_mut().find(|doc| doc.id == SLIDE_FILE).expect("the slides are a document").aspects = Some([0.25; 31].into());
			});
		});
		cite(&mut cx, &lesson, quoting_mark());
		settle(&mut cx, window);
		let scroll = cx.update(|cx| lesson.read(cx).panels.doc_scroll.clone());
		move_a_little(&mut cx, window, &scroll, moved);
		let came = found_at_the_foot(&mut cx, window, &lesson, &scroll, reg("doc-panel:page-12"));
		assert_eq!(came, moved == Moved::Not, "moved by the learner first: {moved:?}");
	}
}

#[test]
fn the_words_a_mark_quotes_are_marked_in_the_file_tab_until_something_else_opens() {
	let (mut cx, window, frame) = open_space_chat(1440., 900., clock::now_ms(), None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cite(&mut cx, &lesson, quoting_mark());
	settle(&mut cx, window);
	let change = marker_change(&mut cx, window, &lesson, reg("ow-file:pdf-page-12"));
	assert!(change >= 12, "the quoted words are not marked in the File tab ({change})");

	let marked = |cx: &mut HeadlessAppContext| cx.update(|cx| lesson.read(cx).panels.quoted.is_some());
	cite(&mut cx, &lesson, file_mark(SLIDE_FILE, "p. 12", "Lecture 04 Slides.pdf"));
	assert!(!marked(&mut cx), "a mark that quotes nothing kept the last mark's words");
	cite(&mut cx, &lesson, quoting_mark());
	assert!(marked(&mut cx));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(PROB.into(), "f_l2".into(), 1, true, cx)));
	assert!(!marked(&mut cx), "another file kept the words marked");
	cite(&mut cx, &lesson, quoting_mark());
	assert!(marked(&mut cx));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.close_right_file(PROB.into(), true, cx)));
	assert!(!marked(&mut cx), "the closed file kept the words marked");
}

#[test]
fn the_words_a_mark_quotes_are_marked_in_a_narrow_windows_document_panel_until_it_closes() {
	let (mut cx, window, frame) = open_space_chat(900., 900., clock::now_ms(), None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, _| p.panels.doc_pages.insert((SLIDE_FILE.into(), 12), Arc::from(PAGE_BYTES))));
	cite(&mut cx, &lesson, quoting_mark());
	settle(&mut cx, window);
	let change = marker_change(&mut cx, window, &lesson, reg("doc-panel:page-12"));
	assert!(change >= 12, "the quoted words are not marked in the Document panel ({change})");
	cx.update(|cx| lesson.update(cx, |p, cx| p.toggle_document(cx)));
	assert!(cx.update(|cx| lesson.read(cx).panels.quoted.is_none()), "the closed panel kept the words marked");
}

/// Under 960 pt the chat has no right column, and the Document panel shows only the lesson's PDFs.
#[test]
fn a_mark_a_narrow_window_cannot_show_keeps_the_chat_and_says_why() {
	let (mut cx, window, frame) = open_space_chat(900., 900., clock::now_ms(), None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cite(&mut cx, &lesson, file_mark("f_n1", "lines 1\u{2013}22", "Midterm 2 Study Notes.md"));
	settle(&mut cx, window);
	let (place, dock, notices) = cx.update(|cx| (frame.read(cx).place(), lesson.read(cx).panels.document_open(), frame.read(cx).notice_words()));
	assert_eq!(place, Place::SavedLesson(CHAT_ID.into()), "the mark left the chat");
	assert!(!dock, "the Document panel opened for a file it cannot show");
	assert_eq!(notices, vec![SharedString::from("This window is too narrow to show Midterm 2 Study Notes.md. Make it wider, then click again.")]);
}

#[test]
fn an_unsorted_chat_with_pdfs_opens_the_document_dock_not_a_broken_right_file() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 2, false, false), Place::SavedLesson("chat_loose".into()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(plain_chat_record("chat_loose", "PDF study chat", None, true), false, cx);
			p.panels.documents = vec![LessonDocument {
				id: "doc_loose".into(),
				name: "Reading notes.pdf".into(),
				path: None,
				pdf: true,
				aspects: Some([0.77; 4].into()),
				version: None,
			}];
			p.panels.doc_pages.insert(("doc_loose".into(), 2), Arc::from(PAGE_BYTES));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "document")), "an unsorted chat with PDFs must keep the Document top-bar button");

	cx.update(|cx| lesson.update(cx, |p, cx| p.open_source(&file_mark("doc_loose", "p. 2", "Reading notes.pdf"), cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| lesson.read(cx).panels.document_open()), "an unsorted chat's citation must open the Document dock");
	assert_eq!(cx.update(|cx| lesson.read(cx).panels.doc_page), 2);
	assert!(!shows(&mut cx, window, reg("ow-file:view")), "an unsorted chat must never open a broken right File tab");
}

#[test]
fn rapid_chat_switch_preserves_written_question_draft_synchronously() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(typed_question()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| {
		let input = lesson.read(cx).written_input.clone();
		input.update(cx, |field, cx| field.set_value("Bayes posterior draft", window, cx));
	})
	.unwrap();
	settle(&mut cx, window);

	// Switch A -> B -> A synchronously in the same update turn before deferred tasks run.
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.go(Place::SavedLesson("chat_cond".into()), cx));
		let saved = frame.read(cx).lesson_draft(CHAT_ID).and_then(|d| d.questions.values().next().and_then(|q| q.written.clone()));
		assert_eq!(saved.as_deref(), Some("Bayes posterior draft"), "leaving Chat A must save QuestionDraft.written synchronously");
		frame.update(cx, |f, cx| f.go(Place::SavedLesson(CHAT_ID.into()), cx));
	});
	cx.update(|cx| {
		lesson.update(cx, |p, cx| p.apply_record(super::screens_chat_first_shots::space_chat_record(Some(typed_question()), None), false, cx));
	});
	settle(&mut cx, window);
	let restored = cx.update(|cx| lesson.read(cx).written_text(cx));
	assert_eq!(restored, "Bayes posterior draft", "returning to Chat A must restore its saved written draft");
	let caret = cx.update(|cx| lesson.read(cx).written_input.read(cx).selected_range());
	assert_eq!(caret, restored.len()..restored.len(), "the restored written draft must have the caret after its last letter");
}

/// A chat opened in place of one whose desk is up starts at rest: on no frame does that desk fold
/// away in it, though both chats draw their parts under the same names.
#[test]
fn another_chat_opened_in_place_of_a_waiting_one_shows_none_of_its_desk() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), vec!["Read the week's notes".into()], cx);
		});
	});
	settle(&mut cx, window);
	let wait = reg("lesson:wait");
	assert!(shows(&mut cx, window, wait.clone()), "the first chat's desk is not up");
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::SavedLesson("chat_cond".into()), cx)));
	for frame_at in 0..30 {
		cx.background_executor.advance_clock(std::time::Duration::from_millis(16));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert!(!shows(&mut cx, window, wait.clone()), "frame {frame_at}: the other chat's desk shows in this one");
	}
}

#[test]
fn switching_spaces_clears_the_find_field_and_whitespace_shows_clear_button() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(900.)),
		|_| one_window_snapshot(now, 4, false, false),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	let progress = cx.update(|cx| frame.read(cx).progress().clone());
	// Command F puts the keyboard in the sidebar's Find field.
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("bayes", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| progress.read(cx).find.read(cx).value().to_string()), "bayes");

	// Switch to OS space: the Find InputState must clear on arrival (no stale "bayes" text).
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Space { id: OS.into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| progress.read(cx).find.read(cx).value().to_string()), "", "switching Spaces must clear the Find InputState");
	assert_eq!(cx.update(|cx| progress.read(cx).find_query.clone()), "");

	// Whitespace-only query must still show Clear × so the learner can reset it.
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("   ", cx)).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("sidebar", "find-clear")), "whitespace-only Find query must show Clear button");
	click_and_settle(&mut cx, window, ctl("sidebar", "find-clear"));
	assert_eq!(cx.update(|cx| progress.read(cx).find.read(cx).value().to_string()), "");
}

#[test]
fn new_chat_button_and_cmd_n_focus_overview_composer() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);

	// Click "+ New chat" from an open Space chat -> lands on Space overview with composer focused.
	click_and_settle(&mut cx, window, ctl("sidebar", "new-chat"));
	assert_eq!(cx.update(|cx| frame.read(cx).place().clone()), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	let focused = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	assert!(focused, "+ New chat must leave focus inside the overview composer");

	// Return to the chat and press Cmd+N -> also focuses composer cleanly.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::SavedLesson(CHAT_ID.into()), cx)));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("secondary-n", cx)).unwrap();
	settle(&mut cx, window);
	let focused_cmd_n = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	assert!(focused_cmd_n, "Cmd+N must leave focus inside the overview composer");
}

#[test]
fn a_draft_a_new_chat_brings_back_is_typed_on_at_its_end() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	let new_chat = |cx: &mut HeadlessAppContext, words: &str| {
		cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.go_new_chat(PROB.into(), false, window, cx))).unwrap();
		settle(cx, window);
		cx.update_window(window, |_, window, cx| window.input(words, cx)).unwrap();
		settle(cx, window);
	};
	new_chat(&mut cx, "Explain");
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Graph, cx)));
	settle(&mut cx, window);
	new_chat(&mut cx, " recursion");
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).typed(cx)), "Explain recursion");
}

#[test]
fn skip_and_ignorable_check_typing_keep_check_glide_mounted() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());

	// Clicking Skip immediately pushes optimistic Block::Answered(Skipped) so glide stays mounted.
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "skip"), cx)).unwrap();
	let has_skipped = cx.update(|cx| {
		lesson.read(cx).blocks.iter().any(|b| matches!(b, Block::Answered(a) if a.tool_call_id == "q_choice" && a.verdict == Some(Verdict::Skipped)))
	});
	assert!(has_skipped, "Skip must push optimistic Block::Answered(Skipped) immediately");
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(
		bounds_of(&mut cx, window, gpui_kit::ElementId::Name("glide:check:q_choice".into())).is_some(),
		"glide:check:q_choice must remain mounted on the frame after Skip"
	);

	// Typing past an ignorable plain-chat check also pushes optimistic Skipped BEFORE Block::Plate.
	let (mut cx2, window2, frame2) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson("chat_plain".into()));
	let lesson2 = cx2.update(|cx| frame2.read(cx).lesson().clone());
	let mut plain = plain_chat_record("chat_plain", "Plain chat", Some(PROB), false);
	plain.pending = Some(choice_question());
	cx2.update(|cx| lesson2.update(cx, |p, cx| p.apply_record(plain, false, cx)));
	settle(&mut cx2, window2);
	cx2.update_window(window2, |_, window, cx| {
		let input = lesson2.read(cx).writing.read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Can we try another example instead?", cx);
	})
	.unwrap();
	settle(&mut cx2, window2);
	cx2.update_window(window2, |_, window, cx| window.click(ctl("lesson", "send"), cx)).unwrap();
	let order_ok = cx2.update(|cx| {
		let blocks = &lesson2.read(cx).blocks;
		let skip_pos = blocks.iter().position(|b| matches!(b, Block::Answered(a) if a.tool_call_id == "q_choice" && a.verdict == Some(Verdict::Skipped)));
		let plate_pos = blocks.iter().rposition(|b| matches!(b, Block::Plate(..)));
		matches!((skip_pos, plate_pos), (Some(s), Some(p)) if s < p)
	});
	assert!(order_ok, "typing past an ignorable check must push optimistic Skipped before learner Plate");
}

#[test]
fn inline_quick_check_keeps_a_single_bright_key_on_a_space_page() {
	let now = clock::now_ms();
	// 1. Multi-select Quick check: the lesson tile + Send must BOTH quiet while it is open.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let rest = tile_lift(&mut cx, window, "space-lesson-rest");
	assert!(rest > 12, "the space's lesson tile should stand out from its panel at rest ({rest})");
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |p, cx| p.set_quick_check_fixture(vec![quick_check_question(true)], true, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("study", "quick-submit")), "multi-select Quick check should show Check key");
	let quiet = tile_lift(&mut cx, window, "space-lesson-quiet-multi");
	assert!(quiet + 6 < rest, "the space's lesson tile must quiet when Quick check is open (at rest {rest}, now {quiet})");
	// Typing into composer while Quick check is open must keep Send quiet (plate, not tile).
	cx.update_window(window, |_, window, cx| {
		let input = ask.read(cx).writing().read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Hello", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(has_ancestor(&mut cx, window, ctl("study", "ask"), "plate"), "composer Send must stay quiet while Quick check is open");

	// 2. A space's page: the lesson tile + Send must BOTH quiet while a graded Quick check is open.
	let (mut cx2, window2, frame2) = open_in(
		size(px(1440.), px(900.)),
		|_| one_window_snapshot(now, 4, false, false),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
	);
	settle(&mut cx2, window2);
	let ask2 = cx2.update(|cx| frame2.read(cx).ask_page().clone());
	cx2.update(|cx| ask2.update(cx, |p, cx| p.set_quick_check_fixture(vec![quick_check_question(false)], true, cx)));
	settle(&mut cx2, window2);
	click_and_settle(&mut cx2, window2, ctl("study", "quick-choice-0"));
	assert!(shows(&mut cx2, window2, "txt:study:quick-a0-verdict".into()), "graded Quick check should keep its verdict in the card");
	let space_quiet = tile_lift(&mut cx2, window2, "space-lesson-quiet");
	assert!(space_quiet + 6 < rest, "the space's lesson tile must quiet while Quick check is open (at rest {rest}, now {space_quiet})");
	cx2.update_window(window2, |_, window, cx| {
		let input = ask2.read(cx).writing().read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Another question", cx);
	})
	.unwrap();
	settle(&mut cx2, window2);
	assert!(has_ancestor(&mut cx2, window2, ctl("study", "ask"), "plate"), "Space composer Send must stay quiet while Quick check is open");
}

#[test]
fn leaving_saved_lesson_to_non_workspace_clears_files_page_preview() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	let files = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		files.update(cx, |f, cx| {
			f.preview = Some(Read::Waiting { since: std::time::Instant::now() });
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| files.read(cx).preview.clone()), Some(Read::Waiting { .. })), "in-flight preview should be waiting while on Space chat");

	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| files.read(cx).preview.is_none()), "leaving SavedLesson to Settings must call FilesPage::leave");
}
