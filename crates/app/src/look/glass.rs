//! What a glass part is made of: a see-through fill, a 1 px rim that fades from its top to its
//! foot, its corners, and the panel's shadow. `kit::glass` paints one.

use gpui_kit::{Hsla, Pixels};

/// A 1 px edge, `top` at the part's top fading to `bottom` at its foot.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Rim {
	pub(crate) top: Hsla,
	pub(crate) bottom: Hsla,
}

/// One glass part. `tint` is a trace of the open space's color laid over the fill.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Glass {
	pub(crate) fill: Hsla,
	pub(crate) tint: Option<Hsla>,
	pub(crate) rim: Option<Rim>,
	pub(crate) radius: Pixels,
	/// The panel's one soft shadow lies under it.
	pub(crate) shadow: bool,
}

/// What a part gains under the pointer and pressed: white over its fill, its rim brightening, and
/// the scale a press squeezes it to (a tile, and a small icon key).
#[derive(Clone, Copy)]
pub(crate) struct Push {
	pub(crate) hover: f32,
	pub(crate) press: f32,
	pub(crate) rim: Rim,
	pub(crate) tile_scale: f32,
	pub(crate) key_scale: f32,
}

/// The named glass parts.
pub(crate) struct GlassLooks {
	/// A key with words, a tab, a switch tile.
	pub(crate) tile: Glass,
	/// The lit tile: the open tab, the chosen one of a few.
	pub(crate) lit: Glass,
	/// The lesson tile.
	pub(crate) lesson: Glass,
	/// A dark well: the Ask box, a field. It keeps its black under the pointer.
	pub(crate) well: Glass,
	/// The well while it holds the keyboard.
	pub(crate) well_focus: Glass,
	/// A card or a block set inside a sheet's column (a check, a figure's frame, a note): white 7%
	/// with no rim, since the sheet is the one glass surface around it.
	pub(crate) card: Glass,
	/// A row in a list of like things: no fill at rest, the pointer or the open one lights it.
	pub(crate) list_row: Glass,
	/// The panel, a column beside the page, a menu, a dialog or a sheet.
	pub(crate) panel: Glass,
	/// A destructive key: the tile in a deep red, see-through, dark enough that the words' color
	/// reads on it at rest and under the pointer.
	pub(crate) danger: Glass,
	pub(crate) push: Push,
}

impl GlassLooks {
	/// The tile's fill under the pointer, for a part that can only set a background.
	pub(crate) fn tile_hover(&self) -> Hsla {
		Hsla { a: self.tile.fill.a + self.push.hover, ..self.tile.fill }
	}
}
