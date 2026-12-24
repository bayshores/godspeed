//! Word (.docx) and PowerPoint (.pptx) files to text. Both are zip archives of XML; the text is
//! pulled out with the same patterns the TypeScript uses (no layout, no images), and an equation
//! as one line of text, with powers and indexes marked. Slides come in presentation order, headed
//! "--- Slide N ---" like PDF pages, with each slide's notes after it. A Word file's automatic list
//! numbers stand before their paragraphs, and its footnotes, endnotes and comments come after its text.

use std::path::Path;
use std::sync::LazyLock;

use gs_base::entities::decode_entities;
use gs_base::office_math::equation_text;
use gs_base::posix;
use gs_base::raised::{Level, RunText, with_mixed_numbers};
use gs_base::re::Re;
use gs_base::text::trim;

use crate::ioerr::read_file;
use crate::smart_art::shown_points;
use crate::symbol_font::{RunFonts, symbol_char};
use crate::table_rows::OfficeRows;
use crate::word_lists::{ListNumbers, WordLists};
use crate::word_notes::{HeldNote, notes_by_id, with_marks};
use crate::zipfile::Zip;

const NOT_OFFICE: &str = "This file can't be opened as a Word or PowerPoint file. Save it again as .docx, .pptx or PDF.";

/// What Word documents and slides write the same way: an equation, content saved in more than one
/// form, and the rows and cells of a table. An empty equation, which some programs write as
/// `<m:oMath />`, opens nothing, and nor does an empty form.
const EITHER: &str = r"<m:oMath(?:\s(?:[^>]*[^\/>])?)?>(?<equation>[\s\S]*?)<\/m:oMath>|<(?<ends>\/?)mc:(?<form>AlternateContent|Choice|Fallback)\b(?:[^>]*[^\/>])?>|<\/?(?<part>[wa]:t[rc])(?:\s[^>]*)?\/?>";
/// A run says after its start that it stands raised or lowered, and its font. With tracked changes it
/// also keeps the look it had before (`w:rPrChange`), which is passed over as a whole. So is the
/// small text over East Asian characters that says how they are read (`w:rt`). A paragraph's look
/// says which list it stands in, and a row's or a cell's which places of the table it takes.
static WORD_RUN: LazyLock<Re> = LazyLock::new(|| {
	Re::new(
		&format!(
			r#"<w:t(?:\s[^>]*)?>(?<text>[^<]*)<\/w:t>|(?<paragraph><w:p(?:\s(?:[^>]*[^\/>])?)?>)|(?<look><w:pPr>[\s\S]*?<\/w:pPr>)|(?<run><w:r(?:\s[^>]*)?>)|<w:vertAlign\b[^>]*"(?:(?<raised>superscript)|(?<lowered>subscript))"[^>]*>|<(?<font>w:rFonts)\b[^>]*\bw:(?:ascii|hAnsi)="(?<typeface>[^"]*)"[^>]*>|(?<passed><w:rPrChange\b[^>]*[^\/>]>[\s\S]*?<\/w:rPrChange>|<w:rt(?:\s(?:[^>]*[^\/>])?)?>[\s\S]*?<\/w:rt>)|<w:sym\b(?<symbol>[^>]*)>|(?<hyphen><w:noBreakHyphen\b[^>]*>)|(?<place><w:t[rc]Pr>[\s\S]*?<\/w:t[rc]Pr>)|{EITHER}|<w:tab\b[^>]*>|<w:(?:br|cr)\b[^>]*>|<\/w:p>"#
		),
		"g",
	)
});
/// A run on a slide says how far it is raised, below 0 when it is lowered, and its fonts.
static SLIDE_RUN: LazyLock<Re> = LazyLock::new(|| {
	Re::new(
		&format!(
			r#"<a:t(?:\s[^>]*)?>(?<text>[^<]*)<\/a:t>|(?<run><a:(?:r|fld)(?:\s[^>]*)?>)|<a:rPr\b[^>]*\bbaseline="(?:(?<raised>0*[1-9])|(?<lowered>-0*[1-9]))|<(?<font>a:(?:latin|sym))\b[^>]*\btypeface="(?<typeface>[^"]*)"[^>]*>|{EITHER}|<a:br\b[^>]*>|<\/a:p>"#
		),
		"g",
	)
});
static BLANK_BEFORE_BREAK: LazyLock<Re> = LazyLock::new(|| Re::new(r"[ \t]+\n", "g"));
static BLANK_LINES: LazyLock<Re> = LazyLock::new(|| Re::new(r"\n{3,}", "g"));
static RELATIONSHIP: LazyLock<Re> = LazyLock::new(|| Re::new(r"<Relationship\b[^>]*>", "g"));
static REL_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bId="([^"]+)""#, ""));
static REL_TYPE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bType="([^"]+)""#, ""));
static REL_TARGET: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bTarget="([^"]+)""#, ""));
static SLIDE_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"<p:sldId\b[^>]*\br:id="([^"]+)""#, "g"));
static SLIDE_FILE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^ppt\/slides\/slide\d+\.xml$", ""));
static SLIDE_NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"slide(\d+)\.xml$", ""));
static FIELD: LazyLock<Re> = LazyLock::new(|| Re::new(r"<a:fld(?:\s(?:[^>]*[^\/>])?)?>[\s\S]*?<\/a:fld>", "g"));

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

/// Content such as a text box is saved in several forms (`mc:AlternateContent`): choices for newer
/// programs and a fallback for old ones. Only the first form that has text is read.
#[derive(Default)]
struct Forms {
	/// Each block of forms that is open, true once one of its forms gave text.
	read: Vec<bool>,
	/// How many forms deep we are in one that is passed over.
	passing: usize,
}

impl Forms {
	fn step(&mut self, form: &str, ends: bool) {
		match (form == "AlternateContent", ends) {
			// A form that is passed over may hold blocks of its own.
			(true, _) if self.passing > 0 => {}
			(true, true) => {
				self.read.pop();
			}
			(true, false) => self.read.push(false),
			(false, true) => self.passing = self.passing.saturating_sub(1),
			(false, false) if self.passing > 0 || self.read.last() == Some(&true) => self.passing += 1,
			(false, false) => {}
		}
	}
}

/// Text runs and equations in reading order: breaks and tabs keep their spacing, paragraphs end a
/// line, one in a list of `lists` starts with its number, and a table row is one line.
fn xml_text(xml: &str, run: &Re, lists: &WordLists) -> String {
	let mut out = RunText::default();
	let mut forms = Forms::default();
	let mut level = None;
	let mut fonts = RunFonts::default();
	let mut numbers = ListNumbers::new(lists);
	let mut rows = OfficeRows::default();
	for m in run.captures_iter(xml) {
		let is = |name: &str| m.name(name).is_some();
		if let Some(form) = m.name("form") {
			forms.step(&form, m.name("ends").as_deref() == Some("/"));
			continue;
		}
		if forms.passing > 0 || is("passed") {
			continue;
		}
		if let Some(part) = m.name("part") {
			let tag = m.as_string();
			if !tag.starts_with("</") {
				rows.start(&part, &mut out);
			}
			if tag.starts_with("</") || tag.ends_with("/>") {
				rows.end(&part, &mut out);
			}
			continue;
		}
		if let Some(look) = m.name("place") {
			rows.look(&look);
			continue;
		}
		if is("paragraph") {
			// A text box's paragraph stands inside another one, whose words so far are a line of their own.
			if out.last().is_some_and(|c| c != '\n') {
				out.push(None, "\n");
			}
			rows.end_paragraph();
			numbers.start_paragraph();
			continue;
		}
		if let Some(look) = m.name("look") {
			numbers.look(&look);
			continue;
		}
		if is("run") || is("raised") || is("lowered") {
			level = if is("run") { None } else { Some(if is("raised") { Level::Raised } else { Level::Lowered }) };
			if is("run") {
				fonts = RunFonts::default();
			}
			continue;
		}
		if let (Some(element), Some(font)) = (m.name("font"), m.name("typeface")) {
			fonts.name(&element, &font);
			continue;
		}
		let (level, text) = if let Some(text) = m.name("text") {
			(level, fonts.shown(&decoded(&text)))
		} else if let Some(symbol) = m.name("symbol") {
			(level, symbol_char(&symbol).map(String::from).unwrap_or_default())
		} else if is("hyphen") {
			(level, "-".to_owned())
		} else if let Some(equation) = m.name("equation") {
			(None, equation_text(&equation, decoded))
		} else if m.as_string().contains("tab") {
			(None, "\t".to_owned())
		} else {
			if m.as_string().starts_with("</") {
				rows.end_paragraph();
				numbers.end_paragraph();
			}
			(None, "\n".to_owned())
		};
		if !text.trim().is_empty() {
			forms.read.fill(true);
			rows.words();
		}
		if !text.is_empty()
			&& text != "\n"
			&& let Some(label) = numbers.take_label()
		{
			out.push(None, &label);
		}
		out.push(level, &text);
	}
	rows.finish(&mut out);
	let out = BLANK_BEFORE_BREAK.replace(&with_mixed_numbers(&out.finish()), "\n");
	trim(&BLANK_LINES.replace(&out, "\n\n")).to_owned()
}

/// The text of a slide, its notes or a diagram's point.
fn slide_text(xml: &str) -> String {
	xml_text(xml, &SLIDE_RUN, &WordLists::default())
}

/// A Word document with tracked changes still holds the words, symbols and equations that were
/// deleted (`w:del`) or moved to another place (`w:moveFrom`). They are taken out as a whole, as if
/// the changes were accepted. Such a passage may hold another, and an empty mark, which says that a
/// paragraph's end was deleted or moved, holds nothing.
fn without_removed(xml: &str) -> String {
	let mut kept = String::with_capacity(xml.len());
	let mut depth = 0usize;
	for (i, piece) in xml.split('<').enumerate() {
		let tag = piece.split('>').next().unwrap_or_default();
		let ends = tag.starts_with('/');
		let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next();
		let is_mark = matches!(name, Some("w:del" | "w:moveFrom")) && !tag.ends_with('/');
		if is_mark && !ends {
			depth += 1;
		}
		if depth == 0 {
			if i > 0 {
				kept.push('<');
			}
			kept.push_str(piece);
		}
		if is_mark && ends {
			depth = depth.saturating_sub(1);
		}
	}
	kept
}

/// The part of a Word file whose relationship has a type with this end, "" when it has none.
fn part_of_kind(zip: &Zip, rels: &[Relationship], kind: &str) -> Result<String, String> {
	let Some(rel) = rels.iter().find(|rel| rel.kind.ends_with(kind)) else { return Ok(String::new()) };
	Ok(zip.read_text(&rel.target)?.unwrap_or_default())
}

fn docx_text(zip: &Zip) -> Result<String, String> {
	let main = "word/document.xml";
	let (part, doc) = match zip.read_text(main)? {
		Some(doc) => (main.to_owned(), doc),
		None => renamed_document(zip)?.ok_or(NOT_OFFICE)?,
	};
	let rels = relationships(zip, &part)?;
	// These two parts hold none of the words, so a damaged one costs only the numbers of the lists.
	let look = |kind| part_of_kind(zip, &rels, kind).unwrap_or_default();
	let lists = WordLists::read(&look("/numbering"), &look("/styles"));
	let (doc, referred) = with_marks(&without_removed(&doc));
	let listed = |kind: &str, part: &str| -> Vec<String> {
		let held = notes_by_id(&without_removed(part));
		let line = |mark: &str, note: &HeldNote| {
			let text = xml_text(&note.xml, &WORD_RUN, &lists);
			let author = note.author.as_ref().map(|name| format!("{name}: ")).unwrap_or_default();
			(!text.is_empty()).then(|| format!("{mark} {author}{text}"))
		};
		referred.iter().filter(|note| note.kind == kind).filter_map(|note| line(&note.mark, held.get(&note.id)?)).collect()
	};
	let mut notes = listed("footnote", &part_of_kind(zip, &rels, "/footnotes")?);
	notes.extend(listed("endnote", &part_of_kind(zip, &rels, "/endnotes")?));
	// The document is whole without its comments, so a damaged part of them costs only their words.
	let comments = part_of_kind(zip, &rels, "/comments").unwrap_or_else(|err| {
		eprintln!("[files] could not read the comments of a Word file: {err}");
		String::new()
	});
	let text = with_section(vec![xml_text(&doc, &WORD_RUN, &lists), diagram_text(zip, &rels, &doc)?], "Notes", &notes.join("\n"));
	Ok(with_section(vec![text], "Comments", &listed("comment", &comments).join("\n")))
}

/// These parts of a text and, under this heading, what belongs to it, each on lines of its own.
fn with_section(mut parts: Vec<String>, heading: &str, held: &str) -> String {
	if !held.is_empty() {
		parts.push(format!("{heading}:\n{held}"));
	}
	parts.retain(|part| !part.is_empty());
	parts.join("\n")
}

/// The words of the SmartArt diagrams that `xml`, a slide or a Word document, shows, in that order.
/// It holds only the ids of their parts.
fn diagram_text(zip: &Zip, rels: &[Relationship], xml: &str) -> Result<String, String> {
	let diagrams = rels.iter().filter(|rel| rel.kind.ends_with("/diagramData"));
	let mut shown: Vec<(usize, &str)> = diagrams.filter_map(|rel| Some((xml.find(&format!(r#"r:dm="{}""#, rel.id))?, rel.target.as_str()))).collect();
	shown.sort_unstable();
	let mut lines = Vec::new();
	for (_, part) in shown {
		let points = shown_points(&zip.read_text(part)?.unwrap_or_default());
		lines.extend(points.iter().map(|point| slide_text(point)).filter(|text| !text.is_empty()));
	}
	Ok(lines.join("\n"))
}

/// The main part of a Word file that gives it another name, such as word/document2.xml, and its
/// text. None when the archive names no main part, or names one that is not a Word document (a
/// renamed .pptx).
fn renamed_document(zip: &Zip) -> Result<Option<(String, String)>, String> {
	let Some(main) = relationships(zip, "")?.into_iter().find(|rel| rel.kind.ends_with("/officeDocument")) else { return Ok(None) };
	Ok(zip.read_text(&main.target)?.filter(|xml| xml.contains("<w:document")).map(|xml| (main.target, xml)))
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
		let slide = zip.read_text(part)?.unwrap_or_default();
		let rels = relationships(zip, part)?;
		let notes = match rels.iter().find(|rel| rel.target.contains("/notesSlides/")) {
			// The notes page repeats the slide number as a field: leave it out.
			Some(rel) => slide_text(&FIELD.replace(&zip.read_text(&rel.target)?.unwrap_or_default(), "")),
			None => String::new(),
		};
		texts.push(with_section(vec![format!("--- Slide {} ---", i + 1), slide_text(&slide), diagram_text(zip, &rels, &slide)?], "Notes", &notes));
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

	fn word(body: &str) -> String {
		docx_text(&open(&[("word/document.xml", body)])).unwrap()
	}

	fn slide(body: &str) -> String {
		pptx_text(&open(&[("ppt/presentation.xml", "<p:presentation/>"), ("ppt/slides/slide1.xml", body)])).unwrap().replace("--- Slide 1 ---\n", "")
	}

	#[test]
	fn a_raised_run_reads_as_a_power() {
		let raised = r#"<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>10</w:t></w:r>"#;
		assert_eq!(word(&format!("<w:p><w:r><w:t>2</w:t></w:r>{raised}<w:r><w:t> bytes</w:t></w:r></w:p>")), "2^(10) bytes");
		let water = r#"<w:p><w:r><w:t>H</w:t></w:r><w:r w:rsidR="1"><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t>O</w:t></w:r></w:p>"#;
		assert_eq!(word(water), "H2O");
		let runs = r#"<a:p><a:r><a:rPr baseline="0"/><a:t>10</a:t></a:r><a:r><a:rPr lang="en" baseline="30000"/><a:t>-3</a:t></a:r><a:r><a:rPr lang="en"/><a:t> and a</a:t></a:r><a:r><a:rPr baseline="-25000"/><a:t>n+1</a:t></a:r></a:p>"#;
		assert_eq!(slide(runs), "10^(-3) and a_(n+1)");
	}

	#[test]
	fn only_a_runs_own_look_now_raises_it() {
		let paragraph_mark = r#"<w:p><w:pPr><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:pPr><w:r><w:t>Two</w:t></w:r></w:p>"#;
		assert_eq!(word(paragraph_mark), "Two");
		let was_raised = r#"<w:p><w:r><w:t>x</w:t></w:r><w:r><w:rPr><w:rPrChange w:id="1" w:author="Ada"><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:rPrChange></w:rPr><w:t>2</w:t></w:r></w:p>"#;
		assert_eq!(word(was_raised), "x2");
	}

	/// Content saved as a new form and a fallback.
	fn forms(choice: &str, fallback: &str) -> String {
		format!(r#"<mc:AlternateContent><mc:Choice Requires="wps">{choice}</mc:Choice><mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"#)
	}

	#[test]
	fn a_text_box_is_read_once() {
		let boxed = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
		let page = |body: &str| format!("<w:p>{}{body}{}</w:p>", boxed("A "), boxed(" z"));
		assert_eq!(word(&page(&forms(&boxed("Boxed"), &boxed("Boxed")))), "A Boxed z");
		let nested = forms(&boxed("In"), &boxed("In"));
		let outer = format!("{}{nested}", boxed("Out "));
		assert_eq!(word(&page(&forms(&outer, &outer))), "A Out In z");
		assert_eq!(word(&page(&forms("<w:drawing/>", &boxed("Only here")))), "A Only here z");
		assert_eq!(slide(&forms("<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>", "<a:r><a:t>picture</a:t></a:r>")), "x");
	}

	#[test]
	fn a_text_box_starts_a_line_of_its_own() {
		let words = "<w:r><w:t>Cells divide</w:t></w:r>";
		let boxed = format!("<w:r>{}</w:r>", forms(&line("Key idea"), &line("Key idea")));
		assert_eq!(word(&format!("<w:p>{words}{boxed}</w:p>")), "Cells divide\nKey idea");
		assert_eq!(word(&format!("<w:p>{boxed}{words}</w:p>{}", line("Next"))), "Key idea\nCells divide\nNext");
	}

	#[test]
	fn an_empty_element_may_have_a_space_before_its_slash() {
		let look = r#"<w:pPr><w:tabs><w:tab w:val="left" w:pos="720" /></w:tabs></w:pPr>"#;
		let columns = format!("<w:p>{look}<w:r><w:t>Speed</w:t></w:r><w:r><w:tab /><w:t>12</w:t></w:r><w:r><w:tab/><w:t>30</w:t><w:br /><w:t>km</w:t></w:r></w:p>");
		assert_eq!(word(&columns), "Speed\t12\t30\nkm");
		let equation = "<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>";
		assert_eq!(word(&format!("<w:p><m:oMath /><w:r><w:t>One</w:t></w:r></w:p><w:p>{equation}</w:p>")), "One\nx");
		assert_eq!(slide(&format!("<a:p><m:oMath /><a:r><a:t>One</a:t></a:r></a:p><a:p>{equation}</a:p>")), "One\nx");
		let said = "<w:p><w:r><w:ruby><w:rt /><w:rubyBase><w:r><w:t>漢字</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:ruby><w:rt><w:r><w:t>ほん</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>本</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>";
		assert_eq!(word(said), "漢字本");
	}

	#[test]
	fn an_empty_field_on_a_notes_page_takes_no_words_with_it() {
		let notes = r#"<a:p><a:fld id="{1}" type="datetime" /><a:r><a:t>Say hi</a:t></a:r></a:p><a:p><a:fld id="{2}" type="slidenum"><a:t>1</a:t></a:fld></a:p>"#;
		let zip = open(&[
			("ppt/presentation.xml", "<p:presentation/>"),
			("ppt/slides/slide1.xml", "<a:t>Cells</a:t>"),
			("ppt/slides/_rels/slide1.xml.rels", &rels(&[("rId1", "notesSlide", "../notesSlides/notesSlide1.xml")])),
			("ppt/notesSlides/notesSlide1.xml", notes),
		]);
		assert_eq!(pptx_text(&zip), Ok("--- Slide 1 ---\nCells\nNotes:\nSay hi".to_owned()));
	}

	#[test]
	fn symbols_and_fixed_hyphens_are_read() {
		let body = r#"<w:p><w:r><w:t xml:space="preserve">x </w:t></w:r><w:r><w:sym w:font="Symbol" w:char="F0A3"/></w:r><w:r><w:t xml:space="preserve"> 5, pages 5</w:t><w:noBreakHyphen/><w:t>3</w:t></w:r></w:p>"#;
		assert_eq!(word(body), "x \u{2264} 5, pages 5-3");
	}

	/// A paragraph with one run of words.
	fn line(text: &str) -> String {
		format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
	}

	#[test]
	fn a_moved_paragraph_is_read_only_at_its_new_place() {
		let moved = |mark: &str| format!(r#"<w:p><w:{mark}RangeStart w:id="0" w:name="move1"/><w:{mark} w:id="1" w:author="Ada"><w:r><w:t>Step three</w:t></w:r></w:{mark}><w:{mark}RangeEnd w:id="0"/></w:p>"#);
		assert_eq!(word(&format!("{}{}{}", moved("moveTo"), line("Step one"), moved("moveFrom"))), "Step three\nStep one");
		let empty_mark = r#"<w:p><w:pPr><w:rPr><w:moveFrom w:id="3" w:author="Ada"/></w:rPr></w:pPr><w:r><w:t>Stays</w:t></w:r></w:p>"#;
		assert_eq!(word(&format!("{empty_mark}{}{}", line("Stays too"), moved("moveFrom"))), "Stays\nStays too");
	}

	#[test]
	fn deleted_symbols_and_equations_are_not_read() {
		let del = |held: &str| format!(r#"<w:del w:id="1" w:author="Ada">{held}</w:del>"#);
		let around = |held: &str| word(&format!("<w:p><w:r><w:t>A</w:t></w:r>{held}<w:r><w:t>B</w:t></w:r></w:p>"));
		let symbol = r#"<w:r><w:delText>old </w:delText><w:sym w:font="Symbol" w:char="F0A3"/><w:noBreakHyphen/></w:r>"#;
		assert_eq!(around(&del(symbol)), "AB");
		let run = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
		assert_eq!(around(&del(&format!("<m:oMath>{}</m:oMath>", run("x")))), "AB");
		assert_eq!(around(&format!("<m:oMath>{}{}</m:oMath>", del(&run("x")), run("y"))), "AyB");
		let nested = del(&format!("<m:oMath><m:f><m:fPr><m:ctrlPr>{}</m:ctrlPr></m:fPr><m:num>{}</m:num></m:f></m:oMath>", del("<w:rPr/>"), run("x")));
		assert_eq!(around(&nested), "AB");
		let emptied = format!("<m:oMath><m:f><m:num>{}</m:num><m:den>{}</m:den></m:f></m:oMath>", del(&run("x")), del(&run("y")));
		assert_eq!(around(&emptied), "AB");
		let empty_mark = r#"<w:p><w:pPr><w:rPr><w:del w:id="1" w:author="Ada"/></w:rPr></w:pPr><w:r><w:t>Stays</w:t></w:r></w:p>"#;
		assert_eq!(word(&format!("{empty_mark}{}<w:p>{}</w:p>", line("Stays too"), del(symbol))), "Stays\nStays too");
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

	/// The relationships of a part, each with its id, the end of its type and its target.
	fn rels(listed: &[(&str, &str, &str)]) -> String {
		let one = |(id, kind, target): &(&str, &str, &str)| format!(r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#);
		format!("<Relationships>{}</Relationships>", listed.iter().map(one).collect::<String>())
	}

	/// A diagram's data part with these points, "G1" shown before "Mitosis" although it was made later.
	const CELL_CYCLE: &str = r#"<dgm:dataModel><dgm:ptLst><dgm:pt modelId="0" type="doc"><dgm:t><a:p><a:endParaRPr/></a:p></dgm:t></dgm:pt><dgm:pt modelId="1"><dgm:t><a:p><a:r><a:t>Mito</a:t></a:r><a:r><a:t>sis</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="2"><dgm:t><a:p><a:r><a:t>G1</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst><dgm:cxn modelId="3" srcId="0" destId="1" srcOrd="1"/><dgm:cxn modelId="4" srcId="0" destId="2" srcOrd="0"/></dgm:cxnLst></dgm:dataModel>"#;

	/// A diagram as a slide or a document shows it.
	fn diagram(id: &str) -> String {
		format!(r#"<a:graphicData><dgm:relIds r:dm="{id}" r:lo="rId7" r:qs="rId8" r:cs="rId9"/></a:graphicData>"#)
	}

	#[test]
	fn a_slides_diagram_is_read_before_its_notes() {
		let other = r#"<dgm:ptLst><dgm:pt modelId="1"><dgm:t><a:p><a:r><a:t>First</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst>"#;
		let zip = open(&[
			("ppt/presentation.xml", "<p:presentation/>"),
			("ppt/slides/slide1.xml", &format!("{}{}<a:p><a:r><a:t>The cell cycle</a:t></a:r></a:p>", diagram("rId3"), diagram("rId2"))),
			("ppt/slides/_rels/slide1.xml.rels", &rels(&[("rId1", "notesSlide", "../notesSlides/notesSlide1.xml"), ("rId2", "diagramData", "../diagrams/data1.xml"), ("rId3", "diagramData", "../diagrams/data2.xml")])),
			("ppt/diagrams/data1.xml", CELL_CYCLE),
			("ppt/diagrams/data2.xml", other),
			("ppt/notesSlides/notesSlide1.xml", "<a:t>Say hi</a:t>"),
		]);
		assert_eq!(pptx_text(&zip), Ok("--- Slide 1 ---\nThe cell cycle\nFirst\nG1\nMitosis\nNotes:\nSay hi".to_owned()));
	}

	#[test]
	fn a_word_files_notes_and_diagrams_come_after_its_text() {
		let refer = |kind: &str, id: u32| format!(r#"<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:{kind}Reference w:id="{id}"/></w:r>"#);
		let removed = |held: &str| format!(r#"<w:del w:id="1" w:author="Ada">{held}</w:del>"#);
		let body = format!("<w:document><w:p>{}<w:r><w:t>The treaty</w:t></w:r>{}<w:r><w:t>, later</w:t></w:r>{}{}</w:p>{}{}</w:document>", removed(&refer("footnote", 1)), refer("footnote", 4), refer("footnote", 2), refer("endnote", 2), diagram("rId3"), removed(&diagram("rId4")));
		let note = |kind: &str, id: i32, held: &str| format!(r#"<w:{kind} w:id="{id}"><w:p><w:r><w:{kind}Ref/></w:r>{held}</w:p></w:{kind}>"#);
		let said = |text: &str| format!("<w:r><w:t> {text}</w:t></w:r>");
		let line = r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>"#;
		let footnotes = [line.to_owned(), note("footnote", 1, &said("Gone.")), note("footnote", 2, &said("In Paris.")), note("footnote", 4, &format!("{}{}", said("Signed in 1648."), removed(&said("Old."))))].concat();
		for part in ["word/document.xml", "word/document2.xml"] {
			let zip = open(&[
				("_rels/.rels", &main_part(part)),
				(part, &body),
				(&format!("word/_rels/{}.rels", posix::basename(part)), &rels(&[("rId1", "footnotes", "footnotes.xml"), ("rId2", "endnotes", "endnotes.xml"), ("rId3", "diagramData", "diagrams/data1.xml"), ("rId4", "diagramData", "diagrams/data1.xml")])),
				("word/footnotes.xml", &footnotes),
				("word/endnotes.xml", &note("endnote", 2, &said("See the map."))),
				("word/diagrams/data1.xml", CELL_CYCLE),
			]);
			let want = "The treaty (note 1), later (note 2) (endnote 1)\nG1\nMitosis\nNotes:\n(note 1) Signed in 1648.\n(note 2) In Paris.\n(endnote 1) See the map.";
			assert_eq!(docx_text(&zip), Ok(want.to_owned()), "{part}");
		}
	}

	#[test]
	fn a_word_files_comments_come_last_with_their_authors() {
		let refer = |kind: &str, id: u32| format!(r#"<w:r><w:rPr><w:rStyle w:val="Mark"/></w:rPr><w:{kind}Reference w:id="{id}"/></w:r>"#);
		let said = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
		let around = |held: &str| format!(r#"<w:commentRangeStart w:id="0"/>{held}<w:commentRangeEnd w:id="0"/>"#);
		let removed = format!(r#"<w:del w:id="1" w:author="Ada">{}</w:del>"#, refer("comment", 3));
		let body = format!("<w:p>{}{}{}{}{removed}{}</w:p>", around(&said("The treaty")), refer("comment", 0), said(" was signed"), refer("footnote", 2), refer("comment", 5));
		let comment = |id: u32, author: &str, held: &str| format!(r#"<w:comment w:id="{id}" w:author="{author}" w:initials="A"><w:p><w:r><w:annotationRef/></w:r>{held}</w:p></w:comment>"#);
		let comments = [comment(5, "", &said("By whom?")), comment(3, "Ada", &said("Gone.")), comment(0, "Ada &amp; Bo", &said("Cite a source here.")), comment(9, "Ada", &said("Points to nothing."))].concat();
		let listed = rels(&[("rId1", "commentsExtended", "commentsExtended.xml"), ("rId2", "comments", "comments.xml"), ("rId3", "footnotes", "footnotes.xml")]);
		let footnote = format!(r#"<w:footnotes><w:footnote w:id="2"><w:p>{}</w:p></w:footnote></w:footnotes>"#, said("In 1648."));
		let zip = open(&[
			("word/document.xml", &body),
			("word/_rels/document.xml.rels", &listed),
			("word/comments.xml", &format!("<w:comments>{comments}</w:comments>")),
			("word/commentsExtended.xml", "<w15:commentsEx/>"),
			("word/footnotes.xml", &footnote),
		]);
		let want = "The treaty (comment 1) was signed (note 1) (comment 2)\nNotes:\n(note 1) In 1648.\nComments:\n(comment 1) Ada & Bo: Cite a source here.\n(comment 2) By whom?";
		assert_eq!(docx_text(&zip), Ok(want.to_owned()));
	}

	/// An archive whose last file is packed in a way that does not exist.
	fn open_with_damaged_end(files: &[(&str, &str)]) -> Zip {
		let mut file = text_zip(files);
		let entry = file.windows(4).rposition(|at| at == b"PK\x01\x02").unwrap();
		file[entry + 10] = 99;
		Zip::open(file, NOT_OFFICE).unwrap()
	}

	#[test]
	fn a_word_file_with_damaged_comments_keeps_its_words() {
		let body = r#"<w:p><w:r><w:t>The treaty</w:t></w:r><w:r><w:commentReference w:id="0"/></w:r></w:p>"#;
		let zip = open_with_damaged_end(&[("word/document.xml", body), ("word/_rels/document.xml.rels", &rels(&[("rId1", "comments", "comments.xml")])), ("word/comments.xml", "<w:comments/>")]);
		assert!(zip.read_text("word/comments.xml").is_err());
		assert_eq!(docx_text(&zip), Ok("The treaty (comment 1)".to_owned()));
	}

	/// The text of a Word file with this numbering part and these styles.
	fn numbered(numbering: &str, styles: &str, body: &str) -> String {
		let zip = open(&[
			("word/document.xml", body),
			("word/_rels/document.xml.rels", &rels(&[("rId1", "styles", "styles.xml"), ("rId2", "numbering", "numbering.xml")])),
			("word/styles.xml", styles),
			("word/numbering.xml", numbering),
		]);
		docx_text(&zip).unwrap()
	}

	#[test]
	fn a_word_file_with_a_damaged_numbering_part_keeps_its_words() {
		let zip = open_with_damaged_end(&[
			("word/document.xml", &item(&in_list(1, 0), "Sum")),
			("word/_rels/document.xml.rels", &rels(&[("rId1", "numbering", "numbering.xml")])),
			("word/numbering.xml", "<w:numbering/>"),
		]);
		assert!(zip.read_text("word/numbering.xml").is_err());
		assert_eq!(docx_text(&zip), Ok("Sum".to_owned()));
	}

	fn list_level(at: u32, format: &str, label: &str) -> String {
		format!(r#"<w:lvl w:ilvl="{at}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{label}"/></w:lvl>"#)
	}

	/// What a paragraph says when it stands in a list itself.
	fn in_list(list: u32, level: u32) -> String {
		format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr>"#)
	}

	fn item(look: &str, text: &str) -> String {
		format!(r#"<w:p w:rsidR="00A1"><w:pPr>{look}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
	}

	#[test]
	fn list_numbers_are_read_and_start_again_where_the_file_says() {
		let numbering = format!(
			r#"<w:numbering><w:abstractNum w:abstractNumId="0">{}{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num></w:numbering>"#,
			list_level(0, "decimal", "%1."),
			list_level(1, "lowerLetter", "%2)")
		);
		let body = [
			item(&in_list(1, 0), "Sum"),
			item(&in_list(1, 1), "Even"),
			item(&in_list(1, 1), "Odd"),
			line("Use a pen."),
			item(&in_list(1, 0), "Product"),
			item(&in_list(1, 1), "Zero"),
			line("Part B"),
			item(&in_list(2, 0), "Graph"),
			item(&in_list(1, 0), "Proof"),
		];
		assert_eq!(numbered(&numbering, "", &body.concat()), "1. Sum\na) Even\nb) Odd\nUse a pen.\n2. Product\na) Zero\nPart B\n1. Graph\n2. Proof");
	}

	#[test]
	fn a_style_numbers_its_paragraphs_and_a_paragraph_can_refuse() {
		let legal = list_level(1, "decimal", "%1.%2").replace("<w:lvlText", "<w:isLgl/><w:lvlText");
		let numbering = format!(r#"<w:abstractNum w:abstractNumId="0">{}{legal}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#, list_level(0, "upperRoman", "%1"));
		let styles = format!(
			r#"<w:styles><w:style w:styleId="Heading1"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style><w:style w:styleId="Heading2"><w:pPr>{}</w:pPr></w:style><w:style w:styleId="Question"><w:basedOn w:val="Heading2"/></w:style></w:styles>"#,
			in_list(1, 1)
		);
		let styled = |style: &str, rest: &str| format!(r#"<w:pStyle w:val="{style}"/>{rest}"#);
		let had = format!(r#"<w:pPrChange w:id="1" w:author="Ada"><w:pPr>{}</w:pPr></w:pPrChange>"#, in_list(1, 0));
		let deleted_end = r#"<w:rPr><w:del w:id="2" w:author="Ada"/></w:rPr>"#;
		let empty = |look: &str| format!("<w:p><w:pPr>{look}</w:pPr></w:p>");
		let body = [
			item(&styled("Heading1", ""), "Intro"),
			item(&styled("Heading2", ""), "Terms"),
			item(&styled("Question", ""), "Why"),
			item(&styled("Heading2", &in_list(0, 0)), "Plain"),
			item(&had, "Was in a list"),
			empty(&styled("Heading1", "")),
			empty(&styled("Heading1", deleted_end)),
			item(&styled("Heading1", ""), "End"),
		];
		assert_eq!(numbered(&numbering, &styles, &body.concat()), "I Intro\n1.1 Terms\n1.2 Why\nPlain\nWas in a list\n\nIII End");
	}

	#[test]
	fn a_list_in_a_text_box_is_counted_once() {
		let list = |id: u32, label: &str| format!(r#"<w:abstractNum w:abstractNumId="{id}">{}</w:abstractNum>"#, list_level(0, "decimal", label));
		let numbering = format!(r#"{}{}<w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>"#, list(1, "%1."), list(2, "Step %1:"));
		let boxed = item(&in_list(2, 0), "Boxed");
		let around = format!("<w:p><w:pPr>{}</w:pPr><w:r>{}</w:r><w:r><w:t>Around</w:t></w:r></w:p>", in_list(1, 0), forms(&boxed, &boxed));
		let body = [around, item(&in_list(2, 0), "Next"), item(&in_list(1, 0), "Last")];
		assert_eq!(numbered(&numbering, "", &body.concat()), "Step 1: Boxed\n1. Around\nStep 2: Next\n2. Last");
	}

	#[test]
	fn a_symbol_font_is_read_as_the_signs_it_draws() {
		let run = |fonts: &str, text: &str| format!(r#"<a:r><a:rPr lang="en-US">{fonts}</a:rPr><a:t>{text}</a:t></a:r>"#);
		let (symbol, arrows) = (r#"<a:sym typeface="Symbol" pitchFamily="18"/>"#, r#"<a:sym typeface="Wingdings"/>"#);
		assert_eq!(slide(&format!("<a:p>{}{}{}</a:p>", run("", "DNA "), run(arrows, "à RNA "), run("", "à la"))), "DNA \u{2192} RNA à la");
		assert_eq!(slide(&format!("<a:p>{}{}</a:p>", run(symbol, "\u{b3} 5, angle "), run(symbol, "&#xF061;"))), "\u{2265} 5, angle \u{3b1}");
		assert_eq!(slide(&format!("<a:p>{}</a:p>", run(r#"<a:latin typeface="Symbol"/>"#, "a"))), "\u{3b1}");
		let greek = r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr><w:t>&#xF061;</w:t></w:r><w:r><w:t> cells</w:t></w:r></w:p>"#;
		assert_eq!(word(greek), "\u{3b1} cells");
	}

	#[test]
	fn how_characters_are_said_is_left_out() {
		let ruby = r#"<w:p><w:r><w:ruby><w:rubyPr><w:lid w:val="ja-JP"/></w:rubyPr><w:rt><w:r><w:t>かんじ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>漢字</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:t>です</w:t></w:r></w:p>"#;
		assert_eq!(word(ruby), "漢字です");
	}

	/// A Word table of these cells, each with what it holds.
	fn word_table(rows: &[&[&str]]) -> String {
		let row = |cells: &&[&str]| format!("<w:tr w:rsidR=\"1\">{}</w:tr>", cells.iter().map(|cell| format!("<w:tc><w:tcPr><w:tcW w:w=\"1\"/></w:tcPr>{cell}</w:tc>")).collect::<String>());
		format!("<w:tbl><w:tblPr/>{}</w:tbl>", rows.iter().map(row).collect::<String>())
	}

	#[test]
	fn a_word_table_row_is_one_line_with_its_empty_cells() {
		let (empty, set) = (r#"<w:p w14:paraId="1"/>"#, "<w:p><w:pPr/></w:p>");
		let [week, quiz, due, three, one, four, two, five] = ["Week", "Quiz", "Homework due", "3", "Quiz 1", "4", "HW 2", "5"].map(line);
		let table = word_table(&[&[&week, &quiz, &due], &[&three, &one, empty], &[&four, set, &two], &[&five, empty, set], &[empty, set, empty]]);
		let text = "Week | Quiz | Homework due\n3 | Quiz 1 |\n4 | | HW 2\n5 | |";
		assert_eq!(word(&table), text);
		assert_eq!(word(&format!("{}{table}{}", line("Before"), line("After"))), format!("Before\n{text}\nAfter"));
	}

	#[test]
	fn a_word_table_keeps_merged_cells_in_their_columns() {
		let row = |look: &str, cells: &[(&str, &str)]| {
			let cells: String = cells.iter().map(|(look, text)| format!("<w:tc><w:tcPr>{look}</w:tcPr>{}</w:tc>", if text.is_empty() { "<w:p/>".to_owned() } else { line(text) })).collect();
			format!("<w:tr><w:trPr>{look}</w:trPr>{cells}</w:tr>")
		};
		let was_wide = r#"<w:tcPrChange w:id="1"><w:tcPr><w:gridSpan w:val="3"/></w:tcPr></w:tcPrChange>"#;
		let rows = [
			row("", &[(r#"<w:vMerge w:val="restart"/>"#, "Week 1"), (r#"<w:gridSpan w:val="2"/>"#, "Exam"), (was_wide, "HW")]),
			row("", &[("<w:vMerge/>", ""), ("", "Mon"), ("", "Tue"), ("", "")]),
			row(r#"<w:gridBefore w:val="2"/>"#, &[("", "Wed"), ("", "Thu")]),
			row(r#"<w:ins w:id="2"/>"#, &[("", "New"), ("", "row")]),
			row(r#"<w:del w:id="3"/>"#, &[("", "Old"), ("", "row")]),
		];
		assert_eq!(word(&format!("<w:tbl>{}</w:tbl>", rows.concat())), "Week 1 | Exam | | HW\n| Mon | Tue |\n| | Wed | Thu\nNew | row");
	}

	#[test]
	fn a_word_row_with_more_than_a_line_in_a_cell_keeps_its_lines() {
		let [a, b, c] = ["a", "b", "c"].map(line);
		assert_eq!(word(&word_table(&[&[&a], &["<w:p/>"], &[&b]])), "a\nb");
		assert_eq!(word(&word_table(&[&[&a, "<w:p/>", &format!("{b}{c}")]])), "a\nb\nc");
		let inner = word_table(&[&[&b, "<w:p/>"], &[&c, &c]]);
		assert_eq!(word(&word_table(&[&[&a, &format!("{inner}<w:p/>")]])), "a\nb |\nc | c");
		let boxed = format!("<w:p><w:r><w:t>Around</w:t></w:r><w:r>{}</w:r></w:p>", forms(&inner, &inner));
		assert_eq!(word(&format!("{boxed}{a}")), "Around\nb |\nc | c\n\na");
		assert_eq!(word(&word_table(&[&[&a, &boxed]])), "a\nAround\nb |\nc | c");
		assert_eq!(word("<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cut</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>off</w:t>"), "Cut | off");
	}

	#[test]
	fn a_slide_table_row_is_one_line_with_its_empty_cells() {
		let cell = |look: &str, text: &str| format!("<a:tc{look}><a:txBody><a:bodyPr/><a:p>{}<a:endParaRPr/></a:p></a:txBody><a:tcPr/></a:tc>", if text.is_empty() { String::new() } else { format!("<a:r><a:t>{text}</a:t></a:r>") });
		let row = |cells: &[String]| format!("<a:tr h=\"1\">{}</a:tr>", cells.concat());
		let rows = [
			row(&["Week", "Quiz", "Homework due"].map(|text| cell("", text))),
			row(&["3", "Quiz 1", ""].map(|text| cell("", text))),
			row(&[cell("", "4"), cell("", ""), cell("", "HW 2")]),
			row(&[cell("", "5"), cell(r#" gridSpan="2""#, "Exam"), cell(r#" hMerge="1""#, "")]),
			row(&[cell("", "6"), "<a:tc/>".to_owned(), cell("", "HW 3")]),
		];
		let title = "<a:p><a:r><a:t>Plan</a:t></a:r></a:p>";
		assert_eq!(slide(&format!("{title}<a:tbl>{}</a:tbl>", rows.concat())), "Plan\nWeek | Quiz | Homework due\n3 | Quiz 1 |\n4 | | HW 2\n5 | Exam |\n6 | | HW 3");
		let long = cell("", "One").replace("</a:txBody>", "<a:p><a:r><a:t>Two</a:t></a:r></a:p></a:txBody>");
		assert_eq!(slide(&row(&[long, cell("", "Three")])), "One\nTwo\nThree");
	}

	#[test]
	fn a_mixed_number_reads_as_people_type_it() {
		let half = "<m:oMath><m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath>";
		assert_eq!(word(&format!("<w:p><w:r><w:t>Add 2</w:t></w:r>{half}<w:r><w:t xml:space=\"preserve\"> cups</w:t></w:r></w:p>")), "Add 2 1/2 cups");
		let run = |look: &str, text: &str| format!("<w:r><w:rPr>{look}</w:rPr><w:t>{text}</w:t></w:r>");
		let digits = [run("", "2"), run(r#"<w:vertAlign w:val="superscript"/>"#, "1"), run("", "/"), run(r#"<w:vertAlign w:val="subscript"/>"#, "2")];
		assert_eq!(word(&format!("<w:p>{}</w:p>", digits.concat())), "2 1/2");
		assert_eq!(word(&format!("<w:p>{}</w:p>", run("", "3(1)/(4)"))), "3(1)/(4)", "typed that way");
	}
}
