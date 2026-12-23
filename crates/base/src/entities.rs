//! XML character references (`&amp;`, `&#x41;`, `&#65;`) decoded, the named ones looked up in the
//! caller's table: Word and PowerPoint keep the TypeScript's, and EPUB books and WebVTT captions
//! take HTML's.

use std::sync::LazyLock;

use gs_json::lone;

use crate::re::Re;

static ENTITY: LazyLock<Re> = LazyLock::new(|| Re::new(r"&(#x[0-9a-f]+|#\d+|\w+);", "gi"));

/// The code point a numeric reference names, or None past U+10FFFF.
fn code_point(code: &str) -> Option<u32> {
	let (digits, radix) = match code.as_bytes()[1] {
		b'x' | b'X' => (&code[2..], 16),
		_ => (&code[1..], 10),
	};
	u32::from_str_radix(digits, radix).ok().filter(|&n| n <= 0x10ffff)
}

/// Every reference decoded; one that names nothing stays as it was.
pub fn decode_entities(text: &str, named: impl Fn(&str) -> Option<&'static str>) -> String {
	ENTITY.replace_with(text, |m| {
		let whole = m.get(0).unwrap_or_default();
		let code = m.get(1).unwrap_or_default();
		if code.starts_with('#') {
			return match code_point(&code) {
				Some(n) => char::from_u32(n).map_or_else(|| lone::from_utf16(&[n as u16]), String::from),
				None => whole,
			};
		}
		named(&code).map_or(whole, str::to_owned)
	})
}

/// HTML 4's named characters. Sorted by name for the lookup; upper and lower case are different names. The fixed spaces are
/// plain spaces, and a hyphenation point and the direction marks are nothing.
static NAMES: [(&str, &str); 253] = [
	("AElig", "Æ"),
	("Aacute", "Á"),
	("Acirc", "Â"),
	("Agrave", "À"),
	("Alpha", "Α"),
	("Aring", "Å"),
	("Atilde", "Ã"),
	("Auml", "Ä"),
	("Beta", "Β"),
	("Ccedil", "Ç"),
	("Chi", "Χ"),
	("Dagger", "\u{2021}"),
	("Delta", "Δ"),
	("ETH", "Ð"),
	("Eacute", "É"),
	("Ecirc", "Ê"),
	("Egrave", "È"),
	("Epsilon", "Ε"),
	("Eta", "Η"),
	("Euml", "Ë"),
	("Gamma", "Γ"),
	("Iacute", "Í"),
	("Icirc", "Î"),
	("Igrave", "Ì"),
	("Iota", "Ι"),
	("Iuml", "Ï"),
	("Kappa", "Κ"),
	("Lambda", "Λ"),
	("Mu", "Μ"),
	("Ntilde", "Ñ"),
	("Nu", "Ν"),
	("OElig", "Œ"),
	("Oacute", "Ó"),
	("Ocirc", "Ô"),
	("Ograve", "Ò"),
	("Omega", "Ω"),
	("Omicron", "Ο"),
	("Oslash", "Ø"),
	("Otilde", "Õ"),
	("Ouml", "Ö"),
	("Phi", "Φ"),
	("Pi", "Π"),
	("Prime", "\u{2033}"),
	("Psi", "Ψ"),
	("Rho", "Ρ"),
	("Scaron", "Š"),
	("Sigma", "Σ"),
	("THORN", "Þ"),
	("Tau", "Τ"),
	("Theta", "Θ"),
	("Uacute", "Ú"),
	("Ucirc", "Û"),
	("Ugrave", "Ù"),
	("Upsilon", "Υ"),
	("Uuml", "Ü"),
	("Xi", "Ξ"),
	("Yacute", "Ý"),
	("Yuml", "Ÿ"),
	("Zeta", "Ζ"),
	("aacute", "á"),
	("acirc", "â"),
	("acute", "´"),
	("aelig", "æ"),
	("agrave", "à"),
	("alefsym", "ℵ"),
	("alpha", "α"),
	("amp", "&"),
	("and", "∧"),
	("ang", "∠"),
	("apos", "'"),
	("aring", "å"),
	("asymp", "≈"),
	("atilde", "ã"),
	("auml", "ä"),
	("bdquo", "\u{201e}"),
	("beta", "β"),
	("brvbar", "¦"),
	("bull", "\u{2022}"),
	("cap", "∩"),
	("ccedil", "ç"),
	("cedil", "¸"),
	("cent", "¢"),
	("chi", "χ"),
	("circ", "ˆ"),
	("clubs", "♣"),
	("cong", "≅"),
	("copy", "©"),
	("crarr", "↵"),
	("cup", "∪"),
	("curren", "¤"),
	("dArr", "⇓"),
	("dagger", "\u{2020}"),
	("darr", "↓"),
	("deg", "°"),
	("delta", "δ"),
	("diams", "♦"),
	("divide", "÷"),
	("eacute", "é"),
	("ecirc", "ê"),
	("egrave", "è"),
	("empty", "∅"),
	("emsp", " "),
	("ensp", " "),
	("epsilon", "ε"),
	("equiv", "≡"),
	("eta", "η"),
	("eth", "ð"),
	("euml", "ë"),
	("euro", "€"),
	("exist", "∃"),
	("fnof", "ƒ"),
	("forall", "∀"),
	("frac12", "½"),
	("frac14", "¼"),
	("frac34", "¾"),
	("frasl", "⁄"),
	("gamma", "γ"),
	("ge", "≥"),
	("gt", ">"),
	("hArr", "⇔"),
	("harr", "↔"),
	("hearts", "♥"),
	("hellip", "\u{2026}"),
	("iacute", "í"),
	("icirc", "î"),
	("iexcl", "\u{a1}"),
	("igrave", "ì"),
	("image", "ℑ"),
	("infin", "∞"),
	("int", "∫"),
	("iota", "ι"),
	("iquest", "\u{bf}"),
	("isin", "∈"),
	("iuml", "ï"),
	("kappa", "κ"),
	("lArr", "⇐"),
	("lambda", "λ"),
	("lang", "\u{27e8}"),
	("laquo", "\u{ab}"),
	("larr", "←"),
	("lceil", "\u{2308}"),
	("ldquo", "\u{201c}"),
	("le", "≤"),
	("lfloor", "\u{230a}"),
	("lowast", "∗"),
	("loz", "◊"),
	("lrm", ""),
	("lsaquo", "\u{2039}"),
	("lsquo", "\u{2018}"),
	("lt", "<"),
	("macr", "¯"),
	("mdash", "\u{2014}"),
	("micro", "µ"),
	("middot", "\u{b7}"),
	("minus", "−"),
	("mu", "μ"),
	("nabla", "∇"),
	("nbsp", " "),
	("ndash", "\u{2013}"),
	("ne", "≠"),
	("ni", "∋"),
	("not", "¬"),
	("notin", "∉"),
	("nsub", "⊄"),
	("ntilde", "ñ"),
	("nu", "ν"),
	("oacute", "ó"),
	("ocirc", "ô"),
	("oelig", "œ"),
	("ograve", "ò"),
	("oline", "\u{203e}"),
	("omega", "ω"),
	("omicron", "ο"),
	("oplus", "⊕"),
	("or", "∨"),
	("ordf", "ª"),
	("ordm", "º"),
	("oslash", "ø"),
	("otilde", "õ"),
	("otimes", "⊗"),
	("ouml", "ö"),
	("para", "\u{b6}"),
	("part", "∂"),
	("permil", "\u{2030}"),
	("perp", "⊥"),
	("phi", "φ"),
	("pi", "π"),
	("piv", "ϖ"),
	("plusmn", "±"),
	("pound", "£"),
	("prime", "\u{2032}"),
	("prod", "∏"),
	("prop", "∝"),
	("psi", "ψ"),
	("quot", "\""),
	("rArr", "⇒"),
	("radic", "√"),
	("rang", "\u{27e9}"),
	("raquo", "\u{bb}"),
	("rarr", "→"),
	("rceil", "\u{2309}"),
	("rdquo", "\u{201d}"),
	("real", "ℜ"),
	("reg", "®"),
	("rfloor", "\u{230b}"),
	("rho", "ρ"),
	("rlm", ""),
	("rsaquo", "\u{203a}"),
	("rsquo", "\u{2019}"),
	("sbquo", "\u{201a}"),
	("scaron", "š"),
	("sdot", "\u{22c5}"),
	("sect", "\u{a7}"),
	("shy", ""),
	("sigma", "σ"),
	("sigmaf", "ς"),
	("sim", "∼"),
	("spades", "♠"),
	("sub", "⊂"),
	("sube", "⊆"),
	("sum", "∑"),
	("sup", "⊃"),
	("sup1", "¹"),
	("sup2", "²"),
	("sup3", "³"),
	("supe", "⊇"),
	("szlig", "ß"),
	("tau", "τ"),
	("there4", "∴"),
	("theta", "θ"),
	("thetasym", "ϑ"),
	("thinsp", " "),
	("thorn", "þ"),
	("tilde", "˜"),
	("times", "×"),
	("trade", "™"),
	("uArr", "⇑"),
	("uacute", "ú"),
	("uarr", "↑"),
	("ucirc", "û"),
	("ugrave", "ù"),
	("uml", "¨"),
	("upsih", "ϒ"),
	("upsilon", "υ"),
	("uuml", "ü"),
	("weierp", "℘"),
	("xi", "ξ"),
	("yacute", "ý"),
	("yen", "¥"),
	("yuml", "ÿ"),
	("zeta", "ζ"),
	("zwj", "\u{200d}"),
	("zwnj", "\u{200c}"),
];

/// The text of the character with this name.
fn named_character(name: &str) -> Option<&'static str> {
	NAMES.binary_search_by_key(&name, |&(known, _)| known).ok().map(|at| NAMES[at].1)
}

/// Every reference in the text of an HTML page or a WebVTT caption decoded.
pub fn decode_html(text: &str) -> String {
	decode_entities(text, named_character)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_come_from_the_callers_table() {
		let table = |name: &str| (name == "amp").then_some("&");
		assert_eq!(decode_entities("a &amp; b &#x41;&#66; &nbsp; &#x110000;", table), "a & b AB &nbsp; &#x110000;");
		assert_eq!(decode_entities("&amp;", |_| None), "&amp;");
	}

	#[test]
	fn names_are_sorted_and_found() {
		assert!(NAMES.is_sorted_by(|a, b| a.0 < b.0));
		assert_eq!(["Alpha", "alpha", "eacute", "le", "nbsp", "shy", "zwj"].map(named_character), [Some("Α"), Some("α"), Some("é"), Some("≤"), Some(" "), Some(""), Some("\u{200d}")]);
		assert_eq!(named_character("Eacut"), None);
	}
}
