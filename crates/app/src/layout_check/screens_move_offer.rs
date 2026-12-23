//! The offer to move a new chat into the space the teacher said it fits: its card under the reply,
//! and what its two keys do.

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;

use super::reach::{click_in_sight, press_in_sight};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, lesson_fixture, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::lesson::more::lesson_more_items;
use crate::kit::{ctl, reg};
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::Work;
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;
use crate::records::spaces::Space;

const CARD: &str = "lesson:move-offer";
pub(super) const OFFER_CHAT: &str = "chat_new";

/// The sample spaces, a space with the longest name one takes, so the offer's sentence wraps at
/// every width, and a new space the teacher said fits it.
pub(super) fn offer_snapshot(_: Instant) -> Snapshot {
	let mut data = views::with_data(clock::now_ms());
	if let Read::Ready(spaces) = &mut data.spaces {
		spaces.push(Space::from_summary(&json!({ "id": "spc_cse21", "name": "CSE 21 Mathematics for Algorithms and Systems Analysis", "color": 2 })));
		spaces.push(Space::from_summary(&json!({ "id": "spc_new", "name": "Induction proofs", "color": 5, "fits": "spc_cse21" })));
	}
	data
}

/// Loads the new space's chat, whose reply the offer stands under.
pub(super) fn show_offer(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let record = lesson_fixture::plain_chat_record(OFFER_CHAT, "Strong induction on a recurrence", Some("spc_new"), false);
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
	settle(cx, window);
	settle(cx, window);
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// The card stands under the teacher's reply at every width, with its two keys, and waits while
/// the teacher works.
#[test]
pub(super) fn the_move_offer_stands_under_the_reply_at_all_four_widths_and_waits_for_the_teacher() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), offer_snapshot, Place::SavedLesson(OFFER_CHAT.into()));
		show_offer(&mut cx, window, &frame);
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		for control in [reg(CARD), ctl("lesson", "keep-here"), ctl("lesson", "move-there")] {
			assert!(shows(&mut cx, window, control.clone()), "{control:?} is not shown at {width}");
		}
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
		}
		assert!(breaches.is_empty(), "move-offer in {width}x{HEIGHT}:\n{}", breaches.join("\n"));
		headless::save_picture(&mut cx, window, &format!("move-offer-{width}"));

		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
				page.set_fixture_work(Some(work), Vec::new(), cx);
			});
		});
		settle(&mut cx, window);
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg(CARD)), "the offer stands while the teacher works at {width}");
	}
}

/// A lesson that works on a deadline of its space can't move, so neither the card nor the More menu
/// offers it.
#[test]
fn a_lesson_that_stays_with_its_deadline_is_offered_no_move() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), offer_snapshot, Place::SavedLesson(OFFER_CHAT.into()));
	show_offer(&mut cx, window, &frame);
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let has_move_row = |cx: &mut HeadlessAppContext| cx.update(|cx| lesson_more_items(&page, cx).iter().any(|row| row.id == "lesson-move"));
	assert!(shows(&mut cx, window, reg(CARD)) && has_move_row(&mut cx));
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.homework.stays_with_deadline = true;
			cx.notify();
		});
	});
	settle(&mut cx, window);
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg(CARD)), "the card offers a move the services refuse");
	assert!(!has_move_row(&mut cx), "the More menu offers a move the services refuse");
}

/// A chat that moves while its page shows brings the file left open in the space it goes to, read
/// and drawn, whether the card, the Move dialog or the agent in a terminal moves it.
#[test]
fn a_moved_chat_shows_the_file_left_open_in_its_new_space() {
	for by in ["card", "dialog", "terminal"] {
		let (_scratch, app) = silent_scratch_app();
		let to = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let from = gs_services::spaces::add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let chat = gs_services::turns::lessons::create_chat(&app, "Strong induction", Some(&from)).unwrap().unwrap()["id"].str_or_empty().to_owned();
		let add_file = |space: &str| gs_services::spaces::add_copied_file(&app, space, "notes.md", b"# Induction\n").unwrap()["id"].str_or_empty().to_owned();
		let files = [(to.clone(), add_file(&to)), (from.clone(), add_file(&from))];
		gs_services::spaces::update_space(&app, &from, &json!({ "name": "Induction proofs", "fits": to })).unwrap();

		let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat.clone().into()));
		wait_until(&mut cx, window, "the offer", |cx| shows(cx, window, reg(CARD)));
		for (space, file) in &files {
			cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(space.clone().into(), file.clone().into(), 1, false, cx)));
		}
		let file_drawn = |cx: &mut HeadlessAppContext, file: &str| {
			let read = cx.update(|cx| frame.read(cx).files().read(cx).preview_target.as_deref() == Some(file));
			read && shows(cx, window, reg("ow-file:markdown"))
		};
		wait_until(&mut cx, window, "the old space's file", |cx| file_drawn(cx, &files[1].1));

		if by == "dialog" {
			press_in_sight(&mut cx, window, ctl("head", "more"));
			press_in_sight(&mut cx, window, ctl("menu", "lesson-move"));
			let row = |at: usize| ctl("move-lesson", &format!("space-{at}"));
			let other = cx.update_window(window, |_, window, _| (0..2).find(|at| window.find(row(*at)).checked() != Some(true))).unwrap().expect("both rows are picked");
			press_in_sight(&mut cx, window, row(other));
			click_in_sight(&mut cx, window, ctl("move-lesson", "confirm"));
		} else if by == "card" {
			click_in_sight(&mut cx, window, ctl("lesson", "move-there"));
		} else {
			RUNTIME.block_on(gs_services::spaces::move_chat_to_fitting_space(&app, &chat)).unwrap();
		}
		wait_until(&mut cx, window, "the chat to move", |_| app.stores.chats.get_chat(&chat).unwrap()["spaceId"].str_or_empty() == to);
		wait_until(&mut cx, window, "the new space's file", |cx| file_drawn(cx, &files[0].1));
	}
}

/// Move it there moves the chat, the window follows it and the emptied new space goes. Keep it
/// here keeps the chat and its space, and the offer goes.
#[test]
fn the_move_offers_keys_move_the_chat_or_keep_it() {
	let (_scratch, app) = silent_scratch_app();
	let cse = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
	let new_chat = |title: &str| {
		let space = gs_services::spaces::add_new_space(&app).unwrap()["id"].str_or_empty().to_owned();
		let chat = gs_services::turns::lessons::create_chat(&app, title, Some(&space)).unwrap().unwrap()["id"].str_or_empty().to_owned();
		gs_services::spaces::update_space(&app, &space, &json!({ "name": "Induction proofs", "fits": cse })).unwrap();
		(space, chat)
	};
	let space_of = |chat: &str| app.stores.chats.get_chat(chat).unwrap()["spaceId"].str_or_empty().to_owned();

	let (space, chat) = new_chat("Strong induction");
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat.clone().into()));
	wait_until(&mut cx, window, "the offer", |cx| shows(cx, window, reg(CARD)));
	let new_tab = ctl("nav", &format!("space-{space}"));
	assert!(shows(&mut cx, window, new_tab.clone()), "the new space has no tab");
	click_in_sight(&mut cx, window, ctl("lesson", "move-there"));
	wait_until(&mut cx, window, "the chat to move", |_| space_of(&chat) == cse);
	wait_until(&mut cx, window, "the new space's tab and the offer to go", |cx| !shows(cx, window, new_tab.clone()) && !shows(cx, window, reg(CARD)));
	assert!(app.stores.spaces.get_space(&space).is_none(), "the emptied new space stayed");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(chat.into()), "the window left the chat");

	let (space, chat) = new_chat("Recurrences");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat.clone().into()), cx)));
	wait_until(&mut cx, window, "the second offer", |cx| shows(cx, window, reg(CARD)));
	click_in_sight(&mut cx, window, ctl("lesson", "keep-here"));
	wait_until(&mut cx, window, "the offer to go", |cx| !shows(cx, window, reg(CARD)));
	assert_eq!(space_of(&chat), space, "Keep it here moved the chat");
	assert!(app.stores.spaces.get_space(&space).is_some_and(|kept| kept.get("fits").is_none()), "the kept space still says where it fits");
}
