//! EPUB books to text. An EPUB is a zip: `META-INF/container.xml` names the package file, whose
//! spine lists its sections (XHTML files) in reading order. Each section with text is headed
//! "--- Section N ---" like PDF pages. Headings, paragraphs, list items and table rows are lines, in
//! the book's order, with powers and formulas marked; scripts, styles, pictures, navigation and
//! reading aids over characters are left out.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use gs_base::encoding::decode_text;
use gs_base::entities::decode_html;
use gs_base::html_attr::attr;
use gs_base::posix;
use gs_base::re::Re;
use gs_base::text::from_utf8_lossy;

use crate::epub_lines::Lines;
use crate::ioerr::read_file;
use crate::zipfile::Zip;

const NOT_EPUB: &str = "This file can't be opened as an EPUB book. Save it again as .epub or PDF.";
const COPY_PROTECTED: &str = "This book is copy-protected (DRM), so its text can't be read. Add a copy without DRM, or a PDF.";
const NO_TEXT: &str = "This book has no text to read, only pictures. Add a PDF or a text copy.";
/// The most the sections of one book may unpack to all together: the zip reader caps each part,
/// but a spine can list the same big part again and again.
const MAX_BOOK_BYTES: usize = 128 * 1024 * 1024;
/// Font obfuscation (IDPF's and Adobe's) scrambles only the fonts; the text stays readable.
const FONT_OBFUSCATION: [&str; 2] = ["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"];
/// Elements that hold no reading text. `rt`, `rp` and `rtc` hold how the characters of a `ruby`
/// element are said, which would stand inside the word.
const SKIPPED: [&str; 11] = ["head", "script", "style", "nav", "template", "svg", "annotation", "annotation-xml", "rt", "rp", "rtc"];
/// Elements that start and end a line.
const BLOCKS: [&str; 30] = [
	"p", "h1", "h2", "h3", "h4", "h5", "h6", "div", "li", "dt", "dd", "blockquote", "tr", "td", "th", "table", "caption", "section", "article", "aside", "header", "footer", "figure",
	"figcaption", "ul", "ol", "dl", "hr", "br", "body",
];

static ROOTFILE: LazyLock<Re> = LazyLock::new(|| Re::new(r"<(?:\w+:)?rootfile\b[^>]*>", ""));
static ITEM: LazyLock<Re> = LazyLock::new(|| Re::new(r"<(?:\w+:)?item\b[^>]*>", "g"));
static ITEMREF: LazyLock<Re> = LazyLock::new(|| Re::new(r"<(?:\w+:)?itemref\b[^>]*>", "g"));
static ENCRYPTION_METHOD: LazyLock<Re> = LazyLock::new(|| Re::new(r"<(?:\w+:)?EncryptionMethod\b[^>]*>", "g"));

/// A part's text without a byte order mark.
fn read_text(zip: &Zip, name: &str) -> Result<Option<String>, String> {
	Ok(zip.read(name)?.map(|bytes| decode_text(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))))
}

/// `%XX` escapes decoded (hrefs in the package are URLs).
fn percent_decoded(href: &str) -> String {
	let bytes = href.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut i = 0;
	while i < bytes.len() {
		let hex = href.get(i + 1..i + 3).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()));
		match hex {
			Some(hex) if bytes[i] == b'%' => {
				out.push(u8::from_str_radix(hex, 16).unwrap_or_default());
				i += 3;
			}
			_ => {
				out.push(bytes[i]);
				i += 1;
			}
		}
	}
	from_utf8_lossy(&out)
}

/// An href from the package as a name inside the archive, without its #fragment; None when it
/// climbs out of the archive.
fn in_archive(folder: &str, href: &str) -> Option<String> {
	let href = href.split('#').next().unwrap_or_default();
	let name = posix::normalize(&posix::join(&[folder, &percent_decoded(href)]));
	(name != ".." && !name.starts_with("../")).then_some(name)
}

/// True when `META-INF/encryption.xml` locks more than fonts.
fn is_copy_protected(zip: &Zip) -> Result<bool, String> {
	let Some(xml) = read_text(zip, "META-INF/encryption.xml")? else { return Ok(false) };
	Ok(ENCRYPTION_METHOD.captures_iter(&xml).iter().any(|m| attr(&m.as_string(), "Algorithm").is_none_or(|algorithm| !FONT_OBFUSCATION.contains(&algorithm.as_str()))))
}

/// The section parts in spine order, as names inside the archive.
fn spine_parts(zip: &Zip) -> Result<Vec<String>, String> {
	let container = read_text(zip, "META-INF/container.xml")?.ok_or(NOT_EPUB)?;
	let package = ROOTFILE.captures(&container).and_then(|m| attr(&m.as_string(), "full-path")).and_then(|path| in_archive("", &path)).ok_or(NOT_EPUB)?;
	let opf = read_text(zip, &package)?.ok_or(NOT_EPUB)?;
	let folder = posix::dirname(&package);
	let pages: HashMap<String, String> = ITEM
		.captures_iter(&opf)
		.iter()
		.filter_map(|m| {
			let tag = m.as_string();
			if !matches!(attr(&tag, "media-type")?.as_str(), "application/xhtml+xml" | "text/html") {
				return None;
			}
			Some((attr(&tag, "id")?, in_archive(&folder, &attr(&tag, "href")?)?))
		})
		.collect();
	let parts: Vec<String> = ITEMREF
		.captures_iter(&opf)
		.iter()
		.filter_map(|m| {
			pages.get(&attr(&m.as_string(), "idref")?).cloned()
		})
		.filter(|name| zip.has(name))
		.collect();
	if parts.is_empty() { Err(NOT_EPUB.to_owned()) } else { Ok(parts) }
}

/// Where the tag that `s` starts with ends (its '>'), past quoted attribute values.
fn tag_end(s: &str) -> usize {
	let mut quote = None;
	for (i, b) in s.bytes().enumerate().skip(1) {
		match (quote, b) {
			(Some(q), _) if b == q => quote = None,
			(Some(_), _) => {}
			(None, b'"' | b'\'') => quote = Some(b),
			(None, b'>') => return i,
			_ => {}
		}
	}
	s.len()
}

/// A tag's lower-case name without its namespace prefix ("m:math" is "math").
fn tag_name(tag: &str) -> String {
	let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default();
	name.rsplit(':').next().unwrap_or_default().to_ascii_lowercase()
}

/// Whether this tag ends a skipped element that was left open: a head ends where the body starts,
/// and how characters are said ends at the next part of the `ruby` element, or where that element
/// or the block around it ends.
fn ends_left_open(skipped: &str, name: &str, closing: bool) -> bool {
	match skipped {
		"head" => name == "body" && !closing,
		"rt" | "rp" | "rtc" if closing => name == "ruby" || BLOCKS.contains(&name),
		"rt" | "rp" => matches!(name, "rb" | "rt" | "rp" | "rtc"),
		"rtc" => matches!(name, "rb" | "rtc"),
		_ => false,
	}
}

/// A section's XHTML as lines of text.
fn section_text(xhtml: &str) -> String {
	let doc = xhtml.replace("\r\n", "\n");
	let mut out = Lines::default();
	// The skipped element being passed over, and how deep in it we are.
	let mut skip: Option<(String, usize)> = None;
	let mut rest = doc.as_str();
	while let Some(lt) = rest.find('<') {
		// "a < b" in text is not a tag.
		let starts_tag = rest[lt + 1..].chars().next().is_some_and(|c| c.is_alphabetic() || matches!(c, '/' | '!' | '?'));
		let text_end = if starts_tag { lt } else { lt + 1 };
		if skip.is_none() {
			out.push(&decode_html(&rest[..text_end]));
		}
		rest = &rest[text_end..];
		if !starts_tag {
			continue;
		}
		if let Some(body) = rest.strip_prefix("<!--") {
			rest = body.find("-->").map_or("", |end| &body[end + 3..]);
			continue;
		}
		if let Some(body) = rest.strip_prefix("<![CDATA[") {
			let end = body.find("]]>").unwrap_or(body.len());
			if skip.is_none() {
				out.push(&body[..end]);
			}
			rest = body.get(end + 3..).unwrap_or_default();
			continue;
		}
		let mut end = tag_end(rest);
		// A DOCTYPE's internal subset holds tags of its own: it ends at the '>' after its ']'.
		if rest.starts_with("<!")
			&& let Some(close) = rest[..end].find('[').and_then(|open| rest[open..].find(']').map(|close| open + close))
		{
			end = close + tag_end(&rest[close..]);
		}
		let tag = &rest[1..end];
		rest = rest.get(end + 1..).unwrap_or_default();
		if tag.starts_with('!') || tag.starts_with('?') {
			continue;
		}
		let (name, closing, empty) = (tag_name(tag), tag.starts_with('/'), tag.ends_with('/'));
		if let Some((skipped, depth)) = &mut skip {
			if ends_left_open(skipped, &name, closing) {
				skip = None;
			} else {
				if name == *skipped && !empty {
					*depth = if closing { *depth - 1 } else { *depth + 1 };
					if *depth == 0 {
						skip = None;
					}
				}
				continue;
			}
		}
		if SKIPPED.contains(&name.as_str()) {
			if !closing && !empty {
				skip = Some((name, 1));
			}
			continue;
		}
		if name == "pre" || BLOCKS.contains(&name.as_str()) {
			out.block_tag(&name, tag);
		} else {
			out.inline_tag(&name, tag);
		}
	}
	if skip.is_none() {
		out.push(&decode_html(rest));
	}
	out.finish()
}

fn book_text(buf: Vec<u8>) -> Result<String, String> {
	let zip = Zip::open(buf, NOT_EPUB)?;
	if is_copy_protected(&zip)? {
		return Err(COPY_PROTECTED.to_owned());
	}
	let mut unpacked = 0;
	let mut sections = Vec::new();
	for part in spine_parts(&zip)? {
		let Some(xhtml) = read_text(&zip, &part)? else { continue };
		unpacked += xhtml.len();
		if unpacked > MAX_BOOK_BYTES {
			return Err(NOT_EPUB.to_owned());
		}
		// A cover picture or an empty page is not a section.
		let text = section_text(&xhtml);
		if !text.is_empty() {
			sections.push(format!("--- Section {} ---\n{text}", sections.len() + 1));
		}
	}
	if sections.is_empty() {
		return Err(NO_TEXT.to_owned());
	}
	Ok(sections.join("\n\n"))
}

/// An .epub file's text. The error is a plain message for files that aren't really EPUB books,
/// are copy-protected or have only pictures.
pub(crate) fn epub_text(file: &Path) -> Result<String, String> {
	book_text(read_file(file)?)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::zipfile::test_zip::{text_zip, zip_of};

	const CONTAINER: &str = r#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
	const PACKAGE: &str = r#"<package><manifest>
		<item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>
		<item id="one" href="text/Chapter%201.xhtml" media-type="application/xhtml+xml"/>
		<item id='two' href='text/two.xhtml#top' media-type='application/xhtml+xml'/>
		<item id="css" href="style.css" media-type="text/css"/>
		<item id="out" href="../../secret.xhtml" media-type="application/xhtml+xml"/>
	</manifest><spine><itemref idref="cover"/><itemref idref="one"/><itemref idref="css"/><itemref idref="out"/><itemref idref="two"/></spine></package>"#;
	const COVER: &str = r#"<html><head><title>Cover</title></head><body><div><img src="cover.png" alt="Cover"/></div></body></html>"#;
	const ONE: &str = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>One</title><style>p { color: red }</style></head>\r\n<body>\
		<nav epub:type=\"toc\"><ol><li>Skip me</li></ol></nav>\
		<p class=\"epigraph\">An epigraph &amp; a quote</p>\
		<h1 id=\"c1\">Sets &#x26; <em>Logic</em></h1>\
		<p>A set   is a\n collection&nbsp;of things&#8230; <script>alert(1)</script>like <m:math><m:mi>x</m:mi><m:mo>&#x2208;</m:mo><m:mi>A</m:mi><m:annotation encoding=\"application/x-tex\">x \\in A</m:annotation></m:math>.</p>\
		<!-- a <p>comment</p> -->\
		<ul><li>First</li><li>Second &unknown; &lt;b&gt;</li></ul>\
		<pre>let x = 1;\n  x + 1</pre>\
		<h2>A smaller heading</h2></body></html>";
	const TWO: &str = "<html><body><p>Chapter two text.</p></body></html>";

	fn book(extra: &[(&str, &str)]) -> Vec<u8> {
		// Zip order differs from spine order: two comes before one.
		let mut files = vec![("mimetype", "application/epub+zip"), ("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", PACKAGE), ("OEBPS/text/two.xhtml", TWO), ("OEBPS/cover.xhtml", COVER), ("OEBPS/text/Chapter 1.xhtml", ONE), ("secret.xhtml", "<p>outside</p>")];
		files.extend_from_slice(extra);
		text_zip(&files)
	}

	#[test]
	fn sections_come_in_spine_order_as_lines() {
		let text = book_text(book(&[])).unwrap();
		assert_eq!(
			text,
			"--- Section 1 ---\nAn epigraph & a quote\nSets & Logic\nA set is a collection of things\u{2026} like x\u{2208}A.\nFirst\nSecond &unknown; <b>\nlet x = 1;\n  x + 1\nA smaller heading\n\n--- Section 2 ---\nChapter two text."
		);
	}

	#[test]
	fn font_obfuscation_is_fine_but_drm_is_refused() {
		let fonts = r#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/><CipherData><CipherReference URI="OEBPS/font.otf"/></CipherData></EncryptedData></encryption>"#;
		assert!(book_text(book(&[("META-INF/encryption.xml", fonts)])).unwrap().starts_with("--- Section 1 ---"));
		let drm = r#"<enc:encryption xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><enc:CipherData><enc:CipherReference URI="OEBPS/text/two.xhtml"/></enc:CipherData></enc:EncryptedData></enc:encryption>"#;
		assert_eq!(book_text(book(&[("META-INF/encryption.xml", drm)])), Err(COPY_PROTECTED.to_owned()));
	}

	#[test]
	fn a_zip_that_is_not_a_book_is_refused() {
		let refused = Err(NOT_EPUB.to_owned());
		assert_eq!(book_text(text_zip(&[("notes.txt", "hello")])), refused);
		assert_eq!(book_text(b"plain text, not a zip".to_vec()), refused);
		assert_eq!(book_text(text_zip(&[("META-INF/container.xml", CONTAINER)])), refused);
		let empty_spine = text_zip(&[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", "<package><manifest/><spine/></package>")]);
		assert_eq!(book_text(empty_spine), refused);
	}

	#[test]
	fn hrefs_stay_inside_the_archive() {
		assert_eq!(in_archive("OEBPS", "text/a%20b.xhtml#x").as_deref(), Some("OEBPS/text/a b.xhtml"));
		assert_eq!(in_archive(".", "a.xhtml").as_deref(), Some("a.xhtml"));
		assert_eq!(in_archive("OEBPS", "../../etc/passwd"), None);
		assert_eq!(percent_decoded("%zz%4"), "%zz%4");
	}

	#[test]
	fn a_heading_keeps_its_place() {
		assert_eq!(section_text("<p>Chapter 4: Graphs</p><p>Intro.</p><h3>4.1 Trees</h3><p>Tree text.</p>"), "Chapter 4: Graphs\nIntro.\n4.1 Trees\nTree text.");
	}

	#[test]
	fn utf16_sections_are_decoded() {
		let page = "<html><body><p>Caf\u{e9} \u{3b1}</p></body></html>";
		let le: Vec<u8> = [0xff, 0xfe].into_iter().chain(page.encode_utf16().flat_map(u16::to_le_bytes)).collect();
		let be: Vec<u8> = [0xfe, 0xff].into_iter().chain(page.encode_utf16().flat_map(u16::to_be_bytes)).collect();
		let package = r#"<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>"#;
		let zip = zip_of(&[("META-INF/container.xml", CONTAINER.as_bytes()), ("OEBPS/content.opf", package.as_bytes()), ("OEBPS/a.xhtml", &le), ("OEBPS/b.xhtml", &be)]);
		assert_eq!(book_text(zip), Ok("--- Section 1 ---\nCaf\u{e9} \u{3b1}\n\n--- Section 2 ---\nCaf\u{e9} \u{3b1}".to_owned()));
	}

	#[test]
	fn powers_and_indexes_are_marked() {
		assert_eq!(section_text("<p>2<sup>10</sup> and the 1<sup>st</sup> H<sub>2</sub>O, a<sub>n+1</sub>.</p>"), "2^(10) and the 1st H2O, a_(n+1).");
		assert_eq!(section_text("<p>e<sup>x<sup>2</sup></sup> x<sup></sup>, 10 <sup> 3 </sup> m</p>"), "e^(x^(2)) x, 10 ^(3) m");
		assert_eq!(section_text("<p>one 2<sup>10</p><p>two</p>"), "one 2^(10)\ntwo");
	}

	#[test]
	fn a_notes_number_is_no_power() {
		assert_eq!(section_text("<p>As she said<sup>[<a href=\"#fn1\">1</a>]</sup> and wrote<a href=\"#fn2\"><sup>2</sup></a>.</p>"), "As she said[1] and wrote2.");
		assert_eq!(section_text("<p>He wrote<a href=\"#fn3\">\n<sup>3</sup>\n</a>so.</p>"), "He wrote3 so.");
		assert_eq!(section_text("<p><a href=\"two.xhtml\">The 2<sup>10</sup> rule</a></p>"), "The 2^(10) rule");
	}

	/// The text of a paragraph with this formula.
	fn formula(inside: &str) -> String {
		section_text(&format!("<p>So <m:math>{inside}</m:math> holds.</p>"))
	}

	#[test]
	fn formulas_keep_their_structure() {
		assert_eq!(formula("<m:mfrac>\n <m:mn>1</m:mn>\n <m:mn>2</m:mn>\n</m:mfrac>"), "So (1)/(2) holds.");
		assert_eq!(formula("<m:semantics><m:msup><m:mrow><m:mi>x</m:mi></m:mrow><m:mn>2</m:mn></m:msup><m:annotation>x^2</m:annotation></m:semantics>"), "So x^(2) holds.");
		assert_eq!(formula("<m:msup><m:mrow/><m:mn>2</m:mn></m:msup><m:msubsup><m:mi>x</m:mi><m:mi>i</m:mi><m:mn>2</m:mn></m:msubsup>"), "So ^(2)x_(i)^(2) holds.");
		assert_eq!(formula("<m:msqrt><m:mi>x</m:mi><m:mo>+</m:mo><m:mn>1</m:mn></m:msqrt><m:mroot><m:mi>x</m:mi><m:mn>3</m:mn></m:mroot>"), "So \u{221a}(x+1)\u{221a}[3](x) holds.");
		assert_eq!(formula("<m:mfenced open=\"[\" close=\"]\" separators=\"; |\">\n<m:mi>a</m:mi>\n<m:mi>b</m:mi>\n<m:mi>c</m:mi><m:mi>d</m:mi></m:mfenced><m:mfenced><m:mi>x</m:mi><m:mi>y</m:mi></m:mfenced>"), "So [a;b|c|d](x,y) holds.");
		assert_eq!(formula("<m:munderover><m:mo>&sum;</m:mo><m:mi>i</m:mi><m:mi>n</m:mi></m:munderover><m:mfrac linethickness=\"0\"><m:mi>n</m:mi><m:mi>k</m:mi></m:mfrac>"), "So \u{2211}_(i)^(n)(n) choose (k) holds.");
	}

	#[test]
	fn words_over_an_arrow_or_a_sign_are_marked() {
		let over = |base: &str, words: &str| formula(&format!("<m:mi>A</m:mi><m:mover>\n <m:mo>{base}</m:mo>\n {words}\n</m:mover><m:mi>B</m:mi>"));
		assert_eq!(over("\u{2192}", "<m:mtext>heat</m:mtext>"), "So A \u{2192}^(heat) B holds.");
		assert_eq!(over("\u{27f6}", "<m:msub><m:mi>H</m:mi><m:mn>2</m:mn></m:msub>"), "So A \u{27f6}^(H_(2)) B holds.");
		assert_eq!(over("\u{2192}", "<m:mo>\u{2206}</m:mo>"), "So A \u{2192}^(\u{2206}) B holds.");
		assert_eq!(over("=", "<m:mi>def</m:mi>"), "So A=^(def)B holds.");
		assert_eq!(over("\u{2211}", "<m:mi>\u{221e}</m:mi>"), "So A\u{2211}^(\u{221e})B holds.");
	}

	#[test]
	fn an_accent_over_a_letter_is_no_power() {
		for accent in ["\u{af}", "\u{2c9}", "\u{2c6}", "\u{2192}", "\u{23dc}"] {
			assert_eq!(formula(&format!("<m:mover>\n <m:mi>x</m:mi>\n <m:mo>{accent}</m:mo>\n</m:mover>")), format!("So x{accent} holds."));
		}
		assert_eq!(formula("<m:mover accent=\"true\"><m:mi>x</m:mi><m:mi>o</m:mi></m:mover>"), "So xo holds.");
	}

	#[test]
	fn a_brace_or_a_line_under_a_group_is_no_index() {
		let group = |name: &str, sign: &str| format!("<m:{name}><m:mrow><m:mi>a</m:mi><m:mo>+</m:mo><m:mi>b</m:mi></m:mrow><m:mo>{sign}</m:mo></m:{name}>");
		for brace in ["\u{23df}", "\u{fe38}"] {
			assert_eq!(formula(&format!("<m:munder>{}<m:mi>n</m:mi></m:munder>", group("munder", brace))), format!("So a+b{brace}_(n) holds."));
		}
		assert_eq!(formula(&format!("<m:mover>{}<m:mi>n</m:mi></m:mover>", group("mover", "\u{23de}"))), "So a+b\u{23de}^(n) holds.");
		for line in ["_", "\u{af}"] {
			assert_eq!(formula(&format!("<m:munder><m:mi>x</m:mi><m:mo>{line}</m:mo></m:munder>")), "So x\u{332} holds.");
			assert_eq!(formula(&format!("<m:munder><m:mspace width=\"2em\"/><m:mo>{line}</m:mo></m:munder>")), "So _ holds.");
		}
		assert_eq!(formula("<m:munder><m:mi>lim</m:mi><m:mi>n</m:mi></m:munder><m:munder><m:mo>\u{2192}</m:mo><m:mi>cat</m:mi></m:munder>"), "So lim_(n)\u{2192}_(cat) holds.");
	}

	#[test]
	fn marks_before_a_letter_stay_before_it() {
		assert_eq!(formula("<m:mmultiscripts><m:mi>C</m:mi><m:mprescripts/><m:mn>6</m:mn><m:mn>12</m:mn></m:mmultiscripts>"), "So _(6)^(12)C holds.");
		assert_eq!(formula("<m:mmultiscripts>\n <m:mi>C</m:mi>\n <m:mprescripts></m:mprescripts>\n <m:mrow/>\n <m:mn>14</m:mn>\n</m:mmultiscripts>"), "So ^(14)C holds.");
		assert_eq!(formula("<m:mmultiscripts><m:mi>R</m:mi><m:mi>i</m:mi><m:none/><m:none/><m:mi>jk</m:mi></m:mmultiscripts>"), "So R_(i)^(jk) holds.");
		assert_eq!(formula("<m:mmultiscripts><m:mi>X</m:mi><m:mn>2</m:mn><m:mo>+</m:mo><m:mprescripts /><m:mn>1</m:mn><m:mn>3</m:mn></m:mmultiscripts>"), "So _(1)^(3)X_(2)^(+) holds.");
	}

	#[test]
	fn a_formulas_table_keeps_its_rows_and_cells() {
		let row = |cells: &[&str]| format!("<m:mtr>\n{}</m:mtr>\n", cells.iter().map(|cell| format!(" <m:mtd>{cell}</m:mtd>\n")).collect::<String>());
		let matrix = format!("<m:mo>(</m:mo><m:mtable>\n{}{}</m:mtable><m:mo>)</m:mo>", row(&["<m:mn>1</m:mn>", "<m:mn>2</m:mn>"]), row(&["<m:mn>3</m:mn>", "<m:mn>4</m:mn>"]));
		assert_eq!(formula(&matrix), "So (1, 2; 3, 4) holds.");
		let steps = format!("<m:mtable>{}{}</m:mtable>", row(&["<m:mi>x</m:mi>", "<m:mo>=</m:mo><m:mn>1</m:mn>"]), row(&["", "<m:mo>=</m:mo><m:mn>2</m:mn>"]));
		assert_eq!(formula(&steps), "So x=1; =2 holds.");
	}

	#[test]
	fn a_damaged_formula_keeps_its_text() {
		assert_eq!(formula("<m:msup><m:mi>x</m:mi></m:msup>"), "So x holds.");
		assert_eq!(formula("<m:mmultiscripts><m:mi>C</m:mi><m:mprescripts/><m:mn>6</m:mn></m:mmultiscripts><m:mmultiscripts/>"), "So _(6)C holds.");
		assert_eq!(section_text("<p>So <math><msup><mi>x</mi><mn>2</p><p>Next</p>"), "So x^(2)\nNext");
	}

	#[test]
	fn named_characters_are_read_and_hyphenation_points_dropped() {
		assert_eq!(section_text("<p>caf&eacute; &alpha; &le; &rarr; &unknown;</p>"), "caf\u{e9} \u{3b1} \u{2264} \u{2192} &unknown;");
		assert_eq!(section_text("<p>algo&#173;rithm algo\u{ad}rithm algo&shy;rithm</p>"), "algorithm algorithm algorithm");
	}

	#[test]
	fn a_lone_less_than_sign_is_text() {
		assert_eq!(section_text("<p>if a < b, it's true. More.</p><p>Second isn't lost</p><p>Third</p>"), "if a < b, it's true. More.\nSecond isn't lost\nThird");
		assert_eq!(section_text("<p>x <3 y < </p>"), "x <3 y <");
	}

	#[test]
	fn an_unclosed_head_ends_at_the_body() {
		assert_eq!(section_text("<html><head><title>T</title><body><p>Kept</p></body></html>"), "Kept");
	}

	#[test]
	fn how_characters_are_said_is_left_out() {
		assert_eq!(section_text("<p><ruby>日<rt>に</rt>本<rt>ほん</rt></ruby>の学校</p>"), "日本の学校");
		assert_eq!(section_text("<p><ruby>日<rp>(</rp><rt>に</rt><rp>)</rp>本<rp>(</rp><rt>ほん</rt><rp>)</rp></ruby>の</p>"), "日本の");
		assert_eq!(section_text("<p><ruby><rb>旧</rb><rb>金山</rb><rt>jiù</rt><rtc><rt>San</rt><rt>Francisco</rt></rtc></ruby>市</p>"), "旧金山市");
		// HTML allows these elements without an end tag.
		assert_eq!(section_text("<p><ruby><rb>日<rt>に<rb>本<rp>(<rt>ほん<rp>)</ruby>の<ruby>学<rtc><rt>がく</ruby>校</p><p>Next</p>"), "日本の学校\nNext");
		assert_eq!(section_text("<p><ruby>日<rt>に</p><p>Next</p>"), "日\nNext");
	}

	#[test]
	fn a_mixed_number_reads_as_people_type_it() {
		assert_eq!(formula("<m:mn>2</m:mn><m:mfrac><m:mn>1</m:mn><m:mn>2</m:mn></m:mfrac>"), "So 2 1/2 holds.");
		assert_eq!(section_text("<p>Add 2<sup>1</sup>&#8260;<sub>2</sub> cups.</p>"), "Add 2 1/2 cups.");
	}

	#[test]
	fn a_table_row_is_one_line_with_its_empty_cells() {
		let rows = |rows: &[&str]| format!("<p>Before</p><table>{}</table><p>After</p>", rows.iter().map(|cells| format!("<tr>\n{cells}\n</tr>")).collect::<String>());
		let weeks = rows(&["<th>Week</th><th>Quiz</th><th>Homework due</th>", "<td>3</td><td>Quiz 1</td><td></td>", "<td>4</td><td/><td><p>HW<br/>2</p></td>", "<td>5</td><td> </td><td><p></p></td>", "<td></td><td/><td></td>"]);
		assert_eq!(section_text(&weeks), "Before\nWeek | Quiz | Homework due\n3 | Quiz 1 |\n4 | | HW 2\n5 | |\nAfter");
		let merged = rows(&["<td rowspan=\"2\">Week 1</td><td colspan='2'>Exam</td><td>x<sup>2</sup></td>", "<td>Mon</td><td>Tue</td><td></td>"]);
		assert_eq!(section_text(&merged), "Before\nWeek 1 | Exam | | x^(2)\n| Mon | Tue |\nAfter");
		assert_eq!(section_text("<table><tr><td>a<td>b<tr><td>c<td>d</table>"), "a | b\nc | d");
	}

	#[test]
	fn a_row_with_more_than_a_line_in_a_cell_keeps_its_lines() {
		let row = |cells: &str| section_text(&format!("<table><tr>{cells}</tr></table>"));
		assert_eq!(row("<td>Alone</td>"), "Alone");
		assert_eq!(row("<td><p>One</p><p>Two</p></td><td>Three</td><td></td>"), "One\nTwo\nThree");
		assert_eq!(row("<td><pre>let x;\n  x</pre></td><td>Code</td>"), "let x;\n  x\nCode");
		assert_eq!(row("<td>Side</td><td><table><tr><td>a</td><td/></tr><tr><td>c</td><td>d</td></tr></table></td>"), "Side\na |\nc | d");
		assert_eq!(row("Loose<td>a</td><td>b</td>"), "Loose\na\nb");
		assert_eq!(section_text("<table><tr><td>a</td><td>b</td>"), "a\nb");
	}

	#[test]
	fn a_book_of_pictures_is_refused() {
		let package = r#"<package><manifest><item id="c" href="cover.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#;
		let zip = text_zip(&[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", package), ("OEBPS/cover.xhtml", COVER)]);
		assert_eq!(book_text(zip), Err(NO_TEXT.to_owned()));
	}

	#[test]
	fn control_characters_pictures_and_doctype_subsets_leave_no_text() {
		let page = "<!DOCTYPE html [\n<!ENTITY nb \"&#160;\">\n]>\n<html><body><p>a&#0;b&#7;c</p><svg><text>Figure label</text></svg><p>after</p></body></html>";
		assert_eq!(section_text(page), "abc\nafter");
	}
}
