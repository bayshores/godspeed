//! Dynamic theme derivation for all 6 background presets (Graphite, Night, Black, Midnight, Forest,
//! Paper light), any custom `#rrggbb` color, reading font override, and text size scaling while
//! preserving WCAG contrast minimums.

use gpui_kit::{Hsla, SharedString, px, rgb};

use super::quiet;
use super::tokens::{KeyTones, Keys, Plate, SpaceColors, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale, bar_tones, hex};
use crate::view_state::{DEFAULT_TEXT_SIZE, snap_text_size};

/// Graphite: default background (stored as `None` in settings).
pub(crate) const GRAPHITE_HEX: &str = "#0c0c0c";
/// Night: warm charcoal dark preset.
pub(crate) const NIGHT_HEX: &str = "#1b1b19";
/// Paper: the one light background preset, hand-picked for warm book contrast.
pub(crate) const PAPER_HEX: &str = "#c9c7bd";

/// All six Background presets in stored order.
pub(crate) const BACKGROUND_PRESETS: [(&str, Option<&str>); 6] = [
	("Graphite", None),
	("Night", Some(NIGHT_HEX)),
	("Black", Some("#000000")),
	("Midnight", Some("#0d1320")),
	("Forest", Some("#0e1712")),
	("Paper", Some(PAPER_HEX)),
];

/// App icon choices in stored order (`None` = Graphite default), each with the picture the Mac
/// icon is made from (`scripts/make-icons.mjs`).
pub(crate) const ICON_CHOICES: [(&str, Option<&str>, &[u8]); 3] = [
	("Graphite", None, include_bytes!("../../assets/app-icons/graphite.svg")),
	("Paper", Some("paper"), include_bytes!("../../assets/app-icons/paper.svg")),
	("Classic", Some("classic"), include_bytes!("../../assets/app-icons/classic.svg")),
];

/// Default reading family when no reading font override is saved.
pub(crate) const DEFAULT_READING_FONT: &str = "Literata";

/// The eight space colors (`--lh-space-1..8`), identical on every background.
const SPACE_HEX: [&str; 8] = ["#6f8da6", "#957b94", "#6f9a7e", "#b3665c", "#c2aa5c", "#6e9c9a", "#8e9467", "#a9836a"];
/// The one ink that reads on all eight space colors (`--lh-on-space`).
const ON_SPACE: u32 = 0x0c0c0c;

/// Active appearance parameters that drive live `Tokens`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppearanceSpec {
	pub(crate) background: Option<String>,
	pub(crate) font_family: Option<String>,
	pub(crate) text_size: f32,
}

impl Default for AppearanceSpec {
	fn default() -> Self {
		Self { background: None, font_family: None, text_size: DEFAULT_TEXT_SIZE }
	}
}

impl AppearanceSpec {
	pub(crate) fn is_light(&self) -> bool {
		self.background.as_deref().is_some_and(|bg| bg.eq_ignore_ascii_case(PAPER_HEX))
	}
}

#[derive(Clone, Copy)]
enum InkLevel {
	Max,
	Text,
	Body,
	Muted,
	Faint,
	Edge,
}

impl InkLevel {
	fn spec(self) -> (f64, f64) {
		match self {
			InkLevel::Max => (7.0, 0.92),
			InkLevel::Text => (7.0, 0.82),
			InkLevel::Body => (6.0, 0.76),
			InkLevel::Muted => (4.5, 0.68),
			InkLevel::Faint => (4.5, 0.62),
			InkLevel::Edge => (3.0, 0.47),
		}
	}
}

const TINT_CHROMA: f64 = 0.03;
const WARM_C: f64 = 0.02;
const WARM_H: f64 = 85.0 * std::f64::consts::PI / 180.0;
const MAX_BACKGROUND_L: f64 = 0.30;

type RgbF = [f64; 3];

#[derive(Clone, Copy)]
struct Oklch {
	l: f64,
	c: f64,
	h: f64,
}

/// Parses `#rgb` or `#rrggbb` into normalized `[r, g, b]` in `0.0..=1.0`.
pub(crate) fn parse_hex_rgb(hex: &str) -> Option<RgbF> {
	let raw = hex.strip_prefix('#')?;
	if !raw.is_ascii() {
		return None;
	}
	let (r, g, b) = match raw.len() {
		3 => {
			let bytes: Vec<u8> = raw.chars().map(|c| c.to_digit(16).map(|d| (d as u8) * 17)).collect::<Option<_>>()?;
			(bytes[0], bytes[1], bytes[2])
		}
		6 => (u8::from_str_radix(&raw[0..2], 16).ok()?, u8::from_str_radix(&raw[2..4], 16).ok()?, u8::from_str_radix(&raw[4..6], 16).ok()?),
		_ => return None,
	};
	Some([f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0])
}

fn rgb_to_u32(c: RgbF) -> u32 {
	let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
	(ch(c[0]) << 16) | (ch(c[1]) << 8) | ch(c[2])
}

fn rgb_to_hsla(c: RgbF) -> Hsla {
	rgb(rgb_to_u32(c)).into()
}

fn rgb_to_hex(c: RgbF) -> String {
	format!("#{:06x}", rgb_to_u32(c))
}

fn shift_rgb(c: RgbF, delta: f64) -> RgbF {
	let d = delta / 255.0;
	[(c[0] + d).clamp(0.0, 1.0), (c[1] + d).clamp(0.0, 1.0), (c[2] + d).clamp(0.0, 1.0)]
}

fn to_linear(c: f64) -> f64 {
	if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_gamma(c: f64) -> f64 {
	if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055 }
}

fn to_oklch(c: RgbF) -> Oklch {
	let (r, g, b) = (to_linear(c[0]), to_linear(c[1]), to_linear(c[2]));
	let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
	let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
	let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
	let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
	let bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
	Oklch { l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, c: a.hypot(bb), h: bb.atan2(a) }
}

fn from_oklch(ok: Oklch) -> RgbF {
	let a = ok.c * ok.h.cos();
	let b = ok.c * ok.h.sin();
	let l_ = (ok.l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
	let m_ = (ok.l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
	let s_ = (ok.l - 0.0894841775 * a - 1.291485548 * b).powi(3);
	[
		to_gamma(4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_).clamp(0.0, 1.0),
		to_gamma(-1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_).clamp(0.0, 1.0),
		to_gamma(-0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_).clamp(0.0, 1.0),
	]
}

pub(crate) fn luminance(c: RgbF) -> f64 {
	0.2126 * to_linear(c[0]) + 0.7152 * to_linear(c[1]) + 0.0722 * to_linear(c[2])
}

/// WCAG contrast ratio between two RGB colors (`1.0..=21.0`).
pub(crate) fn contrast_ratio(a: RgbF, b: RgbF) -> f64 {
	let (la, lb) = (luminance(a), luminance(b));
	let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
	(hi + 0.05) / (lo + 0.05)
}

fn soft_ink(bg: Oklch, l: f64) -> RgbF {
	let hue = TINT_CHROMA.min(bg.c);
	let a = (hue * bg.h.cos() + WARM_C * WARM_H.cos()) / 2.0;
	let b = (hue * bg.h.sin() + WARM_C * WARM_H.sin()) / 2.0;
	from_oklch(Oklch { l, c: a.hypot(b), h: b.atan2(a) })
}

fn spot_ink(color: RgbF, dark: bool) -> RgbF {
	let ok = to_oklch(color);
	from_oklch(if dark { Oklch { l: 0.8, c: ok.c * 1.35, h: ok.h } } else { Oklch { l: 0.4, c: ok.c * 1.4, h: ok.h } })
}

fn tint_for(bg: RgbF) -> RgbF {
	let ok = to_oklch(bg);
	let tinted = if ok.c < 0.01 { soft_ink(ok, 0.86) } else { from_oklch(Oklch { l: 0.82, c: 0.08, h: ok.h }) };
	reach(tinted, &[bg], 7.0)
}

fn reach(color: RgbF, surfaces: &[RgbF], min_contrast: f64) -> RgbF {
	let start = to_oklch(color);
	let lighter = surfaces.first().is_none_or(|s| luminance(*s) < 0.4);
	let mut out = color;
	let mut l = start.l;
	while !surfaces.iter().all(|s| contrast_ratio(out, *s) >= min_contrast) {
		l += if lighter { 0.01 } else { -0.01 };
		if l >= 1.0 {
			return [1.0, 1.0, 1.0];
		}
		if l <= 0.0 {
			return [0.0, 0.0, 0.0];
		}
		let denom = if lighter { (1.0 - start.l).max(0.01) } else { start.l.max(0.01) };
		let scale = (if lighter { (1.0 - l) / denom } else { l / denom }).min(1.0);
		out = from_oklch(Oklch { l, c: start.c * scale, h: start.h });
	}
	out
}

fn ink_for(bg: RgbF, level: InkLevel, panels: &[RgbF]) -> RgbF {
	let (min_c, start_l) = level.spec();
	let mut surfaces = Vec::with_capacity(panels.len() + 1);
	surfaces.push(bg);
	surfaces.extend_from_slice(panels);
	reach(soft_ink(to_oklch(bg), start_l), &surfaces, min_c)
}

/// Lifts or darkens `color` in OKLCH until it reaches `min_contrast` against every surface in `surfaces`.
pub(crate) fn ensure_contrast(color: Hsla, surfaces: &[Hsla], min_contrast: f64) -> Hsla {
	let to_rgb = |c: Hsla| {
		let rg = c.to_rgb();
		[f64::from(rg.r), f64::from(rg.g), f64::from(rg.b)]
	};
	let bg: Vec<RgbF> = surfaces.iter().copied().map(to_rgb).collect();
	rgb_to_hsla(reach(to_rgb(color), &bg, min_contrast))
}

fn readable_accent(color: RgbF, surfaces: &[RgbF]) -> RgbF {
	reach(color, surfaces, 4.5)
}

/// Ensures any non-Paper picked color is dark enough for light text on all derived surfaces.
pub(crate) fn readable_background(hex: &str) -> String {
	if hex.eq_ignore_ascii_case(PAPER_HEX) {
		return PAPER_HEX.to_owned();
	}
	let Some(start_rgb) = parse_hex_rgb(hex) else {
		return GRAPHITE_HEX.to_owned();
	};
	let start = to_oklch(start_rgb);
	let mut bg = if start.l > MAX_BACKGROUND_L {
		from_oklch(Oklch { l: MAX_BACKGROUND_L, c: start.c * (MAX_BACKGROUND_L / start.l), h: start.h })
	} else {
		start_rgb
	};
	for _ in 0..64 {
		let panels = [shift_rgb(bg, 8.0), shift_rgb(bg, 22.0), shift_rgb(bg, 39.0)];
		let muted = ink_for(bg, InkLevel::Muted, &panels);
		if std::iter::once(bg).chain(panels).all(|s| contrast_ratio(muted, s) >= 4.5) {
			break;
		}
		let next = shift_rgb(bg, -4.0);
		if rgb_to_u32(next) == rgb_to_u32(bg) {
			break;
		}
		bg = next;
	}
	rgb_to_hex(bg)
}

/// Returns `(fill, surface_bar, ink)` swatch colors for one Background preset or custom hex tile.
pub(crate) fn preset_swatch(hex: &str) -> (Hsla, Hsla, Hsla) {
	if hex.eq_ignore_ascii_case(PAPER_HEX) {
		let bg = parse_hex_rgb(PAPER_HEX).unwrap_or([0.79, 0.78, 0.74]);
		let card = parse_hex_rgb("#d7d5cb").unwrap_or([0.84, 0.84, 0.80]);
		let fg = parse_hex_rgb("#24231f").unwrap_or([0.14, 0.14, 0.12]);
		return (rgb_to_hsla(bg), rgb_to_hsla(card), rgb_to_hsla(fg));
	}
	let safe = readable_background(hex);
	let bg = parse_hex_rgb(&safe).unwrap_or([0.05, 0.05, 0.05]);
	let card = shift_rgb(bg, 8.0);
	let fg = ink_for(bg, InkLevel::Text, &[card, shift_rgb(bg, 22.0), shift_rgb(bg, 39.0)]);
	(rgb_to_hsla(bg), rgb_to_hsla(card), rgb_to_hsla(fg))
}

fn scale_role(role: TypeRole, factor: f32) -> TypeRole {
	TypeRole { size: px((f32::from(role.size) * factor).round()), line: px((f32::from(role.line) * factor).round()), weight: role.weight }
}

fn scale_type(base: TypeScale, factor: f32) -> TypeScale {
	if (factor - 1.0).abs() < 0.001 {
		return base;
	}
	TypeScale {
		small: scale_role(base.small, factor),
		ui: scale_role(base.ui, factor),
		body: scale_role(base.body, factor),
		key: scale_role(base.key, factor),
		main_key: scale_role(base.main_key, factor),
		field: scale_role(base.field, factor),
		section: scale_role(base.section, factor),
		title: scale_role(base.title, factor),
		ask: scale_role(base.ask, factor),
		display: scale_role(base.display, factor),
		page_title: scale_role(base.page_title, factor),
		page_title_narrow: scale_role(base.page_title_narrow, factor),
		count: scale_role(base.count, factor),
		note: scale_role(base.note, factor),
		mark: scale_role(base.mark, factor),
		mark_narrow: scale_role(base.mark_narrow, factor),
		reading: scale_role(base.reading, factor),
		question: scale_role(base.question, factor),
		talk: scale_role(base.talk, factor),
	}
}

fn derive_spaces(surfaces: &[RgbF], dark: bool) -> [SpaceColors; 8] {
	std::array::from_fn(|i| {
		let base = parse_hex_rgb(SPACE_HEX[i]).unwrap_or([0.5, 0.5, 0.5]);
		let spot = readable_accent(spot_ink(base, dark), surfaces);
		SpaceColors { fill: rgb_to_hsla(base), spot: rgb_to_hsla(spot) }
	})
}

fn apply_palette(tokens: &mut Tokens, background: &str) {
	if background.eq_ignore_ascii_case(PAPER_HEX) {
		apply_paper_palette(tokens);
		return;
	}
	let safe = readable_background(background);
	let bg = parse_hex_rgb(&safe).unwrap_or([0.05, 0.05, 0.05]);
	let card = shift_rgb(bg, 8.0);
	let accent = shift_rgb(bg, 22.0);
	let sheet_lip = shift_rgb(bg, 46.0);
	let border = shift_rgb(bg, 47.0);
	let bar_rgb = shift_rgb(bg, -12.0);
	let panels = [card, accent, shift_rgb(bg, 39.0)];

	let fg = ink_for(bg, InkLevel::Text, &panels);
	let body = ink_for(bg, InkLevel::Body, &panels);
	let muted = ink_for(bg, InkLevel::Muted, &panels);
	let quiet = ink_for(bg, InkLevel::Faint, &[card, accent]);
	let edge = ink_for(bg, InkLevel::Edge, &[card]);
	let max = ink_for(bg, InkLevel::Max, &panels);
	let tint = tint_for(bg);
	let surfaces = [bg, card, accent];

	let bar_hsla = rgb_to_hsla(bar_rgb);
	let fg_hsla = rgb_to_hsla(fg);
	let border_hsla = rgb_to_hsla(border);
	let highlight_hsla = hex(0x5a5332);

	let status_rgb = |hex_str: &str| readable_accent(parse_hex_rgb(hex_str).unwrap_or([0.5, 0.5, 0.5]), &surfaces);
	let right = rgb_to_hsla(status_rgb("#5c9f76"));
	let wrong = rgb_to_hsla(status_rgb("#c05c51"));
	let soon = rgb_to_hsla(status_rgb("#c9a938"));

	tokens.is_light = false;
	tokens.surface = Surfaces {
		bar: bar_hsla,
		page: rgb_to_hsla(bg),
		sheet: rgb_to_hsla(card),
		sheet_lip: rgb_to_hsla(sheet_lip),
		well: rgb_to_hsla(bg),
		page_well: rgb_to_hsla(card),
		border: border_hsla,
		edge: rgb_to_hsla(edge),
		highlight: highlight_hsla,
		tint: rgb_to_hsla(tint),
		selected: rgb_to_hsla(accent),
		placeholder: rgb_to_hsla(card),
		dim: hex(0x000000).opacity(0.4),
		raised: rgb_to_hsla(card),
		track: border_hsla,
		hover: rgb_to_hsla(accent),
	};
	tokens.text = TextTiers {
		one: fg_hsla,
		body: rgb_to_hsla(body),
		two: rgb_to_hsla(muted),
		three: rgb_to_hsla(quiet),
		four: rgb_to_hsla(edge),
		max: rgb_to_hsla(max),
		on_main: fg_hsla,
		on_space: hex(ON_SPACE),
	};
	tokens.bar = bar_tones(bar_hsla, fg_hsla, border_hsla, highlight_hsla, (right, wrong, soon));
	tokens.status = Status {
		right,
		wrong,
		soon,
		ramp: [
			wrong,
			rgb_to_hsla(status_rgb("#cc8141")),
			soon,
			rgb_to_hsla(status_rgb("#8e9650")),
			right,
		],
		right_wash: rgb_to_hsla(shift_rgb(bg, 14.0)),
		wrong_wash: rgb_to_hsla(shift_rgb(bg, 16.0)),
	};
	tokens.spaces = derive_spaces(&surfaces, true);
	let plain = Plate::of(fg_hsla);
	let main_rest = rgb_to_hsla(card).blend(fg_hsla.opacity(0.22));
	tokens.keys = Keys {
		flat: KeyTones { rest: rgb_to_hsla(accent).opacity(0.), hover: rgb_to_hsla(accent), pressed: rgb_to_hsla(shift_rgb(bg, 30.0)) },
		plain,
		on_raised: plain,
		on_popup: Plate::of(tokens.bar.ink),
		main: KeyTones { rest: main_rest, hover: rgb_to_hsla(card).blend(fg_hsla.opacity(0.30)), pressed: rgb_to_hsla(card).blend(fg_hsla.opacity(0.16)) },
	};
	sync_control_looks(tokens);
}

fn apply_paper_palette(tokens: &mut Tokens) {
	let rgb_of = |s: &str| parse_hex_rgb(s).unwrap_or([0.79, 0.78, 0.74]);
	let bg = rgb_of(PAPER_HEX);
	let card = rgb_of("#d7d5cb");
	let accent = rgb_of("#cfcdc3");
	let sheet_lip = rgb_of("#b0aea5");
	let border = rgb_of("#a9a79d");
	let edge = rgb_of("#6d6b62");
	let bar_rgb = rgb_of("#24231f");
	let bar_ink_rgb = rgb_of("#d7d5cb");
	let highlight = rgb_of("#d8cb8e");
	let fg = rgb_of("#24231f");
	let body = rgb_of("#33322c");
	let muted = rgb_of("#4f4d45");
	let quiet = rgb_of("#535149");
	let max = rgb_of("#000000");
	let surfaces = [bg, card, accent];

	let bar_hsla = rgb_to_hsla(bar_rgb);
	let bar_ink_hsla = rgb_to_hsla(bar_ink_rgb);
	let fg_hsla = rgb_to_hsla(fg);

	let status_rgb = |hex_str: &str| readable_accent(rgb_of(hex_str), &surfaces);
	let right = rgb_to_hsla(status_rgb("#5c9f76"));
	let wrong = rgb_to_hsla(status_rgb("#c05c51"));
	let soon = rgb_to_hsla(status_rgb("#c9a938"));

	tokens.is_light = true;
	tokens.surface = Surfaces {
		bar: bar_hsla,
		page: rgb_to_hsla(bg),
		sheet: rgb_to_hsla(card),
		sheet_lip: rgb_to_hsla(sheet_lip),
		well: rgb_to_hsla(bg),
		page_well: rgb_to_hsla(card),
		border: rgb_to_hsla(border),
		edge: rgb_to_hsla(edge),
		highlight: rgb_to_hsla(highlight),
		tint: fg_hsla,
		selected: rgb_to_hsla(accent),
		placeholder: rgb_to_hsla(card),
		dim: hex(0x000000).opacity(0.4),
		raised: rgb_to_hsla(card),
		track: rgb_to_hsla(border),
		hover: rgb_to_hsla(accent),
	};
	tokens.text = TextTiers {
		one: fg_hsla,
		body: rgb_to_hsla(body),
		two: rgb_to_hsla(muted),
		three: rgb_to_hsla(quiet),
		four: rgb_to_hsla(edge),
		max: rgb_to_hsla(max),
		on_main: rgb_to_hsla(card),
		on_space: hex(ON_SPACE),
	};
	// On Paper, floating pop-ups use a dark bar fill with readable status inks.
	tokens.bar = bar_tones(bar_hsla, bar_ink_hsla, bar_hsla, hex(0x5a5332), (hex(0x7db290), hex(0xda958b), hex(0xc9a938)));
	tokens.status = Status {
		right,
		wrong,
		soon,
		ramp: [
			wrong,
			rgb_to_hsla(status_rgb("#cc8141")),
			soon,
			rgb_to_hsla(status_rgb("#8e9650")),
			right,
		],
		right_wash: rgb_to_hsla(rgb_of("#c4d2c0")),
		wrong_wash: rgb_to_hsla(rgb_of("#d8bfb8")),
	};
	tokens.spaces = derive_spaces(&surfaces, false);
	let plain = Plate::of(fg_hsla);
	tokens.keys = Keys {
		flat: KeyTones { rest: rgb_to_hsla(accent).opacity(0.), hover: rgb_to_hsla(accent), pressed: rgb_to_hsla(sheet_lip) },
		plain,
		on_raised: plain,
		on_popup: Plate::of(tokens.bar.ink),
		main: KeyTones { rest: fg_hsla, hover: hex(0x000000), pressed: rgb_to_hsla(muted) },
	};
	sync_control_looks(tokens);
}

fn sync_control_looks(tokens: &mut Tokens) {
	tokens.active_spot = tokens.text.one;
	tokens.ring.color = tokens.text.two;
	// Hanging top-bar menus and dialogs stay bar-dark on every theme (including Paper light:
	// `#24231f` fill / `#d7d5cb` ink); floating dark pop-ups and notices lift via
	// `Tokens::floating_popup_fill()`.
	tokens.dialog.fill = tokens.bar.fill;
	tokens.dialog.rim = tokens.bar.rim;
	tokens.menu.fill = tokens.bar.fill;
	tokens.menu.row_hover = tokens.bar.hover;
	tokens.card.fill = tokens.bar.fill;
	tokens.field.fill = tokens.surface.well;
	tokens.field.focused = tokens.surface.well;
	tokens.field.focus_border = tokens.ring.color;
	tokens.field.error = tokens.status.wrong;
	tokens.switch.off = tokens.surface.edge;
	tokens.switch.on = tokens.text.one;
	tokens.switch.knob_off = tokens.text.two;
	tokens.switch.knob_on = tokens.surface.page;
	if !tokens.is_light {
		tokens.bar.highlight = tokens.surface.highlight;
	}
	tokens.choice.fill = tokens.surface.well;
	tokens.choice.picked = if tokens.is_light {
		tokens.surface.sheet.blend(gpui_kit::white().opacity(0.38))
	} else {
		tokens.surface.hover
	};
	tokens.select.fill = tokens.surface.well;
	tokens.select.open = tokens.surface.selected;
	tokens.fold.fill = tokens.surface.hover;
	tokens.pane_edge.rest = tokens.surface.border.opacity(0.);
	tokens.pane_edge.hover = tokens.surface.border;
	tokens.drop.fill = tokens.surface.selected;
	tokens.drop.words = tokens.text.two;
	tokens.sync_floating_popup_inks();
}

/// Builds `Tokens` for `spec`, keeping the exact Graphite default when `background` is `None` or
/// `#0c0c0c`, and dynamically deriving Paper light or any dark/custom palette otherwise.
pub(crate) fn derive_quiet_tokens(spec: &AppearanceSpec) -> Tokens {
	let mut tokens = quiet::tokens();
	if let Some(bg) = spec.background.as_deref()
		&& !bg.eq_ignore_ascii_case(GRAPHITE_HEX)
	{
		apply_palette(&mut tokens, bg);
	}
	if let Some(font) = spec.font_family.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
		tokens.fonts.reading = SharedString::from(font.to_owned());
	}
	let factor = snap_text_size(spec.text_size);
	let bar_factor = factor.clamp(1.0, 1.25);
	tokens.type_ = scale_type(tokens.base_type, factor);
	tokens.bar_type = scale_type(tokens.base_type, bar_factor);
	let bar_h = gpui_kit::px((f32::from(tokens.size.bar_h) * bar_factor).round().min(56.));
	tokens.size.bar_h = bar_h;
	tokens.size.bar_h_narrow = bar_h * 2.;
	tokens
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_dark_preset_and_custom_light_color_meets_wcag_contrast() {
		for sample in ["#1b1b19", "#000000", "#0d1320", "#0e1712", "#f4f1ea", "#4a2060", "#777777"] {
			let safe = readable_background(sample);
			let bg = parse_hex_rgb(&safe).unwrap();
			let panels = [shift_rgb(bg, 8.0), shift_rgb(bg, 22.0), shift_rgb(bg, 39.0)];
			let fg = ink_for(bg, InkLevel::Text, &panels);
			let muted = ink_for(bg, InkLevel::Muted, &panels);
			assert!(contrast_ratio(fg, bg) >= 7.0, "{sample} -> {safe}: primary text contrast too low");
			for surface in std::iter::once(bg).chain(panels) {
				assert!(contrast_ratio(muted, surface) >= 4.5, "{sample} -> {safe}: muted text contrast < 4.5");
			}
		}
	}

	#[test]
	fn paper_preset_produces_light_tokens_and_text_size_scales_type() {
		let spec = AppearanceSpec { background: Some(PAPER_HEX.to_owned()), font_family: Some("Georgia".to_owned()), text_size: 1.25 };
		assert!(spec.is_light());
		let tokens = derive_quiet_tokens(&spec);
		assert_eq!(tokens.fonts.reading.as_ref(), "Georgia");
		assert_eq!(tokens.type_.body.size, px(19.));
		assert_eq!(tokens.base_type.ui.size, px(15.), "unscaled type ladder stays at 100%");
		assert_eq!(tokens.base_type.count.size, px(14.), "unscaled count stays at 100%");
		assert!(tokens.surface.page.l > 0.7, "Paper page should be light, got l={}", tokens.surface.page.l);
		assert!(tokens.text.one.l < 0.25, "Paper ink should be dark, got l={}", tokens.text.one.l);
		assert!(tokens.bar.fill.l < 0.2, "Paper top bar should stay ink dark");
		assert!(tokens.bar.ink.l > 0.7, "Paper top bar ink should stay light");
		assert_eq!(tokens.dialog.fill, tokens.bar.fill, "Paper dialogs stay bar-dark");
		assert_eq!(tokens.menu.fill, tokens.bar.fill, "Paper menus stay bar-dark");
		assert_eq!(tokens.card.fill, tokens.bar.fill, "Paper pop-up cards stay bar-dark");
		assert_eq!(tokens.floating_popup_fill(), tokens.bar.fill, "Paper floating pop-ups and notices stay bar-dark");
		let bar_bg = parse_hex_rgb("#24231f").unwrap();
		let bar_ink = parse_hex_rgb("#d7d5cb").unwrap();
		assert!(contrast_ratio(bar_ink, bar_bg) >= 7.0, "Paper bar-dark pop-up contrast must be >= 7:1");
	}

	#[test]
	fn default_graphite_keeps_exact_quiet_tokens() {
		let default_tokens = quiet::tokens();
		let derived = derive_quiet_tokens(&AppearanceSpec::default());
		assert_eq!(derived.surface.page, default_tokens.surface.page);
		assert_eq!(derived.surface.bar, default_tokens.surface.bar);
		assert_eq!(derived.text.one, default_tokens.text.one);
		assert_eq!(derived.fonts.reading, default_tokens.fonts.reading);
		assert_eq!(derived.fonts.ui, "IBM Plex Sans");
		assert_eq!(derived.fonts.pixel, "Monaspace Neon");
	}

	#[test]
	fn parse_hex_rgb_rejects_non_ascii_without_panicking() {
		assert_eq!(parse_hex_rgb("#あabc"), None);
		assert_eq!(parse_hex_rgb("#🎉12"), None);
		assert_eq!(parse_hex_rgb("#é"), None);
		assert!(parse_hex_rgb("#182230").is_some());
	}
}
