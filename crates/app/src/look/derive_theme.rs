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

/// Words scale with the text size, except that at a larger one words bigger than reading size grow by as
/// many points as reading words do, as Apple's Dynamic Type grows its titles, so a heading never swallows
/// the page. A smaller text size shrinks every role in step.
fn scale_role(role: TypeRole, factor: f32, reading: Pixels) -> TypeRole {
	let size = f32::from(role.size);
	let growing = if factor > 1. { size.min(f32::from(reading)) } else { size };
	let scaled = size + growing * (factor - 1.);
	TypeRole { size: px(scaled.round()), line: px((f32::from(role.line) * scaled / size).round()), weight: role.weight }
}

fn scale_type(base: TypeScale, factor: f32) -> TypeScale {
	if (factor - 1.0).abs() < 0.001 {
		return base;
	}
	let reading = base.reading.size;
	TypeScale {
		small: scale_role(base.small, factor, reading),
		ui: scale_role(base.ui, factor, reading),
		body: scale_role(base.body, factor, reading),
		key: scale_role(base.key, factor, reading),
		main_key: scale_role(base.main_key, factor, reading),
		field: scale_role(base.field, factor, reading),
		section: scale_role(base.section, factor, reading),
		title: scale_role(base.title, factor, reading),
		ask: scale_role(base.ask, factor, reading),
		display: scale_role(base.display, factor, reading),
		large: scale_role(base.large, factor, reading),
		page_title: scale_role(base.page_title, factor, reading),
		page_title_narrow: scale_role(base.page_title_narrow, factor, reading),
		count: scale_role(base.count, factor, reading),
		note: scale_role(base.note, factor, reading),
		mark: scale_role(base.mark, factor, reading),
		mark_narrow: scale_role(base.mark_narrow, factor, reading),
		reading: scale_role(base.reading, factor, reading),
		question: scale_role(base.question, factor, reading),
		talk: scale_role(base.talk, factor, reading),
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
	// A key, a row, a chip, a field and a picker grow by as much as their words' line does, so the room
	// around the words stays as it is at the usual size; a smaller text size keeps them as they are.
	let (base, scaled) = (tokens.base_type, tokens.type_);
	let grown = |high: Pixels, words: fn(&TypeScale) -> TypeRole| high + (words(&scaled).line - words(&base).line).max(px(0.));
	tokens.size.key = grown(tokens.size.key, |t| t.key);
	tokens.size.title_row = grown(tokens.size.title_row, |t| t.key);
	tokens.size.big_key = grown(tokens.size.big_key, |t| t.section);
	tokens.size.list_row = grown(tokens.size.list_row, |t| t.ui);
	tokens.size.chip = grown(tokens.size.chip, |t| t.small);
	tokens.field.height = grown(tokens.field.height, |t| t.body);
	tokens.menu.row = grown(tokens.menu.row, |t| t.ui);
	tokens.menu.short_row = grown(tokens.menu.short_row, |t| t.ui);
	tokens.select.height = grown(tokens.select.height, |t| t.ui);
	// A width that holds words grows by as much as its words do.
	let widen = |width: Pixels| px(tokens.widen(f32::from(width)));
	(tokens.card.width, tokens.menu.width, tokens.size.page_max_w) = (widen(tokens.card.width), widen(tokens.menu.width), widen(tokens.size.page_max_w));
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
		assert_eq!(tokens.size.key, px(45.), "a key grows by as much as its words' line: 21 to 26");
		assert_eq!(derive_quiet_tokens(&AppearanceSpec { font_family: None, text_size: 0.75 }).size.key, glass.size.key, "a smaller text size keeps a key at least a key high");
		assert_eq!(tokens.base_type.ui.size, px(15.), "unscaled type ladder stays at 100%");
	}

	/// Words up to reading size double at twice the size; a heading grows by as many points as
	/// reading words, so it never fills the page.
	#[test]
	fn a_heading_grows_by_as_many_points_as_reading_words() {
		let (usual, twice) = (quiet::tokens(), derive_quiet_tokens(&AppearanceSpec { font_family: None, text_size: 2.0 }));
		assert_eq!(twice.type_.reading.size, usual.base_type.reading.size * 2.);
		assert_eq!(twice.type_.ui.size, usual.base_type.ui.size * 2.);
		assert_eq!(twice.type_.large.size, usual.base_type.large.size + usual.base_type.reading.size);
		assert_eq!(twice.text_grow(), 2.);
		let wide = |tokens: &Tokens| (tokens.card.width, tokens.menu.width, tokens.size.page_max_w);
		let (card, menu, page) = wide(&usual);
		assert_eq!(wide(&twice), (card * 2., menu * 2., page * 2.), "a card, a menu and a page hold words, so they widen with them");
		let smaller = derive_quiet_tokens(&AppearanceSpec { font_family: None, text_size: 0.75 });
		assert_eq!(smaller.type_.large.size, (usual.base_type.large.size * 0.75).round(), "a smaller text size shrinks a heading in step");
	}

	/// Each box grows by as much as the line of the words it holds, so their room stays as it was.
	#[test]
	fn a_larger_text_size_grows_each_box_by_its_words_line() {
		let (usual, larger) = (quiet::tokens(), derive_quiet_tokens(&AppearanceSpec { font_family: None, text_size: 1.25 }));
		let more = |words: fn(&TypeScale) -> TypeRole| words(&larger.type_).line - words(&usual.base_type).line;
		let grew = [
			("a key", larger.size.key - usual.size.key, more(|t| t.key)),
			("a big key", larger.size.big_key - usual.size.big_key, more(|t| t.section)),
			("a long list's row", larger.size.list_row - usual.size.list_row, more(|t| t.ui)),
			("a chip", larger.size.chip - usual.size.chip, more(|t| t.small)),
			("a field", larger.field.height - usual.field.height, more(|t| t.body)),
			("a menu's row", larger.menu.row - usual.menu.row, more(|t| t.ui)),
			("a picker", larger.select.height - usual.select.height, more(|t| t.ui)),
		];
		for (what, grown, words) in grew {
			assert_eq!(grown, words, "{what} grew by {grown:?}, its words' line by {words:?}");
		}
		for tokens in [&usual, &larger] {
			let pill = tokens.size.key + px(2. * crate::kit::notice::PILL_PAD_Y);
			assert_eq!(tokens.size.title_row, pill, "a corner card's title row stays as tall as the notice pill");
		}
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
