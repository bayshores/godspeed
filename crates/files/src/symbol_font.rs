//! Characters put in with Word's Insert, Symbol, which the file names by font and number.

use std::sync::LazyLock;

use gs_base::re::Re;

static FONT: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bw:font="([^"]*)""#, ""));
static NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bw:char="([0-9a-f]+)""#, "i"));

/// The Symbol font's characters 0x20 to 0x7E.
const LOWER_HALF: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_\u{203e}αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
/// The Symbol font's characters 0xA0 to 0xFE.
const UPPER_HALF: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂\u{2022}÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{f8ff}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// The character a `w:sym` element with these attributes shows. None for a picture font's own
/// drawing, such as a Wingdings arrow, whose number says nothing without the font.
pub(crate) fn symbol_char(attributes: &str) -> Option<char> {
	let value = |attribute: &Re| attribute.captures(attributes).and_then(|m| m.get(1));
	let number = u32::from_str_radix(&value(&NUMBER)?, 16).ok()?;
	let in_font = (0xf000..=0xf0ff).contains(&number);
	if value(&FONT).is_some_and(|font| font.eq_ignore_ascii_case("Symbol")) && (in_font || number <= 0xff) {
		let place = (number & 0xff) as usize;
		return match place {
			0x20..=0x7e => LOWER_HALF.chars().nth(place - 0x20),
			0xa0..=0xfe => UPPER_HALF.chars().nth(place - 0xa0),
			_ => None,
		};
	}
	char::from_u32(number).filter(|_| !in_font)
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
		assert_eq!(symbol_char(r#" w:font="Wingdings" w:char="F0E0"/"#), None);
		assert_eq!(symbol_char(r#" w:char="2192" w:font="Segoe UI Symbol"/"#), Some('→'));
		assert_eq!(symbol_char(r#" w:font="Symbol"/"#), None);
	}
}
