//! What the writing box keeps: its files as the learner moves between pages, opens the shown chat
//! again or closes the window and opens it again, a file still being read, and what comes back when a
//! send or a review answer is refused, or added while a new chat is being made, and when End plan is
//! undone. Also when the words being typed are saved, and what the file pickers and drops of a closed
//! window bring, those of Settings too.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, ElementId, Entity, EntityInputHandler as _, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_core::contracts::chat::ChatKind;
use gs_json::{Json, json};
use gs_services::turns::review::{ReviewReply, answer_review, due_reviews_for};

use super::lesson_fixture::PAGE_BYTES;
use super::screens_ask::{sample_models, unhealthy_setup};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_moves::{go, new_space, writing};
use super::screens_tab_row::found;
use super::{HEIGHT, click_and_settle, open, place, settle, views};
use crate::derive::lesson_box::BoxAction;
use crate::derive::settings_agent::AgentHealthSummary;
use crate::frame::Frame;
use crate::frame::kept_files::refusals_waiting;
use crate::headless;
use crate::kit::ctl;
use crate::kit::files_in::tests::answer_picker;
use crate::look::ActiveLook as _;
use crate::look::ground::Backdrop;
use crate::os::menus::CloseWindow;
use crate::pages::ask::{AskFixture, ask_draft_key};
use crate::pages::lesson::{Asking, Block, Failed, LessonPage, Waits};
use crate::pages::lesson_panels::LessonDialogKind;
use crate::pages::lesson_state::TryAgain;
use crate::pages::{Place, SpacePage, lesson_sent};
use crate::records::lesson::PendingQuestion;
use crate::records::lesson_panels::dismiss_problem_now;
use crate::records::lesson_questions::review_pending_question;
use crate::records::send::NOT_SENT;
use crate::records::settings_page::{BackgroundKind, read_settings_snapshot};
use crate::view_state::{QuestionDraft, ViewStateStore};
use crate::writing::WritingBox;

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

/// Asked for again from the teacher's sheet, the chat already shown keeps the choices picked and the
/// place read to. Back from another page it is read again.
#[test]
fn a_move_to_the_chat_already_shown_keeps_the_learners_place_in_it() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = Place::SavedLesson(new_chat(&app, &space_id, "Eigenvalues"));
	let (mut cx, window, frame) = open_live(app, 1500., chat.clone());
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.homework.problem_picked = vec![1];
			page.set_scrolled_up(true, cx);
		});
	});
	let kept = |cx: &mut HeadlessAppContext| cx.update(|cx| (lesson.read(cx).is_record_loaded(), lesson.read(cx).homework.problem_picked.clone(), lesson.read(cx).following));

	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(chat.clone(), cx)));
	assert_eq!(kept(&mut cx), (true, vec![1], false), "the chat already shown was read again");
	go(&mut cx, window, &frame, Place::Settings);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(chat, cx)));
	assert!(!kept(&mut cx).0, "back from Settings, the chat was not read again");
	wait_until(&mut cx, window, "the chat again", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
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

/// On the Mac the app runs on with its window closed. The window opened next has the words and the
/// file of a chat the learner had left, and those of the Ask box.
#[test]
fn a_window_opened_again_has_what_waited_in_the_closed_ones_boxes() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = Place::SavedLesson(new_chat(&app, &space_id, "Eigenvalues"));
	let space = Place::Space { id: space_id.into(), page: SpacePage::Progress };
	let page = file_in(&app, "page.png", PAGE_BYTES);
	let mut cx = headless::context();
	cx.allow_parking();
	let open = |cx: &mut HeadlessAppContext| {
		let (window, frame) = headless::open(cx, size(px(1500.), px(HEIGHT)), |window, cx| {
			let store = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
			cx.new(|cx| Frame::launch(app.clone(), store, false, None, window, cx))
		});
		settle(cx, window);
		let ask = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone());
		let lesson = writing(cx, &frame);
		(window, frame, [(chat.clone(), lesson, "What is this step?"), (space.clone(), ask, "Explain this problem.")])
	};

	let (window, frame, boxes) = open(&mut cx);
	for (at, writing, words) in boxes {
		go(&mut cx, window, &frame, at);
		cx.update(|cx| writing.update(cx, |writing, cx| writing.set_text(words.to_owned(), cx)));
		attach(&mut cx, window, &writing, page.clone());
	}
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
	cx.run_until_parked();
	assert!(cx.update(|cx| cx.windows().is_empty()), "the window stayed open");

	let (window, frame, boxes) = open(&mut cx);
	for (at, writing, words) in boxes {
		go(&mut cx, window, &frame, at.clone());
		let (held, files) = cx.update(|cx| {
			let writing = writing.read(cx);
			(writing.text(cx), writing.tray().files().len())
		});
		assert_eq!((held.as_ref(), files), (words, 1), "the box at {at:?} lost its words or its file");
	}
}

/// Try again on refused words waits for a file being read into the box, as Send does: its key is
/// off, and a press keeps the line it would send after.
#[test]
fn try_again_waits_for_a_file_being_read_into_the_box() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "Eigenvalues");
	let page = file_in(&app, "page.png", PAGE_BYTES);
	let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(chat));
	settle(&mut cx, window);
	let (lesson, writing) = (cx.update(|cx| frame.read(cx).lesson().clone()), writing(&mut cx, &frame));
	let refused = Failed { line: "It failed.".into(), again: TryAgain::SendBox };
	cx.update(|cx| {
		lesson.update(cx, |lesson, cx| {
			lesson.failure = Some(refused.clone());
			lesson.writing.update(cx, |writing, cx| {
				writing.set_text("And this page?".to_owned(), cx);
				writing.attach_paths(std::slice::from_ref(&page), cx);
			});
			// In the same step, so the read cannot have ended.
			assert!(lesson.retry_waits(cx), "Try again did not wait for the file");
			lesson.retry(cx);
			assert_eq!((lesson.failure.as_ref(), lesson.busy()), (Some(&refused), false), "Try again took its line away and sent nothing");
		});
	});
	wait_for_file(&mut cx, window, &writing);
	assert!(!cx.update(|cx| lesson.read(cx).retry_waits(cx)), "Try again waits on a file that is read");
	assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), "And this page?");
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

/// A new chat in a space where an answer in an older one makes a From earlier question due: the
/// space, the chat and the question.
fn due_review(app: &Arc<gs_services::App>) -> (String, SharedString, PendingQuestion) {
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
	let due = due_reviews_for(app, Some(&space_id)).unwrap();
	let question = review_pending_question(&due[0]).expect("a question is due");
	(space_id, chat, question)
}

/// A chat is saved through a new file beside it, which a read-only folder refuses.
pub(super) fn refuse_chat_saves(app: &gs_services::App, refuse: bool) {
	use std::os::unix::fs::PermissionsExt as _;
	std::fs::set_permissions(&app.paths.chats, std::fs::Permissions::from_mode(if refuse { 0o555 } else { 0o755 })).unwrap();
}

/// A From earlier answer the disk refuses opens its card again with a line and no Try again, and
/// answering again saves it once.
#[test]
fn a_review_answer_that_was_not_saved_can_be_given_again() {
	let (_scratch, app) = silent_scratch_app();
	let (_, chat, question) = due_review(&app);
	let saved = |app: &gs_services::App| {
		let record = app.stores.chats.get_chat(&chat).unwrap();
		record["messages"].items().iter().filter(|message| message["customType"].as_str() == Some("review")).count()
	};

	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
	cx.update(|cx| lesson.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx)));
	settle(&mut cx, window);

	refuse_chat_saves(&app, true);
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.pick(0, cx);
			page.rate(5, cx);
			page.submit_answer(cx);
		});
	});
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	refuse_chat_saves(&app, false);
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

/// A From earlier card whose question was answered in another chat meanwhile goes with the first send
/// beside it, which is refused. The words are back in the box, and sent again they are saved.
#[test]
fn a_question_from_earlier_answered_elsewhere_refuses_one_send_only() {
	const WORDS: &str = "Is a branch a copy?";
	let (_scratch, app) = silent_scratch_app();
	let (space_id, chat, question) = due_review(&app);
	let elsewhere = app.stores.chats.create_chat("Merges", Some(ChatKind::Chat.name()), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
	let of = question.review_of().unwrap().clone();
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx);
			page.plan_running = true;
		});
	});
	settle(&mut cx, window);
	let answer = json!({ "kind": "quiz", "dontKnow": false, "correct": true, "answers": [{ "index": 1, "label": "A snapshot", "value": "A snapshot" }], "confidence": 80 });
	assert_eq!(answer_review(&app, &elsewhere, &of, &answer).unwrap(), ReviewReply::Done, "the question was not open in the other chat");

	let writing = writing(&mut cx, &frame);
	let send = |cx: &mut HeadlessAppContext| cx.update(|cx| lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx)));
	cx.update(|cx| writing.update(cx, |writing, cx| writing.set_text(WORDS.to_owned(), cx)));
	send(&mut cx);
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	cx.update(|cx| {
		let page = lesson.read(cx);
		assert_eq!(page.failure.as_ref().map(|failed| failed.line.as_ref()), Some("That question from earlier is no longer open."));
		assert!(!matches!(&page.waits, Waits::Asking(asking) if asking.question.is_review()), "the card stayed, so every send would be refused");
		assert_eq!(writing.read(cx).text(cx), WORDS, "the refused words were lost");
	});

	send(&mut cx);
	let saved = |app: &gs_services::App| gs_json::stringify(&app.stores.chats.get_chat(&chat).unwrap()["messages"]).contains(WORDS);
	wait_until(&mut cx, window, "the reply to end", |cx| saved(&app) && cx.update(|cx| !lesson.read(cx).busy()));
	assert!(cx.update(|cx| lesson.read(cx).failure.is_none()), "the second send was refused too");
}

/// The teacher's question waiting behind a question from earlier shows once that one is skipped, or
/// answered.
#[test]
fn the_teachers_question_shows_once_the_one_from_earlier_is_done() {
	for skips in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let (_, chat, question) = due_review(&app);
		let line = json!({ "role": "user", "id": "u1", "content": "Teach me branches.", "timestamp": 1 });
		let asked = json!({ "role": "assistant", "id": "m2", "timestamp": 2, "content": [{ "type": "toolCall", "id": "q2", "name": "quiz", "arguments": {
			"type": "check", "question": "What is a branch?", "options": [{ "label": "A name for a commit" }, { "label": "A copy" }], "correctAnswer": "A name for a commit"
		} }] });
		app.stores.chats.save_messages(&chat, &[line, asked]).unwrap();
		let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(chat));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		let teachers_shows = |cx: &mut HeadlessAppContext| cx.update(|cx| matches!(&lesson.read(cx).waits, Waits::Asking(asking) if asking.question.tool_call_id.as_ref() == "q2"));
		wait_until(&mut cx, window, "the teacher's question", teachers_shows);
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx);
				if skips {
					page.skip_review(cx);
				} else {
					page.pick(0, cx);
					page.rate(5, cx);
					page.submit_answer(cx);
				}
			});
		});
		assert!(!teachers_shows(&mut cx));
		wait_until(&mut cx, window, "the teacher's question again", teachers_shows);
	}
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

/// A chat with a homework problem open that has three choices.
fn chat_with_choices(app: &Arc<gs_services::App>) -> SharedString {
	let space_id = new_space(app);
	let chat = new_chat(app, &space_id, "Problem set 3");
	let posed = json!({ "role": "assistant", "id": "m1", "timestamp": 1, "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": {
		"number": "3", "statement": "Which one is prime?", "choices": ["4", "7", "9"]
	} }] });
	let shown = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false, "timestamp": 2, "details": {} });
	app.stores.chats.save_messages(&chat, &[posed, shown]).unwrap();
	chat
}

fn picks(cx: &mut HeadlessAppContext, lesson: &Entity<LessonPage>) -> Vec<usize> {
	cx.update(|cx| lesson.read(cx).homework.problem_picked.clone())
}

/// The pick on an open problem waits in its chat while the learner is on another page, until it is
/// sent.
#[test]
fn a_pick_on_an_open_problem_is_there_when_the_learner_comes_back() {
	let (_scratch, app) = silent_scratch_app();
	let chat = chat_with_choices(&app);
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let is_open = |cx: &mut HeadlessAppContext| cx.update(|cx| lesson.read(cx).is_record_loaded() && lesson.read(cx).homework.open_problem.is_some());
	let away_and_back = |cx: &mut HeadlessAppContext| {
		go(cx, window, &frame, Place::Settings);
		go(cx, window, &frame, Place::SavedLesson(chat.clone()));
		wait_until(cx, window, "the problem again", is_open);
	};
	wait_until(&mut cx, window, "the problem", is_open);
	cx.update(|cx| lesson.update(cx, |page, cx| page.pick_problem_choice(1, cx)));
	away_and_back(&mut cx);
	assert_eq!(picks(&mut cx, &lesson), [1], "the pick was lost on another page");

	cx.update(|cx| lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx)));
	let saved = |app: &gs_services::App| gs_json::stringify(&app.stores.chats.get_chat(&chat).unwrap()["messages"]).contains("I picked B.");
	wait_until(&mut cx, window, "the reply to end", |cx| saved(&app) && cx.update(|cx| !lesson.read(cx).busy()));
	assert_eq!(picks(&mut cx, &lesson), [0_usize; 0], "the pick stayed after it was sent");
	away_and_back(&mut cx);
	assert_eq!(picks(&mut cx, &lesson), [0_usize; 0], "a sent pick came back");
}

/// What a chat's draft held for a problem and a question that both closed while the learner was on
/// another page goes as they come back. Kept, it would hold back each page the teacher opens there.
#[test]
fn a_pick_on_what_closed_while_the_learner_was_away_leaves_the_draft() {
	let (_scratch, app) = silent_scratch_app();
	let chat = chat_with_choices(&app);
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let held = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson_draft(&chat).map(|draft| draft.questions.keys().cloned().collect::<Vec<_>>()));
	let add = |message: Json| {
		let mut messages = app.stores.chats.get_chat(&chat).unwrap()["messages"].as_arr().unwrap().to_vec();
		messages.push(message);
		app.stores.chats.save_messages(&chat, &messages).unwrap();
	};
	wait_until(&mut cx, window, "the problem", |cx| cx.update(|cx| lesson.read(cx).homework.open_problem.is_some()));
	cx.update(|cx| lesson.update(cx, |page, cx| page.pick_problem_choice(1, cx)));
	settle(&mut cx, window);
	assert_eq!(held(&mut cx), Some(vec!["p1".to_owned()]));
	go(&mut cx, window, &frame, Place::Settings);
	dismiss_problem_now(&app, &chat, "p1").unwrap();
	let args = json!({ "question": "Is 9 prime?", "options": [{ "label": "Yes" }, { "label": "No" }] });
	add(json!({ "role": "assistant", "id": "m9", "timestamp": 9, "content": [{ "type": "toolCall", "id": "q9", "name": "ask_user_question", "arguments": args }] }));
	go(&mut cx, window, &frame, Place::SavedLesson(chat.clone()));
	wait_until(&mut cx, window, "the question", |cx| cx.update(|cx| matches!(lesson.read(cx).waits, Waits::Asking(_))));
	settle(&mut cx, window);
	assert_eq!(held(&mut cx), None, "the draft kept a pick on a closed problem");

	cx.update(|cx| lesson.update(cx, |page, cx| page.pick(1, cx)));
	settle(&mut cx, window);
	assert_eq!(held(&mut cx), Some(vec!["q9".to_owned()]));
	go(&mut cx, window, &frame, Place::Settings);
	add(json!({ "role": "toolResult", "toolCallId": "q9", "toolName": "ask_user_question", "isError": false, "timestamp": 10, "content": "No", "details": {} }));
	go(&mut cx, window, &frame, Place::SavedLesson(chat.clone()));
	wait_until(&mut cx, window, "the chat again", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
	settle(&mut cx, window);
	assert_eq!(held(&mut cx), None, "the draft kept a pick on an answered question");
}

/// A refused send of a pick lights it again and puts back only the words typed beside it, so
/// another pick sent next says one pick.
#[test]
fn a_refused_pick_on_an_open_problem_lights_again() {
	const WORK: &str = "It has no other factors.";
	let (_scratch, app) = silent_scratch_app();
	let chat = chat_with_choices(&app);
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	wait_until(&mut cx, window, "the problem", |cx| cx.update(|cx| lesson.read(cx).homework.open_problem.is_some()));
	let writing = writing(&mut cx, &frame);
	let pick_and_send = |cx: &mut HeadlessAppContext, at: usize| {
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				page.pick_problem_choice(at, cx);
				page.press(BoxAction::Send, cx);
			});
		});
	};
	attach(&mut cx, window, &writing, file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut"));
	cx.update(|cx| writing.update(cx, |writing, cx| writing.set_text(WORK.to_owned(), cx)));
	pick_and_send(&mut cx, 0);
	wait_until(&mut cx, window, "the refusal", |cx| cx.update(|cx| lesson.read(cx).failure.is_some()));
	assert_eq!(picks(&mut cx, &lesson), [0], "the refused pick did not light again");
	assert_eq!(cx.update(|cx| writing.read(cx).text(cx)), WORK, "the box holds more than what was typed");

	cx.update(|cx| writing.update(cx, |writing, cx| writing.take_drafts(cx)));
	pick_and_send(&mut cx, 1);
	let sent = |app: &gs_services::App| gs_json::stringify(&app.stores.chats.get_chat(&chat).unwrap()["messages"]);
	wait_until(&mut cx, window, "the reply to end", |cx| sent(&app).contains("I picked") && cx.update(|cx| !lesson.read(cx).busy()));
	let sent = sent(&app);
	assert!(sent.contains("I picked B.") && sent.contains(WORK) && !sent.contains("I picked A"), "the message names an old pick: {sent}");
}

/// A window on `chat` whose drafts are the saved ones. Nothing runs yet that waited to.
fn open_on(cx: &mut HeadlessAppContext, app: &Arc<gs_services::App>, chat: &SharedString) -> (AnyWindowHandle, Entity<Frame>) {
	headless::open(cx, size(px(1500.), px(HEIGHT)), |window, cx| {
		let store = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
		cx.new(|cx| {
			let mut frame = Frame::launch(app.clone(), store, false, None, window, cx);
			frame.open_at(Place::SavedLesson(chat.clone()), cx);
			frame
		})
	})
}

/// A window that has just sent `words` with a file the services refuse, before the answer lands.
fn just_sent(cx: &mut HeadlessAppContext, app: &Arc<gs_services::App>, chat: &SharedString, words: &str) -> (AnyWindowHandle, Entity<Frame>) {
	let (window, frame) = open_on(cx, app, chat);
	settle(cx, window);
	let writing = writing(cx, &frame);
	attach(cx, window, &writing, file_in(app, "cut.jpg", b"\xff\xd8\xff\xe0 cut"));
	cx.update(|cx| {
		writing.update(cx, |writing, cx| writing.set_text(words.to_owned(), cx));
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
		assert_eq!(writing.read(cx).text(cx), "", "Send left the words in the box");
	});
	(window, frame)
}

fn close(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
	assert!(cx.update(|cx| cx.windows().is_empty()), "the window stayed open");
}

/// Runs the app on with its window closed until `done`.
fn run_on(cx: &mut HeadlessAppContext, what: &str, done: impl Fn(&mut App) -> bool) {
	let ended = (0..200).any(|_| {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.run_until_parked();
		std::thread::sleep(Duration::from_millis(15));
		cx.update(&done)
	});
	assert!(ended, "waited for {what} with no window open");
}

fn wait_for_notices(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, names: &[&str]) {
	wait_until(cx, window, "a notice for each refused file", |cx| {
		let said = cx.update(|cx| frame.read(cx).notice_words());
		names.iter().all(|name| said.iter().any(|words| words.contains(name)))
	});
}

/// A closed window is let go, whichever pages it showed. On the Mac the app runs on, and a window
/// kept in memory would go on taking the answers meant for the next one.
#[test]
fn a_closed_window_is_let_go() {
	let space: SharedString = "spc_prob".into();
	let of_space = |page| Place::Space { id: space.clone(), page };
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), of_space(SpacePage::Progress));
	let mock = Place::Mock { space: space.clone(), mock: "mock_11223344".into() };
	let places = [of_space(SpacePage::Graph), Place::Graph, Place::Settings, Place::NewSpace, Place::Deadline("dl_mid".into()), mock, Place::SavedLesson("chat_bayes".into())];
	for to in places {
		go(&mut cx, window, &frame, to);
	}
	let (kept, lesson) = cx.update(|cx| (frame.downgrade(), frame.read(cx).lesson().downgrade()));
	drop(frame);
	close(&mut cx, window);
	kept.assert_released();
	lesson.assert_released();
}

/// On the Mac the app runs on with its window closed. A send refused after that is back in its
/// chat's box, words and file, in the window open by then or else in the next one, which says why.
/// Words typed there meanwhile stay.
#[test]
fn a_send_refused_after_its_window_closed_is_back_in_the_next_windows_box() {
	const WORDS: &str = "What does this page say?";
	const NEWER: &str = "And this one?";
	for refused_first in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = just_sent(&mut cx, &app, &chat, WORDS);
		drop(frame);
		close(&mut cx, window);
		if refused_first {
			run_on(&mut cx, "the refusal to wait for a window", |cx| lesson_sent::refused_waiting(cx) == 1);
		}

		let (window, frame) = open_on(&mut cx, &app, &chat);
		let writing = writing(&mut cx, &frame);
		if !refused_first {
			cx.update(|cx| writing.update(cx, |writing, cx| writing.set_text(NEWER.to_owned(), cx)));
		}
		let kept = if refused_first { WORDS.to_owned() } else { format!("{WORDS}\n\n{NEWER}") };
		wait_until(&mut cx, window, "the refused send and the notice", |cx| {
			cx.update(|cx| {
				let (frame, writing) = (frame.read(cx), writing.read(cx));
				writing.text(cx) == kept.as_str() && writing.has_files() && frame.notice_words().iter().any(|words| words.contains("Can't read cut.jpg."))
			})
		});
		assert_eq!(cx.update(|cx| writing.read(cx).tray().files().len()), 1, "the file came back twice");
		assert_eq!(cx.update(|cx| frame.read(cx).lesson_draft(&chat).unwrap_or_default().composer), kept, "the words are no saved draft");
	}
}

/// The Mac's file picker outlives its window. What is picked for a chat's box or for the Ask box
/// after that is in the same box of the window open by then, or else of the next one, beside what
/// waited there.
#[test]
fn files_picked_after_the_window_closed_are_in_their_boxes_in_the_next_one() {
	const WORDS: &str = "Explain this problem.";
	for opened_first in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let space = Place::Space { id: space_id.into(), page: SpacePage::Progress };
		let ask_box = |cx: &mut HeadlessAppContext, frame: &Entity<Frame>| cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone());
		let (page, picked) = (file_in(&app, "page.png", PAGE_BYTES), file_in(&app, "picked.png", PAGE_BYTES));
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = open_on(&mut cx, &app, &chat);
		settle(&mut cx, window);
		let lesson = writing(&mut cx, &frame);
		cx.update(|cx| lesson.update(cx, WritingBox::open_picker));
		go(&mut cx, window, &frame, space.clone());
		let ask = ask_box(&mut cx, &frame);
		cx.update(|cx| ask.update(cx, |ask, cx| ask.set_text(WORDS.to_owned(), cx)));
		attach(&mut cx, window, &ask, page);
		cx.update(|cx| ask.update(cx, WritingBox::open_picker));
		drop((frame, lesson, ask));
		close(&mut cx, window);

		let opened = opened_first.then(|| open_on(&mut cx, &app, &chat));
		if let Some((window, _)) = &opened {
			settle(&mut cx, *window);
		}
		for _ in 0..2 {
			cx.update(|cx| answer_picker("Add pictures or PDFs", Ok(Some(vec![picked.clone()])), cx));
		}
		cx.run_until_parked();
		let (window, frame) = opened.unwrap_or_else(|| open_on(&mut cx, &app, &chat));
		let lesson = writing(&mut cx, &frame);
		wait_for_file(&mut cx, window, &lesson);
		assert_eq!(cx.update(|cx| lesson.read(cx).tray().files().len()), 1, "the chat's box has more than the file picked for it");
		go(&mut cx, window, &frame, space);
		let ask = ask_box(&mut cx, &frame);
		wait_for_file(&mut cx, window, &ask);
		let (words, files) = cx.update(|cx| (ask.read(cx).text(cx), ask.read(cx).tray().files().len()));
		assert_eq!((words.as_ref(), files), (WORDS, 2), "the Ask box lost its words or a file");
	}
}

/// Files picked for a space after its window closed go into the space all the same, and what was
/// refused there or in Unsorted's Graph is said in the window open by then, or else in the next one.
#[test]
fn files_picked_after_the_window_closed_go_into_the_space_and_a_refusal_is_said() {
	for opened_first in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let notes = file_in(&app, "notes.md", b"# Waves\n");
		let missing = notes.with_file_name("missing.md");
		let scan = file_in(&app, "scan.md", b"\x00\x01\x02 scan");
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = open_on(&mut cx, &app, &chat);
		settle(&mut cx, window);
		go(&mut cx, window, &frame, Place::Graph);
		cx.update(|cx| {
			frame.update(cx, |frame, cx| frame.add_files_to_space(space_id.clone().into(), cx));
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |graph, cx| graph.pick_import_notes(cx));
		});
		drop(frame);
		close(&mut cx, window);

		let opened = opened_first.then(|| open_on(&mut cx, &app, &chat));
		if let Some((window, _)) = &opened {
			settle(&mut cx, *window);
		}
		cx.update(|cx| {
			answer_picker("Add files", Ok(Some(vec![notes, missing])), cx);
			answer_picker("Add notes files", Ok(Some(vec![scan])), cx);
		});
		let (window, frame) = opened.unwrap_or_else(|| {
			run_on(&mut cx, "both refusals to wait for a window", |cx| refusals_waiting(cx) == 2);
			open_on(&mut cx, &app, &chat)
		});
		wait_for_notices(&mut cx, window, &frame, &["missing.md", "scan.md"]);
		assert_eq!(app.stores.spaces.get_space(&space_id).unwrap()["files"].items().len(), 1, "the file picked was lost");
	}
}

/// What is picked in Settings after its window closed is used all the same: the window open by then
/// draws the new background, as the next one does, and what was refused is said there.
#[test]
fn a_settings_pick_after_the_window_closed_is_used_and_a_refusal_is_said() {
	for opened_first in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let [notes, home, no_plugin] = ["my-notes", "moved", "no-plugin"].map(|name| {
			let folder = app.paths.settings_file.with_file_name(name);
			std::fs::create_dir_all(&folder).unwrap();
			folder
		});
		let picture = app.paths.settings_file.with_file_name("mine.png");
		image::RgbaImage::from_pixel(40, 30, image::Rgba([40, 20, 30, 255])).save(&picture).unwrap();
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = open_on(&mut cx, &app, &chat);
		settle(&mut cx, window);
		go(&mut cx, window, &frame, Place::Settings);
		cx.update_window(window, |_, window, cx| {
			let settings = frame.read(cx).settings().clone();
			let (teacher, plugins) = (settings.read(cx).teacher.clone(), settings.read(cx).plugins.clone());
			settings.update(cx, |page, cx| {
				page.pick_vault_folder(window, cx);
				page.choose_picture(window, cx);
			});
			teacher.update(cx, |page, cx| page.pick_folder_dialog(cx));
			plugins.update(cx, |page, cx| page.pick_folder_dialog(cx));
		})
		.unwrap();
		drop(frame);
		close(&mut cx, window);

		let opened = opened_first.then(|| open_on(&mut cx, &app, &chat));
		if let Some((window, frame)) = &opened {
			wait_until(&mut cx, *window, "the saved look", |cx| cx.update(|cx| frame.read(cx).booted));
		}
		cx.update(|cx| {
			for (prompt, path) in [("Pick a notes folder", &notes), ("Use as background", &picture), ("Choose godspeed folder", &home), ("Choose plugin folder", &no_plugin)] {
				answer_picker(prompt, Ok(Some(vec![path.clone()])), cx);
			}
		});
		let saved = || {
			let snap = read_settings_snapshot(&app).unwrap();
			let folder = snap.vault.and_then(|vault| vault.folder).map(|folder| PathBuf::from(folder.path));
			folder.as_ref() == Some(&notes) && snap.appearance.kind == BackgroundKind::Picture && home.to_str() == Some(snap.godspeed_dir.as_ref())
		};
		let (window, frame) = opened.unwrap_or_else(|| {
			run_on(&mut cx, "the picks to be saved and the refusal to wait for a window", |cx| saved() && refusals_waiting(cx) == 1);
			open_on(&mut cx, &app, &chat)
		});
		wait_until(&mut cx, window, "the picks to be saved", |_| saved());
		wait_until(&mut cx, window, "the new background", |cx| cx.update(|cx| matches!(cx.look().backdrop, Backdrop::Picture(_))));
		wait_for_notices(&mut cx, window, &frame, &["manifest.json"]);
	}
}

/// A copy still running as the window closes, from a drop or from the Sync files dialog, says what
/// it refused in the next window.
#[test]
fn a_copy_refused_after_its_window_closed_is_said_in_the_next_one() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "Eigenvalues");
	let missing = |name: &str| vec![app.paths.settings_file.with_file_name(name)];
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, frame) = open_on(&mut cx, &app, &chat);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))).unwrap();
	settle(&mut cx, window);
	// Both copies start and the window closes in one step, so neither answer has come yet.
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.drop_paths_into_space(space_id.clone().into(), missing("dropped.md"), cx);
			frame.sync_copy_paths(&space_id, missing("synced.md"), cx);
		});
	});
	drop(frame);
	close(&mut cx, window);
	run_on(&mut cx, "both refusals to wait for a window", |cx| refusals_waiting(cx) == 2);

	let (window, frame) = open_on(&mut cx, &app, &chat);
	wait_for_notices(&mut cx, window, &frame, &["dropped.md", "synced.md"]);
}

/// Words that have not reached their chat as godspeed quits are that chat's draft at the next
/// start, ahead of newer ones, with the window open or closed.
#[test]
fn words_on_their_way_as_the_app_quits_are_the_chats_draft() {
	const WORDS: &str = "What is this step?";
	const NEWER: &str = "And the next one?";
	for window_open in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame) = just_sent(&mut cx, &app, &chat, WORDS);
		if window_open {
			cx.update(|cx| {
				let lesson = frame.read(cx).lesson().clone();
				lesson.update(cx, |page, cx| {
					page.writing.update(cx, |writing, cx| writing.set_text(NEWER.to_owned(), cx));
					page.persist_draft(cx);
				});
			});
		} else {
			drop(frame);
			close(&mut cx, window);
		}
		cx.update(|cx| lesson_sent::keep_unsaved(&app, cx));
		let saved = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
		let kept = if window_open { format!("{WORDS}\n\n{NEWER}") } else { WORDS.to_owned() };
		assert_eq!(saved.state().drafts.get(chat.as_ref()).map(|draft| draft.composer.clone()), Some(kept), "the words were lost with the app");
	}
}

/// The words of the draft kept as `key`, as the saved file has them.
fn saved_words(app: &gs_services::App, key: &str) -> Option<String> {
	let saved = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
	saved.state().drafts.get(key).map(|draft| draft.composer.clone())
}

/// Types `words` at the cursor of a box, as the keyboard does.
fn type_on(cx: &mut HeadlessAppContext, window: AnyWindowHandle, writing: &Entity<WritingBox>, words: &str) {
	cx.update_window(window, |_, window, cx| {
		let input = writing.read(cx).input().clone();
		input.update(cx, |input, cx| input.replace_text_in_range(None, words, window, cx));
	})
	.unwrap();
	cx.run_until_parked();
}

/// A window on `chat` once its record is read, with the chat's box.
fn open_read(cx: &mut HeadlessAppContext, app: &Arc<gs_services::App>, chat: &SharedString) -> (AnyWindowHandle, Entity<Frame>, Entity<WritingBox>) {
	let (window, frame) = open_on(cx, app, chat);
	wait_until(cx, window, "the chat", |cx| cx.update(|cx| frame.read(cx).lesson().read(cx).is_record_loaded()));
	let writing = writing(cx, &frame);
	(window, frame, writing)
}

/// A letter is not saved the moment it is typed, and typing on does not put the save off: the saved
/// file is never more than a few letters behind. So in a chat's box and in the Ask box.
#[test]
fn typing_is_saved_every_few_letters_without_a_break_in_it() {
	const WORDS: &str = "Why is it so?";
	for in_a_chat in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame, lesson) = open_read(&mut cx, &app, &chat);
		let (writing, key) = if in_a_chat {
			(lesson, chat.to_string())
		} else {
			go(&mut cx, window, &frame, Place::Space { id: space_id.into(), page: SpacePage::Progress });
			wait_for_ask_box(&mut cx, window);
			(cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone()), ask_draft_key())
		};
		for (at, letter) in WORDS.char_indices() {
			type_on(&mut cx, window, &writing, &letter.to_string());
			if at == 0 {
				assert_eq!(saved_words(&app, &key), None, "the first letter waited for the disk");
			}
			cx.background_executor.advance_clock(Duration::from_millis(100));
			cx.run_until_parked();
		}
		let saved = saved_words(&app, &key).unwrap_or_default();
		assert!(WORDS.starts_with(&saved) && WORDS.len() - saved.len() <= 4, "typing on put the save off: {saved:?}");
		cx.background_executor.advance_clock(Duration::from_millis(500));
		cx.run_until_parked();
		assert_eq!(saved_words(&app, &key).as_deref(), Some(WORDS), "the last letters were never saved");
	}
}

/// Words whose save still waits are on the disk as soon as the learner goes elsewhere, closes the
/// window or quits, and sent words are off it.
#[test]
fn words_whose_save_still_waits_are_saved_on_every_way_out() {
	const FIRST: &str = "Why is it so";
	const REST: &str = " here?";
	for way in ["another chat", "another page", "window closed", "app quit", "words sent"] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let chat = new_chat(&app, &space_id, "Eigenvalues");
		let other = new_chat(&app, &space_id, "Matrices");
		let mut cx = headless::context();
		cx.allow_parking();
		let (window, frame, writing) = open_read(&mut cx, &app, &chat);
		// The services refuse this file, so sending it with the words starts no turn.
		attach(&mut cx, window, &writing, file_in(&app, "cut.jpg", b"\xff\xd8\xff\xe0 cut"));
		type_on(&mut cx, window, &writing, FIRST);
		settle(&mut cx, window);
		type_on(&mut cx, window, &writing, REST);
		assert_eq!(saved_words(&app, &chat).as_deref(), Some(FIRST), "{way}: the words did not wait for their save");

		match way {
			"another chat" => cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(other), cx))),
			"another page" => cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx))),
			"window closed" => close(&mut cx, window),
			"app quit" => cx.update(|cx| cx.shutdown()),
			_ => cx.update(|cx| {
				let lesson = frame.read(cx).lesson().clone();
				lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
			}),
		}
		let kept = (way != "words sent").then(|| format!("{FIRST}{REST}"));
		assert_eq!(saved_words(&app, &chat), kept, "{way}");
	}
}

/// What the Ask box sends in the checks of a chat that is still being made, and what is typed after.
const ASKED: &str = "What is a limit?";
const ADDED: &str = "And a derivative?";

/// Waits until the box of the space's page is drawn, which a caller that holds the space's lock would
/// put off. It takes its saved words then, over any that a check typed before.
fn wait_for_ask_box(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	wait_until(cx, window, "the Ask box", |cx| cx.update_window(window, |_, window, _| window.try_find("writing-box").is_some()).unwrap());
}

/// Sends `ASKED` with a file from the Ask box of the space's page shown. The caller holds the space's
/// lock, which the new chat waits for, so the send stays under way.
fn send_from_ask(cx: &mut HeadlessAppContext, window: AnyWindowHandle, app: &gs_services::App, frame: &Entity<Frame>) -> Entity<WritingBox> {
	let writing = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone());
	type_on(cx, window, &writing, ASKED);
	attach(cx, window, &writing, file_in(app, "page.png", PAGE_BYTES));
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
		ask.update(cx, |page, cx| {
			page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx);
			page.submit_box(cx);
			assert!(page.sending(), "Send did not start a chat");
		});
	});
	settle(cx, window);
	assert_eq!(ask_holds(cx, frame), (String::new(), 0, ASKED.to_owned()), "Send did not empty the box, or the sent words are no draft");
	writing
}

/// Types `ADDED` and adds a second file.
fn add_to_ask(cx: &mut HeadlessAppContext, window: AnyWindowHandle, app: &gs_services::App, writing: &Entity<WritingBox>) {
	type_on(cx, window, writing, ADDED);
	attach(cx, window, writing, file_in(app, "next.png", PAGE_BYTES));
}

/// The Ask box's words and how many files it holds, and the words of its draft.
fn ask_holds(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> (String, usize, String) {
	cx.update(|cx| {
		let frame = frame.read(cx);
		let writing = frame.ask_page().read(cx).writing().read(cx);
		(writing.text(cx).to_string(), writing.tray().files().len(), frame.lesson_draft(&ask_draft_key()).unwrap_or_default().composer)
	})
}

/// Words and a file added to the Ask box while the chat of its first send is made stay in it once
/// that chat opens. A learner who goes elsewhere and back meanwhile finds the box empty, typing no
/// answers, with Send still off.
#[test]
fn what_is_added_to_the_ask_box_while_its_chat_is_made_stays() {
	for leaves in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let space = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
		let (mut cx, window, frame) = open_live(app.clone(), 1500., space.clone());
		wait_until(&mut cx, window, "the empty space's box to type its answers", |cx| cx.update(|cx| frame.read(cx).ask_page().read(cx).typing_answers()));
		wait_for_ask_box(&mut cx, window);
		let held = app.locks.lock(LockKey::Space(&space_id));
		let writing = send_from_ask(&mut cx, window, &app, &frame);
		if leaves {
			go(&mut cx, window, &frame, Place::Settings);
			go(&mut cx, window, &frame, space);
			assert_eq!(ask_holds(&mut cx, &frame), (String::new(), 0, ASKED.to_owned()), "the sent words are back in the box");
			let (sending, typing) = cx.update(|cx| {
				let ask = frame.read(cx).ask_page().read(cx);
				(ask.sending(), ask.typing_answers())
			});
			assert!(sending, "a second Send could take the place of the first");
			assert!(!typing, "the box types its answers while a send is under way");
		}
		add_to_ask(&mut cx, window, &app, &writing);
		assert_eq!(ask_holds(&mut cx, &frame), (ADDED.to_owned(), 1, format!("{ASKED}\n\n{ADDED}")), "the draft lost the sent words");

		drop(held);
		wait_until(&mut cx, window, "the new chat to open", |cx| matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)));
		assert_eq!(ask_holds(&mut cx, &frame), (ADDED.to_owned(), 1, ADDED.to_owned()), "opening the chat changed what was added since (leaves: {leaves})");
		assert_eq!(app.stores.chats.list_chats().len(), 1, "one Send made more than one chat");
	}
}

/// A send from the Ask box that makes no chat goes back in the box, words and file, ahead of what
/// was added since, and the line under the box says that it failed.
#[test]
fn a_send_from_the_ask_box_that_makes_no_chat_goes_back_and_says_so() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	new_chat(&app, &space_id, "Eigenvalues");
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::Space { id: space_id.clone().into(), page: SpacePage::Progress });
	wait_for_ask_box(&mut cx, window);
	let held = app.locks.lock(LockKey::Space(&space_id));
	let writing = send_from_ask(&mut cx, window, &app, &frame);
	add_to_ask(&mut cx, window, &app, &writing);
	refuse_chat_saves(&app, true);
	drop(held);
	wait_until(&mut cx, window, "the send to fail", |cx| !cx.update(|cx| frame.read(cx).ask_page().read(cx).sending()));
	refuse_chat_saves(&app, false);
	let both = format!("{ASKED}\n\n{ADDED}");
	assert_eq!(ask_holds(&mut cx, &frame), (both.clone(), 2, both));
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).failed_line()), Some(NOT_SENT.into()), "nothing says the send failed");
}

/// A window closed while the chat of a send from the Ask box is still made sends nothing: the next
/// window's Ask box has the sent words and file, ahead of what was added since.
#[test]
fn a_send_from_the_ask_box_waits_for_the_next_window_when_its_own_closes() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "Eigenvalues");
	let space = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, frame) = open_on(&mut cx, &app, &chat);
	go(&mut cx, window, &frame, space.clone());
	wait_for_ask_box(&mut cx, window);
	let held = app.locks.lock(LockKey::Space(&space_id));
	let writing = send_from_ask(&mut cx, window, &app, &frame);
	add_to_ask(&mut cx, window, &app, &writing);
	drop((frame, writing));
	close(&mut cx, window);

	let (window, frame) = open_on(&mut cx, &app, &chat);
	go(&mut cx, window, &frame, space.clone());
	let both = format!("{ASKED}\n\n{ADDED}");
	let kept = (both.clone(), 2, both);
	assert_eq!(ask_holds(&mut cx, &frame), kept, "the next window's box lost words or a file");
	drop(held);
	wait_until(&mut cx, window, "the chat to be made", |_| app.stores.chats.list_chats().len() == 2);
	assert_eq!(ask_holds(&mut cx, &frame), kept);
	assert_eq!(place(&mut cx, &frame), space, "the closed window's send opened its chat in the next one");
}

/// An answer the disk refuses after the learner left its chat waits under its question there, picks
/// and code included, and never in the other chat. A learner who is already back sees it again.
#[test]
fn an_answer_refused_after_leaving_its_chat_waits_under_its_question() {
	const CODE: &str = "int two(void) {\n    return 2;\n}\n";
	const OTHER: &str = "After lunch";
	for (code, skip, back) in [(true, false, false), (true, false, true), (false, false, false), (false, true, false)] {
		let (tool, args, held) = if code {
			let held = QuestionDraft { code: Some(CODE.to_owned()), ..QuestionDraft::default() };
			("write_code", json!({ "question": "Return two.", "language": "c", "starter": "int two(void) {\n}\n" }), held)
		} else {
			let held = QuestionDraft { selected: vec![0], written: Some(OTHER.to_owned()), ..QuestionDraft::default() };
			("ask_user_question", json!({ "question": "When do you study?", "options": [{ "label": "Morning" }, { "label": "Night" }] }), held)
		};
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let first = new_chat(&app, &space_id, "Functions");
		let second = new_chat(&app, &space_id, "Matrices");
		let line = json!({ "role": "user", "id": "u1", "content": "Ask me something.", "timestamp": 1 });
		let asked = json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": tool, "arguments": args }], "timestamp": 2 });
		app.stores.chats.save_messages(&first, &[line, asked]).unwrap();
		let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(first.clone()));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		wait_until(&mut cx, window, "the question", |cx| cx.update(|cx| matches!(lesson.read(cx).waits, Waits::Asking(_))));
		if code {
			cx.update_window(window, |_, window, cx| {
				let editor = lesson.read(cx).code_editor().read(cx).state().clone();
				editor.update(cx, |state, cx| {
					let len = state.value().len();
					state.replace_text_in_range(Some(0..len), CODE, window, cx);
				});
			})
			.unwrap();
		} else {
			cx.update(|cx| {
				lesson.update(cx, |page, cx| {
					page.set_written_text(OTHER.to_owned());
					page.pick(0, cx);
				});
			});
		}
		settle(&mut cx, window);
		let kept = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson_draft(&first).and_then(|draft| draft.questions.get("q1").cloned()));
		assert_eq!(kept(&mut cx).as_ref(), Some(&held), "the answer being typed is not the chat's draft");

		refuse_chat_saves(&app, true);
		cx.update(|cx| {
			lesson.update(cx, |page, cx| if skip { page.skip_question(cx) } else { page.submit_answer(cx) });
			frame.update(cx, |frame, cx| {
				frame.go(Place::SavedLesson(second.clone()), cx);
				if back {
					frame.go(Place::SavedLesson(first.clone()), cx);
				}
			});
		});
		wait_until(&mut cx, window, "the kept answer and the notice", |cx| {
			let told = cx.update(|cx| frame.read(cx).notice_words().iter().any(|words| words.contains(NOT_SENT)));
			told && kept(cx).as_ref() == Some(&held)
		});
		refuse_chat_saves(&app, false);
		if !back {
			cx.update(|cx| {
				let page = lesson.read(cx);
				assert!(page.failure.is_none(), "the other chat shows the refusal as its own");
				assert_eq!(page.writing.read(cx).text(cx), "", "the answer went into the other chat's box");
				assert_eq!(frame.read(cx).lesson_draft(&second), None, "the answer went into the other chat's draft");
			});
			go(&mut cx, window, &frame, Place::SavedLesson(first.clone()));
		}
		wait_until(&mut cx, window, "the answer under its question", |cx| {
			cx.update(|cx| {
				let page = lesson.read(cx);
				let Waits::Asking(asking) = &page.waits else { return false };
				let shown = if code { page.code_editor().read(cx).code(cx) == CODE } else { asking.picked_all == [0] && page.written_text(cx) == OTHER };
				shown && asking.sent.is_none()
			})
		});
		assert_eq!(cx.update(|cx| lesson.read(cx).writing.read(cx).text(cx)), "", "the answer went into the chat's box too");
	}
}

/// The plan the two tests below run: two topics, the second after the first.
fn two_topics() -> Json {
	json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] })
}

/// End plan closes the question the learner has begun to answer, and its Undo brings the answer back
/// with the question, picks and sureness or words, also when pressed from another chat.
#[test]
fn undo_of_end_plan_brings_back_the_answer_begun() {
	const WORDS: &str = "It weighs the penalty";
	for (written, away) in [(false, false), (false, true), (true, false), (true, true)] {
		let (tool, args, held) = if written {
			("explain", json!({ "nodeId": "reg", "question": "What does lambda do?" }), QuestionDraft { written: Some(WORDS.to_owned()), ..QuestionDraft::default() })
		} else {
			let options = json!([{ "label": "It weighs the penalty", "value": "a" }, { "label": "It counts the rows", "value": "b" }]);
			let args = json!({ "nodeId": "reg", "type": "check", "question": "What does lambda do?", "options": options, "correctAnswer": "a" });
			("quiz", args, QuestionDraft { selected: vec![1], confidence_index: Some(3), ..QuestionDraft::default() })
		};
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let first = new_chat(&app, &space_id, "Regularization");
		let second = new_chat(&app, &space_id, "Matrices");
		app.stores.chats.save_tree(&first, &two_topics()).unwrap();
		let line = json!({ "role": "user", "id": "u1", "content": "Start.", "timestamp": 1 });
		let asked = json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": tool, "arguments": args }], "timestamp": 2 });
		app.stores.chats.save_messages(&first, &[line, asked]).unwrap();
		let (mut cx, window, frame) = open_live(app, 1500., Place::SavedLesson(first.clone()));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		wait_until(&mut cx, window, "the question", |cx| cx.update(|cx| matches!(lesson.read(cx).waits, Waits::Asking(_))));
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				if written {
					page.set_written_text(WORDS.to_owned());
				} else {
					page.pick(1, cx);
					page.rate(4, cx);
				}
			});
		});
		settle(&mut cx, window);

		cx.update_window(window, |_, window, cx| {
			lesson.update(cx, |page, cx| {
				page.open_dialog(LessonDialogKind::EndPlan, window, cx);
				page.confirm_dialog(window, cx);
			});
		})
		.unwrap();
		let undo = |cx: &mut HeadlessAppContext| found(cx, window).into_iter().find(|found| found.name.starts_with("ctl:notice:key-")).map(|found| ElementId::Name(found.name.into()));
		wait_until(&mut cx, window, "the plan to end", |cx| undo(cx).is_some() && cx.update(|cx| matches!(lesson.read(cx).waits, Waits::Nothing(_))));
		if away {
			go(&mut cx, window, &frame, Place::SavedLesson(second.clone()));
		}
		let undo = undo(&mut cx).expect("the notice offers Undo");
		click_and_settle(&mut cx, window, undo);
		let kept = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson_draft(&first).and_then(|draft| draft.questions.get("q1").cloned()));
		wait_until(&mut cx, window, "the answer in its chat's draft", |cx| kept(cx).as_ref() == Some(&held));
		if away {
			assert_eq!(cx.update(|cx| frame.read(cx).lesson_draft(&second)), None, "the answer went into the other chat's draft");
			go(&mut cx, window, &frame, Place::SavedLesson(first.clone()));
		}
		wait_until(&mut cx, window, "the answer under its question", |cx| {
			cx.update(|cx| {
				let page = lesson.read(cx);
				let Waits::Asking(asking) = &page.waits else { return false };
				page.plan_running && if written { page.written_text(cx) == WORDS } else { asking.picked_all == [1] && asking.sure == Some(4) }
			})
		});
		assert_eq!(kept(&mut cx), Some(held), "the answer shown is not the chat's draft");
	}
}

/// A question the teacher asks in a hint waits ahead of the next topic's opener, which has the picks
/// begun under it again once that question is answered.
#[test]
fn an_opener_keeps_its_picks_while_another_question_waits() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = new_space(&app);
	let chat = new_chat(&app, &space_id, "Regularization");
	app.stores.chats.save_tree(&chat, &two_topics()).unwrap();
	let quiz = |question: &str| json!({ "nodeId": "cv", "type": "predict", "question": question, "options": [{ "label": "Yes", "value": "a" }, { "label": "No", "value": "b" }], "correctAnswer": "a" });
	let ends = json!({ "nodeId": "reg", "opener": { "lead": "Next, splits.", "quiz": quiz("Do folds overlap?") } });
	let stop = json!({ "kind": "topic", "nodeId": "reg", "activeMinutes": 3, "at": "2026-12-01T10:00:00.000Z" });
	let mut messages = vec![
		json!({ "role": "user", "id": "u1", "content": "Start.", "timestamp": 1 }),
		json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": ends }], "timestamp": 2 }),
		json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Next, splits.", "stop": stop }, "isError": false, "timestamp": 3 }),
	];
	app.stores.chats.save_messages(&chat, &messages).unwrap();
	let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat.clone()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let asks = |cx: &mut HeadlessAppContext, id: &str| cx.update(|cx| matches!(&lesson.read(cx).waits, Waits::Asking(asking) if *asking.question.tool_call_id == *id));
	wait_until(&mut cx, window, "the opener", |cx| asks(cx, "t1"));
	cx.update(|cx| lesson.update(cx, |page, cx| page.pick(1, cx)));
	let goes_on = |messages: &[Json]| {
		app.stores.chats.save_messages(&chat, messages).unwrap();
		app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat.to_string() }));
	};

	messages.push(json!({ "role": "user", "id": "u2", "content": "Give me a hint.", "timestamp": 4 }));
	messages.push(json!({ "role": "assistant", "id": "m2", "content": [{ "type": "toolCall", "id": "q2", "name": "quiz", "arguments": quiz("Is a fold a part of the rows?") }], "timestamp": 5 }));
	goes_on(&messages);
	wait_until(&mut cx, window, "the hint's question", |cx| asks(cx, "q2"));
	messages.push(json!({ "role": "toolResult", "toolCallId": "q2", "toolName": "quiz", "details": { "kind": "quiz", "correct": true, "answers": ["a"] }, "isError": false, "timestamp": 6 }));
	goes_on(&messages);
	wait_until(&mut cx, window, "the opener again", |cx| asks(cx, "t1"));
	let picked = cx.update(|cx| match &lesson.read(cx).waits {
		Waits::Asking(asking) => asking.picked_all.clone(),
		Waits::Nothing(_) => Vec::new(),
	});
	assert_eq!(picked, [1], "the opener lost the pick begun under it");
}

/// A From earlier answer the disk refuses after the learner left its chat says so in a notice, on
/// another chat and on a page that is no chat, and leaves the other chat as it is.
#[test]
fn a_review_answer_refused_after_leaving_its_chat_says_so() {
	for to_a_chat in [true, false] {
		let (_scratch, app) = silent_scratch_app();
		let (space_id, chat, question) = due_review(&app);
		let to = if to_a_chat { Place::SavedLesson(new_chat(&app, &space_id, "Merges")) } else { Place::Settings };
		let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::SavedLesson(chat));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		wait_until(&mut cx, window, "the chat", |cx| cx.update(|cx| lesson.read(cx).is_record_loaded()));
		cx.update(|cx| lesson.update(cx, |page, cx| page.set_fixture_waits(Waits::Asking(Box::new(Asking::new(question))), cx)));
		settle(&mut cx, window);

		refuse_chat_saves(&app, true);
		cx.update(|cx| {
			lesson.update(cx, |page, cx| {
				page.pick(0, cx);
				page.rate(5, cx);
				page.submit_answer(cx);
			});
			frame.update(cx, |frame, cx| frame.go(to.clone(), cx));
		});
		wait_until(&mut cx, window, "the notice", |cx| {
			cx.update(|cx| frame.read(cx).notice_words().iter().any(|words| words.as_ref() == "Couldn't save your review answer."))
		});
		refuse_chat_saves(&app, false);
		assert_eq!(place(&mut cx, &frame), to);
		assert!(cx.update(|cx| lesson.read(cx).failure.is_none()), "the page shows the refusal as its own line");
	}
}
