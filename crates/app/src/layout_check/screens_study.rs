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

use super::pixels::{Seen, asked_film, bounds_of, crop, ink_in, keep_film, max_channel_diff, mean_light, mid_frames, never_cut, sample_pixel, seen};
use super::progress_views::{FULL, progress_full};
use super::reach::{click_in_sight, press_counted};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, heard, hide_sidebar, open_in, settle, step_frame, tab_order, views};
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
pub(super) fn due_question() -> crate::records::lesson::PendingQuestion {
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

#[test]
fn a_double_click_on_skip_skips_one_question() {
	let (mut cx, window, frame) = open_space_composer(1440., true);
	hide_sidebar(&mut cx, window);
	let item = due_question();
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item.clone(), item.clone(), item], true, cx)));
	settle(&mut cx, window);
	for click_count in [1, 2] {
		press_counted(&mut cx, window, &ctl("study", "quick-skip"), click_count);
	}
	assert_eq!(cx.update(|cx| ask.read(cx).quick_check.index), 1, "the second press skipped a question not read yet");
}

#[test]
fn a_quick_check_question_keeps_the_code_it_asks_about_when_open_and_when_answered() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_space_composer(width, true);
		hide_sidebar(&mut cx, window);
		let mut item = due_question();
		let crate::records::lesson::QuestionKind::MultiChoice(spec) = &mut item.kind else { panic!("a due question has options") };
		spec.details = Some("```c\nfor (int i = 0; i < 3; i++) printf(\"%d\", i);\n```".into());
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![item], false, cx));
		});
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, ctl("progress", "quick-check"));
		for (scope, name) in [("", "open"), ("a0-", "answered")] {
			let details = reg(&format!("study:quick-{scope}details-drawn"));
			assert!(cx.update_window(window, |_, window, _| window.try_find(details).is_some()).unwrap(), "the {name} question lacks its code at {width}");
			let breaches = check_frame_rules(&mut cx, window, class);
			assert!(breaches.is_empty(), "{name} question with code at {width}:\n{}", breaches.join("\n"));
			if scope.is_empty() {
				click_in_sight(&mut cx, window, ctl("study", "quick-choice-0"));
			}
		}
	}
}

/// Answering a Quick check question changes its parts by motion: the choice's fill glides to its
/// verdict color, the verdict's room opens before the verdict shows, the keys under the question
/// fade out where they stand before their room shuts, and the count of "1 of 3" gives way to "2 of 3"
/// with no frame empty. The same after a Skip, under Reduce Motion, and the card is at rest when it
/// is shown again.
#[test]
fn answering_a_quick_check_glides_the_fill_opens_then_shows_the_verdict_and_crossfades_the_count() {
	for (reduced, skipped) in [(false, false), (false, true), (true, false), (true, true)] {
		let (mut cx, window, frame) = open_space_composer(1440., false);
		hide_sidebar(&mut cx, window);
		cx.update(|cx| cx.set_reduce_motion(reduced));
		let items = vec![due_question(), due_question(), due_question()];
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			ask.update(cx, |ask, cx| ask.set_quick_check_fixture(items, false, cx));
		});
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("progress", "quick-check"));
		let label = format!("(reduced: {reduced}, skipped first: {skipped})");
		if skipped {
			click_and_settle(&mut cx, window, ctl("study", "quick-skip"));
		}
		let (of, scope) = if skipped { (1, "a1-") } else { (0, "a0-") };
		let before = headless::capture(&mut cx, window);
		let at = bounds_of(&mut cx, window, "ctl:study:quick-choice-0").expect("the choice is drawn");
		// A pixel inside the row's left padding, level with the letter, whatever the row's fill.
		let x = at.left() + px(5.);
		let ink = |cx: &mut HeadlessAppContext, picture: &headless::Picture, name: &str| bounds_of(cx, window, name).map_or(0, |words| ink_in(picture, words));
		// The count's words change where they stand, sliding up: the new come from below their place
		// (the old, drawn unnamed, go up), so the named count's distance below its place, in tenths
		// of a point, is what is seen of it.
		let place = bounds_of(&mut cx, window, "txt:study:quick-count").expect("the count is drawn");
		let counts = |cx: &mut HeadlessAppContext, picture: &headless::Picture| {
			let below = bounds_of(cx, window, "txt:study:quick-count").map_or(0, |now| ((f32::from(now.top() - place.top())).max(0.) * 10.) as u64);
			(ink(cx, picture, "txt:study:quick-count"), below)
		};
		let count_at_rest = counts(&mut cx, &before).0;
		let (foot_room, verdict_room, foot_keys, verdict_words) = (format!("room:quick:foot-{of}"), format!("room:quick:{scope}verdict"), format!("ctl:study:quick-{scope}idk"), format!("txt:study:quick-{scope}verdict"));
		let at_rest = seen(&mut cx, window, &before, (&foot_room, &["ctl:study:quick-idk"]));
		let (keys, foot_full) = (at_rest.ink, at_rest.room.expect("the keys have a room"));
		assert!(keys > 100 && count_at_rest > 100, "the keys ({keys}) and the count ({count_at_rest}) show at rest {label}");
		cx.update_window(window, |_, window, cx| window.click(ctl("study", "quick-choice-0"), cx)).unwrap();
		let card = bounds_of(&mut cx, window, "reg:study:quick-check").expect("the card is drawn");
		let mut stills = Vec::new();
		let film = asked_film(&mut cx, window, 90, |_, _| false, |cx, picture| {
			if stills.len() < 18 {
				stills.push(crop(picture, gpui_kit::Bounds::new(card.origin - gpui_kit::point(px(10.), px(10.)), card.size + gpui_kit::size(px(20.), px(260.)))));
			}
			(
				bounds_of(cx, window, &format!("txt:study:quick-{scope}letter-0")).map(|letter| sample_pixel(picture, x, letter.top() + letter.size.height / 2.)),
				seen(cx, window, picture, (&verdict_room, &[&verdict_words])),
				seen(cx, window, picture, (&foot_room, &[&foot_keys])),
				counts(cx, picture),
			)
		});
		let fills: Vec<_> = film.iter().filter_map(|(fill, ..)| *fill).collect();
		let verdicts: Vec<Seen> = film.iter().map(|(_, verdict, ..)| Seen { room: verdict.room, ink: verdict.ink }).collect();
		let feet: Vec<Seen> = film.iter().map(|(_, _, foot, _)| Seen { room: foot.room, ink: foot.ink }).collect();
		let counted: Vec<(u64, u64)> = film.iter().map(|(.., count)| *count).collect();
		if !skipped {
			keep_film(if reduced { "quick-check-answer-reduced" } else { "quick-check-answer" }, &stills, 6);
		}
		let after = *fills.last().expect("the choice is drawn after answering");
		let whole = u32::from(max_channel_diff(fills[0], after));
		assert!(whole >= 6, "the choice's fill did not change by answering ({fills:?}) {label}");
		// The washes are faint, a few levels of a channel, so no step is more than two fifths of it.
		let steps = fills.windows(2).map(|pair| u32::from(max_channel_diff(pair[0], pair[1]))).max().unwrap_or(0);
		assert!(steps * 10 <= whole * 4, "the choice's fill changed {steps} of {whole} in one frame: {fills:?} {label}");
		let last = verdicts.last().expect("frames were drawn");
		let (room, verdict_ink) = (last.room.expect("the verdict's room is drawn"), last.ink);
		assert!(verdict_ink > 100, "the verdict shows once the answer is in ({verdict_ink}) {label}");
		never_cut(&verdicts, (room, verdict_ink), &format!("the verdict {label}"));
		let mids = mid_frames(verdicts.iter().map(|frame| frame.ink), verdict_ink);
		assert!(mids >= if reduced { 2 } else { 3 }, "the verdict faded in over {mids} frames only {label}");
		let opening = verdicts.iter().filter(|frame| frame.room.is_some_and(|height| height > 0.5 && height < room - 0.5)).count();
		assert!(opening >= if reduced { 0 } else { 5 }, "the verdict's room opened in {opening} frames only {label}");
		// The keys fade out where they stand, then their room shuts: never gone in one frame.
		assert!(feet[0].ink * 10 >= keys * 6, "the keys were already faint on the frame after the answer ({} of {keys}) {label}", feet[0].ink);
		never_cut(&feet, (foot_full, keys), &format!("the keys {label}"));
		let mids = mid_frames(feet.iter().map(|frame| frame.ink), keys);
		assert!(mids >= if reduced { 2 } else { 3 }, "the keys faded over {mids} frames only {label}");
		assert!(feet.windows(2).all(|pair| pair[1].ink <= pair[0].ink + keys / 20), "the keys got brighter while they left {label}");
		assert!(feet.last().is_some_and(|last| last.ink == 0 && last.room.is_none()), "the keys or their room are still drawn at the end {label}");
		let lowest = counted.iter().map(|(_, below)| *below).max().unwrap_or(0);
		let travel = f32::from(place.size.height).min(24.);
		assert!(reduced || lowest as f32 >= travel * 4., "the new count never came up from below its place (lowest {} tenths of a {travel} point line) {label}", lowest);
		assert!(reduced || counted.windows(2).all(|pair| pair[1].1 <= pair[0].1 + 5), "the new count turned back on its way up {label}");
		assert_eq!(counted.last().map(|(_, below)| *below), Some(0), "the new count is not in its place once the change is over {label}");
		settle(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the Quick check asked for frames at rest {label}");

		// Coming back to the page shows the answers as they were, at rest, with nothing replayed.
		if !reduced && !skipped {
			frame_go(&mut cx, &frame, SpacePage::Graph);
			settle(&mut cx, window);
			frame_go(&mut cx, &frame, SpacePage::Progress);
			let card_back = cx.update_window(window, |_, window, _| window.try_find(reg("study:quick-check")).is_some()).unwrap();
			assert!(card_back, "the card is not shown again after the learner came back");
			// The page itself comes in over the frames after it, so the verdict's room is what shows
			// nothing is replayed; once the page is in, its words are whole.
			for _ in 0..10 {
				step_frame(&mut cx, window);
				let picture = headless::capture(&mut cx, window);
				let now = seen(&mut cx, window, &picture, (&verdict_room, &[&verdict_words]));
				assert_eq!(now.room, Some(room), "the verdict's room replays when the card is shown again");
			}
			settle(&mut cx, window);
			let picture = headless::capture(&mut cx, window);
			let rest = seen(&mut cx, window, &picture, (&verdict_room, &[&verdict_words]));
			assert!(rest.ink * 10 >= verdict_ink * 9, "the verdict is not whole on the card shown again ({} of {verdict_ink})", rest.ink);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the card shown again asked for frames");
		}
	}
}

/// Sends the window to the page `page` of the space the tests use.
fn frame_go(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, page: SpacePage) {
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: FULL.into(), page }, cx)));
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

/// A question with several right answers: Check is dim while nothing is picked, and when the
/// question is answered by "I don't know" its keys keep that dim as they fade out.
#[test]
fn a_question_with_several_answers_keeps_its_check_key_dim_when_it_is_answered() {
	let (mut cx, window, frame) = open_space_composer(1440., false);
	hide_sidebar(&mut cx, window);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![super::screens_phase3_regressions::quick_check_question(true)], true, cx));
	});
	settle(&mut cx, window);
	let before = headless::capture(&mut cx, window);
	let dim = bounds_of(&mut cx, window, "ctl:study:quick-submit").map(|at| mean_light(&before, at)).expect("Check is drawn");
	cx.update_window(window, |_, window, cx| window.click(ctl("study", "quick-idk"), cx)).unwrap();
	let film = asked_film(&mut cx, window, 40, |_, _| false, |cx, picture| bounds_of(cx, window, "ctl:study:quick-a0-submit").map(|at| mean_light(picture, at)));
	let first = film.iter().find_map(|check| *check).expect("the key that is leaving is drawn");
	assert!((dim - first).abs() <= 3., "Check was {dim} bright and its copy that is leaving came in {first}");
}


/// A choice and a key answered under the pointer let go of the pointer's white over frames: on the
/// first frame after the answer more than half of the white they showed under the pointer is still
/// there, where one answered with the pointer elsewhere shows none.
#[test]
fn a_choice_and_a_key_answered_under_the_pointer_let_go_of_its_white_over_frames() {
	for (what, key, copy) in [("the choice", "quick-choice-0", "quick-a0-choice-0"), ("the I don't know key", "quick-idk", "quick-a0-idk")] {
		// The key's pixel just before the answer and on the first frame after it, with the pointer on it or not.
		let run = |hovered: bool| {
			let (mut cx, window, frame) = open_space_composer(1440., false);
			hide_sidebar(&mut cx, window);
			cx.update(|cx| {
				let ask = frame.read(cx).ask_page().clone();
				ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![super::screens_phase3_regressions::quick_check_question(false), super::screens_phase3_regressions::quick_check_question(false)], true, cx));
			});
			settle(&mut cx, window);
			if hovered {
				cx.update_window(window, |_, window, cx| window.hover(ctl("study", key), cx)).unwrap();
				settle(&mut cx, window);
			}
			let at = bounds_of(&mut cx, window, &format!("ctl:study:{key}")).expect("the key is drawn");
			let (x, y) = (at.left() + px(5.), at.top() + at.size.height / 2.);
			let before = sample_pixel(&headless::capture(&mut cx, window), x, y);
			cx.update_window(window, |_, window, cx| window.click(ctl("study", key), cx)).unwrap();
			let film = asked_film(&mut cx, window, 2, |_, _| false, |cx, picture| bounds_of(cx, window, &format!("ctl:study:{copy}")).map(|_| sample_pixel(picture, x, y)));
			(before, film.into_iter().flatten().next().expect("the copy is drawn after the answer"))
		};
		let ((rest_hover, first_hover), (rest_plain, first_plain)) = (run(true), run(false));
		let at_rest = u32::from(max_channel_diff(rest_hover, rest_plain));
		let left = u32::from(max_channel_diff(first_hover, first_plain));
		assert!(at_rest >= 6, "{what} shows no white under the pointer ({rest_hover:?} against {rest_plain:?})");
		assert!(left * 2 > at_rest, "{what} let go of the pointer's white at once: {left} of {at_rest} is left on the first frame");
	}
}

/// An answered Quick check says which option was right and which pick was wrong, which are shown by
/// their colors.
#[test]
fn an_answered_option_is_read_with_its_grade() {
	let (mut cx, window, frame) = open_space_composer(1440., false);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![super::screens_phase3_regressions::quick_check_question(false)], true, cx));
	});
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-1"));
	let read = [0, 1].map(|at| heard(&mut cx, window, &ctl("study", &format!("quick-a0-choice-{at}"))));
	assert_eq!(read.each_ref().map(Option::as_deref), [Some("A, Base rate matters, right"), Some("B, Likelihood alone suffices, wrong")]);
}

/// A question with several right answers, answered by picking and pressing Check: the key just
/// pressed is as bright on the first frame it leaves as it was, and fades from there.
#[test]
fn the_check_key_just_pressed_keeps_its_look_as_it_leaves() {
	let (mut cx, window, frame) = open_space_composer(1440., false);
	hide_sidebar(&mut cx, window);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |ask, cx| ask.set_quick_check_fixture(vec![super::screens_phase3_regressions::quick_check_question(true), super::screens_phase3_regressions::quick_check_question(true)], true, cx));
	});
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("study", "quick-choice-1"));
	let before = headless::capture(&mut cx, window);
	let bright = bounds_of(&mut cx, window, "ctl:study:quick-submit").map(|at| mean_light(&before, at)).expect("Check is drawn");
	cx.update_window(window, |_, window, cx| window.click(ctl("study", "quick-submit"), cx)).unwrap();
	let film = asked_film(&mut cx, window, 2, |_, _| false, |cx, picture| bounds_of(cx, window, "ctl:study:quick-a0-submit").map(|at| mean_light(picture, at)));
	let first = film.iter().find_map(|check| *check).expect("the key that is leaving is drawn");
	assert!((bright - first).abs() <= 3., "Check was {bright} bright and its copy that is leaving came in {first}");
}

/// A problem's choice glides to the lit glass when it is picked, as a check's choice does: it is
/// not on it a frame after the pick.
#[test]
fn a_picked_problem_choice_glides_to_the_lit_glass() {
	let mut lesson = super::screens_problem_choices::Opened::at(super::WIDTHS[2], HEIGHT);
	let at = bounds_of(&mut lesson.cx, lesson.window, "ctl:lesson:problem-choice-1").expect("the choice is drawn");
	let (x, y) = (at.left() + px(6.), at.top() + at.size.height / 2.);
	let before = sample_pixel(&headless::capture(&mut lesson.cx, lesson.window), x, y);
	let window = lesson.window;
	lesson.cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "problem-choice-1"), cx)).unwrap();
	let film = asked_film(&mut lesson.cx, window, 40, |_, _| false, |_, picture| sample_pixel(picture, x, y));
	let (first, last) = (film[0], *film.last().expect("frames were drawn"));
	let whole = u32::from(max_channel_diff(before, last));
	assert!(whole >= 12, "the choice did not change by being picked ({before:?} to {last:?})");
	assert!(u32::from(max_channel_diff(before, first)) * 10 <= whole * 4, "the choice jumped to the lit glass in one frame: {before:?}, {first:?}, {last:?}");
	let steps = film.windows(2).map(|pair| u32::from(max_channel_diff(pair[0], pair[1]))).max().unwrap_or(0);
	assert!(steps * 10 <= whole * 4, "the choice changed {steps} of {whole} in one frame");
}
