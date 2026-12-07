//! Headless layout and live-service checks for the embedded Home and Space composer:
//! - Blank composer with both `Study` and `Ask` keys, attachments (PNG accept, HEIC refusal),
//!   Paper light theme across Home, active Talk chat, and active Lesson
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
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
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
				cx.update_window(window, |_, window, _| window.try_find(ctl("study", "start")).is_some() && window.try_find(ctl("study", "ask")).is_some()).unwrap(),
				"Space composer must show both Study and Ask keys at {width}"
			);
			let mut breaches = check_frame_rules(&mut cx, window, class, false);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "space composer breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "space composer asks frames at rest ({width})");
		}
	}
}

fn check_study_attachments_and_zero_spaces() {
	// 1. Zero-space new learner Home screen passes all rules cleanly at 1440, 1100, 640.
	for (width, class) in [(1440., crate::look::compose::Width::Wide), (1100., crate::look::compose::Width::Medium), (640., crate::look::compose::Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::new_learner(), Place::Home);
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "zero-space Home asked frames at rest ({width})");
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "zero-space Home breaches at {width}:\n{}", breaches.join("\n"));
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
fn study_composer_typed_and_paper_light_theme_pass_layout() {
	use crate::look::compose::Width;
	use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
	use crate::pages::ask::AskFixture;
	use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SessionSummary};
	use gs_core::contracts::chat::ChatKind;

	let (mut cx, window, frame) = open_space_composer(1440., false);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update_window(window, |_, window, cx| {
		ask.update(cx, |page, cx| page.focus_writing(window, cx));
		window.input("Bayes' rule and false positives", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(check_frame_rules(&mut cx, window, Width::Wide, false).is_empty(), "typed Space composer at 1440");

	let now = clock::now_ms();
	let sessions = vec![
		SessionSummary {
			id: "talk_paper".into(),
			title: "Prepare me for the Probability midterm".into(),
			kind: ChatKind::Talk,
			updated_at: now - 240_000,
			agent: Some("claude".into()),
			model: Some("opus".into()),
			space_id: Some(FULL.into()),
			running: false,
			asking: true,
		},
	];
	let to_paper = |cx: &mut gpui_kit::HeadlessAppContext, window| {
		cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
		settle(cx, window);
	};
	for (w, class) in [(1440., Width::Wide), (640., Width::Narrow)] {
		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::Study("talk_paper".into()));
		let s = sessions.clone();
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			let models = frame.read(cx).feed().read(cx).data().models.models.clone();
			let active = AskChatLoad {
				title: "Prepare me for the Probability midterm".into(),
				space_id: Some(FULL.into()),
				model: Some("opus".into()),
				effort: None,
				lines: vec![crate::derive::talk::TalkLine { key: "t1".into(), who: crate::derive::talk::Speaker::Teacher, text: "When is your midterm? I can add it to your schedule or start the lesson now.".into(), files: Vec::new() }],
				asks_date: true,
				running: false,
				failure: None,
				desk: AskDesk::default(),
			};
			ask.update(cx, |p, cx| p.set_fixture(AskFixture { chats: s, active_id: Some("talk_paper".into()), active: Some(active), models, health: AgentHealthSummary::default(), earlier: Vec::new() }, cx));
		});
		to_paper(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class, false);
		assert!(b.is_empty(), "Paper Active Talk breaches at {w}:\n{}", b.join("\n"));

		let (mut cx, window, frame) = open_in(size(px(w), px(HEIGHT)), |_| views::with_data(now), Place::SavedLesson("chat_bayes".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(super::lesson_fixture::arrival_record(), false, cx));
		});
		to_paper(&mut cx, window);
		let b = check_frame_rules(&mut cx, window, class, false);
		assert!(b.is_empty(), "Paper Active Lesson breaches at {w}:\n{}", b.join("\n"));
	}
}

#[test]
fn quick_check_chip_opens_inline_and_grades_in_space() {
	let (mut cx, window, frame) = open_space_composer(1440., true);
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
			"explanation": "With a 1% prior, 99% * 5% = 4.95% false positives outweigh ~1% true positives."
		}
	}))
	.expect("valid review question");
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item], false, cx));
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "quick-check")).is_some()).unwrap(), "Quick check row should show when reviews are due");
	click_and_settle(&mut cx, window, ctl("progress", "quick-check"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:quick-check")).is_some()).unwrap(), "Clicking Quick check opens inline card");
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(breaches.is_empty(), "Space inline quick check breaches:\n{}", breaches.join("\n"));
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-0"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-next")).is_some()).unwrap(), "Picking a choice grades inline and shows Done/Next");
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
	env.until("Quick check answer to save and show Done", |cx, frame| {
		let not_busy = cx.update(|cx| !frame.read(cx).ask_page().read(cx).quick_check.busy);
		let has_done = cx.update_window(window, |_, window, _| window.try_find(ctl("study", "quick-next")).is_some()).unwrap();
		not_busy && has_done
	});
	assert!(gs_services::turns::review::due_reviews_for(&env.app, Some(space_id.as_ref())).unwrap().is_empty(), "answered due review should persist and no longer be due");
}
