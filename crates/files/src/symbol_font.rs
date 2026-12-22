//! Signs written with a font that draws them in the place of other characters: Symbol, and the
//! arrows of Wingdings, which Word and PowerPoint put in by themselves for a typed "-->".

use std::ops::RangeInclusive;
use std::sync::LazyLock;

use gs_base::re::Re;

static FONT: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bw:font="([^"]*)""#, ""));
static NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bw:char="([0-9a-f]+)""#, "i"));

/// The Symbol font's characters 0x20 to 0x7E.
const LOWER_HALF: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_\u{203e}αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
/// The Symbol font's characters 0xA0 to 0xFE.
const UPPER_HALF: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂\u{2022}÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{f8ff}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// The private characters by which a file means a font's own signs.
const IN_FONT: RangeInclusive<u32> = 0xf000..=0xf0ff;

/// A font that draws signs in the place of letters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SignFont {
	Symbol,
	Wingdings,
}

impl SignFont {
	fn named(font: &str) -> Option<SignFont> {
		[("Symbol", SignFont::Symbol), ("Wingdings", SignFont::Wingdings)].into_iter().find(|(name, _)| font.eq_ignore_ascii_case(name)).map(|(_, font)| font)
	}

	/// The character it draws in the place of `code`. None where it draws nothing, or a picture.
	fn sign(self, code: u32) -> Option<char> {
		let place = (code & 0xff) as usize;
		match (self, place) {
			(SignFont::Symbol, 0x20..=0x7e) => LOWER_HALF.chars().nth(place - 0x20),
			(SignFont::Symbol, 0xa0..=0xfe) => UPPER_HALF.chars().nth(place - 0xa0),
			(SignFont::Wingdings, 0xdf) => Some('←'),
			(SignFont::Wingdings, 0xe0 | 0xe8) => Some('→'),
			(SignFont::Wingdings, 0xf0) => Some('⇒'),
			(SignFont::Wingdings, 0xf3) => Some('⇔'),
			_ => None,
		}
	}
}

/// The character a `w:sym` element with these attributes shows. None for a picture font's own
/// drawing, whose number says nothing without the font.
pub(crate) fn symbol_char(attributes: &str) -> Option<char> {
	let value = |attribute: &Re| attribute.captures(attributes).and_then(|m| m.get(1));
	let number = u32::from_str_radix(&value(&NUMBER)?, 16).ok()?;
	let in_font = IN_FONT.contains(&number);
	match value(&FONT).as_deref().and_then(SignFont::named) {
		Some(font) if in_font || number <= 0xff => font.sign(number),
		_ => char::from_u32(number).filter(|_| !in_font),
	}
}

/// The fonts of one run that draw signs, each with the first plain character it draws one for.
#[derive(Default)]
pub(crate) struct RunFonts(Vec<(u32, SignFont)>);

impl RunFonts {
	/// The run names a font in this element.
	pub(crate) fn name(&mut self, element: &str, font: &str) {
		let first_plain = match element {
			"a:latin" => 0x20,
			// PowerPoint keeps the symbol font on the words typed after a symbol, and draws them
			// in the font of the letters.
			"a:sym" => 0xa0,
			// Word draws plain characters as they are.
			_ => 0x100,
		};
		if let Some(font) = SignFont::named(font) {
			self.0.push((first_plain, font));
		}
	}

	/// The run's text with the signs these fonts draw.
	pub(crate) fn shown(&self, text: &str) -> String {
		if self.0.is_empty() {
			return text.to_owned();
		}
		let chars: Vec<char> = text.chars().collect();
		let is_letter = |at: usize| chars.get(at).is_some_and(|c| c.is_alphabetic());
		// With no sign font for the plain letters, the words of the run are drawn as they are.
		let has_words = !self.0.iter().any(|&(first, _)| first == 0x20);
		let shown = chars.iter().enumerate().filter_map(|(at, &c)| {
			let code = u32::from(c);
			// PowerPoint names the symbol font last, and it decides before the font of the letters.
			let font_of = |plain: bool| self.0.iter().rev().find(|(first, _)| !plain || code >= *first).map(|&(_, font)| font);
			if IN_FONT.contains(&code) {
				return font_of(false).and_then(|font| font.sign(code));
			}
			// A fixed space is a space in any font.
			if code > 0xff || c == '\u{a0}' {
				return Some(c);
			}
			// "é" inside a word is that letter, and no sign.
			let in_word = has_words && at > 0 && (at - 1..=at + 1).all(is_letter);
			let sign = font_of(true).filter(|_| !in_word).and_then(|font| font.sign(code));
			Some(sign.unwrap_or(c))
		});
		shown.collect()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_symbol_font_is_read_as_the_characters_it_draws() {
		assert_eq!((LOWER_HALF.chars().count(), UPPER_HALF.chars().count()), (95, 95));
		let symbol = |number: &str| symbol_char(&format!(r#" w:font="Symbol" w:char="{number}"/"#));
		let read: Vec<char> = ["F061", "F044", "F070", "F077", "F07E", "F0A3", "F0B3", "F0B9", "F0CE", "F0DE", "F0E5", "F0F2", "00D6"].into_iter().filter_map(symbol).collect();
		assert_eq!(read, ['α', 'Δ', 'π', 'ω', '∼', '≤', '≥', '≠', '∈', '⇒', '∑', '∫', '√']);
		assert_eq!((symbol("F080"), symbol("2264")), (None, Some('≤')));
	}

	#[test]
	fn another_fonts_own_drawings_are_left_out() {
		assert_eq!(symbol_char(r#" w:font="Wingdings" w:char="F0FC"/"#), None);
		assert_eq!(symbol_char(r#" w:font="Wingdings" w:char="F0E0"/"#), Some('→'));
		assert_eq!(symbol_char(r#" w:char="2192" w:font="Segoe UI Symbol"/"#), Some('→'));
		assert_eq!(symbol_char(r#" w:font="Symbol"/"#), None);
	}

	/// This text in a run that names these fonts.
	fn run(fonts: &[(&str, &str)], text: &str) -> String {
		let mut named = RunFonts::default();
		for (element, font) in fonts {
			named.name(element, font);
		}
		named.shown(text)
	}

	#[test]
	fn a_slides_symbol_font_leaves_the_words_typed_after_a_symbol() {
		let symbol = [("a:latin", "Arial"), ("a:sym", "Symbol")];
		assert_eq!(run(&symbol, "³ 5 and \u{f061}\u{a0}cells"), "≥ 5 and α\u{a0}cells");
		assert_eq!(run(&symbol, "³ hélice, Größe, 5³m"), "≥ hélice, Größe, 5≥m");
		assert_eq!(run(&[("a:latin", "Symbol"), ("a:sym", "Symbol")], "a £ bÎA"), "α ≤ β∈Α");
		assert_eq!(run(&[("a:latin", "Symbol"), ("a:sym", "Wingdings")], "a à"), "α →");
		assert_eq!(run(&[("a:latin", "Arial")], "voilà ³ \u{f061}"), "voilà ³ \u{f061}");
	}

	#[test]
	fn wingdings_draws_arrows_and_no_letters() {
		let wingdings = [("a:sym", "Wingdings")];
		assert_eq!(run(&wingdings, "à the càdre ü"), "→ the càdre ü");
		assert_eq!(run(&wingdings, "ß è ð ó \u{f0fc}\u{f0e0}"), "← → ⇒ ⇔ →");
	}

	#[test]
	fn a_word_run_draws_signs_only_for_the_fonts_own_characters() {
		assert_eq!(run(&[("w:rFonts", "Symbol")], "a³ \u{f061}\u{f0b3}"), "a³ α≥");
	}
}
