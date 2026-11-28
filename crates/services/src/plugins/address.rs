//! A plugin file's place in an address and the type it is sent as, the same for the server's
//! route and the native app's browser window.

use std::borrow::Cow;

use gs_base::posix::extname;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use super::csp::FILES_PREFIX;

/// Written as `%XX` in a file's address: all but letters, digits, `/`, `-`, `.`, `_` and `~`. A
/// browser keeps an escape as it is given, so the address it reports back is this one.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// The path of plugin `id`'s `file` in an address, escaped.
pub fn file_address(id: &str, file: &str) -> String {
	format!("{FILES_PREFIX}/{}/{}", utf8_percent_encode(id, ESCAPED), utf8_percent_encode(file, ESCAPED))
}

/// An address's path with its escapes decoded, as the server's router decodes its parts; None
/// when the decoded bytes are not UTF-8.
pub fn decoded_path(path: &str) -> Option<String> {
	percent_decode_str(path).decode_utf8().ok().map(Cow::into_owned)
}

/// The type a plugin's `file` is sent as, by its extension.
pub fn file_type(file: &str) -> &'static str {
	match extname(file).to_lowercase().as_str() {
		".html" => "text/html; charset=utf-8",
		".js" | ".mjs" => "text/javascript; charset=utf-8",
		".css" => "text/css; charset=utf-8",
		".json" | ".map" => "application/json",
		".txt" => "text/plain; charset=utf-8",
		".svg" => "image/svg+xml",
		".png" => "image/png",
		".jpg" | ".jpeg" => "image/jpeg",
		".gif" => "image/gif",
		".webp" => "image/webp",
		".ico" => "image/x-icon",
		".woff2" => "font/woff2",
		".woff" => "font/woff",
		".ttf" => "font/ttf",
		".otf" => "font/otf",
		".mp3" => "audio/mpeg",
		".wav" => "audio/wav",
		".ogg" => "audio/ogg",
		".mp4" => "video/mp4",
		".webm" => "video/webm",
		_ => "application/octet-stream",
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_file_named_with_a_space_or_a_letter_beyond_ascii_reads_back_as_its_name() {
		let address = file_address("notes", "pages/my notes Übung.html");
		assert_eq!(address, "/plugin-files/notes/pages/my%20notes%20%C3%9Cbung.html");
		assert_eq!(decoded_path(&address).as_deref(), Some("/plugin-files/notes/pages/my notes Übung.html"));
		assert_eq!(decoded_path("/a%FF"), None);
		assert_eq!(file_address("probe", "index.html"), "/plugin-files/probe/index.html");
	}

	#[test]
	fn each_file_goes_with_the_type_its_extension_names() {
		assert_eq!(file_type("app.MJS"), "text/javascript; charset=utf-8");
		assert_eq!(file_type("icon.svg"), "image/svg+xml");
		assert_eq!(file_type("data.bin"), "application/octet-stream");
		assert_eq!(file_type("README"), "application/octet-stream");
	}
}
