//! Dynamic Quiet theme derivation: ports `src/shared/core/ink.ts` and
//! `src/frontend/components/settings/appearance-model.ts` to derive full Quiet `Tokens` for all 6
//! background presets (Graphite, Night, Black, Midnight, Forest, Paper light), any custom `#rrggbb`
//! color, reading font override, and text size scaling while preserving WCAG contrast minimums.

use gpui_kit::{Hsla, SharedString, px, rgb};

use super::quiet;
use super::tokens::{KeyTones, Keys, Status, Surfaces, TextTiers, Tokens, TypeRole, TypeScale};
use crate::view_state::{DEFAULT_TEXT_SIZE, snap_text_size};

/// Graphite: Quiet's default background (stored as `None` in settings).
pub(crate) const GRAPHITE_HEX: &str = "#0c0c0c";
/// Paper: the one light background preset, hand-picked for warm contrast.
pub(crate) const PAPER_HEX: &str = "#c9c7bd";

/// All six Background presets in today's order.
pub(crate) const BACKGROUND_PRESETS: [(&str, Option<&str>); 6] = [
	("Graphite", None),
	("Night", Some("#1b1b19")),
	("Black", Some("#000000")),
	("Midnight", Some("#0d1320")),
	("Forest", Some("#0e1712")),
	("Paper", Some(PAPER_HEX)),
];

/// App icon choices in today's order (`None` = Graphite default).
pub(crate) const ICON_CHOICES: [(&str, Option<&str>); 3] = [
	("Graphite", None),
	("Paper", Some("paper")),
	("Classic", Some("classic")),
];

/// Default Quiet reading family when no reading font override is saved.
pub(crate) const DEFAULT_READING_FONT: &str = "Mona Sans";

/// Active appearance parameters that drive Quiet's live `Tokens`.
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
	Text,
	Muted,
	Faint,
	Edge,
}

impl InkLevel {
	fn spec(self) -> (f64, f64) {
		match self {
			InkLevel::Text => (7.0, 0.82),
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

fn luminance(c: RgbF) -> f64 {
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

fn readable_accent(color: RgbF, surfaces: &[RgbF]) -> RgbF {
	reach(color, surfaces, 4.5)
}

/// Ensures any non-Paper picked color is dark enough for Quiet's light text on all derived surfaces.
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
		let panels = [shift_rgb(bg, 14.0), shift_rgb(bg, 25.0), shift_rgb(bg, 32.0)];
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
	let raised = shift_rgb(bg, 16.0);
	let fg = ink_for(bg, InkLevel::Text, &[raised]);
	(rgb_to_hsla(bg), rgb_to_hsla(raised), rgb_to_hsla(fg))
}

fn scale_role(role: TypeRole, factor: f32) -> TypeRole {
	TypeRole { size: px((f32::from(role.size) * factor).round()), line: px((f32::from(role.line) * factor).round()), weight: role.weight }
}

fn scale_type(base: TypeScale, factor: f32) -> TypeScale {
	if (factor - 1.0).abs() < 0.001 {
		return base;
	}
	TypeScale {
		ui: scale_role(base.ui, factor),
		body: scale_role(base.body, factor),
		key: scale_role(base.key, factor),
		field: scale_role(base.field, factor),
		section: scale_role(base.section, factor),
		title: scale_role(base.title, factor),
		display: scale_role(base.display, factor),
		note: scale_role(base.note, factor),
		mark: scale_role(base.mark, factor),
		mark_narrow: scale_role(base.mark_narrow, factor),
		reading: scale_role(base.reading, factor),
		question: scale_role(base.question, factor),
		talk: scale_role(base.talk, factor),
	}
}

fn apply_palette(tokens: &mut Tokens, background: &str) {
	if background.eq_ignore_ascii_case(PAPER_HEX) {
		apply_paper_palette(tokens);
		return;
	}
	let safe = readable_background(background);
	let bg = parse_hex_rgb(&safe).unwrap_or([0.06, 0.06, 0.06]);
	let frame = shift_rgb(bg, -11.0);
	let hover = shift_rgb(bg, 7.0);
	let raised = shift_rgb(bg, 14.0);
	let raised_hover = shift_rgb(bg, 21.0);
	let overlay = shift_rgb(bg, 18.0);
	let selected = shift_rgb(bg, 25.0);
	let track = shift_rgb(bg, 32.0);
	let panels = [raised, overlay, selected];

	let text_one = ink_for(bg, InkLevel::Text, &panels);
	let text_two = ink_for(bg, InkLevel::Muted, &panels);
	let text_three = ink_for(bg, InkLevel::Faint, &[raised, selected]);
	let text_four = ink_for(bg, InkLevel::Edge, &[raised]);
	let surfaces = [bg, raised, selected];

	tokens.surface = Surfaces {
		frame: rgb_to_hsla(frame),
		page: rgb_to_hsla(bg),
		side: rgb_to_hsla(frame),
		nav_selected: rgb_to_hsla(raised),
		selected: rgb_to_hsla(selected),
		overlay: rgb_to_hsla(overlay),
		placeholder: rgb_to_hsla(raised),
		dim: rgb_to_hsla(frame).opacity(0.6),
		raised: rgb_to_hsla(raised),
		raised_hover: rgb_to_hsla(raised_hover),
		track: rgb_to_hsla(track),
		hover: rgb_to_hsla(hover),
	};
	tokens.text = TextTiers {
		one: rgb_to_hsla(text_one),
		two: rgb_to_hsla(text_two),
		three: rgb_to_hsla(text_three),
		four: rgb_to_hsla(text_four),
		on_main: rgb_to_hsla(frame),
		main_mark: rgb_to_hsla(text_four),
	};
	let status_rgb = |hex_str: &str| readable_accent(parse_hex_rgb(hex_str).unwrap_or([0.5, 0.5, 0.5]), &surfaces);
	let right = status_rgb("#76cf8a");
	let wrong = status_rgb("#ec7b74");
	let soon = status_rgb("#f2b966");
	tokens.status = Status {
		right: rgb_to_hsla(right),
		wrong: rgb_to_hsla(wrong),
		soon: rgb_to_hsla(soon),
		ramp: [
			rgb_to_hsla(wrong),
			rgb_to_hsla(status_rgb("#ee9a6c")),
			rgb_to_hsla(soon),
			rgb_to_hsla(status_rgb("#b9c97a")),
			rgb_to_hsla(right),
		],
		right_wash: rgb_to_hsla(shift_rgb(bg, 14.0)),
		wrong_wash: rgb_to_hsla(shift_rgb(bg, 16.0)),
	};
	tokens.keys = Keys {
		flat: KeyTones { rest: rgb_to_hsla(hover).opacity(0.), hover: rgb_to_hsla(hover), pressed: rgb_to_hsla(raised_hover) },
		plain: KeyTones { rest: rgb_to_hsla(raised), hover: rgb_to_hsla(raised_hover), pressed: rgb_to_hsla(selected) },
		on_raised: KeyTones { rest: rgb_to_hsla(raised_hover), hover: rgb_to_hsla(selected), pressed: rgb_to_hsla(track) },
		main: KeyTones { rest: rgb_to_hsla(text_one), hover: rgb_to_hsla([1.0, 1.0, 1.0]), pressed: rgb_to_hsla(text_two) },
	};
	sync_control_looks(tokens);
}

fn apply_paper_palette(tokens: &mut Tokens) {
	let rgb_of = |s: &str| parse_hex_rgb(s).unwrap_or([0.8, 0.8, 0.76]);
	let (frame, page, hover, raised, raised_hover, overlay, selected, track) = (
		rgb_of("#c4c2b8"),
		rgb_of("#d7d5cb"),
		rgb_of("#cfcdc3"),
		rgb_of("#e2e0d7"),
		rgb_of("#ebe9e1"),
		rgb_of("#e8e6dd"),
		rgb_of("#c4c2b8"),
		rgb_of("#b0aea5"),
	);
	let (one, two, three, four, on_main) = (rgb_of("#24231f"), rgb_of("#4f4d45"), rgb_of("#535149"), rgb_of("#6d6b62"), rgb_of("#f4f2ea"));
	let surfaces = [page, raised, selected];

	tokens.surface = Surfaces {
		frame: rgb_to_hsla(frame),
		page: rgb_to_hsla(page),
		side: rgb_to_hsla(frame),
		nav_selected: rgb_to_hsla(page),
		selected: rgb_to_hsla(selected),
		overlay: rgb_to_hsla(overlay),
		placeholder: rgb_to_hsla(hover),
		dim: rgb_to_hsla(one).opacity(0.45),
		raised: rgb_to_hsla(raised),
		raised_hover: rgb_to_hsla(raised_hover),
		track: rgb_to_hsla(track),
		hover: rgb_to_hsla(hover),
	};
	tokens.text = TextTiers {
		one: rgb_to_hsla(one),
		two: rgb_to_hsla(two),
		three: rgb_to_hsla(three),
		four: rgb_to_hsla(four),
		on_main: rgb_to_hsla(on_main),
		main_mark: rgb_to_hsla(track),
	};
	let status_rgb = |hex_str: &str| readable_accent(rgb_of(hex_str), &surfaces);
	let right = status_rgb("#2e7a4b");
	let wrong = status_rgb("#a83c32");
	let soon = status_rgb("#9a6210");
	tokens.status = Status {
		right: rgb_to_hsla(right),
		wrong: rgb_to_hsla(wrong),
		soon: rgb_to_hsla(soon),
		ramp: [
			rgb_to_hsla(wrong),
			rgb_to_hsla(status_rgb("#a85820")),
			rgb_to_hsla(soon),
			rgb_to_hsla(status_rgb("#5e6d24")),
			rgb_to_hsla(right),
		],
		right_wash: rgb_to_hsla(rgb_of("#c8d7c6")),
		wrong_wash: rgb_to_hsla(rgb_of("#dfc5be")),
	};
	tokens.keys = Keys {
		flat: KeyTones { rest: rgb_to_hsla(hover).opacity(0.), hover: rgb_to_hsla(hover), pressed: rgb_to_hsla(selected) },
		plain: KeyTones { rest: rgb_to_hsla(hover), hover: rgb_to_hsla(selected), pressed: rgb_to_hsla(track) },
		on_raised: KeyTones { rest: rgb_to_hsla(page), hover: rgb_to_hsla(hover), pressed: rgb_to_hsla(selected) },
		main: KeyTones { rest: rgb_to_hsla(one), hover: rgb_to_hsla(rgb_of("#12110f")), pressed: rgb_to_hsla(two) },
	};
	sync_control_looks(tokens);
}

fn sync_control_looks(tokens: &mut Tokens) {
	tokens.ring.color = tokens.text.two;
	tokens.dialog.fill = tokens.surface.overlay;
	tokens.menu.fill = tokens.surface.overlay;
	tokens.menu.row_hover = tokens.surface.selected;
	tokens.card.fill = tokens.surface.raised;
	tokens.notice.fill = tokens.surface.raised;
	tokens.field.fill = tokens.surface.raised;
	tokens.field.focused = tokens.surface.raised_hover;
	tokens.field.error = tokens.status.wrong;
	tokens.switch.off = tokens.surface.track;
	tokens.switch.on = tokens.keys.main.rest;
	tokens.switch.knob_off = tokens.text.two;
	tokens.switch.knob_on = tokens.text.on_main;
	tokens.choice.fill = tokens.surface.hover;
	tokens.choice.picked = tokens.surface.selected;
	tokens.select.fill = tokens.surface.raised;
	tokens.select.open = tokens.surface.raised_hover;
	tokens.fold.fill = tokens.surface.hover;
	tokens.pane_edge.rest = tokens.surface.track.opacity(0.);
	tokens.pane_edge.hover = tokens.surface.track;
	tokens.drop.fill = tokens.surface.raised_hover;
	tokens.drop.words = tokens.text.two;
}

/// Builds Quiet `Tokens` for `spec`, keeping the exact hand-tuned dark Quiet default when
/// `background` is `None` or Graphite (`#0c0c0c`), and dynamically deriving Paper light or any
/// dark/custom palette otherwise.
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
	tokens.type_ = scale_type(tokens.type_, factor);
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
			let panels = [shift_rgb(bg, 14.0), shift_rgb(bg, 25.0)];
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
		assert!(tokens.surface.page.l > 0.7, "Paper page should be light, got l={}", tokens.surface.page.l);
		assert!(tokens.text.one.l < 0.25, "Paper ink should be dark, got l={}", tokens.text.one.l);
	}

	#[test]
	fn default_graphite_keeps_exact_quiet_tokens() {
		let default_tokens = quiet::tokens();
		let derived = derive_quiet_tokens(&AppearanceSpec::default());
		assert_eq!(derived.surface.page, default_tokens.surface.page);
		assert_eq!(derived.surface.frame, default_tokens.surface.frame);
		assert_eq!(derived.text.one, default_tokens.text.one);
		assert_eq!(derived.fonts.reading, default_tokens.fonts.reading);
	}

	#[test]
	fn parse_hex_rgb_rejects_non_ascii_without_panicking() {
		assert_eq!(parse_hex_rgb("#あabc"), None);
		assert_eq!(parse_hex_rgb("#🎉12"), None);
		assert_eq!(parse_hex_rgb("#é"), None);
		assert!(parse_hex_rgb("#182230").is_some());
	}
}
