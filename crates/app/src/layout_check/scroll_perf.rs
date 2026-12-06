//! Headless scroll performance measurement across heavy pages (Space Progress with 578 facts,
//! Space Files with 251 files, Home, and Settings). Prints per-frame `window.draw` latency
//! (avg and p95 in ms), quad counts (`window.painted_quads().len()`), and how many scroll steps
//! left the window dirty for an extra redundant redraw.

use std::collections::HashMap;
use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, ElementId, HeadlessAppContext, InputEvent as _, MouseMoveEvent, ScrollDelta, ScrollEvent, SharedString, point, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_json::json;

use super::progress_views::{FULL, progress_full};
use super::{GS_LAYOUT_PICTURES, HEIGHT, open_in, screens_settings, settle, views};
use crate::headless;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::files::{FileCoverage, FileWork, FolderStatus, RemovedFile, SpaceFilesData, SpaceTreeData, parse_space_file};
use crate::records::progress::Count;
use crate::records::space_study::Fact;

const WIDE: f32 = 1500.;
const SCROLL_STEPS: usize = 20;
const PROGRESS_FACTS: usize = 578;
const FILES_COUNT: usize = 251;
/// Opt-in env var enabling wall-clock `avg_ms` assertions (skipped by default so parallel CPU load
/// on CI or busy laptops never flakes deterministic quad/element/redraw gates).
const GS_SCROLL_PERF_MS: &str = "GS_SCROLL_PERF_MS";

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

fn frame_flags(window: AnyWindowHandle, cx: &App) -> (bool, u64) {
	let id = window.window_id().as_u64();
	let state = cx.debug_state();
	state["windows"]
		.as_array()
		.and_then(|windows| windows.iter().find(|each| each["id"].as_u64() == Some(id)))
		.map(|shown| {
			let dirty = shown["frame"]["dirty"].as_bool().unwrap_or(false);
			let callbacks = shown["frame"]["next_frame_callbacks"].as_u64().unwrap_or(0);
			(dirty, callbacks)
		})
		.unwrap_or((false, 0))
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
	let mut sorted = times_ms;
	sorted.sort_by(f64::total_cmp);
	let p95_idx = ((sorted.len() * 95).div_ceil(100)).saturating_sub(1).min(sorted.len() - 1);
	let p95_ms = sorted[p95_idx];
	let avg_quads = quads.iter().sum::<usize>() / quads.len();
	let max_quads = quads.into_iter().max().unwrap_or(0);

	ScrollStats { name, avg_ms, p95_ms, avg_quads, max_quads, max_elements, scrolled_px: max_shift, dirty_redraws, anim_frames }
}

/// Extends `progress_full` from 140 facts to `PROGRESS_FACTS` (578) with the same distribution of
/// answered, studied-not-answered, and unstudied facts.
fn heavy_progress_snapshot(now_ms: i64) -> crate::records::feed::Snapshot {
	let mut data = progress_full(now_ms);
	let runs = ["w", "wr", "rw", "rrw", "rrr", "rh", "rrrr", "wwr"];
	let facts: Vec<Fact> = (0..PROGRESS_FACTS)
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
			Fact::of(&json!({
				"id": format!("f{at}"),
				"name": format!("Fact {at}: the probability of an event given another"),
				"inLessons": at < (PROGRESS_FACTS * 3) / 4,
				"answers": answers
			}))
		})
		.collect();
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		progress.facts = facts;
	}
	data
}

/// Builds a realistic 251-file `SpaceFilesData` fixture across Lectures, Assignments, Readings,
/// and Info groups, with coverage meters and problem counts on study files.
fn heavy_files_data(now_ms: i64) -> SpaceFilesData {
	let mut files = Vec::with_capacity(FILES_COUNT);
	let mut coverage = HashMap::new();
	let mut work = HashMap::new();

	for idx in 0..FILES_COUNT {
		let id = format!("f_{idx:03}");
		let age_days = (idx % 45) as i64;
		let added_at = gs_base::time::iso(now_ms - age_days * DAY_MS);
		let (name, path, kind, status, origin) = if idx < 100 {
			let num = idx + 1;
			let name = format!("Lecture {num:02} - Conditional Probability and Bayes Rule Part {num}.pdf");
			let path = format!("Lectures/{name}");
			(name, path, "study", "ready", "linked")
		} else if idx < 160 {
			let num = idx - 99;
			let name = format!("Homework {num:02} - Problem Set {num}.pdf");
			let path = format!("Assignments/{name}");
			(name, path, "study", "ready", "copied")
		} else if idx < 210 {
			let num = idx - 159;
			let name = format!("Reading {num:02} - Notes on Random Variables and Expectation.md");
			let path = format!("Readings/{name}");
			(name, path, "study", "ready", "linked")
		} else if idx < 245 {
			let num = idx - 209;
			let name = format!("Course Handout {num:02} - Schedule and Formula Sheet.pdf");
			let path = format!("Info/{name}");
			(name, path, "info", "ready", "copied")
		} else {
			let num = idx - 244;
			let name = format!("Review Session {num:02}.mp3");
			let path = format!("Recordings/{name}");
			(name, path, "study", "failed", "copied")
		};

		let mut raw = json!({
			"id": id,
			"name": name,
			"path": path,
			"origin": origin,
			"kind": kind,
			"status": status,
			"addedAt": added_at,
			"foundByScan": origin == "linked"
		});
		if status == "failed"
			&& let Some(obj) = raw.as_obj_mut()
		{
			obj.insert("error", json!("Audio decoding failed."));
		}
		files.push(parse_space_file(&raw));

		if idx < 100 || (160..210).contains(&idx) {
			let total_facts = 8 + (idx % 14);
			let studied = (idx * 3) % (total_facts + 1);
			coverage.insert(SharedString::from(id.clone()), FileCoverage { facts: total_facts, in_lessons: studied });
		} else if (100..130).contains(&idx) {
			let total = 5 + (idx as u32 % 4);
			let done = (idx as u32) % (total + 1);
			work.insert(
				SharedString::from(id.clone()),
				FileWork { problems: Count { done, total }, lesson_id: (done > 0).then(|| SharedString::from(format!("chat_hw_{idx}"))) },
			);
		}
	}

	SpaceFilesData {
		space_id: FULL.into(),
		space_name: "Probability".into(),
		closed: false,
		linked_folder: Some("/Users/learner/Courses/MATH180".into()),
		folder_status: FolderStatus { problem: None, checked_at: Some(gs_base::time::iso(now_ms - 120_000)), settling: 0, skipped: None },
		shortcuts_dir: Some("/Users/learner/godspeed/spaces/Probability".into()),
		files,
		removed_files: vec![RemovedFile { id: "f_old".into(), name: "Draft Schedule.txt".into(), at: gs_base::time::iso(now_ms - DAY_MS) }],
		coverage,
		work,
		file_topics: HashMap::new(),
		related_files: HashMap::new(),
	}
}

#[test]
fn scroll_perf_baseline() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(GS_LAYOUT_PICTURES).is_some();
	let mut results = Vec::with_capacity(4);

	// 1. Space Progress (expanded sessions list inside the One Window middle sheet).
	{
		let (mut cx, window, _frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| heavy_progress_snapshot(now_ms), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		if cx.update_window(window, |_, w, _| w.try_find(crate::kit::ctl("progress", "all-sessions")).is_some()).unwrap() {
			super::click_and_settle(&mut cx, window, crate::kit::ctl("progress", "all-sessions"));
		}
		let stats = measure_scroll(&mut cx, window, "Progress (17 sessions)", "reg:scroll:ow-progress-middle", "txt:progress:headline");
		if pictures {
			headless::picture(&mut cx, window, "scroll-perf-progress");
		}
		results.push((stats, PerfBudget { max_quads: 1100, max_elements: 250, max_avg_ms: 25.0 }));
	}

	// 2. Space Files (251 files across groups).
	{
		let (mut cx, window, frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: FULL.into(), page: SpacePage::Files });
		let page = cx.update(|cx| frame.read(cx).files().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.set_fixture(FULL.into(), heavy_files_data(now_ms), SpaceTreeData::default(), None, cx);
			});
		});
		let stats = measure_scroll(&mut cx, window, "Files (251 files)", "reg:scroll:files:", "reg:files:head");
		if pictures {
			headless::picture(&mut cx, window, "scroll-perf-files");
		}
		results.push((stats, PerfBudget { max_quads: 500, max_elements: 450, max_avg_ms: 35.0 }));
	}

	// 3. Home (control baseline, expanded sessions list inside the One Window middle sheet).
	{
		let (mut cx, window, _frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| heavy_progress_snapshot(now_ms), Place::Home);
		if cx.update_window(window, |_, w, _| w.try_find(crate::kit::ctl("home", "all-sessions")).is_some()).unwrap() {
			super::click_and_settle(&mut cx, window, crate::kit::ctl("home", "all-sessions"));
		}
		let stats = measure_scroll(&mut cx, window, "Home (control)", "reg:scroll:ow-home-middle", "txt:home:headline");
		results.push((stats, PerfBudget { max_quads: 500, max_elements: 250, max_avg_ms: 15.0 }));
	}

	// 4. Settings (check scroll cost and redundant redraw feedback loop).
	{
		let (mut cx, window, frame) = open_in(size(px(WIDE), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Settings);
		screens_settings::prepare_settings(&mut cx, window, &frame);
		let stats = measure_scroll(&mut cx, window, "Settings (General)", "reg:scroll:settings:", "reg:settings:nav");
		results.push((stats, PerfBudget { max_quads: 400, max_elements: 250, max_avg_ms: 15.0 }));
	}

	eprintln!("\n=== Headless Scroll Perf ({WIDE:.0}x{HEIGHT:.0}, {SCROLL_STEPS} scroll steps) ===");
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

	let check_ms = std::env::var_os(GS_SCROLL_PERF_MS).is_some();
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
