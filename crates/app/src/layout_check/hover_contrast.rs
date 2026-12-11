//! Headless pointer-hover, pressed, focus, and open-state pixel contrast checks over the glass look
//! (the fog under the dark layer, tinted in the open space's color).
//!
//! Moves a real pointer over interactive controls (and holds mouse-down / Tab focus for press and
//! focus checks), advances the motion clock past the 110 ms transition, captures rendered frames
//! via `headless::picture`, and verifies real rendered pixel contrast against the glass as drawn,
//! never against a token, since a surface is see-through:
//! - All 8 space colors in lit top-bar tabs, crumbs, `⋮` triggers (hovered, open-menu `selected`,
//!   and keyboard-focused inset rings) lift cleanly, stay full bar height, and hold `WORDS_FLOOR`.
//! - Lit Home unspaced crumbs lift with the pointer and suppress tooltips when titles fit uncut.
//! - Truncated bar titles show a borderless clamped `bar-tip:card` tooltip strictly below the top
//!   bar from BOTH center and top-left padding edges (at 1440 px and 720 px), and uncut `Earlier`
//!   session rows show no tooltip.
//! - Coral `rename-field` + `bar-field-error` pill stay readable below the top bar.
//! - Floating pop-up controls (`Ideas`, `overdue-notice` muted text + action order, `notice` close
//!   `×` and error text, `space_check` `Run check` the same plain tile as `Skip` in Coral and outside a space, floating menu danger
//!   rows) stay readable over the pop-up's glass and disabled actions never hover.
//! - Space Files `filter-clear` `×`, unspaced Mock active pill, `segmented` (`choice:mock-language`),
//!   Settings highlight rows, the space page's `nearest` deadline row, Graph `topic-tab` rounded corners,
//!   a row key's quiet ink, primary/danger/unspaced row keys, Onboarding step badges, Plan
//!   approval checkboxes, and Lesson verdict chips all meet contrast and geometry rules.
//! - The lesson's bright Send key in a light and a dark space color, and an error's red words on a
//!   mock's results, the teacher's sheet and the top bar's field error pill at the start and the
//!   least dark layer, keep the panel's floor.
//!
//! Set `GS_HOVER_SHOTS_DIR=/path/to/dir` to export full and zoomed PNGs for visual inspection.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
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
use super::lesson_views;
use super::{
	HEIGHT, click_and_settle, max_channel_diff, open_in, rules, sample_pixel, screens_graph, screens_mock, screens_one_window, screens_settings, screens_settings_agent, settle, tab_to,
	teacher_key, views,
};
use crate::derive::activity::TalkSummary;
use crate::derive::lesson::Verdict;
use crate::derive::space_dialog::SpaceCheckOffer;
use crate::headless::{self, Picture};
use crate::kit::keys;
use crate::kit::menu::{MenuItem, menu as floating_menu};
use crate::kit::notice::NoticeSpec;
use crate::kit::writing_row::{RowKey, space_row_key};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{contrast_ratio, luminance};
use crate::motion::moment::Moment;
use crate::pages::lesson::{LessonPage, Work};
use crate::pages::settings::SettingsSection;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::activity::ActivitySnapshot;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::lesson_items::{AnsweredRecord, ConcludedRecord, RecordItem};
use crate::records::settings_page::{AppearanceSettingsRecord, Background};

/// The darkest of the eight space colors, and Green the lightest.
const CORAL_INDEX: usize = 3;
const GREEN_INDEX: usize = 2;
const LONG_LESSON_TITLE: &str = "Prepare for Exam 3: memory allocators, malloc implementation, coalescing, and free lists";
/// The least contrast words keep straight on the fog or on a lit tile under the pointer, open or pressed: the fog's
/// lightest patches are where words measure lowest (2.93 pressed at the 30% dark layer).
pub(super) use crate::look::quiet::WORDS_FLOOR;
/// The least contrast words keep on a glass panel: a panel, a sheet, a menu, a pop-up, a dialog or a notice. They
/// darken the fog under them, so they keep the usual 4.5 whatever the fog's lightest patch does to words laid straight on it.
pub(super) const PANEL_WORDS_FLOOR: f64 = 4.5;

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

/// Asserts that `active_px` visibly lifts brighter than `rest_px` and keeps `floor` contrast.
fn assert_lit_contrast(rest_px: Rgba<u8>, active_px: Rgba<u8>, ink_px: Rgba<u8>, min_delta: u8, floor: f64, label: &str) {
	let (rest_lum, active_lum) = (pixel_luminance(rest_px), pixel_luminance(active_px));
	let delta = max_channel_diff(rest_px, active_px);
	let ratio = pixel_contrast(ink_px, active_px);
	assert!(active_lum > rest_lum, "{label}: expected brighter lift over rest, got rest={:?} ({rest_lum:.4}) -> active={:?} ({active_lum:.4})", rest_px.0, active_px.0);
	assert!(delta >= min_delta, "{label}: hover/open change too faint (delta={delta} < {min_delta}): rest={:?}, active={:?}", rest_px.0, active_px.0);
	assert!(ratio >= floor, "{label}: WCAG contrast {ratio:.2}:1 < {floor}:1 (bg={:?}, ink={:?})", active_px.0, ink_px.0);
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

fn check_rename_error_pill(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &gpui_kit::Entity<LessonPage>, bar_b: Bounds<Pixels>) {
	click_and_settle(cx, window, ctl("head", "title"));
	cx.update(|cx| page.update(cx, |p, cx| p.set_fixture_rename_error("Couldn't rename this lesson.", cx)));
	step_clock(cx, window);
	let pill_id = ElementId::Name("bar-field-error:head:rename-field".into());
	let pill_b = bounds_of(cx, window, pill_id);
	assert!(pill_b.top() >= bar_b.bottom(), "rename error pill {pill_b:?} overlapped top bar {bar_b:?}");
	assert!(pill_b.left() >= px(0.) && pill_b.right() <= px(1440.), "rename error pill clipped viewport: {pill_b:?}");
	let err_txt_b = bounds_of(cx, window, ElementId::Name("txt:head:rename-field-error".into()));
	let pic = headless::picture(cx, window, "hover-rename-error-pill");
	let card_px = bg_pixel(&pic, pill_b);
	assert_rendered_fg(&pic, err_txt_b, card_px, 0.0, PANEL_WORDS_FLOOR, "rename-field error pill text");
	save_shot(&pic, "21-rename-error-pill-coral", Some(top_bar_crop(760., 130.)));
	// Editing clears error; Esc closes cleanly.
	cx.update_window(window, |_, window, cx| window.input("x", cx)).unwrap();
	step_clock(cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-field-error:head:rename-field".into())).is_none()).unwrap(), "rename error pill did not clear on edit");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
}

/// A column toggle's icon reads on its tile at rest, under the pointer and held. The toggle is
/// never lit, open or not.
fn check_bar_toggle(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) {
	let id = ctl("head", thing);
	let btn_b = bounds_of(cx, window, id.clone());
	unhover(cx, window);
	let rest_pic = headless::picture(cx, window, &format!("{thing}-bar-rest"));
	let rest_bg = bg_pixel(&rest_pic, btn_b);
	assert_rendered_fg(&rest_pic, btn_b, rest_bg, 6.0, WORDS_FLOOR, &format!("{thing} toggle icon at rest"));

	hover_at(cx, window, btn_b.center());
	let hover_pic = headless::picture(cx, window, &format!("{thing}-bar-hover"));
	let hover_bg = bg_pixel(&hover_pic, btn_b);
	assert!(max_channel_diff(rest_bg, hover_bg) >= 4, "{thing} toggle shows no hover");
	assert_rendered_fg(&hover_pic, btn_b, hover_bg, 6.0, WORDS_FLOOR, &format!("{thing} toggle icon under the pointer"));

	press_at(cx, window, btn_b.center());
	let press_pic = headless::picture(cx, window, &format!("{thing}-bar-press"));
	let press_bg = bg_pixel(&press_pic, btn_b);
	assert_rendered_fg(&press_pic, btn_b, press_bg, 6.0, WORDS_FLOOR, &format!("{thing} toggle icon held"));
	release_at(cx, window, point(px(2.), px(HEIGHT - 4.)));
}

fn check_right_switcher_and_file_close(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>) {
	// Open a file in the right column so Plan, File, and Deadlines (3d) all appear in the switcher.
	cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file("spc_prob".into(), "f_l1".into(), 1, true, cx)));
	settle(cx, window);
	unhover(cx, window);

	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("ow-right:switcher")).is_some()).unwrap(), "right mode switcher missing");
	let pic = headless::picture(cx, window, "hover-right-switcher");
	for (badge_id, label) in [
		("txt:ow-right:tab-plan-badge", "Plan badge"),
		("txt:ow-right:tab-deadlines-badge", "Deadlines 3d badge"),
	] {
		let b = bounds_of(cx, window, ElementId::Name(badge_id.into()));
		let pill_bg = sample_pixel(&pic, b.left() - px(3.), b.center().y);
		assert_rendered_fg(&pic, b, pill_bg, 0.0, WORDS_FLOOR, &format!("right switcher {label}"));
	}

	let close_b = bounds_of(cx, window, ctl("ow-right", "file-close"));
	let close_rest_bg = bg_pixel(&pic, close_b);
	assert_rendered_fg(&pic, close_b, close_rest_bg, 3.0, WORDS_FLOOR, "right file-close × rest");
	hover_at(cx, window, close_b.center());
	let hover_pic = headless::picture(cx, window, "hover-right-file-close");
	let close_hover_bg = bg_pixel(&hover_pic, close_b);
	assert!(max_channel_diff(close_rest_bg, close_hover_bg) >= 8, "right file-close × hover invisible");
	assert_rendered_fg(&hover_pic, close_b, close_hover_bg, 3.0, WORDS_FLOOR, "right file-close × hover");
}

fn check_coral_lesson_bar() {
	let now = clock::now_ms();
	// 1. Narrow 720 px: lit top-bar session_bar_crumb (ctl:head:title, ctl:head:more, bar-tip:card, a tile's height).
	{
		let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.title = SharedString::from(LONG_LESSON_TITLE);
		cx.update(|cx| page.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
		let rest_pic = headless::picture(&mut cx, window, "hover-coral-lesson-narrow-rest");
		let (tab_b, title_b, more_b, bar_b) = (
			bounds_of(&mut cx, window, ctl("nav", "space-spc_prob")),
			bounds_of(&mut cx, window, ctl("head", "title")),
			bounds_of(&mut cx, window, ctl("head", "more")),
			bounds_of(&mut cx, window, reg("top-bar")),
		);
		// The bar's tiles keep one height on either of its lines.
		let tile_h = cx.update(|cx| cx.look().tokens.size.bar_tile_h());
		assert!((title_b.size.height - tile_h).abs() < px(0.5), "narrow bar crumb is {:?} high, the bar's tiles {tile_h:?}", title_b.size.height);
		let (tab_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, tab_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

		hover_at(&mut cx, window, tab_b.center());
		let tab_pic = headless::picture(&mut cx, window, "hover-coral-lesson-space-tab");
		assert_lit_contrast(tab_rest, bg_pixel(&tab_pic, tab_b), ink_px, 10, WORDS_FLOOR, "narrow coral space tab hover");

		let corner = point(title_b.left() + px(3.), title_b.top() + px(3.));
		check_bar_tip_at(&mut cx, window, corner, bar_b, 720., "narrow top-left corner");
		unhover(&mut cx, window);
		check_bar_tip_at(&mut cx, window, title_b.center(), bar_b, 720., "narrow center");
		let title_pic = headless::picture(&mut cx, window, "hover-coral-lesson-title");
		assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, WORDS_FLOOR, "narrow coral title crumb hover");
		save_shot(&title_pic, "19-narrow-720-tip", Some(top_bar_crop(720., 180.)));

		hover_at(&mut cx, window, more_b.center());
		let more_hover_pic = headless::picture(&mut cx, window, "hover-coral-lesson-more-hover");
		assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, WORDS_FLOOR, "narrow coral more hover");

		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "narrow lesson-more menu did not open");
		let more_open_pic = headless::picture(&mut cx, window, "hover-coral-lesson-more-open");
		assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, WORDS_FLOOR, "narrow coral more open");

		let del_b = bounds_of(&mut cx, window, ctl("menu", "lesson-delete"));
		hover_at(&mut cx, window, del_b.center());
		let del_pic = headless::picture(&mut cx, window, "hover-lesson-menu-danger");
		assert_rendered_fg(&del_pic, del_b, bg_pixel(&del_pic, del_b), 4.0, PANEL_WORDS_FLOOR, "hanging menu Delete row hover");
	}

	// 2. Wide 1440 px: middle-sheet chat header, the two column toggles' icons,
	// Right mode switcher badges (Plan + Deadlines 3d >= 4.8:1) & file-close ×.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| coral_files_snapshot(now), Place::SavedLesson(CHAT_ID.into()));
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
		assert!(head_b.top() >= bar_b.bottom(), "wide sheet-head must sit below top bar");
		assert!(title_b.top() >= bar_b.bottom() && more_b.top() >= bar_b.bottom(), "wide title & more belong in sheet-head");

		// Wide sheet-head More opens floating menu with readable danger Delete row.
		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "wide lesson-more menu did not open");
		let del_b = bounds_of(&mut cx, window, ctl("menu", "lesson-delete"));
		hover_at(&mut cx, window, del_b.center());
		let del_pic = headless::picture(&mut cx, window, "hover-wide-lesson-menu-danger");
		assert_rendered_fg(&del_pic, del_b, bg_pixel(&del_pic, del_b), 4.0, PANEL_WORDS_FLOOR, "wide sheet More Delete row hover");
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);

		// The two column toggles' icons read on their tiles.
		check_bar_toggle(&mut cx, window, "file-tree");
		check_bar_toggle(&mut cx, window, "right-col");

		// Inline rename-field + error pill in sheet-head.
		check_rename_error_pill(&mut cx, window, &page, bar_b);

		// Right mode switcher badges + file-close ×.
		check_right_switcher_and_file_close(&mut cx, window, &frame);
	}
}

fn check_coral_plain_chat_and_narrow_tip() {
	let now = clock::now_ms();
	// Narrow 720 plain chat keeps lit Coral crumb + More in top bar.
	let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_cse29".into()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	let record = lesson_fixture::plain_chat_record("talk_cse29", "Explain malloc coalescing", Some("spc_prob"), false);
	cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
	let rest_pic = headless::picture(&mut cx, window, "hover-coral-chat-rest");
	let (title_b, more_b) = (bounds_of(&mut cx, window, ctl("head", "title")), bounds_of(&mut cx, window, ctl("head", "more")));
	let (title_rest, more_rest) = (bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

	hover_at(&mut cx, window, title_b.center());
	let title_pic = headless::picture(&mut cx, window, "hover-coral-chat-title");
	assert_lit_contrast(title_rest, bg_pixel(&title_pic, title_b), ink_px, 10, WORDS_FLOOR, "narrow coral chat title hover");

	hover_at(&mut cx, window, more_b.center());
	let more_hover_pic = headless::picture(&mut cx, window, "hover-coral-chat-more-hover");
	assert_lit_contrast(more_rest, bg_pixel(&more_hover_pic, more_b), ink_px, 10, WORDS_FLOOR, "narrow coral chat more hover");

	click_and_settle(&mut cx, window, ctl("head", "more"));
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:lesson-more")).is_some()).unwrap(), "lesson-more menu did not open");
	let more_open_pic = headless::picture(&mut cx, window, "hover-coral-chat-more-open");
	assert_lit_contrast(more_rest, bg_pixel(&more_open_pic, more_b), ink_px, 14, WORDS_FLOOR, "narrow coral chat more open");
	save_shot(&more_open_pic, "05-coral-chat-more-open", Some(top_bar_crop(720., 240.)));
}

#[test]
fn lit_coral_space_lesson_and_chat_crumbs_keep_contrast_and_clamped_tooltip() {
	check_coral_lesson_bar();
	check_coral_plain_chat_and_narrow_tip();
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

fn check_space_more_for_color(color_idx: usize) {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, color_idx, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
	let more_id = ctl("nav", "space-more-spc_prob");
	let more_b = bounds_of(&mut cx, window, more_id.clone());
	let rest_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-rest"));
	let rest_px = bg_pixel(&rest_pic, more_b);

	hover_at(&mut cx, window, more_b.center());
	let hover_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-hover"));
	assert_lit_contrast(rest_px, bg_pixel(&hover_pic, more_b), ink_px, 8, WORDS_FLOOR, &format!("space[{color_idx}]-more hover"));
	if color_idx == CORAL_INDEX {
		save_shot(&hover_pic, "06-space-more-hover", Some(top_bar_crop(520., 76.)));
	}

	click_and_settle(&mut cx, window, more_id.clone());
	unhover(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:space-more:spc_prob")).is_some()).unwrap(), "space[{color_idx}]: space-more menu did not open");
	let open_pic = headless::picture(&mut cx, window, &format!("hover-space-more-{color_idx}-open"));
	assert_lit_contrast(rest_px, bg_pixel(&open_pic, more_b), ink_px, 12, WORDS_FLOOR, &format!("space[{color_idx}]-more open"));
	if color_idx == CORAL_INDEX {
		save_shot(&open_pic, "07-space-more-open", Some(top_bar_crop(520., 260.)));
	}

	// Dismiss menu, Tab-focus space-more, and assert inset focus ring reaches >= 4.5:1 against lit fill.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	tab_to(&mut cx, window, &more_id);
	step_clock(&mut cx, window);
	let focus_pic = headless::picture(&mut cx, window, &format!("focus-space-more-{color_idx}"));
	let ring_ratio = inset_ring_contrast(&focus_pic, more_b, rest_px);
	assert!(ring_ratio >= WORDS_FLOOR, "space[{color_idx}]-more lit-tab focus ring contrast {ring_ratio:.2}:1 < {WORDS_FLOOR}:1");
}

#[test]
fn all_eight_space_colors_in_top_bar_lift_cleanly_at_hover_and_open() {
	for color_idx in 0..8 {
		check_space_more_for_color(color_idx);
	}
}

fn check_home_unspaced_crumb() {
	let now = clock::now_ms();
	// 1. Narrow 720 px: lit Home tab + unspaced chat crumb in top bar (surface.page + text.one).
	{
		let (mut cx, window, frame) = open_in(size(px(720.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_loose".into()));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		// A short title, whole at 720 beside the bar's keys, so it shows no tip.
		let record = lesson_fixture::plain_chat_record("talk_loose", "Finals week", None, false);
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.one));
		let check_tone = |rest: Rgba<u8>, active: Rgba<u8>, label: &str| assert_lit_contrast(rest, active, ink_px, 12, WORDS_FLOOR, label);
		let rest_pic = headless::picture(&mut cx, window, "hover-home-crumb-rest");
		let (home_b, title_b, more_b) = (
			bounds_of(&mut cx, window, ctl("nav", "home")),
			bounds_of(&mut cx, window, ctl("head", "title")),
			bounds_of(&mut cx, window, ctl("head", "more")),
		);
		let (home_rest, title_rest, more_rest) = (bg_pixel(&rest_pic, home_b), bg_pixel(&rest_pic, title_b), bg_pixel(&rest_pic, more_b));

		hover_at(&mut cx, window, home_b.center());
		let home_pic = headless::picture(&mut cx, window, "hover-home-crumb-tab");
		check_tone(home_rest, bg_pixel(&home_pic, home_b), "narrow home crumb tab hover");

		hover_at(&mut cx, window, title_b.center());
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let tip_present = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).is_some()).unwrap();
		assert!(!tip_present, "uncut Home crumb title unexpectedly showed a bar-tip:card tooltip");
		let title_pic = headless::picture(&mut cx, window, "hover-home-crumb-title");
		check_tone(title_rest, bg_pixel(&title_pic, title_b), "narrow home crumb title hover");
		save_shot(&title_pic, "08-home-crumb-title-hover", Some(top_bar_crop(620., 76.)));

		hover_at(&mut cx, window, more_b.center());
		let more_hover_pic = headless::picture(&mut cx, window, "hover-home-crumb-more-hover");
		check_tone(more_rest, bg_pixel(&more_hover_pic, more_b), "narrow home crumb more hover");

		click_and_settle(&mut cx, window, ctl("head", "more"));
		unhover(&mut cx, window);
		let more_open_pic = headless::picture(&mut cx, window, "hover-home-crumb-more-open");
		check_tone(more_rest, bg_pixel(&more_open_pic, more_b), "narrow home crumb more open");
		save_shot(&more_open_pic, "09-home-crumb-more-open", Some(top_bar_crop(620., 240.)));
	}

	// 2. Wide 1440 px: Home tab uses surface.page + text.one (>= 7:1), no crumb in top bar, sheet header hosts title + More.
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson("talk_loose".into()));
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		let record = lesson_fixture::plain_chat_record("talk_loose", "Plan my finals week", None, false);
		cx.update(|cx| lesson.update(cx, |p, cx| p.apply_record(record, false, cx)));
		settle(&mut cx, window);
		unhover(&mut cx, window);

		let (bar_b, home_b, home_txt_b, title_b) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg("top-bar")).bounds(),
					window.find(ctl("nav", "home")).bounds(),
					window.find(ElementId::Name("txt:nav:home".into())).bounds(),
					window.find(ctl("head", "title")).bounds(),
				)
			})
			.unwrap();
		assert!(title_b.top() >= bar_b.bottom(), "wide unspaced Home chat title must sit in sheet-head, not top bar");
		let pic = headless::picture(&mut cx, window, "hover-wide-home-tab");
		let home_bg = bg_pixel(&pic, home_b);
		let beside_home = sample_pixel(&pic, home_b.right() + px(3.), home_b.center().y);
		assert!(pixel_luminance(home_bg) > pixel_luminance(beside_home), "lit Home tab did not light ({home_bg:?} beside {beside_home:?})");
		assert_rendered_fg(&pic, home_txt_b, home_bg, 0.0, WORDS_FLOOR, "wide lit Home tab text");
	}
}

#[test]
fn lit_home_unspaced_crumbs_keep_contrast_and_skip_uncut_tooltips() {
	check_home_unspaced_crumb();
}

fn check_unspaced_mock_pill_and_segmented() {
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
	screens_mock::prepare_running_code(&mut cx, window, &frame);
	unhover(&mut cx, window);

	let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.one));
	let pill_b = bounds_of(&mut cx, window, ctl("mock", "q-2"));
	let rest_pic = headless::picture(&mut cx, window, "hover-unspaced-mock-rest");
	let pill_rest = bg_pixel(&rest_pic, pill_b);
	assert!(pixel_contrast(ink_px, pill_rest) >= PANEL_WORDS_FLOOR, "unspaced Mock active pill rest contrast < {PANEL_WORDS_FLOOR}:1");
	assert_rendered_fg(&rest_pic, pill_b, pill_rest, 4.0, PANEL_WORDS_FLOOR, "unspaced Mock active pill rest");

	// Under the pointer the pill is a lit tile under the pointer, which keeps the lower floor.
	hover_at(&mut cx, window, pill_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-unspaced-mock-hover");
	let pill_hover = bg_pixel(&hover_pic, pill_b);
	assert!(pixel_contrast(ink_px, pill_hover) >= WORDS_FLOOR, "unspaced Mock active pill hover contrast < {WORDS_FLOOR}:1");
	assert_rendered_fg(&hover_pic, pill_b, pill_hover, 4.0, WORDS_FLOOR, "unspaced Mock active pill hover");

	// Check `segmented` (`choice:mock-language`): picked vs unpicked + unpicked fg at rest & hover.
	let unselected_b = bounds_of(&mut cx, window, ctl("mock", "lang-python"));
	let picked_b = bounds_of(&mut cx, window, ctl("mock", "lang-javascript"));
	let unpicked_txt = bounds_of(&mut cx, window, ElementId::Name("txt:mock:lang-python".into()));
	let picked_txt = bounds_of(&mut cx, window, ElementId::Name("txt:mock:lang-javascript".into()));
	let well_px = bg_pixel(&rest_pic, unselected_b);
	let picked_px = bg_pixel(&rest_pic, picked_b);
	assert_rendered_fg(&rest_pic, unpicked_txt, well_px, 0.0, PANEL_WORDS_FLOOR, "segmented unpicked rest");
	assert_rendered_fg(&rest_pic, picked_txt, picked_px, 0.0, PANEL_WORDS_FLOOR, "segmented picked rest");
	assert!(max_channel_diff(well_px, picked_px) >= 8, "segmented picked tile invisible vs well: well={:?}, picked={:?}", well_px.0, picked_px.0);
	save_shot(&hover_pic, "17-unspaced-mock-pill", Some(Bounds::new(point((pill_b.left() - px(48.)).max(px(0.)), (pill_b.top() - px(24.)).max(px(0.))), size(px(560.), px(260.)))));
	hover_at(&mut cx, window, unselected_b.center());
	let seg_hover_pic = headless::picture(&mut cx, window, "hover-segmented-unpicked");
	let seg_hover_bg = bg_pixel(&seg_hover_pic, unselected_b);
	assert!(max_channel_diff(well_px, seg_hover_bg) >= 6, "segmented unpicked hover invisible");
	assert_rendered_fg(&seg_hover_pic, unpicked_txt, seg_hover_bg, 0.0, PANEL_WORDS_FLOOR, "segmented unpicked hover");
}

#[test]
fn mock_crumb_plus_unspaced_mock_pill_keep_contrast() {
	let now = clock::now_ms();
	{
		let (mut cx, window, frame) = open_in(
			size(px(1440.), px(HEIGHT)),
			move |_| space_snapshot(now, CORAL_INDEX, false),
			Place::Mock { space: "spc_prob".into(), mock: "mock_11223344".into() },
		);
		screens_mock::prepare_running_text(&mut cx, window, &frame);
		unhover(&mut cx, window);
		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
		let crumb_b = bounds_of(&mut cx, window, ctl("head", "mock-deadline"));
		let rest_pic = headless::picture(&mut cx, window, "hover-mock-crumb-rest");
		hover_at(&mut cx, window, crumb_b.center());
		let hover_pic = headless::picture(&mut cx, window, "hover-mock-crumb-hover");
		assert_lit_contrast(bg_pixel(&rest_pic, crumb_b), bg_pixel(&hover_pic, crumb_b), ink_px, 10, WORDS_FLOOR, "mock deadline crumb hover");
		save_shot(&hover_pic, "11-mock-crumb-hover", Some(top_bar_crop(620., 76.)));
	}
	check_unspaced_mock_pill_and_segmented();
}

fn check_floating_popups() {
	let now = clock::now_ms();
	{
		let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		click_and_settle(&mut cx, window, ctl("progress", "ideas"));
		unhover(&mut cx, window);
		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
		let row_b = bounds_of(&mut cx, window, ctl("menu", "progress-ideas-row-0"));
		let popup_b = bounds_of(&mut cx, window, reg("menu:progress-ideas"));
		let card_px = bg_pixel(&headless::picture(&mut cx, window, "hover-ideas-rest"), row_b);
		hover_at(&mut cx, window, row_b.center());
		let pic = headless::picture(&mut cx, window, "hover-ideas-row");
		assert_lit_contrast(card_px, bg_pixel(&pic, row_b), ink_px, 8, PANEL_WORDS_FLOOR, "Ideas floating row hover");
		save_shot(&pic, "12-ideas-row-hover", Some(Bounds::new(point(popup_b.left() - px(24.), popup_b.top() - px(24.)), size(popup_b.size.width + px(48.), popup_b.size.height + px(48.)))));
	}
	{
		let (mut cx, window, frame) = open_in(
			size(px(1440.), px(HEIGHT)),
			move |_| space_snapshot(now, CORAL_INDEX, true),
			Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
		);
		cx.update(|cx| {
			frame.update(cx, |f, cx| f.notify_notice(NoticeSpec { space_color: Some(CORAL_INDEX), words: "Couldn't sync CSE 29 files.".into(), error: true, undo: None }, cx));
		});
		settle(&mut cx, window);
		unhover(&mut cx, window);
		let ink_px = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));

		// Confirm cancel/secondary on left, primary on right, and disabled Mark done ignores hover.
		let (not_yet_b, done_b) = (bounds_of(&mut cx, window, ctl("overdue-notice", "not-yet")), bounds_of(&mut cx, window, ctl("overdue-notice", "done")));
		assert!(not_yet_b.right() <= done_b.left(), "overdue-notice Not yet must sit left of Mark done");
		let before_done = headless::picture(&mut cx, window, "hover-overdue-disabled-rest");
		let done_rest = bg_pixel(&before_done, done_b);
		hover_at(&mut cx, window, done_b.center());
		let after_done = headless::picture(&mut cx, window, "hover-overdue-disabled-hover");
		assert_eq!(max_channel_diff(done_rest, bg_pixel(&after_done, done_b)), 0, "disabled Mark done reacted to hover");

		let overdue_b = bounds_of(&mut cx, window, ctl("overdue-notice", "check-dl_ps4"));
		let card_px = bg_pixel(&before_done, overdue_b);
		let muted_b = bounds_of(&mut cx, window, ElementId::Name("cut:overdue-notice:space-dl_ps4".into()));
		hover_at(&mut cx, window, overdue_b.center());
		let overdue_pic = headless::picture(&mut cx, window, "hover-overdue-row");
		let row_hover_px = bg_pixel(&overdue_pic, overdue_b);
		assert_lit_contrast(card_px, row_hover_px, ink_px, 8, PANEL_WORDS_FLOOR, "overdue-notice check row hover");
		assert_rendered_fg(&overdue_pic, muted_b, row_hover_px, 0.0, PANEL_WORDS_FLOOR, "overdue-notice muted space ink on hover");
		let slot_b = bounds_of(&mut cx, window, reg("corner-slot"));
		let crop = Bounds::new(point(slot_b.left() - px(24.), slot_b.top() - px(20.)), size(slot_b.size.width + px(48.), slot_b.size.height + px(40.)));
		save_shot(&overdue_pic, "13-overdue-row-hover", Some(crop));

		let notice_words_b = bounds_of(&mut cx, window, ElementId::Name("txt:notice:words-1".into()));
		assert_rendered_fg(&overdue_pic, notice_words_b, bg_pixel(&overdue_pic, notice_words_b), 0.0, PANEL_WORDS_FLOOR, "floating error notice text");
		let close_b = bounds_of(&mut cx, window, ctl("notice", "close-1"));
		hover_at(&mut cx, window, close_b.center());
		let notice_pic = headless::picture(&mut cx, window, "hover-notice-close");
		assert_lit_contrast(bg_pixel(&before_done, close_b), bg_pixel(&notice_pic, close_b), ink_px, 8, PANEL_WORDS_FLOOR, "notice close × hover");
		save_shot(&notice_pic, "14-notice-close-hover", Some(crop));
	}
}

fn check_space_check_offer_buttons() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, CORAL_INDEX, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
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
	// No screen the frame rules read shows this card, so its lit keys are read here.
	let lit = cx.update_window(window, |_, window, _| rules::lit_breaches(&window.elements())).unwrap();
	assert!(lit.is_empty(), "{}", lit.join("\n"));

	let bar_ink = cx.update(|cx| headless::pixel_of(cx.look().tokens.bar.ink));
	let (skip_b, run_b, card_b) = (
		bounds_of(&mut cx, window, ctl("space-notice", "skip")),
		bounds_of(&mut cx, window, ctl("space-notice", "run")),
		bounds_of(&mut cx, window, reg("space-notice")),
	);
	assert!(skip_b.right() <= run_b.left(), "space_check Skip must sit left of Run check");
	let run_txt_b = bounds_of(&mut cx, window, ElementId::Name("txt:space-notice:run".into()));
	let rest_pic = headless::picture(&mut cx, window, "hover-space-check-coral-rest");
	let (skip_rest, run_rest) = (bg_pixel(&rest_pic, skip_b), bg_pixel(&rest_pic, run_b));
	assert!(max_channel_diff(run_rest, skip_rest) <= 6, "a notice holds no lit key: Coral Run check is not Skip's plain tile: {run_rest:?} vs {skip_rest:?}");
	assert_rendered_fg(&rest_pic, run_txt_b, run_rest, 0.0, PANEL_WORDS_FLOOR, "space_check Coral Run check rest");
	hover_at(&mut cx, window, run_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-space-check-coral-run");
	let run_hover = bg_pixel(&hover_pic, run_b);
	assert_lit_contrast(run_rest, run_hover, bar_ink, 8, WORDS_FLOOR, "space_check Coral Run check hover");
	assert_rendered_fg(&hover_pic, run_txt_b, run_hover, 0.0, WORDS_FLOOR, "space_check Coral Run check hover fg");
	let crop = Bounds::new(point(card_b.left() - px(20.), card_b.top() - px(20.)), size(card_b.size.width + px(40.), card_b.size.height + px(40.)));
	save_shot(&hover_pic, "20-space-check-buttons", Some(crop));

	// Outside a space: Settings has no space, so the window takes the tint a page outside a space has.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	let outside = crate::look::tint::space_color(None).to_rgb();
	let drawn = cx.update(|cx| cx.look().tokens.tint.to_rgb());
	assert!(
		[(drawn.r, outside.r), (drawn.g, outside.g), (drawn.b, outside.b)].iter().all(|(a, b)| (a - b).abs() < 0.01),
		"the Run check test's second half must draw outside a space, not in Coral"
	);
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
	let rest_pic = headless::picture(&mut cx, window, "hover-space-check-unspaced-rest");
	let (skip_rest, run_rest) = (bg_pixel(&rest_pic, skip_b), bg_pixel(&rest_pic, run_b));
	assert!(max_channel_diff(run_rest, skip_rest) <= 6, "a notice holds no lit key: unspaced Run check is not Skip's plain tile: {run_rest:?} vs {skip_rest:?}");
	assert_rendered_fg(&rest_pic, run_txt_b, run_rest, 0.0, PANEL_WORDS_FLOOR, "space_check unspaced Run check rest");
	hover_at(&mut cx, window, run_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-space-check-unspaced-hover");
	assert_lit_contrast(run_rest, bg_pixel(&hover_pic, run_b), bar_ink, 6, WORDS_FLOOR, "space_check unspaced Run check hover");
}

fn check_filter_clear() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_files_snapshot(now),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	// Command F opens the Chats and files sheet with its Find field.
	cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let clear_b = bounds_of(&mut cx, window, ctl("progress", "chat-filter-clear"));
	let well_b = bounds_of(&mut cx, window, reg("progress:find"));
	let rest_pic = headless::picture(&mut cx, window, "hover-filter-clear-rest");
	hover_at(&mut cx, window, clear_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-filter-clear-hover");
	let delta = max_channel_diff(bg_pixel(&rest_pic, clear_b), bg_pixel(&hover_pic, clear_b));
	assert!(delta >= 12, "the sheet's Find clear × hover was invisible (delta={delta})");
	save_shot(&hover_pic, "15-filter-clear-hover", Some(Bounds::new(point(well_b.left() - px(12.), well_b.top() - px(12.)), size(well_b.size.width + px(24.), well_b.size.height + px(24.)))));
}

fn check_floating_menu_danger_row() {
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
	click_and_settle(&mut cx, window, ctl("probe", "open-float"));
	unhover(&mut cx, window);

	let row_b = bounds_of(&mut cx, window, ctl("menu", "probe-danger"));
	let rest_pic = headless::picture(&mut cx, window, "hover-floating-menu-danger-rest");
	let card_px = bg_pixel(&rest_pic, row_b);
	assert_rendered_fg(&rest_pic, row_b, card_px, 4.0, PANEL_WORDS_FLOOR, "floating menu danger row rest");

	hover_at(&mut cx, window, row_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-floating-menu-danger-hover");
	let hover_bg = bg_pixel(&hover_pic, row_b);
	assert!(pixel_luminance(hover_bg) > pixel_luminance(card_px), "floating menu danger row hover did not lift above card");
	assert_rendered_fg(&hover_pic, row_b, hover_bg, 4.0, PANEL_WORDS_FLOOR, "floating menu danger row hover");

	press_at(&mut cx, window, row_b.center());
	let press_pic = headless::picture(&mut cx, window, "hover-floating-menu-danger-press");
	assert_rendered_fg(&press_pic, row_b, bg_pixel(&press_pic, row_b), 4.0, PANEL_WORDS_FLOOR, "floating menu danger row press");
	release_at(&mut cx, window, point(px(2.), px(2.)));
}

#[test]
fn floating_popups_filter_clear_and_disabled_controls_behave_cleanly() {
	check_floating_popups();
	check_floating_menu_danger_row();
	check_space_check_offer_buttons();
	check_filter_clear();
}

fn check_palette_and_pressed_states() {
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
				.child(keys::main("probe", "main", "Study", cx).on_click(|_, _, _| {}))
				.child(keys::danger("probe", "del", "Delete", cx).on_click(|_, _, _| {}))
				.child(unspaced)
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(900.), px(200.)), |_, cx| cx.new(|_| PaletteProbe));
	unhover(&mut cx, window);

	let (words_px, danger_ink_px) = cx.update(|cx| {
		let t = &cx.look().tokens;
		(headless::pixel_of(t.text.one), headless::pixel_of(t.text.max))
	});
	let rest_pic = headless::picture(&mut cx, window, "hover-palette-rest");

	// The main key is one lit tile in any space, so one key is checked.
	let b = bounds_of(&mut cx, window, ctl("probe", "main"));
	hover_at(&mut cx, window, b.center());
	let h_pic = headless::picture(&mut cx, window, "hover-main-key");
	assert_lit_contrast(bg_pixel(&rest_pic, b), bg_pixel(&h_pic, b), words_px, 8, WORDS_FLOOR, "main key hover");
	save_shot(&h_pic, "16-main-key-hover", None);
	press_at(&mut cx, window, b.center());
	let p_pic = headless::picture(&mut cx, window, "press-main-key");
	assert!(pixel_contrast(words_px, bg_pixel(&p_pic, b)) >= WORDS_FLOOR, "main key pressed contrast < {WORDS_FLOOR}:1");
	release_at(&mut cx, window, b.center());

	let del_b = bounds_of(&mut cx, window, ctl("probe", "del"));
	let del_txt_b = bounds_of(&mut cx, window, ElementId::Name("txt:probe:del".into()));
	let del_rest = bg_pixel(&rest_pic, del_b);
	assert_rendered_fg(&rest_pic, del_txt_b, del_rest, 0.0, WORDS_FLOOR, "danger rest");
	hover_at(&mut cx, window, del_b.center());
	let del_h = headless::picture(&mut cx, window, "hover-danger");
	let del_h_px = bg_pixel(&del_h, del_b);
	assert!(pixel_contrast(danger_ink_px, del_h_px) >= WORDS_FLOOR, "danger hover contrast < {WORDS_FLOOR}:1");
	assert_rendered_fg(&del_h, del_txt_b, del_h_px, 0.0, WORDS_FLOOR, "danger hover fg");
	press_at(&mut cx, window, del_b.center());
	let del_p = headless::picture(&mut cx, window, "press-danger");
	let del_p_px = bg_pixel(&del_p, del_b);
	assert!(pixel_contrast(danger_ink_px, del_p_px) >= WORDS_FLOOR, "danger pressed contrast < {WORDS_FLOOR}:1");
	assert_rendered_fg(&del_p, del_txt_b, del_p_px, 0.0, WORDS_FLOOR, "danger press fg");
	release_at(&mut cx, window, del_b.center());

	let unsp_b = bounds_of(&mut cx, window, ctl("probe", "unspaced"));
	assert!(pixel_contrast(words_px, bg_pixel(&rest_pic, unsp_b)) >= WORDS_FLOOR, "unspaced space_row_key rest contrast < {WORDS_FLOOR}:1");
	hover_at(&mut cx, window, unsp_b.center());
	let unsp_h = headless::picture(&mut cx, window, "hover-unspaced-key");
	assert!(pixel_contrast(words_px, bg_pixel(&unsp_h, unsp_b)) >= WORDS_FLOOR, "unspaced space_row_key hover contrast < {WORDS_FLOOR}:1");
	save_shot(&unsp_h, "18-space-key", None);
}

fn check_onboarding_approval_verdicts_and_row_keys() {
	let now = clock::now_ms();
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Home);
		let _ = cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("onboarding", "start"));
		let step_b = bounds_of(&mut cx, window, ElementId::Name("txt:onboarding:step-num-1".into()));
		let pic = headless::picture(&mut cx, window, "onboarding-step-badge");
		let box_b = Bounds::new(point(step_b.center().x - px(12.), step_b.center().y - px(12.)), size(px(24.), px(24.)));
		let badge_bg = bg_pixel(&pic, box_b);
		// The step bar sits on the fog above the sheet.
		assert_rendered_fg(&pic, step_b, badge_bg, 0.0, WORDS_FLOOR, "onboarding step-num-1");
	}
	{
		let (mut cx, window, frame) = open_in(size(px(1440.), px(1060.)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::SavedLesson(CHAT_ID.into()));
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
		let status_fg = cx.update(|cx| headless::pixel_of(cx.look().tokens.text.max));
		let pic = headless::picture(&mut cx, window, "lesson-verdicts-approval");
		for id in ["txt:lesson:answered-0-verdict", "txt:lesson:answered-1-verdict", "txt:lesson:answered-2-verdict", "txt:lesson:concluded-3-outcome"] {
			let b = bounds_of(&mut cx, window, ElementId::Name(id.into()));
			let chip_px = sample_pixel(&pic, b.left() - px(4.), b.center().y);
			assert!(pixel_contrast(status_fg, chip_px) >= PANEL_WORDS_FLOOR, "verdict chip {id} token contrast < {PANEL_WORDS_FLOOR}:1");
			assert_rendered_fg(&pic, b, chip_px, 0.0, PANEL_WORDS_FLOOR, &format!("verdict chip {id}"));
		}
		let row_b = bounds_of(&mut cx, window, ctl("lesson", "plan-item-slides"));
		let chk_b = Bounds::new(point(row_b.left() + px(8.), row_b.top() + px(8.)), size(px(18.), px(18.)));
		let chk_bg = sample_pixel(&pic, chk_b.left() + px(3.5), chk_b.top() + px(3.5));
		assert_rendered_fg(&pic, chk_b, chk_bg, 3.5, PANEL_WORDS_FLOOR, "plan approval checked box");

		// Verify a row key's quiet ink (`Show solution`) across rest, hover, and press.
		let sol_b = bounds_of(&mut cx, window, ctl("lesson", "solution-3"));
		let sol_rest = bg_pixel(&pic, sol_b);
		assert_rendered_fg(&pic, sol_b, sol_rest, 4.0, PANEL_WORDS_FLOOR, "Show solution row key rest");
		hover_at(&mut cx, window, sol_b.center());
		let sol_h = headless::picture(&mut cx, window, "hover-on-well-solution");
		let sol_h_bg = bg_pixel(&sol_h, sol_b);
		assert!(max_channel_diff(sol_rest, sol_h_bg) >= 8, "row key Show solution hover invisible");
		assert_rendered_fg(&sol_h, sol_b, sol_h_bg, 4.0, PANEL_WORDS_FLOOR, "Show solution row key hover");
		press_at(&mut cx, window, sol_b.center());
		let sol_p = headless::picture(&mut cx, window, "press-on-well-solution");
		assert_rendered_fg(&sol_p, sol_b, bg_pixel(&sol_p, sol_b), 4.0, PANEL_WORDS_FLOOR, "Show solution row key press");
		release_at(&mut cx, window, sol_b.center());
	}
}

#[test]
fn main_danger_onboarding_approval_and_verdict_contrast_holds() {
	check_palette_and_pressed_states();
	check_onboarding_approval_verdicts_and_row_keys();
}

fn check_settings_highlight_row() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Settings);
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
	let rest_pic = headless::picture(&mut cx, window, "hover-settings-hl-rest");
	let rest_bg = bg_pixel(&rest_pic, row_b);
	assert_rendered_fg(&rest_pic, row_txt_b, rest_bg, 0.0, PANEL_WORDS_FLOOR, "Settings highlight row rest");

	// The picked row is a lit tile: under the pointer and pressed it keeps the lower floor.
	hover_at(&mut cx, window, row_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-settings-hl-hover");
	let hover_bg = bg_pixel(&hover_pic, row_b);
	assert!(max_channel_diff(rest_bg, hover_bg) >= 8, "Settings highlight row hover was invisible");
	assert_rendered_fg(&hover_pic, row_txt_b, hover_bg, 0.0, WORDS_FLOOR, "Settings highlight row hover");

	press_at(&mut cx, window, row_b.center());
	let press_pic = headless::picture(&mut cx, window, "hover-settings-hl-press");
	assert_rendered_fg(&press_pic, row_txt_b, bg_pixel(&press_pic, row_b), 0.0, WORDS_FLOOR, "Settings highlight row press");
	release_at(&mut cx, window, row_b.center());
}

fn check_nearest_deadline_and_uncut_row() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| coral_files_snapshot(now),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
	);
	unhover(&mut cx, window);

	// The nearest deadline's large words sit straight on the fog, and on a lit tile under the pointer.
	let row_b = bounds_of(&mut cx, window, ctl("progress", "nearest"));
	let title_b = bounds_of(&mut cx, window, ElementId::Name("cut:progress:nearest-title".into()));
	let rest_pic = headless::picture(&mut cx, window, "hover-nearest-deadline-rest");
	let row_rest = bg_pixel(&rest_pic, row_b);
	assert_rendered_fg(&rest_pic, title_b, row_rest, 0.0, WORDS_FLOOR, "the nearest deadline at rest");

	hover_at(&mut cx, window, row_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-nearest-deadline-hover");
	let row_hover = bg_pixel(&hover_pic, row_b);
	assert!(max_channel_diff(row_rest, row_hover) >= 6, "the nearest deadline's row did not lift under the pointer");
	assert_rendered_fg(&hover_pic, title_b, row_hover, 0.0, WORDS_FLOOR, "the nearest deadline under the pointer");
	let crop = Bounds::new(point((row_b.left() - px(20.)).max(px(0.)), (row_b.top() - px(20.)).max(px(0.))), size(row_b.size.width + px(40.), row_b.size.height + px(40.)));
	save_shot(&hover_pic, "22-nearest-deadline-hover", Some(crop));

	// The lesson tile is brighter glass on the space's panel: at rest it keeps the panel floor, and
	// under the pointer, like any lit tile, the lit tile's floor.
	let tile_b = bounds_of(&mut cx, window, ctl("progress", "lesson"));
	let name_b = bounds_of(&mut cx, window, ElementId::Name("cut:progress:lesson-name".into()));
	unhover(&mut cx, window);
	let rest_pic = headless::picture(&mut cx, window, "hover-lesson-tile-rest");
	assert_rendered_fg(&rest_pic, name_b, bg_pixel(&rest_pic, tile_b), 0.0, PANEL_WORDS_FLOOR, "the lesson tile at rest");
	hover_at(&mut cx, window, tile_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-lesson-tile-hover");
	assert!(max_channel_diff(bg_pixel(&rest_pic, tile_b), bg_pixel(&hover_pic, tile_b)) >= 6, "the lesson tile did not lift under the pointer");
	assert_rendered_fg(&hover_pic, name_b, bg_pixel(&hover_pic, tile_b), 0.0, WORDS_FLOOR, "the lesson tile under the pointer");

	// Hover an uncut chat row in the Chats and files sheet for 2 s: it must NOT show a redundant tooltip.
	click_and_settle(&mut cx, window, ctl("progress", "chats-and-files"));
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
	assert!(!any_tip, "an uncut chat row in the sheet unexpectedly rendered a tooltip");
}

fn check_graph_topic_tab_no_corner_bleed() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(HEIGHT)),
		move |_| space_snapshot(now, CORAL_INDEX, false),
		Place::Space { id: "spc_prob".into(), page: SpacePage::Graph },
	);
	screens_graph::prepare_space_graph(&mut cx, window, &frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
	});
	settle(&mut cx, window);
	unhover(&mut cx, window);

	let tab_b = bounds_of(&mut cx, window, ctl("graph", "topic-tab"));
	let rest_pic = headless::picture(&mut cx, window, "hover-topic-tab-rest");
	let corner_pt = point(tab_b.left() + px(0.5), tab_b.top() + px(0.5));
	let corner_rest = sample_pixel(&rest_pic, corner_pt.x, corner_pt.y);
	let inner_rest = sample_pixel(&rest_pic, tab_b.center().x, tab_b.top() + px(3.));

	hover_at(&mut cx, window, tab_b.center());
	let hover_pic = headless::picture(&mut cx, window, "hover-topic-tab-hover");
	let corner_hover = sample_pixel(&hover_pic, corner_pt.x, corner_pt.y);
	let inner_hover = sample_pixel(&hover_pic, tab_b.center().x, tab_b.top() + px(3.));
	assert!(
		max_channel_diff(corner_rest, corner_hover) <= 2,
		"topic-tab hover wash bled past its rounded top-left corner: rest={:?} -> hover={:?}",
		corner_rest.0,
		corner_hover.0
	);
	assert!(pixel_luminance(inner_hover) > pixel_luminance(inner_rest), "topic-tab interior did not lift on hover");
}

#[test]
fn settings_highlight_banner_topic_tab_and_uncut_row_tips_hold() {
	check_settings_highlight_row();
	check_nearest_deadline_and_uncut_row();
	check_graph_topic_tab_no_corner_bleed();
}

/// Under the pointer a part changes tone and never size or place: an open answer choice (which once
/// rose 3 points) keeps its box while pointed at and pressed, and the teacher's key while pointed at.
#[test]
fn an_open_choice_and_the_teachers_key_change_tone_but_never_size_or_place_under_the_pointer() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Picked, &mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| {
		let scroll = frame.read(cx).lesson().read(cx).column.clone();
		scroll.set_offset(point(px(0.), -scroll.max_offset().y));
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	unhover(&mut cx, window);
	let choice = ctl("lesson", "choice-0");
	let key = ctl("nav", "teacher");
	let (choice_rest, key_rest) = (bounds_of(&mut cx, window, choice.clone()), bounds_of(&mut cx, window, key.clone()));
	let rest_pic = headless::picture(&mut cx, window, "hover-choice-rest");
	let face_rest = bg_pixel(&rest_pic, choice_rest);

	hover_at(&mut cx, window, choice_rest.center());
	assert_eq!(bounds_of(&mut cx, window, choice.clone()), choice_rest, "an open choice moved or resized under the pointer");
	let hover_pic = headless::picture(&mut cx, window, "hover-choice-hover");
	assert!(max_channel_diff(face_rest, bg_pixel(&hover_pic, choice_rest)) >= 4, "an open choice did not change tone under the pointer");
	press_at(&mut cx, window, choice_rest.center());
	assert_eq!(bounds_of(&mut cx, window, choice.clone()), choice_rest, "an open choice moved or resized while pressed");
	release_at(&mut cx, window, point(px(2.), px(HEIGHT - 4.)));

	hover_at(&mut cx, window, key_rest.center());
	assert_eq!(bounds_of(&mut cx, window, key), key_rest, "the teacher's key moved or resized under the pointer");
}

/// Words on a glass panel keep `PANEL_WORDS_FLOOR`: a Settings card's label and quiet hint, a sheet's headline and a
/// menu row, each against the glass under it as drawn. A later change to a tone cannot lower this quietly.
#[test]
fn words_on_a_glass_panel_keep_the_panel_floor() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, false), Place::Settings);
	screens_settings::prepare_settings(&mut cx, window, &frame);
	unhover(&mut cx, window);
	let pic = headless::picture(&mut cx, window, "panel-words-settings-card");
	for id in ["txt:settings:lbl-startup-sound", "txt:settings:hint-sounds"] {
		let words = bounds_of(&mut cx, window, ElementId::Name(id.into()));
		let bg = sample_pixel(&pic, words.left() - px(6.), words.center().y);
		assert_rendered_fg(&pic, words, bg, 0.0, PANEL_WORDS_FLOOR, &format!("a Settings card's {id}"));
	}

	// A quiet key (a rim-free tile) on that card keeps the panel floor too: at rest, under the pointer and pressed.
	let (key, words) = (bounds_of(&mut cx, window, ctl("settings", "reveal-data")), bounds_of(&mut cx, window, ElementId::Name("txt:settings:reveal-data".into())));
	let rest = headless::picture(&mut cx, window, "panel-words-quiet-key-rest");
	assert_rendered_fg(&rest, words, bg_pixel(&rest, key), 0.0, PANEL_WORDS_FLOOR, "a quiet key's words at rest");
	hover_at(&mut cx, window, key.center());
	let over = headless::picture(&mut cx, window, "panel-words-quiet-key-hover");
	assert!(max_channel_diff(bg_pixel(&rest, key), bg_pixel(&over, key)) >= 6, "a quiet key did not lift under the pointer");
	assert_rendered_fg(&over, words, bg_pixel(&over, key), 0.0, PANEL_WORDS_FLOOR, "a quiet key's words under the pointer");
	press_at(&mut cx, window, key.center());
	let held = headless::picture(&mut cx, window, "panel-words-quiet-key-press");
	assert!(max_channel_diff(bg_pixel(&over, key), bg_pixel(&held, key)) >= 4, "a quiet key did not lift further when pressed");
	assert_rendered_fg(&held, words, bg_pixel(&held, key), 0.0, PANEL_WORDS_FLOOR, "a quiet key's words pressed");
	release_at(&mut cx, window, point(px(2.), px(HEIGHT - 4.)));

	let (mut cx, window, _) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	unhover(&mut cx, window);
	let panel = bounds_of(&mut cx, window, reg("progress:panel"));
	let words = bounds_of(&mut cx, window, ElementId::Name("txt:progress:chats-and-files".into()));
	let pic = headless::picture(&mut cx, window, "panel-words-space-panel");
	assert_rendered_fg(&pic, words, sample_pixel(&pic, panel.left() + px(4.), words.center().y), 0.0, PANEL_WORDS_FLOOR, "the Chats and files row on the space's panel");
	click_and_settle(&mut cx, window, ctl("progress", "chats-and-files"));
	unhover(&mut cx, window);
	let sheet = bounds_of(&mut cx, window, reg("chats-files:sheet"));
	let words = bounds_of(&mut cx, window, ElementId::Name("txt:chats-files:name".into()));
	let pic = headless::picture(&mut cx, window, "panel-words-sheet");
	assert_rendered_fg(&pic, words, sample_pixel(&pic, sheet.left() + px(4.), words.center().y), 0.0, PANEL_WORDS_FLOOR, "the Chats and files sheet's name");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	click_and_settle(&mut cx, window, ctl("nav", "app"));
	unhover(&mut cx, window);
	let row = bounds_of(&mut cx, window, ctl("menu", "settings"));
	let label = bounds_of(&mut cx, window, ElementId::Name("cut:menu:settings".into()));
	let pic = headless::picture(&mut cx, window, "panel-words-menu");
	assert_rendered_fg(&pic, label, sample_pixel(&pic, row.left() + px(3.), row.center().y), 0.0, PANEL_WORDS_FLOOR, "a menu row's words");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	// A dialog is a glass panel too, over the window's own background inside it.
	assert!(cx.update_window(window, |_, window, cx| crate::kit::popup::open("space-more:spc_prob", window, cx)).unwrap());
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("menu", "delete-space"));
	unhover(&mut cx, window);
	let dialog = bounds_of(&mut cx, window, reg("dialog:ask-space"));
	let body = bounds_of(&mut cx, window, ElementId::Name("txt:ask-space:body".into()));
	let pic = headless::picture(&mut cx, window, "panel-words-dialog");
	assert_rendered_fg(&pic, body, sample_pixel(&pic, dialog.left() + px(8.), body.center().y), 0.0, PANEL_WORDS_FLOOR, "a dialog's words");
}

/// A tab's tags (its new files and its days left) at the quiet tone keep the words floor on an
/// unlit tab and on the open tab's lit glass, at rest and under the pointer.
#[test]
fn a_tabs_tags_keep_contrast_on_an_unlit_tab_and_on_the_lit_glass() {
	let now = clock::now_ms();
	// On Home every space's tab is unlit; with a space open, its tab is lit. Opening a space marks
	// its new files seen, so its "2 New" is read on Home.
	let checks = [(Place::Home, vec![("space-spc_prob", "work-spc_prob"), ("space-spc_prob", "days-spc_prob"), ("space-spc_span", "days-spc_span")]), (Place::Space { id: "spc_lin".into(), page: SpacePage::Progress }, vec![("space-spc_lin", "days-spc_lin")])];
	for (place, tags) in checks {
		let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), place);
		settle(&mut cx, window);
		for (tab, tag) in tags {
			let (key_b, tag_b) = (bounds_of(&mut cx, window, ctl("nav", tab)), bounds_of(&mut cx, window, ElementId::Name(format!("txt:nav:{tag}").into())));
			unhover(&mut cx, window);
			let rest = headless::picture(&mut cx, window, &format!("hover-tag-{tag}-rest"));
			assert_rendered_fg(&rest, tag_b, bg_pixel(&rest, key_b), 0.0, WORDS_FLOOR, &format!("{tag} at rest"));
			hover_at(&mut cx, window, key_b.center());
			let over = headless::picture(&mut cx, window, &format!("hover-tag-{tag}-over"));
			assert_rendered_fg(&over, tag_b, bg_pixel(&over, key_b), 0.0, WORDS_FLOOR, &format!("{tag} under the pointer"));
		}
	}
}

/// The lesson's bright key in a space wears the lit tile, and its words keep the panel's floor on
/// that fill in a light space color and a dark one.
#[test]
fn the_lessons_bright_key_keeps_its_words_on_its_own_fill_in_a_light_and_a_dark_space() {
	let now = clock::now_ms();
	for (color, name) in [(GREEN_INDEX, "green"), (CORAL_INDEX, "coral")] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| space_snapshot(now, color, false), Place::SavedLesson(CHAT_ID.into()));
		lesson_views::prepare(lesson_views::LessonShows::ContinueTyped, &mut cx, window, &frame);
		unhover(&mut cx, window);
		let (key, words) = (bounds_of(&mut cx, window, ctl("lesson", "send")), bounds_of(&mut cx, window, ElementId::Name("txt:lesson:send".into())));
		let pic = headless::picture(&mut cx, window, &format!("bright-key-{name}"));
		assert_rendered_fg(&pic, words, bg_pixel(&pic, key), 0.0, PANEL_WORDS_FLOOR, &format!("the lesson's bright Send key in the {name} space"));
	}
}

/// Judges each of the red words `ids` against the panel just left of them, at the start dark layer
/// and the least.
fn check_red_words(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>, ids: &[&str]) {
	use gs_core::records::settings_look::DARK_LAYER_LEAST;

	let least = AppearanceSettingsRecord { background: Background::Fog, dark_layer: DARK_LAYER_LEAST as f32, ..AppearanceSettingsRecord::default() };
	for (layer, appearance) in [("start", AppearanceSettingsRecord::default()), ("least", least)] {
		cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(appearance, cx)));
		settle(cx, window);
		unhover(cx, window);
		let pic = headless::picture(cx, window, &format!("red-words-{layer}"));
		for id in ids {
			let words = bounds_of(cx, window, ElementId::Name((*id).to_owned().into()));
			let panel = sample_pixel(&pic, words.left() - px(6.), words.center().y);
			assert_rendered_fg(&pic, words, panel, 0.0, PANEL_WORDS_FLOOR, &format!("{id} at the {layer} dark layer"));
		}
	}
}

/// An error's red words keep the panel's floor where they show: a mock's Partly verdict and its
/// go-over error on its results, a failed chat's line on the teacher's sheet, and the top bar's
/// field error pill.
#[test]
fn an_errors_red_words_keep_the_panels_floor_on_a_mocks_results_the_teachers_sheet_and_a_field_pill() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Mock { space: "spc_prob".into(), mock: "mock_11223344".into() });
	screens_mock::prepare_results(&mut cx, window, &frame);
	cx.update(|cx| frame.update(cx, |f, cx| f.fail_lesson_start_fixture("Couldn't start the lesson.", cx)));
	check_red_words(&mut cx, window, &frame, &["txt:mock:verdict-q2", "txt:mock:go-over-error"]);

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Home);
	let failed = TalkSummary { id: "talk_failed".into(), title: "Summarize lecture 9".into(), running: false, answered: false, failed: true, in_terminal: false };
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { talks: vec![failed], ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	check_red_words(&mut cx, window, &frame, &["txt:teacher:failed-chat-talk_failed-says"]);

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(lesson_fixture::arrival_record(), false, cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("head", "title"));
	cx.update(|cx| page.update(cx, |p, cx| p.set_fixture_rename_error("Couldn't rename this lesson.", cx)));
	check_red_words(&mut cx, window, &frame, &["txt:head:rename-field-error"]);
}
