//! Finds one printed problem in a PDF: the piece of its page from the problem's first words to
//! where the next thing starts, going on over the following pages when it does not end on its own.

use std::path::Path;

use gs_json::lone::from_utf16;
use pdfium_render::prelude::{PdfDocument, PdfPage, PdfRect, PdfRenderConfig};

use crate::open::{page, page_count, page_size};
use crate::render::PageCrop;
use crate::text::{NEWLINE, QuoteBox, line_boxes, page_units};
use crate::worker::Pdf;

/// The pages a piece may run over.
pub const MAX_PAGES: u32 = 4;
/// Pixels across a page when it is looked at for what is printed where.
const LOOK_WIDTH: f64 = 480.0;
/// A channel under this is print.
const PRINT: u8 = 235;
/// Air kept around a piece, as a share of the page's width or height.
const PAD: f64 = 0.012;
/// Rows of print this close, as a share of the page's height, are one block.
const BLOCK_GAP: f64 = 0.04;
/// A page number or a running head is a block no taller than this.
const FOLIO: f64 = 0.03;
/// A running head ends above this share of the page. The words of a page with inch margins do not.
const HEAD: f64 = 0.09;
/// A page number starts below this share of the page.
const FOOT: f64 = 0.88;

/// The part of a piece that lies on one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiecePart {
	pub page: u32,
	pub crop: PageCrop,
	/// The whole page's width over its height.
	pub aspect: f64,
}

/// Where one labelled part of a problem starts: `y` is a fraction of its page from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceLabel {
	pub label: String,
	pub page: u32,
	pub y: f64,
}

/// A printed problem: where it is, and its words as the file has them.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
	pub parts: Vec<PiecePart>,
	pub text: String,
	/// Its parts in order, as it labels them (`a`, `b` for "(a)", "(b)"); none when it has none, or
	/// when the labels found may not be all of them.
	pub labels: Vec<PieceLabel>,
	/// Where the piece starts on a page that is shown whole, because its columns can't be cut.
	pub mark: Option<QuoteBox>,
	/// The first lines of the page after it, when nothing says where the piece ends: it may go on
	/// there.
	pub goes_on: Vec<String>,
}

/// What looking for a piece gave.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
	Piece(Piece),
	/// The page has no words to speak of (a scan), so nothing can be looked for on it: it and the
	/// pages after it up to the end page, each whole.
	Scan { parts: Vec<PiecePart> },
	/// The first words do not give one place on the page. `absent` when they are not on it at all;
	/// `lines` are the page's own, to quote from.
	Missing { lines: Vec<String>, absent: bool },
}

/// Where the words that follow a problem are in a page's text, from an offset on.
type FindEnd = fn(&str, &str, usize) -> Option<(usize, usize)>;

/// How words are looked for in a page's text, as UTF-16 offsets.
pub struct FindWords {
	/// Every place a problem's first words may start; only a single one is taken.
	pub starts: fn(&str, &str) -> Vec<(usize, usize)>,
	/// Where the words that follow the problem are, from an offset on.
	pub end: FindEnd,
}

/// A page with fewer characters than this is a scan: what text it has is stray marks.
const SCAN_UNITS: usize = 20;
/// The lines of a page handed back when the first words miss.
const MISSING_LINES: usize = 40;
/// The lines handed back of a page a piece may go on over.
const NEXT_LINES: usize = 3;
/// How much of a line handed back is kept.
const LINE_CHARS: usize = 60;

fn first_lines<'a>(lines: impl Iterator<Item = &'a str>, most: usize) -> Vec<String> {
	lines.take(most).map(|line| line.chars().take(LINE_CHARS).collect()).collect()
}

/// Where a page has print: each pixel row of a small rendering, and the sides of all of it.
struct Look {
	rows: Vec<bool>,
	left: f64,
	right: f64,
}

impl Look {
	fn at(page: &PdfPage) -> Result<Look, String> {
		let (points_w, points_h) = page_size(page);
		let height = (LOOK_WIDTH * points_h / points_w.max(1.0)).ceil().clamp(1.0, LOOK_WIDTH * 8.0);
		let config = PdfRenderConfig::new().set_target_size(LOOK_WIDTH as i32, height as i32);
		let image = page.render_with_config(&config).and_then(|bitmap| bitmap.as_image()).map_err(|e| format!("The page could not be rendered: {e}"))?.to_rgb8();
		let (mut rows, mut left, mut right) = (vec![false; image.height() as usize], image.width(), 0);
		for (x, y, pixel) in image.enumerate_pixels() {
			if pixel.0.iter().any(|&c| c < PRINT) {
				rows[y as usize] = true;
				(left, right) = (left.min(x), right.max(x + 1));
			}
		}
		let width = f64::from(image.width());
		let (left, right) = if left < right { (f64::from(left) / width, f64::from(right) / width) } else { (0.0, 1.0) };
		Ok(Look { rows, left: (left - PAD).max(0.0), right: (right + PAD).min(1.0) })
	}

	/// The blocks of print between two rows: printed rows with no more than `BLOCK_GAP` between them.
	fn blocks(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
		let mut blocks: Vec<(usize, usize)> = Vec::new();
		for y in (from..to).filter(|&y| self.rows[y]) {
			match blocks.last_mut().filter(|block| ((y - block.1) as f64) < BLOCK_GAP * self.rows.len() as f64) {
				Some(block) => block.1 = y + 1,
				None => blocks.push((y, y + 1)),
			}
		}
		blocks
	}

	/// The row at `y`, a fraction of the page. The row a cut runs through holds the first print of
	/// what comes next.
	fn row(&self, y: f64) -> usize {
		((y * self.rows.len() as f64).floor() as usize).min(self.rows.len())
	}

	/// Whether the line of words that starts at `y` is in `block`. A line's box starts a little
	/// above its print.
	fn holds(&self, block: (usize, usize), y: f64) -> bool {
		let y = y * self.rows.len() as f64;
		y > block.0 as f64 - PAD * self.rows.len() as f64 && y < block.1 as f64
	}

	/// The running head and the page number: a short block in the page's outer margin that labels no
	/// part and is not at `known`, where the problem or the next thing starts.
	fn folios(&self, lines: &[Line], known: &[f64]) -> Vec<(usize, usize)> {
		let height = self.rows.len() as f64;
		let above = self.blocks(0, self.row(known.iter().copied().fold(1.0, f64::min)));
		let below = self.blocks(self.row(known.iter().copied().fold(0.0, f64::max)), self.rows.len());
		let head = above.first().filter(|block| block.1 as f64 <= HEAD * height);
		// After a known line, the first block is that line's own.
		let foot = below.get(usize::from(!known.is_empty())..).and_then(|rest| rest.last()).filter(|block| block.0 as f64 >= FOOT * height);
		let folio = |block: &&(usize, usize)| {
			(block.1 - block.0) as f64 <= FOLIO * height && !lines.iter().any(|(line, _, y)| self.holds(**block, *y) && label_of(line).is_some())
		};
		head.into_iter().chain(foot).filter(folio).copied().collect()
	}

	/// What this page has of a problem whose words on it are `lines`: the crop that holds it, None
	/// when nothing of it is printed here, and its lines, both without the running head and the page
	/// number. `start` is the problem's first line when it starts here, and `end` is where the next
	/// thing starts. The crop is the whole page when a line lies outside the two: the page has
	/// columns, which a cut across can't follow.
	fn share(mut self, mut lines: Vec<Line>, start: Option<QuoteBox>, end: Option<f64>) -> (Option<PageCrop>, Vec<Line>) {
		let known: Vec<f64> = start.map(|start| start.y).into_iter().chain(end).collect();
		let folios = self.folios(&lines, &known);
		lines.retain(|(_, _, y)| !folios.iter().any(|&block| self.holds(block, *y)));
		for (from, to) in folios {
			self.rows[from..to].fill(false);
		}
		let bottom = end.unwrap_or(1.0);
		// A raised letter on the first line can be a line of its own, a little above it.
		let top = start.map_or(0.0, |start| start.y - start.h);
		if lines.iter().any(|(_, _, y)| *y < top || *y >= bottom) {
			return (Some(PageCrop::WHOLE), lines);
		}
		(self.crop(start.map_or(0.0, |start| start.y), bottom), lines)
	}

	/// The crop that holds the print between `top` and `bottom` (fractions of the page), None when
	/// there is none.
	fn crop(&self, top: f64, bottom: f64) -> Option<PageCrop> {
		let height = self.rows.len() as f64;
		let last = self.row(bottom);
		let mut printed = (self.row(top)..last).filter(|&y| self.rows[y]);
		let first = printed.next()?;
		let end = printed.next_back().unwrap_or(first) + 1;
		Some(PageCrop {
			left: self.left,
			right: self.right,
			top: (first as f64 / height - PAD).max(0.0),
			bottom: (end as f64 / height + PAD).min(last as f64 / height),
		})
	}
}

fn aspect_of(page: &PdfPage) -> f64 {
	let (width, height) = page_size(page);
	width / height.max(1.0)
}

/// The pages from `number` to `end_page`, or without it that one page, each whole.
fn whole_pages(doc: &PdfDocument, number: u32, end_page: Option<u32>) -> Result<Vec<PiecePart>, String> {
	let last = end_page.unwrap_or(number).min(number + MAX_PAGES - 1).min(page_count(doc));
	(number..=last).map(|at| Ok(PiecePart { page: at, crop: PageCrop::WHOLE, aspect: aspect_of(&page(doc, at)?) })).collect()
}

/// A line of a page's words, the page, and where on it the line starts.
type Line = (String, u32, f64);

/// How a line labels a part, and the label inside it: "(a)", "a)" or "a.".
#[derive(Clone, Copy, PartialEq)]
enum LabelStyle {
	Paren,
	Close,
	Dot,
}

fn label_of(line: &str) -> Option<(LabelStyle, &str)> {
	let line = line.trim_start();
	let (style, rest) = match line.strip_prefix('(') {
		Some(rest) => (Some(LabelStyle::Paren), rest),
		None => (None, line),
	};
	let end = rest.find(|c: char| !c.is_ascii_alphanumeric())?;
	let (label, after) = rest.split_at(end);
	if label.is_empty() || label.len() > 4 {
		return None;
	}
	let style = match (style, after.chars().next()?) {
		(Some(paren), ')') => paren,
		(None, ')') => LabelStyle::Close,
		// "3." also numbers a step of an algorithm, so only a letter with a dot labels a part.
		(None, '.') if after[1..].starts_with(' ') && label.chars().all(|c| c.is_ascii_alphabetic()) => LabelStyle::Dot,
		_ => return None,
	};
	Some((style, label))
}

/// The letters taken for a part where a letter could also be a variable, such as n or t.
const PART_LETTERS: std::ops::RangeInclusive<char> = 'a'..='h';
const ROMAN: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];

/// The lines that label a problem's parts: the first way of labelling (in brackets before a
/// closing bracket before a dot; letters before roman numerals before numbers) that runs in order
/// from its first label over two or more lines. None when a line after the first, which can hold
/// the problem's own number, has a label outside that run: the run can be a list inside a part.
fn part_labels(lines: &[Line]) -> Vec<PieceLabel> {
	let orders: [&dyn Fn(usize) -> Option<String>; 3] =
		[&|n| (b'a'..=b'z').nth(n).map(|letter| char::from(letter).to_string()), &|n| ROMAN.get(n).map(|r| (*r).to_owned()), &|n| Some((n + 1).to_string())];
	for style in [LabelStyle::Paren, LabelStyle::Close, LabelStyle::Dot] {
		for order in orders {
			let mut found = Vec::new();
			for (line, page, y) in lines {
				let Some(next) = order(found.len()) else { break };
				if label_of(line).is_some_and(|(its, label)| its == style && label.eq_ignore_ascii_case(&next)) {
					found.push(PieceLabel { label: next, page: *page, y: *y });
				}
			}
			if found.len() >= 2 {
				let in_run = |label: &str| found.iter().any(|part: &PieceLabel| part.label.eq_ignore_ascii_case(label));
				let whole = lines.iter().skip(1).filter_map(|(line, ..)| label_of(line)).all(|(_, label)| in_run(label));
				return if whole { found } else { Vec::new() };
			}
		}
	}
	Vec::new()
}

/// Each line of the page's text from `from` to `to`, with where it starts on the page.
fn lines_of(page: &PdfPage, number: u32, text: &[u16], boxes: &[Option<PdfRect>], from: usize, to: usize) -> Vec<Line> {
	let mut lines = Vec::new();
	let mut start = from;
	for at in from..=to {
		if at < to && text[at] != NEWLINE {
			continue;
		}
		if let Some(first) = line_boxes(page, boxes, text, start, at).into_iter().next() {
			lines.push((from_utf16(&text[start..at]), number, first.y));
		}
		start = at + 1;
	}
	lines
}

impl Pdf {
	/// The piece of `file` that starts at the words `starts` on page `number` and ends before the
	/// words `ends`, looked for after it on that page and then on the next ones; without them, or
	/// when they are not found, it ends with page `end_page`, or else with its first page. A scan is
	/// shown from page `number` to `end_page`.
	pub async fn find_piece(&self, file: &Path, number: u32, starts: String, ends: Option<String>, end_page: Option<u32>, find: FindWords) -> Result<Found, String> {
		self.run_doc(file, move |doc| {
			let first = page(doc, number)?;
			let (text, boxes) = page_units(&first)?;
			let whole = from_utf16(&text);
			if whole.chars().filter(|c| !c.is_whitespace()).count() < SCAN_UNITS {
				return Ok(Found::Scan { parts: whole_pages(doc, number, end_page)? });
			}
			let missing = |absent: bool| Found::Missing { lines: first_lines(whole.lines(), MISSING_LINES), absent };
			let (s0, s1) = match (find.starts)(&whole, &starts).as_slice() {
				&[place] => place,
				places => return Ok(missing(places.is_empty())),
			};
			let Some(start) = line_boxes(&first, &boxes, &text, s0, s1).into_iter().next() else { return Ok(missing(false)) };
			let end_here = ends.as_deref().and_then(|ends| end_on(&first, &text, &boxes, ends, s1, find.end));
			let upto = end_here.map_or(text.len(), |(upto, _)| upto);
			let own = lines_of(&first, number, &text, &boxes, s0, upto);
			let (crop, mut lines) = Look::at(&first)?.share(own, Some(start), end_here.map(|(_, y)| y));
			// Nothing between the two starts: they stand side by side in columns.
			let crop = crop.unwrap_or(PageCrop::WHOLE);
			let mut parts = vec![PiecePart { page: number, crop, aspect: aspect_of(&first) }];
			let more = if end_here.is_none() { run_on(doc, number, ends.as_deref(), end_page, find.end)? } else { RunOn::default() };
			parts.extend(more.parts);
			lines.extend(more.lines);
			let said: Vec<&str> = lines.iter().map(|(line, _, _)| line.as_str()).collect();
			let text = said.join("\n").trim_end().to_owned();
			Ok(Found::Piece(Piece { parts, text, labels: part_labels(&lines), mark: (crop == PageCrop::WHOLE).then_some(start), goes_on: more.goes_on }))
		})
		.await
	}
}

/// Where the words that follow a problem are on a page, looked for from an offset on: the offset
/// where the problem's own words stop, and how far down the page the next thing starts.
fn end_on(page: &PdfPage, text: &[u16], boxes: &[Option<PdfRect>], ends: &str, from: usize, find_end: FindEnd) -> Option<(usize, f64)> {
	let (e0, e1) = find_end(&from_utf16(text), ends, from)?;
	let row = text[from..e0].iter().rposition(|&unit| unit == NEWLINE).map_or(from, |at| from + at + 1);
	let next = if numbers_the_next(&from_utf16(&text[row..e0])) { row } else { e0 };
	Some((next, line_boxes(page, boxes, text, next, e1).into_iter().next()?.y))
}

/// Whether what a line holds before the next problem's words is that problem's own number: "3.",
/// "Problem 4.", "Exercise 4b", "4. (10 points)", "1(b)" or "(b)". Any other words are the end of
/// the problem before it.
fn numbers_the_next(before: &str) -> bool {
	let before = before.trim();
	if let Some((number, part)) = before.strip_suffix(')').and_then(|rest| rest.split_once('('))
		&& names_a_part(part)
		&& number.chars().all(|c| c.is_ascii_digit() || c == '.')
	{
		return true;
	}
	let group = before.find(['(', '[']).filter(|&at| at > 0 && before[at..].find([')', ']']) == Some(before.len() - at - 1));
	let label = &before[..group.unwrap_or(before.len())];
	match label.split_whitespace().collect::<Vec<_>>().as_slice() {
		// "3 (mod 5)" ends a sentence, so a number before brackets needs its own closing mark.
		[number] => number.contains(|c: char| c.is_ascii_digit()) && (group.is_none() || number.ends_with(['.', ':', ')'])),
		[word, number] => {
			let number = number.trim_end_matches(['.', ':', ')']);
			let digits = number.strip_suffix(|c: char| PART_LETTERS.contains(&c)).unwrap_or(number);
			word.starts_with(char::is_uppercase)
				&& word.chars().all(char::is_alphabetic)
				&& digits.starts_with(|c: char| c.is_ascii_digit())
				&& digits.ends_with(|c: char| c.is_ascii_digit())
				&& digits.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | ')'))
		}
		_ => false,
	}
}

/// Whether what brackets hold is a part's label, "b" or "ii". "x" is not: after a number it is
/// far more often a variable than part ten.
fn names_a_part(label: &str) -> bool {
	label != "x" && (ROMAN.contains(&label) || label.parse().is_ok_and(|letter: char| PART_LETTERS.contains(&letter)))
}

/// What a piece has on the pages after its first.
#[derive(Default)]
struct RunOn {
	parts: Vec<PiecePart>,
	lines: Vec<Line>,
	/// `Piece::goes_on`.
	goes_on: Vec<String>,
}

/// The rest of a piece on the pages after `number`: up to the words `ends`, or when they are on none
/// of the pages a piece may run over, up to the end of `end_page`. Without that page either, only
/// the lines the next page starts with.
fn run_on(doc: &PdfDocument, number: u32, ends: Option<&str>, end_page: Option<u32>, find_end: FindEnd) -> Result<RunOn, String> {
	let wanted = if ends.is_some() { u32::MAX } else { end_page.unwrap_or(number + 1) };
	let last = wanted.min(number + MAX_PAGES - 1).min(page_count(doc));
	let mut pages = Vec::new();
	let mut ended = false;
	for next in number + 1..=last {
		let page = page(doc, next)?;
		let (text, boxes) = page_units(&page)?;
		let end = ends.and_then(|ends| end_on(&page, &text, &boxes, ends, 0, find_end));
		let own = lines_of(&page, next, &text, &boxes, 0, end.map_or(text.len(), |(upto, _)| upto));
		let (crop, own) = Look::at(&page)?.share(own, None, end.map(|(_, y)| y));
		pages.push((crop.map(|crop| PiecePart { page: next, crop, aspect: aspect_of(&page) }), own));
		ended = end.is_some();
		if ended {
			break;
		}
	}
	if !ended {
		let Some(end_page) = end_page else {
			let next = pages.first().into_iter().flat_map(|(_, lines)| lines).map(|(line, _, _)| line.as_str());
			return Ok(RunOn { goes_on: first_lines(next, NEXT_LINES), ..RunOn::default() });
		};
		pages.truncate(end_page.saturating_sub(number) as usize);
	}
	let (parts, lines): (Vec<_>, Vec<_>) = pages.into_iter().unzip();
	Ok(RunOn { parts: parts.into_iter().flatten().collect(), lines: lines.into_iter().flatten().collect(), goes_on: Vec::new() })
}

#[cfg(test)]
mod tests {
	use super::*;

	fn labels(lines: &[&str]) -> Vec<String> {
		let lines: Vec<(String, u32, f64)> = lines.iter().enumerate().map(|(i, line)| ((*line).to_owned(), 1, i as f64 / 100.0)).collect();
		part_labels(&lines).into_iter().map(|l| l.label).collect()
	}

	#[test]
	fn parts_are_the_lines_labelled_in_order() {
		assert_eq!(labels(&["3. Dominos is a game", "(a) What is", "with f(b) inside", "(b) What", "  (c) And"]), ["a", "b", "c"]);
		assert_eq!(labels(&["1. lo = 0", "2. hi = n", "a) first", "b) second"]), ["a", "b"], "numbered steps are not parts");
		assert_eq!(labels(&["(i) one", "(ii) two", "(iii) three"]), ["i", "ii", "iii"]);
		assert_eq!(labels(&["(1) one", "(2) two"]), ["1", "2"]);
		assert_eq!(labels(&["a. one", "b. two"]), ["a", "b"]);
		assert_eq!(labels(&["(a) the only part", "(c) out of order"]), Vec::<String>::new());
		assert_eq!(labels(&["A plain problem.", "No parts here."]), Vec::<String>::new());
	}

	#[test]
	fn a_list_that_may_not_be_all_the_parts_gives_no_labels() {
		let inner_lists: [&[&str]; 4] = [
			&["1. (a) Show", "(i) r", "(ii) s", "(b) Find"],
			&["1. (a) Show", "i. r", "ii. s", "(b) Find"],
			&["a. Show", "(i) r", "(ii) s", "b. Find"],
			&["(i) one", "(ii) two", "(a) three", "(b) four"],
		];
		for lines in inner_lists {
			assert_eq!(labels(lines), Vec::<String>::new(), "{lines:?}");
		}
		assert_eq!(labels(&["(2) A problem", "(a) one", "(b) two"]), ["a", "b"], "the problem's own number is no part");
		let numbered = |count: usize| labels(&(1..=count).map(|n| format!("({n}) a sum")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
		assert_eq!((numbered(26).len(), numbered(30).len()), (26, 30));
		assert_eq!(labels(&["(i) 1", "(ii) 2", "(iii) 3", "(iv) 4", "(v) 5", "(vi) 6", "(vii) 7", "(viii) 8", "(ix) 9", "(x) 10", "(xi) 11", "(xii) 12"]), Vec::<String>::new());
	}

	#[test]
	fn a_problems_number_is_told_from_the_words_that_end_the_one_before() {
		for number in ["2. ", "(2) ", "Q4: ", "Problem 4. ", "Problem 4 ", "Exercise 2.3 ", "4. (10 points) ", "Problem 4: [10 pts] ", "Problem 4 (10 points) ", "1(b) ", "2.3(ii) ", "(b) ", "(iv) ", "Exercise 4b ", "Problem 1a. "] {
			assert!(numbers_the_next(number), "{number:?} numbers the next problem");
		}
		for words in ["", "Show that ", "so x = 3. ", "at most 3. ", "is 3 (mod 5) ", "3 (mod 5) ", "for f(3) ", "See Problem 4. ", "Problem 4. (a) and (b) ", "(a) and (b) ", "3(x) ", "3 (b) ", "(n) ", "Let 4n ", "Exercise b "] {
			assert!(!numbers_the_next(words), "{words:?} ends the problem before");
		}
	}
}
