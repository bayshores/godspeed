//! The wait's moving parts, both still under Reduce Motion: `PencilLine`, a pencil writing a line
//! of handwriting while the reply is written, and `WorkStripes`, a band of stripes sliding while the
//! teacher works. Both move continuously. `wake_at` wakes a window once, at a set time.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, ElementId, Global, Hsla, Pixels, Point, Window, WindowId, canvas, div, fill, pattern_slash, point, px, size};

use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::look::ActiveLook as _;

const PENCIL_WORDS: [&str; 10] = ["nnnnn", "nnn", "lnnnlnn", "nl", "gngn", "nnnnn", "nln", "lnlln", "nnl", "nnnl"];
const INK_HEIGHT_ROWS: usize = 9;
const WORD_GAP_COLS: usize = 3;
const INK_PIXEL: f32 = 2.;
/// One pass of the pencil, in which it writes, rests at the line's end, lifts and returns.
const PENCIL_CYCLE_MS: u64 = 2600;
/// Where in a pass, as shares of it, the pencil stops writing, starts to lift and starts back.
const WRITES: f32 = 0.68;
const RESTS: f32 = 0.74;
const LIFTS: f32 = 0.86;
/// How high the pencil lifts, and how far past the line's end it goes as it does.
const LIFT: f32 = 6.;
const PAST_END: f32 = 4.;
/// How far the compact mark's tip travels as it writes.
const PENCIL_MARK_TRAVEL: f32 = 6.;
const WORK_STRIPES_PERIOD: f32 = 16.;
const WORK_STRIPES_CYCLE_MS: u64 = 1600;

/// Builds the 9-row handwriting pixel grid (`'#'` = ink) from `words`.
pub(crate) fn ink_rows(words: &[&str]) -> Vec<String> {
	let mut cols: Vec<[bool; INK_HEIGHT_ROWS]> = Vec::new();
	let mut push_col = |from: usize, to: usize| {
		let mut col = [false; INK_HEIGHT_ROWS];
		for (r, cell) in col.iter_mut().enumerate() {
			*cell = r >= from && r <= to;
		}
		cols.push(col);
	};
	for (w, word) in words.iter().enumerate() {
		if w > 0 {
			for _ in 0..WORD_GAP_COLS {
				push_col(1, 0);
			}
		}
		let chars: Vec<char> = word.chars().collect();
		for (i, ch) in chars.iter().enumerate() {
			let (from, to) = match ch {
				'l' => (0, 6),
				'g' => (3, 8),
				_ => (3, 6),
			};
			push_col(from, to);
			if i + 1 < chars.len() {
				let join = if i % 2 == 1 { 3 } else { 6 };
				push_col(join, join);
			}
		}
	}
	(0..INK_HEIGHT_ROWS).map(|row| cols.iter().map(|c| if c[row] { '#' } else { '.' }).collect()).collect()
}

/// Where `PencilLine` is in its passes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PencilSample {
	/// Share of the line written (`0.0..=1.0`).
	ink_reveal: f32,
	/// How strongly the written ink shows: it fades as the pencil goes back.
	ink_shown: f32,
	/// How strongly the faint ghost of the whole line shows: it fades in as the first pass rests.
	ghost: f32,
	/// The pencil's offset in points, across and down (up is negative).
	tip_x: f32,
	tip_y: f32,
}

/// `t` eased in and out, from 0 to 1.
fn ease(t: f32) -> f32 {
	let t = t.clamp(0., 1.);
	t * t * (3. - 2. * t)
}

/// The pencil `elapsed_ms` into its passes over a line `travel_px` long: it writes at a steady
/// pace, rests, lifts past the line's end, and glides back as the ink fades.
fn pencil_sample(elapsed_ms: u64, travel_px: f32, compact: bool, reduced: bool) -> PencilSample {
	if reduced {
		return PencilSample { ink_reveal: 1., ink_shown: 1., ghost: 0., tip_x: if compact { 0. } else { travel_px }, tip_y: 0. };
	}
	let cycle = PENCIL_CYCLE_MS as f32;
	let ghost = if compact { 0. } else { ease((elapsed_ms as f32 - WRITES * cycle) / ((RESTS - WRITES) * cycle)) };
	let phase = (elapsed_ms % PENCIL_CYCLE_MS) as f32 / cycle;
	let (ink_reveal, ink_shown, tip_x, tip_y) = if phase < WRITES {
		let written = phase / WRITES;
		(written, 1., travel_px * written, 0.)
	} else if phase < RESTS {
		(1., 1., travel_px, 0.)
	} else if phase < LIFTS {
		let up = ease((phase - RESTS) / (LIFTS - RESTS));
		(1., 1., travel_px + PAST_END * up, -LIFT * up)
	} else {
		let back = ease((phase - LIFTS) / (1. - LIFTS));
		(1., 1. - back, (travel_px + PAST_END) * (1. - back), -LIFT * (1. - back))
	};
	PencilSample { ink_reveal, ink_shown, ghost, tip_x, tip_y }
}

/// A pencil writing a line of handwriting, or as `mark` a 20 by 20 pencil beside the current step.
#[derive(IntoElement)]
pub(crate) struct PencilLine {
	id: ElementId,
	compact: bool,
}

impl PencilLine {
	/// The whole line, written over and over, with a faint ghost of it after the first pass.
	pub(crate) fn full(id: impl Into<ElementId>) -> Self {
		Self { id: id.into(), compact: false }
	}

	/// The pencil alone, writing a short way beside the current desk step.
	pub(crate) fn mark(id: impl Into<ElementId>) -> Self {
		Self { id: id.into(), compact: true }
	}
}

/// Earliest pending timer wake per window on this `App`, so placeholder delays and other waits
/// share one timer without leaking `WindowId` slots across separate `App` instances.
#[derive(Default)]
struct Wakes(HashMap<WindowId, Instant>);

impl Global for Wakes {}

/// Refreshes `window` once at `when` unless an earlier wake is already pending for it.
pub(crate) fn wake_at(when: Instant, window: &Window, cx: &mut App) {
	let (id, now) = (window.window_handle().window_id(), cx.background_executor().now());
	let wakes = &mut cx.default_global::<Wakes>().0;
	if wakes.get(&id).is_some_and(|at| *at > now && *at <= when) {
		return;
	}
	wakes.insert(id, when);
	window
		.spawn(cx, async move |cx| {
			cx.background_executor().timer(when.saturating_duration_since(now)).await;
			let _ = cx.update(|window, cx| {
				let wakes = &mut cx.default_global::<Wakes>().0;
				if wakes.get(&id) == Some(&when) {
					wakes.remove(&id);
				}
				window.refresh();
			});
		})
		.detach();
}

/// Paints the ink of `rows` from `origin`: the ghost of every pixel when there is one, and over
/// it what the pencil has written, up to `written` across.
fn paint_ink(window: &mut Window, origin: Point<Pixels>, rows: &[String], written: f32, ink: Hsla, ghost: Option<Hsla>) {
	let pixels = rows.iter().enumerate().flat_map(|(y, row)| row.bytes().enumerate().filter(|&(_, ch)| ch == b'#').map(move |(x, _)| ((x as f32) * INK_PIXEL, (y as f32) * INK_PIXEL)));
	for (x, y) in pixels {
		let at = origin + point(px(x), px(y));
		if let Some(ghost) = ghost {
			window.paint_quad(fill(Bounds::new(at, size(px(INK_PIXEL), px(INK_PIXEL))), ghost));
		}
		// The pixel the pencil is on is written as far as the pencil has come.
		let inked = (written - x).min(INK_PIXEL);
		if inked > 0. {
			window.paint_quad(fill(Bounds::new(at, size(px(inked), px(INK_PIXEL))), ink));
		}
	}
}

static FULL_INK_ROWS: LazyLock<Vec<String>> = LazyLock::new(|| ink_rows(&PENCIL_WORDS));

impl RenderOnce for PencilLine {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let now = cx.background_executor().now();
		let started = window.use_keyed_state(self.id.clone(), cx, |_, _| now);
		let reduced = cx.reduce_motion();
		if !reduced {
			window.request_animation_frame();
		}
		let elapsed_ms = now.saturating_duration_since(*started.read(cx)).as_millis() as u64;
		let (tip_color, ink_color) = {
			let tokens = &cx.look().tokens;
			(tokens.surface.tint, tokens.text.body)
		};
		if self.compact {
			let sample = pencil_sample(elapsed_ms, PENCIL_MARK_TRAVEL, true, reduced);
			return div()
				.id(self.id)
				.flex_none()
				.relative()
				.w(px(20.))
				.h(px(20.))
				.child(
					div()
						.absolute()
						.left(px(sample.tip_x))
						.bottom(px(-sample.tip_y))
						.child(PixelIcon::new(PixelGlyph::Pencil).size(px(18.)).color(tip_color)),
				)
				.into_any_element();
		}
		let rows: &'static [String] = &FULL_INK_ROWS;
		let cols = rows.first().map_or(1, String::len);
		let pencil_w = (cols as f32) * INK_PIXEL;
		let sample = pencil_sample(elapsed_ms, pencil_w, false, reduced);
		let ink_h = (rows.len() as f32) * INK_PIXEL;
		let ghost = (sample.ghost > 0.).then(|| ink_color.opacity(0.3 * sample.ghost));
		let (ink, written) = (ink_color.opacity(0.8 * sample.ink_shown), pencil_w * sample.ink_reveal);
		let ink_canvas = canvas(|_, _, _| {}, move |bounds, (), window, _| window.paint_layer(|window| paint_ink(window, bounds.origin, rows, written, ink, ghost)))
		.absolute()
		.left_0()
		.bottom_0()
		.w(px(pencil_w))
		.h(px(ink_h));

		div()
			.id(self.id)
			.flex_none()
			.relative()
			.w(px(pencil_w + 32.))
			.h(px(32.))
			.child(ink_canvas)
			.child(
				div()
					.absolute()
					.left(px(sample.tip_x))
					.bottom(px(4. - sample.tip_y))
					.child(PixelIcon::new(PixelGlyph::Pencil).size(px(27.)).color(tip_color)),
			)
			.into_any_element()
	}
}

/// Horizontal slide offset in `[0, 16)` for `WorkStripes` at `elapsed_ms` (`0` under reduced motion).
pub(crate) fn work_stripes_offset(elapsed_ms: u64, reduced: bool) -> f32 {
	if reduced { 0. } else { ((elapsed_ms % WORK_STRIPES_CYCLE_MS) as f32 / (WORK_STRIPES_CYCLE_MS as f32)) * WORK_STRIPES_PERIOD }
}

/// GPU-native `pattern_slash` `135deg` diagonal stripe band sliding `16px` over `1.6s` (`globals.css:2888-2901`).
#[derive(IntoElement)]
pub(crate) struct WorkStripes {
	id: ElementId,
	height: Pixels,
}

impl WorkStripes {
	pub(crate) fn new(id: impl Into<ElementId>) -> Self {
		Self { id: id.into(), height: px(6.) }
	}

	pub(crate) fn height(mut self, height: Pixels) -> Self {
		self.height = height;
		self
	}
}

impl RenderOnce for WorkStripes {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let started = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.background_executor().now());
		let reduced = cx.reduce_motion();
		let elapsed_ms = cx.background_executor().now().saturating_duration_since(*started.read(cx)).as_millis() as u64;
		if !reduced {
			window.request_animation_frame();
		}
		let offset = work_stripes_offset(elapsed_ms, reduced);
		let tokens = &cx.look().tokens;
		let stripe_ink = tokens.surface.border;
		let base_bg = tokens.surface.highlight;
		div()
			.id(self.id)
			.w_full()
			.h(self.height)
			.flex_none()
			.relative()
			.overflow_hidden()
			.bg(base_bg)
			.child(
				div()
					.absolute()
					.top_0()
					.bottom_0()
					.left(px(offset - WORK_STRIPES_PERIOD))
					.right(px(-WORK_STRIPES_PERIOD))
					.bg(pattern_slash(stripe_ink, 8., 8.)),
			)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_pencil_writes_rests_lifts_and_glides_back_and_stands_still_under_reduced_motion() {
		let rows = ink_rows(&PENCIL_WORDS);
		assert_eq!(rows.len(), INK_HEIGHT_ROWS);
		let cols = rows[0].len();
		assert!(cols > 80 && rows.iter().all(|r| r.len() == cols));

		let start = pencil_sample(0, 180., false, false);
		assert_eq!((start.ink_reveal, start.ghost, start.tip_y), (0., 0., 0.));
		let mid = pencil_sample(884, 180., false, false);
		assert!((mid.ink_reveal - 0.5).abs() < 0.01 && mid.ghost == 0., "half way through writing: {mid:?}");
		let rest = pencil_sample(1900, 180., false, false);
		assert_eq!((rest.ink_reveal, rest.ink_shown, rest.tip_x, rest.tip_y), (1., 1., 180., 0.));
		assert_eq!(pencil_sample(2000, 180., false, false).ghost, 1., "the ghost has faded in by the end of the first rest");
		let lift = pencil_sample(2236, 180., false, false);
		assert_eq!((lift.tip_x, lift.tip_y), (180. + PAST_END, -LIFT));
		let back = pencil_sample(2600 - 1, 180., false, false);
		assert!(back.tip_x < 0.1 && back.ink_shown < 0.01, "nearly home, its ink faded: {back:?}");
		// A frame at 120 a second never jumps it: its fastest part, the glide back, carries it about
		// 6 pt a frame.
		let most = (0..PENCIL_CYCLE_MS * 2).step_by(8).map(|ms| (pencil_sample(ms + 8, 180., false, false).tip_x - pencil_sample(ms, 180., false, false).tip_x).abs()).fold(0., f32::max);
		assert!(most < 7., "the pencil moved {most} pt in one frame");

		let reduced = pencil_sample(0, 180., false, true);
		assert_eq!((reduced.ink_reveal, reduced.ghost, reduced.tip_x, reduced.tip_y), (1., 0., 180., 0.));
		let mark = pencil_sample(500, PENCIL_MARK_TRAVEL, true, true);
		assert_eq!((mark.tip_x, mark.tip_y), (0., 0.));

		assert_eq!(work_stripes_offset(0, false), 0.);
		assert!((work_stripes_offset(800, false) - 8.).abs() < 1e-4);
		assert_eq!(work_stripes_offset(800, true), 0.);
	}
}
