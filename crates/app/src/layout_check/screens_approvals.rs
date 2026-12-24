//! Headless layout and live-service checks for lesson approvals and empty chats:
//! - Interactive Plan Cards (`propose_plan` shape): weight tier chip, scope, summary, checkable
//!   steps (`Approve` -> `Approve 2 of 3`, disabled at 0 selected), `Cancel`, `Do it differently`.
//! - Permission approval steering (`Instead…`): inline field, `Esc` cancels back, `Send` dispatches
//!   `{ allow: false, message }` through `gs_services::turns::approvals::answer_approval`.
//! - Empty chat ready for composer input (no `"Start"` key; typing and sending launches Turn 1).

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, Focusable as _, HeadlessAppContext, Keystroke, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::fsx::write_text_atomic;
use gs_base::{ids, time};
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::jobs::list_all_jobs;
use gs_services::turns::is_turn_running;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{QUIET, load_arrival, play_for, type_in};
use super::reach::{click_in_sight, press_counted, press_in_sight};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{HEIGHT, WIDTHS, check_frame_rules, check_sheet, frames_asked_at_rest, heard, open_in, settle, tab_order, ticked, views};
use crate::derive::activity::{ActivityBlob, ActivityFeedData, ActivityProcess};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg, teacher_sheet};
use crate::look::compose::Width;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{JobStop, LessonPage, Waits, Work};
use crate::records::activity::ActivitySnapshot;
use crate::records::Read;
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson::{BackgroundJob, LiveWork, WorkStep};
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind};
use gs_core::session::turn_cause::TurnCause;

#[test]
pub(super) fn approval_and_start_screens_pass_at_all_four_widths() {
	check_plan_card_layout_and_toggles();
	check_permission_steering_and_escape();
	check_empty_chat_composer_ready();
	check_live_send_and_approval_steering();
}

fn check_plan_card_layout_and_toggles() {
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::plan_approval_item()], reading: None, jobs: Vec::new() };
					page.set_fixture_work(Some(work), vec![SharedString::from("Checked Probability space")], cx);
				});
			});
			play_for(&mut cx, window, QUIET);

			let says_working = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:lesson:wait-sentence".into())).is_some()).unwrap();
			assert!(!says_working(&mut cx), "the page says the teacher works while the plan card waits for the learner");

			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "plan card breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			// Uncheck one step -> Approve 2 of 3.
			assert_eq!(ticked(&mut cx, window, ctl("lesson", "plan-item-slides")), Some(true), "a picked step does not say it is ticked");
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-slides"));
			settle(&mut cx, window);
			assert_eq!(ticked(&mut cx, window, ctl("lesson", "plan-item-slides")), Some(false), "a step taken out does not say it is not ticked");
			if !reduce_motion && width == 1500. {
				headless::save_picture(&mut cx, window, "lesson-plan-approval-1500");
			}
			let after_toggle = check_frame_rules(&mut cx, window, class);
			assert!(after_toggle.is_empty(), "plan card toggled breaches at {width}:\n{}", after_toggle.join("\n"));

			// Uncheck the other two -> Approve is disabled and does not clear the card.
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-hw7"));
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-notes"));
			settle(&mut cx, window);
			cx.update(|cx| page.update(cx, |page, cx| page.approve_plan(SharedString::from("plan_update"), cx)));
			settle(&mut cx, window);
			assert!(cx.update(|cx| page.read(cx).has_approval()), "plan card approved with 0 checked items");

			// Re-check two items and approve -> clears card and records approval step.
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-hw7"));
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-notes"));
			settle(&mut cx, window);
			click_in_sight(&mut cx, window, ctl("lesson", "allow"));
			settle(&mut cx, window);
			assert!(!cx.update(|cx| page.read(cx).has_approval()), "Approve did not clear the plan card");
			assert!(cx.update(|cx| page.read(cx).steps.iter().any(|s| s.as_ref() == "Approved the plan")));
			assert!(says_working(&mut cx), "the line that says the teacher works did not come back after the plan was approved");
		}
	}
}

#[test]
fn a_long_plan_title_and_scope_wrap_inside_the_card() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		let mut plan = lesson_fixture::plan_approval_item();
		if let ApprovalKind::Plan { title, weight_label, .. } = &mut plan.kind {
			*title = "Rebuild the whole Probability study plan around the midterm, with every week's slides, homework and practice problems read again from the start".into();
			*weight_label = Some("14 slide decks, 6 homework sheets, 3 old midterms and the whole textbook chapter, about 180k tokens in all, over several long replies".into());
		}
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: vec![plan], reading: None, jobs: Vec::new() };
				page.set_fixture_work(Some(work), Vec::new(), cx);
			});
		});
		play_for(&mut cx, window, QUIET);
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "long plan breaches at {width}:\n{}", breaches.join("\n"));
	}
}

fn check_permission_steering_and_escape() {
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			let page = load_arrival(&mut cx, &frame);
			cx.update(|cx| {
				page.update(cx, |page, cx| {
					let work = Work { turn_live: true, cause: TurnCause::Answer, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::approval_item()], reading: None, jobs: Vec::new() };
					page.set_fixture_work(Some(work), vec![SharedString::from("Checked your fraction")], cx);
				});
			});
			play_for(&mut cx, window, QUIET);

			click_in_sight(&mut cx, window, ctl("lesson", "instead"));
			settle(&mut cx, window);
			assert!(is_steering(&mut cx, window, &page), "Instead… did not open steering field");
			cx.update_window(window, |_, window, cx| window.input("Use the textbook slides instead", cx)).unwrap();
			settle(&mut cx, window);
			if !reduce_motion && width == 1500. {
				headless::save_picture(&mut cx, window, "lesson-approval-steer-1500");
			}
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "approval steering breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			// Esc closes steering box without dismissing the card.
			let esc = Keystroke::parse("escape").unwrap();
			cx.update_window(window, |_, window, cx| window.dispatch_keystroke(esc, cx)).unwrap();
			settle(&mut cx, window);
			assert!(!is_steering(&mut cx, window, &page), "Esc did not close approval steering");
			assert!(cx.update(|cx| page.read(cx).has_approval()), "Esc should keep the approval card open");

			// Re-open, type and click Send -> clears card and records alternative step.
			click_in_sight(&mut cx, window, ctl("lesson", "instead"));
			settle(&mut cx, window);
			cx.update_window(window, |_, window, cx| window.input("Check Week 6 slides instead", cx)).unwrap();
			settle(&mut cx, window);
			click_in_sight(&mut cx, window, ctl("lesson", "instead-send"));
			settle(&mut cx, window);
			assert!(!cx.update(|cx| page.read(cx).has_approval()), "Send did not clear the approval card");
			assert!(cx.update(|cx| page.read(cx).steps.iter().any(|s| s.as_ref() == "Sent an alternative")));
		}
	}
}

/// The lesson as its record and its waiting plan card load.
fn load_waiting_plan(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Entity<LessonPage> {
	let page = load_arrival(cx, frame);
	let work = LiveWork { live: true, cause: Some(TurnCause::Message), steps: Vec::new(), approvals: vec![lesson_fixture::plan_approval_item()], jobs: Vec::new(), reading_file_id: None };
	cx.update(|cx| page.update(cx, |page, cx| page.apply_work(work, true, cx)));
	play_for(cx, window, QUIET);
	page
}

/// The lesson with two cards waiting at once, such as the reply's own and a background job's.
fn load_two_cards(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Entity<LessonPage> {
	let page = load_arrival(cx, frame);
	let job = ApprovalItem { id: "appr_job".into(), from_job: true, ..lesson_fixture::approval_item() };
	let work = LiveWork { live: true, cause: Some(TurnCause::Message), steps: Vec::new(), approvals: vec![lesson_fixture::approval_item(), job], jobs: Vec::new(), reading_file_id: None };
	cx.update(|cx| page.update(cx, |page, cx| page.apply_work(work, true, cx)));
	play_for(cx, window, QUIET);
	page
}

/// Whether Esc would close a waiting card's box.
fn is_steering(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &Entity<LessonPage>) -> bool {
	cx.update_window(window, |_, window, cx| page.read(cx).steer_on_top(window, cx).is_some()).unwrap()
}

/// The words in the open box of the waiting card at `at`.
fn steering_words(cx: &mut HeadlessAppContext, page: &Entity<LessonPage>, at: usize) -> Option<String> {
	cx.update(|cx| {
		let lesson = page.read(cx);
		let card = lesson.work.as_ref()?.approvals.get(at)?;
		Some(lesson.approvals.steering_field(&card.id)?.read(cx).value().to_string())
	})
}

/// A step taken out of a plan and words begun in its box are still there after a look at another
/// chat, so Approve never runs a step the learner took out.
#[test]
fn a_waiting_plan_keeps_its_choices_while_another_chat_shows() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_waiting_plan(&mut cx, window, &frame);
	click_in_sight(&mut cx, window, ctl("lesson", "plan-item-slides"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("lesson", "instead"));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("Only the homework", cx)).unwrap();
	settle(&mut cx, window);

	let open = |cx: &mut HeadlessAppContext, id: &'static str| {
		cx.update(|cx| page.update(cx, |page, cx| page.open_chat(id.into(), None, None, Vec::new(), &crate::view_state::ViewState::default(), cx)));
	};
	open(&mut cx, "chat_other");
	assert!(cx.update(|cx| page.read(cx).approvals.steers.is_empty()), "one chat's box is open in another");
	open(&mut cx, CHAT_ID);
	assert!(!is_steering(&mut cx, window, &page), "Esc would close a box whose card is not back yet");
	load_waiting_plan(&mut cx, window, &frame);
	assert_eq!(ticked(&mut cx, window, ctl("lesson", "plan-item-slides")), Some(false), "a step taken out is picked again");
	assert_eq!(ticked(&mut cx, window, ctl("lesson", "plan-item-hw7")), Some(true));
	assert_eq!(steering_words(&mut cx, &page, 0).as_deref(), Some("Only the homework"), "the words begun in the card's box are lost");

	// A deleted chat's choices go with it.
	open(&mut cx, "chat_other");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.drop_lesson_drafts(&[CHAT_ID.to_owned()], cx)));
	open(&mut cx, CHAT_ID);
	load_waiting_plan(&mut cx, window, &frame);
	assert_eq!(ticked(&mut cx, window, ctl("lesson", "plan-item-slides")), Some(true), "a deleted chat's choices were kept");
}

/// Two cards can wait at once. Each keeps its own box and words, and a key acts on the card it
/// belongs to.
#[test]
fn each_waiting_card_keeps_its_own_note() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_two_cards(&mut cx, window, &frame);
	let press = |cx: &mut HeadlessAppContext, control: &str| {
		click_in_sight(cx, window, ctl("lesson", control));
		settle(cx, window);
	};
	let write = |cx: &mut HeadlessAppContext, words: &str| {
		cx.update_window(window, |_, window, cx| window.input(words, cx)).unwrap();
		settle(cx, window);
	};
	let esc = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(cx, window);
	};

	press(&mut cx, "instead");
	write(&mut cx, "Only the homework");
	press(&mut cx, "instead-1");
	assert_eq!(steering_words(&mut cx, &page, 0).as_deref(), Some("Only the homework"), "the second card's box emptied the first one's");
	assert_eq!(steering_words(&mut cx, &page, 1).as_deref(), Some(""));

	// Esc closes only the box with the keyboard.
	esc(&mut cx);
	assert_eq!(steering_words(&mut cx, &page, 1), None);
	assert_eq!(steering_words(&mut cx, &page, 0).as_deref(), Some("Only the homework"));

	press(&mut cx, "instead-1");
	write(&mut cx, "Skip the figure");
	press(&mut cx, "instead-send-1");
	let waiting = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).work.as_ref().unwrap().approvals.iter().map(|card| card.id.to_string()).collect::<Vec<_>>());
	assert_eq!(waiting(&mut cx), ["appr_search"], "Send answered another card than its own");
	assert_eq!(steering_words(&mut cx, &page, 0).as_deref(), Some("Only the homework"), "sending one note dropped the other");

	esc(&mut cx);
	assert!(!is_steering(&mut cx, window, &page), "Esc did not close the last open box");
	assert_eq!(waiting(&mut cx), ["appr_search"]);
}

/// The second press of a double-click lands where the next request may stand by then, and it does not
/// answer that one.
#[test]
fn a_double_click_answers_one_request() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_two_cards(&mut cx, window, &frame);
	let waiting = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).work.as_ref().map_or(0, |work| work.approvals.len()));
	press_in_sight(&mut cx, window, ctl("lesson", "allow"));
	assert_eq!(waiting(&mut cx), 1, "Allow did not answer its request");
	press_counted(&mut cx, window, &ctl("lesson", "allow"), 2);
	assert_eq!(waiting(&mut cx), 1, "the double-click on Allow answered the next request too");

	press_in_sight(&mut cx, window, ctl("lesson", "instead"));
	cx.update_window(window, |_, window, cx| window.input("Only the homework", cx)).unwrap();
	settle(&mut cx, window);
	for (click_count, left) in [(2, 1), (1, 0)] {
		press_counted(&mut cx, window, &ctl("lesson", "instead-send"), click_count);
		assert_eq!(waiting(&mut cx), left, "after a press on Send counted {click_count}");
	}
}

/// Closing a card's box leaves the keyboard with the learner who types elsewhere: in the other
/// card's box, or in the message box.
#[test]
fn closing_a_cards_box_leaves_the_keyboard_where_the_learner_types() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = load_two_cards(&mut cx, window, &frame);
	for control in ["instead", "instead-1", "instead-cancel"] {
		click_in_sight(&mut cx, window, ctl("lesson", control));
		settle(&mut cx, window);
	}
	assert_eq!(steering_words(&mut cx, &page, 0), None, "Back did not close the first card's box");
	cx.update_window(window, |_, window, cx| window.input("Skip the figure", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(steering_words(&mut cx, &page, 1).as_deref(), Some("Skip the figure"), "closing one card's box took the keyboard from the other's");

	type_in(&mut cx, window, &page, "A thought");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(steering_words(&mut cx, &page, 1), None, "Esc did not close the open box");
	let typing = cx.update_window(window, |_, window, cx| page.read(cx).writing.read(cx).input().read(cx).focus_handle(cx).is_focused(window)).unwrap();
	assert!(typing, "closing the box took the caret out of the message box");
}

fn check_empty_chat_composer_ready() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
		play_for(&mut cx, window, QUIET);

		assert!(cx.update(|cx| matches!(page.read(cx).waits, Waits::Nothing(None))), "empty record should wait for composer input");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "next")).is_none()).unwrap(), "Start button should not render");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "ideas")).is_some()).unwrap(), "Ideas should be available on an empty chat");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "empty chat breaches at {width}:\n{}", breaches.join("\n"));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "empty chat asks frames at rest ({width})");
		if width == 1500. {
			headless::save_picture(&mut cx, window, "lesson-empty-composer-1500");
		}
	}
}

struct LiveEnv {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveEnv {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveEnv {
	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, &Entity<Frame>) -> bool) {
		for _ in 0..400 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(15));
		}
		panic!("waited 6 s for {what}");
	}
}

fn check_live_send_and_approval_steering() {
	let made = std::env::temp_dir().join(format!("gs-live-approval-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let agent = FakeAgent::new(vec![vec![
		FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "grep Bayes notes.md" }) },
		FakeStep::Text("Sure, let's check the formula directly without running grep.".to_owned()),
	]]);
	let runtime = agent.runtime();
	set_folder_agent(&app, runtime.agent()).unwrap();
	use_runtime(&app, runtime);

	// Create an empty chat (zero user/assistant messages) in a space and open it in Frame.
	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let chat = app.stores.chats.create_chat("Bayes review", Some("study"), Some(&space), None, &[]).unwrap();
	let chat_id = SharedString::from(chat["id"].str_or_empty().to_owned());

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);

	let mut env = LiveEnv { root, app, cx, window, frame };
	let place = Place::SavedLesson(chat_id.clone());
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.open_at(place, cx)));
	env.until("empty chat to load ready for composer input", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			lesson.title.as_ref() == "Bayes review" && matches!(lesson.waits, Waits::Nothing(None))
		})
	});
	assert!(env.cx.update_window(env.window, |_, window, _| window.try_find(ctl("lesson", "next")).is_none()).unwrap());

	// Send from the composer -> live Turn 1 starts and pauses on Bash approval -> steer via Instead… -> settles cleanly.
	env.cx
		.update_window(env.window, |_, window, cx| {
			let writing = env.frame.read(cx).lesson().read(cx).writing.clone();
			writing.update(cx, |box_, cx| box_.focus(window, cx));
			window.input("Help me review Bayes' rule", cx);
		})
		.unwrap();
	settle(&mut env.cx, env.window);
	click_in_sight(&mut env.cx, env.window, ctl("lesson", "send"));
	env.until("live Bash approval card to appear", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).has_approval()));
	assert!(env.cx.update_window(env.window, |_, window, _| window.try_find(reg("lesson:allow")).is_some()).unwrap());

	click_in_sight(&mut env.cx, env.window, ctl("lesson", "instead"));
	settle(&mut env.cx, env.window);
	env.cx.update_window(env.window, |_, window, cx| window.input("Skip shell commands and explain directly", cx)).unwrap();
	settle(&mut env.cx, env.window);
	check_box_after_settings(&mut env, &chat_id);
	click_in_sight(&mut env.cx, env.window, ctl("lesson", "instead-send"));

	let app_check = env.app.clone();
	let id_check = chat_id.to_string();
	env.until("steered turn to settle with reply", |cx, frame| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().read(cx);
			!is_turn_running(&app_check, &id_check) && !lesson.busy() && !lesson.blocks.is_empty()
		})
	});
}

/// The words begun in the waiting card's box are there again after a look at Settings.
fn check_box_after_settings(env: &mut LiveEnv, chat_id: &SharedString) {
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut env.cx, env.window);
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat_id.clone()), cx)));
	env.until("the waiting card to come back", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).has_approval()));
	let page = env.cx.update(|cx| env.frame.read(cx).lesson().clone());
	assert_eq!(steering_words(&mut env.cx, &page, 0).as_deref(), Some("Skip shell commands and explain directly"), "a look at Settings emptied the card's box");
}

#[test]
pub(super) fn background_helper_and_idle_approval_pass_layout_and_the_teachers_sheet() {
	let now = clock::now_ms();
	let pdf_line: SharedString = "Looking closely at page 29 of CSE29 Problem Sets Study Guide.pdf".into();
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)] {
		let (mut cx, window, frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| {
				let mut snap = views::with_data(now);
				// Clear deadlines so the running background helper is the only thing the teacher's sheet shows.
				snap.deadlines = Read::Ready(Default::default());
				snap
			},
			Place::SavedLesson(CHAT_ID.into()),
		);
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(bg_helper_snapshot(now), Vec::new(), Vec::new(), Vec::new(), cx)));
		check_live_turn_with_bg_helper(&mut cx, window, &page, &pdf_line, width, class);
		check_idle_bg_helper_and_sheet(&mut cx, window, &page, &pdf_line, width, class);
		check_idle_bg_approval(&mut cx, window, &page, width, class);
	}
}

fn bg_helper_snapshot(now: i64) -> ActivitySnapshot {
	ActivitySnapshot {
		feed: ActivityFeedData {
			blobs: vec![ActivityBlob {
				id: "job_pdf_1".into(),
				process: ActivityProcess::Job,
				job_kind: Some("pdf".into()),
				phase: None,
				title: "CSE29 Problem Sets Study Guide.pdf".into(),
				lesson_title: Some("PA5 test commands".into()),
				chat_id: CHAT_ID.into(),
				opens_lesson: true,
				started_at: now - 18_000,
				context: None,
				activity: "pdf_render: 29 @150dpi".into(),
				model: Some("agent:outside-agent".into()),
				steps: Some(3),
			}],
			failed: Vec::new(),
		},
		..ActivitySnapshot::default()
	}
}

fn check_live_turn_with_bg_helper(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	page: &Entity<crate::pages::lesson::LessonPage>,
	pdf_line: &SharedString,
	width: f32,
	class: Width,
) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.following = true;
			page.apply_work(
				LiveWork {
					live: true,
					cause: Some(TurnCause::Message),
					steps: vec![
						WorkStep { id: "s1".into(), text: "Reading syllabus.pdf".into(), reads: false },
						WorkStep { id: "s2".into(), text: "Running a command".into(), reads: false },
						WorkStep { id: "s3".into(), text: pdf_line.clone(), reads: false },
					],
					approvals: Vec::new(),
					jobs: vec![BackgroundJob { id: "job_pdf_1".into(), kind: "pdf".into(), line: pdf_line.clone() }],
					reading_file_id: None,
				},
				true,
				cx,
			);
			cx.notify();
		});
	});
	play_for(cx, window, QUIET);
	let bg_live = cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs"))).unwrap().expect("background job row missing during live turn").bounds();
	assert!(bg_live.size.height > px(0.) && bg_live.top() >= px(0.) && bg_live.bottom() <= px(HEIGHT), "background job row off-screen at {width}: {bg_live:?}");
	let wait = cx.update_window(window, |_, window, _| window.try_find(reg("lesson:wait"))).unwrap().expect("wait block missing during live turn").bounds();
	assert!(wait.top() >= px(0.) && wait.bottom() <= px(HEIGHT), "wait block off-screen at {width}: {wait:?}");
	let live_breaches = check_frame_rules(cx, window, class);
	assert!(live_breaches.is_empty(), "live turn + background helper breaches at {width}:\n{}", live_breaches.join("\n"));
	if (width - 1440.).abs() < 1. {
		headless::save_picture(cx, window, "lesson-bg-live-dark-1440");
	}
}

fn check_idle_bg_helper_and_sheet(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	page: &Entity<crate::pages::lesson::LessonPage>,
	pdf_line: &SharedString,
	width: f32,
	class: Width,
) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.following = false;
			page.column.scroll_to_top_of_item(1);
			page.apply_work(
				LiveWork { live: false, cause: None, steps: Vec::new(), approvals: Vec::new(), jobs: vec![BackgroundJob { id: "job_pdf_1".into(), kind: "pdf".into(), line: pdf_line.clone() }], reading_file_id: None },
				false,
				cx,
			);
			cx.notify();
		});
	});
	play_for(cx, window, QUIET);
	let bg_idle = cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs"))).unwrap().expect("background job row missing while scrolled up").bounds();
	assert!(bg_idle.size.height > px(0.) && bg_idle.top() >= px(0.) && bg_idle.bottom() <= px(HEIGHT), "background job row must stay pinned while scrolled up at {width}: {bg_idle:?}");
	assert!(!cx.update(|cx| page.read(cx).busy()), "background job must not mark lesson busy");
	let breaches = check_frame_rules(cx, window, class);
	assert!(breaches.is_empty(), "background helper layout breaches at {width}:\n{}", breaches.join("\n"));
	if (width - 1440.).abs() < 1. {
		click_in_sight(cx, window, ctl("nav", "teacher"));
		play_for(cx, window, QUIET);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("sheet:teacher")).is_some()).unwrap(), "the teacher's sheet did not open while only a background job runs");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("teacher", "blob-job_pdf_1")).is_some()).unwrap(), "the teacher's sheet has no row for the background job");
		let sheet_breaches = check_sheet(cx, window, teacher_sheet::SHEET);
		assert!(sheet_breaches.is_empty(), "the teacher's sheet with a background job breaches at 1440:\n{}", sheet_breaches.join("\n"));
		headless::save_picture(cx, window, "lesson-bg-helper-sheet-1440");
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		play_for(cx, window, QUIET);
	}
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.job_stops.insert("job_pdf_1".into(), JobStop::Failed);
			cx.notify();
		});
	});
	play_for(cx, window, QUIET);
	assert_eq!(heard(cx, window, &stop_why("job_pdf_1")).as_deref(), Some(STOP_FAILED), "the row does not say that Stop failed at {width}");
	let grown = cx.update_window(window, |_, window, _| window.find(reg("lesson:bg-jobs")).bounds()).unwrap();
	assert!(grown.size.height > bg_idle.size.height && grown.bottom() <= px(HEIGHT), "the row has no room for its error at {width}: {grown:?}");
	let failed_breaches = check_frame_rules(cx, window, class);
	assert!(failed_breaches.is_empty(), "a Stop that failed breaches at {width}:\n{}", failed_breaches.join("\n"));
	click_in_sight(cx, window, ctl("lesson", "stop-job-job_pdf_1"));
	play_for(cx, window, QUIET);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_none()).unwrap(), "Stop did not clear background helper row at {width}");
}

const STOP_FAILED: &str = "Stop didn't go through. Try again.";

/// The line under a background job's row that says its Stop failed.
fn stop_why(job_id: &str) -> ElementId {
	ElementId::Name(format!("txt:lesson:stop-job-{job_id}-error").into())
}

/// A Stop that could not be saved leaves the job running, and its row says so. The next press stops
/// the job.
#[test]
fn a_stop_that_could_not_be_saved_says_so_under_the_jobs_row() {
	use std::os::unix::fs::PermissionsExt;
	let (_scratch, app) = silent_scratch_app();
	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned();
	let chat = app.stores.chats.create_chat("Bayes review", Some("study"), Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
	// Looks for jobs a crash left behind, which happens at most twice a minute, so this one is not run again.
	list_all_jobs(&app);
	let jobs = app.paths.data.join("jobs");
	std::fs::create_dir_all(&jobs).unwrap();
	let at = time::iso_now();
	let job = json!({ "id": "job_1", "kind": "demo", "chatId": chat, "toolCallId": "call_1", "status": "running", "activity": "starting", "createdAt": at, "updatedAt": at });
	write_text_atomic(&jobs.join("job_1.json"), &gs_json::stringify(&job)).unwrap();
	let let_jobs_save = |save: bool| std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(if save { 0o755 } else { 0o555 })).unwrap();
	let status = || app.stores.jobs.get_job("job_1").unwrap()["status"].str_or_empty().to_owned();

	let (mut cx, window, _frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat.into()));
	let stop = ctl("lesson", "stop-job-job_1");
	wait_until(&mut cx, window, "the job's row", |cx| cx.update_window(window, |_, window, _| window.try_find(stop.clone()).is_some()).unwrap());
	let_jobs_save(false);
	click_in_sight(&mut cx, window, stop.clone());
	wait_until(&mut cx, window, "the line that says Stop failed", |cx| heard(cx, window, &stop_why("job_1")).as_deref() == Some(STOP_FAILED));
	assert_eq!(status(), "running");
	let_jobs_save(true);
	click_in_sight(&mut cx, window, stop);
	wait_until(&mut cx, window, "the stopped job's row to go", |cx| cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_none()).unwrap());
	assert_eq!(status(), "error");
}

fn check_idle_bg_approval(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	page: &Entity<crate::pages::lesson::LessonPage>,
	width: f32,
	class: Width,
) {
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_work(LiveWork { live: false, cause: None, steps: Vec::new(), approvals: vec![lesson_fixture::approval_item()], jobs: Vec::new(), reading_file_id: None }, false, cx);
			cx.notify();
		});
	});
	play_for(cx, window, QUIET);
	assert!(cx.update(|cx| page.read(cx).has_approval()), "idle background approval missing");
	assert!(!cx.update(|cx| page.read(cx).busy()), "idle background approval must not mark main turn busy");
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:allow")).is_some()).unwrap(), "idle background approval card not rendered at {width}");
	let appr_breaches = check_frame_rules(cx, window, class);
	assert!(appr_breaches.is_empty(), "idle background approval breaches at {width}:\n{}", appr_breaches.join("\n"));
	click_in_sight(cx, window, ctl("lesson", "allow"));
	play_for(cx, window, QUIET);
	assert!(!cx.update(|cx| page.read(cx).has_approval()), "Allow did not clear idle background approval");
}
