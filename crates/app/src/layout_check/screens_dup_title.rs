//! Wide and narrow layout, interaction, 120 Hz fade, and screenshot checks for hiding duplicate
//! space/chat titles until a distinct topic title arrives or Rename opens.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;
use gs_core::contracts::chat::ChatKind;

use super::screens_one_window::{one_window_snapshot, shows};
use super::{check_frame_rules, frames_asked_at_rest, open_in, settle, tab_order};
use crate::derive::search::LessonSummary;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::lesson::{LessonPlan, LessonRecord, PlanStep};
use crate::records::lesson_items::RecordItem;
use crate::records::spaces::Space;

const ML_SPACE: &str = "spc_ml";
const ML_CHAT: &str = "chat_ml";

fn ml_snapshot(now: i64, space_name: &str, unnamed: bool, chat_title: &str) -> Snapshot {
	let mut snap = one_window_snapshot(now, 0, false, false);
	if let Read::Ready(spaces) = &mut snap.spaces {
		spaces.insert(
			0,
			Space {
				id: ML_SPACE.into(),
				name: space_name.to_owned().into(),
				color_index: 1,
				tint: None,
				closed: false,
				found: Vec::new(),
				file_count: 0,
				linked_folder: None,
				fits: None,
				unnamed,
			},
		);
	}
	if let Read::Ready(lessons) = &mut snap.lessons {
		lessons.insert(
			0,
			LessonSummary {
				id: ML_CHAT.into(),
				title: chat_title.to_owned().into(),
				space_id: Some(ML_SPACE.into()),
				updated_at: "2026-12-20T06:00:00Z".into(),
				folder: None,
			},
		);
	}
	snap
}

fn ml_record(title: &str, space_id: Option<&str>, with_plan: bool) -> LessonRecord {
	let plan = if with_plan {
		LessonPlan {
			steps: vec![
				PlanStep { id: "vecs".into(), title: "Vectors and matrices".into(), jump: None, visited: false },
				PlanStep { id: "grad".into(), title: "Gradient descent".into(), jump: None, visited: false },
			],
			done: 0,
			current: Some(0),
			links: vec![(0, 1)],
		}
	} else {
		LessonPlan::default()
	};
	LessonRecord {
		id: ML_CHAT.into(),
		title: title.to_owned().into(),
		space_id: space_id.map(|id| id.to_owned().into()),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: with_plan,
		must_answer_first: false,
		plan,
		items: vec![
			RecordItem::Learner("Machine Learning".into(), Vec::new()),
			RecordItem::Teacher("Let's start with **vectors and matrices**, the building blocks behind how models store and transform data.".into()),
		],
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	}
}

fn mean_luma(picture: &headless::Picture, bounds: Bounds<Pixels>) -> f32 {
	let to_px = |v: Pixels| (f32::from(v) * picture.scale).round() as u32;
	let x0 = to_px(bounds.left()).min(picture.image.width());
	let y0 = to_px(bounds.top()).min(picture.image.height());
	let x1 = to_px(bounds.right()).min(picture.image.width());
	let y1 = to_px(bounds.bottom()).min(picture.image.height());
	if x1 <= x0 || y1 <= y0 {
		return 0.;
	}
	let mut sum = 0.0_f64;
	let mut count = 0_u64;
	for y in y0..y1 {
		for x in x0..x1 {
			let p = picture.image.get_pixel(x, y);
			sum += 0.2126 * f64::from(p.0[0]) + 0.7152 * f64::from(p.0[1]) + 0.0722 * f64::from(p.0[2]);
			count += 1;
		}
	}
	(sum / count as f64) as f32
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

#[test]
fn wide_duplicate_title_hides_cleanly_supports_rename_and_fades_in_topic_title_at_120hz() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(900.)),
		move |_| ml_snapshot(now, "Machine Learning", false, "Machine Learning"),
		Place::SavedLesson(ML_CHAT.into()),
	);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(ml_record("Machine Learning", Some(ML_SPACE), false), false, cx)));
	settle(&mut cx, window);

	// 1. Duplicate title hidden cleanly in wide sheet header: no ctl:head:title, no txt:head:where,
	//    More right-aligned with zero overlap on plate-0, zero frames at rest.
	assert!(!shows(&mut cx, window, ctl("head", "title")), "duplicate wide chat title must be omitted");
	assert!(!shows(&mut cx, window, ElementId::Name("txt:head:where".into())), "duplicate txt:head:where must be omitted");
	assert!(shows(&mut cx, window, ctl("head", "more")), "wide More trigger must stay visible");
	let head_b = bounds_of(&mut cx, window, reg("lesson:sheet-head"));
	let more_b = bounds_of(&mut cx, window, ctl("head", "more"));
	let plate_b = bounds_of(&mut cx, window, reg("lesson:plate-0"));
	assert!((f32::from(head_b.right() - more_b.right())).abs() <= 1.5, "More should sit right-aligned in sheet-head: head={head_b:?} more={more_b:?}");
	assert!(more_b.bottom() <= plate_b.top() + px(0.5), "More ({more_b:?}) must not overlap plate-0 ({plate_b:?})");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "hidden duplicate header must ask for 0 frames at rest");
	let mut breaches = check_frame_rules(&mut cx, window, Width::Wide);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "wide hidden duplicate title:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-wide-hidden-1440");

	// 2. F2 / Rename opens ctl:head:rename-field cleanly on the left; validation error pill floats
	//    below the field without overlapping it; Escape returns cleanly.
	cx.update_window(window, |_, window, cx| lesson.update(cx, |p, cx| p.start_rename(window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "rename-field")), "Rename must open inline field even when title was hidden");
	let rename_b = bounds_of(&mut cx, window, ctl("head", "rename-field"));
	assert!(rename_b.left() <= head_b.left() + px(4.), "rename field should open on the left of sheet-head");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "wide rename open:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-wide-rename-1440");

	cx.update(|cx| lesson.update(cx, |p, cx| p.set_fixture_rename_error("Couldn't rename this lesson.", cx)));
	settle(&mut cx, window);
	let pill_b = bounds_of(&mut cx, window, ElementId::Name("bar-field-error:head:rename-field".into()));
	assert!(pill_b.top() >= rename_b.bottom(), "sheet-header rename error pill ({pill_b:?}) must sit below rename field ({rename_b:?})");
	headless::save_picture(&mut cx, window, "dup-title-wide-rename-error-1440");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("head", "rename-field")));
	assert!(!shows(&mut cx, window, ctl("head", "title")));

	// 3. Topic title arrives ("Vectors and matrices"): More stays rock-steady, title fades in at
	//    120 Hz with <= 0.1 brightness step per frame and 0 frames at rest once settled.
	let more_before = bounds_of(&mut cx, window, ctl("head", "more"));
	let base_pic = headless::capture(&mut cx, window);
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(ml_record("Vectors and matrices", Some(ML_SPACE), false), false, cx);
			cx.notify();
		});
		frame.update(cx, |_, cx| cx.notify());
	});
	// Film 36 frames at 120 Hz (300 ms, covering the 240 ms moves.key fade).
	let mut frames = Vec::new();
	let mut title_box: Option<Bounds<Pixels>> = None;
	for _ in 0..36 {
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let pic = headless::capture(&mut cx, window);
		if title_box.is_none() {
			title_box = cx.update_window(window, |_, window, _| window.try_find(ctl("head", "title")).map(|el| el.bounds())).unwrap();
		}
		frames.push(pic);
		cx.background_executor.advance_clock(Duration::from_micros(8333));
		cx.run_until_parked();
	}
	settle(&mut cx, window);
	let title_b = title_box.expect("ctl:head:title should appear during fade-in");
	let start_luma = mean_luma(&base_pic, title_b);
	let lumas: Vec<f32> = std::iter::once(start_luma).chain(frames.iter().map(|pic| mean_luma(pic, title_b))).collect();
	let end_luma = *lumas.last().unwrap();
	let total = (end_luma - start_luma).abs();
	assert!(total > 0.5, "title fade-in must visibly change title box brightness: start={start_luma:.2} end={end_luma:.2}");
	let max_step = lumas.windows(2).map(|w| (w[1] - w[0]).abs() / total).fold(0.0_f32, f32::max);
	assert!(max_step <= 0.1, "title fade-in jumped {max_step:.3} of total in one 120 Hz frame (lumas: {lumas:?})");
	assert!(shows(&mut cx, window, ctl("head", "title")));
	let more_after = bounds_of(&mut cx, window, ctl("head", "more"));
	assert!((f32::from(more_after.left() - more_before.left())).abs() <= 0.5, "More shifted horizontally when title arrived: before={more_before:?} after={more_after:?}");
	assert!((f32::from(more_after.top() - more_before.top())).abs() <= 0.5, "More jumped vertically when title arrived: before={more_before:?} after={more_after:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "settled distinct title must ask for 0 frames at rest");

	// Also show the active study plan in the right column for the distinct-title layout check and screenshot.
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(ml_record("Vectors and matrices", Some(ML_SPACE), true), false, cx);
			cx.notify();
		});
		frame.update(cx, |_, cx| cx.notify());
	});
	settle(&mut cx, window);
	let mut breaches = check_frame_rules(&mut cx, window, Width::Wide);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "wide distinct topic title:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-wide-distinct-1440");

	// 4. Renaming back to the space name fades the title out smoothly and leaves 0 frames at rest.
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(ml_record("Machine Learning", Some(ML_SPACE), false), false, cx);
			cx.notify();
		});
		frame.update(cx, |_, cx| cx.notify());
	});
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("head", "title")), "renaming back to space name hides title again");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "settled fade-out must ask for 0 frames at rest");
}

#[test]
fn unnamed_new_space_hides_chat_title_with_zero_flash_in_wide_and_narrow() {
	let now = clock::now_ms();
	for (w, h, width_class) in [(1440., 900., Width::Wide), (720., 800., Width::Narrow)] {
		let (mut cx, window, frame) = open_in(
			size(px(w), px(h)),
			move |_| ml_snapshot(now, "New space", true, "Machine Learning"),
			Place::SavedLesson(ML_CHAT.into()),
		);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(ml_record("Machine Learning", Some(ML_SPACE), false), false, cx)));
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("head", "title")), "unnamed new space must hide title at {w}x{h}");
		assert!(shows(&mut cx, window, ctl("head", "more")), "More must stay visible on unnamed new space at {w}x{h}");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
		let breaches = check_frame_rules(&mut cx, window, width_class);
		assert!(breaches.is_empty(), "unnamed space at {w}x{h}:\n{}", breaches.join("\n"));
	}
}

#[test]
fn narrow_duplicate_title_omits_crumb_and_chevron_and_reveals_on_rename_or_topic_arrival() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(720.), px(800.)),
		move |_| ml_snapshot(now, "Machine Learning", false, "Machine Learning"),
		Place::SavedLesson(ML_CHAT.into()),
	);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(ml_record("Machine Learning", Some(ML_SPACE), false), false, cx)));
	settle(&mut cx, window);

	// 1. Narrow duplicate-hidden tab: [ Machine Learning ⋮ ], with no chevron, no ctl:head:title, compact tab width.
	assert!(!shows(&mut cx, window, ctl("head", "title")), "narrow duplicate title must hide ctl:head:title");
	assert!(!shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())), "narrow duplicate title must hide chevron ›");
	assert!(shows(&mut cx, window, ctl("head", "more")), "narrow duplicate title must keep ctl:head:more");
	let bar_b = bounds_of(&mut cx, window, reg("top-bar"));
	let more_b = bounds_of(&mut cx, window, ctl("head", "more"));
	assert!(more_b.bottom() <= bar_b.bottom() + px(0.5), "narrow More must sit in the top bar");
	let hidden_tab_w = bounds_of(&mut cx, window, ElementId::Name(format!("tab-tile:space:{ML_SPACE}").into())).size.width;
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	let mut breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "narrow hidden duplicate tab:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-narrow-hidden-720");

	// 2. Rename opens inline field + › inside the lit tab; Escape restores [ Machine Learning ⋮ ].
	cx.update_window(window, |_, window, cx| lesson.update(cx, |p, cx| p.start_rename(window, cx))).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "rename-field")));
	assert!(shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())));
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "narrow rename open:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-narrow-rename-720");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("head", "title")));
	assert!(!shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())));

	// 3. Topic title arrives -> tab widens to [ Machine Learning › Vectors and matrices ⋮ ].
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(ml_record("Vectors and matrices", Some(ML_SPACE), true), false, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "title")));
	assert!(shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())));
	assert!(shows(&mut cx, window, ctl("head", "more")));
	let shown_tab_w = bounds_of(&mut cx, window, ElementId::Name(format!("tab-tile:space:{ML_SPACE}").into())).size.width;
	assert!(shown_tab_w > hidden_tab_w + px(40.), "tab should widen when distinct topic crumb appears: hidden={hidden_tab_w:?} shown={shown_tab_w:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	let mut breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "narrow distinct topic crumb:\n{}", breaches.join("\n"));
	headless::save_picture(&mut cx, window, "dup-title-narrow-distinct-720");

	// 4. Unsorted chat (!in_tab) never hides its title.
	let (mut cx, window, frame) = open_in(
		size(px(720.), px(800.)),
		move |_| ml_snapshot(now, "Machine Learning", false, "Machine Learning"),
		Place::SavedLesson("chat_loose".into()),
	);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(ml_record("Machine Learning", None, false), false, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "title")), "unsorted chat must never hide its title");
}
