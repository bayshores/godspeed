//! Pixel-level rounded-corner clipping guard across Graphite (dark) and Paper (light) themes.
//!
//! GPUI's `overflow_hidden()` clips children to the axis-aligned bounding rectangle, not the
//! rounded corner arc. These tests sample pixels strictly outside the curved corner arcs of
//! rounded sheets, flush-edge cards, printed figures, and the waiting desk slip so any unrounded
//! strip or image poking past a rounded corner fails immediately.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use super::{HEIGHT, click_and_settle, lesson_fixture, lesson_views, open_in, screens_deadlines, settle, views};
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::motion::moment::Moment;
use crate::pages::lesson::Work;
use crate::pages::{Place, SpacePage};

/// Max per-channel delta allowed against the surrounding surface (tolerates the subtle dot grid).
const BG_TOLERANCE: u8 = 22;

fn max_channel_diff(a: image::Rgba<u8>, b: image::Rgba<u8>) -> u8 {
	a.0.iter().zip(b.0).take(3).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
}

fn sample_pixel(picture: &Picture, x: Pixels, y: Pixels) -> image::Rgba<u8> {
	let px_x = (f32::from(x) * picture.scale).round().clamp(0., (picture.image.width().saturating_sub(1)) as f32) as u32;
	let px_y = (f32::from(y) * picture.scale).round().clamp(0., (picture.image.height().saturating_sub(1)) as f32) as u32;
	*picture.image.get_pixel(px_x, px_y)
}

/// Samples pixels strictly outside all four rounded corners of `bounds` (at `1.0 pt` inside the
/// bounding box corner, which is outside both `6 px` and `8 px` circular arcs) and asserts every
/// sample matches `bg` within `BG_TOLERANCE`.
fn assert_corners_clean(picture: &Picture, bounds: Bounds<Pixels>, bg: image::Rgba<u8>, label: &str) {
	let samples = [
		("top-left", bounds.left() + px(1.), bounds.top() + px(1.)),
		("top-right", bounds.right() - px(1.), bounds.top() + px(1.)),
		("bottom-left", bounds.left() + px(1.), bounds.bottom() - px(1.)),
		("bottom-left-strip", bounds.left() + px(2.), bounds.bottom() - px(0.75)),
		("bottom-right", bounds.right() - px(1.), bounds.bottom() - px(1.)),
		("bottom-right-strip", bounds.right() - px(2.), bounds.bottom() - px(0.75)),
	];
	for (corner, x, y) in samples {
		let got = sample_pixel(picture, x, y);
		let diff = max_channel_diff(got, bg);
		assert!(
			diff <= BG_TOLERANCE,
			"{label} {corner} corner bled past rounded arc at ({x:?}, {y:?}): got={:?}, expected bg={:?} (diff={diff})",
			got.0,
			bg.0,
		);
	}
}

/// Asserts that no pixel along the bottom `1 pt` of `bounds` carries `accent` (used on muted
/// completed/overdue cards so a space accent strip never leaks under a grey `Done` tile).
fn assert_no_accent_along_bottom(picture: &Picture, bounds: Bounds<Pixels>, accent: image::Rgba<u8>, label: &str) {
	let y = bounds.bottom() - px(1.);
	let left = f32::from(bounds.left()) + 2.;
	let right = f32::from(bounds.right()) - 2.;
	let mut x = left;
	while x <= right {
		let got = sample_pixel(picture, px(x), y);
		let diff = max_channel_diff(got, accent);
		assert!(
			diff > 24,
			"{label} leaked space accent along bottom edge at x={x}: got={:?}, accent={:?}",
			got.0,
			accent.0,
		);
		x += 8.;
	}
}

fn switch_to_paper(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
	settle(cx, window);
}

#[test]
fn deadlines_done_and_upcoming_cards_have_crisp_rounded_corners_in_dark_and_paper() {
	let now_ms = clock::now_ms();
	for (paper, tag) in [(false, "corners-deadlines-graphite-1500"), (true, "corners-deadlines-paper-1500")] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: "spc_prob".into(), page: SpacePage::Deadlines });
		screens_deadlines::prepare_space_deadlines(&mut cx, window, &frame);
		if paper {
			switch_to_paper(&mut cx, window);
		}
		let picture = headless::picture(&mut cx, window, tag);
		let (page_bg, accent, done_row, past_row, mid_row, pale_row) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				let accent = headless::pixel_of(tokens.sheet_lip_for(Some(2)));
				(
					headless::pixel_of(tokens.surface.page),
					accent,
					window.find(reg("deadlines:row-dl_hw3")).bounds(),
					window.find(reg("deadlines:row-dl_q2")).bounds(),
					window.find(reg("deadlines:row-dl_mid")).bounds(),
					window.find(reg("deadlines:row-dl_q3")).bounds(),
				)
			})
			.unwrap();

		assert_corners_clean(&picture, done_row, page_bg, &format!("{tag} Done card"));
		assert_corners_clean(&picture, past_row, page_bg, &format!("{tag} overdue card"));
		assert_corners_clean(&picture, mid_row, page_bg, &format!("{tag} upcoming card"));
		assert_corners_clean(&picture, pale_row, page_bg, &format!("{tag} pale upcoming card"));

		if !paper {
			assert_no_accent_along_bottom(&picture, done_row, accent, &format!("{tag} Done card"));
			assert_no_accent_along_bottom(&picture, past_row, accent, &format!("{tag} overdue card"));
			// Upcoming space card still paints its subtle 2 px inset bottom accent along the flat center.
			let mid_x = mid_row.left() + mid_row.size.width * 0.65;
			let strip_px = sample_pixel(&picture, mid_x, mid_row.bottom() - px(1.));
			assert!(
				max_channel_diff(strip_px, accent) <= 18,
				"{tag} upcoming card lost its inset bottom accent bar: got={:?}, expected={:?}",
				strip_px.0,
				accent.0,
			);
		}
	}
}

#[test]
fn home_cards_and_ticked_done_card_have_crisp_rounded_corners_in_dark_and_paper() {
	let now_ms = clock::now_ms();
	for (paper, width, tag) in [
		(false, 1440., "corners-home-graphite-1440"),
		(true, 1440., "corners-home-paper-1440"),
		(false, 640., "corners-home-graphite-640"),
	] {
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Home);
		if paper {
			switch_to_paper(&mut cx, window);
		}
		let picture = headless::picture(&mut cx, window, tag);
		let (page_bg, next_card, continue_card, spaces_card) = cx
			.update_window(window, |_, window, cx| {
				let bg = headless::pixel_of(cx.look().tokens.surface.page);
				let next = window.find(reg("home:starters")).bounds();
				let cont = window.try_find(reg("home:continue")).map(|el| el.bounds());
				let spaces = window.try_find(reg("home:spaces")).map(|el| el.bounds());
				(bg, next, cont, spaces)
			})
			.unwrap();
		assert_corners_clean(&picture, next_card, page_bg, &format!("{tag} next card"));
		if let Some(cont) = continue_card {
			assert_corners_clean(&picture, cont, page_bg, &format!("{tag} continue card"));
		}
		if let Some(spaces) = spaces_card {
			assert_corners_clean(&picture, spaces, page_bg, &format!("{tag} spaces card"));
		}

		// Tick the featured next deadline card Done on wide Graphite and verify zero bleed or leaked accent.
		if !paper && (width - 1440.).abs() < 1. {
			click_and_settle(&mut cx, window, ctl("home", "starter-deadline-done"));
			let ticked_pic = headless::picture(&mut cx, window, "corners-home-ticked-graphite-1440");
			let (accent, ticked_card) = cx
				.update_window(window, |_, window, cx| {
					let tokens = &cx.look().tokens;
					(headless::pixel_of(tokens.sheet_lip_for(Some(2))), window.find(reg("home:starters")).bounds())
				})
				.unwrap();
			assert_corners_clean(&ticked_pic, ticked_card, page_bg, "home ticked Done card");
			assert_no_accent_along_bottom(&ticked_pic, ticked_card, accent, "home ticked Done card");
		}
	}
}

#[test]
fn lesson_figure_and_desk_slip_have_crisp_rounded_corners() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	// Toggle "As printed" so the figure renders white paper inside the dark Graphite well.
	click_and_settle(&mut cx, window, ctl("lesson", "as-printed"));
	let printed_pic = headless::picture(&mut cx, window, "corners-lesson-printed-figure-1500");
	let (well_bg, figure_bounds) = cx
		.update_window(window, |_, window, cx| {
			(headless::pixel_of(cx.look().tokens.surface.well), window.find(reg("lesson:figure-image")).bounds())
		})
		.unwrap();
	assert_corners_clean(&printed_pic, figure_bounds, well_bg, "lesson printed figure");

	// Switch to waiting desk with a paper slip (`WorkStripes` top band over `sheet_backdrop`) and check its corners.
	let img = image::RgbaImage::from_pixel(120, 64, image::Rgba([245, 245, 242, 255]));
	let mut png = Vec::new();
	img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		page.update(cx, |p, cx| {
			let work = Work {
				turn_live: true,
				cause: TurnCause::Answer,
				number: Some(2),
				opened: Moment::now(cx),
				writing: None,
				approvals: Vec::new(),
				reading: Some(crate::records::lesson_items::FigureData {
					file: "Week 6 slides.pdf".into(),
					page_label: "Page 12".into(),
					caption: "False-positive tree diagram".into(),
					bytes: Arc::from(png),
				}),
				jobs: Vec::new(),
			};
			p.set_fixture_work(Some(work), vec!["Read Week 6 slides.pdf, p. 12".into()], cx);
		});
	});
	cx.background_executor.advance_clock(Duration::from_millis(500));
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		let page = frame.read(cx).lesson().clone();
		let scroll = page.read(cx).column.clone();
		scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y));
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	let desk_pic = headless::picture(&mut cx, window, "corners-lesson-desk-slip-1500");
	let (sheet_bg, slip_bounds) = cx
		.update_window(window, |_, window, cx| {
			(headless::pixel_of(cx.look().tokens.surface.sheet), window.find(reg("lesson:desk-paper")).bounds())
		})
		.unwrap();
	assert_corners_clean(&desk_pic, slip_bounds, sheet_bg, "lesson desk paper slip");
}
