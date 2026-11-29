//! What the look is made of that is plain data: colors, faces, sizes and corners. Quiet fills one
//! `Tokens` in its `tokens.rs`, and kit code reads them. A field joins when something draws with
//! it.

use gpui_kit::{BoxShadow, FontWeight, Hsla, Pixels, point, px, rgb, rgba};

use super::compose::Width;
use super::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};

pub(crate) struct Tokens {
	pub(crate) surface: Surfaces,
	pub(crate) text: TextTiers,
	pub(crate) status: Status,
	/// The eight space colors, in today's stored order (Blue, Plum, Green, Red, Yellow, Teal,
	/// Olive, Clay).
	pub(crate) spaces: [SpaceColors; 8],
	pub(crate) fonts: Fonts,
	pub(crate) type_: TypeScale,
	pub(crate) space: Spacing,
	pub(crate) size: Sizes,
	pub(crate) radius: Radii,
	pub(crate) keys: Keys,
	pub(crate) shadow: Shadows,
	/// The keyboard focus ring: the one stroke the look draws around a thing.
	pub(crate) ring: Ring,
	pub(crate) dialog: DialogLook,
	#[expect(dead_code, reason = "the menus' package reads it, and takes this line off")]
	pub(crate) menu: MenuLook,
	#[expect(dead_code, reason = "the pop-up cards' package reads it, and takes this line off")]
	pub(crate) card: CardLook,
	#[expect(dead_code, reason = "the notices' package reads it, and takes this line off")]
	pub(crate) notice: NoticeLook,
	#[expect(dead_code, reason = "the fields' package reads it, and takes this line off")]
	pub(crate) field: FieldLook,
	#[expect(dead_code, reason = "the switches' package reads it, and takes this line off")]
	pub(crate) switch: SwitchLook,
	#[expect(dead_code, reason = "the segmented choices' package reads it, and takes this line off")]
	pub(crate) choice: ChoiceLook,
	#[expect(dead_code, reason = "the select lists' package reads it, and takes this line off")]
	pub(crate) select: SelectLook,
	#[expect(dead_code, reason = "the folds' package reads it, and takes this line off")]
	pub(crate) fold: FoldLook,
	#[expect(dead_code, reason = "the panes' package reads it, and takes this line off")]
	pub(crate) pane_edge: PaneEdgeLook,
	#[expect(dead_code, reason = "the file drops' package reads it, and takes this line off")]
	pub(crate) drop: DropLook,
}

/// A ring of `width` in `color`, `outside` the thing it rings, for keyboard focus only.
#[derive(Clone, Copy)]
pub(crate) struct Ring {
	pub(crate) color: Hsla,
	pub(crate) width: Pixels,
	pub(crate) outside: Pixels,
}

/// A dialog's card, centred over the dimmed page.
pub(crate) struct DialogLook {
	pub(crate) fill: Hsla,
	pub(crate) radius: Pixels,
	/// Its width, where the window leaves room for it. The shortcuts list is wider, as today's.
	#[expect(dead_code, reason = "the dialogs' package reads it, and takes this line off")]
	pub(crate) width: Pixels,
	/// Its empty sides, and the least room kept between it and the window's edges.
	pub(crate) padding: Pixels,
	pub(crate) margin: Pixels,
}

pub(crate) struct Surfaces {
	/// Behind everything: the window and the bars around the page.
	pub(crate) frame: Hsla,
	/// Where the page sits.
	pub(crate) page: Hsla,
	/// The navigation column.
	pub(crate) side: Hsla,
	/// The selected row of the navigation.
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
	/// Today's column in the week, a group's head row and a confidence bar's track: the tone a
	/// row has under the pointer.
	pub(crate) hover: Hsla,
}

pub(crate) struct TextTiers {
	/// Titles, content, reading text.
	pub(crate) one: Hsla,
	/// Supporting lines, navigation at rest.
	pub(crate) two: Hsla,
	/// Times, counts, placeholders.
	pub(crate) three: Hsla,
	/// Marks that are not words, as a fact studied but not answered yet. Never words.
	pub(crate) four: Hsla,
	/// Words on the main key.
	pub(crate) on_main: Hsla,
	/// A mark beside the main key's words, such as its return mark.
	pub(crate) main_mark: Hsla,
}

pub(crate) struct Status {
	/// A right answer, a sure level that holds up.
	pub(crate) right: Hsla,
	/// A wrong answer, an error and a late deadline.
	pub(crate) wrong: Hsla,
	/// Due within the hour.
	pub(crate) soon: Hsla,
	/// The five steps from a fact answered wrong to one answered right.
	pub(crate) ramp: [Hsla; 5],
	/// The dark fills of a choice found right, and of one found wrong.
	pub(crate) right_wash: Hsla,
	pub(crate) wrong_wash: Hsla,
}

pub(crate) struct SpaceColors {
	pub(crate) fill: Hsla,
}

/// Family names as the bundled files give them.
pub(crate) struct Fonts {
	pub(crate) ui: &'static str,
	/// The face of the largest words, such as Home's wordmark.
	pub(crate) display: &'static str,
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
	/// What is typed in Home's box.
	pub(crate) field: TypeRole,
	/// Titles of things: a pop-up's deadline name.
	pub(crate) section: TypeRole,
	/// A finished lesson's title over its detail.
	pub(crate) title: TypeRole,
	/// The one large title of a page, in the display face: Progress's Now and its time left.
	pub(crate) display: TypeRole,
	/// The teacher's note, in the reading face's italic.
	pub(crate) note: TypeRole,
	/// Home's wordmark, in the display face, and on a narrow page.
	pub(crate) mark: TypeRole,
	pub(crate) mark_narrow: TypeRole,
	/// The teacher's text in a lesson, in the reading face.
	pub(crate) reading: TypeRole,
	/// The question that waits in Your turn.
	pub(crate) question: TypeRole,
	/// A lesson's spoken lines: a choice, the learner's own words, the wait's sentence.
	pub(crate) talk: TypeRole,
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
	/// The square key over a block's color square, "Mark done" and "Undo".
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
	/// A space's color square.
	pub(crate) square: Pixels,
	/// Menus and popovers.
	pub(crate) menu: Pixels,
	/// Home's box, the writing box.
	pub(crate) field: Pixels,
	/// A block in the week, a chip.
	pub(crate) block: Pixels,
	/// The square key over a block's color square, a studied day's square.
	pub(crate) mark_key: Pixels,
	/// The one raised object of a page, as Progress's Now.
	pub(crate) raised: Pixels,
	/// A row of a list, as a lesson's.
	pub(crate) row: Pixels,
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
	/// Under an ordinary key and a block in the week.
	pub(crate) lift: Vec<BoxShadow>,
	/// Under the page's one raised object.
	pub(crate) raised: Vec<BoxShadow>,
	/// Under a thing that floats over the page: a menu, a pop-up, a tooltip.
	#[expect(dead_code, reason = "the menus' package reads it, and takes this line off")]
	pub(crate) float: Vec<BoxShadow>,
	pub(crate) dialog: Vec<BoxShadow>,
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

/// A color written as the design files write it, `0x101010`.
pub(crate) fn hex(value: u32) -> Hsla {
	rgb(value).into()
}

/// No fill, in the tone a fill fades in from, so a fade does not pass through black.
pub(crate) fn clear(tone: u32) -> Hsla {
	hex(tone).opacity(0.)
}

/// A shadow of `color` (RGBA), `down` below its object, blurred by `blur`.
pub(crate) fn shadow(color: u32, down: f32, blur: f32) -> BoxShadow {
	BoxShadow { color: rgba(color).into(), offset: point(px(0.), px(down)), blur_radius: px(blur), spread_radius: px(0.), inset: false }
}

/// The eight space colors from their fills.
pub(crate) fn space_fills(fills: [u32; 8]) -> [SpaceColors; 8] {
	fills.map(|fill| SpaceColors { fill: hex(fill) })
}
