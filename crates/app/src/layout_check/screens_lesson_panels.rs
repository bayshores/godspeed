//! Headless Mac checks for the lesson head, inline rename, Lesson More menu, Lesson stats card,
//! Move/Delete/Skip/Discard dialogs, and the docked Document panel (with citation jump + width
//! resize) across all four widths.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, Focusable as _, HeadlessAppContext, SharedString, point, px, size};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::fsx::write_text_atomic;
use gs_json::json;

use super::lesson_fixture::{CHAT_ID, PAGE_BYTES, file_mark};
use super::lesson_views::{load_arrival, type_in};
use super::reach::{click_in_sight, press_in_sight, show_open_problem};
use super::screens_haptics::{drag_to, let_go, press};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_moves::new_space;
use super::scroll_glides::{bounds, cite, down, next_frame, wheel};
use super::{HEIGHT, WIDTHS, bring_to_front, check_dialog_rules, check_frame_rules, check_problem_shown, close_or_quit, frames_asked_at_rest, go_to_another_app, open_in, open_whole_in, sample_pixel, settle, tab_to, views};
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY, LessonDocument, PageBox};
use crate::headless;
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::pages::lesson::{Block, LessonPage, Waits};
use crate::reading::cite::Source;
use crate::reading::{SourceHovered, SourceOpened, TeacherText};
use crate::records::lesson::LessonLoad;
use crate::records::lesson_panels::{LessonDocumentsSnapshot, LessonStatsData};
use crate::records::lesson_sheets::{LessonExtras, OpenProblem, ProblemPiece};
use crate::view_state::RightTab;

/// A file that leaves the space leaves the open lesson's Document panel too, also while the spaces'
/// files go on changing, as in a long import: a change never starts the wait for the read over.
#[test]
fn the_document_list_is_read_again_when_the_spaces_files_change() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let file = json!({ "id": "f_test", "origin": "copied", "name": "Midterm.pdf", "path": "Midterm.pdf", "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" });
	app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
	let chat = app.stores.chats.create_chat("Eigenvalues", Some("study"), Some(&space_id), None, &["f_test".to_owned()]).unwrap()["id"].str_or_empty().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 880., Place::SavedLesson(chat.into()));
	let listed = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson().read(cx).panels.documents.len());
	wait_until(&mut cx, window, "the lesson's document", |cx| listed(cx) == 1);

	app.stores.spaces.save_files(&space_id, vec![], &[]).unwrap();
	wait_until(&mut cx, window, "the document list to be read again", |cx| {
		app.events.emit(EventKind::SpacesChanged, json!({}));
		listed(cx) == 0
	});
}

/// A chat moved to another space keeps the marks of its old space's files. One whose name a file with
/// other contents has in the new space is not opened there; a copy of the cited file is.
#[test]
fn a_mark_of_another_spaces_file_opens_only_the_same_file_in_this_one() {
	let (_scratch, app) = silent_scratch_app();
	let space_with = |name: &str, files: [(&str, &str, &str); 2]| {
		let space_id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let folder = app.stores.spaces.files_dir(&space_id).unwrap();
		std::fs::create_dir_all(&folder).unwrap();
		let files = files.map(|(id, name, holds)| {
			write_text_atomic(&folder.join(name), holds).unwrap();
			json!({ "id": id, "origin": "copied", "name": name, "path": name, "kind": "info", "contentFp": holds, "status": "ready", "addedAt": "2030-01-01T00:00:00.000Z" })
		});
		app.stores.spaces.save_files(&space_id, files.to_vec(), &[]).unwrap();
		space_id
	};
	space_with("Algebra", [("f_algebra", "Syllabus.md", "Three exams."), ("f_rules", "Rules.md", "Show your work.")]);
	let biology = space_with("Biology", [("f_biology", "Syllabus.md", "Two labs."), ("f_copy", "Rules.md", "Show your work.")]);
	let chat = app.stores.chats.create_chat("Grading", Some("study"), Some(&biology), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the space's files", |cx| {
		cx.update(|cx| {
			let read = frame.read(cx).feed().read(cx).data().progress.get(biology.as_str()).and_then(|read| read.ready());
			page.read(cx).space.as_deref() == Some(biology.as_str()) && read.is_some_and(|progress| progress.space_files.len() == 2)
		})
	});
	let mut press_mark = |id: &str, name: &str| {
		cx.update(|cx| page.update(cx, |page, cx| page.open_source(&file_mark(id, "lines 1–1", name), cx)));
		settle(&mut cx, window);
		let opened = cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap();
		(opened, cx.update(|cx| frame.read(cx).notice_words()))
	};
	let refused = SharedString::from("Couldn't open Syllabus.md. It isn't in this space's files.");
	assert_eq!(press_mark("f_algebra", "Syllabus.md"), (false, vec![refused]), "the other class's syllabus opened as the source");
	assert!(press_mark("f_rules", "Rules.md").0, "a copy of the cited file did not open");
}

/// The Move dialog's note is the longer one, on what the graph loses, only for a chat whose facts
/// move with it.
#[test]
fn the_move_dialog_speaks_of_facts_only_for_a_chat_that_gives_them() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let new_chat = |title: &str| app.stores.chats.create_chat(title, Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let (planned, plain) = (new_chat("Eigenvalues"), new_chat("When is office hour"));
	app.stores.chats.save_tree(&planned, &json!({ "nodes": [{ "id": "n1", "title": "Characteristic polynomial" }], "edges": [] })).unwrap();
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(planned.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let note_height = |cx: &mut HeadlessAppContext| {
		press_in_sight(cx, window, ctl("head", "more"));
		press_in_sight(cx, window, ctl("menu", "lesson-move"));
		let height = bounds(cx, window, ElementId::Name("txt:move-lesson:note".into())).size.height;
		press_in_sight(cx, window, ctl("move-lesson", "cancel"));
		height
	};
	wait_until(&mut cx, window, "the planned chat", |cx| cx.update(|cx| page.read(cx).homework.gives_facts));
	let on_facts = note_height(&mut cx);

	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(plain.into()), cx)));
	wait_until(&mut cx, window, "the plain chat", |cx| cx.update(|cx| &*page.read(cx).title == "When is office hour"));
	assert!(!cx.update(|cx| page.read(cx).homework.gives_facts), "a chat with no plan and no question gives facts");
	let on_none = note_height(&mut cx);
	assert!(on_none < on_facts, "a plain chat's note is as long as a lesson's: {on_none:?} and {on_facts:?}");
}

fn sample_documents() -> Vec<LessonDocument> {
	vec![
		LessonDocument {
			id: SharedString::from("f_slides"),
			name: SharedString::from("Week 6 slides"),
			path: Some(SharedString::from("Week 6 slides.pdf")),
			pdf: true,
			aspects: Some([1200. / 640.; 3].into()),
			version: None,
		},
		LessonDocument {
			id: SharedString::from("f_hw"),
			name: SharedString::from("Problem set 6"),
			path: Some(SharedString::from("Problem set 6.pdf")),
			pdf: true,
			aspects: Some([1200. / 640.; 2].into()),
			version: None,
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

pub(super) fn seed_panels(cx: &mut HeadlessAppContext, frame: &gpui_kit::Entity<crate::frame::Frame>) -> gpui_kit::Entity<crate::pages::lesson::LessonPage> {
	let page = load_arrival(cx, frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_panels(sample_documents(), sample_pages(), sample_stats(), cx);
		});
	});
	page
}

/// Move holds until another space is picked. Tab reaches the group at its picked row, and Up moves
/// the pick round to the last space, as in a radio group. Every row is a space: a chat is never
/// moved out of every space.
fn pick_the_last_space_from_the_keys(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let group = cx.update_window(window, |_, window, _| {
		let group = window.find(reg("scroll:move-lesson"));
		(group.role(), group.label().map(str::to_owned))
	});
	assert_eq!(group.unwrap(), (Some(gpui_kit::Role::RadioGroup), Some("Space".to_owned())), "the rows are not one radio group named Space");
	let rows = cx.update_window(window, |_, window, _| (0..).take_while(|at| window.try_find(ctl("move-lesson", &format!("space-{at}"))).is_some()).count()).unwrap();
	assert_eq!(rows, 3, "one row for each of the fixture's three spaces, and none for no space");
	let picked = cx.update_window(window, |_, window, _| (0..rows).find(|at| window.find(ctl("move-lesson", &format!("space-{at}"))).checked() == Some(true))).unwrap().expect("no row is picked");
	tab_to(cx, window, &ctl("move-lesson", &format!("space-{picked}")));
	cx.update_window(window, |_, window, cx| window.press("up", cx)).unwrap();
	settle(cx, window);
	let last = ctl("move-lesson", &format!("space-{}", rows - 1));
	let (checked, focused) = cx.update_window(window, |_, window, _| (window.find(last.clone()).checked(), window.find(last.clone()).focused())).unwrap();
	assert_eq!((checked, focused), (Some(true), Some(true)), "Up did not move the pick and the keys round to the last row");
	// With the keys, the row wears no fill.
	let row = cx.update_window(window, |_, window, _| window.find(last).bounds()).unwrap();
	let shot = headless::picture(cx, window, "lesson-move-lesson-1500");
	let picked_box = Bounds::new(point(row.left() + px(13.), row.center().y - px(7.)), size(px(14.), px(14.)));
	let (ratio, _, _) = super::pixels::contrast_span(&shot, picked_box).expect("the picked row's box is drawn");
	assert!(ratio >= super::hover_contrast::MARKS_FLOOR, "the check in the picked row's box stands at {ratio:.2} on its fill");
	let card = *shot.image.get_pixel(((f32::from(row.right()) - 8.) * shot.scale) as u32, ((f32::from(row.bottom()) + 7.) * shot.scale) as u32);
	let blank = Bounds::from_corners(point(row.right() - px(120.), row.top() + px(2.)), point(row.right() - px(4.), row.bottom() - px(2.)));
	// The dialog's glass shades a little from its top to its foot, so a fill is a lift past that.
	assert_eq!(headless::differing(&shot, blank, card, 12), 0, "the row with the keys wears a fill");
}

#[test]
pub(super) fn lesson_panels_head_more_and_docks_pass_at_all_four_widths() {
	check_inline_rename_and_more_dialogs();
	check_docks_citation_jump_and_resize_across_widths();
}

/// A problem cut from page 1 of the slides, with its picture's `bytes`.
fn slides_piece(bytes: Option<Arc<[u8]>>) -> ProblemPiece {
	ProblemPiece {
		file_id: SharedString::from("f_slides"),
		content_fp: None,
		parts: vec![PageBox { page: 1, aspect: 1200. / 640., x: 0.05, y: 0.1, w: 0.9, h: 0.35 }],
		mark: None,
		bytes,
		caption: SharedString::from("Page 1"),
	}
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
	headless::save_picture(&mut cx, window, "lesson-more-menu-1500");

	// 4. Lesson stats pop-up card.
	click_in_sight(&mut cx, window, ctl("menu", "lesson-stats"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("card:lesson-stats")).is_some()).unwrap(), "Lesson stats card missing");
	headless::save_picture(&mut cx, window, "lesson-stats-card-1500");
	let high = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.find(ElementId::Name(format!("txt:stats:{thing}").into())).bounds().size.height).unwrap();
	assert_eq!(high(&mut cx, "coverage"), high(&mut cx, "replies"), "the graph's coverage does not fit one line of the stats card");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("card:lesson-stats")).is_none()).unwrap(), "Esc did not close stats card");

	// 5. Move to space dialog (Cancel leaves space unchanged).
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "lesson-move"));
	settle(&mut cx, window);
	pick_the_last_space_from_the_keys(&mut cx, window);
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
					piece: Some(slides_piece(Some(Arc::from(PAGE_BYTES)))),
					choices: None,
					figure: None,
					test: None,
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
	assert!(rows.iter().any(|id| id == "lesson-end-plan"), "End plan missing from More menu while plan runs: {rows:?}");
	assert_eq!(rows[rows.len() - 2..], ["lesson-discard", "lesson-delete"], "Discard problem sits just above Delete");
	click_in_sight(&mut cx, window, ctl("menu", "lesson-discard"));
	settle(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:lesson-discard");
	click_in_sight(&mut cx, window, ctl("lesson-discard", "cancel"));
	settle(&mut cx, window);
	check_a_read_only_chat_keeps_its_problem(&mut cx, window, &page);
}

/// Going to another app is not leaving the title: half a title is not saved, and the field is
/// still open on return. It saves once the learner goes on to something else in the window, also
/// when the press that brings the window back is the one that leaves the field.
#[test]
fn a_half_typed_title_waits_while_the_learner_is_in_another_app() {
	for left_by_the_returning_press in [false, true] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		bring_to_front(&mut cx, window);
		let title = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).title().to_string());
		let old = title(&mut cx);
		cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.start_rename(window, cx))).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.input("Bayes and", cx)).unwrap();
		settle(&mut cx, window);

		go_to_another_app(&mut cx, window);
		let typed = cx.update(|cx| page.read(cx).panels.rename.as_ref().map(|rename| rename.field.read(cx).value().to_string()));
		assert_eq!(typed.as_deref(), Some("Bayes and"), "going to another app closed the title's field");
		assert_eq!(title(&mut cx), old, "going to another app saved half a title");

		if !left_by_the_returning_press {
			bring_to_front(&mut cx, window);
			assert!(cx.update(|cx| page.read(cx).is_renaming()), "coming back closed the title's field");
		}
		cx.update_window(window, |_, window, cx| {
			let writing = page.read(cx).writing.read(cx).input().clone();
			writing.update(cx, |input, cx| input.focus(window, cx));
		})
		.unwrap();
		bring_to_front(&mut cx, window);
		assert!(!cx.update(|cx| page.read(cx).is_renaming()), "leaving the field kept it open, by the returning press: {left_by_the_returning_press}");
		assert_eq!(title(&mut cx), "Bayes and", "leaving the field did not save the title, by the returning press: {left_by_the_returning_press}");
	}
}

/// Opens the title's field, types `words` over the title if there are any, and presses `key`.
fn rename_then_press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, words: Option<&str>, key: &str) {
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.start_rename(window, cx))).unwrap();
	settle(cx, window);
	if let Some(words) = words {
		cx.update_window(window, |_, window, cx| window.input(words, cx)).unwrap();
		settle(cx, window);
	}
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	settle(cx, window);
}

fn find_has_the_keyboard(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) -> bool {
	cx.update_window(window, |_, window, cx| page.read(cx).find.as_ref().is_some_and(|find| find.field.read(cx).focus_handle(cx).is_focused(window))).unwrap()
}

/// Going from the title to Find closes the title's field and leaves the keyboard in Find. Return
/// and Esc, pressed in the field, give it back to the message box it came from.
#[test]
fn leaving_the_title_keeps_the_keyboard_where_the_learner_went() {
	for (words, key) in [(None, "cmd-f"), (Some("Bayes and"), "cmd-f"), (Some("Bayes and"), "enter"), (Some("Bayes and"), "escape")] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		bring_to_front(&mut cx, window);
		let old = cx.update(|cx| page.read(cx).title().to_string());
		type_in(&mut cx, window, &page, "A thought");
		rename_then_press(&mut cx, window, &page, words, key);

		assert!(!cx.update(|cx| page.read(cx).is_renaming()), "{key} left the title's field open");
		let title = if key == "escape" { old.as_str() } else { words.unwrap_or(&old) };
		assert_eq!(cx.update(|cx| page.read(cx).title().to_string()), title, "the title after {key}");
		if key == "cmd-f" {
			assert!(find_has_the_keyboard(&mut cx, window, &page), "closing the title's field took the keyboard from Find, typed: {words:?}");
		} else {
			let writing = cx.update_window(window, |_, window, cx| page.read(cx).writing.read(cx).input().read(cx).focus_handle(cx).is_focused(window)).unwrap();
			assert!(writing, "{key} did not give the keyboard back to the message box");
		}
	}
}

/// Opens a saved chat titled "Eigenvalues", and gives its page and id with the window.
fn open_a_saved_chat(app: &Arc<gs_services::App>) -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>, String) {
	let space_id = new_space(app);
	let chat = app.stores.chats.create_chat("Eigenvalues", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone().into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| page.read(cx).is_record_loaded() && &*page.read(cx).title == "Eigenvalues"));
	bring_to_front(&mut cx, window);
	(cx, window, page, chat)
}

fn saved_title(app: &gs_services::App, chat: &str) -> String {
	app.stores.chats.get_chat(chat).unwrap()["title"].str_or_empty().to_owned()
}

/// The services' save ends after the learner has gone on, and leaves the keyboard there too.
#[test]
fn a_title_saved_by_the_services_leaves_the_keyboard_in_find() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, page, chat) = open_a_saved_chat(&app);
	rename_then_press(&mut cx, window, &page, Some("Eigenvectors"), "cmd-f");
	wait_until(&mut cx, window, "the title to be saved", |cx| !cx.update(|cx| page.read(cx).is_renaming()));
	assert_eq!(saved_title(&app, &chat), "Eigenvectors", "leaving the field did not save the title");
	assert!(find_has_the_keyboard(&mut cx, window, &page), "the save took the keyboard from Find");
}

/// A title still in its field is kept when the app quits or its window closes, unless Esc dropped it.
#[test]
fn quitting_or_closing_the_window_saves_the_title_being_typed() {
	for (close, key, kept) in [(false, "left", "Eigenvectors"), (true, "left", "Eigenvectors"), (true, "escape", "Eigenvalues")] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, page, chat) = open_a_saved_chat(&app);
		rename_then_press(&mut cx, window, &page, Some("Eigenvectors"), key);
		assert_eq!(saved_title(&app, &chat), "Eigenvalues", "the title was saved before the app closed");
		close_or_quit(&mut cx, window, close);
		assert_eq!(saved_title(&app, &chat), kept, "the title after {key} (window closed: {close})");
	}
}

/// The teacher or another window can name the chat while its title's field is open.
#[test]
fn a_title_field_left_as_it_opened_keeps_the_name_the_chat_got_since() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, page, chat) = open_a_saved_chat(&app);
	rename_then_press(&mut cx, window, &page, None, "left");
	app.stores.chats.rename_chat(&chat, "Matrices").unwrap();
	wait_until(&mut cx, window, "the new title", |cx| cx.update(|cx| &*page.read(cx).title == "Matrices"));
	assert!(cx.update(|cx| page.read(cx).is_renaming()), "the field closed by itself");
	close_or_quit(&mut cx, window, false);
	assert_eq!(saved_title(&app, &chat), "Matrices");
}

/// A read-only chat keeps its open problem and plan: neither its More menu nor Esc offers to
/// discard the problem or end the plan, and its Move row says what its foot says.
fn check_a_read_only_chat_keeps_its_problem(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.space = None;
			cx.notify();
		});
	});
	settle(cx, window);
	assert!(cx.update(|cx| page.read(cx).unsorted()), "the chat is not read-only");
	let rows = cx.update(|cx| crate::kit::lesson::more::lesson_more_items(page, cx).into_iter().map(|item| (item.id.to_string(), item.label.to_string())).collect::<Vec<_>>());
	assert!(!rows.iter().any(|(id, _)| id == "lesson-end-plan"), "a read-only chat's More menu offers End plan: {rows:?}");
	assert!(!rows.iter().any(|(id, _)| id == "lesson-discard"), "a read-only chat's More menu offers Discard problem: {rows:?}");
	assert!(rows.iter().any(|row| *row == ("lesson-move".to_owned(), "Move to a space".to_owned())), "a read-only chat's Move row: {rows:?}");
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.escape(window, cx))).unwrap();
	assert!(cx.update(|cx| page.read(cx).panels.dialog.is_none()), "Esc offered to discard a read-only chat's problem");
}

#[test]
fn a_document_page_that_could_not_be_drawn_says_so_on_its_sheet() {
	let (mut cx, window, frame) = open_whole_in(size(px(880.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, _| {
			page.panels.doc_pages.remove(&("f_slides".into(), 1));
			page.panels.doc_pages.remove(&("f_slides".into(), 2));
		});
	});
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "document"));
	settle(&mut cx, window);
	let sheet = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(reg("doc-panel:page-1")).bounds().size).unwrap();
	let words = |cx: &mut HeadlessAppContext, name: &str| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("txt:doc-panel:{name}").into())).is_some()).unwrap();
	let loading = sheet(&mut cx);
	assert!(words(&mut cx, "page-label-1") && !words(&mut cx, "page-failed-1"), "a page still loading says it failed");

	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.panels.failed_doc_pages.insert(("f_slides".into(), 1));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(words(&mut cx, "page-failed-1") && !words(&mut cx, "page-label-1"), "a page that could not be drawn still looks as if it were loading");
	assert!(words(&mut cx, "page-label-2") && !words(&mut cx, "page-failed-2"), "another page says it failed too");
	assert_eq!(sheet(&mut cx), loading, "the failed page's sheet changed its size");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::of(px(880.)));
	assert!(breaches.is_empty(), "failed document page breaches:\n{}", breaches.join("\n"));
}

/// Reads the lesson again with a problem open that is printed on page `at` of the slides.
fn read_problem_on(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, at: usize, bytes: Option<Arc<[u8]>>) {
	let mut piece = slides_piece(bytes);
	piece.parts[0].page = at;
	let problem = OpenProblem {
		tool_call_id: format!("p_{at}").into(),
		number: Some(at.to_string().into()),
		statement: "Find the limit.".into(),
		part: None,
		piece: Some(piece),
		choices: None,
		figure: None,
		test: None,
	};
	let extras = LessonExtras { open_problem: Some(problem), ..Default::default() };
	let load = LessonLoad { record: None, model: None, effort: None, extras, work: Default::default(), failure: None, running: false };
	cx.update(|cx| page.update(cx, |page, cx| page.apply_load(load, cx)));
}

/// The Document panel counts page `at`, and its sheet starts at the view's top.
fn check_panel_is_on(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, at: usize, when: &str) {
	settle(cx, window);
	let (doc_page, scroll) = cx.update(|cx| (page.read(cx).panels.doc_page, page.read(cx).panels.doc_scroll.clone()));
	assert_eq!(doc_page, at, "the panel counts another page {when}");
	let from_top = f32::from(bounds(cx, window, reg(&format!("doc-panel:page-{at}"))).top() - scroll.bounds().top());
	assert!((-1. ..40.).contains(&from_top), "page {at} is {from_top} from the panel's top {when}");
}

/// A chat beside slides of 20 pages, in a window too narrow for the right column.
fn open_beside_long_slides() -> (HeadlessAppContext, AnyWindowHandle, Entity<LessonPage>) {
	let (mut cx, window, frame) = open_whole_in(size(px(880.), px(460.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = seed_panels(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.panels.documents[0].aspects = Some([1200. / 640.; 20].into());
			page.set_fixture_waits(Waits::Nothing(None), cx);
		});
	});
	settle(&mut cx, window);
	(cx, window, page)
}

#[test]
fn the_document_panel_goes_to_the_open_problem_and_then_stays_where_the_learner_went() {
	let picture = || Some(Arc::from(PAGE_BYTES));
	let (mut cx, window, page) = open_beside_long_slides();
	let offset = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).panels.doc_scroll.offset().y);
	let away = |cx: &mut HeadlessAppContext| {
		let view = cx.update(|cx| page.read(cx).panels.doc_scroll.bounds());
		wheel(cx, window, view.center(), 500.);
		settle(cx, window);
	};
	read_problem_on(&mut cx, &page, 4, picture());
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "document"));
	check_panel_is_on(&mut cx, window, &page, 4, "as it opens");

	read_problem_on(&mut cx, &page, 9, picture());
	check_panel_is_on(&mut cx, window, &page, 9, "once another problem opens");
	away(&mut cx);
	let read = offset(&mut cx);
	read_problem_on(&mut cx, &page, 9, picture());
	settle(&mut cx, window);
	assert_eq!(offset(&mut cx), read, "reading the same problem again took the learner's place in the document");

	// A problem's place is known only once its picture is here.
	read_problem_on(&mut cx, &page, 14, None);
	cx.update(|cx| page.update(cx, |page, cx| page.set_problem_picture(&"p_14".into(), Arc::from(PAGE_BYTES), cx)));
	check_panel_is_on(&mut cx, window, &page, 14, "once the problem's picture is here");
	read_problem_on(&mut cx, &page, 12, None);
	cite(&mut cx, &page, file_mark("f_slides", "p. 2", "Week 6 slides.pdf"));
	cx.update(|cx| page.update(cx, |page, cx| page.set_problem_picture(&"p_12".into(), Arc::from(PAGE_BYTES), cx)));
	check_panel_is_on(&mut cx, window, &page, 2, "after a press on a source mark, as the problem's picture comes late");
}

#[test]
fn a_document_panel_kept_open_opens_on_the_open_problem() {
	let (mut cx, window, page) = open_beside_long_slides();
	let slides = cx.update(|cx| page.read(cx).panels.documents.clone());
	cx.update(|cx| {
		page.update(cx, |page, _| {
			page.panels.documents.clear();
			page.panels.restore_dock(Some(&json!({ "panel": "document" })));
		});
	});
	read_problem_on(&mut cx, &page, 6, Some(Arc::from(PAGE_BYTES)));
	settle(&mut cx, window);
	cx.update(|cx| page.update(cx, |page, cx| page.show_documents(LessonDocumentsSnapshot { documents: slides, list_file_id: None }, cx)));
	check_panel_is_on(&mut cx, window, &page, 6, "as the lesson opens");
}

/// The pointer may enter a mark in one passage before the passage it came from says that it left. The
/// page of the mark under the pointer stays lit, also when both marks cite the same page.
#[test]
fn a_late_leave_from_another_passage_does_not_darken_the_page_pointed_at() {
	let (mut cx, _, page) = open_beside_long_slides();
	let mut passage = || cx.update(|cx| page.update(cx, |page, cx| page.new_passage("It holds.", cx)));
	let (first, second) = (passage(), passage());
	let mark = |place: &str| Some(file_mark("f_slides", place, "Week 6 slides.pdf"));
	let mut point_at = |passage: &Entity<TeacherText>, source: Option<Source>| {
		cx.update(|cx| passage.update(cx, |_, cx| cx.emit(SourceHovered(source))));
		cx.update(|cx| page.read(cx).hovered_citation.as_ref().map(|lit| lit.page))
	};
	for cited in [7, 2] {
		assert_eq!(point_at(&first, mark("p. 2")), Some(2));
		assert_eq!(point_at(&second, mark(&format!("p. {cited}"))), Some(cited));
		assert_eq!(point_at(&first, None), Some(cited), "the first passage's leave cleared the second one's page");
		assert_eq!(point_at(&second, None), None);
	}
	assert_eq!(point_at(&first, mark("p. 2")), Some(2));
	assert_eq!(point_at(&second, mark("lines 1-4")), None, "a mark that names no page leaves the last page lit");
}

/// The Document panel counts the page the view was scrolled to: the reading line, two fifths down
/// the view, is on it or in the gap under it. Returns that page.
fn check_counts_the_page_in_view(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>, when: &str) -> usize {
	let (at, view) = cx.update(|cx| (page.read(cx).panels.doc_page, page.read(cx).panels.doc_scroll.bounds()));
	let line = view.top() + view.size.height * 0.4;
	let shown = bounds(cx, window, reg(&format!("doc-panel:page-{at}")));
	assert!(shown.top() <= line + px(1.) && line <= shown.bottom() + px(13.), "page {at} is counted {when}, but it lies at {shown:?} in a view at {view:?}");
	at
}

/// The scrollbar moves the pages with no turn of the wheel, also while they glide to a cited page.
#[test]
fn the_document_panels_scrollbar_counts_the_page_it_shows() {
	let (mut cx, window, page) = open_beside_long_slides();
	press_in_sight(&mut cx, window, ctl("head", "document"));
	let scroll = cx.update(|cx| page.read(cx).panels.doc_scroll.clone());
	let view = scroll.bounds();
	// The bar stands in the gutter right of the pages, its thumb at the top while they are.
	let on_bar = |y: f32| point(view.right() + px(8.), view.top() + px(y));
	let middle = f32::from(view.size.height) / 2.;

	press(&mut cx, window, on_bar(10.));
	assert!(down(&scroll) < 1., "the press missed the thumb");
	drag_to(&mut cx, window, on_bar(middle));
	let_go(&mut cx, window, on_bar(middle));
	let at = check_counts_the_page_in_view(&mut cx, window, &page, "after a drag to the middle");
	assert!((5..=16).contains(&at), "a drag to the bar's middle shows page {at} of 20");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the counted page asks for frames at rest");

	press(&mut cx, window, on_bar(middle));
	drag_to(&mut cx, window, on_bar(0.));
	let_go(&mut cx, window, on_bar(0.));
	assert_eq!((down(&scroll), check_counts_the_page_in_view(&mut cx, window, &page, "after a drag back")), (0., 1));

	cite(&mut cx, &page, file_mark("f_slides", "p. 9", "Week 6 slides.pdf"));
	for _ in 0..4 {
		next_frame(&mut cx, window);
	}
	assert_eq!(cx.update(|cx| page.read(cx).panels.doc_page), 9, "the glide itself counts the pages it passes");
	assert!(cx.update(|cx| page.read(cx).panels.doc_glide.gliding()), "the glide is over before the press");
	// A press on the bar away from its thumb takes the pages there.
	let foot = on_bar(f32::from(view.size.height) - 4.);
	press(&mut cx, window, foot);
	let_go(&mut cx, window, foot);
	assert!((down(&scroll) - f32::from(scroll.max_offset().y)).abs() < 1., "the glide took the pages back from the scrollbar");
	assert!(check_counts_the_page_in_view(&mut cx, window, &page, "after a press on the bar during a glide") > 16);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the counted page asks for frames at rest");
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
		let (mut cx, window, frame) = open_whole_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = seed_panels(&mut cx, &frame);
		settle(&mut cx, window);

		if window_width < TWO_COL_AT {
			// Narrow (< 960 pt): Document opens in the docked lesson panel.
			click_in_sight(&mut cx, window, ctl("head", "document"));
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("doc-panel", "close")).is_some()).unwrap(), "Document panel missing at {window_width}");
			let breaches = check_frame_rules(&mut cx, window, expected_width);
			assert!(breaches.is_empty(), "Document panel breaches at {window_width}:\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Document panel asks frames at rest ({window_width})");
			if (window_width - 880.).abs() < 1. {
				headless::save_picture(&mut cx, window, "lesson-document-dock-880");
				// Tab to the pane handle and narrow it with Right arrow; verify persistence in view_state.
				cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
				tab_to(&mut cx, window, &ctl("doc-panel", "resize"));
				cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
				settle(&mut cx, window);
				let saved = cx.update(|cx| frame.read(cx).view_state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 960.));
				assert!(saved.is_some(), "resizing lesson dock did not persist width in view_state");
			}

			// Emitting SourceOpened from a TeacherText passage opens Document panel on the cited page.
			cx.update(|cx| {
				let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
				if let Some(passage) = passage {
					passage.update(cx, |_, cx| cx.emit(SourceOpened(file_mark("f_slides", "p. 2", "Week 6 slides.pdf"))));
				}
			});
			settle(&mut cx, window);
			let (document_open, doc_page) = cx.update(|cx| {
				let p = page.read(cx);
				(p.panels.document_open(), p.panels.doc_page)
			});
			assert!(document_open, "citation click did not open Document panel at {window_width}");
			assert_eq!(doc_page, 2, "citation click did not jump to cited page 2 at {window_width}");
		} else {
			// Wide (>= 960 pt) Space chat: top-bar Document word is omitted because File lives in
			// the right switcher; clicking a citation opens the right File tab directly.
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "document")).is_none()).unwrap(), "wide Space chat should omit top-bar Document word at {window_width}");
			cx.update(|cx| {
				let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
				if let Some(passage) = passage {
					passage.update(cx, |_, cx| cx.emit(SourceOpened(file_mark("f_slides", "p. 1", "Week 6 slides.pdf"))));
				}
			});
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| frame.read(cx).view_state().right_tab("spc_prob")), RightTab::File, "citation did not open right File tab at {window_width}");
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap(), "right File viewer missing at {window_width}");
			let breaches = check_frame_rules(&mut cx, window, expected_width);
			assert!(breaches.is_empty(), "right File tab breaches at {window_width}:\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "right File tab asks frames at rest ({window_width})");
			if (window_width - 1500.).abs() < 1. {
				headless::save_picture(&mut cx, window, "lesson-right-file-1500");
			}

			// Emitting SourceOpened from a TeacherText passage jumps the right-column File tab to page 2.
			cx.update(|cx| {
				let passage = page.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
				if let Some(passage) = passage {
					passage.update(cx, |_, cx| cx.emit(SourceOpened(file_mark("f_slides", "p. 2", "Week 6 slides.pdf"))));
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

fn portrait_hw_fixture() -> (Arc<[u8]>, Arc<[u8]>) {
	use std::io::Cursor;
	use image::{ImageFormat, Rgba, RgbaImage};

	// Portrait US Letter page (612x792) with crisp dark problem bars at y=[0.28..0.48], x=[0.08..0.92]
	// and a cropped PNG of just that band (514x158, aspect ~3.25) carrying the whole page's aspect
	// in its `PageBox` (matching what `gs-pdf` sends).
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
fn homework_pdf_problem_beside_the_doc_panel_renders_cleanly() {
	let (full_arc, crop_arc) = portrait_hw_fixture();

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let docs = vec![LessonDocument {
		id: SharedString::from("f_hw_portrait"),
		name: SharedString::from("HW 3 Portrait"),
		path: Some(SharedString::from("HW 3.pdf")),
		pdf: true,
		aspects: Some([612.0 / 792.0; 2].into()),
		version: None,
	}];
	let pages = HashMap::from([
		((SharedString::from("f_hw_portrait"), 1), full_arc.clone()),
		((SharedString::from("f_hw_portrait"), 2), full_arc.clone()),
	]);
	let problem = OpenProblem {
		tool_call_id: SharedString::from("p_crop"),
		number: Some(SharedString::from("1")),
		statement: SharedString::from("Problem 1 statement."),
		part: None,
		piece: Some(ProblemPiece {
			file_id: SharedString::from("f_hw_portrait"),
			content_fp: None,
			parts: vec![PageBox { page: 1, aspect: 612.0 / 792.0, x: 49.0 / 612.0, y: 222.0 / 792.0, w: 514.0 / 612.0, h: 158.0 / 792.0 }],
			mark: None,
			bytes: Some(crop_arc.clone()),
			caption: SharedString::from("Page 1"),
		}),
		choices: None,
		figure: None,
		test: None,
	};
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_panels(docs, pages, sample_stats(), cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(problem.clone()), cx);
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
	cx.update(|cx| page.update(cx, |page, cx| page.open_source(&file_mark("f_hw_portrait", "p. 1", "HW 3 Portrait.pdf"), cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-file:view")).is_some()).unwrap(), "wide source open did not open right File tab");
	let wide_open_breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(wide_open_breaches.is_empty(), "wide open problem + right File tab breaches:\n{}", wide_open_breaches.join("\n"));

	// 2. Narrow side-by-side doc_panel mode (880 < TWO_COL_AT): the problem open over the chat from
	// the plan bar, beside the portrait doc-panel:page-1.
	let (mut cx_d, win_d, frame_d) = open_in(size(px(880.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page_d = load_arrival(&mut cx_d, &frame_d);
	let docs_d = vec![LessonDocument {
		id: SharedString::from("f_hw_portrait"),
		name: SharedString::from("HW 3 Portrait"),
		path: Some(SharedString::from("HW 3.pdf")),
		pdf: true,
		aspects: Some([612.0 / 792.0; 2].into()),
		version: None,
	}];
	let pages_d = HashMap::from([
		((SharedString::from("f_hw_portrait"), 1), full_arc.clone()),
		((SharedString::from("f_hw_portrait"), 2), full_arc),
	]);
	cx_d.update(|cx| {
		page_d.update(cx, |page, cx| {
			page.set_fixture_panels(docs_d, pages_d, sample_stats(), cx);
			page.set_fixture_waits(Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(problem.clone()), cx);
		});
	});
	settle(&mut cx_d, win_d);
	click_in_sight(&mut cx_d, win_d, ctl("head", "document"));
	settle(&mut cx_d, win_d);
	show_open_problem(&mut cx_d, win_d);
	let (sheet_img, doc_page1) = cx_d
		.update_window(win_d, |_, window, _| (window.find(reg("lesson:problem-piece-image")).bounds(), window.find(reg("doc-panel:page-1")).bounds()))
		.unwrap();
	let open_pic = headless::picture(&mut cx_d, win_d, "hw-doc-problem-open-880");
	assert!(sheet_img.size.width > sheet_img.size.height * 2.5, "the open problem's piece stretched vertically: {sheet_img:?}");
	assert!(headless::ink_in(&open_pic, sheet_img) > 500, "the open problem's piece rendered blank beside the Document panel");
	let page_ratio = f32::from(doc_page1.size.height) / f32::from(doc_page1.size.width).max(1.0);
	assert!((page_ratio - 792.0 / 612.0).abs() < 0.08, "doc-panel:page-1 shrank out of portrait aspect (ratio {page_ratio:.2}, bounds {doc_page1:?})");
	let open_breaches = check_problem_shown(&mut cx_d, win_d, crate::look::compose::Width::of(px(880.)));
	assert!(open_breaches.is_empty(), "open problem + doc panel breaches:\n{}", open_breaches.join("\n"));
}

/// The page is blank where the mark lies, so a change there is the outline itself.
#[test]
fn a_problem_shown_as_its_whole_page_is_outlined_where_it_starts() {
	let (full_page, _) = portrait_hw_fixture();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let on_page = |x: f32, y: f32, w: f32, h: f32| PageBox { page: 1, aspect: 612.0 / 792.0, x, y, w, h };
	let mut shown = |mark: Option<PageBox>| {
		let problem = OpenProblem {
			tool_call_id: SharedString::from("p_whole"),
			number: Some(SharedString::from("1")),
			statement: SharedString::from("Problem 1 statement."),
			part: None,
			piece: Some(ProblemPiece {
				file_id: SharedString::from("f_hw_portrait"),
				content_fp: None,
				parts: vec![on_page(0., 0., 1., 1.)],
				mark,
				bytes: Some(full_page.clone()),
				caption: SharedString::from("Page 1"),
			}),
			choices: None,
			figure: None,
			test: None,
		};
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.set_fixture_waits(Waits::Nothing(None), cx);
				page.set_fixture_open_problem(Some(problem), cx);
			});
		});
		settle(&mut cx, window);
		let picture = cx.update_window(window, |_, window, _| window.find(reg("lesson:problem-piece-image")).bounds()).unwrap();
		(headless::capture(&mut cx, window), picture)
	};
	let (bare, _) = shown(None);
	let (marked, picture) = shown(Some(on_page(0.1, 0.05, 0.8, 0.1)));
	// How many pixels the mark changes in the two points around a place of the page.
	let changed = |x: f32, y: f32| {
		let at = point(picture.left() + picture.size.width * x, picture.top() + picture.size.height * y);
		let tone = sample_pixel(&bare, at.x, at.y);
		headless::differing(&marked, Bounds::new(at, size(px(2.), px(2.))), tone, 24)
	};
	assert!(changed(0.5, 0.05) > 0, "no outline at the mark's top edge: {picture:?}");
	assert_eq!(changed(0.5, 0.1), 0, "the mark is an outline, so the words in it stay clear");
	assert_eq!(changed(0.5, 0.2), 0, "the outline reaches past the mark");
}

/// A panel that opens on the open problem opens where the problem stands on its page, also on one
/// several times as tall as the view.
#[test]
fn the_document_opens_at_the_open_problem_on_a_long_page() {
	let (mut cx, window, page) = open_beside_long_slides();
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.panels.documents[0].aspects = Some([0.25; 20].into());
			let mut piece = slides_piece(Some(Arc::from(PAGE_BYTES)));
			piece.parts = vec![PageBox { page: 9, aspect: 0.25, x: 0.1, y: 0.8, w: 0.8, h: 0.05 }];
			let problem = OpenProblem {
				tool_call_id: SharedString::from("p_foot"),
				number: None,
				statement: SharedString::from("Problem 9 statement."),
				part: None,
				piece: Some(piece),
				choices: None,
				figure: None,
				test: None,
			};
			page.set_fixture_open_problem(Some(problem), cx);
		});
	});
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("head", "document"));
	settle(&mut cx, window);
	let view = cx.update(|cx| page.read(cx).panels.doc_scroll.bounds());
	let sheet = bounds(&mut cx, window, reg("doc-panel:page-9"));
	assert!(sheet.size.height > view.size.height * 1.5, "the page fits its view: {sheet:?} in {view:?}");
	let (top, bottom) = (sheet.top() + sheet.size.height * 0.8, sheet.top() + sheet.size.height * 0.85);
	assert!(top >= view.top() && bottom <= view.bottom(), "the problem lies from {top} to {bottom}, out of the view {view:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the panel asks for frames at rest");
}

/// A picture that did not load, as when the file changed, says nothing of where the problem is now.
#[test]
fn a_problem_without_its_picture_has_no_place_in_the_document() {
	let (mut cx, _, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	let mut has_place = |bytes: Option<Arc<[u8]>>| {
		let problem = OpenProblem {
			tool_call_id: SharedString::from("p_place"),
			number: None,
			statement: SharedString::from("Problem 1 statement."),
			part: None,
			piece: Some(slides_piece(bytes)),
			choices: None,
			figure: None,
			test: None,
		};
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.set_fixture_open_problem(Some(problem), cx);
				page.open_problem_place().is_some()
			})
		})
	};
	assert!(has_place(Some(Arc::from(PAGE_BYTES))));
	assert!(!has_place(None), "the outline is drawn at a place that may hold another problem");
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
				details: None,
				options: Vec::new(),
				answer_text: Some(SharedString::from(r"$\lambda = 3$")),
				right_text: None,
				typed_answer: None,
				typed_right: None,
				dont_know: false,
				verdict: Some(Verdict::Right),
				thinking: None,
				files: Vec::new(),
				more: None,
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
	headless::save_picture(&mut cx, window, "matrix-and-svg-unclipped-1500");
	assert!(!math_boxes.is_empty(), "expected at least one inline math box in collapsed answered row");
	for mb in &math_boxes {
		assert!(mb.top() >= clip_b.top() - px(1.) && mb.bottom() <= clip_b.bottom() + px(1.), "collapsed matrix {mb:?} clipped vertically by {clip_b:?}");
		assert!(mb.top() >= row_b.top() - px(1.) && mb.bottom() <= row_b.bottom() + px(1.), "collapsed matrix {mb:?} overflowed row {row_b:?}");
	}
	assert!(fig_b.size.width > px(360.), "teacher SVG with right-edge label did not expand beyond 360px: {fig_b:?}");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "matrix + SVG lesson breaches:\n{}", breaches.join("\n"));
}
