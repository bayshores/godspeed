//! The looks of the controls filled from the `v0.6.83` ("Book + Color") tokens: `.lh-popup`
//! menus, pop-up cards and notices (bar-dark with crisp 1 px rim, zero drop shadow), `.lh-well`
//! fields with 1 px `--lh-edge` border and 2 px `--ring` focus edge, switches, segmented choices,
//! select lists, folds, pane edges and file drops.

use gpui_kit::{Hsla, Pixels};

use super::moves::Move;

/// A menu (`.lh-popup`): bar-dark surface, 1 px rim, 2 px corners.
pub(crate) struct MenuLook {
	pub(crate) fill: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) radius: Pixels,
	/// Between its edge and its rows.
	pub(crate) padding: Pixels,
	pub(crate) row: Pixels,
	/// A row under the pointer or the keys.
	pub(crate) row_hover: Hsla,
	pub(crate) width: Pixels,
}

/// A card that pops up from a thing on the page (`.lh-popup`).
pub(crate) struct CardLook {
	pub(crate) fill: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) radius: Pixels,
	pub(crate) padding: Pixels,
	pub(crate) width: Pixels,
}

/// The slim notice row at the window's foot (`.lh-popup`), with its space's square.
pub(crate) struct NoticeLook {
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) radius: Pixels,
	pub(crate) square: Pixels,
}

/// A one-line field (`.lh-well`): 40 px tall, 2 px corners, 1 px `--lh-edge` border, 2 px `--ring`
/// border when focused.
pub(crate) struct FieldLook {
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) focused: Hsla,
	pub(crate) border: Hsla,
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
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) border: Hsla,
	pub(crate) picked: Hsla,
	pub(crate) radius: Pixels,
	/// Between its parts.
	pub(crate) gap: Pixels,
}

/// A select: a field that opens its list as a menu.
pub(crate) struct SelectLook {
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) border: Hsla,
	/// While its list is open.
	pub(crate) open: Hsla,
	pub(crate) radius: Pixels,
}

/// A fold's head row, whose chevron turns as it opens.
pub(crate) struct FoldLook {
	pub(crate) head: Pixels,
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
