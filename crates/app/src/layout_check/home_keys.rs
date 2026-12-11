//! One Window Home's keys, pressed as a learner would: Continue hero, top-bar space tabs,
//! composer Study/Ask, New Learner's Try asking chips and Add a folder, teacher question card,
//! Add a deadline, and Activity watch-and-read flow.

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gs_base::clock;

use super::{click_and_settle, open, settle, views};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

#[test]
fn home_with_spaces_uses_unified_composer_and_new_learner_opens_add_space() {
	let (mut cx, window, frame) = open(1440., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "writing")).is_some()).unwrap(), "Home must embed the unified AskPage composer");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "ask")).is_some() && window.try_find(ctl("study", "start")).is_none()).unwrap(), "Home composer must use the single Send key");
	click_and_settle(&mut cx, window, ctl("home", "continue"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_trees".into()), "Home Continue did not open the unfinished lesson");

	let (mut cx, window, _frame) = open(1440., |_| views::new_learner(), Place::Home);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find("txt:home:new-welcome").is_some()).unwrap(), "New learner Home welcome line missing");
	click_and_settle(&mut cx, window, ctl("nav", "add-space"));
	let shown = cx.update_window(window, |_, window, _| window.try_find(reg("dialog:space-dialog")).is_some()).unwrap();
	assert!(shown, "Top-bar + on the new learner's Home did not open the Add a space dialog");
}

#[test]
fn home_left_spaces_and_right_deadlines_navigate_where_they_say() {
	let (mut cx, window, frame) = open(1440., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_span"));
	assert_eq!(
		cx.update(|cx| frame.read(cx).place()),
		Place::Space { id: "spc_span".into(), page: SpacePage::Progress },
		"clicking a space in the top bar did not open that space"
	);

	click_and_settle(&mut cx, window, ctl("nav", "home"));
	click_and_settle(&mut cx, window, ctl("home", "featured-deadline"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Deadline("dl_quiz".into()), "clicking Home's featured deadline did not open its page");
}

#[test]
fn home_teacher_question_card_waves_off_cleanly() {
	let (mut cx, window, _frame) = open(1440., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:teacher-gap")).is_some()).unwrap(), "teacher question card missing on Home");
	click_and_settle(&mut cx, window, ctl("home", "gap-wave"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("home:teacher-gap")).is_none()).unwrap(), "waving off the teacher question card left it drawn");
}

/// Without deadlines, Home keeps the quiet Add a deadline control; asking the teacher from the
/// question card in a space's corner opens Activity and Read goes to Study.
#[test]
fn stay_and_watch_opens_activity_and_the_reply_is_read_on_ask() {
	let (mut cx, window, _) = open(1500., |_| views::no_deadlines(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("home", "add-deadline")).is_some()).unwrap(), "Add a deadline key should be reachable on Home");
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("gap-notice", "update"));
	assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Ask did not open Activity");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("activity", "read")).is_none()).unwrap(), "the reply came at once");
	cx.background_executor.advance_clock(Duration::from_millis(2500));
	settle(&mut cx, window);
	headless::picture(&mut cx, window, "home-watching");
	click_and_settle(&mut cx, window, ctl("activity", "read"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Home, "Read should keep Home open");
	assert!(cx.update(|cx| frame.read(cx).activity().is_open()), "Activity closed by itself");
}
