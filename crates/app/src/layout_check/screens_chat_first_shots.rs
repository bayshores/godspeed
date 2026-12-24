//! Off-screen Dark and Paper layout gate, PNG screenshot exporter, and slowed-clock motion frame
//! verifier for a chat in a space with its side columns, an unsorted chat, in-stream checks, and the right column switcher.
//! Always asserts geometric `check_frame_rules` on every state; when `GS_CHAT_FIRST_SHOTS_DIR` is
//! set, also exports PNGs off-screen via `headless::picture` with zero OS windows or sound.

mod motion;

use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, px, size};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;
use image::{ImageFormat, Rgba, RgbaImage};

use super::lesson_fixture::{CHAT_ID, choice_question, choice_right, file_mark, typed_question};
use super::screens_one_window::{PROB, one_window_snapshot, shows};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, hide_sidebar, open_in, settle};
use crate::derive::lesson_dock::LessonDocument;
use crate::derive::lesson_layout::SheetLabel;
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::records::lesson::{KeptItem, LessonPlan, LessonRecord, PendingQuestion, PlanStep, StepJump};
use crate::records::lesson_items::{AnsweredRecord, RecordItem};

const SHOTS_ENV: &str = "GS_CHAT_FIRST_SHOTS_DIR";
pub(super) const SLIDE_FILE: &str = "f_l1";
pub(super) const SLIDE_NAME: &str = "Lecture 04 Slides.pdf";

const CHAT_STEP_ONE: &str = "A test for a rare disease is right $99\\%$ of the time, and $1\\%$ of people have the disease. **Bayes' rule** turns $P(+ \\mid D)$ into $P(D \\mid +)$ [[f_0123456789ab/p. 12/Lecture 04 Slides.pdf]].\n\n$$\nP(D \\mid +) = \\frac{P(+ \\mid D)\\,P(D)}{P(+ \\mid D)\\,P(D) + P(+ \\mid \\neg D)\\,P(\\neg D)}\n$$\n\nCounting out of 10,000 people makes the base rate clear: 99 sick people and 99 healthy people test positive, so $P(D \\mid +) \\approx 50\\%$.";

const CHAT_STEP_TWO: &str = "When the false-positive rate rises to $10\\%$, healthy positives outnumber sick positives roughly ten to one [[f_0123456789ab/p. 12/Lecture 04 Slides.pdf]].";

fn shots_dir() -> Option<PathBuf> {
	std::env::var_os(SHOTS_ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub(super) fn export_shot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
	let Some(dir) = shots_dir() else { return };
	std::fs::create_dir_all(&dir).unwrap();
	let pic = headless::picture(cx, window, name);
	pic.image.save(dir.join(format!("{name}.png"))).unwrap();
}

pub(super) fn assert_clean(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, label: &str) {
	let mut breaches = check_frame_rules(cx, window, Width::of(px(width)));
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

pub(super) fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(id).map(|el| el.bounds())).unwrap()
}

pub(super) fn region_bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Option<Bounds<Pixels>> {
	let target = format!("reg:{name}");
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, &target)))
			.map(|el| el.bounds())
	})
	.unwrap()
}

pub(super) fn has_ancestor(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId, ancestor: &str) -> bool {
	let want = ElementId::Name(ancestor.to_owned().into());
	cx.update_window(window, |_, window, _| window.try_find(control).is_some_and(|el| el.path().contains(&want))).unwrap()
}

pub(super) fn advance_and_render(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	if ms > 0 {
		cx.background_executor.advance_clock(Duration::from_millis(ms));
	}
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

fn five_step_plan(at_topic_end: bool) -> LessonPlan {
	let titles = ["Base rates and priors", "False positives", "Bayes' rule", "Updating twice", "Medical screening"];
	let done = if at_topic_end { 2 } else { 1 };
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("step_{i}")),
			title: SharedString::from(title),
			jump: (i < done).then(|| StepJump { to: SharedString::from("q_prev"), right: Some((2, 2)) }),
			visited: i < done,
		})
		.collect();
	LessonPlan { steps, done, current: Some(done), links: vec![(0, 1), (1, 2), (2, 3), (2, 4), (3, 4)] }
}

fn kept_takeaways() -> Vec<KeptItem> {
	vec![
		KeptItem {
			tool_call_id: "q_k1".into(),
			node_id: "t_bayes".into(),
			text: "Low base rates make false positives dominate even when a test is 99% accurate.".into(),
			phrase: Some("Base rate dominates".into()),
			analogy: Some(("A smoke alarm fits the false positives: most alarms are burnt toast.".into(), "It stops at the numbers: $99\\%$ is a rate, not a loudness.".into())),
			source: Some("[[f_0123456789ab/p. 12/Lecture 04 Slides.pdf]]".into()),
		},
		KeptItem {
			tool_call_id: "q_k2".into(),
			node_id: "t_cond".into(),
			text: "Conditioning shrinks the sample space to $B$: $P(A \\mid B) = \\frac{P(B \\mid A)\\,P(A)}{P(B \\mid A)\\,P(A) + P(B \\mid \\neg A)\\,P(\\neg A)}$.".into(),
			phrase: Some("Shrink the sample space".into()),
			analogy: None,
			source: None,
		},
	]
}

pub(super) fn space_chat_record(pending: Option<PendingQuestion>, extra_answered: Option<AnsweredRecord>) -> LessonRecord {
	let at_topic_end = pending.is_none() && extra_answered.is_none();
	let mut items = vec![
		RecordItem::Learner("Walk me through Bayes' rule with the rare disease test.".into(), Vec::new()),
		RecordItem::Teacher(CHAT_STEP_ONE.into()),
		RecordItem::Teacher(CHAT_STEP_TWO.into()),
	];
	if let Some(ans) = extra_answered {
		items.push(RecordItem::Answered(ans));
	}
	if at_topic_end {
		items.push(RecordItem::UpNext("Bayes' rule".into()));
	}
	LessonRecord {
		id: CHAT_ID.into(),
		title: "Bayes' rule with a medical test".into(),
		space_id: Some(PROB.into()),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: pending.is_some(),
		plan: five_step_plan(at_topic_end),
		items,
		kept: kept_takeaways(),
		pending,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::from([(0, SheetLabel::step(1, "Base rates and priors".into())), (1, SheetLabel::step(2, "False positives".into()))]),
	}
}

fn fill_rect(img: &mut RgbaImage, (x0, y0, x1, y1): (u32, u32, u32, u32), color: Rgba<u8>) {
	for y in y0.min(img.height())..y1.min(img.height()) {
		for x in x0.min(img.width())..x1.min(img.width()) {
			img.put_pixel(x, y, color);
		}
	}
}

/// Generates a distinct warm-paper slide bitmap per page number so Slides 1, 11, 12, and 13
/// each show their own unmistakable visual structure in the right-column File preview.
fn slide_preview_png(page_num: usize) -> Arc<[u8]> {
	let paper = Rgba([244, 240, 232, 255]);
	let ink = Rgba([40, 38, 34, 255]);
	let muted = Rgba([130, 126, 116, 255]);
	let accent = Rgba([120, 168, 138, 255]);
	let wash = Rgba([226, 234, 224, 255]);
	let mut img = RgbaImage::from_pixel(426, 300, paper);

	match page_num {
		1 => {
			// Slide 1: Course cover band + title block + 3 outline rows.
			fill_rect(&mut img, (0, 0, 426, 56), accent);
			fill_rect(&mut img, (32, 86, 290, 108), ink);
			fill_rect(&mut img, (32, 120, 210, 132), muted);
			for row in 0..3 {
				let y = 166 + row * 34;
				fill_rect(&mut img, (36, y + 4, 46, y + 14), accent);
				fill_rect(&mut img, (58, y + 4, 330 - row * 28, y + 14), muted);
			}
		}
		11 => {
			// Slide 11: Two-branch probability tree schematic.
			fill_rect(&mut img, (28, 24, 230, 38), ink);
			fill_rect(&mut img, (32, 136, 98, 170), wash);
			fill_rect(&mut img, (150, 74, 244, 110), wash);
			fill_rect(&mut img, (150, 198, 244, 234), wash);
			fill_rect(&mut img, (292, 62, 392, 92), accent);
			fill_rect(&mut img, (292, 112, 392, 142), wash);
			fill_rect(&mut img, (292, 186, 392, 216), wash);
			fill_rect(&mut img, (292, 236, 392, 266), wash);
			for step in 0..52 {
				let x = 98 + step;
				let y_up = 152 - (step * 58) / 52;
				let y_dn = 154 + (step * 62) / 52;
				fill_rect(&mut img, (x, y_up, x + 2, y_up + 2), ink);
				fill_rect(&mut img, (x, y_dn, x + 2, y_dn + 2), ink);
			}
			fill_rect(&mut img, (244, 90, 292, 92), ink);
			fill_rect(&mut img, (244, 216, 292, 218), ink);
		}
		12 => {
			// Slide 12: Highlighted Bayes' rule formula card + 2x2 population table.
			fill_rect(&mut img, (28, 22, 250, 38), ink);
			fill_rect(&mut img, (28, 56, 398, 128), wash);
			fill_rect(&mut img, (28, 56, 36, 128), accent);
			fill_rect(&mut img, (56, 80, 164, 90), ink);
			fill_rect(&mut img, (182, 74, 366, 84), ink);
			fill_rect(&mut img, (176, 90, 372, 93), ink);
			fill_rect(&mut img, (192, 100, 356, 110), muted);
			// 2x2 base-rate grid (99 sick+, 99 healthy+).
			fill_rect(&mut img, (28, 152, 206, 206), accent);
			fill_rect(&mut img, (218, 152, 398, 206), wash);
			fill_rect(&mut img, (28, 216, 206, 270), wash);
			fill_rect(&mut img, (218, 216, 398, 270), wash);
			fill_rect(&mut img, (52, 174, 158, 186), ink);
			fill_rect(&mut img, (242, 174, 344, 186), ink);
			fill_rect(&mut img, (52, 238, 134, 248), muted);
			fill_rect(&mut img, (242, 238, 364, 248), muted);
		}
		_ => {
			// Slide 13+: Posterior updating stepped bar chart.
			fill_rect(&mut img, (28, 24, 240, 38), ink);
			fill_rect(&mut img, (48, 254, 384, 258), ink);
			fill_rect(&mut img, (48, 70, 52, 258), ink);
			for (idx, h) in [48u32, 102, 154, 172].into_iter().enumerate() {
				let x = 82 + (idx as u32) * 74;
				let fill = if idx == 2 { accent } else { muted };
				fill_rect(&mut img, (x, 254 - h, x + 46, 254), fill);
			}
		}
	}

	let mut out = Vec::new();
	img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
	Arc::from(out)
}

pub(super) fn seed_slide_doc_and_preview(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, page_num: usize) {
	let mut pages = HashMap::new();
	for p in [1usize, page_num.saturating_sub(1).max(1), page_num, (page_num + 1).min(31)] {
		pages.insert((SharedString::from(SLIDE_FILE), p), slide_preview_png(p));
	}
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |p, cx| {
			p.panels.documents = vec![LessonDocument {
				id: SLIDE_FILE.into(),
				name: SLIDE_NAME.into(),
				path: None,
				pdf: true,
				aspects: Some([1.42; 31].into()),
				version: None,
			}];
			cx.notify();
		});
		let files = frame.read(cx).files().clone();
		files.update(cx, |f, cx| {
			f.set_preview_fixture(
				PROB.into(),
				SLIDE_FILE.into(),
				FilePreviewData::Pdf { name: SLIDE_NAME.into(), page_count: 31, aspect: 1.42 },
				page_num,
				pages,
				cx,
			);
		});
	});
}

pub(super) fn open_space_chat(width: f32, height: f32, now: i64, pending: Option<PendingQuestion>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| one_window_snapshot(now, 4, true, false), Place::SavedLesson(CHAT_ID.into()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(space_chat_record(pending, None), false, cx);
		});
	});
	seed_slide_doc_and_preview(&mut cx, &frame, 12);
	settle(&mut cx, window);
	(cx, window, frame)
}

#[test]
fn space_chat_plan_file_and_checks() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);

	// 01: the sidebar and the right column around the chat (Up next + Plan 2/5 + Kept + Slide 12 chip).
	assert!(shows(&mut cx, window, ctl("sidebar", "new-chat")), "the sidebar's New chat key missing");
	assert!(shows(&mut cx, window, reg("ow-right:switcher")), "right mode switcher missing");
	assert!(shows(&mut cx, window, reg("ow-right:plan")), "right Plan card missing");
	assert!(shows(&mut cx, window, reg("ow-right:kept")), "right Kept card missing");
	assert!(shows(&mut cx, window, reg("ow-right:kept-1-drawn")), "a kept sentence's math is not drawn");
	assert!(shows(&mut cx, window, ElementId::Name("txt:ow-right:kept-0-fits".into())), "what a kept sentence's analogy fits is missing");
	assert!(shows(&mut cx, window, reg("ow-right:kept-0-stops-drawn")), "where a kept sentence's analogy stops is missing");
	assert!(shows(&mut cx, window, ElementId::Name("txt:ow-right:kept-source-0".into())), "a kept sentence's source is missing");
	assert!(shows(&mut cx, window, reg("lesson:up-next-3")), "in-stream Up next card missing");
	assert!(!shows(&mut cx, window, ctl("lesson", "next")), "a topic's end has no key to press");
	assert!(!shows(&mut cx, window, ctl("head", "document")), "wide Space chat should omit top-bar Document word");
	assert!(!shows(&mut cx, window, ctl("lesson", "end-plan")), "Plan header must not show direct End plan key");
	assert!(shows(&mut cx, window, ctl("lesson", "writing")), "foot writing box missing");
	assert!(!shows(&mut cx, window, ctl("lesson", "send")), "an empty foot box shows Send");
	assert_clean(&mut cx, window, 1440., "01-space-chat-plan-dark");
	export_shot(&mut cx, window, "01-space-chat-plan-1440-dark");

	// 02: File open beside the chat (warm-paper PDF + close key + citation hover tether).
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(PROB.into(), SLIDE_FILE.into(), 12, true, cx)));
	seed_slide_doc_and_preview(&mut cx, &frame, 12);
	settle(&mut cx, window);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(cx.entity_id(), Some(&file_mark(SLIDE_FILE, "p. 12", SLIDE_NAME)), cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("ow-file:view")), "right File view missing");
	assert!(shows(&mut cx, window, ctl("ow-right", "file-close")), "right File close key missing");
	assert!(shows(&mut cx, window, reg("ow-file:page-head-12")), "tethered page 12 header missing");
	assert_clean(&mut cx, window, 1440., "02-space-chat-file-dark");
	export_shot(&mut cx, window, "02-space-chat-file-1440-dark");
	cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(cx.entity_id(), None, cx)));
	click_and_settle(&mut cx, window, ctl("ow-right", "file-close"));

	// 03: Active choice check in chat (choice picked + How sure? 1..5 + bright Answer).
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(space_chat_record(Some(choice_question()), None), false, cx)));
	settle(&mut cx, window);
	let right_idx = choice_right();
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	cx.update(|cx| lesson.update(cx, |p, cx| p.rate(4, cx)));
	// Wrapping the check footer grows the card, which then triggers the follow scroll and edge fade.
	settle(&mut cx, window);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("lesson:check-card")), "in-stream choice check card missing");
	assert!(shows(&mut cx, window, ctl("lesson", "answer")), "check Answer key missing");
	assert!(shows(&mut cx, window, ctl("lesson", "skip")), "check Skip key missing");
	assert!(!shows(&mut cx, window, ctl("lesson", "stuck")), "How sure? must replace Stuck? once a choice is picked");
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "answer"), "card-tile"), "Answer should be bright once a choice is picked");
	assert_clean(&mut cx, window, 1440., "03-space-chat-check-choice-dark");
	export_shot(&mut cx, window, "03-space-chat-check-choice-1440-dark");

	// Verify End plan (via ⋮ -> confirm dialog) silently clears the running study plan and shows inline Resume plan card.
	click_and_settle(&mut cx, window, ctl("head", "more"));
	assert!(shows(&mut cx, window, ctl("menu", "lesson-end-plan")), "End plan missing in Lesson More menu");
	click_and_settle(&mut cx, window, ctl("menu", "lesson-end-plan"));
	assert!(shows(&mut cx, window, reg("dialog:lesson-end-plan")), "End plan confirm dialog missing");
	click_and_settle(&mut cx, window, ctl("lesson-end-plan", "confirm"));
	assert!(!cx.update(|cx| lesson.read(cx).plan_running), "End plan must stop plan_running");
	assert!(shows(&mut cx, window, ctl("lesson", "resume-plan")), "inline Study plan ended card must show Resume plan");
	assert_clean(&mut cx, window, 1440., "after-end-plan");

	// With the plan ended the right column holds the space's deadlines alone, with no switcher.
	assert!(!shows(&mut cx, window, reg("ow-right:switcher")), "a lone Deadlines tab still has a switcher");
	assert!(shows(&mut cx, window, ctl("progress", "featured-deadline")), "the next deadline is missing beside the space's chat");
	assert_clean(&mut cx, window, 1440., "space-chat-deadlines");
	let picture = headless::picture(&mut cx, window, "corners-space-chat-deadlines-1440");
	let card = cx.update_window(window, |_, window, _| window.find(reg("progress:deadlines-card")).bounds()).unwrap();
	super::rounded_corners::assert_corners_clean(&picture, card, "the space chat's Deadlines card");

	// 04: Short 1440x720 window with written check card + "Your answer" visible.
	let (mut cx, window, _) = open_space_chat(1440., 720., now, Some(typed_question()));
	let input_b = bounds_of(&mut cx, window, ctl("lesson", "check-input")).expect("written check-input missing");
	assert!(f32::from(input_b.bottom()) <= 720., "written check-input bottom {} exceeds 720 px window", f32::from(input_b.bottom()));
	assert_clean(&mut cx, window, 1440., "04-space-chat-check-written-1440x720");
	export_shot(&mut cx, window, "04-space-chat-check-written-1440x720-dark");
}

/// A chat in no space reads alone at a wide window, with no side columns, and its foot offers
/// Move to a space in place of the writing box.
#[test]
fn an_unsorted_chat_reads_alone_with_its_move_foot() {
	let now = clock::now_ms();
	for width in [720., 1440.] {
		unsorted_chat_at(now, width);
	}
}

fn unsorted_chat_at(now: i64, width: f32) {
	let (mut cx, window, frame) = open_in(
		size(px(width), px(900.)),
		|_| {
			let mut snap = one_window_snapshot(now, 4, true, false);
			if let Read::Ready(lessons) = &mut snap.lessons {
				lessons.insert(
					0,
					LessonSummary {
						id: "chat_loose".into(),
						title: "Logarithms".into(),
						space_id: None,
						updated_at: gs_base::time::iso(now - 30 * 60_000).into(),
						folder: None,
					},
				);
			}
			snap
		},
		Place::SavedLesson("chat_loose".into()),
	);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let log_record = LessonRecord {
		id: "chat_loose".into(),
		title: "Logarithms".into(),
		space_id: None,
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: false,
		must_answer_first: false,
		plan: LessonPlan::default(),
		items: vec![
			RecordItem::Learner("Why does log(a * b) equal log(a) + log(b)?".into(), Vec::new()),
			RecordItem::Teacher(
				"A logarithm asks for an exponent: if $b^x = m$ and $b^y = n$, then multiplying gives $m \\cdot n = b^{x+y}$.\n\n$$\n\\log_b(m \\cdot n) = \\log_b(m) + \\log_b(n)\n$$\n\nMultiplying numbers adds their exponents, so logarithms turn multiplication into addition.".into(),
			),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	};
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(log_record, false, cx)));
	settle(&mut cx, window);
	assert!(!cx.update_window(window, |_, window, cx| frame.read(cx).has_right_column(window, cx)).unwrap(), "an unsorted chat has a right column");
	assert!(shows(&mut cx, window, ctl("lesson", "move-to-space")), "an unsorted chat's foot has no Move to a space");
	assert!(!shows(&mut cx, window, ctl("lesson", "send")), "an unsorted chat's foot has a writing box");
	assert_clean(&mut cx, window, width, "06-unsorted-chat-dark");
	export_shot(&mut cx, window, &format!("06-unsorted-chat-{width}-dark"));
	headless::save_picture(&mut cx, window, &format!("after-update-unsorted-chat-{width}"));
}

#[test]
fn responsive_breakpoints_and_narrow_chat() {
	let now = clock::now_ms();
	for (w, shot, has_right) in [
		(1280., "08-responsive-1280-dark", true),
		(1100., "09-responsive-1100-dark", true),
		(860., "10-responsive-860-dark", false),
	] {
		let (mut cx, window, _) = open_space_chat(w, 900., now, None);
		hide_sidebar(&mut cx, window);
		assert_eq!(shows(&mut cx, window, reg("ow-right:plan")), has_right, "unexpected right column state at {w}");
		assert_clean(&mut cx, window, w, shot);
		export_shot(&mut cx, window, shot);
	}

	let (mut cx, window, _) = open_space_chat(640., 900., now, None);
	assert!(shows(&mut cx, window, reg("lesson:turn")), "narrow 640 pinned foot composer missing");
	assert!(shows(&mut cx, window, ctl("head", "title")), "narrow 640 top-bar chat crumb missing");
	assert_clean(&mut cx, window, 640., "11-narrow-640-chat-dark");
	export_shot(&mut cx, window, "11-narrow-640-chat-dark");
}

#[test]
fn plan_end_ux_states_pass_layout_gate_and_export_shots() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	// Keep Kept empty so the branching Plan map fits visibly below Plan at 1440x900.
	cx.update(|cx| {
		let mut rec = space_chat_record(None, None);
		rec.kept.clear();
		lesson.update(cx, |p, cx| p.apply_record(rec, false, cx));
	});
	settle(&mut cx, window);
	settle(&mut cx, window);

	// 1. Clean Plan header without End plan + inline map visible.
	assert!(!shows(&mut cx, window, ctl("lesson", "end-plan")), "Plan header must not carry End plan");
	assert!(shows(&mut cx, window, reg("ow-right:plan-map")), "inline Plan map should show below Plan");
	assert_clean(&mut cx, window, 1440., "plan-end-01-clean-header");
	export_shot(&mut cx, window, "plan-end-01-clean-header-1440");

	// 2. ⋮ menu open showing End plan.
	click_and_settle(&mut cx, window, ctl("head", "more"));
	assert!(shows(&mut cx, window, ctl("menu", "lesson-end-plan")), "End plan missing from Lesson More menu");
	let (found, viewport) = cx.update_window(window, |_, window, _| (super::rules::Found::all(&window.elements()), window.viewport_size())).unwrap();
	let menu_breaches = super::overlay_breaches(found, viewport, "reg:menu:lesson-more");
	assert!(menu_breaches.is_empty(), "plan-end-02-more-menu:\n{}", menu_breaches.join("\n"));
	export_shot(&mut cx, window, "plan-end-02-more-menu-1440");

	// 3. Confirmation dialog ("End this study plan?").
	click_and_settle(&mut cx, window, ctl("menu", "lesson-end-plan"));
	assert!(shows(&mut cx, window, reg("dialog:lesson-end-plan")), "End plan confirmation dialog missing");
	super::check_dialog_rules(&mut cx, window, "reg:dialog:lesson-end-plan");
	export_shot(&mut cx, window, "plan-end-03-confirm-dialog-1440");

	// 4. Confirm -> inline "Study plan ended" card + floating Undo notice.
	click_and_settle(&mut cx, window, ctl("lesson-end-plan", "confirm"));
	assert!(shows(&mut cx, window, ctl("lesson", "resume-plan")), "inline Study plan ended card missing Resume plan");
	assert!(shows(&mut cx, window, reg("notices")), "floating Undo notice missing");
	let (found, viewport) = cx.update_window(window, |_, window, _| (super::rules::Found::all(&window.elements()), window.viewport_size())).unwrap();
	let notice_breaches = super::overlay_breaches(found, viewport, "reg:notices");
	assert!(notice_breaches.is_empty(), "plan-end-04-card-and-undo notice:\n{}", notice_breaches.join("\n"));
	export_shot(&mut cx, window, "plan-end-04-card-and-undo-1440");

	// 5. Free-chat message arrives, then Resume plan -> restores Plan + inline map + settles card + Plan resumed aside.
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.push_block(crate::pages::lesson::Block::Plate("Quick question in free chat: how does sensitivity differ from precision?".into(), Vec::new()), cx);
			cx.notify();
		});
	});
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("lesson", "resume-plan"));
	settle(&mut cx, window);
	assert!(cx.update(|cx| lesson.read(cx).plan_running), "Resume plan must restore plan_running");
	assert!(shows(&mut cx, window, reg("ow-right:plan")), "right Plan card must restore on Resume");
	assert!(shows(&mut cx, window, reg("ow-right:plan-map")), "inline Plan map must restore on Resume");
	assert!(!shows(&mut cx, window, ctl("lesson", "resume-plan")), "settled Study plan ended card must drop Resume plan");
	assert_clean(&mut cx, window, 1440., "plan-end-06-resumed");
	export_shot(&mut cx, window, "plan-end-06-resumed-1440");

	// 6. Narrow 720x800 inline "Study plan ended" card.
	let (mut cx_n, win_n, _) = open_space_chat(720., 800., now, None);
	click_and_settle(&mut cx_n, win_n, ctl("head", "more"));
	click_and_settle(&mut cx_n, win_n, ctl("menu", "lesson-end-plan"));
	click_and_settle(&mut cx_n, win_n, ctl("lesson-end-plan", "confirm"));
	assert!(shows(&mut cx_n, win_n, ctl("lesson", "resume-plan")), "narrow inline Study plan ended card missing");
	let (found, viewport) = cx_n.update_window(win_n, |_, window, _| (super::rules::Found::all(&window.elements()), window.viewport_size())).unwrap();
	let narrow_notice = super::overlay_breaches(found, viewport, "reg:notices");
	assert!(narrow_notice.is_empty(), "plan-end-05-narrow-720 notice:\n{}", narrow_notice.join("\n"));
	// Let the 6 s floating Undo notice auto-dismiss before running full-page check_frame_rules,
	// and capture the narrow inline card shot cleanly.
	cx_n.background_executor.advance_clock(Duration::from_secs(7));
	settle(&mut cx_n, win_n);
	assert_clean(&mut cx_n, win_n, 720., "plan-end-05-narrow-720");
	export_shot(&mut cx_n, win_n, "plan-end-05-narrow-720");
}
