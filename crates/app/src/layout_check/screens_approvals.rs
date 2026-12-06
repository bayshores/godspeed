//! Headless layout and live-service checks for lesson approvals and never-started lessons:
//! - Interactive Plan Cards (`propose_plan` shape): weight tier chip, scope, summary, checkable
//!   steps (`Approve` -> `Approve 2 of 3`, disabled at 0 selected), `Cancel`, `Do it differently`.
//! - Permission approval steering (`Instead…`): inline field, `Esc` cancels back, `Send` dispatches
//!   `{ allow: false, message }` through `gs_services::turns::turn_runs::answer_approval`.
//! - Never-started lesson `"Start"` key (hides `"Try asking"`, clicking `"Start"` launches Turn 1).

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Keystroke, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_json::json;
use gs_runtime::fake::{FakeAgent, FakeStep};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agents::use_runtime;
use gs_services::turns::turn_liveness::is_turn_running;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::{QUIET, load_arrival, play_for};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, press_from_keys, settle, tab_order, views};
use crate::derive::activity::{ActivityBlob, ActivityFeedData, ActivityProcess};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{Waits, Work};
use crate::pages::lesson_next::NextKey;
use crate::records::activity::ActivitySnapshot;
use crate::records::Read;
use crate::records::feed::tests::RUNTIME;
use crate::records::lesson::{BackgroundJob, LiveWork};
use gs_core::session::turn_cause::TurnCause;

#[test]
pub(super) fn approval_and_start_screens_pass_at_all_four_widths() {
	check_plan_card_layout_and_toggles();
	check_permission_steering_and_escape();
	check_unstarted_start_key();
	check_live_start_and_approval_steering();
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

			let mut breaches = check_frame_rules(&mut cx, window, class, false);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "plan card breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			// Uncheck one step -> Approve 2 of 3.
			click_in_sight(&mut cx, window, ctl("lesson", "plan-item-slides"));
			settle(&mut cx, window);
			if !reduce_motion && width == 1500. {
				headless::picture(&mut cx, window, "lesson-plan-approval-1500");
			}
			let after_toggle = check_frame_rules(&mut cx, window, class, false);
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
		}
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
			assert!(cx.update(|cx| page.read(cx).is_steering_approval()), "Instead… did not open steering field");
			cx.update_window(window, |_, window, cx| window.input("Use the textbook slides instead", cx)).unwrap();
			settle(&mut cx, window);
			if !reduce_motion && width == 1500. {
				headless::picture(&mut cx, window, "lesson-approval-steer-1500");
			}
			let breaches = check_frame_rules(&mut cx, window, class, false);
			assert!(breaches.is_empty(), "approval steering breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));

			// Esc closes steering box without dismissing the card.
			let esc = Keystroke::parse("escape").unwrap();
			cx.update_window(window, |_, window, cx| window.dispatch_keystroke(esc, cx)).unwrap();
			settle(&mut cx, window);
			assert!(!cx.update(|cx| page.read(cx).is_steering_approval()), "Esc did not close approval steering");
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

fn check_unstarted_start_key() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
		play_for(&mut cx, window, QUIET);

		assert!(cx.update(|cx| matches!(page.read(cx).waits, Waits::Nothing(Some(NextKey::Start)))), "unstarted record should offer NextKey::Start");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "next")).is_some()).unwrap(), "Start button missing");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "ideas")).is_none()).unwrap(), "Ideas should be hidden before Start");
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "unstarted lesson breaches at {width}:\n{}", breaches.join("\n"));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "unstarted lesson asks frames at rest ({width})");
		if width == 1500. {
			headless::picture(&mut cx, window, "lesson-start-key-1500");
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

fn check_live_start_and_approval_steering() {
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

	// Create a never-started chat (zero user/assistant messages) and open it in Frame.
	let chat = app.stores.chats.create_chat("Bayes review", Some("study"), None, None, &[]).unwrap();
	let chat_id = SharedString::from(chat["id"].str_or_empty().to_owned());

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);

	let mut env = LiveEnv { root, app, cx, window, frame };
	let place = Place::SavedLesson(chat_id.clone());
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.open_at(place, cx)));
	env.until("unstarted lesson to show Start key", |cx, frame| {
		cx.update(|cx| matches!(frame.read(cx).lesson().read(cx).waits, Waits::Nothing(Some(NextKey::Start))))
	});
	assert!(env.cx.update_window(env.window, |_, window, _| window.try_find(ctl("lesson", "ideas")).is_none()).unwrap());

	// Click Start -> live Turn 1 starts and pauses on Bash approval -> steer via Instead… -> settles cleanly.
	click_in_sight(&mut env.cx, env.window, ctl("lesson", "next"));
	env.until("live Bash approval card to appear", |cx, frame| cx.update(|cx| frame.read(cx).lesson().read(cx).has_approval()));
	assert!(env.cx.update_window(env.window, |_, window, _| window.try_find(reg("lesson:allow")).is_some()).unwrap());

	click_in_sight(&mut env.cx, env.window, ctl("lesson", "instead"));
	settle(&mut env.cx, env.window);
	env.cx.update_window(env.window, |_, window, cx| window.input("Skip shell commands and explain directly", cx)).unwrap();
	settle(&mut env.cx, env.window);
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

#[test]
pub(super) fn background_helper_and_idle_approval_pass_layout_and_peek() {
	let now = clock::now_ms();
	let bg_snapshot = || ActivitySnapshot {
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
	};

	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| {
				let mut snap = views::with_data(now);
				// Clear deadlines so `background_count == 1` is the sole item enabling Peek.
				snap.deadlines = Read::Ready(Default::default());
				snap
			},
			Place::SavedLesson(CHAT_ID.into()),
		);
		let page = load_arrival(&mut cx, &frame);
		cx.update(|cx| {
			frame.update(cx, |frame, cx| frame.set_activity_fixture(bg_snapshot(), Vec::new(), Vec::new(), Vec::new(), cx));
			page.update(cx, |page, cx| {
				page.apply_work(
					LiveWork {
						live: false,
						cause: None,
						steps: Vec::new(),
						approvals: Vec::new(),
						jobs: vec![BackgroundJob {
							id: "job_pdf_1".into(),
							line: "Looking closely at page 29 of CSE29 Problem Sets Study Guide.pdf".into(),
						}],
					},
					false,
					cx,
				);
				cx.notify();
			});
		});
		play_for(&mut cx, window, QUIET);

		// Main turn stays idle so the learner can keep typing/answering while the helper runs.
		assert!(!cx.update(|cx| page.read(cx).busy()), "background job must not mark lesson busy");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_some()).unwrap(), "in-lesson background job row missing at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "teacher-peek")).is_some()).unwrap(), "right-strip background badge/peek missing at {width}");
		let breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(breaches.is_empty(), "background helper layout breaches at {width}:\n{}", breaches.join("\n"));

		if (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "lesson-bg-helper-1500");
			// Open the right-strip Peek sheet and verify it shows cleanly for background-only state.
			press_from_keys(&mut cx, window, ctl("nav", "teacher-peek"));
			play_for(&mut cx, window, QUIET);
			assert!(cx.update_window(window, |_, window, _| window.try_find(reg("teacher-popover")).is_some()).unwrap(), "peek popover did not open for background-only state");
			let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
			let part = rules::within(found, "reg:teacher-popover");
			let peek_breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), rules::hollow_boxes(&part)].concat();
			assert!(peek_breaches.is_empty(), "background-only peek breaches at 1500:\n{}", peek_breaches.join("\n"));
			headless::picture(&mut cx, window, "lesson-bg-helper-peek-1500");
			// Open Activity panel and verify the PDF filename headline shows cleanly.
			click_in_sight(&mut cx, window, ctl("teacher-popover", "activity"));
			play_for(&mut cx, window, QUIET);
			let act_breaches = check_frame_rules(&mut cx, window, class, true);
			assert!(act_breaches.is_empty(), "activity panel with PDF subject breaches at 1500:\n{}", act_breaches.join("\n"));
			headless::picture(&mut cx, window, "lesson-bg-helper-activity-1500");
			click_in_sight(&mut cx, window, ctl("activity", "close"));
			play_for(&mut cx, window, QUIET);
		}

		// Clicking Stop on the inline background helper row clears it cleanly.
		click_in_sight(&mut cx, window, ctl("lesson", "stop-job-job_pdf_1"));
		play_for(&mut cx, window, QUIET);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_none()).unwrap(), "Stop did not clear background helper row at {width}");

		// Idle background-job permission approval (live: false, running: false) must survive `apply_work` and be answerable.
		cx.update(|cx| {
			page.update(cx, |page, cx| {
				page.apply_work(
					LiveWork { live: false, cause: None, steps: Vec::new(), approvals: vec![lesson_fixture::approval_item()], jobs: Vec::new() },
					false,
					cx,
				);
				cx.notify();
			});
		});
		play_for(&mut cx, window, QUIET);
		assert!(cx.update(|cx| page.read(cx).has_approval()), "idle background approval missing");
		assert!(!cx.update(|cx| page.read(cx).busy()), "idle background approval must not mark main turn busy");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:allow")).is_some()).unwrap(), "idle background approval card not rendered at {width}");
		let appr_breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(appr_breaches.is_empty(), "idle background approval breaches at {width}:\n{}", appr_breaches.join("\n"));
		click_in_sight(&mut cx, window, ctl("lesson", "allow"));
		play_for(&mut cx, window, QUIET);
		assert!(!cx.update(|cx| page.read(cx).has_approval()), "Allow did not clear idle background approval");
	}
}
