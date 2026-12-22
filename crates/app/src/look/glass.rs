//! What a glass part is made of: a see-through fill lit from above, a 1 px rim that fades from its
//! top to its foot, its corners, and the panel's shadow. `kit::glass` paints one.

use gpui_kit::{Hsla, Pixels};

/// A 1 px edge, `top` at the part's top fading to `bottom` at its foot.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Rim {
	pub(crate) top: Hsla,
	pub(crate) bottom: Hsla,
}

impl Rim {
	/// The rim with `share` of its strength.
	pub(crate) fn faded(self, share: f32) -> Self {
		Self { top: self.top.opacity(share), bottom: self.bottom.opacity(share) }
	}
}

/// The light from above on a fill: how much lighter it is at its top, and darker at its bottom,
/// than its value, as a change of its alpha.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Light {
	pub(crate) top: f32,
	pub(crate) bottom: f32,
}

/// One glass part. `tint` is a trace of the open space's color laid over the fill.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Glass {
	pub(crate) fill: Hsla,
	pub(crate) light: Light,
	pub(crate) tint: Option<Hsla>,
	pub(crate) rim: Option<Rim>,
	pub(crate) radius: Pixels,
	/// The panel's one soft shadow lies under it.
	pub(crate) shadow: bool,
	/// For a key's glass: the gray laid under its fill where it stands on the learner's picture or
	/// the desktop (`Ground::frost`), so their colors stay back behind it.
	pub(crate) frost: Option<Hsla>,
	/// Whether this glass belongs to the panel family (held to 4.5 in the looks sweep, whatever
	/// fill opacity a dialog, menu, notice or overlay gives it).
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) panel: bool,
}

impl Glass {
	pub(crate) const fn new(fill: Hsla, light: Light, tint: Option<Hsla>, rim: Option<Rim>, radius: Pixels) -> Self {
		#[cfg(all(test, target_os = "macos"))]
		return Self { fill, light, tint, rim, radius, shadow: false, frost: None, panel: false };
		#[cfg(not(all(test, target_os = "macos")))]
		Self { fill, light, tint, rim, radius, shadow: false, frost: None }
	}

	pub(crate) const fn panel(fill: Hsla, light: Light, tint: Option<Hsla>, rim: Option<Rim>, radius: Pixels) -> Self {
		#[cfg(all(test, target_os = "macos"))]
		return Self { fill, light, tint, rim, radius, shadow: true, frost: None, panel: true };
		#[cfg(not(all(test, target_os = "macos")))]
		Self { fill, light, tint, rim, radius, shadow: true, frost: None }
	}
}

/// What a part gains under the pointer and pressed: white over its fill, its rim brightening, and
/// how far a press squeezes every key and tile. A solid lit part, where white cannot show,
/// steps `solid_step` of the way toward the glass instead.
#[derive(Clone, Copy)]
pub(crate) struct Push {
	pub(crate) hover: f32,
	pub(crate) press: f32,
	pub(crate) rim: Rim,
	/// The points each end of a part's longer side comes in at a full press.
	pub(crate) press_in: f32,
	pub(crate) solid_step: f32,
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
	/// A right-answer choice plate or verdict chip: deep emerald glass with a green rim.
	pub(crate) right: Glass,
	/// A wrong-answer choice plate or verdict chip: deep crimson glass with a red rim.
	pub(crate) wrong: Glass,
	pub(crate) push: Push,
}
