//! Home's keys, pressed as a learner would: "Study" with and without a topic, a week block's "Mark
//! done" and "Undo" with the tick held in memory, a block's card and its keys, and the
//! stay-and-watch key that opens Activity while the teacher works.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext};
use gs_base::clock;

use super::{click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::records::deadlines::Deadlines;

/// Shows the block's own keys, which come in under the pointer.
fn hover(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) {
	cx.update_window(window, |_, window, cx| {
		window.hover(ctl("week", thing), cx);
		window.render_frame(cx);
	})
	.unwrap();
}

fn deadlines(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Deadlines {
	cx.update(|cx| frame.read(cx).feed().read(cx).data().deadlines.ready().cloned().unwrap())
}

fn is_done_today(deadlines: &Deadlines, id: &str) -> (bool, bool) {
	(deadlines.done_today.iter().any(|done| done.id == id), deadlines.open.iter().any(|open| open.id == id))
}

#[test]
fn study_with_nothing_typed_stays_and_with_a_topic_opens_the_lesson() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("home", "study"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Home, "Study with nothing typed left Home");
	cx.update_window(window, |_, window, cx| {
		window.input("Bayes' rule", cx);
		window.press("enter", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)), "Enter with a topic typed did not open a lesson");
}

#[test]
fn mark_done_on_a_week_block_ticks_it_and_undo_takes_it_back() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	hover(&mut cx, window, "dl_quiz");
	click_and_settle(&mut cx, window, ctl("week", "done-dl_quiz"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (true, false), "Mark done did not tick Quiz 3");
	headless::picture(&mut cx, window, "home-ticked");
	hover(&mut cx, window, "dl_quiz");
	click_and_settle(&mut cx, window, ctl("week", "undo-dl_quiz"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (false, true), "Undo did not put Quiz 3 back");
}

/// A block clicked in the week shows in the card above it, as in Tauri: framed in ink in the
/// week, and the card's check box, main key and title act on it.
#[test]
fn a_picked_block_shows_in_the_card_above() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("week", "dl_mid"));
	headless::picture(&mut cx, window, "home-picked");
	click_and_settle(&mut cx, window, ctl("home", "starter-deadline-open"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Deadline("dl_mid".into()), "the card does not show the picked midterm");
	click_and_settle(&mut cx, window, ctl("nav", "home"));
	click_and_settle(&mut cx, window, ctl("week", "dl_mid"));
	click_and_settle(&mut cx, window, ctl("home", "starter-deadline-done"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_mid"), (true, false), "the card's check box did not tick the picked midterm");
	click_and_settle(&mut cx, window, ctl("week", "dl_ps4"));
	click_and_settle(&mut cx, window, ctl("home", "starter-deadline"));
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)), "the card's main key did not open the picked deadline's lesson");
}

/// Picking another deadline swaps the card: the new one slides in from the right.
#[test]
fn the_starters_swap_when_the_next_thing_changes() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let left = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| f32::from(window.find(ctl("home", "starter-deadline")).bounds().left())).unwrap();
	click_and_settle(&mut cx, window, ctl("week", "dl_ps4"));
	let at_rest = left(&mut cx);
	cx.update_window(window, |_, window, cx| window.click(ctl("week", "dl_mid"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(50));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let moving = left(&mut cx);
	settle(&mut cx, window);
	// The new rows' key may be wider than the old one's, so their place is read once they rest.
	let place = left(&mut cx);
	assert!(moving > place + 1., "50 ms into the swap the new rows are at {moving}, their place is {place}");
	assert!((place - at_rest).abs() < 160., "the new rows came to rest at {place}, far from the card's key at {at_rest}");
}

#[test]
fn an_outlines_answer_takes_it_off_the_week() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let outline = deadlines(&mut cx, &frame).outlines[0].key.clone();
	click_and_settle(&mut cx, window, ctl("week", &outline));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:outline")).is_some()).unwrap(), "the picked outline is not in the card above");
	headless::picture(&mut cx, window, "home-picked-outline");
	click_and_settle(&mut cx, window, ctl("home", "outline-answer"));
	assert!(deadlines(&mut cx, &frame).outlines.is_empty(), "the outline's answer left it on the week");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("week", &outline)).is_none()).unwrap(), "the outline is still drawn");
}

/// "Ask Quigley" on the no-deadline Home: Activity opens by itself, the teacher's rows land one by
/// one, and "Read" goes to the reply.
#[test]
fn stay_and_watch_opens_activity_and_the_reply_is_read_on_ask() {
	let (mut cx, window, frame) = open(1500., |_| views::no_deadlines(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("home", "ask"));
	assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Ask did not open Activity");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("activity", "read")).is_none()).unwrap(), "the reply came at once");
	cx.background_executor.advance_clock(Duration::from_millis(2500));
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "home-watching");
	click_and_settle(&mut cx, window, ctl("activity", "read"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Ask(None), "Read did not open the reply");
	assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Activity closed by itself");
}

#[test]
fn mark_done_on_the_next_card_keeps_it_there_stamped_until_undo() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let shows = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("home", thing)).is_some()).unwrap();
	assert!(cx.update(|cx| frame.read(cx).home().read(cx).ticked.is_none()));
	click_and_settle(&mut cx, window, ctl("home", "starter-deadline-done"));
	let ticked = cx.update(|cx| frame.read(cx).home().read(cx).ticked.clone()).expect("Mark done kept no deadline on the card");
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), &ticked), (true, false), "Mark done did not tick the card's deadline");
	assert!(shows(&mut cx, "starter-deadline-undo") && !shows(&mut cx, "starter-deadline"), "a ticked card shows Undo and no main key");
	headless::picture(&mut cx, window, "home-next-card-ticked");
	click_and_settle(&mut cx, window, ctl("home", "starter-deadline-undo"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), &ticked), (false, true), "Undo did not put the deadline back");
	assert!(shows(&mut cx, "starter-deadline-done") && shows(&mut cx, "starter-deadline"), "Undo did not bring back Mark done and the main key");
}
