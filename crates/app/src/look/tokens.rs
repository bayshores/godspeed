//! What a look is made of that is plain data: colours, faces, sizes and corners. Each look fills
//! one `Tokens` in its own `tokens.rs`, and kit code reads them without asking which look is on.
//! A field joins when something draws with it.

use gpui_kit::{BoxShadow, FontWeight, Hsla, Pixels, rgb};

use super::compose::Width;

pub(crate) struct Tokens {
	pub(crate) surface: Surfaces,
	pub(crate) text: TextTiers,
	pub(crate) status: Status,
	/// The eight space colours, in today's stored order (Blue, Plum, Green, Red, Yellow, Teal,
	/// Olive, Clay).
	pub(crate) spaces: [SpaceColours; 8],
	pub(crate) fonts: Fonts,
	pub(crate) type_: TypeScale,
	pub(crate) space: Spacing,
	pub(crate) size: Sizes,
	pub(crate) radius: Radii,
	pub(crate) keys: Keys,
	pub(crate) shadow: Shadows,
}

pub(crate) struct Surfaces {
	/// Behind everything: the window and the bars around the page.
	pub(crate) frame: Hsla,
	/// Where the page sits.
	pub(crate) page: Hsla,
	/// The navigation column.
	pub(crate) side: Hsla,
	/// The selected row of the navigation: Quiet's `raised`, Tool's `bg.active`.
	pub(crate) nav_selected: Hsla,
	/// A selected tab or picked row.
	pub(crate) selected: Hsla,
	/// Menus, popovers and tooltips.
	pub(crate) overlay: Hsla,
	/// The blocks that stand where a part of a page will be while its read is out.
	pub(crate) placeholder: Hsla,
	/// Behind the navigation sliding in over a narrow page.
	pub(crate) dim: Hsla,
}

pub(crate) struct TextTiers {
	/// Titles, content, reading text.
	pub(crate) one: Hsla,
	/// Supporting lines, navigation at rest.
	pub(crate) two: Hsla,
	/// Times, counts, placeholders.
	pub(crate) three: Hsla,
}

pub(crate) struct Status {
	/// A wrong answer, an error, and in these looks a late deadline.
	pub(crate) wrong: Hsla,
}

pub(crate) struct SpaceColours {
	pub(crate) fill: Hsla,
}

/// Family names as the bundled files give them.
pub(crate) struct Fonts {
	pub(crate) ui: &'static str,
	pub(crate) reading: &'static str,
	pub(crate) mono: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) struct TypeRole {
	pub(crate) size: Pixels,
	pub(crate) line: Pixels,
	pub(crate) weight: FontWeight,
}

pub(crate) struct TypeScale {
	/// Navigation rows, keys, times and counts in rows.
	pub(crate) ui: TypeRole,
	/// Row titles, list text, supporting lines.
	pub(crate) body: TypeRole,
	/// The words on a key.
	pub(crate) key: TypeRole,
}

pub(crate) struct Spacing {
	/// From the window's edge to the page's panel.
	pub(crate) inset: ByWidth<Pixels>,
	/// The page's empty sides, by the page's own width.
	pub(crate) page_side: ByWidth<Pixels>,
	/// A key's empty sides around its words.
	pub(crate) key_side: Pixels,
	/// Where a sparse page's one group starts, as a share of the page's height.
	pub(crate) sparse_top: f32,
}

pub(crate) struct Sizes {
	/// The navigation column's width; nothing at a width where it is hidden.
	pub(crate) nav: ByWidth<Option<Pixels>>,
	/// The navigation's width when it slides in over a narrow page.
	pub(crate) nav_over: Pixels,
	/// Activity docked beside the page.
	pub(crate) activity: Pixels,
	pub(crate) nav_row: Pixels,
	/// The page head along the panel's top.
	pub(crate) head: Pixels,
	pub(crate) starter_row: Pixels,
	pub(crate) spaces_row: Pixels,
	/// A key with words, outside bars.
	pub(crate) key: Pixels,
	/// A key in a bar, and an icon key's side.
	pub(crate) bar_key: Pixels,
}

pub(crate) struct Radii {
	pub(crate) panel: Pixels,
	pub(crate) key: Pixels,
	/// A space's colour square.
	pub(crate) square: Pixels,
	/// Menus and popovers.
	pub(crate) menu: Pixels,
}

/// A key's fill at rest, under the pointer and held down.
#[derive(Clone, Copy)]
pub(crate) struct KeyTones {
	pub(crate) rest: Hsla,
	pub(crate) hover: Hsla,
	pub(crate) pressed: Hsla,
}

pub(crate) struct Keys {
	/// Rows, tabs and icon keys: no fill at rest.
	pub(crate) flat: KeyTones,
	/// The ordinary key with words, such as "Try again".
	pub(crate) plain: KeyTones,
}

pub(crate) struct Shadows {
	/// Under an ordinary key; none in a look whose keys are flat.
	pub(crate) lift: Vec<BoxShadow>,
}

/// One value for each of the four widths.
pub(crate) struct ByWidth<T> {
	pub(crate) narrow: T,
	pub(crate) medium: T,
	pub(crate) wide: T,
	pub(crate) very_wide: T,
}

impl<T: Copy> ByWidth<T> {
	pub(crate) fn at(&self, width: Width) -> T {
		match width {
			Width::Narrow => self.narrow,
			Width::Medium => self.medium,
			Width::Wide => self.wide,
			Width::VeryWide => self.very_wide,
		}
	}
}

/// A colour written as the design files write it, `0x101010`.
pub(crate) fn hex(value: u32) -> Hsla {
	rgb(value).into()
}

/// No fill, in the tone a fill fades in from, so a fade does not pass through black.
pub(crate) fn clear(tone: u32) -> Hsla {
	hex(tone).opacity(0.)
}

/// The eight space colours from their fills.
pub(crate) fn space_fills(fills: [u32; 8]) -> [SpaceColours; 8] {
	fills.map(|fill| SpaceColours { fill: hex(fill) })
}
