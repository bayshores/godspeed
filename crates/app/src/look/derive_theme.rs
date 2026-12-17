//! The look for the saved appearance: the reading face and the text size over the glass look.

use gpui_kit::{Hsla, Pixels, SharedString, px, rgb};

use super::quiet;
use super::tint;
use super::tokens::{Tokens, TypeRole, TypeScale};
use crate::view_state::{DEFAULT_TEXT_SIZE, snap_text_size};

/// Default reading family when no reading font override is saved.
pub(crate) const DEFAULT_READING_FONT: &str = "Literata";

/// Active appearance parameters that drive live `Tokens`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppearanceSpec {
	pub(crate) font_family: Option<String>,
	pub(crate) text_size: f32,
}

impl Default for AppearanceSpec {
	fn default() -> Self {
		Self { font_family: None, text_size: DEFAULT_TEXT_SIZE }
	}
}

type RgbF = [f64; 3];

#[derive(Clone, Copy)]
struct Oklch {
	l: f64,
	c: f64,
	h: f64,
}

fn rgb_to_u32(c: RgbF) -> u32 {
	let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
	(ch(c[0]) << 16) | (ch(c[1]) << 8) | ch(c[2])
}

fn rgb_to_hsla(c: RgbF) -> Hsla {
	rgb(rgb_to_u32(c)).into()
}

pub(crate) fn to_linear(c: f64) -> f64 {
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

pub(crate) fn luminance_of_linear(linear: RgbF) -> f64 {
	0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

pub(crate) fn luminance(c: RgbF) -> f64 {
	luminance_of_linear([to_linear(c[0]), to_linear(c[1]), to_linear(c[2])])
}

pub(crate) fn contrast_of_luminance(la: f64, lb: f64) -> f64 {
	let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
	(hi + 0.05) / (lo + 0.05)
}

/// WCAG contrast ratio between two RGB colors (`1.0..=21.0`).
pub(crate) fn contrast_ratio(a: RgbF, b: RgbF) -> f64 {
	contrast_of_luminance(luminance(a), luminance(b))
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

/// Lifts or darkens `color` in OKLCH until it reaches `min_contrast` against every surface in
/// `surfaces`, each judged as seen: laid over the window's opaque `page` at its lightest
/// (`Tokens::page`), with `color` itself laid over the first.
pub(crate) fn ensure_contrast(color: Hsla, surfaces: &[Hsla], min_contrast: f64, page: Hsla) -> Hsla {
	let to_rgb = |c: Hsla| {
		let rg = c.to_rgb();
		[f64::from(rg.r), f64::from(rg.g), f64::from(rg.b)]
	};
	let seen: Vec<Hsla> = surfaces.iter().map(|surface| tint::seen(*surface, page)).collect();
	let bg: Vec<RgbF> = seen.iter().copied().map(to_rgb).collect();
	let ink = tint::seen(color, seen.first().copied().unwrap_or(page));
	rgb_to_hsla(reach(to_rgb(ink), &bg, min_contrast))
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
		large: scale_role(base.large, factor),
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

/// Builds `Tokens` for `spec`: the glass look for everyone, every saved background drawn as the fog,
/// with the saved reading face and text size.
pub(crate) fn derive_quiet_tokens(spec: &AppearanceSpec) -> Tokens {
	let mut tokens = quiet::tokens();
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
	// A key, a row, a chip, a field and a picker grow with their words, so a larger text size never pushes them
	// past their edges; a smaller one keeps them at their usual height.
	let grown = |high: Pixels| px((f32::from(high) * factor.max(1.)).round());
	tokens.size.key = grown(tokens.size.key);
	tokens.size.big_key = grown(tokens.size.big_key);
	tokens.size.list_row = grown(tokens.size.list_row);
	tokens.size.chip = grown(tokens.size.chip);
	tokens.field.height = grown(tokens.field.height);
	tokens.menu.row = grown(tokens.menu.row);
	tokens.select.height = grown(tokens.select.height);
	tokens
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_glass_look_takes_the_saved_reading_face_and_text_size() {
		let glass = quiet::tokens();
		let spec = AppearanceSpec { font_family: Some("Georgia".to_owned()), text_size: 1.25 };
		let tokens = derive_quiet_tokens(&spec);
		assert_eq!((tokens.surface.page, tokens.text.one, tokens.glass.panel), (glass.surface.page, glass.text.one, glass.glass.panel));
		assert_eq!(tokens.fonts.reading.as_ref(), "Georgia");
		assert_eq!(tokens.type_.body.size, px(19.));
		assert_eq!(tokens.size.key, px(50.), "a key grows with its words");
		assert_eq!(derive_quiet_tokens(&AppearanceSpec { font_family: None, text_size: 0.75 }).size.key, glass.size.key, "a smaller text size keeps a key at least a key high");
		assert_eq!(tokens.base_type.ui.size, px(15.), "unscaled type ladder stays at 100%");
	}

	#[test]
	fn no_appearance_saved_keeps_the_glass_tokens() {
		let default_tokens = quiet::tokens();
		let derived = derive_quiet_tokens(&AppearanceSpec::default());
		assert_eq!(derived.surface.page, default_tokens.surface.page);
		assert_eq!(derived.surface.bar, default_tokens.surface.bar);
		assert_eq!(derived.text.one, default_tokens.text.one);
		assert_eq!(derived.fonts.reading, default_tokens.fonts.reading);
		assert_eq!(derived.fonts.ui, "Geist");
	}

	#[test]
	fn a_see_through_wash_is_judged_over_the_fog_so_its_words_stay_light() {
		let tokens = quiet::tokens();
		let ink = ensure_contrast(tokens.status.right, &[tokens.status.right_wash], 5.0, tokens.page());
		assert!(ink.l > 0.7, "words on a green wash over the fog must stay light, got {ink:?}");
		let rgb = |c: Hsla| {
			let c = c.to_rgb();
			[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
		};
		let under = tint::seen(tokens.status.right_wash, tokens.page());
		// Over the fog's lightest point white itself may not reach 5; the words then go as far as white.
		let best = contrast_ratio([1., 1., 1.], rgb(under)).min(5.0);
		assert!(contrast_ratio(rgb(ink), rgb(under)) >= best - 0.05);
	}
}
