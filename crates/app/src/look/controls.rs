//! Control styles filled from the look's tokens: hanging bar-dark menus, borderless floating
//! pop-up cards and notices (lifted with ambient shadow), well fields with 2 px focus edge,
//! switches, segmented choices, select lists, folds, pane edges and file drops.

use gpui_kit::{Hsla, Pixels};

use super::moves::Move;

/// A menu: bar-dark surface when hanging, elevated borderless tonal surface when floating.
pub(crate) struct MenuLook {
	pub(crate) fill: Hsla,
	/// Between its edge and its rows.
	pub(crate) padding: Pixels,
	pub(crate) row: Pixels,
	/// A row's empty sides.
	pub(crate) side: Pixels,
	/// A row under the pointer or the keys.
	pub(crate) row_hover: Hsla,
	pub(crate) width: Pixels,
}

/// A card that pops up from a thing on the page.
pub(crate) struct CardLook {
	pub(crate) fill: Hsla,
	pub(crate) radius: Pixels,
	pub(crate) padding: Pixels,
	pub(crate) width: Pixels,
}

/// The slim notice row at the window's foot, with its space's square.
pub(crate) struct NoticeLook {
	/// Darker than a menu's: a notice floats over any part of the page, the fog's lightest too, and
	/// its close key keeps the panel's floor under the pointer there at the start darkness.
	pub(crate) fill: Hsla,
	pub(crate) height: Pixels,
	pub(crate) radius: Pixels,
	pub(crate) square: Pixels,
}

/// A one-line field: 40 px tall, borderless notched well at rest, 2 px inset focus frame.
pub(crate) struct FieldLook {
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) focused: Hsla,
	pub(crate) focus_border: Hsla,
	pub(crate) radius: Pixels,
	/// Its empty sides around what is typed.
	pub(crate) side: Pixels,
	pub(crate) error: Hsla,
	/// Between the field and its error line.
	pub(crate) error_gap: Pixels,
}

/// A switch: a track and the knob that slides along it.
pub(crate) struct SwitchLook {
	pub(crate) width: Pixels,
	pub(crate) height: Pixels,
	pub(crate) off: Hsla,
	pub(crate) on: Hsla,
	pub(crate) knob: Pixels,
	pub(crate) knob_off: Hsla,
	pub(crate) knob_on: Hsla,
	pub(crate) slide: Move,
}

/// A segmented choice, its picked part under the sliding fill.
pub(crate) struct ChoiceLook {
	pub(crate) fill: Hsla,
	pub(crate) picked: Hsla,
	/// Between its parts.
	pub(crate) gap: Pixels,
}

/// A select: a field that opens its list as a menu.
pub(crate) struct SelectLook {
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	/// While its list is open.
	pub(crate) open: Hsla,
	pub(crate) radius: Pixels,
}

/// A fold's head row, whose chevron turns as it opens.
pub(crate) struct FoldLook {
	pub(crate) fill: Hsla,
	pub(crate) radius: Pixels,
}

/// The edge a pane is dragged by, clear until the pointer is over it.
pub(crate) struct PaneEdgeLook {
	/// How wide the edge is to grab.
	pub(crate) grab: Pixels,
	pub(crate) rest: Hsla,
	pub(crate) hover: Hsla,
}

/// Where files can be dropped, while they are dragged over it.
pub(crate) struct DropLook {
	pub(crate) fill: Hsla,
	pub(crate) words: Hsla,
}
