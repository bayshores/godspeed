//! Headless pointer-hover, pressed, focus, and open-state pixel contrast checks across Dark
//! Graphite, Paper Light, Night (`#1b1b19`), Black (`#000000`), and ClampedMid (`#777777`).
//!
//! Moves a real pointer over interactive controls (and holds mouse-down / Tab focus for press and
//! focus checks), advances the motion clock past the 110 ms transition, captures rendered frames
//! via `headless::picture`, and verifies real rendered pixel contrast:
//! - All 8 space colors in lit top-bar tabs, crumbs, `⋮` triggers (hovered, open-menu `selected`,
//!   and keyboard-focused inset rings) lift cleanly, stay full bar height, and hold >= 4.5:1.
//! - Lit Home unspaced crumbs adapt to Dark/Night (bright lift) and Paper Light (dark ink tint,
//!   >= 7:1) and suppress tooltips when titles fit uncut.
//! - Truncated bar titles show a borderless clamped `bar-tip:card` tooltip strictly below the top
//!   bar from BOTH center and top-left padding edges (at 1440 px and 720 px), and uncut `Earlier`
//!   session rows show no tooltip.
//! - Coral `rename-field` + `bar-field-error` pill stay readable below the top bar on Dark/Paper.
//! - Floating pop-up controls (`Ideas`, `overdue-notice` muted text + action order, `notice` close
//!   `×` and error text, `space_check` Coral vs unspaced `Run check`/`Skip`, floating menu danger
//!   rows) stay readable above `floating_popup_fill()` and disabled actions never hover.
//! - Space Files `filter-clear` `×`, unspaced Mock active pill, `segmented` (`choice:mock-language`),
//!   Settings `surface.highlight` rows, Paper `featured-deadline` Coral banner, Graph `topic-tab`
//!   stepped corners, `.on_well()` secondary ink, primary/danger/unspaced row keys, Onboarding step
//!   badges, Plan approval checkboxes, and Lesson verdict chips all meet contrast and geometry rules.
//!
//! Set `GS_HOVER_SHOTS_DIR=/path/to/dir` to export full and zoomed PNGs for visual inspection.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
	Anchor, AnyWindowHandle, Bounds, Context, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Render, SharedString, div, point, px, size,
};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::session::practice_outcomes::Outcome;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::today_note::local_day;
use gs_core::spaces::work_weight::WeightTier;
use gs_json::json;
use image::{Rgba, RgbaImage};

use super::lesson_fixture::{self, CHAT_ID};
use super::{
	HEIGHT, click_and_settle, max_channel_diff, open_in, sample_pixel, screens_cheat_sheet, screens_graph, screens_mock, screens_one_window, screens_settings, screens_settings_agent, settle, tab_to, views,
};
use crate::derive::lesson::Verdict;
use crate::derive::space_dialog::SpaceCheckOffer;
use crate::headless::{self, Picture};
use crate::kit::keys;
use crate::kit::menu::{MenuItem, menu as floating_menu};
use crate::kit::notice::NoticeSpec;
use crate::kit::writing_row::{RowKey, space_row_key};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{AppearanceSpec, NIGHT_HEX, PAPER_HEX, contrast_ratio, luminance};
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonPage, Work};
use crate::pages::settings::SettingsSection;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::lesson_items::{AnsweredRecord, ConcludedRecord, RecordItem};

const CORAL_INDEX: usize = 3;
const BLACK_HEX: &str = "#000000";
const CLAMPED_MID_HEX: &str = "#777777";
const LONG_LESSON_TITLE: &str = "Prepare for Exam 3: memory allocators, malloc implementation, coalescing, and free lists";
const THREE_THEMES: [(Option<&str>, &str); 3] = [(None, "dark"), (Some(PAPER_HEX), "paper"), (Some(NIGHT_HEX), "night")];
const FIVE_THEMES: [(Option<&str>, &str); 5] = [
	(None, "dark"),
	(Some(PAPER_HEX), "paper"),
	(Some(NIGHT_HEX), "night"),
	(Some(BLACK_HEX), "black"),
	(Some(CLAMPED_MID_HEX), "mid"),
];

fn rgb_of(pixel: Rgba<u8>) -> [f64; 3] {
	[f64::from(pixel.0[0]) / 255.0, f64::from(pixel.0[1]) / 255.0, f64::from(pixel.0[2]) / 255.0]
}

fn pixel_luminance(pixel: Rgba<u8>) -> f64 {
	luminance(rgb_of(pixel))
}

fn pixel_contrast(a: Rgba<u8>, b: Rgba<u8>) -> f64 {
	contrast_ratio(rgb_of(a), rgb_of(b))
}

/// Scans rendered pixels inside `bounds` (inset by `inset` logical px) and returns the peak WCAG
/// contrast ratio against `bg_px`, catching real rendered glyph/icon contrast regressions.
fn fg_contrast_in(picture: &Picture, bounds: Bounds<Pixels>, bg_px: Rgba<u8>, inset: f32) -> f64 {
	let bg = rgb_of(bg_px);
	let x0 = (f32::from(bounds.left()) + inset).ceil() as i32;
	let x1 = (f32::from(bounds.right()) - inset).floor() as i32;
	let y0 = (f32::from(bounds.top()) + inset).ceil() as i32;
	let y1 = (f32::from(bounds.bottom()) - inset).floor() as i32;
	let mut peak = 0.0_f64;
	for y in y0..=y1 {
		for x in x0..=x1 {
			let r = contrast_ratio(rgb_of(sample_pixel(picture, px(x as f32), px(y as f32))), bg);
			if r > peak {
				peak = r;
			}
		}
	}
	peak
}

/// Scans rendered pixels strictly inside `bounds` (inset by `inset` logical px) and asserts peak
/// WCAG contrast against `bg_px`. Pass `0.0` for inner text-element bounds, or `>= 3.0..4.0` for
/// rounded containers/icon boxes so rounded corner cutouts never sample the outer surface.
fn assert_rendered_fg(picture: &Picture, bounds: Bounds<Pixels>, bg_px: Rgba<u8>, inset: f32, min_ratio: f64, label: &str) {
	let ratio = fg_contrast_in(picture, bounds, bg_px, inset);
	assert!(ratio >= min_ratio, "{label}: rendered foreground contrast {ratio:.2}:1 < {min_ratio:.1}:1 (bg={:?}, bounds={bounds:?})", bg_px.0);
}

fn apply_theme(cx: &mut HeadlessAppContext, window: AnyWindowHandle, bg: Option<&str>) {
	cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: bg.map(str::to_owned), ..Default::default() }, cx));
	settle(cx, window);
}

fn step_clock(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	for _ in 0..14 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
}

fn hover_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
	})
	.unwrap();
	step_clock(cx, window);
}

fn press_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	step_clock(cx, window);
}

fn release_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	step_clock(cx, window);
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

fn space_snapshot(now: i64, color_index: usize, multi_overdue: bool) -> Snapshot {
	let mut snap = views::with_data(now);
	if let Read::Ready(spaces) = &mut snap.spaces
		&& let Some(first) = spaces.first_mut()
	{
		first.name = "CSE 29".into();
		first.color_index = color_index;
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

/// Asserts that `active_px` visibly lifts brighter than `rest_px` and meets >= 4.5:1 WCAG contrast.
fn assert_lit_contrast(rest_px: Rgba<u8>, active_px: Rgba<u8>, ink_px: Rgba<u8>, min_delta: u8, label: &str) {
	let (rest_lum, active_lum) = (pixel_luminance(rest_px), pixel_luminance(active_px));
	let delta = max_channel_diff(rest_px, active_px);
	let ratio = pixel_contrast(ink_px, active_px);
	assert!(active_lum > rest_lum, "{label}: expected brighter lift over rest, got rest={:?} ({rest_lum:.4}) -> active={:?} ({active_lum:.4})", rest_px.0, active_px.0);
	assert!(delta >= min_delta, "{label}: hover/open change too faint (delta={delta} < {min_delta}): rest={:?}, active={:?}", rest_px.0, active_px.0);
	assert!(ratio >= 4.5, "{label}: WCAG contrast {ratio:.2}:1 < 4.5:1 (bg={:?}, ink={:?})", active_px.0, ink_px.0);
}

/// Asserts that a light-surface lit tab (Paper Home) tints subtly darker with dark ink while
/// keeping strong >= 7.0:1 WCAG contrast.
fn assert_tinted_contrast(rest_px: Rgba<u8>, active_px: Rgba<u8>, ink_px: Rgba<u8>, min_delta: u8, label: &str) {
	let (rest_lum, active_lum) = (pixel_luminance(rest_px), pixel_luminance(active_px));
	let delta = max_channel_diff(rest_px, active_px);
	let ratio = pixel_contrast(ink_px, active_px);
	assert!(active_lum < rest_lum, "{label}: expected subtle ink tint darker than light rest, got rest={:?} ({rest_lum:.4}) -> active={:?} ({active_lum:.4})", rest_px.0, active_px.0);
	assert!(delta >= min_delta, "{label}: Paper Home hover/open change too faint (delta={delta} < {min_delta}): rest={:?}, active={:?}", rest_px.0, active_px.0);
	assert!(ratio >= 7.0, "{label}: WCAG contrast {ratio:.2}:1 < 7.0:1 (bg={:?}, ink={:?})", active_px.0, ink_px.0);
}

fn check_bar_tip_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, pos: Point<Pixels>, bar_b: Bounds<Pixels>, win_w: f32, label: &str) -> Bounds<Pixels> {
	hover_at(cx, window, pos);
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let tip_b = cx
		.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).map(|el| el.bounds()))
		.unwrap()
		.unwrap_or_else(|| panic!("{label}: hovering truncated bar title did not render bar-tip:card"));
	assert!(tip_b.top() >= bar_b.bottom(), "{label}: bar tooltip {tip_b:?} overlapped top bar {bar_b:?}");
	assert!(tip_b.left() >= px(0.) && tip_b.right() <= px(win_w), "{label}: bar tooltip clipped viewport: {tip_b:?}");
	tip_b
}

fn check_rename_error_pill(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &gpui_kit::Entity<LessonPage>, bar_b: Bounds<Pixels>, theme: &str) {
	click_and_settle(cx, window, ctl("head", "title"));
	cx.update(|cx| page.update(cx, |p, cx| p.set_fixture_rename_error("Couldn't rename this lesson.", cx)));
	step_clock(cx, window);
	let pill_id = ElementId::Name("bar-field-error:head:rename-field".into());
	let pill_b = bounds_of(cx, window, pill_id);
	assert!(pill_b.top() >= bar_b.bottom(), "{theme}: rename error pill {pill_b:?} overlapped top bar {bar_b:?}");
	assert!(pill_b.left() >= px(0.) && pill_b.right() <= px(1440.), "{theme}: rename error pill clipped viewport: {pill_b:?}");
	let err_txt_b = bounds_of(cx, window, ElementId::Name("txt:head:rename-field-error".into()));
	let card_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.floating_popup_fill()));
	let pic = headless::picture(cx, window, &format!("hover-rename-error-pill-{theme}"));
	assert_rendered_fg(&pic, err_txt_b, card_px, 0.0, 4.5, &format!("{theme} rename-field error pill text"));
	if matches!(theme, "dark" | "paper") {
		save_shot(&pic, &format!("21-rename-error-pill-coral-{theme}"), Some(top_bar_crop(760., 130.)));
	}
	// Editing clears error; Esc closes cleanly.
	cx.update_window(window, |_, window, cx| window.input("x", cx)).unwrap();
	step_clock(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-field-error:head:rename-field".into())).is_none()).unwrap(), "{theme}: rename error pill did not clear on edit");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
}

fn check_bar_toggle_word(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str, theme: &str) {
	let id = ctl("head", thing);
	// Ensure active (`bar.active`) state before sampling rest/hover/press contrast.
	let bar_ink = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
	let bar_bg = cx.update(|cx| headless::pixel_of(cx.look().tokens.surface.bar));
	let btn_b = bounds_of(cx, window, id.clone());
	let txt_b = bounds_of(cx, window, ElementId::Name(format!("txt:head:{thing}").into()));
	unhover(cx, window);
	let initial = headless::picture(cx, window, &format!("bar-toggle-init-{thing}-{theme}"));
	let toggled_on = if max_channel_diff(bg_pixel(&initial, btn_b), bar_bg) < 8 {
		click_and_settle(cx, window, id.clone());
		unhover(cx, window);
		true
	} else {
		false
	};

	let rest_pic = headless::picture(cx, window, &format!("active-{thing}-bar-rest-{theme}"));
	let rest_bg = bg_pixel(&rest_pic, btn_b);
	assert!(pixel_contrast(bar_ink, rest_bg) >= 4.5, "{theme}: active {thing} bar word rest contrast < 4.5:1");
	assert_rendered_fg(&rest_pic, txt_b, rest_bg, 0.0, 4.5, &format!("{theme} active {thing} bar word rest fg"));

	hover_at(cx, window, btn_b.center());
	let hover_pic = headless::picture(cx, window, &format!("active-{thing}-bar-hover-{theme}"));
	let hover_bg = bg_pixel(&hover_pic, btn_b);
	assert!(pixel_contrast(bar_ink, hover_bg) >= 4.5, "{theme}: active {thing} bar word hover contrast < 4.5:1");
	assert_rendered_fg(&hover_pic, txt_b, hover_bg, 0.0, 4.5, &format!("{theme} active {thing} bar word hover fg"));

	press_at(cx, window, btn_b.center());
	let press_pic = headless::picture(cx, window, &format!("active-{thing}-bar-press-{theme}"));
	let press_bg = bg_pixel(&press_pic, btn_b);
	assert!(pixel_contrast(bar_ink, press_bg) >= 4.5, "{theme}: active {thing} bar word press contrast < 4.5:1");
	assert_rendered_fg(&press_pic, txt_b, press_bg, 0.0, 4.5, &format!("{theme} active {thing} bar word press fg"));
	release_at(cx, window, point(px(2.), px(HEIGHT - 4.)));
	if toggled_on {
		click_and_settle(cx, window, id);
	}
}

fn check_right_switcher_and_file_close(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>, theme: &str) {
	// Open a file in the right column so Plan, File, and Deadlines (3d) all appear in the switcher.
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file("spc_prob".into(), "f_l1".into(), 1, true, cx)));
	settle(cx, window);
	unhover(cx, window);

	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:switcher")).is_some()).unwrap(), "{theme}: right mode switcher missing");
	let pic = headless::picture(cx, window, &format!("hover-right-switcher-{theme}"));
	for (badge_id, label) in [
		("txt:ow-right:tab-plan-badge", "Plan badge"),
		("txt:ow-right:tab-deadlines-badge", "Deadlines 3d badge"),
	] {
		let b = bounds_of(cx, window, ElementId::Name(badge_id.into()));
		let pill_bg = sample_pixel(&pic, b.left() - px(3.), b.center().y);
		assert_rendered_fg(&pic, b, pill_bg, 0.0, 4.8, &format!("{theme} right switcher {label}"));
	}

	let close_b = bounds_of(cx, window, ctl("ow-right", "file-close"));
	let close_rest_bg = bg_pixel(&pic, close_b);
	assert_rendered_fg(&pic, close_b, close_rest_bg, 3.0, 4.5, &format!("{theme} right file-close × rest"));
	hover_at(cx, window, close_b.center());
	let hover_pic = headless::picture(cx, window, &format!("hover-right-file-close-{theme}"));
	let close_hover_bg = bg_pixel(&hover_pic, close_b);
	assert!(max_channel_diff(close_rest_bg, close_hover_bg) >= 8, "{theme}: right file-close × hover invisible");
	assert_rendered_fg(&hover_pic, close_b, close_hover_bg, 3.0, 4.5, &format!("{theme} right file-close × hover"));
}

fn check_coral_lesson_bar(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	// 1. Narrow 720 px: lit top-bar session_bar_crumb (ctl:head:title, ctl:head:more, bar-tip:card, full bar height).
	{
		let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson(CHAT_ID.into()));
		apply_theme(&mut cx, window, bg);
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.title = SharedString::from(LONG_LESSON_TITLE);
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
		let rest_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-narrow-rest-{theme}"));
		let (tab_b, title_b, more_b, bar_b) = (
			bounds_of(&mut cx, window, ctl("nav", "space-spc_prob")),
			bounds_of(&mut cx, window, ctl("head", "title")),
			bounds_of(&mut cx, window, ctl("head", "more")),
			bounds_of(&mut cx, window, reg("top-bar")),
		);
		assert!((f32::from(title_b.size.height) - f32::from(bar_b.size.height)).abs() < 0.5, "{theme}: narrow bar crumb must span full bar height");
		let (tab_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, tab_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

		hover_at(&mut cx, window, tab_b.center());
		let tab_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-space-tab-{theme}"));
		assert_lit_contrast(tab_rest, bg_pixel(&tab_pic, tab_b), ink_px, 10, &format!("{theme} narrow coral space tab hover"));

		let corner = point(title_b.left() + px(3.), title_b.top() + px(3.));
		check_bar_tip_at(&mut cx, window, corner, bar_b, 720., &format!("{theme} narrow top-left corner"));
		unhover(&mut cx, window);
		check_bar_tip_at(&mut cx, window, title_b.center(), bar_b, 720., &format!("{theme} narrow center"));
		let title_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-title-{theme}"));
		assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, &format!("{theme} narrow coral title crumb hover"));
		if theme == "dark" {
			save_shot(&title_pic, "19-narrow-720-tip-dark", Some(top_bar_crop(720., 180.)));
		}

		hover_at(&mut cx, window, more_b.center());
		let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-more-hover-{theme}"));
		assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, &format!("{theme} narrow coral more hover"));

		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "{theme}: narrow lesson-more menu did not open");
		let more_open_pic = headless::picture(&mut cx, window, &format!("hover-coral-lesson-more-open-{theme}"));
		assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, &format!("{theme} narrow coral more open"));

		let del_b = bounds_of(&mut cx, window, ctl("menu", "lesson-delete"));
		hover_at(&mut cx, window, del_b.center());
		let del_pic = headless::picture(&mut cx, window, &format!("hover-lesson-menu-danger-{theme}"));
		assert_rendered_fg(&del_pic, del_b, bg_pixel(&del_pic, del_b), 4.0, 4.5, &format!("{theme} hanging menu Delete row hover"));
	}

	// 2. Wide 1440 px: middle-sheet chat header, leading [◧ ⌘B] & trailing [◨ ⌘⌥B] bar.active contrast,
	// Right mode switcher badges (Plan + Deadlines 3d >= 4.8:1) & file-close ×.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_files_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
		apply_theme(&mut cx, window, bg);
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.title = SharedString::from(LONG_LESSON_TITLE);
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let (bar_b, head_b, title_b, more_b) = (
			bounds_of(&mut cx, window, reg("top-bar")),
			bounds_of(&mut cx, window, reg("lesson:sheet-head")),
			bounds_of(&mut cx, window, ctl("head", "title")),
			bounds_of(&mut cx, window, ctl("head", "more")),
		);
		assert!(head_b.top() >= bar_b.bottom(), "{theme}: wide sheet-head must sit below top bar");
		assert!(title_b.top() >= bar_b.bottom() && more_b.top() >= bar_b.bottom(), "{theme}: wide title & more belong in sheet-head");

		// Wide sheet-head More opens floating menu with readable danger Delete row.
		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "{theme}: wide lesson-more menu did not open");
		let del_b = bounds_of(&mut cx, window, ctl("menu", "lesson-delete"));
		hover_at(&mut cx, window, del_b.center());
		let del_pic = headless::picture(&mut cx, window, &format!("hover-wide-lesson-menu-danger-{theme}"));
		assert_rendered_fg(&del_pic, del_b, bg_pixel(&del_pic, del_b), 4.0, 4.5, &format!("{theme} wide sheet More Delete row hover"));
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);

		// Leading [◧ ⌘B] and trailing [◨ ⌘⌥B] bar.active contrast >= 4.5:1.
		check_bar_toggle_word(&mut cx, window, "file-tree", theme);
		check_bar_toggle_word(&mut cx, window, "right-col", theme);

		// Inline rename-field + error pill in sheet-head.
		check_rename_error_pill(&mut cx, window, &page, bar_b, theme);

		// Right mode switcher badges + file-close ×.
		check_right_switcher_and_file_close(&mut cx, window, &frame, theme);
	}
}

fn check_coral_plain_chat_and_narrow_tip(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	// Narrow 720 plain chat keeps lit Coral crumb + More in top bar.
	let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_cse29".into()));
	apply_theme(&mut cx, window, bg);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let record = lesson_fixture::plain_chat_record("talk_cse29", "Explain malloc coalescing", Some("spc_prob"), false);
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-coral-chat-rest-{theme}"));
	let (title_b, more_b) = (bounds_of(&mut cx, window, ctl("head", "title")), bounds_of(&mut cx, window, ctl("head", "more")));
	let (title_rest, more_rest) = (bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

	hover_at(&mut cx, window, title_b.center());
	let title_pic = headless::picture(&mut cx, window, &format!("hover-coral-chat-title-{theme}"));
	assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, &format!("{theme} narrow coral chat title hover"));

	hover_at(&mut cx, window, more_b.center());
	let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-coral-chat-more-hover-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, &format!("{theme} narrow coral chat more hover"));

	click_and_settle(&mut cx, window, ctl("head", "more"));
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "{theme}: lesson-more menu did not open");
	let more_open_pic = headless::picture(&mut cx, window, &format!("hover-coral-chat-more-open-{theme}"));
	assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, &format!("{theme} narrow coral chat more open"));
	if matches!(theme, "dark" | "paper") {
		save_shot(&more_open_pic, &format!("05-coral-chat-more-open-{theme}"), Some(top_bar_crop(720., 240.)));
	}
}

#[test]
fn lit_coral_space_lesson_and_chat_crumbs_keep_contrast_and_clamped_tooltip() {
	for (bg, theme) in THREE_THEMES {
		check_coral_lesson_bar(bg, theme);
		check_coral_plain_chat_and_narrow_tip(bg, theme);
	}
}

/// Checks peak contrast along the 2 px inner edge of `bounds` to verify the lit-tab inset focus ring.
fn inset_ring_contrast(picture: &Picture, bounds: Bounds<Pixels>, fill_px: Rgba<u8>) -> f64 {
	let bg = rgb_of(fill_px);
	let x0 = (f32::from(bounds.left()) + 2.).ceil() as i32;
	let x1 = (f32::from(bounds.right()) - 2.).floor() as i32;
	let ys = [f32::from(bounds.top()) + 1., f32::from(bounds.bottom()) - 1.];
	let mut peak = 0.0_f64;
	for y in ys {
		for x in x0..=x1 {
			let r = contrast_ratio(rgb_of(sample_pixel(picture, px(x as f32), px(y))), bg);
			if r > peak {
				peak = r;
			}
		}
	}
	peak
}

fn check_space_more_for_color(color_idx: usize, paper: bool, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, color_idx, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	if paper {
		apply_theme(&mut cx, window, Some(PAPER_HEX));
	}
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
	let more_id = ctl("nav", "space-more-spc_prob");
	let more_b = bounds_of(&mut cx, window, more_id.clone());
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-rest-{theme}"));
	let rest_px = bg_pixel(&rest_pic, more_b);

	hover_at(&mut cx, window, more_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-hover-{theme}"));
	assert_lit_contrast(rest_px, bg_pixel(&hover_pic, more_b), ink_px, 8, &format!("{theme} space[{color_idx}]-more hover"));
	if color_idx == CORAL_INDEX {
		save_shot(&hover_pic, &format!("06-space-more-hover-{theme}"), Some(top_bar_crop(520., 76.)));
	}

	click_and_settle(&mut cx, window, more_id.clone());
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:space-more:spc_prob")).is_some()).unwrap(), "{theme} space[{color_idx}]: space-more menu did not open");
	let open_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-open-{theme}"));
	assert_lit_contrast(rest_px, bg_pixel(&open_pic, more_b), ink_px, 12, &format!("{theme} space[{color_idx}]-more open"));
	if color_idx == CORAL_INDEX {
		save_shot(&open_pic, &format!("07-space-more-open-{theme}"), Some(top_bar_crop(520., 260.)));
	}

	// Dismiss menu, Tab-focus space-more, and assert inset focus ring reaches >= 4.5:1 against lit fill.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	tab_to(&mut cx, window, &more_id);
	step_clock(&mut cx, window);
	let focus_pic = headless::picture(&mut cx, window, &format!("focus-space-more-{color_idx}-{theme}"));
	let ring_ratio = inset_ring_contrast(&focus_pic, more_b, rest_px);
	assert!(ring_ratio >= 4.5, "{theme} space[{color_idx}]-more lit-tab focus ring contrast {ring_ratio:.2}:1 < 4.5:1");
}

#[test]
fn all_eight_space_colors_in_top_bar_lift_cleanly_at_hover_and_open() {
	for (paper, theme) in [(false, "dark"), (true, "paper")] {
		for color_idx in 0..8 {
			check_space_more_for_color(color_idx, paper, theme);
		}
	}
}

fn check_home_unspaced_crumb(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	// 1. Narrow 720 px: lit Home tab + unspaced chat crumb in top bar (surface.page + text.one).
	{
		let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_loose".into()));
		apply_theme(&mut cx, window, bg);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		let record = lesson_fixture::plain_chat_record("talk_loose", "Plan my finals week", None, false);
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let is_paper = theme == "paper";
		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.one));
		let check_tone = |rest: Rgba<u8>, active: Rgba<u8>, label: &str| {
			if is_paper {
				assert_tinted_contrast(rest, active, ink_px, 10, label);
			} else {
				assert_lit_contrast(rest, active, ink_px, 12, label);
			}
		};
		let rest_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-rest-{theme}"));
		let (home_b, title_b, more_b) = (
			bounds_of(&mut cx, window, ctl("nav", "home")),
			bounds_of(&mut cx, window, ctl("head", "title")),
			bounds_of(&mut cx, window, ctl("head", "more")),
		);
		let (home_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, home_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

		hover_at(&mut cx, window, home_b.center());
		let home_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-tab-{theme}"));
		check_tone(home_rest, bg_pixel(&home_pic, home_b), &format!("{theme} narrow home crumb tab hover"));

		hover_at(&mut cx, window, title_b.center());
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let tip_present = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).is_some()).unwrap();
		assert!(!tip_present, "{theme}: uncut Home crumb title unexpectedly showed a bar-tip:card tooltip");
		let title_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-title-{theme}"));
		check_tone(title_rest, bg_pixel(&title_pic, title_b), &format!("{theme} narrow home crumb title hover"));
		if matches!(theme, "dark" | "paper") {
			save_shot(&title_pic, &format!("08-home-crumb-title-hover-{theme}"), Some(top_bar_crop(620., 76.)));
		}

		hover_at(&mut cx, window, more_b.center());
		let more_hover_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-more-hover-{theme}"));
		check_tone(more_rest, bg_pixel(&more_hover_pic, more_b), &format!("{theme} narrow home crumb more hover"));

		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		let more_open_pic = headless::picture(&mut cx, window, &format!("hover-home-crumb-more-open-{theme}"));
		check_tone(more_rest, bg_pixel(&more_open_pic, more_b), &format!("{theme} narrow home crumb more open"));
		if matches!(theme, "dark" | "paper") {
			save_shot(&more_open_pic, &format!("09-home-crumb-more-open-{theme}"), Some(top_bar_crop(620., 240.)));
		}
	}

	// 2. Wide 1440 px: Home tab uses surface.page + text.one (>= 7:1), no crumb in top bar, sheet header hosts title + More.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_loose".into()));
		apply_theme(&mut cx, window, bg);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		let record = lesson_fixture::plain_chat_record("talk_loose", "Plan my finals week", None, false);
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let (page_px, bar_b, home_b, home_txt_b, title_b) = cx
			.update_window(window, |_, window, cx| {
				(
					headless::pixel_of(cx.look().tokens.surface.page),
					window.find(reg("top-bar")).bounds(),
					window.find(ctl("nav", "home")).bounds(),
					window.find(ElementId::Name("txt:nav:home".into())).bounds(),
					window.find(ctl("head", "title")).bounds(),
				)
			})
			.unwrap();
		assert!(title_b.top() >= bar_b.bottom(), "{theme}: wide unspaced Home chat title must sit in sheet-head, not top bar");
		let pic = headless::picture(&mut cx, window, &format!("hover-wide-home-tab-{theme}"));
		let home_bg = bg_pixel(&pic, home_b);
		assert!(max_channel_diff(home_bg, page_px) <= 8, "{theme}: lit Home tab did not match surface.page ({home_bg:?} vs {page_px:?})");
		assert_rendered_fg(&pic, home_txt_b, home_bg, 0.0, 7.0, &format!("{theme} wide lit Home tab text"));
	}
}

#[test]
fn lit_home_unspaced_crumbs_keep_contrast_and_skip_uncut_tooltips() {
	for (bg, theme) in THREE_THEMES {
		check_home_unspaced_crumb(bg, theme);
	}
}

fn check_unspaced_mock_pill_and_segmented(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| {
			let mut snap = space_snapshot(now, CORAL_INDEX, false);
			snap.spaces = Read::Ready(Vec::new());
			snap
		},
		Place::Mock { space: "spc_unspaced".into(), mock: "mock_11223344".into() },
	);
	apply_theme(&mut cx, window, bg);
	screens_mock::prepare_running_code(&mut cx, window, &frame);
	unhover(&mut cx, window);

	let (ink_px, sheet_px) = cx.update(|cx| {
		let t = &cx.look().tokens;
		(headless::pixel_of(t.text.on_main), headless::pixel_of(t.surface.sheet))
	});
	let pill_b = bounds_of(&mut cx, window, ctl("mock", "q-2"));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-unspaced-mock-rest-{theme}"));
	let pill_rest = bg_pixel(&rest_pic, pill_b);
	assert!(pixel_contrast(ink_px, pill_rest) >= 4.5, "{theme}: unspaced Mock active pill rest contrast < 4.5:1");
	assert_rendered_fg(&rest_pic, pill_b, pill_rest, 4.0, 4.5, &format!("{theme} unspaced Mock active pill rest"));

	hover_at(&mut cx, window, pill_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-unspaced-mock-hover-{theme}"));
	let pill_hover = bg_pixel(&hover_pic, pill_b);
	assert!(pixel_contrast(ink_px, pill_hover) >= 4.5, "{theme}: unspaced Mock active pill hover contrast < 4.5:1");
	assert_rendered_fg(&hover_pic, pill_b, pill_hover, 4.0, 4.5, &format!("{theme} unspaced Mock active pill hover"));

	// Check `segmented` (`choice:mock-language`): picked vs unpicked + unpicked fg at rest & hover.
	let unselected_b = bounds_of(&mut cx, window, ctl("mock", "lang-python"));
	let picked_b = bounds_of(&mut cx, window, ctl("mock", "lang-javascript"));
	let unpicked_txt = bounds_of(&mut cx, window, ElementId::Name("txt:mock:lang-python".into()));
	let picked_txt = bounds_of(&mut cx, window, ElementId::Name("txt:mock:lang-javascript".into()));
	let well_px = bg_pixel(&rest_pic, unselected_b);
	let picked_px = bg_pixel(&rest_pic, picked_b);
	assert_rendered_fg(&rest_pic, unpicked_txt, well_px, 0.0, 4.5, &format!("{theme} segmented unpicked rest"));
	assert_rendered_fg(&rest_pic, picked_txt, picked_px, 0.0, 4.5, &format!("{theme} segmented picked rest"));
	if theme == "paper" {
		assert!(max_channel_diff(well_px, picked_px) >= 16, "Paper segmented picked pill invisible vs well: well={:?}, picked={:?}", well_px.0, picked_px.0);
		assert!(max_channel_diff(sheet_px, picked_px) >= 10, "Paper segmented picked pill matched sheet {:?}: picked={:?}", sheet_px.0, picked_px.0);
		let crop = Bounds::new(point((pill_b.left() - px(48.)).max(px(0.)), (pill_b.top() - px(24.)).max(px(0.))), size(px(560.), px(260.)));
		save_shot(&hover_pic, "17-unspaced-mock-pill-paper", Some(crop));
	}
	hover_at(&mut cx, window, unselected_b.center());
	let seg_hover_pic = headless::picture(&mut cx, window, &format!("hover-segmented-unpicked-{theme}"));
	let seg_hover_bg = bg_pixel(&seg_hover_pic, unselected_b);
	assert!(max_channel_diff(well_px, seg_hover_bg) >= 6, "{theme}: segmented unpicked hover invisible");
	assert_rendered_fg(&seg_hover_pic, unpicked_txt, seg_hover_bg, 0.0, 4.5, &format!("{theme} segmented unpicked hover"));
}

#[test]
fn cheat_sheet_and_mock_crumbs_plus_unspaced_mock_pill_keep_contrast() {
	for (bg, theme) in THREE_THEMES {
		let now = clock::now_ms();
		{
			let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::CheatSheet("dl_mid".into()));
			apply_theme(&mut cx, window, bg);
			screens_cheat_sheet::prepare_studio(&mut cx, window, &frame);
			unhover(&mut cx, window);
			let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
			let crumb_b = bounds_of(&mut cx, window, ctl("cheat-sheet", "deadline-crumb"));
			let rest_pic = headless::picture(&mut cx, window, &format!("hover-sheet-crumb-rest-{theme}"));
			hover_at(&mut cx, window, crumb_b.center());
			let hover_pic = headless::picture(&mut cx, window, &format!("hover-sheet-crumb-hover-{theme}"));
			assert_lit_contrast(bg_pixel(&rest_pic, crumb_b), bg_pixel(&hover_pic, crumb_b), ink_px, 10, &format!("{theme} cheat sheet deadline crumb hover"));
			if matches!(theme, "dark" | "paper") {
				save_shot(&hover_pic, &format!("10-cheat-sheet-crumb-hover-{theme}"), Some(top_bar_crop(620., 76.)));
			}
		}
		{
			let (mut cx, window, frame) = open_in(
				size(px(1440.), px(HEIGHT)),
				move |_| space_snapshot(now, CORAL_INDEX, false),
				Place::Mock { space: "spc_prob".into(), mock: "mock_11223344".into() },
			);
			apply_theme(&mut cx, window, bg);
			screens_mock::prepare_running_text(&mut cx, window, &frame);
			unhover(&mut cx, window);
			let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.on_space));
			let crumb_b = bounds_of(&mut cx, window, ctl("head", "mock-deadline"));
			let rest_pic = headless::picture(&mut cx, window, &format!("hover-mock-crumb-rest-{theme}"));
			hover_at(&mut cx, window, crumb_b.center());
			let hover_pic = headless::picture(&mut cx, window, &format!("hover-mock-crumb-hover-{theme}"));
			assert_lit_contrast(bg_pixel(&rest_pic, crumb_b), bg_pixel(&hover_pic, crumb_b), ink_px, 10, &format!("{theme} mock deadline crumb hover"));
			if matches!(theme, "dark" | "paper") {
				save_shot(&hover_pic, &format!("11-mock-crumb-hover-{theme}"), Some(top_bar_crop(620., 76.)));
			}
		}
		check_unspaced_mock_pill_and_segmented(bg, theme);
	}
}

fn check_floating_popups(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	{
		let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Home);
		apply_theme(&mut cx, window, bg);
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
		assert_lit_contrast(card_px, bg_pixel(&pic, row_b), ink_px, 8, &format!("{theme} Ideas floating row hover"));
		if matches!(theme, "dark" | "paper") {
			save_shot(&pic, &format!("12-ideas-row-hover-{theme}"), Some(Bounds::new(point(popup_b.left() - px(24.), popup_b.top() - px(24.)), size(popup_b.size.width + px(48.), popup_b.size.height + px(48.)))));
		}
	}
	{
		let (mut cx, window, frame) = open_in(
			size(px(1440.), px(HEIGHT)),
			move |_| space_snapshot(now, CORAL_INDEX, true),
			Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
		);
		apply_theme(&mut cx, window, bg);
		cx.update(|cx| {
			frame.update(cx, |f, cx| f.notify_notice(NoticeSpec { space_color: Some(CORAL_INDEX), words: "Couldn't sync CSE 29 files.".into(), error: true, undo: None }, cx));
		});
		settle(&mut cx, window);
		unhover(&mut cx, window);
		let (card_px, ink_px) = cx.update(|cx| {
			let t = &cx.look().tokens;
			(headless::pixel_of(t.floating_popup_fill()), headless::pixel_of(t.bar.ink))
		});

		// Confirm cancel/secondary on left, primary on right, and disabled Mark done ignores hover.
		let (not_yet_b, done_b) = (bounds_of(&mut cx, window, ctl("overdue-notice", "not-yet")), bounds_of(&mut cx, window, ctl("overdue-notice", "done")));
		assert!(not_yet_b.right() <= done_b.left(), "{theme}: overdue-notice Not yet must sit left of Mark done");
		let before_done = headless::picture(&mut cx, window, &format!("hover-overdue-disabled-rest-{theme}"));
		let done_rest = bg_pixel(&before_done, done_b);
		hover_at(&mut cx, window, done_b.center());
		let after_done = headless::picture(&mut cx, window, &format!("hover-overdue-disabled-hover-{theme}"));
		assert_eq!(max_channel_diff(done_rest, bg_pixel(&after_done, done_b)), 0, "{theme}: disabled Mark done reacted to hover");

		let overdue_b = bounds_of(&mut cx, window, ctl("overdue-notice", "check-dl_ps4"));
		let muted_b = bounds_of(&mut cx, window, ElementId::Name("cut:overdue-notice:space-dl_ps4".into()));
		hover_at(&mut cx, window, overdue_b.center());
		let overdue_pic = headless::picture(&mut cx, window, &format!("hover-overdue-row-{theme}"));
		let row_hover_px = bg_pixel(&overdue_pic, overdue_b);
		assert_lit_contrast(card_px, row_hover_px, ink_px, 8, &format!("{theme} overdue-notice check row hover"));
		assert_rendered_fg(&overdue_pic, muted_b, row_hover_px, 0.0, 4.5, &format!("{theme} overdue-notice muted space ink on hover"));
		let slot_b = bounds_of(&mut cx, window, reg("corner-slot"));
		let crop = Bounds::new(point(slot_b.left() - px(24.), slot_b.top() - px(20.)), size(slot_b.size.width + px(48.), slot_b.size.height + px(40.)));
		if matches!(theme, "dark" | "paper") {
			save_shot(&overdue_pic, &format!("13-overdue-row-hover-{theme}"), Some(crop));
		}

		let notice_words_b = bounds_of(&mut cx, window, ElementId::Name("txt:notice:words-1".into()));
		assert_rendered_fg(&overdue_pic, notice_words_b, card_px, 0.0, 4.5, &format!("{theme} floating error notice text"));
		let close_b = bounds_of(&mut cx, window, ctl("notice", "close-1"));
		hover_at(&mut cx, window, close_b.center());
		let notice_pic = headless::picture(&mut cx, window, &format!("hover-notice-close-{theme}"));
		assert_lit_contrast(card_px, bg_pixel(&notice_pic, close_b), ink_px, 8, &format!("{theme} notice close × hover"));
		if matches!(theme, "dark" | "paper") {
			save_shot(&notice_pic, &format!("14-notice-close-hover-{theme}"), Some(crop));
		}
	}
}

fn check_space_check_offer_buttons(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, CORAL_INDEX, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	apply_theme(&mut cx, window, bg);
	let coral_offer = SpaceCheckOffer {
		space_id: "spc_prob".into(),
		title: "Check CSE 29".into(),
		tier: WeightTier::Medium,
		scope: "3 items, ~14k tokens".into(),
		reasons: vec!["New slides added since last check".into()],
	};
	cx.update(|cx| frame.update(cx, |f, cx| f.set_check_offers(vec![coral_offer], cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let (card_px, bar_ink, on_space_px) = cx.update(|cx| {
		let t = &cx.look().tokens;
		(headless::pixel_of(t.floating_popup_fill()), headless::pixel_of(t.bar.ink), headless::pixel_of(t.text.on_space))
	});
	let (skip_b, run_b, card_b) = (
		bounds_of(&mut cx, window, ctl("space-notice", "skip")),
		bounds_of(&mut cx, window, ctl("space-notice", "run")),
		bounds_of(&mut cx, window, reg("space-notice")),
	);
	assert!(skip_b.right() <= run_b.left(), "{theme}: space_check Skip must sit left of Run check");
	let run_txt_b = bounds_of(&mut cx, window, ElementId::Name("txt:space-notice:run".into()));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-check-coral-rest-{theme}"));
	let (skip_rest, run_rest) = (bg_pixel(&rest_pic, skip_b), bg_pixel(&rest_pic, run_b));
	assert!(max_channel_diff(skip_rest, run_rest) >= 40, "{theme}: Coral Run check must stand out cleanly from Skip");
	assert_rendered_fg(&rest_pic, run_txt_b, run_rest, 0.0, 4.5, &format!("{theme} space_check Coral Run check rest"));
	hover_at(&mut cx, window, run_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-space-check-coral-run-{theme}"));
	let run_hover = bg_pixel(&hover_pic, run_b);
	assert_lit_contrast(run_rest, run_hover, on_space_px, 8, &format!("{theme} space_check Coral Run check hover"));
	assert_rendered_fg(&hover_pic, run_txt_b, run_hover, 0.0, 4.5, &format!("{theme} space_check Coral Run check hover fg"));
	if theme == "dark" {
		let crop = Bounds::new(point(card_b.left() - px(20.), card_b.top() - px(20.)), size(card_b.size.width + px(40.), card_b.size.height + px(40.)));
		save_shot(&hover_pic, "20-space-check-buttons-dark", Some(crop));
	}

	// Unspaced fallback uses MainOnPopup brighter than Skip and card.
	let unspaced_offer = SpaceCheckOffer {
		space_id: "spc_unspaced".into(),
		title: "Check notes".into(),
		tier: WeightTier::Medium,
		scope: "2 items, ~8k tokens".into(),
		reasons: vec!["New notes added".into()],
	};
	cx.update(|cx| frame.update(cx, |f, cx| f.set_check_offers(vec![unspaced_offer], cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);
	let (skip_b, run_b, run_txt_b) = (
		bounds_of(&mut cx, window, ctl("space-notice", "skip")),
		bounds_of(&mut cx, window, ctl("space-notice", "run")),
		bounds_of(&mut cx, window, ElementId::Name("txt:space-notice:run".into())),
	);
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-check-unspaced-rest-{theme}"));
	let (skip_rest, run_rest) = (bg_pixel(&rest_pic, skip_b), bg_pixel(&rest_pic, run_b));
	assert!(pixel_luminance(run_rest) > pixel_luminance(skip_rest), "{theme}: unspaced Run check must be brighter than Skip");
	assert!(pixel_luminance(run_rest) > pixel_luminance(card_px), "{theme}: unspaced Run check must sit brighter than card");
	assert_rendered_fg(&rest_pic, run_txt_b, run_rest, 0.0, 4.5, &format!("{theme} space_check unspaced Run check rest"));
	hover_at(&mut cx, window, run_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-space-check-unspaced-hover-{theme}"));
	assert_lit_contrast(run_rest, bg_pixel(&hover_pic, run_b), bar_ink, 6, &format!("{theme} space_check unspaced Run check hover"));
}

fn check_filter_clear(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_files_snapshot(now),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	apply_theme(&mut cx, window, bg);
	click_and_settle(&mut cx, window, ctl("head", "find"));
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	settle(&mut cx, window);
	unhover(&mut cx, window);

	// 1. Find chats filter clear × hover lift.
	let chat_clear_b = bounds_of(&mut cx, window, ctl("ow-files", "chat-filter-clear"));
	let chat_rest_pic = headless::picture(&mut cx, window, &format!("hover-chat-filter-clear-rest-{theme}"));
	hover_at(&mut cx, window, chat_clear_b.center());
	let chat_hover_pic = headless::picture(&mut cx, window, &format!("hover-chat-filter-clear-hover-{theme}"));
	let chat_delta = max_channel_diff(bg_pixel(&chat_rest_pic, chat_clear_b), bg_pixel(&chat_hover_pic, chat_clear_b));
	assert!(chat_delta >= 12, "{theme} chat-filter-clear × hover was invisible (delta={chat_delta})");

	// 2. Files filter clear × hover lift.
	cx.update_window(window, |_, window, cx| {
		let prog = frame.read(cx).progress().clone();
		prog.update(cx, |p, cx| p.open_files_filter(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let clear_b = bounds_of(&mut cx, window, ctl("ow-files", "filter-clear"));
	let well_b = bounds_of(&mut cx, window, reg("ow-files:filter"));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-filter-clear-rest-{theme}"));
	hover_at(&mut cx, window, clear_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-filter-clear-hover-{theme}"));
	let delta = max_channel_diff(bg_pixel(&rest_pic, clear_b), bg_pixel(&hover_pic, clear_b));
	assert!(delta >= 12, "{theme} filter-clear × hover was invisible (delta={delta})");
	if matches!(theme, "dark" | "paper") {
		save_shot(&hover_pic, &format!("15-filter-clear-hover-{theme}"), Some(Bounds::new(point(well_b.left() - px(12.), well_b.top() - px(12.)), size(well_b.size.width + px(24.), well_b.size.height + px(24.)))));
	}
}

fn check_floating_menu_danger_row(bg: Option<&str>, theme: &str) {
	struct FloatingMenuProbe;
	impl Render for FloatingMenuProbe {
		fn render(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
			let page_bg = cx.look().tokens.surface.page;
			let items = vec![
				MenuItem { id: "probe-normal".into(), square: None, label: "Rename".into(), end: None, danger: false, on_pick: Rc::new(|_, _| {}) },
				MenuItem { id: "probe-danger".into(), square: None, label: "Delete file".into(), end: None, danger: true, on_pick: Rc::new(|_, _| {}) },
			];
			let trigger = keys::plain("probe", "open-float", "More", cx);
			div().size_full().bg(page_bg).p(px(24.)).child(floating_menu("probe-float-menu", trigger, Anchor::TopLeft, items, window, cx))
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(480.), px(280.)), |_, cx| cx.new(|_| FloatingMenuProbe));
	apply_theme(&mut cx, window, bg);
	click_and_settle(&mut cx, window, ctl("probe", "open-float"));
	unhover(&mut cx, window);

	let card_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.floating_popup_fill()));
	let row_b = bounds_of(&mut cx, window, ctl("menu", "probe-danger"));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-floating-menu-danger-rest-{theme}"));
	assert_rendered_fg(&rest_pic, row_b, card_px, 4.0, 4.5, &format!("{theme} floating menu danger row rest"));

	hover_at(&mut cx, window, row_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-floating-menu-danger-hover-{theme}"));
	let hover_bg = bg_pixel(&hover_pic, row_b);
	assert!(pixel_luminance(hover_bg) > pixel_luminance(card_px), "{theme}: floating menu danger row hover did not lift above card");
	assert_rendered_fg(&hover_pic, row_b, hover_bg, 4.0, 4.5, &format!("{theme} floating menu danger row hover"));

	press_at(&mut cx, window, row_b.center());
	let press_pic = headless::picture(&mut cx, window, &format!("hover-floating-menu-danger-press-{theme}"));
	assert_rendered_fg(&press_pic, row_b, bg_pixel(&press_pic, row_b), 4.0, 4.5, &format!("{theme} floating menu danger row press"));
	release_at(&mut cx, window, point(px(2.), px(2.)));
}

#[test]
fn floating_popups_filter_clear_and_disabled_controls_behave_cleanly() {
	for (bg, theme) in THREE_THEMES {
		check_floating_popups(bg, theme);
		check_floating_menu_danger_row(bg, theme);
		check_space_check_offer_buttons(bg, theme);
		check_filter_clear(bg, theme);
	}
}

fn check_palette_and_pressed_states(bg: Option<&str>, theme: &str) {
	struct PaletteProbe;
	impl Render for PaletteProbe {
		fn render(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
			let page_bg = cx.look().tokens.surface.page;
			let unspaced = space_row_key(
				"probe",
				RowKey { thing: "unspaced", words: "Study".into(), bright: true, off: false, on_press: Rc::new(|_, _| {}) },
				None,
				window,
				cx,
			);
			div()
				.size_full()
				.bg(page_bg)
				.p(px(24.))
				.flex()
				.flex_wrap()
				.gap(px(12.))
				.children((0..8).map(|idx| keys::space_main("probe", &format!("sp-{idx}"), "Study", idx, cx).on_click(|_, _, _| {})))
				.child(keys::danger("probe", "del", "Delete", cx).on_click(|_, _, _| {}))
				.child(unspaced)
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(900.), px(200.)), |_, cx| cx.new(|_| PaletteProbe));
	apply_theme(&mut cx, window, bg);
	unhover(&mut cx, window);

	let (on_space_px, danger_ink_px, on_main_px) = cx.update(|cx| {
		let t = &cx.look().tokens;
		(headless::pixel_of(t.text.on_space), headless::pixel_of(t.on_status()), headless::pixel_of(t.text.on_main))
	});
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-palette-rest-{theme}"));

	for idx in 0..8 {
		let b = bounds_of(&mut cx, window, ctl("probe", &format!("sp-{idx}")));
		hover_at(&mut cx, window, b.center());
		let h_pic = headless::picture(&mut cx, window, &format!("hover-space-main-{idx}-{theme}"));
		assert_lit_contrast(bg_pixel(&rest_pic, b), bg_pixel(&h_pic, b), on_space_px, 8, &format!("{theme} space_main[{idx}] hover"));
		if idx == CORAL_INDEX && matches!(theme, "dark" | "paper") {
			save_shot(&h_pic, &format!("16-space-main-coral-hover-{theme}"), None);
		}
		press_at(&mut cx, window, b.center());
		let p_pic = headless::picture(&mut cx, window, &format!("press-space-main-{idx}-{theme}"));
		assert!(pixel_contrast(on_space_px, bg_pixel(&p_pic, b)) >= 4.5, "{theme} space_main[{idx}] pressed contrast < 4.5:1");
		release_at(&mut cx, window, b.center());
	}

	let del_b = bounds_of(&mut cx, window, ctl("probe", "del"));
	let del_txt_b = bounds_of(&mut cx, window, ElementId::Name("txt:probe:del".into()));
	let del_rest = bg_pixel(&rest_pic, del_b);
	assert_rendered_fg(&rest_pic, del_txt_b, del_rest, 0.0, 4.5, &format!("{theme} danger rest"));
	hover_at(&mut cx, window, del_b.center());
	let del_h = headless::picture(&mut cx, window, &format!("hover-danger-{theme}"));
	let del_h_px = bg_pixel(&del_h, del_b);
	assert!(pixel_contrast(danger_ink_px, del_h_px) >= 4.5, "{theme} danger hover contrast < 4.5:1");
	assert_rendered_fg(&del_h, del_txt_b, del_h_px, 0.0, 4.5, &format!("{theme} danger hover fg"));
	press_at(&mut cx, window, del_b.center());
	let del_p = headless::picture(&mut cx, window, &format!("press-danger-{theme}"));
	let del_p_px = bg_pixel(&del_p, del_b);
	assert!(pixel_contrast(danger_ink_px, del_p_px) >= 4.5, "{theme} danger pressed contrast < 4.5:1");
	assert_rendered_fg(&del_p, del_txt_b, del_p_px, 0.0, 4.5, &format!("{theme} danger press fg"));
	release_at(&mut cx, window, del_b.center());

	let unsp_b = bounds_of(&mut cx, window, ctl("probe", "unspaced"));
	assert!(pixel_contrast(on_main_px, bg_pixel(&rest_pic, unsp_b)) >= 4.5, "{theme} unspaced space_row_key rest contrast < 4.5:1");
	hover_at(&mut cx, window, unsp_b.center());
	let unsp_h = headless::picture(&mut cx, window, &format!("hover-unspaced-key-{theme}"));
	assert!(pixel_contrast(on_main_px, bg_pixel(&unsp_h, unsp_b)) >= 4.5, "{theme} unspaced space_row_key hover contrast < 4.5:1");
	if theme == "night" {
		save_shot(&unsp_h, "18-night-theme-space-key", None);
	}
}

fn check_onboarding_approval_verdicts_and_on_well(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Home);
		apply_theme(&mut cx, window, bg);
		let _ = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("onboarding", "start"));
		let step_b = bounds_of(&mut cx, window, ElementId::Name("txt:onboarding:step-num-1".into()));
		let pic = headless::picture(&mut cx, window, &format!("onboarding-step-badge-{theme}"));
		let box_b = Bounds::new(point(step_b.center().x - px(12.), step_b.center().y - px(12.)), size(px(24.), px(24.)));
		let badge_bg = bg_pixel(&pic, box_b);
		assert_rendered_fg(&pic, step_b, badge_bg, 0.0, 4.5, &format!("{theme} onboarding step-num-1"));
	}
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(1060.)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson(CHAT_ID.into()));
		apply_theme(&mut cx, window, bg);
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.pending = None;
		record.plan = Default::default();
		record.items = vec![
			RecordItem::Answered(AnsweredRecord { tool_call_id: "a1".into(), question: "Q1".into(), options: Vec::new(), is_choice: false, given_text: Some("A1".into()), dont_know: false, verdict: Some(Verdict::Right), right_text: None, thinking: None }),
			RecordItem::Answered(AnsweredRecord { tool_call_id: "a2".into(), question: "Q2".into(), options: Vec::new(), is_choice: false, given_text: Some("A2".into()), dont_know: false, verdict: Some(Verdict::Partial), right_text: None, thinking: None }),
			RecordItem::Answered(AnsweredRecord { tool_call_id: "a3".into(), question: "Q3".into(), options: Vec::new(), is_choice: false, given_text: Some("A3".into()), dont_know: false, verdict: Some(Verdict::Wrong), right_text: Some("R3".into()), thinking: None }),
			RecordItem::Concluded(ConcludedRecord { tool_call_id: "c1".into(), outcome: Some(Outcome::Solved), verdict: Some("Solved cleanly.".into()), solution: Some("Apply Bayes' rule directly.".into()) }),
		];
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.apply_record(record, false, cx);
				let work = Work { turn_live: true, cause: TurnCause::Message, number: None, opened: Moment::now(cx), writing: None, approvals: vec![lesson_fixture::plan_approval_item()], reading: None, jobs: Vec::new() };
				p.set_fixture_work(Some(work), Vec::new(), cx);
			});
		});
		settle(&mut cx, window);
		step_clock(&mut cx, window);
		let status_fg = cx.update(|cx| headless::pixel_of(cx.look().tokens.on_status()));
		let pic = headless::picture(&mut cx, window, &format!("lesson-verdicts-approval-{theme}"));
		for id in ["txt:lesson:answered-0-verdict", "txt:lesson:answered-1-verdict", "txt:lesson:answered-2-verdict", "txt:lesson:concluded-3-outcome"] {
			let b = bounds_of(&mut cx, window, ElementId::Name(id.into()));
			let chip_px = sample_pixel(&pic, b.left() - px(4.), b.center().y);
			assert!(pixel_contrast(status_fg, chip_px) >= 4.5, "{theme}: verdict chip {id} token contrast < 4.5:1");
			assert_rendered_fg(&pic, b, chip_px, 0.0, 4.5, &format!("{theme} verdict chip {id}"));
		}
		let row_b = bounds_of(&mut cx, window, ctl("lesson", "plan-item-slides"));
		let chk_b = Bounds::new(point(row_b.left() + px(8.), row_b.top() + px(8.)), size(px(18.), px(18.)));
		let chk_bg = sample_pixel(&pic, chk_b.left() + px(3.5), chk_b.top() + px(3.5));
		assert_rendered_fg(&pic, chk_b, chk_bg, 3.5, 4.5, &format!("{theme} plan approval checked box"));

		// Verify `.on_well()` secondary ink (`Show solution`) across rest, hover, and press.
		let sol_b = bounds_of(&mut cx, window, ctl("lesson", "solution-3"));
		let sol_rest = bg_pixel(&pic, sol_b);
		assert_rendered_fg(&pic, sol_b, sol_rest, 4.0, 4.5, &format!("{theme} Show solution .on_well() rest"));
		hover_at(&mut cx, window, sol_b.center());
		let sol_h = headless::picture(&mut cx, window, &format!("hover-on-well-solution-{theme}"));
		let sol_h_bg = bg_pixel(&sol_h, sol_b);
		assert!(max_channel_diff(sol_rest, sol_h_bg) >= 8, "{theme}: .on_well() Show solution hover invisible");
		assert_rendered_fg(&sol_h, sol_b, sol_h_bg, 4.0, 4.5, &format!("{theme} Show solution .on_well() hover"));
		press_at(&mut cx, window, sol_b.center());
		let sol_p = headless::picture(&mut cx, window, &format!("press-on-well-solution-{theme}"));
		assert_rendered_fg(&sol_p, sol_b, bg_pixel(&sol_p, sol_b), 4.0, 4.5, &format!("{theme} Show solution .on_well() press"));
		release_at(&mut cx, window, sol_b.center());
	}
}

#[test]
fn primary_danger_night_onboarding_approval_and_verdict_contrast_holds() {
	for (bg, theme) in FIVE_THEMES {
		check_palette_and_pressed_states(bg, theme);
		check_onboarding_approval_verdicts_and_on_well(bg, theme);
	}
}

fn check_settings_highlight_row(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Settings);
	apply_theme(&mut cx, window, bg);
	let (view, segs, notes, search) = screens_settings_agent::sample_teaching_fixture();
	screens_settings::prepare_settings(&mut cx, window, &frame);
	cx.update(|cx| {
		let settings = frame.read(cx).settings().clone();
		settings.update(cx, |s, cx| {
			s.select_section(SettingsSection::Teaching, cx);
			s.teaching.update(cx, |t, cx| t.set_fixture("facts", view, segs, notes, search, cx));
		});
	});
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let row_b = bounds_of(&mut cx, window, ctl("settings-teaching", "area-facts"));
	let row_txt_b = bounds_of(&mut cx, window, ElementId::Name("cut:settings-teaching:area-label-facts".into()));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-settings-hl-rest-{theme}"));
	let rest_bg = bg_pixel(&rest_pic, row_b);
	assert_rendered_fg(&rest_pic, row_txt_b, rest_bg, 0.0, 4.5, &format!("{theme} Settings highlight row rest"));

	hover_at(&mut cx, window, row_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-settings-hl-hover-{theme}"));
	let hover_bg = bg_pixel(&hover_pic, row_b);
	assert!(max_channel_diff(rest_bg, hover_bg) >= 8, "{theme}: Settings highlight row hover was invisible");
	assert_rendered_fg(&hover_pic, row_txt_b, hover_bg, 0.0, 4.5, &format!("{theme} Settings highlight row hover"));

	press_at(&mut cx, window, row_b.center());
	let press_pic = headless::picture(&mut cx, window, &format!("hover-settings-hl-press-{theme}"));
	assert_rendered_fg(&press_pic, row_txt_b, bg_pixel(&press_pic, row_b), 0.0, 4.5, &format!("{theme} Settings highlight row press"));
	release_at(&mut cx, window, row_b.center());
}

fn check_paper_featured_deadline_and_uncut_row() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_files_snapshot(now),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	apply_theme(&mut cx, window, Some(PAPER_HEX));
	unhover(&mut cx, window);

	let well_b = bounds_of(&mut cx, window, ctl("progress", "featured-deadline"));
	let title_b = bounds_of(&mut cx, window, ElementId::Name("txt:progress:feat-dl-title".into()));
	let due_b = bounds_of(&mut cx, window, ElementId::Name("txt:progress:feat-dl-due".into()));
	let rest_pic = headless::picture(&mut cx, window, "hover-featured-deadline-rest-paper");
	let well_rest = bg_pixel(&rest_pic, well_b);
	assert_rendered_fg(&rest_pic, title_b, well_rest, 0.0, 4.5, "Paper featured-deadline title rest");
	assert_rendered_fg(&rest_pic, due_b, well_rest, 0.0, 4.5, "Paper featured-deadline due rest");

	hover_at(&mut cx, window, well_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-featured-deadline-hover-paper");
	let well_hover = bg_pixel(&hover_pic, well_b);
	assert!(max_channel_diff(well_rest, well_hover) >= 6, "Paper featured-deadline well hover was invisible");
	assert_rendered_fg(&hover_pic, title_b, well_hover, 0.0, 4.5, "Paper featured-deadline title hover");
	assert_rendered_fg(&hover_pic, due_b, well_hover, 0.0, 4.5, "Paper featured-deadline due hover");
	let crop = Bounds::new(point((well_b.left() - px(20.)).max(px(0.)), (well_b.top() - px(20.)).max(px(0.))), size(well_b.size.width + px(40.), well_b.size.height + px(40.)));
	save_shot(&hover_pic, "22-featured-deadline-hover-paper", Some(crop));

	// Hover uncut left-rail chat row for 2 s: must NOT render a redundant tooltip.
	let row_b = bounds_of(&mut cx, window, ctl("ow-files", "chat-chat_cond"));
	hover_at(&mut cx, window, row_b.center());
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let any_tip = cx
		.update_window(window, |_, window, _| {
			window.try_find(ElementId::Name("cut-tip:card".into())).is_some() || window.try_find(ElementId::Name("bar-tip:card".into())).is_some()
		})
		.unwrap();
	assert!(!any_tip, "uncut left-rail chat row unexpectedly rendered a tooltip");
}

fn check_graph_topic_tab_no_corner_bleed(bg: Option<&str>, theme: &str) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, CORAL_INDEX, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Graph },
	);
	apply_theme(&mut cx, window, bg);
	screens_graph::prepare_space_graph(&mut cx, window, &frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
	});
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let tab_b = bounds_of(&mut cx, window, ctl("graph", "topic-tab"));
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-topic-tab-rest-{theme}"));
	let corner_pt = point(tab_b.left() + px(0.5), tab_b.top() + px(0.5));
	let corner_rest = sample_pixel(&rest_pic, corner_pt.x, corner_pt.y);
	let inner_rest = sample_pixel(&rest_pic, tab_b.center().x, tab_b.top() + px(3.));

	hover_at(&mut cx, window, tab_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-topic-tab-hover-{theme}"));
	let corner_hover = sample_pixel(&hover_pic, corner_pt.x, corner_pt.y);
	let inner_hover = sample_pixel(&hover_pic, tab_b.center().x, tab_b.top() + px(3.));
	assert!(
		max_channel_diff(corner_rest, corner_hover) <= 2,
		"{theme}: topic-tab hover wash bled into stepped top-left corner: rest={:?} -> hover={:?}",
		corner_rest.0,
		corner_hover.0
	);
	assert!(pixel_luminance(inner_hover) > pixel_luminance(inner_rest), "{theme}: topic-tab interior did not lift on hover");
}

#[test]
fn settings_highlight_banner_topic_tab_and_uncut_row_tips_hold() {
	for (bg, theme) in FIVE_THEMES {
		check_settings_highlight_row(bg, theme);
	}
	check_paper_featured_deadline_and_uncut_row();
	for (bg, theme) in [(None, "dark"), (Some(PAPER_HEX), "paper")] {
		check_graph_topic_tab_no_corner_bleed(bg, theme);
	}
}
