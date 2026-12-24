//! Back, Forward and leaving: past places that are gone, a deleted or closed space, an open file
//! that left its space, and a chat left with its title half typed.

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString};
use gs_base::clock;
use gs_json::json;
use gs_services::spaces::add_copied_file;

use super::progress_views::{FULL, SPARSE, two_full};
use super::screens_box_keeps::refuse_chat_saves;
use super::screens_deadlines::sample_exam_detail;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::screens_top_bar::one_chat_in_sparse;
use super::{open, place, settle};
use crate::frame::Frame;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::progress::SpaceProgress;
use crate::writing::WritingBox;

fn space_page(id: &'static str, page: SpacePage) -> Place {
	Place::Space { id: id.into(), page }
}

fn back(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.back(cx)));
	settle(cx, window);
	place(cx, frame)
}

pub(super) fn go(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, to: Place) {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(to, cx)));
	settle(cx, window);
}

fn close_sparse(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, closed: bool) {
	set_closed(cx, window, frame, |id| id == SPARSE, closed);
}

fn set_closed(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, which: fn(&str) -> bool, closed: bool) {
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| {
			feed.change(
				|data| {
					if let Read::Ready(all) = &mut data.spaces {
						all.iter_mut().filter(|space| which(&space.id)).for_each(|space| space.closed = closed);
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

/// With no space open the window stands on the "+" page. Once a space opens there, that page is no
/// step: Back goes on to the page before it at the first press.
#[test]
fn back_passes_over_the_new_space_page_once_a_space_is_open() {
	let full = space_page(FULL, SpacePage::Progress);
	let (mut cx, window, frame) = open(1440., |_| two_full(clock::now_ms()), full.clone());
	settle(&mut cx, window);
	set_closed(&mut cx, window, &frame, |_| true, true);
	assert_eq!(place(&mut cx, &frame), Place::NewSpace);
	close_sparse(&mut cx, window, &frame, false);
	assert_eq!(place(&mut cx, &frame), space_page(SPARSE, SpacePage::Progress), "the space opened is not shown");
	set_closed(&mut cx, window, &frame, |id| id == FULL, false);
	assert_eq!(back(&mut cx, window, &frame), full, "Back stopped at the page of a new space");

	// Left for Settings while no space was open, it is no step either.
	set_closed(&mut cx, window, &frame, |_| true, true);
	go(&mut cx, window, &frame, Place::Settings);
	close_sparse(&mut cx, window, &frame, false);
	go(&mut cx, window, &frame, space_page(SPARSE, SpacePage::Progress));
	set_closed(&mut cx, window, &frame, |id| id == FULL, false);
	assert_eq!(back(&mut cx, window, &frame), Place::Settings);
	assert_eq!(back(&mut cx, window, &frame), full, "Back led to the start place");
}

/// A deadline's page is its space's: with the space closed, Back and Forward pass over it, and Back
/// reaches it again once the space is open again.
#[test]
fn back_and_forward_pass_over_a_deadline_of_a_closed_space() {
	let full = space_page(FULL, SpacePage::Progress);
	let (mut cx, window, frame) = open(1440., |_| two_full(clock::now_ms()), full.clone());
	let mut detail = sample_exam_detail(clock::now_ms());
	detail.space_id = SPARSE.into();
	let deadline = Place::Deadline(detail.deadline.id.clone());
	cx.update(|cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |page, cx| page.set_fixture(detail, cx));
	});
	settle(&mut cx, window);
	go(&mut cx, window, &frame, deadline.clone());
	go(&mut cx, window, &frame, Place::Settings);
	close_sparse(&mut cx, window, &frame, true);
	assert_eq!(back(&mut cx, window, &frame), full, "Back stopped at a deadline of a closed space");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.forward(cx)));
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Forward stopped at a deadline of a closed space");
	close_sparse(&mut cx, window, &frame, false);
	assert_eq!(back(&mut cx, window, &frame), deadline, "Back did not reach the deadline of the reopened space");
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

/// A second press on the deadline's file list can come before the page has read the first one's
/// save, so it must change only the files it names.
#[test]
fn two_quick_presses_on_a_deadlines_files_both_count() {
	for (add, list) in [(true, "fileIds"), (false, "leftOutIds")] {
		let (_scratch, app) = silent_scratch_app();
		let space_id = new_space(&app);
		let files = ["week1.md", "week2.md"].map(|name| add_copied_file(&app, &space_id, name, format!("# {name}\n").as_bytes()).unwrap()["id"].str_or_empty().to_owned());
		let exam = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap()["id"].str_or_empty().to_owned();
		let (mut cx, window, frame) = open_live(app.clone(), 1500., Place::Deadline(exam.into()));
		let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
		wait_until(&mut cx, window, "the deadline", |cx| cx.update(|cx| page.read(cx).detail().is_some()));
		let unread = cx.update(|cx| page.read(cx).record.clone());
		for file in &files {
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					page.record = unread.clone();
					page.save_files(vec![file.clone().into()], add, cx);
				});
			});
			wait_until(&mut cx, window, "the save", |cx| cx.update(|cx| !page.read(cx).saving));
		}
		let saved = app.stores.spaces.get_space(&space_id).unwrap()["deadlines"][0][list].clone();
		assert_eq!(saved, json!(files.to_vec()), "{list} lost a press");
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

fn chat_page(id: &str) -> Place {
	Place::SavedLesson(id.to_owned().into())
}

/// Opens chat "First" and then "Second" of one space, with Second's title field open and "New name"
/// typed in it. Gives the ids of the two chats too.
fn half_named_second_chat(app: &Arc<gs_services::App>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>, [String; 2]) {
	let space_id = new_space(app);
	let chats = ["First", "Second"].map(|title| app.stores.chats.create_chat(title, Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned());
	let (mut cx, window, frame) = open_live(app.clone(), 1440., chat_page(&chats[0]));
	wait_until_titled(&mut cx, window, &frame, "First");
	go(&mut cx, window, &frame, chat_page(&chats[1]));
	wait_until_titled(&mut cx, window, &frame, "Second");
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| page.update(cx, |page, cx| page.start_rename(window, cx))).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("New name", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| page.read(cx).is_renaming()), "the title's field did not stay open");
	(cx, window, frame, chats)
}

fn wait_until_titled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, title: &str) {
	wait_until(cx, window, title, |cx| {
		cx.update(|cx| {
			let page = frame.read(cx).lesson().read(cx);
			page.is_record_loaded() && **page.title() == *title
		})
	});
}

fn saved_title(app: &gs_services::App, chat: &str) -> String {
	app.stores.chats.get_chat(chat).unwrap()["title"].str_or_empty().to_owned()
}

/// Another chat opens in the same page, so the title's field goes without the keyboard leaving it.
/// The typed title is saved all the same, for the chat it was typed for. Esc still drops it.
#[test]
fn a_title_being_typed_is_saved_as_another_chat_opens() {
	for (way, saved) in [("back", "New name"), ("another chat", "New name"), ("escape, then back", "Second")] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, frame, [first, second]) = half_named_second_chat(&app);
		if way.starts_with("escape") {
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
		}
		if way == "another chat" {
			go(&mut cx, window, &frame, chat_page(&first));
		} else {
			assert_eq!(back(&mut cx, window, &frame), chat_page(&first));
		}
		wait_until_titled(&mut cx, window, &frame, "First");
		if saved != "Second" {
			wait_until(&mut cx, window, "the title to be saved", |_| saved_title(&app, &second) != "Second");
		}
		assert_eq!(saved_title(&app, &second), saved, "left by {way}");
		assert_eq!(saved_title(&app, &first), "First", "the title went to the chat that opened, by {way}");
		assert!(cx.update(|cx| frame.read(cx).notice_words()).is_empty(), "a notice came up, left by {way}");
	}
}

/// The title's field is gone by the time its save fails, so a notice says it.
#[test]
fn a_title_that_could_not_be_saved_on_leaving_is_said_in_a_notice() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame, [first, second]) = half_named_second_chat(&app);
	refuse_chat_saves(&app, true);
	assert_eq!(back(&mut cx, window, &frame), chat_page(&first));
	wait_until(&mut cx, window, "the notice", |cx| cx.update(|cx| frame.read(cx).notice_words()).contains(&"Couldn't rename this lesson.".into()));
	refuse_chat_saves(&app, false);
	assert_eq!(saved_title(&app, &second), "Second");
}

pub(super) fn writing(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<WritingBox> {
	cx.update(|cx| frame.read(cx).lesson().read(cx).writing.clone())
}

pub(super) fn new_space(app: &Arc<gs_services::App>) -> String {
	app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].str_or_empty().to_owned()
}
