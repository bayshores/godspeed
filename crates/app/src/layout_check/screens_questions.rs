//! Headless Mac layout and interaction checks for all question kinds (multi-select choices,
//! keyboard walking, `write_code` GPUI editor without Vim switch, From earlier review card,
//! `⌘T` thinking toggle, draft persistence, and writing-box attachments).

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, EntityInputHandler as _, HeadlessAppContext, SharedString, point, px, size};
use gs_base::{clock, ids};
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;

use super::lesson_fixture::{CHAT_ID, arrival_record, choice_question};
use super::reach::press_counted;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, heard, open_in, settle, tab_order, tab_to, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::files_in::tests::answer_picker;
use crate::kit::{ctl, popup, reg, teacher_sheet};
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{Answer, Block, Waits, Work};
use crate::records::lesson::PendingQuestion;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_questions::{build_pending_question, review_pending_question};
use crate::view_state::ViewStateStore;
use crate::writing::WritingBox;

const SHOT_DIR_ENV: &str = "GS_QUESTIONS_SHOTS";

pub(super) fn multi_choice_question() -> PendingQuestion {
	build_pending_question(
		"call_multi_1",
		None,
		"quiz",
		&json!({
			"type": "check",
			"question": "Which statements hold for a rare condition ($P(D) = 0.01$)?",
			"details": "Consider false positives out of 10,000 people, with $P(+ \\mid D) = 0.99$.",
			"multiSelect": true,
			"options": [
				{ "label": "Most positive tests can still be false positives", "value": "fp" },
				{ "label": "$P(D \\mid +)$ depends on the base rate $P(D)$", "value": "base" },
				{ "label": "$P(D \\mid +)$ always equals $P(+ \\mid D)$", "value": "flip" }
			],
			"correctAnswer": ["fp", "base"],
			"explanation": "Bayes' rule weights sensitivity by the prior base rate."
		}),
	)
}

pub(super) fn code_question() -> PendingQuestion {
	build_pending_question(
		"call_code_1",
		None,
		"write_code",
		&json!({
			"question": "Write a C++ function `bayes_posterior` that returns $P(D \\mid +)$ given sensitivity, false-positive rate, and base rate.",
			"details": "Return a double between 0.0 and 1.0.",
			"language": "C++",
			"starter": "double bayes_posterior(double sens, double fpr, double prior) {\n    // your code here\n}\n"
		}),
	)
}

fn review_question() -> PendingQuestion {
	let raw = json!({
		"of": { "chatId": "chat_earlier", "toolCallId": "q_prev" },
		"nodeId": "base_rates",
		"topic": "Base rates",
		"quiz": {
			"question": "Why does a $99\\%$ accurate test still yield many false positives at $1\\%$ prevalence?",
			"options": [
				{ "label": "Healthy people vastly outnumber sick people", "value": "outnumber" },
				{ "label": "Sensitivity drops below $50\\%$", "value": "drops" },
				{ "label": "False negatives cancel out false positives", "value": "cancel" }
			],
			"correctAnswer": "outnumber",
			"explanation": "Even a $1\\%$ false-positive rate on $9{,}900$ healthy people creates $99$ false positives."
		},
		"kept": {
			"text": "Rare events stay rare unless the test is much sharper than the base rate.",
			"phrase": "base rate",
			"source": "[[f_0123456789ab/p. 12/Week 6 slides.pdf]]"
		}
	});
	review_pending_question(&raw).expect("valid review question")
}

fn open_lesson_with_question(width: f32, question: PendingQuestion, store: Option<ViewStateStore>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let place = Place::SavedLesson(CHAT_ID.into());
	let (mut cx, window, frame) = if let Some(store) = store {
		let mut cx = headless::context();
		let data = views::with_data(clock::now_ms());
		let (window, frame) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::fixed_with_state(data, store, window, cx);
				frame.open_at(place.clone(), cx);
				frame
			})
		});
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		(cx, window, frame)
	} else {
		open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place)
	};
	let mut rec = arrival_record();
	rec.items = vec![
		RecordItem::Teacher(SharedString::from("A test for a **rare condition** is right $99\\%$ of the time, and $1\\%$ of people have the condition. Out of $10{,}000$ people, $99$ sick people test positive, while $99$ **healthy people** also test positive.")),
		RecordItem::Teacher(SharedString::from("**Bayes' rule** combines the test's accuracy with the **base rate**:\n\n$$\nP(D \\mid +) = \\frac{P(+ \\mid D)\\,P(D)}{P(+ \\mid D)\\,P(D) + P(+ \\mid \\neg D)\\,P(\\neg D)}\n$$")),
	];
	rec.pending = Some(question);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.apply_record(rec, false, cx));
	});
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The choices picked in the question the lesson waits on.
fn picked(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Vec<usize> {
	cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(asking) => asking.picked_all.clone(),
		_ => Vec::new(),
	})
}

fn maybe_save_shot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, filename: &str) {
	let Ok(dir) = std::env::var(SHOT_DIR_ENV) else { return };
	let picture = headless::picture(cx, window, filename);
	let dest = PathBuf::from(dir).join(format!("{filename}.png"));
	picture.image.save(&dest).unwrap();
}

fn assert_clean_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, class: crate::look::compose::Width, label: &str, check_tab: bool) {
	let mut breaches = check_frame_rules(cx, window, class);
	if check_tab {
		breaches.extend(tab_order::check_reach(cx, window, frame));
	}
	cx.background_executor.advance_clock(Duration::from_secs(4));
	cx.run_until_parked();
	settle(cx, window);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label} ({class:?}):\n{}", breaches.join("\n"));
}

#[test]
fn words_typed_beside_a_pick_are_sent_with_it() {
	let question = build_pending_question(
		"call_ask_1",
		None,
		"ask_user_question",
		&json!({ "question": "When do you study?", "options": [{ "label": "Mornings", "value": "am" }, { "label": "Evenings", "value": "pm" }] }),
	);
	let (mut cx, _window, frame) = open_lesson_with_question(WIDTHS[0].0, question, None);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| {
			page.pick(0, cx);
			page.set_written_text("only on weekdays".into());
			page.submit_answer(cx);
			assert!(matches!(&page.waits, Waits::Asking(asking) if matches!(asking.sent, Some((Answer::Picked(0), _)))), "the pick is sent");
			assert_eq!(page.written_text(cx), "", "the typed words left with the pick");
		});
	});
}

#[test]
pub(super) fn question_screens_pass_layout_at_the_four_widths() {
	// 1. Multi-choice question layout across all 4 widths + screenshot at 1500.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_lesson_with_question(width, multi_choice_question(), None);
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| {
				page.pick(0, cx);
				page.pick(1, cx);
				page.rate(4, cx);
			});
		});
		settle(&mut cx, window);
		if (width - 1500.).abs() < 1. {
			maybe_save_shot(&mut cx, window, "questions-multichoice-review-1500");
		}
		assert_clean_frame(&mut cx, window, &frame, class, "questions-multichoice", true);
	}

	// 2. Code question layout across all 4 widths (GPUI Editor, no Vim switch) + screenshot at 1500.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_lesson_with_question(width, code_question(), None);
		let lang_id = ElementId::Name("txt:lesson:code-language".into());
		let has_lang = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&lang_id))).unwrap();
		let has_vim = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().iter().any(|id| format!("{id:?}").to_ascii_lowercase().contains("vim")))).unwrap();
		assert!(has_lang, "C++ language badge should render");
		assert!(!has_vim, "code editor must not render a Vim mode switch");
		if (width - 1500.).abs() < 1. {
			maybe_save_shot(&mut cx, window, "questions-code-1500");
		}
		// Editor holds its own internal Tab indentation, so check geometric rules & rest frames.
		assert_clean_frame(&mut cx, window, &frame, class, "questions-code", false);
	}

	// 3. Attachment tray + From earlier answered card across all 4 widths + screenshot at 1500.
	let temp_dir = std::env::temp_dir().join(format!("gs-q-attach-{}", ids::uuid()));
	std::fs::create_dir_all(&temp_dir).unwrap();
	let png_path = temp_dir.join("bayes-tree.png");
	let pdf_path = temp_dir.join("week6-notes.pdf");
	gs_base::fsx::write_atomic(&png_path, include_bytes!("fixtures/page-12.png"), None).unwrap();
	gs_base::fsx::write_atomic(&pdf_path, b"%PDF-1.4\n%%EOF\n", None).unwrap();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_lesson_with_question(width, review_question(), None);
		// Pick the right answer on the review question, submit it so FromEarlierRow renders, and attach files.
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| {
				let Waits::Asking(asking) = &page.waits else { panic!("the review question is not on screen") };
				let (key, right) = (asking.question.tool_call_id.clone(), asking.question.right_indices().first().copied().unwrap_or(0));
				page.pick(right, cx);
				page.rate(5, cx);
				page.submit_answer(cx);
				page.toggle_review_why(key, cx);
				page.writing.update(cx, |box_, cx| box_.attach_paths(&[png_path.clone(), pdf_path.clone()], cx));
			});
		});
		settle(&mut cx, window);
		if (width - 1500.).abs() < 1. {
			maybe_save_shot(&mut cx, window, "questions-attachments-1500");
		}
		assert_clean_frame(&mut cx, window, &frame, class, "questions-attachments-review", true);
	}
	let _ = std::fs::remove_dir_all(&temp_dir);
}

/// Whether the element named `id` is drawn.
fn is_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &str) -> bool {
	let target = reg(id);
	cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&target))).unwrap()
}

/// The question the lesson waits on, by its id.
fn asked(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Option<String> {
	cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(asking) => Some(asking.question.tool_call_id.to_string()),
		_ => None,
	})
}

/// How many answered questions from earlier are in the reading column.
fn answered_from_earlier(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> usize {
	cx.update(|cx| frame.read(cx).lesson().read(cx).blocks.iter().filter(|block| matches!(block, Block::FromEarlier { .. })).count())
}

/// Gives the lesson its record as read again: with the answer to `review_question` in it when
/// `answered`, and with `pending` waiting.
fn read_again(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, answered: bool, pending: Option<PendingQuestion>, running: bool) {
	let mut record = arrival_record();
	record.items = vec![RecordItem::Teacher("A test is right $99\\%$ of the time.".into())];
	if answered {
		let details = json!({
			"of": { "chatId": "chat_earlier", "messageId": "m1", "toolCallId": "q_prev" },
			"topic": "Base rates",
			"quiz": { "question": "Why so many false positives?", "details": "The test is right $99\\%$ of the time.", "explanation": "Healthy people vastly outnumber sick people." },
			"answer": { "kind": "quiz", "correct": true, "confidence": 80 }
		});
		record.items.push(RecordItem::FromEarlier { id: "rv_1".into(), details });
	}
	record.pending = pending;
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.apply_record(record, running, cx));
	});
	settle(cx, window);
}

fn answer_review_on_screen(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| {
			page.pick(0, cx);
			page.rate(4, cx);
			page.submit_answer(cx);
		});
	});
	settle(cx, window);
}

/// The answered card stays in the chat once its answer is in the record, drawn once, with the
/// teacher's question under it, and is there when the chat is opened again.
#[test]
fn an_answered_question_from_earlier_stays_in_the_chat() {
	const FILED: &str = "lesson:from-earlier-1";
	const WHY: &str = "txt:lesson:review-explanation-1";
	let (mut cx, window, frame) = open_lesson_with_question(1500., review_question(), None);
	answer_review_on_screen(&mut cx, window, &frame);
	assert!(is_drawn(&mut cx, window, "lesson:review-card"), "the answered card did not show");

	for _ in 0..2 {
		read_again(&mut cx, window, &frame, true, Some(choice_question()), false);
		assert_eq!(asked(&mut cx, &frame).as_deref(), Some("q_choice"), "the teacher's question did not show");
		assert_eq!(answered_from_earlier(&mut cx, &frame), 1);
		assert!(is_drawn(&mut cx, window, FILED), "the answered card left the chat");
		assert!(is_drawn(&mut cx, window, "lesson:question-details-1-drawn"), "the answered card lost its question's details");
		assert!(!is_drawn(&mut cx, window, "lesson:review-card"), "the answered card is drawn twice");
	}
	assert_clean_frame(&mut cx, window, &frame, WIDTHS[2].1, "questions-from-earlier-filed", false);

	let explains = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(WHY.into())).is_some()).unwrap();
	assert!(!explains(&mut cx));
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "review-why-1"), cx)).unwrap();
	settle(&mut cx, window);
	assert!(explains(&mut cx), "Why? does not open on the card in the chat");

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	read_again(&mut cx, window, &frame, true, Some(choice_question()), false);
	assert!(is_drawn(&mut cx, window, FILED), "the answered card is gone when the chat is opened again");
	assert_eq!(asked(&mut cx, &frame).as_deref(), Some("q_choice"));
}

/// An open question from earlier keeps its picks when the teacher asks something, and Skip on it
/// works while the teacher does.
#[test]
fn an_open_question_from_earlier_keeps_its_picks_and_its_skip_while_the_teacher_works() {
	let (mut cx, window, frame) = open_lesson_with_question(1500., review_question(), None);
	let review = asked(&mut cx, &frame);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| {
			page.pick(1, cx);
			let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None, jobs: Vec::new() };
			page.set_fixture_work(Some(work), Vec::new(), cx);
		});
	});
	read_again(&mut cx, window, &frame, false, Some(choice_question()), true);
	assert_eq!(asked(&mut cx, &frame), review, "the teacher's question took the card's place");
	assert_eq!(picked(&mut cx, &frame), [1], "the pick was lost");

	press_counted(&mut cx, window, &ctl("lesson", "review-skip"), 2);
	assert_eq!(asked(&mut cx, &frame), review, "a double-click's second press skipped the question that came after");
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "review-skip"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(asked(&mut cx, &frame), None, "Skip did nothing while the teacher works");
	read_again(&mut cx, window, &frame, false, Some(choice_question()), true);
	assert_eq!(asked(&mut cx, &frame).as_deref(), Some("q_choice"), "the teacher's question did not show after Skip");
}

/// An answer given while a reply is written is drawn once: under the reply's words until they are
/// saved, then in the chat.
#[test]
fn an_answer_from_earlier_given_during_a_reply_is_drawn_once() {
	let (mut cx, window, frame) = open_lesson_with_question(1500., review_question(), None);
	cx.update(|cx| frame.read(cx).lesson().clone().update(cx, |page, cx| page.push_fixture_text("Bayes' rule weighs both.", cx)));
	answer_review_on_screen(&mut cx, window, &frame);
	let review = asked(&mut cx, &frame);
	for (running, filed) in [(true, 0), (true, 0), (false, 1)] {
		read_again(&mut cx, window, &frame, true, None, running);
		assert_eq!(answered_from_earlier(&mut cx, &frame), filed);
		assert_eq!(asked(&mut cx, &frame), review.clone().filter(|_| running), "the card is drawn twice or not at all");
	}
}

/// Under the teacher's sheet the lesson behind takes no keys: "1" picks no choice, also when the
/// sheet opened by itself while the page had the keys.
#[test]
fn a_choice_key_picks_nothing_under_the_teachers_sheet() {
	let (mut cx, window, frame) = open_lesson_with_question(1500., multi_choice_question(), None);
	cx.update_window(window, |_, window, cx| {
		frame.update(cx, |frame, cx| frame.take_keys(window, cx));
		popup::open(teacher_sheet::SHEET, window, cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| popup::is_open(teacher_sheet::SHEET, cx)), "the teacher's sheet did not open");
	cx.update_window(window, |_, window, cx| window.press("1", cx)).unwrap();
	settle(&mut cx, window);
	let picked = picked(&mut cx, &frame);
	assert!(picked.is_empty(), "\"1\" picked {picked:?} in the lesson behind the teacher's sheet");
}

/// "1" picks no choice in the lesson behind the Space color and Sync files dialogs.
#[test]
fn a_choice_key_picks_nothing_behind_the_color_and_sync_dialogs() {
	for dialog in ["Space color", "Sync files"] {
		let (mut cx, window, frame) = open_lesson_with_question(1500., multi_choice_question(), None);
		cx.update_window(window, |_, window, cx| {
			frame.update(cx, |frame, cx| {
				frame.take_keys(window, cx);
				if dialog == "Sync files" {
					frame.show_sync_dialog(window, cx);
				} else {
					frame.open_space_color("spc_prob".into(), window, cx);
				}
			});
		})
		.unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.press("1", cx)).unwrap();
		settle(&mut cx, window);
		let picked = picked(&mut cx, &frame);
		assert!(picked.is_empty(), "\"1\" picked {picked:?} in the lesson behind {dialog}");
	}
}

#[test]
fn multi_choice_keyboard_walk_and_thinking_toggle_work_in_lesson() {
	let (mut cx, window, frame) = open_lesson_with_question(1500., multi_choice_question(), None);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();

	// Press '1' to pick row 0, Down + Space to also pick row 1, Right to rate 4, Tab to focus writing box.
	cx.update_window(window, |_, window, cx| window.press("1", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.press("down", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.press("space", cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
	settle(&mut cx, window);

	let (picked_all, sure) = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(a) => (a.picked_all.clone(), a.sure),
		_ => (Vec::new(), None),
	});
	assert_eq!(picked_all, vec![0, 1], "multi-select keyboard walk picks both options");
	assert_eq!(sure, Some(4), "Right arrow steps confidence from middle (3) to 4");

	// Press Enter while walked to submit both picks.
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(&mut cx, window);
	let sent = cx.update(|cx| match &frame.read(cx).lesson().read(cx).waits {
		Waits::Asking(a) => a.sent.as_ref().map(|(ans, _)| ans.clone()),
		_ => None,
	});
	assert_eq!(sent, Some(Answer::PickedMany(vec![0, 1])));

	// Toggle thinking visibility with cmd-t.
	assert!(!cx.update(|cx| frame.read(cx).lesson().read(cx).show_thinking));
	cx.update_window(window, |_, window, cx| window.press("cmd-t", cx)).unwrap();
	assert!(cx.update(|cx| frame.read(cx).lesson().read(cx).show_thinking));
}

#[test]
fn space_after_an_arrow_picks_only_the_walked_choice_of_a_pick_all_question() {
	let (mut cx, window, frame) = open_lesson_with_question(1500., multi_choice_question(), None);
	tab_to(&mut cx, window, &ctl("lesson", "choice-0"));
	for key in ["down", "space"] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
	}
	let picked = picked(&mut cx, &frame);
	assert_eq!(picked, [1], "Space did not pick the one choice the arrow walked to");
}

/// What a screen reader reads for an option, picked or not: its letter, its words and the line under
/// them, each once and none left out, also when they are drawn with a formula or are only signs.
#[test]
fn an_option_is_read_with_all_its_words() {
	let asked = json!({
		"type": "check",
		"question": "What fits?",
		"multiSelect": true,
		"options": [
			{ "label": "How **likely** $D$ is", "value": "d", "description": "Given a positive test" },
			{ "label": "+", "value": "plus" },
			{ "label": "C++", "value": "c" }
		],
		"correctAnswer": ["d"],
		"explanation": "It weights the prior."
	});
	let (mut cx, window, _frame) = open_lesson_with_question(1100., build_pending_question("call_read", None, "quiz", &asked), None);
	let choices = [0, 1, 2].map(|at| ctl("lesson", &format!("choice-{at}")));
	let read = choices.clone().map(|choice| heard(&mut cx, window, &choice).expect("the option is read"));
	let (letters, mut words): (Vec<_>, Vec<_>) = read.iter().map(|read| read.split_once(", ").expect("a letter, then the words")).unzip();
	words.sort_unstable();
	assert_eq!((letters, words), (vec!["A", "B", "C"], vec!["+", "C++", "How likely $D$ is, Given a positive test"]));
	for choice in &choices {
		click_and_settle(&mut cx, window, choice.clone());
	}
	assert_eq!(choices.map(|choice| heard(&mut cx, window, &choice).expect("the picked option is read")), read);
}

/// Code that fits a code question's box has nothing below it to scroll to.
#[test]
fn a_code_questions_box_never_scrolls_into_empty_room() {
	let (mut cx, window, frame) = open_lesson_with_question(1100., code_question(), None);
	let editor = cx.update(|cx| frame.read(cx).lesson().read(cx).code_editor().read(cx).state().clone());
	cx.update(|cx| editor.update(cx, |state, cx| state.set_scroll_offset(point(px(0.), px(-500.)), cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| editor.read(cx).scroll_offset().y), px(0.), "the code scrolled away under an empty box");
}

#[test]
fn code_question_persists_edited_draft_and_omits_untouched_starter() {
	let temp_dir = std::env::temp_dir().join(format!("gs-code-draft-{}", ids::uuid()));
	std::fs::create_dir_all(&temp_dir).unwrap();
	let state_path = ViewStateStore::path_in(&temp_dir);

	let (mut cx, window, frame) = open_lesson_with_question(1500., code_question(), Some(ViewStateStore::load(state_path.clone())));
	// Untouched starter must NOT be persisted as a draft.
	let initial_draft = cx.update(|cx| frame.read(cx).lesson_draft(CHAT_ID));
	assert_eq!(initial_draft, None, "untouched starter code is not saved");

	// Edit the code buffer via user text input and verify it saves to view-state.json.
	let edited = "double bayes_posterior(double sens, double fpr, double prior) {\n    return (sens * prior) / (sens * prior + fpr * (1.0 - prior));\n}\n";
	cx.update_window(window, |_, window, cx| {
		let ed = frame.read(cx).lesson().read(cx).code_editor().read(cx).state().clone();
		ed.update(cx, |state, cx| {
			let len = state.value().len();
			state.replace_text_in_range(Some(0..len), edited, window, cx);
		});
	})
	.unwrap();
	cx.run_until_parked();
	settle(&mut cx, window);

	let reloaded_store = ViewStateStore::load(state_path.clone());
	let saved = reloaded_store.state().drafts.get(CHAT_ID).and_then(|d| d.questions.get("call_code_1")).and_then(|q| q.code.clone());
	assert_eq!(saved.as_deref(), Some(edited), "edited code persisted to view-state.json");

	// Reopen the lesson from the reloaded store and verify the edited code is restored.
	let (mut cx2, window2, frame2) = open_lesson_with_question(1500., code_question(), Some(reloaded_store));
	let restored = cx2.update(|cx| frame2.read(cx).lesson().read(cx).code_editor().read(cx).code(cx));
	assert_eq!(restored, edited, "reopened lesson restored edited code from draft");
	drop((cx, window, frame, cx2, window2, frame2));
	let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn attachment_tray_refuses_heic_and_removes_waiting_files() {
	let temp_dir = std::env::temp_dir().join(format!("gs-tray-ui-{}", ids::uuid()));
	std::fs::create_dir_all(&temp_dir).unwrap();
	let pdf_path = temp_dir.join("homework.pdf");
	let heic_path = temp_dir.join("camera.heic");
	gs_base::fsx::write_atomic(&pdf_path, b"%PDF-1.4\n", None).unwrap();
	gs_base::fsx::write_atomic(&heic_path, b"heic", None).unwrap();

	let (mut cx, window, frame) = open_lesson_with_question(1500., review_question(), None);
	cx.update(|cx| {
		let writing = frame.read(cx).lesson().read(cx).writing.clone();
		writing.update(cx, |box_, cx| box_.attach_paths(&[pdf_path.clone(), heic_path.clone()], cx));
	});
	settle(&mut cx, window);

	let (count, err) = cx.update(|cx| {
		let writing = frame.read(cx).lesson().read(cx).writing.clone();
		let tray = writing.read(cx).tray();
		(tray.files().len(), tray.error().cloned())
	});
	assert_eq!(count, 1, "PDF accepted, HEIC rejected");
	assert_eq!(err.as_deref(), Some("Can't use HEIC photos yet. Export as JPG."));

	let has_tray = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&reg("lesson:attachment-tray")))).unwrap();
	assert!(has_tray, "attachment tray is mounted");

	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "remove-file-0"), cx)).unwrap();
	settle(&mut cx, window);
	let remaining = cx.update(|cx| frame.read(cx).lesson().read(cx).writing.read(cx).tray().files().len());
	assert_eq!(remaining, 0, "Remove button clears the waiting file");

	let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn earlier_turn_thinking_toggles_per_row_and_globally_with_cmd_t() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let mut record = super::lesson_fixture::after_choice_record();
	record.items.push(crate::records::lesson_items::RecordItem::Thinking {
		id: "pt_1".into(),
		text: "Compare false-positive rate against prior.".into(),
		files: Vec::new(),
	});
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.apply_record(record, false, cx));
	});
	settle(&mut cx, window);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.set_scrolled_up(false, cx));
	});
	settle(&mut cx, window);

	// Earlier answered turn's thinking starts collapsed; standalone transcript thinking starts open.
	let has_el = |cx: &mut HeadlessAppContext, id: &str| {
		let target = reg(id);
		cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&target))).unwrap()
	};
	assert!(!has_el(&mut cx, "lesson:answered-thinking-3-body"), "answered turn thinking starts collapsed");
	assert!(has_el(&mut cx, "lesson:thinking-4-body"), "standalone thinking row starts open");

	// Per-row click expands the answered turn without disturbing the standalone row.
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answered-thinking-3"), cx)).unwrap();
	settle(&mut cx, window);
	assert!(has_el(&mut cx, "lesson:answered-thinking-3-body"), "clicking row trigger opens earlier thinking");
	assert!(has_el(&mut cx, "lesson:thinking-4-body"), "other row stays open");

	// ⌘T overrides every row together (first press -> true, second press -> false).
	cx.update_window(window, |_, window, cx| window.press("cmd-t", cx)).unwrap();
	settle(&mut cx, window);
	assert!(has_el(&mut cx, "lesson:answered-thinking-3-body"));
	assert!(has_el(&mut cx, "lesson:thinking-4-body"));

	cx.update_window(window, |_, window, cx| window.press("cmd-t", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!has_el(&mut cx, "lesson:answered-thinking-3-body"), "second cmd-t collapses answered thinking");
	assert!(!has_el(&mut cx, "lesson:thinking-4-body"), "second cmd-t collapses standalone thinking");

	// Press cmd-t once (show_thinking == true), switch lessons, and verify show_thinking resets so
	// the first cmd-t in the next lesson opens collapsed rows immediately.
	cx.update_window(window, |_, window, cx| window.press("cmd-t", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).lesson().read(cx).show_thinking));
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.open_chat("chat_other".into(), None, None, Vec::new(), &crate::view_state::ViewState::default(), cx));
	});
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).lesson().read(cx).show_thinking), "switching lessons resets show_thinking");
}

/// The picker leaves the window free, so the learner can be in another chat when it answers.
#[test]
fn a_file_picked_for_one_chat_waits_in_that_chats_box() {
	let temp_dir = std::env::temp_dir().join(format!("gs-pick-chat-{}", ids::uuid()));
	std::fs::create_dir_all(&temp_dir).unwrap();
	let pdf_path = temp_dir.join("homework.pdf");
	gs_base::fsx::write_atomic(&pdf_path, b"%PDF-1.4\n", None).unwrap();
	let (mut cx, window, frame) = open_lesson_with_question(WIDTHS[0].0, multi_choice_question(), None);
	let open_chat = |cx: &mut HeadlessAppContext, id: &'static str| {
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| page.open_chat(id.into(), None, None, Vec::new(), &crate::view_state::ViewState::default(), cx));
		});
		cx.run_until_parked();
		settle(cx, window);
	};
	let attached = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).lesson().read(cx).writing.read(cx).tray().files().iter().map(|f| f.attachment.name.clone()).collect::<Vec<_>>());

	cx.update(|cx| {
		let writing = frame.read(cx).lesson().read(cx).writing.clone();
		writing.update(cx, WritingBox::open_picker);
	});
	open_chat(&mut cx, "chat_other");
	cx.update(|cx| answer_picker("Add pictures or PDFs", Ok(Some(vec![pdf_path.clone()])), cx));
	cx.run_until_parked();
	assert!(attached(&mut cx).is_empty(), "the file landed in the chat on screen");
	open_chat(&mut cx, CHAT_ID);
	assert_eq!(attached(&mut cx), ["homework.pdf"], "the file was lost");
	let _ = std::fs::remove_dir_all(&temp_dir);
}
