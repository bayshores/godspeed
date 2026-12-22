//! Back, Forward and leaving: past places that are gone, a deleted or closed space, the chat
//! already shown opened again, an open file that left its space, the files that wait in a box left
//! behind, and a refused send.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;
use gs_json::json;
use gs_services::spaces::add_copied_file;
use gs_services::turns::review::due_reviews_for;

use super::lesson_fixture::PAGE_BYTES;
use super::progress_views::{FULL, SPARSE, two_full};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::screens_top_bar::one_chat_in_sparse;
use super::{open, settle};
use crate::derive::lesson_box::BoxAction;
use crate::frame::Frame;
use crate::kit::ctl;
use crate::pages::lesson::{Asking, Block, Failed, LessonPage, Waits};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::lesson_questions::review_pending_question;
use crate::records::progress::SpaceProgress;
use crate::writing::WritingBox;

fn space_page(id: &'static str, page: SpacePage) -> Place {
	Place::Space { id: id.into(), page }
}

fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
}

fn back(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.back(cx)));
	settle(cx, window);
	place(cx, frame)
}

fn go(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, to: Place) {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(to, cx)));
	settle(cx, window);
}

fn close_sparse(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, closed: bool) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| {
			feed.change(
				|data| {
					if let Read::Ready(spaces) = &mut data.spaces {
						spaces.iter_mut().filter(|space| space.id == SPARSE).for_each(|space| space.closed = closed);
					}
				},
				cx,
			);
		});
	});
	settle(cx, window);
}

/// With only a closed space behind it, Back stays, and the page shown keeps its place in the
/// history: Back finds it again from the next page. Reopened, the space can be gone back to.
#[test]
fn back_over_a_closed_space_keeps_the_page_shown_in_the_history() {
	let full = space_page(FULL, SpacePage::Progress);
	let (mut cx, window, frame) = open(1440., |_| two_full(clock::now_ms()), space_page(SPARSE, SpacePage::Progress));
	settle(&mut cx, window);
	go(&mut cx, window, &frame, full.clone());
	close_sparse(&mut cx, window, &frame, true);
	assert_eq!(back(&mut cx, window, &frame), full, "Back left for a closed space");
	go(&mut cx, window, &frame, Place::Settings);
	assert_eq!(back(&mut cx, window, &frame), full, "the page shown was lost from the history");
	close_sparse(&mut cx, window, &frame, false);
	assert_eq!(back(&mut cx, window, &frame), space_page(SPARSE, SpacePage::Progress), "Back did not reach the reopened space");
}

/// Deleting a space leaves it and its chats for another space, though the lists read before the
/// delete still hold them. Its chat keeps no draft, and Back does not reach it.
#[test]
fn deleting_a_space_leaves_it_and_its_chats() {
	let chat = Place::SavedLesson("chat_only".into());
	for from in [space_page(SPARSE, SpacePage::Graph), chat.clone()] {
		let (mut cx, window, frame) = open(1440., one_chat_in_sparse, chat.clone());
		settle(&mut cx, window);
		let writing = writing(&mut cx, &frame);
		cx.update(|cx| writing.update(cx, |writing, cx| writing.set_text("What is a vector?".to_owned(), cx)));
		settle(&mut cx, window);
		if from != chat {
			go(&mut cx, window, &frame, from.clone());
		}
		cx.update(|cx| frame.update(cx, |frame, cx| frame.finish_deleted_space(SPARSE.into(), &["chat_only".to_owned()], cx)));
		settle(&mut cx, window);
		let left = |place: &Place| *place != chat && place.space().is_none_or(|id| id != SPARSE);
		let after = place(&mut cx, &frame);
		assert!(left(&after), "from {from:?} the window stood at {after:?} after the delete");
		assert_eq!(cx.update(|cx| frame.read(cx).lesson_draft("chat_only")), None, "the deleted chat's draft was kept from {from:?}");
		let after_back = back(&mut cx, window, &frame);
		assert!(left(&after_back), "Back opened {after_back:?} of the deleted space");
	}
}

/// Closing the shown space leaves it for the other open one, though the list read before the close
/// still holds it as open.
#[test]
fn closing_the_shown_space_leaves_it_for_the_open_one() {
	let (_scratch, app) = silent_scratch_app();
	let (closing, other) = (new_space(&app), new_space(&app));
	let shown = Place::Space { id: closing.clone().into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_live(app.clone(), 1500., shown.clone());
	wait_until(&mut cx, window, "both spaces", |cx| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.len() == 2)));
	assert_eq!(place(&mut cx, &frame), shown);
	let after = cx.update(|cx| {
		app.stores.spaces.update_space(&closing, &json!({ "closed": true })).unwrap();
		frame.update(cx, |frame, cx| {
			frame.finish_closed_space(closing.into(), "Linear Algebra".into(), 0, cx);
			frame.place()
		})
	});
	assert_eq!(after.space(), Some(&SharedString::from(other)), "the window went to {after:?}");
}

/// A deadline's page goes with the deadline's space: closed in this window, closed outside it, or
/// deleted, when the page may have read already that its deadline is gone.
#[test]
fn a_deadlines_page_leaves_with_its_space() {
	for way in ["closed", "closed outside the window", "deleted"] {
		let (_scratch, app) = silent_scratch_app();
		let (gone, other) = (SharedString::from(new_space(&app)), new_space(&app));
		let exam = app.stores.spaces.add_deadline(&gone, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap()["id"].str_or_empty().to_owned();
		let shown = Place::Deadline(exam.into());
		let (mut cx, window, frame) = open_live(app.clone(), 1500., shown.clone());
		let (feed, page) = cx.update(|cx| (frame.read(cx).feed().clone(), frame.read(cx).deadline_detail().clone()));
		wait_until(&mut cx, window, "the deadline and both spaces", |cx| {
			cx.update(|cx| page.read(cx).detail().is_some() && feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.len() == 2))
		});
		assert_eq!(place(&mut cx, &frame), shown);
		if way == "deleted" {
			app.stores.spaces.delete_space(&gone).unwrap();
			cx.update(|cx| page.update(cx, |page, cx| page.reload(cx)));
			wait_until(&mut cx, window, "the read without the deadline", |cx| cx.update(|cx| page.read(cx).record.ready().is_some_and(Option::is_none)));
			cx.update(|cx| frame.update(cx, |frame, cx| frame.finish_deleted_space(gone.clone(), &[], cx)));
		} else {
			app.stores.spaces.update_space(&gone, &json!({ "closed": true })).unwrap();
			cx.update(|cx| match way {
				"closed" => frame.update(cx, |frame, cx| frame.finish_closed_space(gone.clone(), "Linear Algebra".into(), 0, cx)),
				_ => feed.update(cx, |feed, cx| feed.close_space(&gone, cx)),
			});
		}
		settle(&mut cx, window);
		let after = place(&mut cx, &frame);
		assert_eq!(after.space(), Some(&SharedString::from(other)), "its space {way}, the window stood at {after:?}");
	}
}

fn file_open(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, space: &str) -> bool {
	cx.update(|cx| frame.read(cx).view_state().open_right_file(space).is_some())
}

fn change_progress(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, space: &str, change: impl FnOnce(&mut Read<SpaceProgress>)) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| feed.change(|data| change(data.progress.get_mut(&SharedString::from(space.to_owned())).unwrap()), cx));
	});
}

fn without_file(read: &mut Read<SpaceProgress>, file_id: &str) {
	if let Read::Ready(progress) = read {
		progress.space_files.retain(|file| &*file.id != file_id);
	}
}

/// A file moved to the Trash while it is open closes with it, on the page shown or as the learner
/// comes back to the space. A read of the space that failed says nothing about its files.
#[test]
fn an_open_file_closes_once_it_has_left_its_space() {
	let page = space_page(PROB, SpacePage::Progress);
	for away in [false, true] {
		let (mut cx, window, frame) = open(1440., |_| one_window_snapshot(clock::now_ms(), 4, true, false), page.clone());
		settle(&mut cx, window);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(PROB.into(), "f_l1".into(), 1, false, cx)));
		settle(&mut cx, window);
		if away {
			go(&mut cx, window, &frame, Place::Settings);
		}
		change_progress(&mut cx, &frame, PROB, |read| without_file(read, "f_l1"));
		settle(&mut cx, window);
		if away {
			go(&mut cx, window, &frame, page.clone());
		}
		assert!(!file_open(&mut cx, &frame, PROB), "the file that left the space stayed open (away: {away})");
	}

	let (mut cx, window, frame) = open(1440., |_| one_window_snapshot(clock::now_ms(), 4, true, false), page);
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(PROB.into(), "f_l1".into(), 1, false, cx)));
	change_progress(&mut cx, &frame, PROB, |read| *read = Read::Failed("unread".to_owned()));
	settle(&mut cx, window);
	assert!(file_open(&mut cx, &frame, PROB), "a failed read closed the file");
}

/// The list the window holds can be older than the space's record: a file the record has stays open.
#[test]
fn an_open_file_the_record_still_has_stays_open() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let file_id = add_copied_file(&app, &space_id, "notes.md", b"# Eigenvalues\n").unwrap()["id"].str_or_empty().to_owned();
	let shown = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_live(app.clone(), 1500., shown);
	wait_until(&mut cx, window, "the space's files", |cx| {
		cx.update(|cx| {
			let data = frame.read(cx).feed().read(cx).data();
			data.spaces.ready().is_some() && data.progress.get(&SharedString::from(space_id.clone())).and_then(|read| read.ready()).is_some_and(|progress| !progress.space_files.is_empty())
		})
	});
	cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(space_id.clone().into(), file_id.clone().into(), 1, false, cx)));
	change_progress(&mut cx, &frame, &space_id, |read| without_file(read, &file_id));
	assert!(file_open(&mut cx, &frame, &space_id), "an older list closed a file the space has");

	app.stores.spaces.save_files(&space_id, Vec::new(), &[]).unwrap();
	change_progress(&mut cx, &frame, &space_id, |read| without_file(read, &file_id));
	assert!(!file_open(&mut cx, &frame, &space_id), "the file that left the record stayed open");
}

fn writing(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<WritingBox> {
	cx.update(|cx| frame.read(cx).lesson().read(cx).writing.clone())
}

/// Writes `bytes` as the file `name` beside the scratch app's settings.
fn file_in(app: &gs_services::App, name: &str, bytes: &[u8]) -> PathBuf {
	let path = app.paths.settings_file.with_file_name(name);
	gs_base::fsx::write_atomic(&path, bytes, None).unwrap();
	path
}

fn attach(cx: &mut HeadlessAppContext, window: AnyWindowHandle, writing: &Entity<WritingBox>, file: PathBuf) {
	cx.update(|cx| writing.update(cx, |writing, cx| writing.attach_paths(&[file], cx)));
	wait_for_file(cx, window, writing);
}

fn wait_for_file(cx: &mut HeadlessAppContext, window: AnyWindowHandle, writing: &Entity<WritingBox>) {
	wait_until(cx, window, "the file to be attached", |cx| {
		cx.update(|cx| {
			let writing = writing.read(cx);
			writing.has_files() && !writing.is_loading_files()
		})
	});
}

fn new_space(app: &Arc<gs_services::App>) -> String {
	app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].str_or_empty().to_owned()
}

fn new_chat(app: &Arc<gs_services::App>, space_id: &str, title: &str) -> SharedString {
	app.stores.chats.create_chat(title, Some("study"), Some(space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned().into()
}

/// The chat already shown, picked again in the sidebar or in Search, keeps the file waiting in its box.
#[test]
fn opening_the_chat_already_shown_keeps_its_attachments() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "Eigenvalues");
	let page = file_in(&app, "page.png", PAGE_BYTES);
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(chat.clone()));
	settle(&mut cx, window);
	let writing = writing(&mut cx, &frame);
	attach(&mut cx, window, &writing, page);

	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.open_sidebar_chat(space_id.into(), chat.clone(), window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| writing.read(cx).has_files()), "the sidebar's row emptied the box of the chat it was in");

	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.open_saved_chat(chat.clone(), window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| writing.read(cx).has_files()), "Search emptied the box of the chat it was in");
	assert_eq!(place(&mut cx, &frame), Place::SavedLesson(chat));
}

/// The files waiting in a chat's box stay with that chat, and those in a space's Ask box stay in it,
/// while the learner is on another page.
#[test]
fn the_files_waiting_in_a_box_are_there_when_the_learner_comes_back() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let first = new_chat(&app, &space_id, "Eigenvalues");
	let second = new_chat(&app, &space_id, "Matrices");
	let page = file_in(&app, "page.png", PAGE_BYTES);
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(first.clone()));
	settle(&mut cx, window);
	let writing = writing(&mut cx, &frame);
	attach(&mut cx, window, &writing, page.clone());
	go(&mut cx, window, &frame, Place::SavedLesson(second));
	assert!(!cx.update(|cx| writing.read(cx).has_files()), "the file went into another chat's box");
	go(&mut cx, window, &frame, Place::SavedLesson(first));
	assert!(cx.update(|cx| writing.read(cx).has_files()), "the chat's box lost its file");

	let space = Place::Space { id: space_id.into(), page: SpacePage::Progress };
	go(&mut cx, window, &frame, space.clone());
	let ask = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone());
	attach(&mut cx, window, &ask, page);
	go(&mut cx, window, &frame, Place::Settings);
	go(&mut cx, window, &frame, space);
	assert!(cx.update(|cx| ask.read(cx).has_files()), "the Ask box lost its file");
}

/// A file still being read as the learner leaves its chat is read again when they come back, and
/// never lands in the box of the chat they went to.
#[test]
fn a_file_still_being_read_waits_in_the_chat_it_was_added_to() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let first = new_chat(&app, &space_id, "Eigenvalues");
	let second = new_chat(&app, &space_id, "Matrices");
	let page = file_in(&app, "page.png", PAGE_BYTES);
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(first.clone()));
	settle(&mut cx, window);
	let writing = writing(&mut cx, &frame);
	for (away, other_chat) in [(Place::SavedLesson(second), true), (Place::Settings, false)] {
		// Added and left in one step, so the read cannot have ended.
		cx.update(|cx| {
			writing.update(cx, |writing, cx| writing.attach_paths(std::slice::from_ref(&page), cx));
			assert!(writing.read(cx).is_loading_files());
			frame.update(cx, |frame, cx| frame.go(away, cx));
		});
		settle(&mut cx, window);
		if other_chat {
			assert!(!cx.update(|cx| writing.read(cx).has_files() || writing.read(cx).is_loading_files()), "the file went into another chat's box");
		}
		go(&mut cx, window, &frame, Place::SavedLesson(first.clone()));
		wait_for_file(&mut cx, window, &writing);
		assert_eq!(cx.update(|cx| writing.update(cx, |writing, cx| writing.take_drafts(cx).len())), 1, "the box holds its one file");
	}
}

/// Words sent past a question take what was half typed as its answer off the page. When that send
/// is refused, the question comes back with those words.
#[test]
fn a_refused_send_puts_the_half_typed_answer_back() {
	const ANSWER: &str = "Mostly in the morn";
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "My week");
	let line = json!({ "role": "user", "id": "u1", "content": "Plan my week.", "timestamp": 1 });
	let asked = json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "ask_user_question", "arguments": { "question": "When do you study?" } }], "timestamp": 2 });
	app.stores.chats.save_messages(&chat, &[line, asked]).unwrap();
	let cut = file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut");
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(chat));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the question", |cx| cx.update(|cx| matches!(lesson.read(cx).waits, Waits::Asking(_))));
	let writing = writing(&mut cx, &frame);
	attach(&mut cx, window, &writing, cut);
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.set_written_text(ANSWER.to_owned());
			page.press(BoxAction::Send, cx);
			assert!(matches!(page.waits, Waits::Nothing(_)), "the send did not go past the question");
			assert_eq!(page.written_text(cx), "");
		});
	});
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	cx.update(|cx| {
		let page = lesson.read(cx);
		assert!(matches!(page.waits, Waits::Asking(_)), "the question did not come back");
		assert_eq!(page.written_text(cx), ANSWER, "the half typed answer was lost");
		assert!(writing.read(cx).has_files(), "the file was lost");
	});
}

/// Try again after a refused send sends the box as it stands, never an older turn: refused once
/// more while it holds the unreadable file, and sent once when the learner takes that file out.
#[test]
fn try_again_after_a_refused_send_sends_the_words_once() {
	const WORDS: &str = "What about Friday?";
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "My week");
	app.stores.chats.save_messages(&chat, &[json!({ "role": "user", "id": "u1", "content": "Plan my week.", "timestamp": 1 })]).unwrap();
	let sent = |app: &gs_services::App| -> Vec<String> {
		let record = app.stores.chats.get_chat(&chat).unwrap();
		record["messages"].items().iter().filter(|message| message["role"].as_str() == Some("user")).map(gs_json::stringify).collect()
	};
	let cut = file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut");
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the saved words", |cx| cx.update(|cx| !lesson.read(cx).blocks.is_empty()));
	let writing = writing(&mut cx, &frame);
	attach(&mut cx, window, &writing, cut);
	cx.update(|cx| {
		writing.update(cx, |writing, cx| writing.set_text(WORDS.to_owned(), cx));
		lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
	});
	for _ in 0..2 {
		wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.as_ref().is_some_and(|failed| failed.line.contains("cut.jpg"))));
		assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), WORDS, "the refused words were lost");
		assert!(cx.update(|cx| writing.read(cx).has_files()), "the refused file was lost");
		assert_eq!(sent(&app).len(), 1, "a refused message reached the record");
		cx.update(|cx| lesson.update(cx, |page, cx| page.retry(cx)));
	}
	wait_until(&mut cx, window, "the third refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));

	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "remove-file-0"), cx)).unwrap();
	settle(&mut cx, window);
	cx.update(|cx| lesson.update(cx, |page, cx| page.retry(cx)));
	wait_until(&mut cx, window, "the reply to end", |cx| sent(&app).len() > 1 && cx.update(|cx| !lesson.read(cx).busy()));
	let words = sent(&app).iter().filter(|message| message.contains(WORDS)).count();
	assert_eq!((sent(&app).len(), words), (2, 1), "Try again did not send the words exactly once");
	assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), "", "the sent words stayed in the box");
}

/// A From earlier answer the disk refuses opens its card again with a line and no Try again, and
/// answering again saves it once.
#[cfg(unix)]
#[test]
fn a_review_answer_that_was_not_saved_can_be_given_again() {
	use std::os::unix::fs::PermissionsExt as _;

	let (_scratch, app) = silent_scratch_app();
	let path = json!({ "goal": "backend", "topics": [{ "id": "pth_git", "name": "Git", "covers": "Commits." }] });
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Backend", "path": path })).unwrap()["id"].str_or_empty().to_owned();
	let new_lesson = |title: &str| -> SharedString { app.stores.chats.create_chat(title, Some(ChatKind::Chat.name()), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned().into() };
	let earlier = new_lesson("Git");
	let asked = json!({ "role": "assistant", "id": "m1", "timestamp": 1, "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {
		"type": "check", "nodeId": "pth_git", "standalone": true, "question": "What is a commit?",
		"options": [{ "label": "A snapshot" }, { "label": "A folder" }], "correctAnswer": "A snapshot", "explanation": "It records every file."
	} }] });
	let answered = json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2,
		"details": { "kind": "quiz", "correct": true, "answeredAt": "2020-01-01T12:00:00.000Z", "answers": [{ "index": 1, "label": "A snapshot" }] } });
	app.stores.chats.save_messages(&earlier, &[asked, answered]).unwrap();
	let chat = new_lesson("Branches");
	let due = due_reviews_for(&app, Some(&space_id)).unwrap();
	let question = review_pending_question(&due[0]).expect("a question is due");
	let saved = |app: &gs_services::App| {
		let record = app.stores.chats.get_chat(&chat).unwrap();
		record["messages"].items().iter().filter(|message| message["customType"].as_str() == Some("review")).count()
	};

	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
	cx.update(|cx| lesson.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx)));
	settle(&mut cx, window);

	// A chat is saved through a new file beside it, which a read-only folder refuses.
	let mode = |mode| std::fs::set_permissions(&app.paths.chats, std::fs::Permissions::from_mode(mode)).unwrap();
	mode(0o555);
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.pick(0, cx);
			page.rate(5, cx);
			page.submit_answer(cx);
		});
	});
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	mode(0o755);
	cx.update(|cx| {
		let page = lesson.read(cx);
		let Waits::Asking(asking) = &page.waits else { panic!("the question went away: {}", page.failure.as_ref().map_or("", |failed| failed.line.as_ref())) };
		assert!(asking.sent.is_none() && asking.review_row.is_none() && asking.judged.is_none(), "the card stayed locked as answered");
		assert!(!page.failure.as_ref().is_some_and(Failed::has_key), "Try again showed, which would ask the teacher for a reply");
	});

	cx.update(|cx| lesson.update(cx, |page, cx| page.submit_answer(cx)));
	wait_until(&mut cx, window, "the answer to be saved", |_| saved(&app) > 0);
	assert_eq!(saved(&app), 1, "the answer was saved twice");
	assert!(cx.update(|cx| lesson.read(cx).failure.is_none()), "the line outlived the saved answer");
}

/// A refused send takes back only the plate it put on the page. A read of the record may have
/// dropped that plate by then, and the learner's older words stay.
#[test]
fn a_refused_send_leaves_the_older_words_when_its_own_plate_is_already_gone() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "My week");
	app.stores.chats.save_messages(&chat, &[json!({ "role": "user", "id": "u1", "content": "Plan my week.", "timestamp": 1 })]).unwrap();
	let cut = file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut");
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(chat));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let shows_older = |page: &LessonPage| matches!(page.blocks.last(), Some(Block::Plate(words, _)) if words.as_ref() == "Plan my week.");
	wait_until(&mut cx, window, "the saved words", |cx| cx.update(|cx| shows_older(lesson.read(cx))));
	let writing = writing(&mut cx, &frame);
	attach(&mut cx, window, &writing, cut);
	cx.update(|cx| {
		writing.update(cx, |writing, cx| writing.set_text("What about Friday?".to_owned(), cx));
		lesson.update(cx, |page, cx| {
			page.press(BoxAction::Send, cx);
			Rc::make_mut(&mut page.blocks).pop();
			assert!(shows_older(page), "the send put its own plate last");
		});
	});
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	assert!(cx.update(|cx| shows_older(lesson.read(cx))), "the refusal took the older words off the page");
}

/// A send the services refuse after the learner left its chat keeps its words as that chat's draft
/// and its file in that chat's box, and a notice says why, on another chat and on a page that is no chat.
#[test]
fn a_send_refused_after_leaving_its_chat_keeps_the_words_and_says_why() {
	const WORDS: &str = "What does this page say?";
	for to_a_chat in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let first = new_chat(&app, &space_id, "Eigenvalues");
		let second = new_chat(&app, &space_id, "Matrices");
		let cut = file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut");
		let to = if to_a_chat { Place::SavedLesson(second) } else { Place::Settings };
		let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(first.clone()));
		settle(&mut cx, window);
		let writing = writing(&mut cx, &frame);
		attach(&mut cx, window, &writing, cut);

		cx.update(|cx| {
			writing.update(cx, |writing, cx| writing.set_text(WORDS.to_owned(), cx));
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
			assert!(!writing.read(cx).has_files(), "Send did not take the box's file");
			frame.update(cx, |frame, cx| frame.go(to.clone(), cx));
		});
		wait_until(&mut cx, window, "the refused words and the notice", |cx| {
			cx.update(|cx| {
				let frame = frame.read(cx);
				let kept = frame.lesson_draft(&first).is_some_and(|draft| draft.composer == WORDS);
				kept && frame.notice_words().iter().any(|words| words.contains("Can't read cut.jpg."))
			})
		});
		assert_eq!(place(&mut cx, &frame), to);
		if to_a_chat {
			let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
			assert!(cx.update(|cx| lesson.read(cx).failure.is_none()), "the other chat shows the refusal as its own");
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), "", "the words went into the other chat's box");
			assert!(!cx.update(|cx| writing.read(cx).has_files()), "the file went into the other chat's box");
			go(&mut cx, window, &frame, Place::SavedLesson(first));
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), WORDS);
			assert!(cx.update(|cx| writing.read(cx).has_files()), "the file did not go back in its chat's box");
		}
	}
}
