//! The text of a file's or a web page's bytes, in the encoding its byte order mark, its sender or
//! the bytes themselves name.

use encoding_rs::{Encoding, WINDOWS_1252};

use crate::text::from_utf8_lossy;

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
	let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
	String::from_utf16_lossy(&units)
}

/// UTF-8, or UTF-16 when the bytes start with its byte order mark, as Windows saves "Unicode"
/// text. A UTF-8 byte order mark stays. Bytes with more broken pieces than characters of UTF-8 past
/// plain ASCII are read as Windows-1252, the usual encoding of older Western European files. That
/// is a guess, so text decoded here is never written back over its file.
pub fn decode_text(bytes: &[u8]) -> String {
	match bytes {
		[0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
		[0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
		_ if mostly_broken(bytes) => WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
		_ => from_utf8_lossy(bytes),
	}
}

/// Two letters of an older encoding can happen to make one character of UTF-8, such as an accented
/// letter before a closing quote mark, so a few of those do not make the bytes UTF-8.
fn mostly_broken(bytes: &[u8]) -> bool {
	let broken = bytes.utf8_chunks().filter(|chunk| !chunk.invalid().is_empty()).count();
	let whole = bytes.utf8_chunks().flat_map(|chunk| chunk.valid().chars()).filter(|c| !c.is_ascii()).count();
	broken > whole
}

/// Text whose sender names its encoding, as a web page does: `names` are the names it gives, the
/// first one that is known and fits is used, and with none the text is read as a file's. A byte
/// order mark wins over the names and is dropped. A name the bytes contradict does not fit, because
/// servers often send a wrong one: valid UTF-8 stays UTF-8, and UTF-16 and ISO-2022-JP text always
/// holds a zero or an escape byte.
pub fn decode_named(bytes: &[u8], names: impl IntoIterator<Item = impl AsRef<str>>) -> String {
	let known = names.into_iter().filter_map(|name| Encoding::for_label_no_replacement(name.as_ref().as_bytes()));
	let fitting = known.into_iter().find(|encoding| {
		if encoding.is_ascii_compatible() { std::str::from_utf8(bytes).is_err() } else { bytes.iter().any(|byte| matches!(byte, 0 | 0x1b)) }
	});
	match fitting {
		Some(encoding) => encoding.decode(bytes).0.into_owned(),
		None => decode_text(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)),
	}
}

/// Whether the bytes start with a UTF-16 byte order mark. Two zero bytes after the little-endian
/// one make it the mark of UTF-32, which is not read as text.
pub fn is_utf16(bytes: &[u8]) -> bool {
	bytes.starts_with(&[0xfe, 0xff]) || (bytes.starts_with(&[0xff, 0xfe]) && !bytes.starts_with(&[0xff, 0xfe, 0, 0]))
}

/// Whether a file whose first bytes are `head` is no text: it holds a zero byte, which only
/// UTF-16 text has, inside its plain letters.
pub fn looks_binary(head: &[u8]) -> bool {
	head.contains(&0) && !is_utf16(head)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_byte_order_mark_names_the_encoding() {
		let words = "Caf\u{e9} \u{1f600}";
		let le: Vec<u8> = [0xff, 0xfe].into_iter().chain(words.encode_utf16().flat_map(u16::to_le_bytes)).collect();
		let be: Vec<u8> = [0xfe, 0xff].into_iter().chain(words.encode_utf16().flat_map(u16::to_be_bytes)).collect();
		assert_eq!((decode_text(&le).as_str(), decode_text(&be).as_str(), decode_text(words.as_bytes()).as_str()), (words, words, words));
		assert_eq!(decode_text(b"\xef\xbb\xbfok"), "\u{feff}ok");
	}

	#[test]
	fn text_that_is_not_utf8_is_read_as_windows_1252() {
		assert_eq!(decode_text(b"Le caf\xe9 co\xfbte 3 \x80"), "Le caf\u{e9} co\u{fb}te 3 \u{20ac}");
		assert_eq!(decode_text(b"caf\xe9"), "caf\u{e9}", "a last letter that could start a UTF-8 character");
		assert_eq!(decode_text(b"\xab la libert\xe9\xa0\xbb est cr\xe9\xe9e, d\xe9j\xe0"), "\u{ab} la libert\u{e9}\u{a0}\u{bb} est cr\u{e9}\u{e9}e, d\u{e9}j\u{e0}");
		assert_eq!(decode_text(b"\x84Spa\xdf\x93 f\xfcr M\xe4dchen, gr\xf6\xdfer"), "\u{201e}Spa\u{df}\u{201c} f\u{fc}r M\u{e4}dchen, gr\u{f6}\u{df}er");
		assert_eq!(decode_text(b"caf\xc3\xa9 \xff"), "caf\u{e9} \u{fffd}", "one damaged byte in UTF-8 text stays one damaged byte");
	}

	#[test]
	fn the_name_a_sender_gives_is_used_when_the_bytes_fit_it() {
		assert_eq!(decode_named(b"caf\xe9", Some("ISO-8859-1")), "caf\u{e9}");
		assert_eq!(decode_named(b"\xcf\xf0\xe8\xe2\xe5\xf2", Some("windows-1251")), "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}");
		assert_eq!(decode_named(b"\xc4\xe3\xba\xc3", Some("gb2312")), "\u{4f60}\u{597d}");
		assert_eq!(decode_named(b"o\0k\0", Some("utf-16le")), "ok");
		assert_eq!(decode_named(b"\x1b$B$\"\x1b(B", Some("iso-2022-jp")), "\u{3042}");
		assert_eq!(decode_named(b"caf\xc3\xa9", Some("iso-8859-1")), "caf\u{e9}", "valid UTF-8 stays UTF-8");
		assert_eq!(decode_named(b"caf\xc3\xa9", Some("unicode")), "caf\u{e9}", "no zero byte, so no UTF-16");
		for name in [None, Some("nonsense")] {
			assert_eq!(decode_named(b"\xef\xbb\xbfcaf\xc3\xa9", name), "caf\u{e9}", "{name:?}");
			assert_eq!(decode_named(b"caf\xe9", name), "caf\u{e9}", "{name:?}: the same guess as for a file");
		}
		assert_eq!(decode_named(b"\xcf\xf0\xe8", ["nonsense", "windows-1251"]), "\u{41f}\u{440}\u{438}", "the first name that is known");
		assert_eq!(decode_named(b"\xff\xfeo\0k\0", Some("iso-8859-1")), "ok", "the byte order mark wins");
	}

	#[test]
	fn a_zero_byte_means_binary_except_in_utf16_text() {
		assert!(!looks_binary(b"\xff\xfeo\0k\0"));
		assert!(!looks_binary(b"\xfe\xff\0o\0k"));
		assert!(!looks_binary(b"ok"));
		assert!(looks_binary(b"o\0k"));
		assert!(looks_binary(b"\xff\xfe\0\0o\0\0\0"), "UTF-32 is not read as text");
	}
}
