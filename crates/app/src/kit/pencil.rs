//! Working & e-ink motion primitives, all honoring `cx.reduce_motion()`:
//! `PencilLine`, `BrailleSpinner`, `WorkStripes`, `print_reveal`, and `stepped_list`.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Global, Hsla, Pixels, Window, WindowId, canvas, div, fill, pattern_slash, point, px, size};

use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::Travel;
use crate::motion::moment::Moment;

pub(crate) const PENCIL_WORDS: [&str; 10] = ["nnnnn", "nnn", "lnnnlnn", "nl", "gngn", "nnnnn", "nln", "lnlln", "nnl", "nnnl"];
const INK_HEIGHT_ROWS: usize = 9;
const WORD_GAP_COLS: usize = 3;
const INK_PIXEL: f32 = 2.;
pub(crate) const PENCIL_CYCLE_MS: u64 = 2600;
pub(crate) const PENCIL_MARK_STEPS: usize = 3;
const PENCIL_MARK_TRAVEL: f32 = 6.;
pub(crate) const BRAILLE_FRAME_MS: u64 = 80;
pub(crate) const BRAILLE_FRAME_COUNT: usize = 10;
pub(crate) const WORK_STRIPES_PERIOD: f32 = 16.;
pub(crate) const WORK_STRIPES_CYCLE_MS: u64 = 1600;
pub(crate) const PRINT_STEPS: usize = 9;
pub(crate) const PRINT_DURATION_MS: u64 = 180;
pub(crate) const STEPPED_ITEM_MS: u64 = 30;
const STEPPED_MAX_INDEX: usize = 7;

/// Exact 10-frame monochrome braille spinner dot coordinates in a `4×8` cell.
const BRAILLE_FRAMES: [&[(f32, f32)]; BRAILLE_FRAME_COUNT] = [
	&[(1., 1.), (1., 3.), (3., 1.)],
	&[(1., 1.), (3., 1.), (3., 3.)],
	&[(1., 1.), (3., 1.), (3., 3.), (3., 5.)],
	&[(3., 1.), (3., 3.), (3., 5.)],
	&[(1., 5.), (3., 1.), (3., 3.), (3., 5.)],
	&[(1., 5.), (3., 3.), (3., 5.)],
	&[(1., 3.), (1., 5.), (3., 5.)],
	&[(1., 1.), (1., 3.), (1., 5.), (3., 5.)],
	&[(1., 1.), (1., 3.), (1., 5.)],
	&[(1., 1.), (1., 3.), (1., 5.), (3., 1.)],
];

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

/// Number of discrete horizontal steps for a pencil line of `columns` width.
pub(crate) fn pencil_steps(columns: usize) -> usize {
	((columns as f32) / 3.).round().max(1.) as usize
}

/// Sampled state of `PencilLine` at `elapsed_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PencilSample {
	/// Fraction of ink line width currently revealed (`0.0..=1.0`).
	pub(crate) ink_reveal: f32,
	/// Whether the `0.3` opacity ghost line is visible (appears after the first 68% pass).
	pub(crate) show_ghost: bool,
	/// Pencil icon horizontal translation in points.
	pub(crate) tip_x: f32,
	/// Pencil icon vertical translation in points (`-6.0` when lifted).
	pub(crate) tip_y: f32,
}

/// Computes the stepped handwriting reveal, ghost flag, and pencil tip offset for `elapsed_ms`.
pub(crate) fn pencil_sample(elapsed_ms: u64, travel_px: f32, steps: usize, compact: bool, reduced: bool) -> PencilSample {
	if reduced {
		return PencilSample { ink_reveal: 1., show_ghost: false, tip_x: if compact { 0. } else { travel_px }, tip_y: 0. };
	}
	let ghost_at_ms = (PENCIL_CYCLE_MS * 68) / 100;
	let show_ghost = !compact && elapsed_ms >= ghost_at_ms;
	let phase = (elapsed_ms % PENCIL_CYCLE_MS) as f32 / (PENCIL_CYCLE_MS as f32);
	let steps = steps.max(1) as f32;
	if phase < 0.68 {
		let local = (phase / 0.68).clamp(0., 0.999_9);
		let stepped = (local * steps).floor() / steps;
		PencilSample { ink_reveal: stepped, show_ghost, tip_x: travel_px * stepped, tip_y: 0. }
	} else if phase < 0.74 {
		PencilSample { ink_reveal: 1., show_ghost, tip_x: travel_px, tip_y: 0. }
	} else if phase < 0.86 {
		PencilSample { ink_reveal: 1., show_ghost, tip_x: travel_px + 4., tip_y: -6. }
	} else {
		PencilSample { ink_reveal: 0., show_ghost, tip_x: 0., tip_y: -6. }
	}
}

/// Full-width or compact `20×20px` animated pencil writing mark (`globals.css:2594-2676`).
#[derive(IntoElement)]
pub(crate) struct PencilLine {
	id: ElementId,
	compact: bool,
}

impl PencilLine {
	/// Full-width handwriting line with stepped reveal, 0.3 ghost after 68%, and lifting pencil.
	pub(crate) fn full(id: impl Into<ElementId>) -> Self {
		Self { id: id.into(), compact: false }
	}

	/// Compact `20×20px` step mark (`3` steps over `6px`) beside the current desk step.
	pub(crate) fn mark(id: impl Into<ElementId>) -> Self {
		Self { id: id.into(), compact: true }
	}
}

/// Earliest pending timer wake per window on this `App`, so stepped spinners and placeholder delays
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

static FULL_INK_ROWS: LazyLock<Vec<String>> = LazyLock::new(|| ink_rows(&PENCIL_WORDS));

/// Milliseconds until the next discrete phase or step change of `PencilLine`.
fn next_pencil_step_ms(elapsed_ms: u64, steps: usize) -> u64 {
	let in_cycle = elapsed_ms % PENCIL_CYCLE_MS;
	let cycle = PENCIL_CYCLE_MS as f32;
	let phase = (in_cycle as f32) / cycle;
	let steps = steps.max(1) as f32;
	let next_in_cycle = if phase < 0.68 {
		let current_step = ((phase / 0.68).clamp(0., 0.999_9) * steps).floor();
		let next_phase = ((current_step + 1.) / steps) * 0.68;
		(next_phase * cycle).ceil() as u64
	} else if phase < 0.74 {
		(0.74 * cycle).ceil() as u64
	} else if phase < 0.86 {
		(0.86 * cycle).ceil() as u64
	} else {
		PENCIL_CYCLE_MS
	};
	next_in_cycle.saturating_sub(in_cycle).max(1)
}

impl RenderOnce for PencilLine {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let now = cx.background_executor().now();
		let started = window.use_keyed_state(self.id.clone(), cx, |_, _| now);
		let reduced = cx.reduce_motion();
		let elapsed_ms = now.saturating_duration_since(*started.read(cx)).as_millis() as u64;
		let (tip_color, ink_color) = {
			let tokens = &cx.look().tokens;
			(tokens.surface.tint, tokens.text.body)
		};
		if self.compact {
			if !reduced {
				wake_at(now + Duration::from_millis(next_pencil_step_ms(elapsed_ms, PENCIL_MARK_STEPS)), window, cx);
			}
			let sample = pencil_sample(elapsed_ms, PENCIL_MARK_TRAVEL, PENCIL_MARK_STEPS, true, reduced);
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
		let steps = pencil_steps(cols);
		if !reduced {
			wake_at(now + Duration::from_millis(next_pencil_step_ms(elapsed_ms, steps)), window, cx);
		}
		let sample = pencil_sample(elapsed_ms, pencil_w, steps, false, reduced);
		let ink_h = (rows.len() as f32) * INK_PIXEL;
		let reveal_cols = ((cols as f32) * sample.ink_reveal).round() as usize;
		let show_ghost = sample.show_ghost;
		let ink_canvas = canvas(
			|_, _, _| {},
			move |bounds, (), window, _| {
				for (y, row) in rows.iter().enumerate() {
					let py = (y as f32) * INK_PIXEL;
					for (x, ch) in row.bytes().enumerate() {
						if ch != b'#' {
							continue;
						}
						let px_x = (x as f32) * INK_PIXEL;
						let rect = Bounds::new(bounds.origin + point(px(px_x), px(py)), size(px(INK_PIXEL), px(INK_PIXEL)));
						if x < reveal_cols {
							window.paint_quad(fill(rect, ink_color.opacity(0.8)));
						} else if show_ghost {
							window.paint_quad(fill(rect, ink_color.opacity(0.3)));
						}
					}
				}
			},
		)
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

/// Active frame index `0..10` for `BrailleSpinner` at `elapsed_ms` (always `0` under reduced motion).
pub(crate) fn braille_frame_index(elapsed_ms: u64, reduced: bool) -> usize {
	if reduced { 0 } else { ((elapsed_ms / BRAILLE_FRAME_MS) as usize) % BRAILLE_FRAME_COUNT }
}

/// 10-frame monochrome pixel dot spinner (`800ms`, `80ms`/frame, frame 0 static under reduced motion).
#[derive(IntoElement)]
pub(crate) struct BrailleSpinner {
	id: ElementId,
	color: Hsla,
	size: Pixels,
}

impl BrailleSpinner {
	pub(crate) fn new(id: impl Into<ElementId>, color: Hsla) -> Self {
		Self { id: id.into(), color, size: px(12.) }
	}

	pub(crate) fn size(mut self, size: Pixels) -> Self {
		self.size = size;
		self
	}
}

impl RenderOnce for BrailleSpinner {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let now = cx.background_executor().now();
		let started = window.use_keyed_state(self.id.clone(), cx, |_, _| now);
		let reduced = cx.reduce_motion();
		let elapsed_ms = now.saturating_duration_since(*started.read(cx)).as_millis() as u64;
		if !reduced {
			let wait_ms = (BRAILLE_FRAME_MS - (elapsed_ms % BRAILLE_FRAME_MS)).max(1);
			wake_at(now + Duration::from_millis(wait_ms), window, cx);
		}
		let frame = braille_frame_index(elapsed_ms, reduced);
		let dots = BRAILLE_FRAMES[frame];
		let color = self.color;
		let h = f32::from(self.size);
		let w = (h * 0.5).max(4.);
		div()
			.id(self.id)
			.flex_none()
			.w(px(w))
			.h(px(h))
			.child(
				canvas(
					|_, _, _| {},
					move |bounds, (), window, _| {
						let sx = f32::from(bounds.size.width) / 4.;
						let sy = f32::from(bounds.size.height) / 8.;
						let dot_w = (1.6 * sx).round().max(1.);
						let dot_h = (1.6 * sy).round().max(1.);
						for &(cx_dot, cy_dot) in dots {
							let x = (cx_dot * sx - dot_w * 0.5).round();
							let y = (cy_dot * sy - dot_h * 0.5).round();
							let rect = Bounds::new(bounds.origin + point(px(x), px(y)), size(px(dot_w), px(dot_h)));
							window.paint_quad(fill(rect, color));
						}
					},
				)
				.size_full(),
			)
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

/// Quantizes linear progress `t` in `0.0..=1.0` to `PRINT_STEPS` (`9`) hard steps (`steps(9, end)`).
pub(crate) fn print_reveal_step(linear: f32, reduced: bool) -> f32 {
	if reduced || linear >= 1. {
		return 1.;
	}
	if linear <= 0. {
		return 0.;
	}
	((linear * PRINT_STEPS as f32).floor() / PRINT_STEPS as f32).clamp(0., 1.)
}

/// Quantized `steps(9, end)` top-to-bottom print-reveal fraction in `0.0..=1.0` over `PRINT_DURATION_MS`.
/// Returns `1.0` immediately under reduced motion or once `elapsed >= PRINT_DURATION_MS`.
pub(crate) fn print_reveal_share(elapsed: Duration, reduced: bool) -> f32 {
	if reduced || elapsed >= Duration::from_millis(PRINT_DURATION_MS) {
		return 1.0;
	}
	let linear = elapsed.as_secs_f32() / (PRINT_DURATION_MS as f32 / 1000.0);
	print_reveal_step(linear, false)
}

/// Wraps `content` in `.lh-print`: a 9-step (`180ms`, `steps(9, end)`) top-to-bottom clip reveal
/// when `moment` is fresh, settling to the bare element with zero extra clipping or frames.
pub(crate) fn print_reveal(id: &str, moment: Option<Moment>, delay_ms: u64, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let Some(moment) = moment else {
		return content;
	};
	let linear = moment.at(Move::ms(PRINT_DURATION_MS, Curve::Linear), Duration::from_millis(delay_ms), Travel::Place, window, cx);
	let share = print_reveal_step(linear, cx.reduce_motion());
	if share >= 1. {
		return content;
	}
	let key = ElementId::Name(format!("print:{id}").into());
	let measured = window.use_keyed_state(key, cx, |_, _| None::<Pixels>);
	let known = *measured.read(cx);
	let probe = div().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(h) = children.first().map(|c| c.size.height) else { return };
		if *measured.read(cx) != Some(h) {
			measured.update(cx, |m, _| {
				*m = Some(h);
			});
			crate::motion::redraw_next_frame(window);
		}
	});
	let inner = probe.child(div().flex_none().child(content));
	match known {
		Some(full_h) => div().h(full_h).child(div().h(full_h * share).overflow_hidden().child(inner)).into_any_element(),
		// Keep hidden until the first prepaint measures `full_h`, so a late-starting moment never
		// flashes 100% unclipped height for one frame before snapping back to `full_h * share`.
		None => div().opacity(0.).child(inner).into_any_element(),
	}
}

/// Stagger delay in milliseconds for item `index` in `stepped_list` (`30ms * index`, capped at `210ms`).
pub(crate) fn stepped_delay_ms(index: usize) -> u64 {
	(index.min(STEPPED_MAX_INDEX) as u64) * STEPPED_ITEM_MS
}

/// Wraps an ordered list of elements in `.lh-set` / `.lh-block-in`: each child steps in `30ms`
/// after the previous one (`0, 30, …, 210ms`), or shows immediately under reduced motion.
pub(crate) fn stepped_list(moment: Option<Moment>, items: Vec<AnyElement>, window: &mut Window, cx: &App) -> Vec<AnyElement> {
	let Some(moment) = moment else {
		return items;
	};
	if cx.reduce_motion() {
		return items;
	}
	items
		.into_iter()
		.enumerate()
		.map(|(index, item)| {
			let delay = Duration::from_millis(stepped_delay_ms(index));
			let shown = moment.at(Move::NONE, delay, Travel::Place, window, cx);
			if shown >= 1. { item } else { div().opacity(0.).child(item).into_any_element() }
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pencil_sample_steps_lifts_returns_and_honors_reduced_motion() {
		let rows = ink_rows(&PENCIL_WORDS);
		assert_eq!(rows.len(), INK_HEIGHT_ROWS);
		let cols = rows[0].len();
		assert!(cols > 80 && rows.iter().all(|r| r.len() == cols));
		let steps = pencil_steps(cols);
		assert!(steps >= 25);

		let start = pencil_sample(0, 180., steps, false, false);
		assert_eq!((start.ink_reveal, start.show_ghost, start.tip_y), (0., false, 0.));

		let mid = pencil_sample(884, 180., steps, false, false);
		assert!(mid.ink_reveal > 0.4 && mid.ink_reveal < 0.6 && !mid.show_ghost);

		let lift = pencil_sample(2000, 180., steps, false, false);
		assert_eq!((lift.ink_reveal, lift.show_ghost, lift.tip_x, lift.tip_y), (1., true, 184., -6.));

		let ret = pencil_sample(2400, 180., steps, false, false);
		assert_eq!((ret.ink_reveal, ret.show_ghost, ret.tip_x, ret.tip_y), (0., true, 0., -6.));

		let reduced = pencil_sample(0, 180., steps, false, true);
		assert_eq!((reduced.ink_reveal, reduced.show_ghost, reduced.tip_x, reduced.tip_y), (1., false, 180., 0.));

		let mark_reduced = pencil_sample(500, PENCIL_MARK_TRAVEL, PENCIL_MARK_STEPS, true, true);
		assert_eq!((mark_reduced.tip_x, mark_reduced.tip_y), (0., 0.));
	}

	#[test]
	fn braille_stripes_print_and_stepped_list_math_match_spec() {
		assert_eq!(braille_frame_index(0, false), 0);
		assert_eq!(braille_frame_index(80, false), 1);
		assert_eq!(braille_frame_index(720, false), 9);
		assert_eq!(braille_frame_index(800, false), 0);
		assert_eq!(braille_frame_index(400, true), 0, "reduced motion pins frame 0");

		assert_eq!(work_stripes_offset(0, false), 0.);
		assert!((work_stripes_offset(800, false) - 8.).abs() < 1e-4);
		assert_eq!(work_stripes_offset(800, true), 0.);

		assert_eq!(print_reveal_step(0., false), 0.);
		assert!((print_reveal_step(0.15, false) - (1. / 9.)).abs() < 1e-4);
		assert!((print_reveal_step(0.95, false) - (8. / 9.)).abs() < 1e-4);
		assert_eq!(print_reveal_step(1., false), 1.);
		assert_eq!(print_reveal_step(0.15, true), 1., "reduced motion completes PrintReveal immediately");

		assert_eq!(stepped_delay_ms(0), 0);
		assert_eq!(stepped_delay_ms(1), 30);
		assert_eq!(stepped_delay_ms(7), 210);
		assert_eq!(stepped_delay_ms(12), 210, "capped at 8th item (210 ms)");

		assert_eq!(next_pencil_step_ms(0, PENCIL_MARK_STEPS), 590);
		assert_eq!(next_pencil_step_ms(1768, PENCIL_MARK_STEPS), 156);
		assert_eq!(next_pencil_step_ms(2236, PENCIL_MARK_STEPS), 364);
	}
}
