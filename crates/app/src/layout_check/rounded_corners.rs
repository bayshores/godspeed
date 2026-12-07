//! Pixel-level rounded-corner clipping guard across Graphite (dark) and Paper (light) themes.
//!
//! GPUI's `overflow_hidden()` clips children to the axis-aligned bounding rectangle, not the
//! rounded corner arc. These tests sample pixels strictly outside the curved corner arcs of
//! rounded sheets, flush-edge cards, printed figures, and the waiting desk slip so any unrounded
//! strip or image poking past a rounded corner fails immediately.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Bounds, Pixels, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use super::{HEIGHT, apply_paper, click_and_settle, lesson_fixture, lesson_views, max_channel_diff, open_in, sample_pixel, views};
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::lesson::Work;
use crate::pages::{Place, SpacePage};

/// Max per-channel delta allowed against the surrounding surface (tolerates the subtle dot grid).
const BG_TOLERANCE: u8 = 22;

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

/// Asserts that no exposed pixel along the straight bottom edge of `bounds` (inset past the 8 px
/// rounded corner arcs, and skipping any floating bottom toast's shadow band) carries `accent`.
fn assert_no_accent_along_bottom(picture: &Picture, bounds: Bounds<Pixels>, accent: image::Rgba<u8>, skip_x: Option<(f32, f32)>, label: &str) {
	let y = bounds.bottom() - px(1.);
	let left = f32::from(bounds.left()) + 10.;
	let right = f32::from(bounds.right()) - 10.;
	let mut x = left;
	while x <= right {
		if skip_x.is_some_and(|(lo, hi)| x >= lo && x <= hi) {
			x += 8.;
			continue;
		}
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

#[test]
fn space_sheets_have_crisp_rounded_corners_in_dark_and_paper() {
	let now_ms = clock::now_ms();
	for (paper, tag) in [(false, "corners-space-graphite-1500"), (true, "corners-space-paper-1500")] {
		let (mut cx, window, _frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		if paper {
			apply_paper(&mut cx, window);
		}
		let picture = headless::picture(&mut cx, window, tag);
		let (page_bg, accent, sheet_bounds, deadlines_bounds, made_bounds, toast_band) = cx
			.update_window(window, |_, window, cx| {
				let tokens = &cx.look().tokens;
				let accent = headless::pixel_of(tokens.sheet_lip_for(Some(2)));
				let toast_band = window
					.try_find(reg("overdue-notice"))
					.map(|el| (f32::from(el.bounds().left()) - 28., f32::from(el.bounds().right()) + 28.));
				(
					headless::pixel_of(tokens.surface.page),
					accent,
					window.find(reg("progress:sheet")).bounds(),
					window.try_find(reg("progress:deadlines-card")).map(|el| el.bounds()),
					window.try_find(reg("progress:made")).map(|el| el.bounds()),
					toast_band,
				)
			})
			.unwrap();

		assert_corners_clean(&picture, sheet_bounds, page_bg, &format!("{tag} middle sheet"));
		if !paper {
			let mid_x = sheet_bounds.left() + sheet_bounds.size.width * 0.25;
			let strip_px = sample_pixel(&picture, mid_x, sheet_bounds.bottom() - px(1.));
			assert!(
				max_channel_diff(strip_px, accent) <= 18,
				"{tag} middle sheet lost its inset bottom accent bar: got={:?}, expected={:?}",
				strip_px.0,
				accent.0,
			);
		} else {
			assert_no_accent_along_bottom(&picture, sheet_bounds, accent, toast_band, &format!("{tag} Paper middle sheet"));
		}
		if let Some(deadlines) = deadlines_bounds {
			assert_corners_clean(&picture, deadlines, page_bg, &format!("{tag} Deadlines card"));
			if paper {
				assert_no_accent_along_bottom(&picture, deadlines, accent, None, &format!("{tag} Paper Deadlines card"));
			}
		}
		if let Some(made) = made_bounds {
			assert_corners_clean(&picture, made, page_bg, &format!("{tag} Made card"));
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
			apply_paper(&mut cx, window);
		}
		let picture = headless::picture(&mut cx, window, tag);
		let (page_bg, viewport_h, sheet_card, deadlines_card, gap_card) = cx
			.update_window(window, |_, window, cx| {
				let bg = headless::pixel_of(cx.look().tokens.surface.page);
				let vh = window.viewport_size().height;
				let sheet = window
					.elements()
					.into_iter()
					.find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, "reg:home:sheet")))
					.expect("reg:home:sheet missing")
					.bounds();
				let deadlines = window.try_find(reg("home:deadlines")).map(|el| el.bounds());
				let gap = window.try_find(reg("home:teacher-gap")).map(|el| el.bounds());
				(bg, vh, sheet, deadlines, gap)
			})
			.unwrap();
		if sheet_card.top() >= px(0.) && sheet_card.bottom() <= viewport_h {
			assert_corners_clean(&picture, sheet_card, page_bg, &format!("{tag} middle sheet"));
		}
		if let Some(deadlines) = deadlines_card
			&& deadlines.top() >= px(0.)
			&& deadlines.bottom() <= viewport_h
		{
			assert_corners_clean(&picture, deadlines, page_bg, &format!("{tag} Deadlines card"));
		}
		if let Some(gap) = gap_card
			&& gap.top() >= px(0.)
			&& gap.bottom() <= viewport_h
		{
			assert_corners_clean(&picture, gap, page_bg, &format!("{tag} teacher question card"));
		}
	}
}

#[test]
fn lesson_figure_and_desk_slip_have_crisp_rounded_corners() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	// Toggle "As printed" so the figure renders white paper inside the dark Graphite well,
	// then scroll the reading column so the entire figure sits clear of the bottom composer & fades.
	click_and_settle(&mut cx, window, ctl("lesson", "as-printed"));
	cx.update_window(window, |_, window, cx| {
		let scroll_b = window.find(reg("scroll:lesson:column")).bounds();
		let fig_b = window.find(reg("lesson:figure-image")).bounds();
		let page = frame.read(cx).lesson().clone();
		let scroll = page.read(cx).column.clone();
		let cur_y = f32::from(scroll.offset().y);
		let desired_y = cur_y - (f32::from(fig_b.bottom()) - (f32::from(scroll_b.bottom()) - 40.)).max(0.);
		scroll.set_offset(gpui_kit::point(px(0.), px(desired_y)));
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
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
