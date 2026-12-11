//! Letters drawn from their font outlines as filled paths, for fonts gpui's text system refuses to
//! load (the KaTeX ones). Each glyph's outline is read once and kept for the app's life.

use std::collections::HashMap;

use gpui_kit::{Hsla, PathBuilder, Pixels, Point, Window};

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
