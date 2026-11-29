//! A laid-out formula painted with gpui: glyphs through gpui's text system in the KaTeX fonts (or
//! filled from their outlines where gpui will not load the font), rules as quads, and KaTeX's drawn
//! shapes (radical signs, tall delimiters, stretchy arrows) as filled paths. A glyph's outline is
//! read from its font file once and kept for the app's life.

use std::collections::HashMap;
use std::rc::Rc;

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
	let at = |x: f64, y: f64| origin + point(em * x as f32, em * y as f32);
	for item in laid.items() {
		match item {
			DisplayItem::GlyphPath { x, y, scale, font, char_code, color: own } => {
				let id = FontId::parse(font).unwrap_or(FontId::MainRegular);
				let ch = katex_ttf_glyph_char(id, *char_code);
				let (font_size, at, color) = (em * *scale as f32, at(*x, *y), pick(*own, color));
				match face_for(id, &text_font) {
					Face::Text(font) => glyph(window, ch, font, font_size, at, color),
					Face::Outline => {
						// A glyph with no outline, such as a space, draws nothing.
						if let Some(outline) = outline_of(id, ch, cx).filter(|outline| !outline.is_empty()) {
							let at = |x: f64, y: f64| at + point(font_size * x as f32, font_size * y as f32);
							draw_path(window, path_of(&outline, at, true), color);
						}
					}
				}
			}
			DisplayItem::Line { x, y, width, thickness, color: own, dashed } => {
				let thick = em * *thickness as f32;
				let start = at(*x, *y) - point(px(0.), thick * 0.5);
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
				let bounds = Bounds::new(at(*x, *y), size(em * *width as f32, em * *height as f32));
				window.paint_quad(fill(bounds, pick(*own, color)));
			}
			DisplayItem::Path { x, y, commands, fill: filled, color: own } => {
				shape(window, at(*x, *y), em, commands, *filled, pick(*own, color));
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

/// The outlines of the glyphs filled from their font files, each in em with y down, read the first
/// time the glyph is drawn: a size needs no outline of its own. None for one that could not be read.
#[derive(Default)]
struct Outlines(HashMap<(FontId, char), Option<Rc<[PathCommand]>>>);

impl Global for Outlines {}

fn outline_of(id: FontId, ch: char, cx: &mut App) -> Option<Rc<[PathCommand]>> {
	let kept = &mut cx.default_global::<Outlines>().0;
	kept.entry((id, ch))
		.or_insert_with(|| match read_outline(id, ch) {
			Ok(outline) => Some(outline.into()),
			Err(why) => {
				eprintln!("[math] {why}");
				None
			}
		})
		.clone()
}

fn read_outline(id: FontId, ch: char) -> Result<Vec<PathCommand>, String> {
	let file = file(id).ok_or_else(|| format!("the KaTeX font {} is missing", id.as_str()))?;
	let face = ttf_parser::Face::parse(&file, 0).map_err(|err| format!("couldn't read a KaTeX font: {err}"))?;
	let glyph = face.glyph_index(ch).ok_or_else(|| format!("{ch:?} is not in its KaTeX font"))?;
	let mut pen = Pen { commands: Vec::new(), per_em: f64::from(face.units_per_em()) };
	face.outline_glyph(glyph, &mut pen);
	Ok(pen.commands)
}

/// Writes a glyph's outline, in font units with y up, in em with y down.
struct Pen {
	commands: Vec<PathCommand>,
	per_em: f64,
}

impl Pen {
	fn em(&self, x: f32, y: f32) -> (f64, f64) {
		(f64::from(x) / self.per_em, -f64::from(y) / self.per_em)
	}
}

impl ttf_parser::OutlineBuilder for Pen {
	fn move_to(&mut self, x: f32, y: f32) {
		let (x, y) = self.em(x, y);
		self.commands.push(PathCommand::MoveTo { x, y });
	}

	fn line_to(&mut self, x: f32, y: f32) {
		let (x, y) = self.em(x, y);
		self.commands.push(PathCommand::LineTo { x, y });
	}

	fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
		let ((x1, y1), (x, y)) = (self.em(x1, y1), self.em(x, y));
		self.commands.push(PathCommand::QuadTo { x1, y1, x, y });
	}

	fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
		let ((x1, y1), (x2, y2), (x, y)) = (self.em(x1, y1), self.em(x2, y2), self.em(x, y));
		self.commands.push(PathCommand::CubicTo { x1, y1, x2, y2, x, y });
	}

	fn close(&mut self) {
		self.commands.push(PathCommand::Close);
	}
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
