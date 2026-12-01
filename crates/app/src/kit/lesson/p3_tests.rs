//! Headless Mac tests for Wave P3 craft:
//! - `pencil.rs` primitives under reduced motion (0 frames at rest)
//! - `.lh-answer-box` focus checkerboard shadow on focus / blur
//! - Open-book choice plates, 58% homework split, waiting desk (`WorkStripes`, `BrailleSpinner`,
//!   `PencilLine`, `.lh-paper`), and collapsible 1-line `AnsweredCard` + superscript citations.
//!
//! When `GS_P3_SHOTS` is set to a directory path, also writes 1500×900 PNG screenshots of all 4
//! lesson states for visual inspection.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Context, Entity, HeadlessAppContext, SharedString, Window, px, size};
use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;
use gs_json::json;

use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::headless;
use crate::kit::pencil::{BrailleSpinner, PencilLine, WorkStripes, print_reveal, stepped_list};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::lesson::{LessonPage, Work};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::lesson::{AnsweredRecord, FigureData, LessonPlan, LessonRecord, PlanStep, RecordItem};
use crate::records::lesson_questions::build_pending_question;
use crate::records::lesson_sheets::OpenProblem;
use crate::records::spaces::Space;

const SHOT_ENV: &str = "GS_P3_SHOTS";
const CHAT_ID: &str = "p3_lesson_chat";
const SPACE_ID: &str = "p3_space";

fn snapshot_with_space(cx: &HeadlessAppContext) -> Snapshot {
	let mut data = Snapshot::waiting(cx.background_executor.now());
	data.spaces = Read::Ready(vec![Space {
		id: SPACE_ID.into(),
		name: "Probability".into(),
		color_index: 2,
		closed: false,
		found: Vec::new(),
		file_count: 0,
	}]);
	data
}

fn sample_plan() -> LessonPlan {
	LessonPlan {
		steps: vec![
			PlanStep { id: "s1".into(), title: "Base rates".into(), jump: None, visited: false },
			PlanStep { id: "s2".into(), title: "False positives".into(), jump: None, visited: false },
			PlanStep { id: "s3".into(), title: "Bayes' rule".into(), jump: None, visited: false },
		],
		done: 1,
		current: Some(1),
		links: vec![(0, 1), (1, 2)],
	}
}

fn sample_question() -> crate::records::lesson::PendingQuestion {
	build_pending_question(
		"q_p3_1",
		None,
		"quiz",
		&json!({
			"type": "check",
			"question": "If $1\\%$ of people have a condition and the test is $99\\%$ accurate, what is $P(D \\mid +)$?",
			"options": [
				{ "label": "About $99\\%$", "value": "99" },
				{ "label": "About $50\\%$", "value": "50" },
				{ "label": "About $9\\%$", "value": "9" },
				{ "label": "About $1\\%$", "value": "1" }
			],
			"correctAnswer": "50"
		}),
	)
}

fn sample_record_with_choice() -> LessonRecord {
	LessonRecord {
		id: CHAT_ID.into(),
		title: "Bayes' rule".into(),
		space_id: Some(SPACE_ID.into()),
		deadline_id: None,
		kind: ChatKind::Study,
		plan: sample_plan(),
		items: vec![
			RecordItem::Teacher(SharedString::from(
				"A test for a **rare condition** is right $99\\%$ of the time, yet only $1\\%$ of people have it [[f_0123456789ab/p. 12/Week 6 slides.pdf]].\n\nOut of $10{,}000$ people, $99$ sick people test positive — and $99$ **healthy people** also test positive [[f_0123456789ab/p. 14/Week 6 slides.pdf]].\n\n```python\ndef posterior(sens, fpr, prior):\n    return (sens * prior) / (sens * prior + fpr * (1 - prior))\n```",
			)),
			RecordItem::Answered(AnsweredRecord {
				tool_call_id: "q_prev_1".into(),
				question: "Out of 10,000 people with 1% prevalence, how many have the condition?".into(),
				is_choice: true,
				options: vec!["10".into(), "100".into(), "1,000".into()],
				given_text: Some("100".into()),
				dont_know: false,
				verdict: Some(Verdict::Right),
				right_text: Some("100".into()),
				thinking: Some("1% of 10,000 is 100 people.".into()),
			}),
		],
		sheet_labels: std::collections::HashMap::from([(0, SharedString::from("1"))]),
		pending: Some(sample_question()),
		stop: None,
		unstarted: false,
		has_teacher_words: true,
		posed_problem: true,
		open_problem: false,
	}
}

fn open_lesson_window(cx: &mut HeadlessAppContext, reduce_motion: bool) -> (AnyWindowHandle, Entity<Frame>, Entity<LessonPage>) {
	cx.update(|cx| cx.set_reduce_motion(reduce_motion));
	let data = snapshot_with_space(cx);
	let (window, frame) = headless::open(cx, size(px(1500.), px(900.)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::fixed(data, window, cx);
			frame.open_at(Place::SavedLesson(CHAT_ID.into()), cx);
			frame
		})
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	(window, frame, page)
}

fn advance(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	for _ in 0..ms.div_ceil(50) {
		cx.background_executor.advance_clock(Duration::from_millis(50));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
}

fn maybe_save(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
	let Ok(dir) = std::env::var(SHOT_ENV) else { return };
	let _ = std::fs::create_dir_all(&dir);
	let pic = headless::picture(cx, window, name);
	pic.image.save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
}

#[test]
fn pencil_primitives_render_and_ask_zero_frames_under_reduced_motion() {
	struct Probe {
		moment: Moment,
	}
	impl Render for Probe {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let ink = cx.look().tokens.text.one;
			let items = stepped_list(Some(self.moment), vec![gpui_kit::div().child("Step 1").into_any_element(), gpui_kit::div().child("Step 2").into_any_element()], window, cx);
			let printed = print_reveal("probe-print", Some(self.moment), 0, gpui_kit::div().child("Right").into_any_element(), window, cx);
			v_flex()
				.p(px(16.))
				.gap(px(8.))
				.child(WorkStripes::new("probe-stripes"))
				.child(BrailleSpinner::new("probe-braille", ink))
				.child(PencilLine::full("probe-pencil-full"))
				.child(PencilLine::mark("probe-pencil-mark"))
				.child(printed)
				.children(items)
		}
	}
	let mut cx = headless::context();
	cx.update(|cx| cx.set_reduce_motion(true));
	let (window, _) = headless::open(&mut cx, size(px(500.), px(260.)), |_, cx| cx.new(|cx| Probe { moment: Moment::now(cx) }));
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		window.render_frame(cx);
		window.simulate_next_frame(cx);
		window.refresh();
		window.draw(cx).clear(cx);
		let asked = window.simulate_next_frame(cx);
		assert_eq!(asked, 0, "all pencil.rs primitives must ask 0 frames under reduced motion");
	})
	.unwrap();
}

#[test]
fn answer_box_focus_shadow_choice_plates_and_visual_shots() {
	let mut cx = headless::context();
	let (window, _frame, page) = open_lesson_window(&mut cx, false);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(sample_record_with_choice(), false, cx);
			page.pick(1, cx);
			page.rate(4, cx);
		});
	});
	advance(&mut cx, window, 500);

	// Superscript citations render as clickable inline elements.
	let cite_count = cx.update_window(window, |_, window, _| window.find_all(("source-mark", 1_usize)).len()).unwrap();
	assert!(cite_count >= 1, "superscript citation [1] must render as an inline source-mark element");

	// Before focus: checkerboard shadow is tucked under the answer box.
	let has_shadow = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find("lesson:answer-shadow").is_some()).unwrap();
	assert!(!has_shadow(&mut cx), "answer box shadow must be hidden while blurred");

	// Focus the writing input: shadow slides out (+4px, +4px) in 110ms.
	cx.update_window(window, |_, window, cx| {
		let input = page.read(cx).writing.read(cx).input().clone();
		input.update(cx, |input, cx| input.focus(window, cx));
		window.render_frame(cx);
	})
	.unwrap();
	advance(&mut cx, window, 200);
	assert!(has_shadow(&mut cx), "focused answer box must display checkerboard shadow");
	maybe_save(&mut cx, window, "p3-1-open-book-choices-answer-box");

	// Expand the answered card to verify collapsible toggle + solid verdict chip + superscript citations.
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "answered-toggle-1"), cx)).unwrap();
	advance(&mut cx, window, 400);
	maybe_save(&mut cx, window, "p3-4-answered-card-citations");

	// Switch to 58% open homework split.
	let problem = OpenProblem {
		tool_call_id: "p_hw_p3".into(),
		number: Some("3".into()),
		statement: "A particle moves along the $x$-axis with velocity $v(t) = 3t^2 - 12t + 9$.\n\n(a) Find when the particle changes direction.\n\n(b) Compute total distance from $t = 0$ to $t = 4$.".into(),
		part: Some("b".into()),
		piece: None,
		choices: None,
		sent_after_open: false,
	};
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_waits(crate::pages::lesson::Waits::Nothing(None), cx);
			page.set_fixture_open_problem(Some(problem), cx);
		});
	});
	advance(&mut cx, window, 500);
	maybe_save(&mut cx, window, "p3-2-homework-58-split");

	// Switch to waiting desk with WorkStripes, BrailleSpinner, PencilLine::mark, and .lh-paper slip.
	let img = image::RgbaImage::from_pixel(120, 64, image::Rgba([245, 245, 242, 255]));
	let mut png = Vec::new();
	img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.set_fixture_open_problem(None, cx);
			let work = Work {
				cause: TurnCause::Answer,
				number: Some(2),
				opened: Moment::now(cx),
				writing: None,
				approvals: Vec::new(),
				reading: Some(FigureData {
					file: "Week 6 slides.pdf".into(),
					page_label: "Page 12".into(),
					caption: "False-positive tree diagram".into(),
					bytes: Arc::from(png),
				}),
			};
			page.set_fixture_work(Some(work), vec!["Read Week 6 slides.pdf, p. 12".into(), "Checking your calculation".into()], cx);
		});
	});
	advance(&mut cx, window, 400);
	cx.update(|cx| {
		let scroll = page.read(cx).column.clone();
		scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y));
	});
	advance(&mut cx, window, 150);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:desk-paper")).is_some()).unwrap(), "desk paper slip must render");
	maybe_save(&mut cx, window, "p3-3-waiting-desk-streaming");

	// Stream reply text so PencilLine::full and blinking streaming block cursor appear in view.
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.push_fixture_text("Let's trace the **$10{,}000$ people** step by step [[f_0123456789ab/p. 12/Week 6 slides.pdf]]:", cx);
		});
	});
	advance(&mut cx, window, 250);
	cx.update(|cx| {
		let scroll = page.read(cx).column.clone();
		scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y));
	});
	advance(&mut cx, window, 150);
	maybe_save(&mut cx, window, "p3-5-streaming-reply");
}
