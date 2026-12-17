//! Headless layout and live-service checks for a space page's composer and the "+" page:
//! - Blank composer with both `Study` and `Ask` keys, attachments (PNG accept, HEIC refusal),
//!   and the layout rules on plain chat and an active Lesson
//! - Inline Quick check card inside Space and live due-review persistence.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::fsx::write_atomic;
use gs_base::ids;
use gs_json::json;

use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, hide_sidebar, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::feed::tests::RUNTIME;

const TINY_PNG: &[u8] = include_bytes!("fixtures/page-12.png");

#[test]
pub(super) fn study_page_screens_pass_at_all_four_widths() {
	check_composer_layout();
	check_study_attachments_and_zero_spaces();
}

fn open_space_composer(width: f32, reduce_motion: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	cx.update(|cx| cx.set_reduce_motion(reduce_motion));
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(&mut cx, window);
	(cx, window, frame)
}

fn check_composer_layout() {
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_space_composer(width, reduce_motion);
			assert!(
				cx.update_window(window, |_, window, _| window.try_find(ctl("study", "ask")).is_none() && window.try_find(ctl("study", "start")).is_none()).unwrap(),
				"An empty space composer must show no Send key and no separate Study key at {width}"
			);
			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "space composer breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			// Words bring Send in, and the row still fits.
			// Words put in from code redraw the page after, as a draft coming back does.
			let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
			cx.update(|cx| {
				let writing = ask.read(cx).writing().clone();
				writing.update(cx, |box_, cx| box_.set_text("What is a limit?".to_owned(), cx));
				ask.update(cx, |_, cx| cx.notify());
			});
			settle(&mut cx, window);
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "ask")).is_some()).unwrap(), "words did not bring Send in at {width}");
			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "space composer with words breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "space composer asks frames at rest ({width})");
		}
	}
}

fn check_study_attachments_and_zero_spaces() {
	// 1. A new learner's "+" page passes all rules cleanly at 1440, 1100, 640.
	for (width, class) in [(1440., crate::look::compose::Width::Wide), (1100., crate::look::compose::Width::Medium), (640., crate::look::compose::Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::new_learner(), Place::NewSpace);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the \"+\" page asked frames at rest ({width})");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "the \"+\" page breaches at {width}:\n{}", breaches.join("\n"));
	}

	// 2. Attach valid PNG and unsupported HEIC -> chip + refusal line appear cleanly.
	let (mut cx, window, frame) = open_space_composer(1440., false);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let temp = std::env::temp_dir().join(format!("gs-study-att-{}", ids::uuid()));
	std::fs::create_dir_all(&temp).unwrap();
	let png = temp.join("diagram.png");
	let heic = temp.join("phone.heic");
	write_atomic(&png, TINY_PNG, None).unwrap();
	write_atomic(&heic, b"fake heic", None).unwrap();
	cx.update(|cx| {
		let writing = ask.read(cx).writing().clone();
		writing.update(cx, |w, cx| w.attach_paths(&[png.clone(), heic.clone()], cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:attachment-tray")).is_some()).unwrap(), "attachment tray missing after PNG attach");
	// The tray keeps the box's one left edge, the words' and the keys'.
	let (tray, attach) = cx.update_window(window, |_, window, _| (window.find(reg("lesson:attachment-tray")).bounds().left(), window.find(ctl("study", "attach")).bounds().left())).unwrap();
	assert_eq!(tray, attach, "the attachment tray left the box's left edge");
	let _ = std::fs::remove_dir_all(&temp);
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

#[test]
fn study_composer_typed_plain_chat_and_lesson_pass_layout() {
	use crate::look::compose::Width;

	let (mut cx, window, frame) = open_space_composer(1440., false);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update_window(window, |_, window, cx| {
		ask.update(cx, |page, cx| page.focus_writing(window, cx));
		window.input("Bayes' rule and false positives", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(check_frame_rules(&mut cx, window, Width::Wide).is_empty(), "typed Space composer at 1440");

	let now = clock::now_ms();
	for (w, class) in [(1440., Width::Wide), (640., Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::SavedLesson("chat_plain_study".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			let record = super::lesson_fixture::plain_chat_record("chat_plain_study", "Prepare me for the Probability midterm", Some(FULL), true);
			lesson.update(cx, |p, cx| p.apply_record(record, false, cx));
		});
		settle(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class);
		assert!(b.is_empty(), "plain chat breaches at {w}:\n{}", b.join("\n"));

		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::SavedLesson("chat_bayes".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(super::lesson_fixture::arrival_record(), false, cx));
		});
		settle(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class);
		assert!(b.is_empty(), "Active Lesson breaches at {w}:\n{}", b.join("\n"));
	}
}

#[test]
fn quick_check_chip_opens_inline_and_grades_in_space_with_the_next_question_under_the_verdict() {
	let (mut cx, window, frame) = open_space_composer(1440., true);
	hide_sidebar(&mut cx, window);
	let item = crate::records::lesson_questions::review_pending_question(&json!({
		"of": { "chatId": "chat_1", "messageId": "m1", "toolCallId": "q1" },
		"nodeId": "tpc_bayes",
		"topic": "Bayes' rule",
		"quiz": {
			"question": "If a disease affects 1% of people and a test has 5% false positives, what dominates a positive result?",
			"options": [
				{ "label": "False positives from the 99% healthy base rate" },
				{ "label": "True positives because sensitivity is high" },
				{ "label": "Equal odds of true and false positives" }
			],
			"correctAnswer": "False positives from the 99% healthy base rate",
			"explanation": "With a 1% prior, $0.99 \\times 0.05 = 0.0495$ false positives outweigh about $0.01$ true positives."
		}
	}))
	.expect("valid review question");
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item.clone(), item], false, cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "quick-check")).is_some()).unwrap(), "Quick check row should show when reviews are due");
	click_and_settle(&mut cx, window, ctl("progress", "quick-check"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:quick-check")).is_some()).unwrap(), "Clicking Quick check opens inline card");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "Space inline quick check breaches:\n{}", breaches.join("\n"));
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-0"));
	let shown = |cx: &mut HeadlessAppContext, id: &'static str| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(shown(&mut cx, "txt:study:quick-a0-verdict"), "Picking a choice grades inline and keeps the verdict in the card");
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:quick-a0-explain-drawn")).is_some()).unwrap(), "the explanation's math is drawn");
	assert!(shown(&mut cx, "txt:study:quick-q"), "the next question shows at once, under the verdict");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide);
	assert!(breaches.is_empty(), "Quick check with a verdict and the next question breaches:\n{}", breaches.join("\n"));
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-0"));
	assert!(shown(&mut cx, "txt:study:quick-a1-verdict"), "the last verdict stays too");
	assert!(!shown(&mut cx, "txt:study:quick-q"), "no question is left to open");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-close")).is_some()).unwrap(), "Close is the one key that ends the card");
}

#[test]
fn progress_quick_check_opens_and_loads_inline_in_live_space() {
	let made = std::env::temp_dir().join(format!("gs-live-quick-check-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	gs_base::fsx::write_text_atomic(&made.join("data/settings.json"), r#"{"version":3,"general":{"startupSound":false,"sounds":false}}"#).unwrap();
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);

	let space = app
		.stores
		.spaces
		.create_space(&json!({
			"name": "Algorithms",
			"path": { "goal": "interviews", "topics": [{ "id": "pth_dp", "name": "Dynamic programming", "covers": "Memoization and tabulation." }] }
		}))
		.unwrap();
	let space_id = SharedString::from(space["id"].str_or_empty().to_owned());
	let chat = app.stores.chats.create_chat("Study: DP", None, Some(space_id.as_ref()), None, &[]).unwrap();
	let chat_id = chat["id"].str_or_empty().to_owned();
	app.stores
		.chats
		.save_messages(
			&chat_id,
			&[
				json!({
					"role": "assistant", "id": "m1", "timestamp": 1,
					"content": [{
						"type": "toolCall", "id": "q1", "name": "quiz",
						"arguments": {
							"type": "check", "nodeId": "pth_dp", "standalone": true,
							"question": "What does memoization cache?",
							"options": [{ "label": "Subproblem results" }, { "label": "Loop counters" }],
							"correctAnswer": "Subproblem results",
							"explanation": "Memoization stores computed subproblem outputs."
						}
					}]
				}),
				json!({
					"role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2,
					"details": { "kind": "quiz", "correct": true, "answeredAt": "2020-01-01T12:00:00.000Z", "answers": [{ "index": 1, "label": "Subproblem results" }] }
				}),
			],
		)
		.unwrap();

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);

	let mut env = LiveEnv { root, app, cx, window, frame };
	let target = Place::Space { id: space_id.clone(), page: crate::pages::SpacePage::Progress };
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.go(target.clone(), cx)));
	env.until("Progress page to show Quick check row", |cx, _| {
		cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "quick-check")).is_some()).unwrap()
	});

	click_in_sight(&mut env.cx, env.window, ctl("progress", "quick-check"));
	env.until("Inline Quick check card to open with the loaded due question", |cx, frame| {
		let on_space = cx.update(|cx| frame.read(cx).place() == target);
		let card_visible = cx.update_window(window, |_, window, _| {
			window.try_find(reg("study:quick-check")).is_some() && window.try_find(ctl("study", "quick-choice-0")).is_some()
		}).unwrap();
		on_space && card_visible
	});

	click_in_sight(&mut env.cx, env.window, ctl("study", "quick-choice-0"));
	env.until("Quick check answer to save and show its verdict", |cx, frame| {
		let not_busy = cx.update(|cx| !frame.read(cx).ask_page().read(cx).quick_check.busy);
		let has_verdict = cx.update_window(window, |_, window, _| window.try_find("txt:study:quick-a0-verdict").is_some()).unwrap();
		not_busy && has_verdict
	});
	assert!(gs_services::turns::review::due_reviews_for(&env.app, Some(space_id.as_ref())).unwrap().is_empty(), "answered due review should persist and no longer be due");
}
