//! Off-screen Dark and Paper layout gate, PNG screenshot exporter, and slowed-clock motion frame
//! verifier for 3-column Spaces, Home, in-stream checks, and the right column switcher.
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

use super::lesson_fixture::{CHAT_ID, choice_question, choice_right, typed_question};
use super::screens_one_window::{PROB, one_window_snapshot, shows};
use super::{check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle};
use crate::derive::lesson_dock::LessonDocument;
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::Place;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::records::lesson::{KeptItem, LessonPlan, LessonRecord, LessonStop, PendingQuestion, PlanStep, StepJump, StopKind};
use crate::records::lesson_items::{AnsweredRecord, RecordItem};

const SHOTS_ENV: &str = "GS_CHAT_FIRST_SHOTS_DIR";
pub(super) const SLIDE_FILE: &str = "f_l1";
const SLIDE_NAME: &str = "Lecture 04 Slides.pdf";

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

fn set_theme(cx: &mut HeadlessAppContext, window: AnyWindowHandle, paper: bool) {
	cx.update(|cx| {
		crate::look::apply_appearance(&AppearanceSpec { background: paper.then(|| PAPER_HEX.into()), ..Default::default() }, cx);
	});
	cx.update_window(window, |_, window, cx| {
		window.refresh();
		window.render_frame(cx);
	})
	.unwrap();
	settle(cx, window);
}

pub(super) fn assert_clean(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32, activity: bool, label: &str) {
	let mut breaches = check_frame_rules(cx, window, Width::of(px(width)), activity);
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

fn five_step_plan(at_checkpoint: bool) -> LessonPlan {
	let titles = ["Base rates and priors", "False positives", "Bayes' rule", "Updating twice", "Medical screening"];
	let done = if at_checkpoint { 2 } else { 1 };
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
			source: Some("Lecture 04 Slides.pdf, p. 12".into()),
		},
		KeptItem {
			tool_call_id: "q_k2".into(),
			node_id: "t_cond".into(),
			text: "Conditioning shrinks the sample space to the event that happened.".into(),
			phrase: Some("Shrink the sample space".into()),
			source: None,
		},
	]
}

pub(super) fn space_chat_record(pending: Option<PendingQuestion>, extra_answered: Option<AnsweredRecord>) -> LessonRecord {
	let at_checkpoint = pending.is_none() && extra_answered.is_none();
	let mut items = vec![
		RecordItem::Learner("Walk me through Bayes' rule with the rare disease test.".into(), Vec::new()),
		RecordItem::Teacher(CHAT_STEP_ONE.into()),
		RecordItem::Teacher(CHAT_STEP_TWO.into()),
	];
	if let Some(ans) = extra_answered {
		items.push(RecordItem::Answered(ans));
	}
	LessonRecord {
		id: CHAT_ID.into(),
		title: "Bayes' rule with a medical test".into(),
		space_id: Some(PROB.into()),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		plan: five_step_plan(at_checkpoint),
		items,
		kept: kept_takeaways(),
		pending,
		stop: at_checkpoint.then(|| LessonStop {
			kind: StopKind::Topic,
			stop_of: "step_1".into(),
			next_title: Some("Bayes' rule".into()),
			kept_going: false,
		}),
		unstarted: false,
		teacher_spoke: true,
		posed_problem: false,
		open_problem: false,
		sheet_labels: HashMap::from([(0, SharedString::from("1")), (1, SharedString::from("2"))]),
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
				pages: Some(31),
				aspect: Some(1.42),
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
fn space_chat_plan_file_and_checks_dark_and_paper() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);

	// 01: 3-column Space around the chat (Checkpoint + Plan 2/5 + Kept + Slide 12 chip).
	assert!(shows(&mut cx, window, ctl("ow-files", "overview")), "left Space overview key missing");
	assert!(shows(&mut cx, window, reg("ow-right:switcher")), "right mode switcher missing");
	assert!(shows(&mut cx, window, reg("ow-right:plan")), "right Plan card missing");
	assert!(shows(&mut cx, window, reg("ow-right:kept")), "right Kept card missing");
	assert!(shows(&mut cx, window, reg("lesson:checkpoint")), "in-stream Checkpoint card missing");
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "next"), "reg:lesson:checkpoint"), "Continue should live on the in-stream checkpoint card, not inside the composer");
	assert!(!shows(&mut cx, window, ctl("head", "document")), "wide Space chat should omit top-bar Document word");
	assert!(shows(&mut cx, window, ctl("lesson", "end-plan")), "End plan key missing");
	assert!(shows(&mut cx, window, ctl("lesson", "send")), "foot Send key missing");
	assert!(shows(&mut cx, window, ctl("head", "right-col")), "top-bar right-column toggle missing");
	assert_clean(&mut cx, window, 1440., false, "01-space-chat-plan-dark");
	export_shot(&mut cx, window, "01-space-chat-plan-1440-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 1440., false, "01-space-chat-plan-paper");
	export_shot(&mut cx, window, "01-space-chat-plan-1440-paper");
	set_theme(&mut cx, window, false);

	// 02: File open beside the chat (warm-paper PDF + close key + citation hover tether).
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(PROB.into(), SLIDE_FILE.into(), 12, true, cx)));
	seed_slide_doc_and_preview(&mut cx, &frame, 12);
	settle(&mut cx, window);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(Some("Lecture 04 Slides.pdf, p. 12"), cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("ow-file:view")), "right File view missing");
	assert!(shows(&mut cx, window, ctl("ow-right", "file-close")), "right File close key missing");
	assert!(shows(&mut cx, window, reg("ow-file:page-head-12")), "tethered page 12 header missing");
	assert_clean(&mut cx, window, 1440., false, "02-space-chat-file-dark");
	export_shot(&mut cx, window, "02-space-chat-file-1440-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 1440., false, "02-space-chat-file-paper");
	export_shot(&mut cx, window, "02-space-chat-file-1440-paper");
	set_theme(&mut cx, window, false);
	cx.update(|cx| lesson.update(cx, |p, cx| p.hover_source(None, cx)));
	click_and_settle(&mut cx, window, ctl("ow-right", "file-close"));

	// 03: Active choice check in chat (choice picked + How sure? 1..5 + bright Answer).
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(space_chat_record(Some(choice_question()), None), false, cx)));
	settle(&mut cx, window);
	let right_idx = choice_right();
	click_and_settle(&mut cx, window, ctl("lesson", &format!("choice-{right_idx}")));
	cx.update(|cx| lesson.update(cx, |p, cx| p.rate(4, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("lesson:check-card")), "in-stream choice check card missing");
	assert!(shows(&mut cx, window, ctl("lesson", "answer")), "check Answer key missing");
	assert!(shows(&mut cx, window, ctl("lesson", "skip")), "check Skip key missing");
	assert!(!shows(&mut cx, window, ctl("lesson", "stuck")), "How sure? must replace Stuck? once a choice is picked");
	assert!(has_ancestor(&mut cx, window, ctl("lesson", "answer"), "card-tile"), "Answer should be bright once a choice is picked");
	assert_clean(&mut cx, window, 1440., false, "03-space-chat-check-choice-dark");
	export_shot(&mut cx, window, "03-space-chat-check-choice-1440-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 1440., false, "03-space-chat-check-choice-paper");
	export_shot(&mut cx, window, "03-space-chat-check-choice-1440-paper");
	set_theme(&mut cx, window, false);

	// Verify End plan silently clears the running study plan.
	click_and_settle(&mut cx, window, ctl("lesson", "end-plan"));
	assert!(!cx.update(|cx| lesson.read(cx).plan_running), "End plan must stop plan_running");
	assert!(!shows(&mut cx, window, ctl("lesson", "end-plan")), "End plan key must vanish after ending plan");
	assert_clean(&mut cx, window, 1440., false, "after-end-plan");

	// 04: Short 1440x720 window with written check card + "Your answer" visible.
	let (mut cx, window, _) = open_space_chat(1440., 720., now, Some(typed_question()));
	let input_b = bounds_of(&mut cx, window, ctl("lesson", "check-input")).expect("written check-input missing");
	assert!(f32::from(input_b.bottom()) <= 720., "written check-input bottom {} exceeds 720 px window", f32::from(input_b.bottom()));
	assert_clean(&mut cx, window, 1440., false, "04-space-chat-check-written-1440x720");
	export_shot(&mut cx, window, "04-space-chat-check-written-1440x720-dark");
}

#[test]
fn home_overview_and_unspaced_chat_dark_and_paper() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, true, false), Place::Home);
	settle(&mut cx, window);
	assert!(region_bounds(&mut cx, window, "home:left-rail").is_some(), "Home left Chats rail missing");
	assert!(region_bounds(&mut cx, window, "home:sheet").is_some(), "Home middle sheet missing");
	assert!(shows(&mut cx, window, ElementId::Name("cut:home:continue-next".into())), "Home Resume Strip should show Next step");
	assert!(shows(&mut cx, window, reg("home:deadlines")), "Home right Deadlines card missing");
	assert!(shows(&mut cx, window, ctl("home", "quick-check")), "Home Quick check card missing");
	assert!(shows(&mut cx, window, reg("home:made")), "Home Made card missing");
	assert!(shows(&mut cx, window, ctl("study", "ask")), "Home Ask anything Send key missing");
	assert_clean(&mut cx, window, 1440., false, "05-home-overview-dark");
	export_shot(&mut cx, window, "05-home-overview-1440-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 1440., false, "05-home-overview-paper");
	export_shot(&mut cx, window, "05-home-overview-1440-paper");
	set_theme(&mut cx, window, false);

	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(900.)),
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
		plan: LessonPlan::default(),
		items: vec![
			RecordItem::Learner("Why does log(a * b) equal log(a) + log(b)?".into(), Vec::new()),
			RecordItem::Teacher(
				"A logarithm asks for an exponent: if $b^x = m$ and $b^y = n$, then multiplying gives $m \\cdot n = b^{x+y}$.\n\n$$\n\\log_b(m \\cdot n) = \\log_b(m) + \\log_b(n)\n$$\n\nMultiplying numbers adds their exponents, so logarithms turn multiplication into addition.".into(),
			),
		],
		kept: Vec::new(),
		pending: None,
		stop: None,
		unstarted: false,
		teacher_spoke: true,
		posed_problem: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	};
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(log_record, false, cx)));
	settle(&mut cx, window);
	assert!(region_bounds(&mut cx, window, "home:left-rail").is_some(), "Home left rail missing on unspaced chat");
	assert!(shows(&mut cx, window, ctl("home", "chat-chat_loose")), "active unspaced chat missing from Home left rail");
	assert!(shows(&mut cx, window, reg("home:deadlines")), "Home right Deadlines missing on unspaced chat");
	assert!(shows(&mut cx, window, ctl("lesson", "send")), "unspaced chat foot Send missing");
	assert_clean(&mut cx, window, 1440., false, "06-home-unspaced-chat-dark");
	export_shot(&mut cx, window, "06-home-unspaced-chat-1440-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 1440., false, "06-home-unspaced-chat-paper");
	export_shot(&mut cx, window, "06-home-unspaced-chat-1440-paper");
}

#[test]
fn responsive_breakpoints_and_narrow_chat() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_space_chat(1512., 900., now, None);
	click_and_settle(&mut cx, window, ctl("nav", "teacher"));
	assert!(shows(&mut cx, window, reg("activity:list")), "Activity panel did not open");
	assert!(!shows(&mut cx, window, ctl("ow-files", "overview")), "1512 + Activity must collapse left rail into drawer");
	assert!(shows(&mut cx, window, reg("ow-right:plan")), "right Plan column should remain open at 1512 + Activity");
	assert_clean(&mut cx, window, 1512., true, "07-responsive-1512-activity-open");
	export_shot(&mut cx, window, "07-responsive-1512-activity-open-dark");

	for (w, shot, has_right) in [
		(1280., "08-responsive-1280-dark", true),
		(1100., "09-responsive-1100-dark", true),
		(860., "10-responsive-860-dark", false),
	] {
		let (mut cx, window, _) = open_space_chat(w, 900., now, None);
		assert_eq!(shows(&mut cx, window, reg("ow-right:plan")), has_right, "unexpected right column state at {w}");
		assert_clean(&mut cx, window, w, false, shot);
		export_shot(&mut cx, window, shot);
	}

	let (mut cx, window, _) = open_space_chat(640., 900., now, None);
	assert!(shows(&mut cx, window, reg("lesson:turn")), "narrow 640 pinned foot composer missing");
	assert!(shows(&mut cx, window, ctl("head", "title")), "narrow 640 top-bar chat crumb missing");
	assert_clean(&mut cx, window, 640., false, "11-narrow-640-chat-dark");
	export_shot(&mut cx, window, "11-narrow-640-chat-dark");
	set_theme(&mut cx, window, true);
	assert_clean(&mut cx, window, 640., false, "11-narrow-640-chat-paper");
	export_shot(&mut cx, window, "11-narrow-640-chat-paper");
}
