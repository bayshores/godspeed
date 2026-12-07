//! What the look is made of that is plain data: colors, faces, sizes and corners. `quiet::tokens`
//! fills one `Tokens` for the default Graphite theme, and `derive_theme` adapts it to Paper light
//! or any custom background color.

use gpui_kit::{FontWeight, Hsla, Pixels, SharedString, rgb};

use super::compose::Width;
use super::controls::{CardLook, ChoiceLook, DropLook, FieldLook, FoldLook, MenuLook, NoticeLook, PaneEdgeLook, SelectLook, SwitchLook};

/// Viewport width below which crowded pages wrap the top bar onto two lines (pages with compact
/// actions stay on one `48..=56 px` line across all window widths).
pub(crate) const BAR_TWO_LINE_AT: f32 = 860.;

/// Width of the top bar's inline `⋮` actions trigger inside a lit tab (`space-more`, `lesson_more`).
pub(crate) const BAR_MORE_W: f32 = 28.;

pub(crate) struct Tokens {
	pub(crate) is_light: bool,
	pub(crate) surface: Surfaces,
	pub(crate) text: TextTiers,
	pub(crate) bar: BarTones,
	pub(super) floating_popup_muted: Hsla,
	pub(super) floating_popup_wrong: Hsla,
	pub(crate) status: Status,
	/// The eight space colors (and their readable second-ink spot colors), in stored order
	/// (Blue, Plum, Green, Red, Yellow, Teal, Olive, Clay).
	pub(crate) spaces: [SpaceColors; 8],
	/// The active page's second ink (`--lh-spot`): the current space's spot ink, or `text.one` outside a space.
	pub(crate) active_spot: Hsla,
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
	pub(crate) keys: Keys,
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
	/// The active space's readable second ink (`--lh-spot`), or main text ink outside a space.
	pub(crate) fn spot(&self, space_color: Option<usize>) -> Hsla {
		space_color.map_or(self.text.one, |i| self.spaces[i % self.spaces.len()].spot)
	}

	/// Sheet bottom lip color: 70% space color blended in Oklab with 30% page background on dark
	/// themes, or the plain sheet lip on Paper and outside a space.
	pub(crate) fn sheet_lip_for(&self, space_color: Option<usize>) -> Hsla {
		match space_color {
			Some(i) if !self.is_light => mix_oklab(self.spaces[i % self.spaces.len()].fill, self.surface.page, 0.70),
			_ => self.surface.sheet_lip,
		}
	}

	/// Distinct tonal fill for a user message bubble inside a sheet (`surface.selected` on dark
	/// themes, `surface.well` on Paper light) so bubbles read unmistakably against `surface.sheet`
	/// without any 1 px hairline outline.
	pub(crate) fn user_bubble_fill(&self) -> Hsla {
		if self.is_light { self.surface.well } else { self.surface.selected }
	}

	/// Distinct elevated card surface nested inside a `surface.sheet` reading column (active check
	/// cards and checkpoint cards), lifting cleanly off `#141414` on dark themes and `#d7d5cb` on
	/// Paper light while keeping `surface.well` textareas recessed and `keys.on_raised` plates crisp.
	pub(crate) fn in_sheet_card_fill(&self) -> Hsla {
		if self.is_light { hex(0xe1dfd6) } else { mix_oklab(self.surface.selected, self.surface.sheet, 0.65) }
	}

	/// Text ink paired with solid status/danger fills (`status.right`, `status.soon`, `status.wrong`):
	/// light `on_main` on Paper's darkened status tones, dark `on_space` on dark themes' bright ones.
	pub(crate) fn on_status(&self) -> Hsla {
		if self.is_light { self.text.on_main } else { self.text.on_space }
	}

	/// Text ink paired with `surface.highlight` active rows (`text.one` on Paper light, `text.max`
	/// on dark themes).
	pub(crate) fn on_highlight(&self) -> Hsla {
		if self.is_light { self.text.one } else { self.text.max }
	}

	/// Elevated tonal fill for floating pop-ups (`CSE 29`, model picker, `Ideas`) so they lift
	/// cleanly above `#141414` dark sheets while staying bar-dark on Paper light.
	pub(crate) fn floating_popup_fill(&self) -> Hsla {
		if self.is_light { self.bar.fill } else { self.surface.hover }
	}

	/// Row hover/selected highlight inside a floating pop-up menu.
	pub(crate) fn floating_popup_hover(&self) -> Hsla {
		if self.is_light { self.menu.row_hover } else { self.surface.hover.blend(self.bar.ink.opacity(0.08)) }
	}

	/// Row pressed highlight inside a floating pop-up menu.
	pub(crate) fn floating_popup_pressed(&self) -> Hsla {
		if self.is_light {
			self.menu.row_hover.blend(self.bar.ink.opacity(0.08))
		} else {
			self.surface.hover.blend(self.bar.ink.opacity(0.13))
		}
	}

	/// Precomputes contrast-checked muted and wrong inks for floating pop-ups once on theme build.
	pub(super) fn sync_floating_popup_inks(&mut self) {
		let surfaces = [self.floating_popup_fill(), self.floating_popup_hover(), self.floating_popup_pressed()];
		self.floating_popup_muted = super::derive_theme::ensure_contrast(self.bar.muted, &surfaces, 4.6);
		self.floating_popup_wrong = super::derive_theme::ensure_contrast(self.bar.wrong, &surfaces, 4.6);
	}

	/// Precomputed secondary ink inside a floating pop-up (>= 4.6:1 over rest, hover, and pressed).
	pub(crate) fn floating_popup_muted(&self) -> Hsla {
		self.floating_popup_muted
	}

	/// Precomputed danger/error ink inside a floating pop-up (>= 4.6:1 over rest, hover, and pressed).
	pub(crate) fn floating_popup_wrong(&self) -> Hsla {
		self.floating_popup_wrong
	}
}

/// Mixes `a` and `b` in Oklab space (`share_a` in `0.0..=1.0`, matching CSS `color-mix(in oklab, ...)`).
pub(crate) fn mix_oklab(a: Hsla, b: Hsla, share_a: f32) -> Hsla {
	let to_lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
	let to_gam = |c: f64| if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055 };
	let to_lab = |c: Hsla| {
		let rg = c.to_rgb();
		let (r, g, b) = (to_lin(f64::from(rg.r)), to_lin(f64::from(rg.g)), to_lin(f64::from(rg.b)));
		let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
		let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
		let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
		(
			0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
			1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
			0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
		)
	};
	let (la, aa, ba) = to_lab(a);
	let (lb, ab, bb) = to_lab(b);
	let t = f64::from(share_a.clamp(0., 1.));
	let (l, ca, cb) = (la * t + lb * (1. - t), aa * t + ab * (1. - t), ba * t + bb * (1. - t));
	let l_ = (l + 0.3963377774 * ca + 0.2158037573 * cb).powi(3);
	let m_ = (l - 0.1055613458 * ca - 0.0638541728 * cb).powi(3);
	let s_ = (l - 0.0894841775 * ca - 1.291485548 * cb).powi(3);
	let ch = |v: f64| (to_gam(v).clamp(0.0, 1.0) * 255.0).round() as u32;
	let r = ch(4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_);
	let g = ch(-1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_);
	let b = ch(-0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_);
	rgb((r << 16) | (g << 8) | b).into()
}

/// Colors for surfaces made of the dark top bar (top bar, teacher strip, pop-ups,
/// follow slip), readable on both dark Graphite and light Paper.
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
	pub(crate) wrong: Hsla,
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
	pub(crate) rim: Hsla,
	/// Its width, where the window leaves room for it (`560` normal, `780` wide).
	pub(crate) width: Pixels,
	/// Its empty sides, and the least room kept between it and the window's edges.
	pub(crate) padding: Pixels,
	pub(crate) margin: Pixels,
}

pub(crate) struct Surfaces {
	/// The top bar and right strip fill (`--lh-bar`).
	pub(crate) bar: Hsla,
	/// Where the page sits (`--background`).
	pub(crate) page: Hsla,
	/// A sheet or card fill (`--lh-sheet` / `--card`).
	pub(crate) sheet: Hsla,
	/// The bottom lip under a sheet (`--lh-sheet-lip`).
	pub(crate) sheet_lip: Hsla,
	/// A field or segmented well nested inside a sheet (`page`, stepping down from `sheet`).
	pub(crate) well: Hsla,
	/// A field or segmented well directly on the bare page (`sheet`, stepping up from `page`).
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
	/// Behind dialogs.
	pub(crate) dim: Hsla,
	/// Raised sheet surface (`sheet`).
	pub(crate) raised: Hsla,
	/// Empty meter track (`border`).
	pub(crate) track: Hsla,
	/// Subtle hover tone (`selected`).
	pub(crate) hover: Hsla,
}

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
	/// Tabular lining face for dates, clocks and counts (`Monaspace Neon`).
	pub(crate) pixel: &'static str,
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
	/// Page title wide (64 px light).
	pub(crate) page_title: TypeRole,
	/// Page title narrow under 900 px (44 px light).
	pub(crate) page_title_narrow: TypeRole,
	/// Dates, clocks and counts (14 px Monaspace Neon, tabular lining figures).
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
	/// Right-edge teacher strip width (28 px).
	pub(crate) strip_w: Pixels,
	/// Centered page column max width (1460 px).
	pub(crate) page_max_w: Pixels,
	/// Activity docked beside the page.
	pub(crate) activity: Pixels,
	/// Standard key height (40 px).
	pub(crate) key: Pixels,
	/// Small key height (30 px).
	pub(crate) small_key: Pixels,
	/// A compact action/icon key in a row or bar.
	pub(crate) bar_key: Pixels,
	/// A chip tag height (`24 px`).
	pub(crate) chip: Pixels,
	/// A meter's height.
	pub(crate) meter: Pixels,
}

impl Sizes {
	/// Full height of flat top-bar words and navigation tabs inside one bar row (`bar_h`).
	/// Full-height `0 px`-corner bar keys draw an inset `2 px` keyboard focus ring so hover and
	/// open-menu fills bleed flush top-to-bottom with no top/bottom sliver.
	pub(crate) fn bar_word_h(&self) -> Pixels {
		self.bar_h
	}
}

pub(crate) struct Radii {
	/// Standard control corners (6 px).
	pub(crate) key: Pixels,
	/// A space's color marker (3 px).
	pub(crate) square: Pixels,
	/// Menus and popovers (8 px).
	pub(crate) menu: Pixels,
	/// Fields and wells (6 px).
	pub(crate) field: Pixels,
	/// A block in the week, a chip (6 px).
	pub(crate) block: Pixels,
	/// Check/mark square (4 px).
	pub(crate) mark_key: Pixels,
	/// Sheets and cards (8 px).
	pub(crate) raised: Pixels,
	/// A row of a list (6 px).
	pub(crate) row: Pixels,
}

/// A key's fill at rest, under the pointer and held down.
#[derive(Clone, Copy)]
pub(crate) struct KeyTones {
	pub(crate) rest: Hsla,
	pub(crate) hover: Hsla,
	pub(crate) pressed: Hsla,
}

/// A tonal secondary key's fills at rest, under the pointer and held.
#[derive(Clone, Copy)]
pub(crate) struct Plate {
	pub(crate) face: KeyTones,
}

impl Plate {
	/// The tonal secondary key drawn in `ink`: a subtle elevated fill at 12 %, rising to 20 %
	/// under the pointer and 25 % when held.
	pub(crate) fn of(ink: Hsla) -> Plate {
		Plate { face: KeyTones { rest: ink.opacity(0.12), hover: ink.opacity(0.20), pressed: ink.opacity(0.25) } }
	}
}

pub(crate) struct Keys {
	/// Rows, tabs and icon keys: no fill at rest.
	pub(crate) flat: KeyTones,
	/// The ordinary key with words.
	pub(crate) plain: Plate,
	/// An ordinary key on a sheet.
	pub(crate) on_raised: Plate,
	/// An ordinary key in a dialog or pop-up, in the bar's ink.
	pub(crate) on_popup: Plate,
	/// The view's one main key (solid warm ink `#c7c4bd` / `#0c0c0c`).
	pub(crate) main: KeyTones,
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

/// No fill, in the tone a fill fades in from, so a fade does not pass through black.
pub(crate) fn clear(tone: u32) -> Hsla {
	hex(tone).opacity(0.)
}

/// The eight space colors paired with their readable spot inks.
pub(crate) fn space_palette(pairs: [(u32, u32); 8]) -> [SpaceColors; 8] {
	pairs.map(|(fill, spot)| SpaceColors { fill: hex(fill), spot: hex(spot) })
}

/// Standard bar and pop-up tones derived from `bar` fill and `ink`.
pub(crate) fn bar_tones(bar: Hsla, ink: Hsla, rim: Hsla, highlight: Hsla, (right, wrong, soon): (Hsla, Hsla, Hsla)) -> BarTones {
	BarTones {
		fill: bar,
		ink,
		muted: bar.blend(ink.opacity(0.76)),
		hover: bar.blend(ink.opacity(0.14)),
		active: bar.blend(ink.opacity(0.20)),
		card: bar.blend(ink.opacity(0.08)),
		border: bar.blend(ink.opacity(0.22)),
		edge: bar.blend(ink.opacity(0.50)),
		rim,
		highlight,
		right,
		wrong,
		soon,
	}
}
