//! The text of a file's bytes in the encoding its byte order mark names.

use crate::text::from_utf8_lossy;

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
	let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
	String::from_utf16_lossy(&units)
}

/// UTF-8, or UTF-16 when the bytes start with its byte order mark, as Windows saves "Unicode"
/// text. A UTF-8 byte order mark stays.
pub fn decode_text(bytes: &[u8]) -> String {
	match bytes {
		[0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
		[0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
		_ => from_utf8_lossy(bytes),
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
	fn a_zero_byte_means_binary_except_in_utf16_text() {
		assert!(!looks_binary(b"\xff\xfeo\0k\0"));
		assert!(!looks_binary(b"\xfe\xff\0o\0k"));
		assert!(!looks_binary(b"ok"));
		assert!(looks_binary(b"o\0k"));
		assert!(looks_binary(b"\xff\xfe\0\0o\0\0\0"), "UTF-32 is not read as text");
	}
}
