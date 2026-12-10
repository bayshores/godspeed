//! Pixel-level rounded-corner clipping guard over the glass look.
//!
//! GPUI's `overflow_hidden()` clips children to the axis-aligned bounding rectangle, not the
//! rounded corner arc. These tests sample pixels strictly outside the curved corner arcs of
//! rounded sheets, flush-edge cards, printed figures, and the waiting desk slip so any unrounded
//! strip or image poking past a rounded corner fails immediately. The window's background is the
//! fog, so what a corner must match is not one color but the picture just outside the box.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Bounds, Context, Pixels, Render, Window, div, point, px, size};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use super::{HEIGHT, click_and_settle, lesson_fixture, lesson_views, max_channel_diff, open_in, sample_pixel, views};
use crate::headless::{self, Picture};
use crate::kit::{backdrop, ctl, glass, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::lesson::Work;
use crate::pages::{Place, SpacePage};

/// Max per-channel delta allowed against the picture just outside the box. The fog changes slowly
/// and a panel's shadow lies inside it, so a clean corner is the fog; a square glass corner differs
/// by the glass's own darkening, which over the darkest fog is smaller than over the lightest
/// (`the_corner_check_sees_a_square_glass_box` prints both).
const OUTSIDE_TOLERANCE: u8 = 6;
/// How far outside the box's corner the matching picture is sampled.
const OUTSIDE: f32 = 3.;

/// Samples pixels strictly outside all four rounded corners of `bounds` (at `1.0 pt` inside the
/// bounding box corner, which is outside the circular arc of any radius from 4 up) and asserts every
/// sample matches the picture `OUTSIDE` points beyond the same corner within `OUTSIDE_TOLERANCE`.
fn assert_corners_clean(picture: &Picture, bounds: Bounds<Pixels>, label: &str) {
	let breaches = corner_breaches(picture, bounds, label);
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

/// The corners of `bounds` that do not match the picture outside them, and the largest difference.
fn corner_breaches(picture: &Picture, bounds: Bounds<Pixels>, label: &str) -> Vec<String> {
	let (left, right, top, bottom) = (bounds.left(), bounds.right(), bounds.top(), bounds.bottom());
	let out = px(OUTSIDE);
	let samples = [
		("top-left", (left + px(1.), top + px(1.)), (left - out, top - out)),
		("top-right", (right - px(1.), top + px(1.)), (right + out, top - out)),
		("bottom-left", (left + px(1.), bottom - px(1.)), (left - out, bottom + out)),
		("bottom-left-strip", (left + px(2.), bottom - px(0.75)), (left - out, bottom + out)),
		("bottom-right", (right - px(1.), bottom - px(1.)), (right + out, bottom + out)),
		("bottom-right-strip", (right - px(2.), bottom - px(0.75)), (right + out, bottom + out)),
	];
	samples
		.into_iter()
		.filter_map(|(corner, (x, y), (outside_x, outside_y))| {
			let (got, want) = (sample_pixel(picture, x, y), sample_pixel(picture, outside_x, outside_y));
			let diff = max_channel_diff(got, want);
			(diff > OUTSIDE_TOLERANCE).then(|| format!("{label} {corner} corner bled past rounded arc at ({x:?}, {y:?}): got={:?}, outside={:?} (diff={diff})", got.0, want.0))
		})
		.collect()
}

/// Where the probe's boxes lie, across the window so they sit over light and dark fog.
const PROBE_SPOTS: [(f32, f32); 12] = [
	(40., 40.), (420., 40.), (800., 40.), (1180., 40.),
	(40., 400.), (420., 400.), (800., 400.), (1180., 400.),
	(40., 760.), (420., 760.), (800., 760.), (1180., 760.),
];
const PROBE_BOX: (f32, f32) = (140., 100.);
/// How far right of its rounded twin each square box lies.
const PROBE_TWIN: f32 = 170.;

/// The check sees a square glass box: a sheet's glass with square corners over the fog fails it at
/// every spot, while the same glass with its own corners passes.
#[test]
fn the_corner_check_sees_a_square_glass_box() {
	struct Probe;
	impl Render for Probe {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let panel = cx.look().tokens.glass.panel;
			let boxes = PROBE_SPOTS.iter().flat_map(|&(x, y)| {
				[(x, panel), (x + PROBE_TWIN, crate::look::glass::Glass { radius: px(0.), ..panel })].map(|(left, look)| {
					div().absolute().left(px(left)).top(px(y)).w(px(PROBE_BOX.0)).h(px(PROBE_BOX.1)).child(glass::backdrop(look))
				})
			});
			div().relative().size_full().child(backdrop::backdrop(px(0.), cx)).children(boxes)
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |_, cx| gpui_kit::AppContext::new(cx, |_| Probe));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let picture = headless::picture(&mut cx, window, "corners-square-probe");
	let at = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), size(px(PROBE_BOX.0), px(PROBE_BOX.1)));
	let (mut round_worst, mut square_least) = (0_u8, u8::MAX);
	for (i, &(x, y)) in PROBE_SPOTS.iter().enumerate() {
		let round = at(x, y);
		let breaches = corner_breaches(&picture, round, &format!("round box {i}"));
		assert!(breaches.is_empty(), "{}", breaches.join("\n"));
		let square = at(x + PROBE_TWIN, y);
		assert!(!corner_breaches(&picture, square, "square box").is_empty(), "the check missed a square glass box at spot {i} ({x}, {y})");
		let corner = |b: Bounds<Pixels>| max_channel_diff(sample_pixel(&picture, b.left() + px(1.), b.top() + px(1.)), sample_pixel(&picture, b.left() - px(OUTSIDE), b.top() - px(OUTSIDE)));
		round_worst = round_worst.max(corner(round));
		square_least = square_least.min(corner(square));
	}
	eprintln!("corner check: a round glass corner differs from the fog by at most {round_worst}, a square one by at least {square_least}; the tolerance is {OUTSIDE_TOLERANCE}");
}

#[test]
fn space_sheets_have_crisp_rounded_corners() {
	let now_ms = clock::now_ms();
	let tag = "corners-space-1500";
	let (mut cx, window, _frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let picture = headless::picture(&mut cx, window, tag);
	let (sheet_bounds, deadlines_bounds, made_bounds) = cx
		.update_window(window, |_, window, _| {
			(window.find(reg("progress:sheet")).bounds(), window.try_find(reg("progress:deadlines-card")).map(|el| el.bounds()), window.try_find(reg("progress:made")).map(|el| el.bounds()))
		})
		.unwrap();
	assert_corners_clean(&picture, sheet_bounds, &format!("{tag} middle sheet"));
	if let Some(deadlines) = deadlines_bounds {
		assert_corners_clean(&picture, deadlines, &format!("{tag} Deadlines card"));
	}
	if let Some(made) = made_bounds {
		assert_corners_clean(&picture, made, &format!("{tag} Made card"));
	}
}

#[test]
fn home_cards_have_crisp_rounded_corners() {
	let now_ms = clock::now_ms();
	for (width, tag) in [(1440., "corners-home-1440"), (640., "corners-home-640")] {
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Home);
		let picture = headless::picture(&mut cx, window, tag);
		let (viewport_h, sheet_card, deadlines_card, gap_card) = cx
			.update_window(window, |_, window, _| {
				let vh = window.viewport_size().height;
				let sheet = window
					.elements()
					.into_iter()
					.find(|el| el.path().last().is_some_and(|id| super::rules::is_region(id, "reg:home:sheet")))
					.expect("reg:home:sheet missing")
					.bounds();
				let deadlines = window.try_find(reg("home:deadlines")).map(|el| el.bounds());
				let gap = window.try_find(reg("home:teacher-gap")).map(|el| el.bounds());
				(vh, sheet, deadlines, gap)
			})
			.unwrap();
		if sheet_card.top() >= px(0.) && sheet_card.bottom() <= viewport_h {
			assert_corners_clean(&picture, sheet_card, &format!("{tag} middle sheet"));
		}
		if let Some(deadlines) = deadlines_card
			&& deadlines.top() >= px(0.)
			&& deadlines.bottom() <= viewport_h
		{
			assert_corners_clean(&picture, deadlines, &format!("{tag} Deadlines card"));
		}
		if let Some(gap) = gap_card
			&& gap.top() >= px(0.)
			&& gap.bottom() <= viewport_h
		{
			assert_corners_clean(&picture, gap, &format!("{tag} teacher question card"));
		}
	}
}

#[test]
fn lesson_figure_and_desk_slip_have_crisp_rounded_corners() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(lesson_fixture::CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::Arrival, &mut cx, window, &frame);
	// Toggle "As printed" so the figure renders white paper inside the dark glass well,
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
	let figure_bounds = cx.update_window(window, |_, window, _| window.find(reg("lesson:figure-image")).bounds()).unwrap();
	assert_corners_clean(&printed_pic, figure_bounds, "lesson printed figure");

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
	let slip_bounds = cx.update_window(window, |_, window, _| window.find(reg("lesson:desk-paper")).bounds()).unwrap();
	assert_corners_clean(&desk_pic, slip_bounds, "lesson desk paper slip");
}
