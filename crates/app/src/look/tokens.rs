//! What the look is made of that is plain data: colors, faces, sizes and corners. `quiet::tokens`
//! fills the one `Tokens` of the glass look, and `follow_tint` keeps its words in step with the
//! open space's tint.

use gpui_kit::{FontWeight, Hsla, Pixels, SharedString, rgb, transparent_black};

use super::compose::Width;
use super::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};
use super::glass::{Glass, GlassLooks};
use super::ground::{self, Ground};

/// Width of the top bar's inline `⋮` actions trigger inside a lit tab (`space-more`, `lesson_more`).
pub(crate) const BAR_MORE_W: f32 = 28.;

pub(crate) struct Tokens {
	pub(crate) surface: Surfaces,
	pub(crate) text: TextTiers,
	pub(crate) bar: BarTones,
	pub(crate) status: Status,
	/// Cached readable red of words on glass (`error_ink`), kept in step with `ground` by `follow_tint`.
	pub(super) error_ink: Hsla,
	/// The eight space colors (and their readable second-ink spot colors), in stored order
	/// (Blue, Plum, Green, Red, Yellow, Teal, Olive, Clay).
	pub(crate) spaces: [SpaceColors; 8],
	/// The active page's second ink (`--lh-spot`): the current space's spot ink, or `text.one` outside a space.
	pub(crate) active_spot: Hsla,
	/// The open space's color as the window's tint draws it this frame (`look::tint`).
	pub(crate) tint: Hsla,
	/// What lies under the glass for the background being drawn (`look::ground`).
	pub(crate) ground: Ground,
	/// How much of its frost a key lays under its fill this frame: the ground's (`Ground::frost`),
	/// and while one background fades into another, the old one's giving way to it with the fade.
	pub(crate) frost: f32,
	pub(crate) glass: GlassLooks,
	pub(crate) fonts: Fonts,
	pub(crate) type_: TypeScale,
	/// The unscaled 100% type ladder kept as the base for deriving `type_` and `bar_type`.
	pub(crate) base_type: TypeScale,
	/// The gently scaled type ladder for top bars (`1.0×..=1.25×` so bars stay readable without
	/// blowing past their row height at high page zoom).
	pub(crate) bar_type: TypeScale,
	pub(crate) space: Spacing,
	pub(crate) size: Sizes,
	pub(crate) radius: Radii,
	/// The keyboard focus ring: 2 px in `--ring` outside a control.
	pub(crate) ring: Ring,
	pub(crate) dialog: DialogLook,
	pub(crate) menu: MenuLook,
	pub(crate) card: CardLook,
	pub(crate) notice: NoticeLook,
	pub(crate) field: FieldLook,
	pub(crate) switch: SwitchLook,
	pub(crate) choice: ChoiceLook,
	pub(crate) select: SelectLook,
	pub(crate) fold: FoldLook,
	pub(crate) pane_edge: PaneEdgeLook,
	pub(crate) drop: DropLook,
}

impl Tokens {
	/// The glass of the picked part of a pick-one set, rounded by `radius`: a key's, in the pick's
	/// white.
	pub(crate) fn picked_glass(&self, radius: Pixels) -> Glass {
		Glass { fill: self.choice.picked, radius, ..self.glass.tile }
	}

	/// How many times larger the interface's words are than at the usual text size, at least 1: a
	/// width that holds words (a sidebar, a card, a page's column) grows by it, so it holds as many.
	pub(crate) fn text_grow(&self) -> f32 {
		(f32::from(self.type_.ui.size) / f32::from(self.base_type.ui.size)).max(1.)
	}

	/// A width that holds words, `points` wide at the usual text size, grown as much as its words.
	pub(crate) fn widen(&self, points: f32) -> f32 {
		(points * self.text_grow()).round()
	}

	/// The width a page `points` wide lays itself out at: a larger text size lays a page out as a
	/// window narrower by as much would, drawn that much larger.
	pub(crate) fn laid_width(&self, points: f32) -> f32 {
		points / self.text_grow()
	}

	/// As `text_grow`, for the top bar's words, which grow less.
	pub(crate) fn bar_grow(&self) -> f32 {
		(self.bar_type.ui.size / self.base_type.ui.size).max(1.)
	}

	/// The active space's readable second ink (`--lh-spot`), or main text ink outside a space.
	pub(crate) fn spot(&self, space_color: Option<usize>) -> Hsla {
		space_color.map_or(self.text.one, |i| self.spaces[i % self.spaces.len()].spot)
	}

	/// `ink` made only as light as the panel's 4.5 needs on `fill`, at rest and with the pointer's
	/// `hover` layer over it.
	pub(crate) fn panel_ink(&self, ink: Hsla, fill: Hsla, hover: Hsla) -> Hsla {
		let lifted = fill.blend(hover);
		super::derive_theme::ensure_contrast(ink, &[fill, lifted], 4.5, self.page())
	}

	/// The red of words on glass (an error, a late date, a failed or broken thing, a wrong verdict): made
	/// only as light as a panel's 4.5 needs, at rest and under the pointer. Marks keep `status.wrong`.
	pub(crate) fn error_ink(&self) -> Hsla {
		self.error_ink
	}

	/// `error_ink` for a word on its own red wash (a late chip, a failed demo's), which lightens the
	/// panel under it.
	pub(crate) fn error_ink_on_wash(&self) -> Hsla {
		let wash = super::tint::seen(self.menu.fill, self.page()).blend(self.status.wrong_wash);
		self.panel_ink(self.status.wrong, wash, self.menu.row_hover)
	}

	/// `ink` for words on the lesson tile, whose white lightens the page under them.
	pub(crate) fn ink_on_lesson(&self, ink: Hsla) -> Hsla {
		self.panel_ink(ink, self.glass.lesson.fill, transparent_black())
	}

	/// The window's page at its lightest for this frame's tint, as seen: the floor contrast is
	/// judged on.
	pub(crate) fn page(&self) -> Hsla {
		self.ground.page()
	}

	/// The panel as seen inside a part over words, opaque (`look::ground::panel`).
	pub(crate) fn panel(&self) -> Hsla {
		ground::panel(self.ground.in_part())
	}

	/// Takes the window's tint as drawn this frame: the words, the keyboard's ring and the traces of
	/// the space's color on the lit tile and the lesson follow it. The quiet words are judged on the
	/// page over the ground in place, and a key's glass is frosted by `frost`, so call it again when
	/// either changes.
	pub(crate) fn follow_tint(&mut self, color: Hsla) {
		self.tint = color;
		self.text = super::quiet::words_on(color, self.page());
		self.bar.ink = self.text.one;
		self.bar.muted = self.text.two;
		self.surface.tint = self.text.one;
		self.ring.color = self.text.max;
		self.switch.on = self.text.one;
		self.switch.knob_off = self.text.two;
		self.drop.words = self.text.two;
		self.error_ink = self.panel_ink(self.status.wrong, self.menu.fill, self.menu.row_hover);
		self.glass = super::quiet::glass_looks(color, self.frost);
	}
}

/// Colors for surfaces made of the dark top bar (top bar, pop-ups, follow slip).
#[derive(Clone, Copy)]
pub(crate) struct BarTones {
	pub(crate) fill: Hsla,
	pub(crate) ink: Hsla,
	pub(crate) muted: Hsla,
	pub(crate) hover: Hsla,
	/// Tonal active fill for selected bar words and toggles (`Files`, `Graph`, `Noise`, `Menu`).
	pub(crate) active: Hsla,
	pub(crate) card: Hsla,
	pub(crate) border: Hsla,
	pub(crate) edge: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) highlight: Hsla,
	pub(crate) right: Hsla,
	pub(crate) soon: Hsla,
}

/// A ring of `width` in `color`, `outside` the thing it rings, for keyboard focus only.
#[derive(Clone, Copy)]
pub(crate) struct Ring {
	pub(crate) color: Hsla,
	pub(crate) width: Pixels,
	pub(crate) outside: Pixels,
}

/// A dialog's card over the dimmed page with pixel-stepped corners.
pub(crate) struct DialogLook {
	pub(crate) fill: Hsla,
	/// Its width, where the window leaves room for it (`560` normal, `780` wide).
	pub(crate) width: Pixels,
	/// Its empty sides, and the least room kept between it and the window's edges.
	pub(crate) padding: Pixels,
	pub(crate) margin: Pixels,
}

pub(crate) struct Surfaces {
	/// The top bar fill (`--lh-bar`).
	pub(crate) bar: Hsla,
	/// Where the page sits (`--background`).
	pub(crate) page: Hsla,
	/// A sheet or card fill (`--lh-sheet` / `--card`).
	pub(crate) sheet: Hsla,
	/// A block set into a sheet.
	pub(crate) well: Hsla,
	/// A select list directly on the bare page.
	pub(crate) page_well: Hsla,
	/// Standard border (`--border`).
	pub(crate) border: Hsla,
	/// Field borders and empty bars (`--lh-edge`, 3:1 contrast).
	pub(crate) edge: Hsla,
	/// Highlighter fill (`--lh-highlight` / `--lh-mark-bg`).
	pub(crate) highlight: Hsla,
	/// Main accent / primary button fill (`--lh-tint`).
	pub(crate) tint: Hsla,
	/// A selected tab or picked row (`--accent`).
	pub(crate) selected: Hsla,
	/// Loading placeholder blocks (`sheet`).
	pub(crate) placeholder: Hsla,
	/// Raised sheet surface (`sheet`).
	pub(crate) raised: Hsla,
	/// Empty meter track (`border`).
	pub(crate) track: Hsla,
	/// Subtle hover tone (`selected`).
	pub(crate) hover: Hsla,
}

#[derive(Clone, Copy)]
pub(crate) struct TextTiers {
	/// Main interface ink (`--foreground`).
	pub(crate) one: Hsla,
	/// Lesson body prose ink (`--lh-ink-body`).
	pub(crate) body: Hsla,
	/// Supporting lines, muted ink (`--muted-foreground`).
	pub(crate) two: Hsla,
	/// Quietest text, labels, hints (`--lh-ink-3`).
	pub(crate) three: Hsla,
	/// Non-word marks / quiet edge ink (`--lh-edge`).
	pub(crate) four: Hsla,
	/// Strongest ink (`--lh-ink-max`).
	pub(crate) max: Hsla,
	/// Words on the main key (`--primary-foreground`).
	pub(crate) on_main: Hsla,
	/// Words on any of the eight space colors (`--lh-on-space`, `#0c0c0c`).
	pub(crate) on_space: Hsla,
}

pub(crate) struct Status {
	/// A right answer, a sure level that holds up (`--lh-ans-right`).
	pub(crate) right: Hsla,
	/// A wrong answer, an error and a late deadline (`--lh-ans-wrong`).
	pub(crate) wrong: Hsla,
	/// Due within the hour / warning (`--lh-ramp-3`).
	pub(crate) soon: Hsla,
	/// The five steps from a fact answered wrong to one answered right (`--lh-ramp-1..5`).
	pub(crate) ramp: [Hsla; 5],
	/// Subtle fills for right / wrong verdicts.
	pub(crate) right_wash: Hsla,
	pub(crate) wrong_wash: Hsla,
}

pub(crate) struct SpaceColors {
	/// The space's index color (`--lh-space-N`).
	pub(crate) fill: Hsla,
	/// The space's readable second ink (`--lh-spot-N`).
	pub(crate) spot: Hsla,
}

/// Family names as the bundled files give them (reading may carry a saved user family).
pub(crate) struct Fonts {
	pub(crate) ui: &'static str,
	pub(crate) reading: SharedString,
	pub(crate) mono: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) struct TypeRole {
	pub(crate) size: Pixels,
	pub(crate) line: Pixels,
	pub(crate) weight: FontWeight,
}

#[derive(Clone, Copy)]
pub(crate) struct TypeScale {
	/// Shortcut marks, page numbers, small tags (`text-sm`, 13 px).
	pub(crate) small: TypeRole,
	/// Interface words: tabs, rows, keys, fields (`text-ui`, 15 px).
	pub(crate) ui: TypeRole,
	/// Running interface sentences (`text-ui`, 15 px, 1.6 leading).
	pub(crate) body: TypeRole,
	/// The words on a plate or word key (`.lh-btn`, 15 px at 450, drawn regular).
	pub(crate) key: TypeRole,
	/// The words on a main or danger tile (`.lh-btn-main`, 15 px at 560, drawn medium).
	pub(crate) main_key: TypeRole,
	/// What is typed in a field (`15 px`).
	pub(crate) field: TypeRole,
	/// Inner headings and item names (`.lh-inner-title` / `text-item`, 17 px).
	pub(crate) section: TypeRole,
	/// Long questions / subheadings (`text-head`, 22 px).
	pub(crate) title: TypeRole,
	/// What is asked, and a deadline card's title (`text-ask`, 34 px light).
	pub(crate) ask: TypeRole,
	/// Card & section titles (28 px light).
	pub(crate) display: TypeRole,
	/// A space page's large words (56 px light).
	pub(crate) large: TypeRole,
	/// Page title wide (64 px light).
	pub(crate) page_title: TypeRole,
	/// Page title narrow under 900 px (44 px light).
	pub(crate) page_title_narrow: TypeRole,
	/// Dates, clocks and counts (14 px Geist, tabular lining figures).
	pub(crate) count: TypeRole,
	/// The teacher's note, in the reading face's italic.
	pub(crate) note: TypeRole,
	/// Wordmark wide and narrow.
	pub(crate) mark: TypeRole,
	pub(crate) mark_narrow: TypeRole,
	/// The teacher's text in a lesson (17 px, 1.65 leading).
	pub(crate) reading: TypeRole,
	/// The question that waits in Your turn.
	pub(crate) question: TypeRole,
	/// A lesson's spoken lines: a choice, the learner's own words, the wait's sentence.
	pub(crate) talk: TypeRole,
}

pub(crate) struct Spacing {
	/// The page's empty sides (24 px narrow, 32 px wide).
	pub(crate) page_side: ByWidth<Pixels>,
	/// A key's empty sides around its words.
	pub(crate) key_side: Pixels,
	/// Where a sparse page's one group starts, as a share of the page's height.
	pub(crate) sparse_top: f32,
}

pub(crate) struct Sizes {
	/// Top bar height at wide (`>= 860`, `48..=56 px`) and narrow (`< 860`, two lines).
	pub(crate) bar_h: Pixels,
	pub(crate) bar_h_narrow: Pixels,
	/// Centered page column max width (1460 px).
	pub(crate) page_max_w: Pixels,
	/// A key's height (40 px at the usual text size, growing with a larger one), which every key
	/// outside the top bar has at least.
	pub(crate) key: Pixels,
	/// A corner card resting as its title: as tall as the foot notice pill, a key and `PILL_PAD_Y`
	/// above and below it (52 px at the usual text size), so both stand on one line side by side.
	pub(crate) title_row: Pixels,
	/// A big key's height, for a page's main action (48 px, growing by as much as its legend's line).
	pub(crate) big_key: Pixels,
	/// A row of a long list that draws only the rows in sight, so every row is this high (44 px,
	/// growing by as much as its words' line).
	pub(crate) list_row: Pixels,
	/// A chip tag height (`24 px`).
	pub(crate) chip: Pixels,
	/// A meter's height.
	pub(crate) meter: Pixels,
	/// The space page's lesson tile (80 px), and its words' room from its sides (22 px), which the
	/// panel's rows keep too.
	pub(crate) lesson_tile: Pixels,
	pub(crate) lesson_side: Pixels,
}

impl Sizes {
	/// A top-bar tile's height: three quarters of the bar (36 in the 48 bar), so 6 is left above
	/// and below at every text size.
	pub(crate) fn bar_tile_h(&self) -> Pixels {
		(self.bar_h * 0.75).round()
	}
}

pub(crate) struct Radii {
	/// A key's corners (10 px).
	pub(crate) key: Pixels,
	/// A space's color marker (3 px).
	pub(crate) square: Pixels,
	/// Fields and wells (10 px).
	pub(crate) field: Pixels,
	/// A block in the week, a chip (10 px).
	pub(crate) block: Pixels,
	/// A check mark's square (5 px).
	pub(crate) mark_key: Pixels,
	/// Sheets and the panel (22 px).
	pub(crate) raised: Pixels,
	/// A row of a list (12 px).
	pub(crate) row: Pixels,
	/// The space page's large parts: its lesson tile and the large words' key (15 px).
	pub(crate) large: Pixels,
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

/// A color written as hex, `0x0c0c0c`.
pub(crate) fn hex(value: u32) -> Hsla {
	rgb(value).into()
}
