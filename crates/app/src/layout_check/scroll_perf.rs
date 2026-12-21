//! Headless scroll performance measurement across heavy pages (a space's sidebar
//! with 33 chats, then with 251 files, Unsorted chats, Settings, the Graph's All facts with 538 facts,
//! and a long chat in a space with the space's sky beside it).
//! Prints per-frame `window.draw` latency
//! (avg and p95 in ms), quad counts (`window.painted_quads().len()`), and how many scroll steps
//! left the window dirty for an extra redundant redraw.

use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, InputEvent as _, MouseMoveEvent, ScrollDelta, ScrollEvent, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::progress_views::{FULL, progress_full};
use super::lesson_fixture::{CHAT_ID, long_chat_record};
use super::screens_graph::large_space_graph_fixture;
use super::screens_space_sky::sky_data;
use super::perf::{GS_PERF_MS, quantile};
use crate::headless::frame_flags;
use super::{GS_LAYOUT_PICTURES, HEIGHT, WIDE, frames_asked_at_rest, open_in, screens_settings, settle, views};
use crate::derive::search::LessonSummary;
use crate::headless;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::files::parse_space_file;
use crate::records::progress::LessonRow;
use crate::derive::space_sky::GraphTopics;
use crate::records::graph::TopicGraph;

const SCROLL_STEPS: usize = 20;
const PROGRESS_FACTS: usize = 578;
const FILES_COUNT: usize = 251;
/// Wide enough for the space's sky on both sides of a chat with its right column.
const SKY_WIDE: f32 = 1800.;

struct ScrollStats {
	name: &'static str,
	avg_ms: f64,
	p95_ms: f64,
	avg_quads: usize,
	max_quads: usize,
	max_elements: usize,
	scrolled_px: f32,
	dirty_redraws: usize,
	anim_frames: usize,
}

struct PerfBudget {
	max_quads: usize,
	max_elements: usize,
	max_avg_ms: f64,
}

fn find_bounds_by_prefix(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.find(|el| {
				el.path()
					.last()
					.is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with(prefix)))
			})
			.unwrap_or_else(|| panic!("no element starting with {prefix}"))
			.bounds()
	})
	.unwrap()
}

fn measure_scroll(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	name: &'static str,
	scroll_prefix: &str,
	content_prefix: &str,
) -> ScrollStats {
	settle(cx, window);
	let scroll_bounds = find_bounds_by_prefix(cx, window, scroll_prefix);
	// Park the pointer in the scroll container's empty left margin so controls scrolling past the
	// cursor do not trigger hover animations and mask real scroll-triggered redraw leaks.
	let pointer = point(scroll_bounds.left() + px(4.), scroll_bounds.top() + px(80.));

	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(
			MouseMoveEvent { position: pointer, modifiers: window.modifiers(), pressed_button: None }.to_platform_input(),
			cx,
		);
		window.render_frame(cx);
	})
	.unwrap();
	// Drain any entrance or pointer-move motion so step 0 starts completely at rest.
	settle(cx, window);

	let top_before = f32::from(find_bounds_by_prefix(cx, window, content_prefix).top());
	let mut max_shift = 0.0f32;
	let mut times_ms = Vec::with_capacity(SCROLL_STEPS);
	let mut quads = Vec::with_capacity(SCROLL_STEPS);
	let mut max_elements = 0usize;
	let mut dirty_redraws = 0usize;
	let mut anim_frames = 0usize;

	let half = SCROLL_STEPS / 2;
	for step in 0..SCROLL_STEPS {
		let dy = if step < half { -40. } else { 40. };
		let delta = ScrollDelta::Pixels(point(px(0.), px(dy)));

		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(
				ScrollEvent { position: pointer, delta, modifiers: window.modifiers(), ..Default::default() }.to_platform_input(),
				cx,
			);
		})
		.unwrap();
		let (dirty_after_scroll, _) = cx.update(|cx| frame_flags(window, cx));

		let (elapsed_ms, quad_count, elem_count) = cx
			.update_window(window, |_, window, cx| {
				if !dirty_after_scroll {
					window.refresh();
				}
				let started = Instant::now();
				window.draw(cx).clear(cx);
				let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
				let quad_count = window.painted_quads().len();
				let elem_count = window.elements().len();
				(elapsed_ms, quad_count, elem_count)
			})
			.unwrap();

		let (still_dirty, pending_cbs) = cx.update(|cx| frame_flags(window, cx));
		if still_dirty {
			dirty_redraws += 1;
		}
		if pending_cbs > 0 {
			anim_frames += 1;
		}
		if still_dirty || pending_cbs > 0 {
			cx.update_window(window, |_, window, cx| {
				window.simulate_next_frame(cx);
				window.draw(cx).clear(cx);
			})
			.unwrap();
		}

		if step + 1 == half {
			let top_mid = f32::from(find_bounds_by_prefix(cx, window, content_prefix).top());
			max_shift = (top_before - top_mid).abs();
		}

		times_ms.push(elapsed_ms);
		quads.push(quad_count);
		max_elements = max_elements.max(elem_count);
	}

	let avg_ms = times_ms.iter().sum::<f64>() / times_ms.len() as f64;
	let p95_ms = quantile(&times_ms, 0.95);
	let avg_quads = quads.iter().sum::<usize>() / quads.len();
	let max_quads = quads.into_iter().max().unwrap_or(0);

	ScrollStats { name, avg_ms, p95_ms, avg_quads, max_quads, max_elements, scrolled_px: max_shift, dirty_redraws, anim_frames }
}

/// Extends `progress_full` from 140 facts to `PROGRESS_FACTS` (578) with the same distribution of
/// answered, studied-not-answered, and unstudied facts.
fn heavy_progress_snapshot(now_ms: i64) -> crate::records::feed::Snapshot {
	let mut data = progress_full(now_ms);
	let runs = ["w", "wr", "rw", "rrw", "rrr", "rh", "rrrr", "wwr"];
	let facts: Vec<_> = (0..PROGRESS_FACTS)
		.map(|at| {
			let answers: Vec<_> = if at < PROGRESS_FACTS / 2 {
				runs[at % runs.len()]
					.chars()
					.map(|letter| {
						let outcome = match letter {
							'r' => "right",
							'h' => "hinted",
							_ => "wrong",
						};
						json!({ "outcome": outcome })
					})
					.collect()
			} else {
				Vec::new()
			};
			json!({
				"id": format!("f{at}"),
				"name": format!("Fact {at}: the probability of an event given another"),
				"inLessons": at < (PROGRESS_FACTS * 3) / 4,
				"answers": answers
			})
		})
		.collect();
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		let graph = TopicGraph { facts: TopicGraph::of(&json!({ "facts": facts })).facts, ..progress.graph_topics.graph.clone() };
		progress.graph_topics = std::sync::Arc::new(GraphTopics { graph, ..(*progress.graph_topics).clone() });
		for extra in 0..16 {
			progress.lessons.push(LessonRow {
				chat_id: format!("chat_bench_{extra}").into(),
				title: format!("Probability benchmark chat {}", extra + 1).into(),
				kind: "study".into(),
				updated_at: gs_base::time::iso(now_ms - (35 + extra as i64) * 86_400_000),
				unfinished: false,
				step: None,
				problems: None,
				stop_next: None,
				in_topic: None,
				answers: Vec::new(),
				deadline_id: None,
			});
		}
	}
	if let Read::Ready(lessons) = &mut data.lessons {
		// The first twelve are the space's chats; the rest have no space, and fill Unsorted chats.
		for extra in 0..52 {
			lessons.push(LessonSummary {
				id: format!("chat_bench_{extra}").into(),
				title: format!("Study chat {}", extra + 1).into(),
				space_id: (extra < 12).then(|| FULL.into()),
				updated_at: gs_base::time::iso(now_ms - (10 + extra as i64) * 86_400_000).into(),
				folder: None,
			});
		}
	}
	data
}

fn heavy_files_snapshot(now_ms: i64) -> crate::records::feed::Snapshot {
	let mut data = progress_full(now_ms);
	let files: Vec<_> = (0..FILES_COUNT)
		.map(|idx| {
			let name = format!("Lecture {:03} - Random Variables.pdf", idx + 1);
			let path = format!("Lectures/{name}");
			parse_space_file(&json!({
				"id": format!("f_{idx:03}"),
				"name": name,
				"path": path,
				"origin": "linked",
				"kind": "study",
				"status": "ready",
				"addedAt": gs_base::time::iso(now_ms - 86_400_000),
				"foundByScan": false
			}))
		})
		.collect();
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		progress.space_files = files;
	}
	data
}

#[test]
fn scroll_perf_baseline() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(GS_LAYOUT_PICTURES).is_some();
	let mut results = Vec::with_capacity(6);

	// 1. A space's sidebar with every chat unfolded.
	{
		let (mut cx, window, _frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| heavy_progress_snapshot(now_ms), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		super::show_sidebar(&mut cx, window);
		if cx.update_window(window, |_, w, _| w.try_find(crate::kit::ctl("sidebar", "all-sessions")).is_some()).unwrap() {
			super::click_and_settle(&mut cx, window, crate::kit::ctl("sidebar", "all-sessions"));
		}
		let stats = measure_scroll(&mut cx, window, "Progress (33 chats)", "reg:scroll:sidebar", "ctl:sidebar:chat-");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Progress asked for frames at rest after scroll");
		if pictures {
			headless::save_picture(&mut cx, window, "scroll-perf-progress");
		}
		results.push((stats, PerfBudget { max_quads: 1100, max_elements: 450, max_avg_ms: 25.0 }));
	}

	// 2. 251 files in a space's sidebar.
	{
		let (mut cx, window, _frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| heavy_files_snapshot(now_ms), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		super::show_sidebar(&mut cx, window);
		let stats = measure_scroll(&mut cx, window, "Files (251 files)", "reg:scroll:sidebar", "ctl:sidebar:file-f_000");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Files asked for frames at rest after scroll");
		if pictures {
			headless::save_picture(&mut cx, window, "scroll-perf-files");
		}
		results.push((stats, PerfBudget { max_quads: 500, max_elements: 450, max_avg_ms: 35.0 }));
	}

	// 3. The Menu's Unsorted chats: Search on the 40 chats in no space.
	{
		let (mut cx, window, _frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| heavy_progress_snapshot(now_ms), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		super::click_and_settle(&mut cx, window, crate::kit::ctl("nav", "app"));
		super::click_and_settle(&mut cx, window, crate::kit::ctl("menu", "unsorted-chats"));
		let stats = measure_scroll(&mut cx, window, "Unsorted (40 chats)", "reg:scroll:search", "ctl:search:lesson-");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Unsorted chats asked for frames at rest after scroll");
		results.push((stats, PerfBudget { max_quads: 500, max_elements: 450, max_avg_ms: 15.0 }));
	}

	// 4. Settings (check scroll cost and redundant redraw feedback loop).
	{
		let (mut cx, window, frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Settings);
		screens_settings::prepare_settings(&mut cx, window, &frame);
		let stats = measure_scroll(&mut cx, window, "Settings (General)", "reg:scroll:settings:", "reg:settings:nav");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Settings asked for frames at rest after scroll");
		results.push((stats, PerfBudget { max_quads: 400, max_elements: 250, max_avg_ms: 15.0 }));
	}

	// 5. The Graph's All facts sheet, every chat's facts unfolded (538 facts in 15 chats).
	{
		let place = Place::Space { id: FULL.into(), page: SpacePage::Graph };
		let (mut cx, window, frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| views::with_data(now_ms), place);
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.set_fixture(Some(FULL.into()), large_space_graph_fixture(), cx));
		});
		settle(&mut cx, window);
		super::click_and_settle(&mut cx, window, crate::kit::ctl("graph", "all-facts"));
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| (0..15).for_each(|c| g.toggle_group(format!("chat_{c:02}"), cx)));
		});
		let stats = measure_scroll(&mut cx, window, "All facts (538 facts)", "reg:scroll:graph:all-facts", "ctl:graph:pick-group-0");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "All facts asked for frames at rest after scroll");
		if pictures {
			headless::save_picture(&mut cx, window, "scroll-perf-all-facts");
		}
		// Most of the quads are the Graph's stars behind the sheet; only the rows in sight are built.
		results.push((stats, PerfBudget { max_quads: 1000, max_elements: 250, max_avg_ms: 15.0 }));
	}

	// 6. A long chat in a space at 1800 wide over spotless dark fog (no Graph canvas mounted behind panels).
	{
		let (mut cx, window, frame) = open_in(size(px(SKY_WIDE), px(HEIGHT)), move |_| sky_data(now_ms, None), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(long_chat_record(), false, cx)));
		settle(&mut cx, window);
		// The chat opens at its end; the wheel takes it to its top, so both ways have room to scroll.
		cx.update_window(window, |_, window, cx| window.scroll(crate::kit::reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(100_000.))), cx)).unwrap();
		// Open panels sit over clean fog: the Graph canvas must NOT mount behind the chat.
		let has_canvas = cx.update_window(window, |_, w, _| w.elements().into_iter().any(|e| matches!(e.path().last(), Some(gpui_kit::ElementId::Name(n)) if n.starts_with("reg:graph:canvas")))).unwrap();
		assert!(!has_canvas, "Space chat must render clean fog with no reg:graph:canvas mounted behind panels");
		let stats = measure_scroll(&mut cx, window, "Space chat (fog, 1800)", "reg:scroll:lesson:column", "reg:lesson:plate-0");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the space chat asked for frames at rest after scroll");
		if pictures {
			headless::save_picture(&mut cx, window, "scroll-perf-space-chat");
		}
		results.push((stats, PerfBudget { max_quads: 600, max_elements: 350, max_avg_ms: 15.0 }));
	}

	let check_ms = std::env::var_os(GS_PERF_MS).is_some();
	eprintln!("\n=== Headless Scroll Perf ({WIDE:.0}x{HEIGHT:.0}, {SCROLL_STEPS} scroll steps, {}) ===", if check_ms { "full GPU draw" } else { "CPU only; set GS_PERF_MS to include GPU render_scene" });
	eprintln!(
		"{:<22} | {:>8} | {:>8} | {:>9} | {:>9} | {:>8} | {:>9} | {:>7} | {:>7}",
		"Page", "avg ms", "p95 ms", "avg quads", "max quads", "max elem", "scroll px", "dirty", "anim_cb"
	);
	eprintln!("{}", "-".repeat(109));
	for (r, _) in &results {
		eprintln!(
			"{:<22} | {:>8.2} | {:>8.2} | {:>9} | {:>9} | {:>8} | {:>9.0} | {:>4}/{:<2} | {:>4}/{:<2}",
			r.name, r.avg_ms, r.p95_ms, r.avg_quads, r.max_quads, r.max_elements, r.scrolled_px, r.dirty_redraws, SCROLL_STEPS, r.anim_frames, SCROLL_STEPS
		);
	}
	eprintln!();

	for (r, budget) in &results {
		assert!(r.avg_ms.is_finite() && r.avg_quads > 0, "{} did not draw any quads", r.name);
		assert!(r.scrolled_px > 50.0, "{} barely scrolled ({:.1} px <= 50 px)", r.name, r.scrolled_px);
		assert!(r.max_quads <= budget.max_quads, "{} exceeded quad budget: {} > {}", r.name, r.max_quads, budget.max_quads);
		assert!(r.max_elements <= budget.max_elements, "{} exceeded element budget: {} > {}", r.name, r.max_elements, budget.max_elements);
		assert_eq!(r.dirty_redraws, 0, "{} left window dirty for {} redundant redraws while scrolling", r.name, r.dirty_redraws);
		if check_ms {
			assert!(r.avg_ms <= budget.max_avg_ms, "{} exceeded debug draw-time budget: {:.2} ms > {:.2} ms", r.name, r.avg_ms, budget.max_avg_ms);
		}
	}
}
