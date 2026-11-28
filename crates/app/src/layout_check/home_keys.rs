//! Home's keys, pressed as a learner would: "Study" with and without a topic, and Command's palette
//! with its Study row; a week block's "Mark done" and "Undo" with the tick held in memory, a block's
//! card and its keys, Tool's lead and Command's detail turned to a thing and ticked there, and the
//! stay-and-watch key that opens Activity while the scripted teacher works.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext};
use gs_base::clock;

use super::{click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::LookKind;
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
	for kind in [LookKind::Quiet, LookKind::Tool] {
		let (mut cx, window, frame) = open(kind, 1100., |_| views::with_data(clock::now_ms()), Place::Home);
		click_and_settle(&mut cx, window, ctl("home", "study"));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Home, "Study with nothing typed left Home in {}", kind.name());
		cx.update_window(window, |_, window, cx| {
			window.input("Bayes' rule", cx);
			window.press("enter", cx);
		})
		.unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Lesson, "Enter with a topic typed did not open the lesson in {}", kind.name());
	}
}

#[test]
fn mark_done_on_a_week_block_ticks_it_and_undo_takes_it_back() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	hover(&mut cx, window, "dl_quiz");
	click_and_settle(&mut cx, window, ctl("week", "done-dl_quiz"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (true, false), "Mark done did not tick Quiz 3");
	headless::picture(&mut cx, window, "home-ticked-quiet");
	hover(&mut cx, window, "dl_quiz");
	click_and_settle(&mut cx, window, ctl("week", "undo-dl_quiz"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (false, true), "Undo did not put Quiz 3 back");
}

#[test]
fn a_blocks_card_ticks_and_studies() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("week", "dl_mid"));
	headless::picture(&mut cx, window, "home-card-quiet");
	click_and_settle(&mut cx, window, ctl("card", "done"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_mid"), (true, false), "the card's Mark done did not tick the midterm");
	click_and_settle(&mut cx, window, ctl("week", "dl_ps4"));
	click_and_settle(&mut cx, window, ctl("card", "main"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Lesson, "the card's main key did not open the lesson");
}

/// Marking the picked deadline done makes another one the next thing, and the starter rows swap:
/// the new ones slide in from the right.
#[test]
fn the_starters_swap_when_the_next_thing_changes() {
	let (mut cx, window, _frame) = open(LookKind::Quiet, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let left = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| f32::from(window.find(ctl("home", "starter-deadline")).bounds().left())).unwrap();
	let at_rest = left(&mut cx);
	click_and_settle(&mut cx, window, ctl("week", "dl_mid"));
	cx.update_window(window, |_, window, cx| window.click(ctl("card", "done"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(50));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let moving = left(&mut cx);
	assert!(moving > at_rest + 1., "50 ms into the swap the new rows are at {moving}, their place is {at_rest}");
	settle(&mut cx, window);
	assert!((left(&mut cx) - at_rest).abs() < 0.5, "the new rows did not come to their place");
}

#[test]
fn an_outlines_answer_takes_it_off_the_week() {
	let (mut cx, window, frame) = open(LookKind::Quiet, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let outline = deadlines(&mut cx, &frame).outlines[0].key.clone();
	click_and_settle(&mut cx, window, ctl("week", &outline));
	click_and_settle(&mut cx, window, ctl("card", "answer"));
	assert!(deadlines(&mut cx, &frame).outlines.is_empty(), "the outline's answer left it on the week");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("week", &outline)).is_none()).unwrap(), "the outline is still drawn");
}

/// "Ask Quigley" on the no-deadline Home: Activity opens by itself, the teacher's rows land one by
/// one, and "Read" goes to the reply.
#[test]
fn stay_and_watch_opens_activity_and_the_reply_is_read_on_ask() {
	for kind in LookKind::ALL {
		// Command asks from a missing deadline's detail, where the foot bar holds "Ask Quigley".
		let (mut cx, window, frame) = if kind == LookKind::Command { open(kind, 1500., |_| views::with_data(clock::now_ms()), Place::Home) } else { open(kind, 1500., |_| views::no_deadlines(clock::now_ms()), Place::Home) };
		if kind == LookKind::Command {
			let outline = deadlines(&mut cx, &frame).outlines[0].key.clone();
			click_and_settle(&mut cx, window, ctl("home", &format!("due-{outline}")));
			click_and_settle(&mut cx, window, ctl("home", "lead-ask"));
		} else {
			click_and_settle(&mut cx, window, ctl("home", "ask"));
		}
		assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Ask did not open Activity in {}", kind.name());
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("activity", "read")).is_none()).unwrap(), "the reply came at once");
		cx.background_executor.advance_clock(Duration::from_millis(2500));
		settle(&mut cx, window);
		headless::picture(&mut cx, window, &format!("home-watching-{}", kind.name().to_lowercase()));
		click_and_settle(&mut cx, window, ctl("activity", "read"));
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Ask, "Read did not open the reply in {}", kind.name());
		assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Activity closed by itself in {}", kind.name());
	}
}

/// A click on a block turns Tool's lead to it, where it is marked done and undone; a second click
/// turns the lead back to the deadline Home picks.
#[test]
fn a_block_turns_tools_lead_to_it_and_back() {
	let (mut cx, window, frame) = open(LookKind::Tool, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("week", "dl_quiz"));
	click_and_settle(&mut cx, window, ctl("home", "lead-done"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (true, false), "the lead's Mark done did not tick Quiz 3");
	headless::picture(&mut cx, window, "home-lead-done-tool");
	click_and_settle(&mut cx, window, ctl("home", "lead-undo"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (false, true), "the lead's Undo did not put Quiz 3 back");
	click_and_settle(&mut cx, window, ctl("week", "dl_quiz"));
	click_and_settle(&mut cx, window, ctl("home", "lead-done"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_mid"), (true, false), "a second click did not turn the lead back to the midterm");
}

/// A click on an outline turns Tool's lead to its question, whose answer takes it off the week.
#[test]
fn an_outline_turns_tools_lead_to_its_question() {
	let (mut cx, window, frame) = open(LookKind::Tool, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let outline = deadlines(&mut cx, &frame).outlines[0].key.clone();
	click_and_settle(&mut cx, window, ctl("week", &outline));
	headless::picture(&mut cx, window, "home-lead-outline-tool");
	click_and_settle(&mut cx, window, ctl("home", "lead-answer"));
	assert!(deadlines(&mut cx, &frame).outlines.is_empty(), "the outline's answer on the lead left it on the week");
}

fn palette_open(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(crate::kit::reg("palette")).is_some()).unwrap()
}

/// Command's command bar opens the palette, Esc closes it where it stands, and a topic typed and
/// Enter run its Study row, which opens the lesson.
#[test]
fn commands_study_row_opens_the_lesson_and_esc_closes_the_palette() {
	let (mut cx, window, frame) = open(LookKind::Command, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("bar", "command"));
	assert!(palette_open(&mut cx, window), "the command bar did not open the palette");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!palette_open(&mut cx, window), "Esc did not close the palette");
	click_and_settle(&mut cx, window, ctl("bar", "command"));
	cx.update_window(window, |_, window, cx| window.input("Bayes' rule", cx)).unwrap();
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "palette-typed-command");
	let first = cx.update_window(window, |_, window, _| window.try_find(ctl("palette", "study")).map(|row| row.bounds().top())).unwrap();
	let next = cx.update_window(window, |_, window, _| window.try_find(ctl("palette", "topic-t_bayes")).map(|row| row.bounds().top())).unwrap();
	assert!(first.zip(next).is_some_and(|(first, next)| first < next), "the Study row is not first: {first:?}, then {next:?}");
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Lesson, "Enter on the Study row did not open the lesson");
	assert!(!palette_open(&mut cx, window), "the palette stayed open after its row ran");
}

/// A deadline's row turns Command's detail to it, the foot bar's "Mark done" ticks it and its main
/// key turns to "Undo", which puts it back; a topic's row turns the detail to the topic.
#[test]
fn a_row_turns_commands_detail_and_the_foot_bar_ticks_it() {
	let (mut cx, window, frame) = open(LookKind::Command, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("home", "due-dl_quiz"));
	click_and_settle(&mut cx, window, ctl("home", "lead-done"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (true, false), "the foot bar's Mark done did not tick Quiz 3");
	headless::picture(&mut cx, window, "home-detail-done-command");
	click_and_settle(&mut cx, window, ctl("home", "lead-undo"));
	assert_eq!(is_done_today(&deadlines(&mut cx, &frame), "dl_quiz"), (false, true), "the foot bar's Undo did not put Quiz 3 back");
	super::reach::scroll_to(&mut cx, window, &ctl("home", "work-on-0"));
	click_and_settle(&mut cx, window, ctl("home", "work-on-0"));
	let shown = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:home:lead-strength".into())).is_some()).unwrap();
	assert!(shown, "the topic's row did not turn the detail to its strength");
	headless::picture(&mut cx, window, "home-detail-topic-command");
}
