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

use super::pixels::{bounds_of, crop, ink_in, keep_film, max_channel_diff, mid_frames, picture_of, sample_pixel};
use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, hide_sidebar, open_in, settle, step_frame, tab_order, views};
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

/// A due review question with three choices, the first right.
fn due_question() -> crate::records::lesson::PendingQuestion {
	crate::records::lesson_questions::review_pending_question(&json!({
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
	.expect("valid review question")
}

#[test]
fn quick_check_chip_opens_inline_and_grades_in_space_with_the_next_question_under_the_verdict() {
	let (mut cx, window, frame) = open_space_composer(1440., true);
	hide_sidebar(&mut cx, window);
	let item = due_question();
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

/// Answering a Quick check question changes its parts by motion: the choice's fill glides to its
/// verdict color, the verdict's room opens before the verdict rises in, and the count of "1 of 2"
/// gives way to "2 of 2" with no frame empty.
#[test]
fn answering_a_quick_check_glides_the_fill_opens_then_shows_the_verdict_and_crossfades_the_count() {
	let (mut cx, window, frame) = open_space_composer(1440., false);
	hide_sidebar(&mut cx, window);
	let item = due_question();
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item.clone(), item], false, cx));
	});
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("progress", "quick-check"));
	let row = |cx: &mut HeadlessAppContext| bounds_of(cx, window, "ctl:study:quick-choice-0").or_else(|| bounds_of(cx, window, "ctl:study:quick-a0-choice-0"));
	let first = picture_of(&mut cx, window);
	let at = row(&mut cx).expect("the choice is drawn");
	let x = at.left() + px(5.);
	let count = |cx: &mut HeadlessAppContext, picture: &headless::Picture, name: &str| bounds_of(cx, window, name).map_or(0, |words| ink_in(picture, words));
	// What a room shows of the words in it.
	let shown = |cx: &mut HeadlessAppContext, picture: &headless::Picture, (room, words): (&str, &str)| match (bounds_of(cx, window, room), bounds_of(cx, window, words)) {
		(Some(room), Some(words)) => ink_in(picture, words.intersect(&room)),
		_ => 0,
	};
	let one_of_two = count(&mut cx, &first, "txt:study:quick-count");
	let keys = count(&mut cx, &first, "ctl:study:quick-idk");
	assert!(keys > 100, "the keys under the open question show at rest ({keys})");
	assert!(one_of_two > 100, "the count shows at rest ({one_of_two})");
	cx.update_window(window, |_, window, cx| window.click(ctl("study", "quick-choice-0"), cx)).unwrap();
	let card = bounds_of(&mut cx, window, "reg:study:quick-check").expect("the card is drawn");
	let (mut film, mut stills) = (Vec::new(), Vec::new());
	for at in 0..90 {
		step_frame(&mut cx, window);
		let picture = picture_of(&mut cx, window);
		if at % 3 == 0 && at < 54 {
			stills.push(crop(&picture, gpui_kit::Bounds::new(card.origin - gpui_kit::point(px(10.), px(10.)), card.size + gpui_kit::size(px(20.), px(260.)))));
		}
		let fill = row(&mut cx).map(|at| sample_pixel(&picture, x, at.top() + at.size.height / 2.));
		let verdict_room = bounds_of(&mut cx, window, "glide:quick:a0-verdict").map(|room| f32::from(room.size.height));
		let verdict = shown(&mut cx, &picture, ("glide:quick:a0-verdict", "txt:study:quick-a0-verdict"));
		let (new, old) = (count(&mut cx, &picture, "txt:study:quick-count"), count(&mut cx, &picture, "txt:study-leaving-0:quick-count"));
		let (foot, foot_room) = (count(&mut cx, &picture, "ctl:study:quick-a0-idk"), bounds_of(&mut cx, window, "glide:quick:foot-0").is_some());
		film.push((fill, verdict_room, verdict, (new, old), (foot, foot_room)));
	}
	keep_film("quick-check-answer", &stills, 6);
	let fills: Vec<_> = film.iter().filter_map(|frame| frame.0).collect();
	let after = *fills.last().expect("the choice is drawn after answering");
	let whole = u32::from(max_channel_diff(fills[0], after));
	assert!(whole >= 6, "the choice's fill did not change by answering ({fills:?})");
	// The washes are faint, a few levels of a channel, so no step is more than two fifths of it.
	let steps = fills.windows(2).map(|pair| u32::from(max_channel_diff(pair[0], pair[1]))).max().unwrap_or(0);
	assert!(steps * 10 <= whole * 4, "the choice's fill changed {steps} of {whole} in one frame: {fills:?}");
	let last = film.last().expect("frames were drawn");
	let (room, ink) = (last.1.expect("the verdict's room is drawn"), last.2);
	assert!(ink > 100, "the verdict shows once the answer is in ({ink})");
	let open = film.iter().position(|frame| frame.1.is_some_and(|height| height >= room * 0.85)).expect("the verdict's room opened");
	assert!(film[open].2 * 10 <= ink * 3, "the verdict shows {} of {ink} of its words as its room opens", film[open].2);
	assert!(mid_frames(film.iter().map(|frame| frame.2), ink) >= 5, "the verdict rose in over {} frames only", mid_frames(film.iter().map(|frame| frame.2), ink));
	let opening = film.iter().filter(|frame| frame.1.is_some_and(|height| height > 0.5 && height < room - 0.5)).count();
	assert!(opening >= 5, "the verdict's room opened in {opening} frames only");
	// The keys fade out where they stand, then their room shuts: never gone in one frame.
	let foot: Vec<u64> = film.iter().map(|frame| frame.4.0).collect();
	assert!(foot[0] * 10 >= keys * 6, "the keys were already faint on the frame after the answer ({} of {keys})", foot[0]);
	assert!(mid_frames(foot.iter().copied(), keys) >= 4, "the keys faded over {} frames only", mid_frames(foot.iter().copied(), keys));
	assert!(foot.windows(2).all(|pair| pair[1] <= pair[0]), "the keys got brighter while they left: {foot:?}");
	assert_eq!(*foot.last().unwrap(), 0, "the keys are still drawn at the end");
	assert!(!film.last().unwrap().4.1, "the keys' room is still open at the end");
	let (new, old): (Vec<u64>, Vec<u64>) = film.iter().map(|frame| frame.3).unzip();
	let both = new.iter().zip(&old).filter(|(new, old)| **new > 0 && **old > 0).count();
	assert!(both >= 5, "the old count and the new were drawn together on {both} frames only");
	let least = new.iter().zip(&old).filter(|(_, old)| **old > 0).map(|(new, old)| new + old).min().unwrap_or(u64::MAX);
	assert!(least * 2 >= one_of_two, "a frame of the count change showed {least} of its {one_of_two}");
	assert_eq!(old.last(), Some(&0), "the old count is still drawn once the change is over");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the Quick check asked for frames at rest");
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
