//! Letters drawn from their font outlines as filled paths, for what gpui's text system cannot do:
//! fonts it refuses to load (the KaTeX ones) and words turned sideways (gpui lays text out in rows
//! only). Each glyph's outline is read once and kept for the app's life.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Global, Hsla, Path, PathBuilder, Pixels, Point, SharedString, TestSupportExt as _, Window, canvas, div, point, px};

use crate::look::fonts::MONO_REGULAR;

/// One outline drawing step in em, with y pointing down from the baseline.
#[derive(Clone, Copy)]
pub(crate) enum UnitOp {
	Move(f32, f32),
	Line(f32, f32),
	Quad(f32, f32, f32, f32),
	Cubic(f32, f32, f32, f32, f32, f32),
	Close,
}

/// The outline of `ch` in the font `bytes`, in em with y down.
pub(crate) fn read_outline(bytes: &[u8], ch: char) -> Result<Vec<UnitOp>, String> {
	let face = ttf_parser::Face::parse(bytes, 0).map_err(|err| format!("couldn't read a font: {err}"))?;
	let glyph = face.glyph_index(ch).ok_or_else(|| format!("{ch:?} is not in its font"))?;
	Ok(outline(&face, glyph))
}

/// The outline of `glyph` in em with y down.
fn outline(face: &ttf_parser::Face, glyph: ttf_parser::GlyphId) -> Vec<UnitOp> {
	let mut pen = Pen { ops: Vec::new(), inv_em: 1.0 / f32::from(face.units_per_em()) };
	face.outline_glyph(glyph, &mut pen);
	pen.ops
}

/// A fill path of `ops`, each em point placed on screen by `at`.
pub(crate) fn unit_path(ops: &[UnitOp], at: impl Fn(f32, f32) -> Point<Pixels>) -> PathBuilder {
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

/// Fills `path` in `color`; `who` names the caller in the log line when the path cannot be built.
pub(crate) fn fill_path(window: &mut Window, path: PathBuilder, color: Hsla, who: &str) {
	match path.build() {
		Ok(path) => window.paint_path(path, color),
		Err(err) => eprintln!("[{who}] couldn't build a shape: {err:?}"),
	}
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

/// A word laid out in one row, in em: each glyph's outline and where it starts, the row's length,
/// and the font's ascent and descent (both from the baseline, up positive, descent below zero).
struct Row {
	glyphs: Vec<(f32, Rc<[UnitOp]>)>,
	length: f32,
	ascent: f32,
	descent: f32,
}

impl Row {
	/// The line's thickness in em: ascent plus descent.
	fn thickness(&self) -> f32 {
		self.ascent - self.descent
	}
}

/// `text` in the font `bytes`, by each glyph's advance. A letter the font lacks takes no room and
/// is logged.
fn lay_row(bytes: &[u8], text: &str) -> Result<Row, String> {
	let face = ttf_parser::Face::parse(bytes, 0).map_err(|err| format!("couldn't read a font: {err}"))?;
	let inv_em = 1.0 / f32::from(face.units_per_em());
	let mut x = 0.;
	let mut glyphs = Vec::new();
	for ch in text.chars() {
		let Some(id) = face.glyph_index(ch) else {
			eprintln!("[outline_text] {ch:?} is not in its font");
			continue;
		};
		glyphs.push((x, Rc::from(outline(&face, id))));
		x += f32::from(face.glyph_hor_advance(id).unwrap_or(0)) * inv_em;
	}
	Ok(Row { glyphs, length: x, ascent: f32::from(face.ascender()) * inv_em, descent: f32::from(face.descender()) * inv_em })
}

/// Laid rows kept for the app's life, by text: the strip draws the same name every frame, and a
/// teacher has few names over a run.
#[derive(Default)]
struct Rows(HashMap<String, Option<Rc<Row>>>);

impl Global for Rows {}

fn row_of(text: &str, cx: &mut App) -> Option<Rc<Row>> {
	let rows = &mut cx.default_global::<Rows>().0;
	if let Some(row) = rows.get(text) {
		return row.clone();
	}
	let row = match lay_row(MONO_REGULAR, text) {
		Ok(row) => Some(Rc::new(row)),
		Err(why) => {
			eprintln!("[outline_text] {why}");
			None
		}
	};
	rows.insert(text.to_owned(), row.clone());
	row
}

/// Bounded two-generation cache (at most `2 * MAX_GEN` entries) shared by outline and math-glyph
/// caches so hot entries stay warm across frames without unbounded growth.
pub(crate) struct GenCache<K, V, const MAX_GEN: usize> {
	current: HashMap<K, V>,
	prev: HashMap<K, V>,
}

impl<K, V, const MAX_GEN: usize> Default for GenCache<K, V, MAX_GEN> {
	fn default() -> Self {
		Self { current: HashMap::new(), prev: HashMap::new() }
	}
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone, const MAX_GEN: usize> GenCache<K, V, MAX_GEN> {
	pub(crate) fn get(&mut self, key: &K) -> Option<V> {
		if let Some(value) = self.current.get(key) {
			return Some(value.clone());
		}
		let value = self.prev.get(key)?.clone();
		self.insert(key.clone(), value.clone());
		Some(value)
	}

	pub(crate) fn insert(&mut self, key: K, value: V) {
		if self.current.len() >= MAX_GEN {
			self.prev = std::mem::take(&mut self.current);
		}
		self.current.insert(key, value);
	}
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct SidewaysKey {
	text: SharedString,
	size_bits: u32,
	ox_bits: u32,
	oy_bits: u32,
}

thread_local! {
	static SIDEWAYS_CACHE: RefCell<GenCache<SidewaysKey, Rc<[Path]>, 32>> = RefCell::default();
}

/// `text` in the look's mono face, turned a quarter turn clockwise and read from the top, as the
/// browser's `writing-mode: vertical-rl` sets it: the tops of the letters face right. Its box is
/// the line's thickness wide and the word's length tall; a parent with less room clips the end.
pub(crate) fn sideways(id: ElementId, text: &str, font_size: Pixels, color: Hsla, cx: &mut App) -> AnyElement {
	let Some(row) = row_of(text, cx) else { return div().into_any_element() };
	let text_key: SharedString = text.to_owned().into();
	let em = f32::from(font_size);
	let (width, height) = (px(row.thickness() * em), px(row.length * em));
	div()
		.id(id)
		.flex_none()
		.w(width)
		.h(height)
		.child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, _| {
					let key = SidewaysKey {
						text: text_key.clone(),
						size_bits: em.to_bits(),
						ox_bits: f32::from(bounds.origin.x).to_bits(),
						oy_bits: f32::from(bounds.origin.y).to_bits(),
					};
					let paths = match SIDEWAYS_CACHE.with_borrow_mut(|cache| cache.get(&key)) {
						Some(cached) => cached,
						None => {
							// The baseline runs down the box, the ascent to its right.
							let baseline_x = bounds.origin.x + px(-row.descent * em);
							let top = bounds.origin.y;
							let mut built = Vec::with_capacity(row.glyphs.len());
							for (start, ops) in &row.glyphs {
								if ops.is_empty() {
									continue;
								}
								let at = |x: f32, y: f32| point(baseline_x - px(y * em), top + px((start + x) * em));
								match unit_path(ops, at).build() {
									Ok(path) => built.push(path),
									Err(err) => eprintln!("[outline_text] couldn't build a shape: {err:?}"),
								}
							}
							let paths: Rc<[Path]> = built.into();
							SIDEWAYS_CACHE.with_borrow_mut(|cache| cache.insert(key, paths.clone()));
							paths
						}
					};
					for path in paths.iter() {
						window.paint_path(path.clone(), color);
					}
				},
			)
			.size_full(),
		)
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_row_places_each_glyph_after_the_last_ones_advance() {
		let row = lay_row(MONO_REGULAR, "Teacher").unwrap();
		assert_eq!(row.glyphs.len(), 7);
		let starts: Vec<f32> = row.glyphs.iter().map(|(x, _)| *x).collect();
		assert!(starts.windows(2).all(|pair| pair[1] > pair[0]), "glyphs run left to right: {starts:?}");
		// A monospace font: every advance is the same, so the row is seven of them long.
		let advance = starts[1] - starts[0];
		assert!((row.length - advance * 7.).abs() < 1e-4);
		assert!(row.thickness() > 1., "the line holds the ascent and descent: {}", row.thickness());
	}

	#[test]
	fn a_space_takes_room_but_draws_nothing() {
		let row = lay_row(MONO_REGULAR, "a b").unwrap();
		assert_eq!(row.glyphs.len(), 3);
		assert!(row.glyphs[1].1.is_empty());
		assert!(!row.glyphs[2].1.is_empty());
	}
}
