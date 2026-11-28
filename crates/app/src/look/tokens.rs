//! What a look is made of that is plain data: colours, faces, sizes and corners. Each look fills
//! one `Tokens` in its own `tokens.rs`, and kit code reads them without asking which look is on.
//! A field joins when something draws with it.

use gpui_kit::{BoxShadow, FontWeight, Hsla, Pixels, point, px, rgb, rgba};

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
	/// The page's one raised object, such as Home's box.
	pub(crate) raised: Hsla,
	/// A raised object while its field has the keys, or stepped up for a moment.
	pub(crate) raised_hover: Hsla,
	/// The empty part of a meter, an unlit day square. A fill, never a line.
	pub(crate) track: Hsla,
	/// Sunken things that hold data or what is typed, such as the week and the study field.
	pub(crate) well: Hsla,
	/// Today's column in the week.
	pub(crate) today: Hsla,
	/// A line that is data, such as a day's tick in the week.
	pub(crate) data: Hsla,
}

pub(crate) struct TextTiers {
	/// Titles, content, reading text.
	pub(crate) one: Hsla,
	/// Supporting lines, navigation at rest.
	pub(crate) two: Hsla,
	/// Times, counts, placeholders.
	pub(crate) three: Hsla,
	/// Words on the main key.
	pub(crate) on_main: Hsla,
	/// A mark beside the main key's words, such as its return mark.
	pub(crate) main_mark: Hsla,
}

pub(crate) struct Status {
	/// A wrong answer and an error.
	pub(crate) wrong: Hsla,
	/// A late deadline: the wrong colour in some looks, a colour of its own in others.
	pub(crate) late: Hsla,
	/// A right answer, and a deadline done.
	pub(crate) right: Hsla,
}

pub(crate) struct SpaceColours {
	pub(crate) fill: Hsla,
}

/// Family names as the bundled files give them.
pub(crate) struct Fonts {
	pub(crate) ui: &'static str,
	/// The face of the largest words, such as Home's wordmark.
	pub(crate) display: &'static str,
	pub(crate) reading: &'static str,
	pub(crate) mono: &'static str,
	/// The face of counts, times and the large number of a time left.
	pub(crate) numbers: &'static str,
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
	/// What is typed in Home's box.
	pub(crate) field: TypeRole,
	/// Titles of things: a pop-up's deadline name.
	pub(crate) section: TypeRole,
	/// Home's largest words in the display face (Quiet's wordmark, Tool's date), and on a narrow
	/// page.
	pub(crate) mark: TypeRole,
	pub(crate) mark_narrow: TypeRole,
	/// Words that say where you are or name the teacher, a step heavier than `ui`.
	pub(crate) strong: TypeRole,
	/// A sub-head between `section` and `ui`: the words around a large number, a tile's name.
	pub(crate) sub: TypeRole,
	/// Counts and times in rows, in the numbers' face.
	pub(crate) count: TypeRole,
	/// The large number of a time left, in the numbers' face.
	pub(crate) count_lead: TypeRole,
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
	/// Between the sections of a page.
	pub(crate) section: Pixels,
	/// Inside a section, from its label to its content, and between its items.
	pub(crate) inside: Pixels,
}

pub(crate) struct Sizes {
	/// The navigation column's width; nothing at a width where it is hidden.
	pub(crate) nav: ByWidth<Option<Pixels>>,
	/// The same while Activity is open, where a look folds the navigation away to make room.
	pub(crate) nav_with_activity: ByWidth<Option<Pixels>>,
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
	/// A block in the week.
	pub(crate) block: Pixels,
	/// The square key over a block's colour square, "Mark done" and "Undo".
	pub(crate) mark_key: Pixels,
	/// A chip, such as "2 new files since Monday".
	pub(crate) chip: Pixels,
	/// A meter's height.
	pub(crate) meter: Pixels,
	/// One studied day's square.
	pub(crate) day: Pixels,
}

pub(crate) struct Radii {
	pub(crate) panel: Pixels,
	pub(crate) key: Pixels,
	/// A space's colour square.
	pub(crate) square: Pixels,
	/// Menus and popovers.
	pub(crate) menu: Pixels,
	/// Home's box, the writing box.
	pub(crate) field: Pixels,
	/// A block in the week, a chip.
	pub(crate) block: Pixels,
	/// The square key over a block's colour square, a studied day's square.
	pub(crate) mark_key: Pixels,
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
	/// An ordinary key on a raised object.
	pub(crate) on_raised: KeyTones,
	/// The view's one main key.
	pub(crate) main: KeyTones,
}

pub(crate) struct Shadows {
	/// Under an ordinary key and a block in the week; none in a look whose keys are flat.
	pub(crate) lift: Vec<BoxShadow>,
	/// Under the page's one raised object.
	pub(crate) raised: Vec<BoxShadow>,
	/// Inside a well; none in a look with no wells.
	pub(crate) well: Vec<BoxShadow>,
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

/// A shadow of `colour` (RGBA), `down` below its object, blurred by `blur`.
pub(crate) fn shadow(colour: u32, down: f32, blur: f32) -> BoxShadow {
	BoxShadow { color: rgba(colour).into(), offset: point(px(0.), px(down)), blur_radius: px(blur), spread_radius: px(0.), inset: false }
}

/// The eight space colours from their fills.
pub(crate) fn space_fills(fills: [u32; 8]) -> [SpaceColours; 8] {
	fills.map(|fill| SpaceColours { fill: hex(fill) })
}
