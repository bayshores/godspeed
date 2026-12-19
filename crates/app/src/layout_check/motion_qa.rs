//! Multi-frame motion QA suite: steps real GPUI animations, reveals and transitions strictly via
//! app-requested frames (`simulate_next_frame` + timer wakes, zero synthetic mouse wiggle) across
//! `0%`, mid-frames, `100%` and `reduce_motion = true`, verifying automatic wake-up, monotonic
//! progression, inert exiting overlays, zero mid-frame layout defects, and zero frames at rest.
//! Set `GS_MOTION_FILMSTRIP_DIR` to write side-by-side 4-frame filmstrip PNGs for visual QA.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Context, ElementId, HeadlessAppContext, Render, SharedString, TestSupportExt as _, Window, div, point, px, size};
use gs_base::clock;
use image::{Rgba, RgbaImage};

use super::progress_views::{FULL, progress_full};
use super::rules::{self, Found};
use super::screens_graph::populated_graph_fixture;
use super::{frames_asked_at_rest, open_in, settle, views};
use crate::headless;
use crate::kit::error_line::error_line;
use crate::kit::field::field;
use crate::kit::fold::{FoldSpec, fold};
use crate::kit::keys;
use crate::kit::rise_in::{rise_list, rise_since};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};

const FILMSTRIP_ENV: &str = "GS_MOTION_FILMSTRIP_DIR";

/// Advances the clock in 16 ms ticks, drawing only via app-requested frames or timer wakes.
fn step_requested(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) -> usize {
	let mut drawn = 0;
	for _ in 0..ms.div_ceil(16) {
		let req = cx.update_window(window, |_, w, cx| w.simulate_next_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(16));
		cx.run_until_parked();
		cx.update_window(window, |_, w, cx| w.draw(cx).clear(cx)).unwrap();
		if req > 0 {
			drawn += 1;
		}
	}
	drawn
}

fn draw_now(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, w, cx| w.draw(cx).clear(cx)).unwrap();
}

fn snap(cx: &mut HeadlessAppContext, window: AnyWindowHandle, crop: Option<(f32, f32, f32, f32)>) -> Option<RgbaImage> {
	std::env::var_os(FILMSTRIP_ENV)?;
	let img = cx.capture_screenshot(window).unwrap();
	let vw = cx.update_window(window, |_, w, _| f32::from(w.viewport_size().width)).unwrap();
	let scale = img.width() as f32 / vw.max(1.);
	let out = match crop {
		Some((x, y, w, h)) => {
			let px_x = ((x * scale).round() as u32).min(img.width().saturating_sub(1));
			let px_y = ((y * scale).round() as u32).min(img.height().saturating_sub(1));
			let px_w = ((w * scale).round() as u32).max(1).min(img.width() - px_x);
			let px_h = ((h * scale).round() as u32).max(1).min(img.height() - px_y);
			image::imageops::crop_imm(&img, px_x, px_y, px_w, px_h).to_image()
		}
		None => img,
	};
	if out.width() > 640 {
		Some(image::imageops::resize(&out, (out.width() / 2).max(1), (out.height() / 2).max(1), image::imageops::FilterType::Triangle))
	} else {
		Some(out)
	}
}

fn save_filmstrip(name: &str, frames: &[RgbaImage]) {
	let Ok(dir) = std::env::var(FILMSTRIP_ENV) else { return };
	if frames.is_empty() { return; }
	let gap = 4u32;
	let total_w: u32 = frames.iter().map(RgbaImage::width).sum::<u32>() + gap * (frames.len().saturating_sub(1) as u32);
	let max_h: u32 = frames.iter().map(RgbaImage::height).max().unwrap_or(1);
	let mut strip = RgbaImage::from_pixel(total_w, max_h, Rgba([72, 72, 76, 255]));
	let mut x = 0u32;
	for f in frames {
		image::imageops::overlay(&mut strip, f, i64::from(x), 0);
		x += f.width() + gap;
	}
	let path = PathBuf::from(dir).join(format!("{name}.png"));
	let _ = std::fs::create_dir_all(path.parent().unwrap());
	strip.save(path).unwrap();
}

fn check_basic_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let (found, vp) = cx.update_window(window, |_, w, _| (Found::all(&w.elements()), w.viewport_size())).unwrap();
	let breaches = [rules::inside_the_window(&found, vp), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::hollow_boxes(&found)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn film_steps(cx: &mut HeadlessAppContext, w: AnyWindowHandle, crop: Option<(f32, f32, f32, f32)>, deltas: [u64; 3], name: &str) -> usize {
	let mut frames = Vec::new();
	if let Some(f) = snap(cx, w, crop) { frames.push(f); }
	let mut woke = 0;
	for dt in deltas {
		woke += step_requested(cx, w, dt);
		if let Some(f) = snap(cx, w, crop) { frames.push(f); }
	}
	save_filmstrip(name, &frames);
	woke
}

/// 1. Page travel (`travel.rs`) and tab sliding markers (`fill.rs` on top bar & space tabs).
#[test]
fn page_travel_and_tab_slide_wake_progress_and_rest() {
	let linear = Place::Space { id: "spc_lin".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1200.), px(720.)), |_| progress_full(clock::now_ms()), linear.clone());
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a space's page must open at rest");

	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Space { id: FULL.into(), page: SpacePage::Progress }, cx)));
	draw_now(&mut cx, window);
	let woke = film_steps(&mut cx, window, None, [144, 144, 192], "filmstrip-page-travel");
	assert!(woke >= 6, "420 ms page travel must wake frames on its own (got {woke})");
	// Allow the 420 ms page travel and the staggered Progress meters to finish.
	step_requested(&mut cx, window, 800);
	check_basic_rules(&mut cx, window, "page travel settled");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "page travel must rest at 0 frames");

	let tab = super::reach_tab(&mut cx, window, ctl("nav", "space-spc_lin"));
	cx.update_window(window, |_, w, cx| w.click(tab, cx)).unwrap();
	draw_now(&mut cx, window);
	let tab_woke = film_steps(&mut cx, window, Some((0., 0., 1160., 128.)), [80, 80, 140], "filmstrip-tab-slide");
	assert!(tab_woke >= 4, "tab marker slide must wake frames via redraw_next_frame (got {tab_woke})");
	step_requested(&mut cx, window, 450);
	check_basic_rules(&mut cx, window, "tab slide settled");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "tab slide must rest at 0 frames");

	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	// Allow the 420 ms page travel, and the tabs, which the sidebar leaving moves along the bar, on
	// the Zen spring to settle.
	step_requested(&mut cx, window, 800);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Settings must rest at 0 frames");
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Space { id: FULL.into(), page: SpacePage::Progress }, cx)));
	// The window's tint glides to the space's color for 600 ms.
	step_requested(&mut cx, window, 700);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "returning from Settings must rest at 0 frames");

	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| frame.update(cx, |f, cx| f.go(linear, cx)));
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 150);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced motion page switch must ask 0 frames");
}

struct FoldProbe {
	open: bool,
	clicks: Rc<Cell<usize>>,
}

impl Render for FoldProbe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let entity = cx.entity();
		let clicks = self.clicks.clone();
		let (page_bg, sheet_bg, t1, t2) = {
			let t = &cx.look().tokens;
			(t.surface.page, t.surface.sheet, t.text.one, t.text.two)
		};
		let body = v_flex()
			.w_full()
			.p(px(12.))
			.gap(px(8.))
			.bg(sheet_bg)
			.child(keys::plain("probe", "inner-btn", "Open notes", cx).on_click(move |_, _, _| clicks.set(clicks.get() + 1)))
			.child(Words::new("Lecture 1 — Eigenvectors and spectral decomposition", Role::Body, t1).named("probe", "r1"))
			.child(Words::new("Lecture 2 — Singular value decomposition", Role::Body, t2).named("probe", "r2"));
		let f = fold(
			FoldSpec { page: "probe", thing: "sec".into(), motion_key: "qa:fold".into(), title: "Week 4 notes".into(), count: Some("2 files".into()), open: self.open, card: false },
			body,
			move |_, _, cx| entity.update(cx, |p, cx| { p.open = !p.open; cx.notify(); }),
			window,
			cx,
		);
		v_flex().size_full().p(px(20.)).bg(page_bg).child(f)
	}
}

/// 2. Fold / `glide_open`: expands without frame-0 flash, curtains over real content on collapse,
///    blocks clicks inside while closing (`inert`), rests at 0 frames, and snaps on reduce_motion.
#[test]
fn fold_glide_expands_collapses_over_content_blocks_exiting_clicks_and_rests() {
	let mut cx = headless::context();
	let clicks = Rc::new(Cell::new(0usize));
	let c = clicks.clone();
	let (window, view) = headless::open(&mut cx, size(px(520.), px(260.)), |_, cx| cx.new(|_| FoldProbe { open: false, clicks: c }));
	cx.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
	let gid = ElementId::Name("glide:qa:fold".into());
	let height = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, w, _| f32::from(w.find(gid.clone()).bounds().size.height)).unwrap();
	assert!(height(&mut cx) < 1. && frames_asked_at_rest(&mut cx, window) == 0);

	let mut frames = Vec::new();
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	cx.update_window(window, |_, w, cx| w.click(ctl("probe", "sec"), cx)).unwrap();
	draw_now(&mut cx, window);
	assert!(height(&mut cx) < 1., "newly opened fold must not flash full height before gliding");
	let mut woke = step_requested(&mut cx, window, 80);
	let mid = height(&mut cx);
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	woke += step_requested(&mut cx, window, 80);
	let late = height(&mut cx);
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	woke += step_requested(&mut cx, window, 160);
	let full = height(&mut cx);
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	assert!(woke >= 4 && mid > 2. && late >= mid && full > 80., "fold expand: 0 -> {mid} -> {late} -> {full}");
	save_filmstrip("filmstrip-fold-glide", &frames);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update_window(window, |_, w, cx| w.click(ctl("probe", "inner-btn"), cx)).unwrap();
	assert_eq!(clicks.get(), 1);
	cx.update_window(window, |_, w, cx| w.click(ctl("probe", "sec"), cx)).unwrap();
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 64);
	let mid_close = height(&mut cx);
	let has_btn = cx.update_window(window, |_, w, _| w.try_find(ctl("probe", "inner-btn")).is_some()).unwrap();
	assert!(mid_close > 10. && mid_close < full && has_btn, "collapsing fold must curtain over real content");
	cx.update_window(window, |_, w, cx| w.click(ctl("probe", "inner-btn"), cx)).unwrap();
	assert_eq!(clicks.get(), 1, "button inside collapsing fold must NOT accept clicks");
	step_requested(&mut cx, window, 260);
	assert!(height(&mut cx) < 1. && frames_asked_at_rest(&mut cx, window) == 0);

	cx.update_window(window, |_, w, cx| w.pointer_move(point(px(1.), px(1.)), None, cx)).unwrap();
	step_requested(&mut cx, window, 120);
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| view.update(cx, |p, cx| { p.open = true; cx.notify(); }));
	draw_now(&mut cx, window);
	let rm_h = height(&mut cx);
	let rm_asked = frames_asked_at_rest(&mut cx, window);
	assert!((rm_h - full).abs() < 1. && rm_asked == 0, "reduced motion fold: h={rm_h} vs {full}, asked={rm_asked}");
}

struct RiseProbe(Option<Moment>);

impl Render for RiseProbe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let (page_bg, r_key, right, on_main) = {
			let t = &cx.look().tokens;
			(t.surface.page, t.radius.key, t.status.right, t.text.on_main)
		};
		let verdict = div().id(reg("probe:verdict")).w(px(140.)).h(px(36.)).rounded(r_key).bg(right).flex().items_center().justify_center()
			.child(Words::new("Right", Role::MainKey, on_main).named("probe", "verdict-txt"));
		v_flex().size_full().p(px(24.)).bg(page_bg).child(rise_since(verdict, self.0, window, cx))
	}
}

/// 3. `rise_since`: a part that just came starts 4 pt low and unseen, rises to its place without
///    a step, and rests; under Reduce Motion it is in place at once and fades in briefly.
#[test]
fn a_part_that_comes_rises_smoothly_from_its_first_frame_and_rests() {
	let mut cx = headless::context();
	let came = cx.update(|cx| Moment::now(cx));
	let (window, _) = headless::open(&mut cx, size(px(380.), px(120.)), |_, cx| cx.new(|_| RiseProbe(Some(came))));
	draw_now(&mut cx, window);
	// The chip's words rise with it.
	let verdict = ElementId::Name("txt:probe:verdict-txt".into());
	let top = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, w, _| f32::from(w.find(verdict.clone()).bounds().top())).unwrap();
	let mut frames = Vec::new();
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	let mut tops = vec![top(&mut cx)];
	// The rise lasts 0.24 s: sixteen frames at 60 a second see it whole.
	for _ in 0..16 {
		step_requested(&mut cx, window, 16);
		tops.push(top(&mut cx));
		if tops.len() % 4 == 0 && let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	}
	save_filmstrip("filmstrip-rise", &frames);
	let (first, last) = (tops[0], tops[tops.len() - 1]);
	assert!((first - last - 4.).abs() < 0.25, "the part must start 4 pt low and reach its place: {tops:?}");
	// No frame at 60 a second carries it half its rise, so it never jumps.
	assert!(tops.windows(2).all(|pair| pair[1] <= pair[0] && pair[0] - pair[1] < 2.), "the rise must never jump or sink: {tops:?}");
	check_basic_rules(&mut cx, window, "rise settled");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	let mut rcx = headless::context();
	rcx.update(|cx| cx.set_reduce_motion(true));
	let now = rcx.update(|cx| Moment::now(cx));
	let (rw, _) = headless::open(&mut rcx, size(px(380.), px(120.)), |_, cx| cx.new(|_| RiseProbe(Some(now))));
	rcx.update_window(rw, |_, w, cx| w.render_frame(cx)).unwrap();
	let placed = rcx.update_window(rw, |_, w, _| f32::from(w.find(verdict.clone()).bounds().top())).unwrap();
	assert_eq!(placed, last, "under Reduce Motion the part must be in its place on its first frame");
	step_requested(&mut rcx, rw, 120);
	assert_eq!(frames_asked_at_rest(&mut rcx, rw), 0, "under Reduce Motion the fade must end within 0.1 s");
}

struct ListAndErrorProbe {
	moment: Moment,
	input: gpui_kit::Entity<InputState>,
	err: Option<SharedString>,
}

impl Render for ListAndErrorProbe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let (page_bg, sheet_bg, r_row, t1) = {
			let t = &cx.look().tokens;
			(t.surface.page, t.surface.sheet, t.radius.row, t.text.one)
		};
		let rows: Vec<_> = ["Step 1: Read notes", "Step 2: Check proof", "Step 3: Build map", "Step 4: Summarize"]
			.into_iter().enumerate()
			.map(|(i, s)| div().id(reg(&format!("probe:step-{i}"))).w_full().px(px(10.)).py(px(6.)).rounded(r_row).bg(sheet_bg)
				.child(Words::new(s, Role::Ui, t1).named("probe", &format!("st-{i}"))).test_support().into_any_element())
			.collect();
		let risen = v_flex().w_full().gap(px(6.)).children(rise_list(Some(self.moment), rows, window, cx));
		let fld = field("probe", "code", &self.input, self.err.clone(), window, cx);
		let load_err = error_line("probe", "load", "Couldn't load study notes.", |_, _| {}, window, cx);
		v_flex().size_full().p(px(20.)).gap(px(14.)).bg(page_bg).child(risen).child(fld).child(load_err)
	}
}

/// 4. `rise_list` + `error_line` + `field_error`: rows rising one after another, 4 px rise-in, last-word fade-out.
#[test]
fn rise_list_and_error_line_rise_fade_and_rest() {
	let mut cx = headless::context();
	let (window, view) = headless::open(&mut cx, size(px(480.), px(420.)), |w, cx| {
		let input = cx.new(|cx| InputState::new(w, cx).placeholder("Course code"));
		let moment = Moment::now(cx);
		cx.new(|_| ListAndErrorProbe { moment, input, err: None })
	});
	draw_now(&mut cx, window);
	let mut frames = Vec::new();
	if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }

	cx.update(|cx| view.update(cx, |p, cx| { p.err = Some("Enter a course code.".into()); cx.notify(); }));
	draw_now(&mut cx, window);
	let err_id = ElementId::Name("txt:probe:code-error".into());
	let start_y = cx.update_window(window, |_, w, _| f32::from(w.find(err_id.clone()).bounds().top())).unwrap();
	// The last of the four rows starts 90 ms in and is at rest 240 ms later.
	for dt in [48u64, 64, 128, 96] {
		step_requested(&mut cx, window, dt);
		if let Some(f) = snap(&mut cx, window, None) { frames.push(f); }
	}
	let end_y = cx.update_window(window, |_, w, _| f32::from(w.find(err_id.clone()).bounds().top())).unwrap();
	assert!((start_y - end_y - 4.).abs() < 0.75, "field error must rise 4 px (start={start_y}, end={end_y})");
	save_filmstrip("filmstrip-error-and-list", &frames);
	check_basic_rules(&mut cx, window, "rise_list and error_line settled");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update(|cx| view.update(cx, |p, cx| { p.err = None; cx.notify(); }));
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 48);
	assert!(cx.update_window(window, |_, w, _| w.try_find(err_id.clone()).is_some()).unwrap(), "error must hold last words during fade-out");
	step_requested(&mut cx, window, 160);
	assert!(cx.update_window(window, |_, w, _| w.try_find(err_id).is_none()).unwrap(), "error must unmount after fade-out");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// 5. Hanging menu and the teacher's sheet: enter/exit wake cleanly, exiting menu blocks clicks
///    (`inert`), reduced-motion hanging close keeps height while fading, and the teacher's sheet
///    never squishes while it drops.
#[test]
fn popup_menu_and_teachers_sheet_enter_exit_inert_and_no_squish() {
	let probability = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1100.), px(640.)), |_| views::with_data(clock::now_ms()), probability.clone());
	settle(&mut cx, window);
	cx.update_window(window, |_, w, cx| w.click(ctl("nav", "app"), cx)).unwrap();
	draw_now(&mut cx, window);
	film_steps(&mut cx, window, Some((760., 0., 340., 360.)), [112, 112, 160], "filmstrip-hanging-menu");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update_window(window, |_, w, cx| w.press("escape", cx)).unwrap();
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 32);
	if cx.update_window(window, |_, w, _| w.try_find(ctl("menu", "settings")).is_some()).unwrap() {
		cx.update_window(window, |_, w, cx| w.click(ctl("menu", "settings"), cx)).unwrap();
		assert_eq!(cx.update(|cx| frame.read(cx).place().clone()), probability, "exiting menu must NOT accept clicks");
	}
	step_requested(&mut cx, window, 250);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, w, cx| w.click(ctl("nav", "app"), cx)).unwrap();
	step_requested(&mut cx, window, 160);
	let open_h = cx.update_window(window, |_, w, _| f32::from(w.find(reg("menu:app-menu")).bounds().size.height)).unwrap();
	cx.update_window(window, |_, w, cx| w.press("escape", cx)).unwrap();
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 32);
	let fade_h = cx.update_window(window, |_, w, _| f32::from(w.find(reg("menu:app-menu")).bounds().size.height)).unwrap();
	assert!((fade_h - open_h).abs() < 1., "reduced-motion hanging close must keep full height while fading");
	step_requested(&mut cx, window, 250);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	let (mut cx, window, _) = open_in(size(px(1200.), px(720.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	super::tab_to(&mut cx, window, &ctl("nav", "teacher"));
	cx.update_window(window, |_, w, cx| w.press("enter", cx)).unwrap();
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 64);
	// The card drawn is the sheet's clip; what it holds keeps its place and size, so it is cut, never squeezed.
	let drawn = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, w, _| ["txt:teacher:head", "txt:teacher:follow-name"].map(|words| w.find(ElementId::Name(words.into())).bounds()).into_iter().chain([w.find(reg("sheet:teacher")).bounds()]).collect::<Vec<_>>()).unwrap()
	};
	let mid = drawn(&mut cx);
	step_requested(&mut cx, window, 260);
	let rest = drawn(&mut cx);
	assert!(mid[2].size.height < rest[2].size.height - px(1.), "the teacher's sheet is {:?} tall mid-way, not on its way to {:?}", mid[2].size.height, rest[2].size.height);
	assert_eq!(mid[..2], rest[..2], "the teacher's sheet squeezes what it holds while it drops");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

/// 6. Graph slip: enter travel, Topic -> Fact height glide on swap, inert clicks on exit, 0 frames at rest.
#[test]
fn graph_slip_enters_swaps_blocks_exiting_clicks_and_rests() {
	let (mut cx, window, frame) = open_in(size(px(1200.), px(760.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Graph });
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	cx.update(|cx| graph.update(cx, |g, cx| g.set_fixture(Some(FULL.into()), populated_graph_fixture(), cx)));
	settle(&mut cx, window);
	step_requested(&mut cx, window, 960);
	let (tid, fid) = cx.update(|cx| {
		let data = graph.read(cx).data.ready().unwrap();
		(data.topics[0].id.clone(), data.facts[0].id.clone())
	});
	cx.update(|cx| graph.update(cx, |g, cx| g.pick_topic(Some(tid), cx)));
	draw_now(&mut cx, window);
	film_steps(&mut cx, window, Some((0., 360., 1160., 400.)), [112, 112, 160], "filmstrip-graph-slip");
	// Allow the foot's Whole space key entering on the Zen spring, and its counts sliding up on it, to settle too (the counts start once the camera's flight ends).
	step_requested(&mut cx, window, 500);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update(|cx| graph.update(cx, |g, cx| g.pick_fact(fid, cx)));
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 320);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

	cx.update(|cx| graph.update(cx, |g, cx| g.close_panel(cx)));
	draw_now(&mut cx, window);
	step_requested(&mut cx, window, 16);
	// The click lands on the leaving slip itself: its Study key's middle is still above the slip's
	// clipped edge, so the foot bar's keys under that edge are not what it presses.
	let (study, foot) = cx.update_window(window, |_, w, _| (w.try_find(ctl("graph", "study-fact")).map(|f| f.bounds()), w.try_find(reg("graph:foot")).map(|f| f.bounds()))).unwrap();
	let (study, foot) = (study.expect("the leaving slip shows its Study key"), foot.expect("the Graph has its foot bar"));
	assert!(study.center().y < foot.top(), "the click must land on the leaving slip, not on the foot bar under its edge");
	let camera_bound = cx.update(|cx| graph.read(cx).flight.as_ref().map(|f| f.to));
	cx.update_window(window, |_, w, cx| w.click(ctl("graph", "study-fact"), cx)).unwrap();
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::Space { page: SpacePage::Graph, .. }), "exiting Graph slip must NOT accept clicks");
	assert_eq!(cx.update(|cx| graph.read(cx).flight.as_ref().map(|f| f.to)), camera_bound, "a click on the leaving slip must not move the picture under it");
	// Allow the 300 ms camera flight back to whole space plus the foot's Whole space key leaving on the Zen spring (<= 600 ms) to settle.
	step_requested(&mut cx, window, 900);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}
