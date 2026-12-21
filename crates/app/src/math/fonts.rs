//! The KaTeX fonts, which RaTeX measures every glyph with, so that a glyph is drawn from the font it
//! was laid out by.
//!
//! gpui's Mac text system will not load a font without an "m" glyph, since it measures text with
//! one. Seven KaTeX fonts have none: AMS, Caligraphic, Script and the four Size fonts, which hold the
//! big operators and tall delimiters. Their glyphs are filled from the outlines in the font file.

use std::borrow::Cow;

use gpui_kit::{App, Font, font};
use ratex_font::FontId;

/// The KaTeX fonts gpui's text system loads.
const TEXT: [FontId; 12] = [
	FontId::FrakturRegular,
	FontId::FrakturBold,
	FontId::MainBold,
	FontId::MainBoldItalic,
	FontId::MainItalic,
	FontId::MainRegular,
	FontId::MathBoldItalic,
	FontId::MathItalic,
	FontId::SansSerifBold,
	FontId::SansSerifItalic,
	FontId::SansSerifRegular,
	FontId::TypewriterRegular,
];

/// How the glyphs of a font a layout names reach the screen.
pub(crate) enum Face {
	/// Shaped and drawn by gpui's text system.
	Text(Font),
	/// Filled from the outlines in its font file.
	Outline,
}

pub(super) fn file(id: FontId) -> Option<Cow<'static, [u8]>> {
	ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{}.ttf", id.as_str()))
}

/// Returns the raw KaTeX font files gpui's text system loads.
pub(crate) fn files() -> Result<Vec<Cow<'static, [u8]>>, String> {
	TEXT.iter().map(|id| file(*id).ok_or_else(|| format!("the KaTeX font {} is missing", id.as_str()))).collect()
}

/// Adds the KaTeX fonts gpui loads to the app's text system. Once, at start.
pub(crate) fn register(cx: &App) -> Result<(), String> {
	cx.text_system().add_fonts(files()?).map_err(|err| format!("the text system refused the KaTeX fonts: {err}"))
}

/// How to draw a glyph of the font `id`. `text` is the font of the text around the formula, which
/// draws what no KaTeX font has, such as Chinese inside `\text{}`.
pub(crate) fn face_for(id: FontId, text: &Font) -> Face {
	let (family, bold, italic) = match id {
		FontId::FrakturRegular => ("KaTeX_Fraktur", false, false),
		FontId::FrakturBold => ("KaTeX_Fraktur", true, false),
		FontId::MainBold => ("KaTeX_Main", true, false),
		FontId::MainBoldItalic => ("KaTeX_Main", true, true),
		FontId::MainItalic => ("KaTeX_Main", false, true),
		FontId::MainRegular => ("KaTeX_Main", false, false),
		FontId::MathBoldItalic => ("KaTeX_Math", true, true),
		FontId::MathItalic => ("KaTeX_Math", false, true),
		FontId::SansSerifBold => ("KaTeX_SansSerif", true, false),
		FontId::SansSerifItalic => ("KaTeX_SansSerif", false, true),
		FontId::SansSerifRegular => ("KaTeX_SansSerif", false, false),
		FontId::TypewriterRegular => ("KaTeX_Typewriter", false, false),
		FontId::AmsRegular
		| FontId::CaligraphicRegular
		| FontId::ScriptRegular
		| FontId::Size1Regular
		| FontId::Size2Regular
		| FontId::Size3Regular
		| FontId::Size4Regular => return Face::Outline,
		FontId::CjkRegular | FontId::CjkFallback | FontId::EmojiFallback => return Face::Text(text.clone()),
	};
	let face = font(family);
	Face::Text(match (bold, italic) {
		(false, false) => face,
		(true, false) => face.bold(),
		(false, true) => face.italic(),
		(true, true) => face.bold().italic(),
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_katex_font_is_in_the_font_crate() {
		let outlined = [FontId::AmsRegular, FontId::CaligraphicRegular, FontId::ScriptRegular, FontId::Size1Regular, FontId::Size2Regular, FontId::Size3Regular, FontId::Size4Regular];
		for id in TEXT.into_iter().chain(outlined) {
			assert!(file(id).is_some(), "{id:?}");
		}
		for id in outlined {
			assert!(matches!(face_for(id, &font("Text")), Face::Outline), "{id:?}");
		}
	}

	#[test]
	fn a_face_is_found_by_its_family_and_style() {
		let text = font("Text");
		let Face::Text(face) = face_for(FontId::MathBoldItalic, &text) else { panic!("Math is drawn as text") };
		assert_eq!((face.family.as_ref(), face.weight, face.style), ("KaTeX_Math", gpui_kit::FontWeight::BOLD, gpui_kit::FontStyle::Italic));
		assert!(matches!(face_for(FontId::CjkRegular, &text), Face::Text(face) if face == text));
	}
}
