//! Crisp-edge pixel-grid glyphs. Each glyph snaps to an integer point scale per pixel and draws
//! via `window.paint_quad` so every square stays razor-sharp at 1× and Retina scales.

use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Hsla, Pixels, Window, canvas, div, fill, point, px, size};

/// The bespoke pixel-art icons used across the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PixelGlyph {
	Chevron,
	More,
	Plus,
	Minus,
	Check,
	Close,
	Pages,
	Search,
	Key,
	Folder,
	FolderOpen,
	FolderPlus,
	File,
	Copy,
	Tree,
	Branch,
	Crystal,
	Pencil,
	PencilSmall,
	/// The window keys of the top bar on Windows and Linux.
	Maximize,
	Restore,
	/// A space's icon, by its name in `SPACE_ICONS`.
	SpaceIcon(&'static str),
}

/// Each space icon as an 11 by 11 grid; a name this list does not hold shows the open book, as a
/// space without an icon does.
fn space_icon_rows(name: &str) -> &'static [&'static str] {
	match name {
		"cpu" => &["..#.#.#.#..", ".#########.", "##.......##", ".#.#####.#.", "##.#####.##", ".#.#####.#.", "##.#####.##", ".#.#####.#.", "##.......##", ".#########.", "..#.#.#.#.."],
		"code" => &["...........", "...........", "......#....", "..#...#.#..", ".#...#...#.", "#....#....#", ".#...#...#.", "..#.#...#..", "....#......", "...........", "..........."],
		"sigma" => &[".#########.", ".##......#.", "..##.......", "...##......", "....##.....", ".....##....", "....##.....", "...##......", "..##.......", ".##......#.", ".#########."],
		"chart-line" => &[".....#.....", ".....#.....", ".....#.....", "...#.#.#...", "...#.#.#...", "...#.#.#...", ".#.#.#.#.#.", ".#.#.#.#.#.", ".#.#.#.#.#.", ".#########.", "..........."],
		"atom" => &[".........##", ".........##", "...###.....", ".##...##...", ".#.....#...", "#...#...#..", "#..###..#..", "#...#...#..", ".#.....#...", ".##...##...", "...###....."],
		"flask-conical" => &["...........", "...#####...", "....#.#....", "....#.#....", "....#.#....", "...#...#...", "..#.....#..", ".#########.", "###########", "###########", "..........."],
		"dna" => &["..#.....#..", "..#######..", "...#...#...", "....#.#....", ".....#.....", "....#.#....", "...#...#...", "..#######..", "...#...#...", "....#.#....", ".....#....."],
		"brain" => &["...........", "..###.###..", ".####.####.", "#####.#####", "##.##.##.##", "#####.#####", "#.###.###.#", "#####.#####", ".####.####.", "..###.###..", "..........."],
		"landmark" => &[".....#.....", "...#####...", ".#########.", "###########", "..#..#..#..", "..#..#..#..", "..#..#..#..", "..#..#..#..", "###########", "###########", "..........."],
		"scale" => &["...........", ".....#.....", ".#########.", ".#...#...#.", ".#...#...#.", "###..#..###", ".....#.....", ".....#.....", "...#####...", "...........", "..........."],
		"trending-up" => &["...........", "...........", "......####.", "........##.", ".......#.#.", "....#.#..#.", "...#.#.....", "..#........", ".#.........", "...........", "..........."],
		"globe" => &["...#####...", "..#..#..#..", ".#...#...#.", "#....#....#", "#....#....#", "###########", "#....#....#", "#....#....#", ".#...#...#.", "..#..#..#..", "...#####..."],
		"languages" => &[".#########.", "#.........#", "#....#....#", "#...#.#...#", "#...###...#", "#...#.#...#", "#.........#", ".#########.", "..##.......", "..#........", "..........."],
		"palette" => &["...........", "..#######..", ".#.......#.", "#..#..#...#", "#.........#", "#.#......##", "#.......#..", "#..#...#...", ".#.....#...", "..#####....", "..........."],
		"music" => &["....######.", "....######.", "....#....#.", "....#....#.", "....#....#.", "....#....#.", "..###..###.", ".####.####.", ".####.####.", "..##...##..", "..........."],
		_ => &["...........", ".###...###.", "#...#.#...#", "#....#....#", "#....#....#", "#....#....#", "#....#....#", "#.###.###.#", "##...#...##", "...........", "..........."],
	}
}

impl PixelGlyph {
	/// Bitmap rows for this glyph (`#` is a filled square pixel).
	pub(crate) fn rows(self) -> &'static [&'static str] {
		match self {
			PixelGlyph::Chevron => &["#..", ".#.", "..#", ".#.", "#.."],
			PixelGlyph::More => &["#.#.#"],
			PixelGlyph::Plus => &["..#..", "..#..", "#####", "..#..", "..#.."],
			PixelGlyph::Minus => &[".....", ".....", "#####", ".....", "....."],
			PixelGlyph::Check => &["......#", ".....#.", "#...#..", ".#.#...", "..#...."],
			PixelGlyph::Close => &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"],
			PixelGlyph::Pages => &["..####", "..#..#", "####.#", "#..###", "#..#..", "####.."],
			PixelGlyph::Search => &[".##...", "#..#..", "#..#..", ".###..", "....#.", ".....#"],
			PixelGlyph::Key => &[".##......", "#..#.....", "#..######", "#..#.#.#.", ".##......"],
			PixelGlyph::Folder => &["###......", "#########", "#.......#", "#.......#", "#.......#", "#########"],
			PixelGlyph::FolderOpen => &["###......", "########.", "#......##", "#.#######", "#.#.....#", "#########"],
			PixelGlyph::FolderPlus => &["###......", "#########", "#...#...#", "#..###..#", "#...#...#", "#########"],
			PixelGlyph::File => &["#####..", "#...##.", "#....##", "#.....#", "#.....#", "#######"],
			PixelGlyph::Copy => &["..#####", "..#...#", "#####.#", "#...###", "#...#..", "#####.."],
			PixelGlyph::Tree => &["##....", "##....", ".#.##.", ".#....", ".####."],
			PixelGlyph::Branch => &["..###..", "...#...", ".#####.", ".#...#.", "##...##", "##...##"],
			PixelGlyph::Crystal => &[
				"...#.....",
				"...###...",
				"..#.###..",
				"..#.#####",
				".###.####",
				".###.####",
				"#####.##.",
				"####.###.",
				".###.###.",
				"..##.##..",
				"...###...",
				"....#....",
			],
			PixelGlyph::Pencil => &[
				".......#.",
				"......###",
				".....###.",
				"....###..",
				"...###...",
				"..###....",
				".#.#.....",
				".##......",
				"#........",
			],
			PixelGlyph::PencilSmall => &["....#.", "...###", "..###.", ".###..", "##....", "#....."],
			PixelGlyph::Maximize => &["#####", "#...#", "#...#", "#...#", "#####"],
			PixelGlyph::Restore => &["..####", "..#..#", "####.#", "#..###", "#..#..", "####.."],
			PixelGlyph::SpaceIcon(name) => space_icon_rows(name),
		}
	}

	/// Natural requested height in points for this glyph (keeping 1-row `More` at 3 px dots and
	/// taller glyphs like `Crystal` and `Pencil` at clean integer scales).
	pub(crate) fn default_size(self) -> f32 {
		match self {
			PixelGlyph::More => 3.,
			PixelGlyph::Crystal => 12.,
			PixelGlyph::Pencil => 18.,
			PixelGlyph::PencilSmall => 12.,
			_ => 11.,
		}
	}
}

/// Quarter-turn clockwise rotation for directional glyphs such as `Chevron`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rotation {
	Deg0,
	Deg90,
	Deg180,
	Deg270,
}

impl Rotation {
	/// Maps a degree angle (`0`, `90`, `180`, `270`, or arbitrary radians snapped to nearest 90°).
	pub(crate) fn from_degrees(deg: i32) -> Rotation {
		match deg.rem_euclid(360) {
			45..135 => Rotation::Deg90,
			135..225 => Rotation::Deg180,
			225..315 => Rotation::Deg270,
			_ => Rotation::Deg0,
		}
	}

	/// Rotates grid coordinate `(x, y)` inside a `cols × rows` bitmap and returns the rotated
	/// `(x, y)` inside the rotated dimensions.
	fn map(self, x: usize, y: usize, cols: usize, rows: usize) -> (usize, usize) {
		match self {
			Rotation::Deg0 => (x, y),
			Rotation::Deg90 => (rows - 1 - y, x),
			Rotation::Deg180 => (cols - 1 - x, rows - 1 - y),
			Rotation::Deg270 => (y, cols - 1 - x),
		}
	}

	fn dimensions(self, cols: usize, rows: usize) -> (usize, usize) {
		match self {
			Rotation::Deg0 | Rotation::Deg180 => (cols, rows),
			Rotation::Deg90 | Rotation::Deg270 => (rows, cols),
		}
	}
}

/// Computes the snapped integer scale and rendered `(width, height)` in points for `glyph`.
pub(crate) fn metrics(glyph: PixelGlyph, requested_size: f32, rotation: Rotation) -> (f32, f32, f32) {
	let bitmap = glyph.rows();
	let rows = bitmap.len();
	let cols = bitmap.first().map_or(0, |row| row.len());
	let scale = (requested_size / (rows.max(1) as f32)).round().max(1.);
	let (out_cols, out_rows) = rotation.dimensions(cols, rows);
	(scale, (out_cols as f32) * scale, (out_rows as f32) * scale)
}

/// A crisp pixel-grid icon element rendered via `window.paint_quad`.
#[derive(IntoElement)]
pub(crate) struct PixelIcon {
	glyph: PixelGlyph,
	size: f32,
	color: Hsla,
	rotation: Rotation,
}

impl PixelIcon {
	pub(crate) fn new(glyph: PixelGlyph) -> PixelIcon {
		PixelIcon { glyph, size: glyph.default_size(), color: gpui_kit::white(), rotation: Rotation::Deg0 }
	}

	/// Sets the requested height in points (snapped to the nearest whole pixel scale).
	pub(crate) fn size(mut self, size: Pixels) -> PixelIcon {
		self.size = f32::from(size);
		self
	}

	/// Sets the fill color of every lit pixel.
	pub(crate) fn color(mut self, color: Hsla) -> PixelIcon {
		self.color = color;
		self
	}

	/// Rotates the glyph clockwise by `degrees` (`0`, `90`, `180`, `270`).
	pub(crate) fn rotate(mut self, degrees: i32) -> PixelIcon {
		self.rotation = Rotation::from_degrees(degrees);
		self
	}
}

impl From<PixelGlyph> for PixelIcon {
	fn from(glyph: PixelGlyph) -> PixelIcon {
		PixelIcon::new(glyph)
	}
}

impl RenderOnce for PixelIcon {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let bitmap = self.glyph.rows();
		let rows = bitmap.len();
		let cols = bitmap.first().map_or(0, |row| row.len());
		let (scale, width, height) = metrics(self.glyph, self.size, self.rotation);
		let color = self.color;
		let rotation = self.rotation;
		div()
			.flex_none()
			.w(px(width))
			.h(px(height))
			.child(
				canvas(
					|_, _, _| {},
					move |bounds, (), window, _| {
						for (y, row) in bitmap.iter().enumerate() {
							for (x, ch) in row.bytes().enumerate() {
								if ch != b'#' {
									continue;
								}
								let (rx, ry) = rotation.map(x, y, cols, rows);
								let rect = Bounds::new(
									bounds.origin + point(px((rx as f32) * scale), px((ry as f32) * scale)),
									size(px(scale), px(scale)),
								);
								window.paint_quad(fill(rect, color));
							}
						}
					},
				)
				.size_full(),
			)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const ALL: [PixelGlyph; 20] = [
		PixelGlyph::Chevron,
		PixelGlyph::More,
		PixelGlyph::Plus,
		PixelGlyph::Minus,
		PixelGlyph::Check,
		PixelGlyph::Close,
		PixelGlyph::Pages,
		PixelGlyph::Search,
		PixelGlyph::Key,
		PixelGlyph::Folder,
		PixelGlyph::FolderOpen,
		PixelGlyph::FolderPlus,
		PixelGlyph::File,
		PixelGlyph::Copy,
		PixelGlyph::Tree,
		PixelGlyph::Crystal,
		PixelGlyph::Pencil,
		PixelGlyph::PencilSmall,
		PixelGlyph::Maximize,
		PixelGlyph::Restore,
	];

	#[test]
	fn all_twenty_one_glyphs_have_rectangular_bitmaps_and_positive_integer_scales() {
		for glyph in ALL {
			let rows = glyph.rows();
			assert!(!rows.is_empty());
			let cols = rows[0].len();
			assert!(cols > 0);
			assert!(rows.iter().all(|row| row.len() == cols), "{glyph:?} has ragged rows");
			let (scale, w, h) = metrics(glyph, glyph.default_size(), Rotation::Deg0);
			assert!(scale >= 1. && (scale - scale.round()).abs() < f32::EPSILON);
			assert!(w > 0. && h > 0.);
		}
	}

	#[test]
	fn every_space_icon_has_its_own_eleven_by_eleven_grid() {
		let book = space_icon_rows("book-open");
		for (name, _) in gs_core::contracts::space::SPACE_ICONS {
			let rows = PixelGlyph::SpaceIcon(name).rows();
			assert_eq!(rows.len(), 11, "{name} is not 11 rows");
			assert!(rows.iter().all(|row| row.len() == 11), "{name} has a row that is not 11 wide");
			assert!(name == "book-open" || rows != book, "{name} falls back to the open book");
		}
		assert_eq!(metrics(PixelGlyph::SpaceIcon("cpu"), 22., Rotation::Deg0), (2., 22., 22.), "a space icon draws 22 points at 2 points a pixel");
	}

	#[test]
	fn chevron_rotation_swaps_dimensions_on_quarter_turns() {
		let (_, w0, h0) = metrics(PixelGlyph::Chevron, 11., Rotation::Deg0);
		let (_, w90, h90) = metrics(PixelGlyph::Chevron, 11., Rotation::Deg90);
		let (_, w180, h180) = metrics(PixelGlyph::Chevron, 11., Rotation::Deg180);
		let (_, w270, h270) = metrics(PixelGlyph::Chevron, 11., Rotation::Deg270);
		assert_eq!((w0, h0), (6., 10.));
		assert_eq!((w90, h90), (10., 6.));
		assert_eq!((w180, h180), (6., 10.));
		assert_eq!((w270, h270), (10., 6.));
	}
}
