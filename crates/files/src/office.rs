//! Word (.docx) and PowerPoint (.pptx) files to text. Both are zip archives of XML; the text is
//! pulled out with the same patterns the TypeScript uses (no layout, no images), and an equation
//! as one line of text. Slides come in presentation order, headed "--- Slide N ---" like PDF pages,
//! with each slide's notes after it.

use std::path::Path;
use std::sync::LazyLock;

use gs_base::posix;
use gs_base::re::Re;
use gs_base::text::trim;

use crate::entities::decode_entities;
use crate::ioerr::read_file;
use crate::office_math::equation_text;
use crate::zipfile::Zip;

const NOT_OFFICE: &str = "This file can't be opened as a Word or PowerPoint file. Save it again as .docx, .pptx or PDF.";

static WORD_RUN: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:t(?:\s[^>]*)?>([^<]*)<\/w:t>|<m:oMath(?:\s[^>]*)?>([\s\S]*?)<\/m:oMath>|<w:tab\/>|<w:(?:br|cr)\b[^>]*>|<\/w:p>", "g"));
static SLIDE_RUN: LazyLock<Re> = LazyLock::new(|| Re::new(r"<a:t(?:\s[^>]*)?>([^<]*)<\/a:t>|<m:oMath(?:\s[^>]*)?>([\s\S]*?)<\/m:oMath>|<a:br\b[^>]*>|<\/a:p>", "g"));
static BLANK_BEFORE_BREAK: LazyLock<Re> = LazyLock::new(|| Re::new(r"[ \t]+\n", "g"));
static BLANK_LINES: LazyLock<Re> = LazyLock::new(|| Re::new(r"\n{3,}", "g"));
static RELATIONSHIP: LazyLock<Re> = LazyLock::new(|| Re::new(r"<Relationship\b[^>]*>", "g"));
static REL_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bId="([^"]+)""#, ""));
static REL_TYPE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bType="([^"]+)""#, ""));
static REL_TARGET: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bTarget="([^"]+)""#, ""));
static SLIDE_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"<p:sldId\b[^>]*\br:id="([^"]+)""#, "g"));
static SLIDE_FILE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^ppt\/slides\/slide\d+\.xml$", ""));
static SLIDE_NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"slide(\d+)\.xml$", ""));
static FIELD: LazyLock<Re> = LazyLock::new(|| Re::new(r"<a:fld\b[\s\S]*?<\/a:fld>", "g"));

/// The TypeScript looks entities up on a plain object, so names that live on `Object.prototype`
/// answer with that function's source text.
fn entity_text(name: &str) -> Option<&'static str> {
	Some(match name {
		"amp" => "&",
		"lt" => "<",
		"gt" => ">",
		"quot" => "\"",
		"apos" => "'",
		"__proto__" => "[object Object]",
		"constructor" => "function Object() { [native code] }",
		"__defineGetter__" => "function __defineGetter__() { [native code] }",
		"__defineSetter__" => "function __defineSetter__() { [native code] }",
		"hasOwnProperty" => "function hasOwnProperty() { [native code] }",
		"__lookupGetter__" => "function __lookupGetter__() { [native code] }",
		"__lookupSetter__" => "function __lookupSetter__() { [native code] }",
		"isPrototypeOf" => "function isPrototypeOf() { [native code] }",
		"propertyIsEnumerable" => "function propertyIsEnumerable() { [native code] }",
		"toString" => "function toString() { [native code] }",
		"valueOf" => "function valueOf() { [native code] }",
		"toLocaleString" => "function toLocaleString() { [native code] }",
		_ => return None,
	})
}

fn decoded(text: &str) -> String {
	decode_entities(text, entity_text)
}

/// Text runs and equations in reading order: breaks and tabs keep their spacing, paragraphs end a
/// line.
fn xml_text(xml: &str, run: &Re) -> String {
	let mut out = String::new();
	for m in run.captures_iter(xml) {
		if let Some(text) = m.get(1) {
			out.push_str(&decoded(&text));
		} else if let Some(equation) = m.get(2) {
			out.push_str(&equation_text(&equation, decoded));
		} else if m.as_string().contains("tab") {
			out.push('\t');
		} else {
			out.push('\n');
		}
	}
	let out = BLANK_BEFORE_BREAK.replace(&out, "\n");
	trim(&BLANK_LINES.replace(&out, "\n\n")).to_owned()
}

fn docx_text(zip: &Zip) -> Result<String, String> {
	let doc = match zip.read_text("word/document.xml")? {
		Some(doc) => doc,
		None => renamed_document(zip)?.ok_or(NOT_OFFICE)?,
	};
	Ok(xml_text(&doc, &WORD_RUN))
}

/// The main part of a Word file that gives it another name, such as word/document2.xml. None when
/// the archive names no main part, or names one that is not a Word document (a renamed .pptx).
fn renamed_document(zip: &Zip) -> Result<Option<String>, String> {
	let Some(main) = relationships(zip, "")?.into_iter().find(|rel| rel.kind.ends_with("/officeDocument")) else { return Ok(None) };
	Ok(zip.read_text(&main.target)?.filter(|xml| xml.contains("<w:document")))
}

struct Relationship {
	id: String,
	/// The address in `Type`, "" when the file leaves it out.
	kind: String,
	/// The part it points to, as a name inside the archive.
	target: String,
}

/// A part's relationships (an id keeps its first place). The part "" is the archive itself.
fn relationships(zip: &Zip, part: &str) -> Result<Vec<Relationship>, String> {
	let folder = posix::dirname(part);
	let rels = zip.read_text(&posix::join(&[&folder, "_rels", &format!("{}.rels", posix::basename(part))]))?;
	let mut out: Vec<Relationship> = Vec::new();
	for m in RELATIONSHIP.captures_iter(&rels.unwrap_or_default()) {
		let tag = m.as_string();
		let value = |attribute: &Re| attribute.captures(&tag).and_then(|c| c.get(1));
		let (Some(id), Some(target)) = (value(&REL_ID), value(&REL_TARGET)) else { continue };
		// A target with a leading slash starts at the archive's root, any other at the part's folder.
		let target = match target.strip_prefix('/') {
			Some(from_root) => posix::normalize(from_root),
			None => posix::join(&[&folder, &target]),
		};
		let rel = Relationship { id, kind: value(&REL_TYPE).unwrap_or_default(), target };
		match out.iter_mut().find(|known| known.id == rel.id) {
			Some(slot) => *slot = rel,
			None => out.push(rel),
		}
	}
	Ok(out)
}

/// `Number(...)` of the digits in a slide file's name, 0 when there are none.
fn slide_number(name: &str) -> f64 {
	SLIDE_NUMBER.captures(name).and_then(|c| c.get(1)).and_then(|n| n.parse().ok()).unwrap_or(0.0)
}

/// The slide parts in presentation order (file-number order when the presentation doesn't list them).
fn slide_parts(zip: &Zip) -> Result<Vec<String>, String> {
	let presentation = zip.read_text("ppt/presentation.xml")?.unwrap_or_default();
	let rels = relationships(zip, "ppt/presentation.xml")?;
	let listed: Vec<String> = SLIDE_ID
		.captures_iter(&presentation)
		.into_iter()
		.filter_map(|m| {
			let id = m.get(1)?;
			rels.iter().find(|rel| rel.id == id).map(|rel| rel.target.clone())
		})
		.filter(|target| !target.is_empty() && zip.has(target))
		.collect();
	if !listed.is_empty() {
		return Ok(listed);
	}
	let mut files: Vec<&str> = zip.names().filter(|name| SLIDE_FILE.test(name)).collect();
	files.sort_by(|a, b| slide_number(a).total_cmp(&slide_number(b)));
	Ok(files.into_iter().map(str::to_owned).collect())
}

fn pptx_text(zip: &Zip) -> Result<String, String> {
	let slides = slide_parts(zip)?;
	if slides.is_empty() && !zip.has("ppt/presentation.xml") {
		return Err(NOT_OFFICE.to_owned());
	}
	let mut texts = Vec::new();
	for (i, part) in slides.iter().enumerate() {
		let body = xml_text(&zip.read_text(part)?.unwrap_or_default(), &SLIDE_RUN);
		let notes_part = relationships(zip, part)?.into_iter().map(|rel| rel.target).find(|target| target.contains("/notesSlides/"));
		let notes = match notes_part {
			// The notes page repeats the slide number as a field: leave it out.
			Some(notes_part) => xml_text(&FIELD.replace(&zip.read_text(&notes_part)?.unwrap_or_default(), ""), &SLIDE_RUN),
			None => String::new(),
		};
		let notes = if notes.is_empty() { notes } else { format!("Notes:\n{notes}") };
		let lines = [format!("--- Slide {} ---", i + 1), body, notes];
		texts.push(lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"));
	}
	Ok(texts.join("\n\n"))
}

/// A .docx or .pptx file's text. The error is a plain message for files that aren't really
/// Word/PowerPoint files or are password-protected.
pub fn office_text(file: &Path) -> Result<String, String> {
	let zip = Zip::open(read_file(file)?, NOT_OFFICE)?;
	let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
	if posix::extname(&name).to_lowercase() == ".pptx" { pptx_text(&zip) } else { docx_text(&zip) }
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::zipfile::test_zip::text_zip;

	const WORD: &str = "<w:document><w:body><w:p><w:r><w:t>Cells divide.</w:t></w:r></w:p></w:body></w:document>";

	fn open(files: &[(&str, &str)]) -> Zip {
		Zip::open(text_zip(files), NOT_OFFICE).unwrap()
	}

	/// The archive's own relationships, with this target as its main part.
	fn main_part(target: &str) -> String {
		format!(
			r#"<Relationships><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{target}"/></Relationships>"#
		)
	}

	#[test]
	fn a_word_file_with_a_renamed_main_part_is_read() {
		for target in ["word/document2.xml", "/word/document2.xml"] {
			let zip = open(&[("_rels/.rels", &main_part(target)), ("word/document2.xml", WORD)]);
			assert_eq!(docx_text(&zip), Ok("Cells divide.".to_owned()), "{target}");
		}
	}

	/// "Solve x+1=3 for x", with the equation as the equation editor saves it.
	fn solve(tag: &str) -> String {
		format!("<{tag}:p><{tag}:r><{tag}:t>Solve </{tag}:t></{tag}:r><m:oMathPara><m:oMath><m:r><m:t>x+1</m:t></m:r><m:r><m:t xml:space=\"preserve\">=3</m:t></m:r></m:oMath></m:oMathPara><{tag}:r><{tag}:t> for x</{tag}:t></{tag}:r></{tag}:p>")
	}

	#[test]
	fn an_equation_keeps_its_place_in_the_sentence() {
		assert_eq!(docx_text(&open(&[("word/document.xml", &solve("w"))])), Ok("Solve x+1=3 for x".to_owned()));
		let half = "<w:p><m:oMath><m:f><m:num><m:r><m:t>a&lt;b</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath></w:p><w:p><w:r><w:t>Next</w:t></w:r></w:p>";
		assert_eq!(docx_text(&open(&[("word/document.xml", half)])), Ok("(a<b)/(2)\nNext".to_owned()));
		let deck = open(&[("ppt/presentation.xml", "<p:presentation/>"), ("ppt/slides/slide1.xml", &solve("a"))]);
		assert_eq!(pptx_text(&deck), Ok("--- Slide 1 ---\nSolve x+1=3 for x".to_owned()));
	}

	#[test]
	fn an_archive_without_a_word_main_part_is_refused() {
		let refused = Err(NOT_OFFICE.to_owned());
		assert_eq!(docx_text(&open(&[("word/document2.xml", WORD)])), refused);
		assert_eq!(docx_text(&open(&[("_rels/.rels", &main_part("../../word/gone.xml")), ("word/document2.xml", WORD)])), refused);
		let renamed_deck = open(&[("_rels/.rels", &main_part("ppt/presentation.xml")), ("ppt/presentation.xml", "<p:presentation/>")]);
		assert_eq!(docx_text(&renamed_deck), refused);
	}

	#[test]
	fn targets_from_the_archive_root_keep_slide_order_and_notes() {
		let zip = open(&[
			("ppt/presentation.xml", r#"<p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst>"#),
			("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="/ppt/slides/slide1.xml"/><Relationship Id="rId2" Target="/ppt/slides/slide2.xml"/></Relationships>"#),
			("ppt/slides/slide1.xml", "<a:t>Second</a:t>"),
			("ppt/slides/slide2.xml", "<a:t>First</a:t>"),
			("ppt/slides/_rels/slide2.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="/ppt/notesSlides/notesSlide2.xml"/></Relationships>"#),
			("ppt/notesSlides/notesSlide2.xml", "<a:t>Say hi</a:t>"),
		]);
		assert_eq!(pptx_text(&zip), Ok("--- Slide 1 ---\nFirst\nNotes:\nSay hi\n\n--- Slide 2 ---\nSecond".to_owned()));
	}
}
