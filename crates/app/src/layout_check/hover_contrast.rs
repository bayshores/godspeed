//! Headless pointer-hover and open-state pixel contrast checks across Dark Graphite and Paper Light.
//!
//! Moves a real pointer over interactive controls, advances the motion clock past the 110 ms hover
//! transition, captures rendered frames via `headless::picture`, and verifies:
//! - Lit top-bar tabs, crumbs, and `⋮` triggers (hovered and open-menu `selected`) lift smoothly
//!   without dark-on-dark inversion and hold >= 4.5:1 WCAG contrast against their foreground ink.
//! - Long lesson title crumbs show a clamped `bar-tip:card` tooltip strictly below the top bar.
//! - Floating pop-up rows/buttons (`Ideas`, `overdue-notice`, `notice` close `×`) lift brighter
//!   than `floating_popup_fill()` on both themes.
//! - Space Files `filter-clear` `×` visibly changes against the `surface.hover` filter well.
//! - Space-colored `Main` buttons brighten on hover across all 8 space colors on Dark and Paper.
//!
//! Set `GS_HOVER_SHOTS_DIR=/path/to/dir` to export full and zoomed PNGs for visual inspection.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Context, ElementId, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Point, Render, SharedString, div, point, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::contracts::chat::ChatKind;
use gs_core::spaces::today_note::local_day;
use gs_json::json;
use image::{Rgba, RgbaImage};

use super::lesson_fixture::{self, CHAT_ID};
use super::{HEIGHT, apply_paper, click_and_settle, max_channel_diff, open_in, sample_pixel, screens_cheat_sheet, screens_mock, screens_one_window, settle, views};
use crate::headless::{self, Picture};
use crate::kit::keys;
use crate::kit::notice::NoticeSpec;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::contrast_ratio;
use crate::pages::ask::AskFixture;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SessionSummary};
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;

const CORAL_INDEX: usize = 3;
const LONG_LESSON_TITLE: &str = "Prepare for Exam 3: memory allocators, malloc implementation, coalescing, and free lists";

fn rgb_of(pixel: Rgba<u8>) -> [f64; 3] {
	[f64::from(pixel.0[0]) / 255.0, f64::from(pixel.0[1]) / 255.0, f64::from(pixel.0[2]) / 255.0]
}

fn to_linear(c: f64) -> f64 {
	if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn pixel_luminance(pixel: Rgba<u8>) -> f64 {
	let [r, g, b] = rgb_of(pixel);
	0.2126 * to_linear(r) + 0.7152 * to_linear(g) + 0.0722 * to_linear(b)
}

fn pixel_contrast(a: Rgba<u8>, b: Rgba<u8>) -> f64 {
	contrast_ratio(rgb_of(a), rgb_of(b))
}

fn hover_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
	})
	.unwrap();
	for _ in 0..14 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
}

fn unhover(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	hover_at(cx, window, point(px(2.), px(HEIGHT - 4.)));
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// Samples background pixels along the top/bottom inset edges of `bounds` (avoiding centered text
/// and glyphs) and returns the median-luminance pixel.
fn bg_pixel(picture: &Picture, bounds: Bounds<Pixels>) -> Rgba<u8> {
	let w = f32::from(bounds.size.width);
	let inset_x = if w >= 24. { 6. } else { 3. };
	let pts = [
		(bounds.left() + px(inset_x), bounds.top() + px(2.5)),
		(bounds.center().x, bounds.top() + px(2.5)),
		(bounds.right() - px(inset_x), bounds.top() + px(2.5)),
		(bounds.left() + px(inset_x), bounds.bottom() - px(3.)),
		(bounds.center().x, bounds.bottom() - px(3.)),
		(bounds.right() - px(inset_x), bounds.bottom() - px(3.)),
	];
	let mut samples: Vec<Rgba<u8>> = pts.into_iter().map(|(x, y)| sample_pixel(picture, x, y)).collect();
	samples.sort_by(|a, b| pixel_luminance(*a).total_cmp(&pixel_luminance(*b)));
	samples[samples.len() / 2]
}

fn save_shot(picture: &Picture, name: &str, crop: Option<Bounds<Pixels>>) {
	let Some(dir) = std::env::var_os("GS_HOVER_SHOTS_DIR") else {
		return;
	};
	let dir = PathBuf::from(dir);
	std::fs::create_dir_all(&dir).expect("create GS_HOVER_SHOTS_DIR");
	picture.image.save(dir.join(format!("{name}.png"))).expect("save hover screenshot");
	let Some(region) = crop else {
		return;
	};
	let to_px = |v: Pixels| (f32::from(v) * picture.scale).round().max(0.) as u32;
	let x0 = to_px(region.left()).min(picture.image.width().saturating_sub(1));
	let y0 = to_px(region.top()).min(picture.image.height().saturating_sub(1));
	let x1 = to_px(region.right()).min(picture.image.width()).max(x0 + 1);
	let y1 = to_px(region.bottom()).min(picture.image.height()).max(y0 + 1);
	let (cw, ch) = (x1 - x0, y1 - y0);
	let mut zoomed = RgbaImage::new(cw * 2, ch * 2);
	for y in 0..ch {
		for x in 0..cw {
			let p = *picture.image.get_pixel(x0 + x, y0 + y);
			for dy in 0..2 {
				for dx in 0..2 {
					zoomed.put_pixel(x * 2 + dx, y * 2 + dy, p);
				}
			}
		}
	}
	zoomed.save(dir.join(format!("{name}-zoom.png"))).expect("save zoomed hover screenshot");
}

fn top_bar_crop(width: f32, height: f32) -> Bounds<Pixels> {
	Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)))
}

fn coral_snapshot(now: i64, multi_overdue: bool) -> Snapshot {
	let mut snap = views::with_data(now);
	if let Read::Ready(spaces) = &mut snap.spaces
		&& let Some(first) = spaces.first_mut()
	{
		first.name = "CSE 29".into();
		first.color_index = CORAL_INDEX;
	}
	if multi_overdue {
		let day = |offset: i64| local_day(now + offset * DAY_MS);
		let open = [
			json!({ "id": "dl_ps3", "spaceId": "spc_prob", "spaceName": "CSE 29", "name": "Problem set 3", "kind": "homework", "date": day(-3) }),
			json!({ "id": "dl_ps4", "spaceId": "spc_prob", "spaceName": "CSE 29", "name": "Problem set 4", "kind": "homework", "date": day(-2) }),
			json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "CSE 29", "name": "Midterm 2", "kind": "exam", "date": day(3) }),
		];
		snap.deadlines = Read::Ready(Deadlines::from_lists(&open, &[], &[]));
	}
	snap
}

fn coral_files_snapshot(now: i64) -> Snapshot {
	let mut snap = screens_one_window::one_window_snapshot(now, 0, false, false);
	if let Read::Ready(spaces) = &mut snap.spaces
		&& let Some(first) = spaces.first_mut()
	{
		first.name = "CSE 29".into();
		first.color_index = CORAL_INDEX;
	}
	snap
}

fn talk_fixture(id: &str, title: &str, space_id: Option<&str>, now: i64) -> AskFixture {
	AskFixture {
		chats: vec![SessionSummary {
			id: id.into(),
			title: title.into(),
			kind: ChatKind::Talk,
			updated_at: now - 60_000,
			agent: Some("claude".into()),
			model: Some("default".into()),
			space_id: space_id.map(Into::into),
			running: false,
			asking: false,
		}],
		active_id: Some(id.into()),
		active: Some(AskChatLoad {
			title: title.into(),
			space_id: space_id.map(Into::into),
			model: Some("default".into()),
			effort: None,
			lines: Vec::new(),
			asks_date: false,
			running: false,
			failure: None,
			desk: AskDesk::default(),
		}),
		models: views::sample_agent_models().models,
		health: AgentHealthSummary::default(),
		earlier: Vec::new(),
	}
}

/// Asserts that `active_px` visibly lifts brighter than `rest_px` and meets >= 4.5:1 WCAG contrast
/// against `ink_px`.
fn assert_lit_contrast(rest_px: Rgba<u8>, active_px: Rgba<u8>, ink_px: Rgba<u8>, min_delta: u8, label: &str) {
	let rest_lum = pixel_luminance(rest_px);
	let active_lum = pixel_luminance(active_px);
	let delta = max_channel_diff(rest_px, active_px);
	let ratio = pixel_contrast(ink_px, active_px);
	assert!(
		active_lum > rest_lum,
		"{label}: expected brighter lift over rest, got rest={:?} (lum={rest_lum:.4}) -> active={:?} (lum={active_lum:.4})",
		rest_px.0,
		active_px.0,
	);
	assert!(delta >= min_delta, "{label}: hover/open change too faint (delta={delta} < {min_delta}): rest={:?}, active={:?}", rest_px.0, active_px.0);
	assert!(ratio >= 4.5, "{label}: WCAG contrast {ratio:.2}:1 < 4.5:1 (bg={:?}, ink={:?})", active_px.0, ink_px.0);
}

fn check_coral_lesson_bar(paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_snapshot(now, false), Place::SavedLesson(CHAT_ID.into()));
	if paper {
		apply_paper(&mut cx, window);
	}
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	let mut record = lesson_fixture::arrival_record();
	record.title = SharedString::from(LONG_LESSON_TITLE);
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-rest-{theme}"));
	let (tab_b, title_b, more_b, bar_b) = (
		bounds_of(&mut cx, window, ctl("nav", "space-spc_prob")),
		bounds_of(&mut cx, window, ctl("head", "title")),
		bounds_of(&mut cx, window, ctl("head", "more")),
		bounds_of(&mut cx, window, reg("top-bar")),
	);
	let (tab_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, tab_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

	hover_at(&mut cx, window, tab_b.center());
	let tab_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-space-tab-{theme}"));
	assert_lit_contrast(tab_rest, bg_pixel(&tab_pic, tab_b), ink_px, 10, &format!("{theme} coral lesson space tab hover"));
	save_shot(&tab_pic, &format!("01-coral-lesson-space-tab-{theme}"), Some(top_bar_crop(760., 76.)));

	// Hover long lesson title crumb and wait 2 s so the anchored bar tooltip renders too.
	hover_at(&mut cx, window, title_b.center());
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let title_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-title-{theme}"));
	assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, &format!("{theme} coral lesson title crumb hover"));
	let tip_bounds = cx
		.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).map(|el| el.bounds()))
		.unwrap()
		.unwrap_or_else(|| panic!("{theme}: hovering ctl:head:title did not render bar-tip:card"));
	assert!(tip_bounds.top() >= bar_b.bottom(), "{theme}: lesson title tooltip {tip_bounds:?} overlapped top bar {bar_b:?}");
	assert!(tip_bounds.left() >= px(0.) && tip_bounds.right() <= px(1440.), "{theme}: lesson title tooltip clipped viewport: {tip_bounds:?}");
	save_shot(&title_pic, &format!("02-coral-lesson-title-hover-tip-{theme}"), Some(top_bar_crop(820., 160.)));

	hover_at(&mut cx, window, more_b.center());
	let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-more-hover-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, &format!("{theme} coral lesson more hover"));
	save_shot(&more_hover_pic, &format!("03-coral-lesson-more-hover-{theme}"), Some(top_bar_crop(760., 76.)));

	click_and_settle(&mut cx, window, ctl("head", "more"));
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "{theme}: lesson-more menu did not open");
	let more_open_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-more-open-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, &format!("{theme} coral lesson more open"));
	save_shot(&more_open_pic, &format!("04-coral-lesson-more-open-{theme}"), Some(top_bar_crop(860., 360.)));
}

fn check_coral_talk_bar(paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_snapshot(now, false), Place::Study("talk_cse29".into()));
	if paper {
		apply_paper(&mut cx, window);
	}
	let fixture = talk_fixture("talk_cse29", "Explain malloc coalescing", Some("spc_prob"), now);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |p, cx| p.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-coral-talk-rest-{theme}"));
	let (title_b, more_b) = (bounds_of(&mut cx, window, ctl("head", "title")), bounds_of(&mut cx, window, ctl("head", "more")));
	let (title_rest, more_rest) = (bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

	hover_at(&mut cx, window, title_b.center());
	let title_pic = headless::picture(&mut cx, window, &format!("hover-coral-talk-title-{theme}"));
	assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, &format!("{theme} coral talk title hover"));

	hover_at(&mut cx, window, more_b.center());
	let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-coral-talk-more-hover-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, &format!("{theme} coral talk more hover"));

	click_and_settle(&mut cx, window, ctl("head", "more"));
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:study-chat-more")).is_some()).unwrap(), "{theme}: talk-more menu did not open");
	let more_open_pic = headless::picture(&mut cx, window, &format!("hover-coral-talk-more-open-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, &format!("{theme} coral talk more open"));
	save_shot(&more_open_pic, &format!("05-coral-talk-more-open-{theme}"), Some(top_bar_crop(760., 240.)));
}

#[test]
fn lit_coral_space_lesson_and_talk_crumbs_keep_contrast_and_clamped_tooltip() {
	for (paper, theme) in [(false, "dark"), (true, "paper")] {
		check_coral_lesson_bar(paper, theme);
		check_coral_talk_bar(paper, theme);
	}
}

fn check_lit_space_more(paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, _frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_snapshot(now, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	if paper {
		apply_paper(&mut cx, window);
	}
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let more_id = ctl("nav", "space-more-spc_prob");
	let more_b = bounds_of(&mut cx, window, more_id.clone());
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-more-rest-{theme}"));
	let rest_px = bg_pixel(&rest_pic, more_b);

	hover_at(&mut cx, window, more_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-space-more-hover-{theme}"));
	assert_lit_contrast(rest_px, bg_pixel(&hover_pic, more_b), ink_px, 10, &format!("{theme} space-more hover"));
	save_shot(&hover_pic, &format!("06-space-more-hover-{theme}"), Some(top_bar_crop(520., 76.)));

	click_and_settle(&mut cx, window, more_id);
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:space-more:spc_prob")).is_some()).unwrap(), "{theme}: space-more menu did not open");
	let open_pic = headless::picture(&mut cx, window, &format!("hover-space-more-open-{theme}"));
	assert_lit_contrast(rest_px, bg_pixel(&open_pic, more_b), ink_px, 14, &format!("{theme} space-more open"));
	save_shot(&open_pic, &format!("07-space-more-open-{theme}"), Some(top_bar_crop(520., 260.)));
}

fn check_home_unspaced_crumb(paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_snapshot(now, false), Place::Study("talk_loose".into()));
	if paper {
		apply_paper(&mut cx, window);
	}
	let fixture = talk_fixture("talk_loose", "Plan my finals week", None, now);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |p, cx| p.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.one));
	let min_delta = if paper { 8 } else { 12 };
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-rest-{theme}"));
	let (home_b, title_b, more_b) = (
		bounds_of(&mut cx, window, ctl("nav", "home")),
		bounds_of(&mut cx, window, ctl("head", "title")),
		bounds_of(&mut cx, window, ctl("head", "more")),
	);
	let (home_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, home_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

	hover_at(&mut cx, window, home_b.center());
	let home_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-tab-{theme}"));
	assert_lit_contrast(home_rest, bg_pixel(&home_pic, home_b), ink_px, min_delta, &format!("{theme} home crumb tab hover"));

	hover_at(&mut cx, window, title_b.center());
	let title_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-title-{theme}"));
	assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, min_delta, &format!("{theme} home crumb title hover"));
	save_shot(&title_pic, &format!("08-home-crumb-title-hover-{theme}"), Some(top_bar_crop(620., 76.)));

	hover_at(&mut cx, window, more_b.center());
	let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-more-hover-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, min_delta, &format!("{theme} home crumb more hover"));

	click_and_settle(&mut cx, window, ctl("head", "more"));
	unhover(&mut cx, window);
	let more_open_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-more-open-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, min_delta, &format!("{theme} home crumb more open"));
	save_shot(&more_open_pic, &format!("09-home-crumb-more-open-{theme}"), Some(top_bar_crop(620., 240.)));
}

#[test]
fn lit_space_more_and_home_unspaced_crumbs_keep_contrast_in_dark_and_paper() {
	for (paper, theme) in [(false, "dark"), (true, "paper")] {
		check_lit_space_more(paper, theme);
		check_home_unspaced_crumb(paper, theme);
	}
}

#[test]
fn cheat_sheet_and_mock_deadline_crumbs_lift_cleanly_on_hover() {
	for (paper, theme) in [(false, "dark"), (true, "paper")] {
		let now = clock::now_ms();
		// Cheat Sheet deadline crumb.
		{
			let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_snapshot(now, false), Place::CheatSheet("dl_mid".into()));
			if paper {
				apply_paper(&mut cx, window);
			}
			screens_cheat_sheet::prepare_studio(&mut cx, window, &frame);
			unhover(&mut cx, window);
			let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
			let crumb_b = bounds_of(&mut cx, window, ctl("cheat-sheet", "deadline-crumb"));
			let rest_pic = headless::picture(&mut cx, window, &format!("hover-sheet-crumb-rest-{theme}"));
			let rest_px = bg_pixel(&rest_pic, crumb_b);
			hover_at(&mut cx, window, crumb_b.center());
			let hover_pic = headless::picture(&mut cx, window, &format!("hover-sheet-crumb-hover-{theme}"));
			assert_lit_contrast(rest_px, bg_pixel(&hover_pic, crumb_b), ink_px, 10, &format!("{theme} cheat sheet deadline crumb hover"));
			save_shot(&hover_pic, &format!("10-cheat-sheet-crumb-hover-{theme}"), Some(top_bar_crop(620., 76.)));
		}

		// Mock deadline crumb.
		{
			let (mut cx, window, frame) = open_in(
				size(px(1440.), px(HEIGHT)),
				move |_| coral_snapshot(now, false),
				Place::Mock { space: "spc_prob".into(), mock: "mock_11223344".into() },
			);
			if paper {
				apply_paper(&mut cx, window);
			}
			screens_mock::prepare_running_text(&mut cx, window, &frame);
			unhover(&mut cx, window);
			let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
			let crumb_b = bounds_of(&mut cx, window, ctl("head", "mock-deadline"));
			let rest_pic = headless::picture(&mut cx, window, &format!("hover-mock-crumb-rest-{theme}"));
			let rest_px = bg_pixel(&rest_pic, crumb_b);
			hover_at(&mut cx, window, crumb_b.center());
			let hover_pic = headless::picture(&mut cx, window, &format!("hover-mock-crumb-hover-{theme}"));
			assert_lit_contrast(rest_px, bg_pixel(&hover_pic, crumb_b), ink_px, 10, &format!("{theme} mock deadline crumb hover"));
			save_shot(&hover_pic, &format!("11-mock-crumb-hover-{theme}"), Some(top_bar_crop(620., 76.)));
		}
	}
}

fn check_floating_popups(paper: bool, theme: &str) {
	let now = clock::now_ms();
	// 1. Ideas card row hover on Home.
	{
		let (mut cx, window, _frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_snapshot(now, false), Place::Home);
		if paper {
			apply_paper(&mut cx, window);
		}
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("home", "ideas"));
		unhover(&mut cx, window);
		let (card_px, ink_px) = cx.update(|cx| {
			let t = &cx.look().tokens;
			(headless::pixel_of(t.floating_popup_fill()), headless::pixel_of(t.bar.ink))
		});
		let row_b = bounds_of(&mut cx, window, ctl("home", "pop-idea-0-0"));
		let popup_b = bounds_of(&mut cx, window, reg("home:ideas-scroll"));
		hover_at(&mut cx, window, row_b.center());
		let pic = headless::picture(&mut cx, window, &format!("hover-ideas-row-{theme}"));
		assert_lit_contrast(card_px, bg_pixel(&pic, row_b), ink_px, 12, &format!("{theme} Ideas floating row hover"));
		save_shot(&pic, &format!("12-ideas-row-hover-{theme}"), Some(Bounds::new(point(popup_b.left() - px(24.), popup_b.top() - px(24.)), size(popup_b.size.width + px(48.), popup_b.size.height + px(48.)))));
	}

	// 2. Overdue notice row + Notice toast close `×` on Space.
	{
		let (mut cx, window, frame) = open_in(
			size(px(1440.), px(HEIGHT)),
			move |_| coral_snapshot(now, true),
			Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
		);
		if paper {
			apply_paper(&mut cx, window);
		}
		cx.update(|cx| {
			frame.update(cx, |f, cx| f.notify_notice(NoticeSpec { space_color: Some(CORAL_INDEX), words: "Synced CSE 29 files.".into(), error: false, undo: None }, cx));
		});
		settle(&mut cx, window);
		unhover(&mut cx, window);
		let (card_px, ink_px) = cx.update(|cx| {
			let t = &cx.look().tokens;
			(headless::pixel_of(t.floating_popup_fill()), headless::pixel_of(t.bar.ink))
		});
		let overdue_b = bounds_of(&mut cx, window, ctl("overdue-notice", "check-dl_ps4"));
		hover_at(&mut cx, window, overdue_b.center());
		let overdue_pic = headless::picture(&mut cx, window, &format!("hover-overdue-row-{theme}"));
		assert_lit_contrast(card_px, bg_pixel(&overdue_pic, overdue_b), ink_px, 12, &format!("{theme} overdue-notice check row hover"));
		let slot_b = bounds_of(&mut cx, window, reg("corner-slot"));
		let crop = Bounds::new(point(slot_b.left() - px(24.), slot_b.top() - px(20.)), size(slot_b.size.width + px(48.), slot_b.size.height + px(40.)));
		save_shot(&overdue_pic, &format!("13-overdue-row-hover-{theme}"), Some(crop));

		let close_b = bounds_of(&mut cx, window, ctl("notice", "close-1"));
		hover_at(&mut cx, window, close_b.center());
		let notice_pic = headless::picture(&mut cx, window, &format!("hover-notice-close-{theme}"));
		assert_lit_contrast(card_px, bg_pixel(&notice_pic, close_b), ink_px, 12, &format!("{theme} notice close × hover"));
		save_shot(&notice_pic, &format!("14-notice-close-hover-{theme}"), Some(crop));
	}
}

fn check_filter_clear(paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, _frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_files_snapshot(now),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	if paper {
		apply_paper(&mut cx, window);
	}
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("head", "find"));
	unhover(&mut cx, window);

	let clear_b = bounds_of(&mut cx, window, ctl("ow-files", "filter-clear"));
	let well_b = bounds_of(&mut cx, window, reg("ow-files:filter"));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-filter-clear-rest-{theme}"));
	let rest_px = bg_pixel(&rest_pic, clear_b);
	hover_at(&mut cx, window, clear_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-filter-clear-hover-{theme}"));
	let hover_px = bg_pixel(&hover_pic, clear_b);
	let delta = max_channel_diff(rest_px, hover_px);
	assert!(delta >= 12, "{theme} filter-clear × hover was invisible (delta={delta}): rest={:?}, hover={:?}", rest_px.0, hover_px.0);
	save_shot(&hover_pic, &format!("15-filter-clear-hover-{theme}"), Some(Bounds::new(point(well_b.left() - px(12.), well_b.top() - px(12.)), size(well_b.size.width + px(24.), well_b.size.height + px(24.)))));
}

fn check_all_eight_space_main_buttons(paper: bool, theme: &str) {
	struct PaletteProbe;
	impl Render for PaletteProbe {
		fn render(&mut self, _: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
			let bg = cx.look().tokens.surface.page;
			div()
				.size_full()
				.bg(bg)
				.p(px(24.))
				.flex()
				.flex_wrap()
				.gap(px(12.))
				.children((0..8).map(|idx| keys::space_main("probe", &format!("sp-{idx}"), "Study", idx, cx).on_click(|_, _, _| {})))
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(860.), px(160.)), |_, cx| cx.new(|_| PaletteProbe));
	if paper {
		apply_paper(&mut cx, window);
	}
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-main-rest-{theme}"));
	for idx in 0..8 {
		let b = bounds_of(&mut cx, window, ctl("probe", &format!("sp-{idx}")));
		let rest_px = bg_pixel(&rest_pic, b);
		hover_at(&mut cx, window, b.center());
		let pic = headless::picture(&mut cx, window, &format!("hover-space-main-{idx}-{theme}"));
		assert_lit_contrast(rest_px, bg_pixel(&pic, b), ink_px, 8, &format!("{theme} space_main color {idx} hover"));
		if idx == CORAL_INDEX {
			save_shot(&pic, &format!("16-space-main-coral-hover-{theme}"), None);
		}
	}
}

#[test]
fn floating_popups_filter_clear_and_space_main_buttons_hover_cleanly_in_dark_and_paper() {
	for (paper, theme) in [(false, "dark"), (true, "paper")] {
		check_floating_popups(paper, theme);
		check_filter_clear(paper, theme);
		check_all_eight_space_main_buttons(paper, theme);
	}
}
