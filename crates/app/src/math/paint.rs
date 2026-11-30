//! A laid-out formula painted with gpui: glyphs through gpui's text system in the KaTeX fonts (or
//! filled from their outlines where gpui will not load the font), rules as quads, and KaTeX's drawn
//! shapes (radical signs, tall delimiters, stretchy arrows) as filled paths. Each outline font's
//! bytes and each glyph's normalized outline are read once and kept for the app's life.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Font, Global, Hsla, PathBuilder, Pixels, Point, Rgba, TextRun, Window, fill, point, px, size};
use ratex_font::{FontId, katex_ttf_glyph_char};
use ratex_types::color::Color;
use ratex_types::display_item::DisplayItem;
use ratex_types::path_command::PathCommand;

use super::Laid;
use super::fonts::{Face, face_for, file};

/// The stroke of a path drawn as a line, as RaTeX's own renderer draws it.
const STROKE: Pixels = px(1.5);

/// Paints `laid` with its top left at `origin`, at `em` pixels to the em, in `color` where the
/// formula sets no color of its own.
pub(crate) fn paint(laid: &Laid, origin: Point<Pixels>, em: Pixels, color: Hsla, window: &mut Window, cx: &mut App) {
	let text_font = window.text_style().font();
	let at = |x: f32, y: f32| origin + point(em * x, em * y);
	for item in laid.items() {
		match item {
			DisplayItem::GlyphPath { x, y, scale, font, char_code, color: own } => {
				let id = FontId::parse(font).unwrap_or(FontId::MainRegular);
				let ch = katex_ttf_glyph_char(id, *char_code);
				let (font_size, origin_at, color) = (em * *scale as f32, at(*x as f32, *y as f32), pick(*own, color));
				match face_for(id, &text_font) {
					Face::Text(font) => glyph(window, ch, font, font_size, origin_at, color),
					Face::Outline => {
						// A glyph with no outline, such as a space, draws nothing.
						if let Some(outline) = outline_of(id, ch, cx).filter(|outline| !outline.is_empty()) {
							draw_path(window, unit_path(&outline, origin_at, font_size), color);
						}
					}
				}
			}
			DisplayItem::Line { x, y, width, thickness, color: own, dashed } => {
				let thick = em * *thickness as f32;
				let start = at(*x as f32, *y as f32) - point(px(0.), thick * 0.5);
				let length = em * *width as f32;
				// Dashes four rules long with gaps as long, as KaTeX's dashed rules are.
				let (dash, period) = if *dashed { (thick * 4., thick * 8.) } else { (length, length) };
				let mut from = px(0.);
				while from < length && period > px(0.) {
					let piece = dash.min(length - from);
					window.paint_quad(fill(Bounds::new(start + point(from, px(0.)), size(piece, thick)), pick(*own, color)));
					from += period;
				}
			}
			DisplayItem::Rect { x, y, width, height, color: own } => {
				let bounds = Bounds::new(at(*x as f32, *y as f32), size(em * *width as f32, em * *height as f32));
				window.paint_quad(fill(bounds, pick(*own, color)));
			}
			DisplayItem::Path { x, y, commands, fill: filled, color: own } => {
				shape(window, at(*x as f32, *y as f32), em, commands, *filled, pick(*own, color));
			}
		}
	}
}

/// The formula's own color, or `text` where it has none (RaTeX's default is black).
fn pick(own: Color, text: Hsla) -> Hsla {
	if own == Color::BLACK { text } else { Rgba { r: own.r, g: own.g, b: own.b, a: own.a }.into() }
}

/// One glyph with its baseline at `at`. Shaping it through the text system lets a font that lacks
/// it (CJK, emoji) fall back the way text does.
fn glyph(window: &mut Window, ch: char, font: Font, font_size: Pixels, at: Point<Pixels>, color: Hsla) {
	let text = ch.to_string();
	let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
	let line = window.text_system().layout_line(text, font_size, &[run], None);
	for run in &line.runs {
		for shaped in &run.glyphs {
			let origin = at + shaped.position;
			let painted = if shaped.is_emoji {
				window.paint_emoji(origin, run.font_id, shaped.id, font_size)
			} else {
				window.paint_glyph(origin, run.font_id, shaped.id, font_size, color)
			};
			if let Err(err) = painted {
				eprintln!("[math] couldn't paint {ch:?}: {err}");
			}
		}
	}
}

/// One outline drawing step normalized to em with y pointing down, stored in `f32` for direct
/// scaling during paint.
#[derive(Clone, Copy)]
enum UnitOp {
	Move(f32, f32),
	Line(f32, f32),
	Quad(f32, f32, f32, f32),
	Cubic(f32, f32, f32, f32, f32, f32),
	Close,
}

/// Loaded font bytes and extracted glyph outlines kept for the app's life. Each outline font file
/// is read at most once, and each `(FontId, char)` outline is parsed at most once.
#[derive(Default)]
struct Outlines {
	fonts: HashMap<FontId, Option<Arc<[u8]>>>,
	glyphs: HashMap<(FontId, char), Option<Rc<[UnitOp]>>>,
}

impl Global for Outlines {}

impl Outlines {
	fn font_bytes(&mut self, id: FontId) -> Option<Arc<[u8]>> {
		self.fonts.entry(id).or_insert_with(|| file(id).map(|cow| Arc::<[u8]>::from(cow.as_ref()))).clone()
	}

	fn glyph_outline(&mut self, id: FontId, ch: char) -> Option<Rc<[UnitOp]>> {
		if let Some(cached) = self.glyphs.get(&(id, ch)) {
			return cached.clone();
		}
		let bytes = self.font_bytes(id);
		let parsed = match bytes {
			Some(bytes) => match read_outline(&bytes, ch) {
				Ok(ops) => Some(Rc::from(ops)),
				Err(why) => {
					eprintln!("[math] {why}");
					None
				}
			},
			None => {
				eprintln!("[math] the KaTeX font {} is missing", id.as_str());
				None
			}
		};
		self.glyphs.insert((id, ch), parsed.clone());
		parsed
	}
}

fn outline_of(id: FontId, ch: char, cx: &mut App) -> Option<Rc<[UnitOp]>> {
	cx.default_global::<Outlines>().glyph_outline(id, ch)
}

fn read_outline(bytes: &[u8], ch: char) -> Result<Vec<UnitOp>, String> {
	let face = ttf_parser::Face::parse(bytes, 0).map_err(|err| format!("couldn't read a KaTeX font: {err}"))?;
	let glyph = face.glyph_index(ch).ok_or_else(|| format!("{ch:?} is not in its KaTeX font"))?;
	let mut pen = Pen { ops: Vec::new(), inv_em: 1.0 / f32::from(face.units_per_em()) };
	face.outline_glyph(glyph, &mut pen);
	Ok(pen.ops)
}

/// Writes a glyph's outline, in font units with y up, in em with y down.
struct Pen {
	ops: Vec<UnitOp>,
	inv_em: f32,
}

impl Pen {
	fn em(&self, x: f32, y: f32) -> (f32, f32) {
		(x * self.inv_em, -y * self.inv_em)
	}
}

impl ttf_parser::OutlineBuilder for Pen {
	fn move_to(&mut self, x: f32, y: f32) {
		let (x, y) = self.em(x, y);
		self.ops.push(UnitOp::Move(x, y));
	}

	fn line_to(&mut self, x: f32, y: f32) {
		let (x, y) = self.em(x, y);
		self.ops.push(UnitOp::Line(x, y));
	}

	fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
		let ((x1, y1), (x, y)) = (self.em(x1, y1), self.em(x, y));
		self.ops.push(UnitOp::Quad(x1, y1, x, y));
	}

	fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
		let ((x1, y1), (x2, y2), (x, y)) = (self.em(x1, y1), self.em(x2, y2), self.em(x, y));
		self.ops.push(UnitOp::Cubic(x1, y1, x2, y2, x, y));
	}

	fn close(&mut self) {
		self.ops.push(UnitOp::Close);
	}
}

fn unit_path(ops: &[UnitOp], origin: Point<Pixels>, scale: Pixels) -> PathBuilder {
	let at = |x: f32, y: f32| origin + point(scale * x, scale * y);
	let mut path = PathBuilder::fill();
	for op in ops {
		match *op {
			UnitOp::Move(x, y) => path.move_to(at(x, y)),
			UnitOp::Line(x, y) => path.line_to(at(x, y)),
			UnitOp::Quad(x1, y1, x, y) => path.curve_to(at(x, y), at(x1, y1)),
			UnitOp::Cubic(x1, y1, x2, y2, x, y) => path.cubic_bezier_to(at(x, y), at(x1, y1), at(x2, y2)),
			UnitOp::Close => path.close(),
		}
	}
	path
}

/// `commands` as a path, each point placed by `at`, filled or drawn as a line.
fn path_of(commands: &[PathCommand], at: impl Fn(f64, f64) -> Point<Pixels>, filled: bool) -> PathBuilder {
	let mut path = if filled { PathBuilder::fill() } else { PathBuilder::stroke(STROKE) };
	for command in commands {
		match *command {
			PathCommand::MoveTo { x, y } => path.move_to(at(x, y)),
			PathCommand::LineTo { x, y } => path.line_to(at(x, y)),
			PathCommand::QuadTo { x1, y1, x, y } => path.curve_to(at(x, y), at(x1, y1)),
			PathCommand::CubicTo { x1, y1, x2, y2, x, y } => path.cubic_bezier_to(at(x, y), at(x1, y1), at(x2, y2)),
			PathCommand::Close => path.close(),
		}
	}
	path
}

fn draw_path(window: &mut Window, path: PathBuilder, color: Hsla) {
	match path.build() {
		Ok(path) => window.paint_path(path, color),
		Err(err) => eprintln!("[math] couldn't build a shape: {err:?}"),
	}
}

/// A shape from KaTeX's outlines. Each piece that starts with a move is filled on its own: KaTeX
/// builds a stretchy arrow from pieces wound in opposite directions, and one fill would cancel
/// them out where they overlap.
fn shape(window: &mut Window, origin: Point<Pixels>, em: Pixels, commands: &[PathCommand], filled: bool, color: Hsla) {
	let at = |x: f64, y: f64| origin + point(em * x as f32, em * y as f32);
	for piece in commands.chunk_by(|_, next| !matches!(next, PathCommand::MoveTo { .. })) {
		draw_path(window, path_of(piece, at, filled), color);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn outlines_cache_font_bytes_and_glyph_commands() {
		let mut cache = Outlines::default();
		let first = cache.glyph_outline(FontId::AmsRegular, 'R').unwrap();
		let second = cache.glyph_outline(FontId::AmsRegular, 'R').unwrap();
		assert!(!first.is_empty());
		assert!(Rc::ptr_eq(&first, &second), "repeat glyph lookup must reuse cached Rc");
		let other = cache.glyph_outline(FontId::AmsRegular, 'N').unwrap();
		assert!(!other.is_empty());
		assert_eq!(cache.fonts.len(), 1, "font bytes must load once per FontId");
	}
}

#[cfg(all(test, target_os = "macos"))]
mod bench_tests {
	use std::time::{Duration, Instant};

	use gpui_kit::component::{ActiveTheme as _, v_flex};
	use gpui_kit::prelude::*;
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, Window, px, size};

	use crate::headless;
	use crate::math::{Formula, Laid, Placement, lay_out};

	struct HeavyMath(Vec<Laid>);

	impl Render for HeavyMath {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			v_flex().size_full().p_4().gap_2().bg(cx.theme().background).children(
				self.0.iter().map(|laid| Formula::new(laid.clone(), px(15.), cx.theme().foreground)),
			)
		}
	}

	#[test]
	fn math_heavy_passage_draws_cleanly_after_outline_cache_warms() {
		let formulas = [
			r"\sum_{i=1}^{n} \int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
			r"\mathbb{R}^n \times \mathcal{L} \to \mathbb{C}, \quad \left(\frac{\partial f}{\partial x}\right)",
			r"\oint_C \mathbf{F}\cdot d\mathbf{r} = \iint_S (\nabla \times \mathbf{F})\cdot d\mathbf{S}",
			r"\begin{pmatrix} a & b & c \\ d & e & f \\ g & h & i \end{pmatrix} \begin{bmatrix} x \\ y \\ z \end{bmatrix}",
		];
		let laid: Vec<Laid> = (0..12).map(|ix| lay_out(formulas[ix % formulas.len()], Placement::Display).unwrap()).collect();
		let mut cx = headless::context();
		let (window, _) = headless::open(&mut cx, size(px(900.), px(1200.)), |_, cx| cx.new(|_| HeavyMath(laid)));
		// Warm the outline cache on the first frame, then measure ten steady-state repaints.
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mut times: Vec<Duration> = (0..10)
			.map(|_| {
				let start = Instant::now();
				cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
				start.elapsed()
			})
			.collect();
		times.sort();
		let median = times[times.len() / 2];
		eprintln!("math-heavy passage (12 display formulas) median frame draw: {median:?}");
		assert!(median < Duration::from_secs(1), "math-heavy frame draw took unexpectedly long: {median:?}");
	}
}
