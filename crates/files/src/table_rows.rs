//! The table rows of a Word document, a slide and a book, followed as the reader passes their tags.
//! Which row becomes one line is the rule of `gs_base::table`; any other keeps its lines.

use gs_base::html_attr::attr;
use gs_base::raised::RunText;
use gs_base::table::{Cell, Table};

use crate::word_lists::{number_in, tags, without_old_look};

/// A row that is still open.
#[derive(Default)]
struct OpenRow {
	cells: Vec<Cell>,
	cell: Option<Cell>,
	/// How many paragraphs with text the open cell holds so far.
	paragraphs: usize,
	/// The open paragraph has text.
	in_words: bool,
	/// It holds text outside its cells, which a line of cells would lose.
	has_loose_words: bool,
}

impl OpenRow {
	fn words(&mut self) {
		if self.cell.is_some() {
			self.in_words = true;
		} else {
			self.has_loose_words = true;
		}
	}

	fn end_paragraph(&mut self) {
		self.paragraphs += usize::from(std::mem::take(&mut self.in_words));
	}

	/// A table starts inside this row.
	fn holds_table(&mut self) {
		match &mut self.cell {
			Some(cell) => cell.holds_more = true,
			None => self.has_loose_words = true,
		}
	}

	fn end_cell(&mut self, text: &str) {
		self.end_paragraph();
		let paragraphs = std::mem::take(&mut self.paragraphs);
		if let Some(cell) = self.cell.take() {
			self.cells.push(Cell { text: text.to_owned(), holds_more: cell.holds_more || paragraphs > 1, ..cell });
		}
	}

	/// The row on one line, None when it keeps its lines.
	fn line(&self, table: &mut Table) -> Option<String> {
		table.row(&self.cells).filter(|_| !self.has_loose_words)
	}
}

#[derive(Default)]
struct OfficeRow {
	row: OpenRow,
	/// The text before the row.
	before: RunText,
	/// The row's text so far, a line for each paragraph.
	lines: String,
	/// A tracked change deleted it.
	is_deleted: bool,
}

/// The open rows of a Word document or a slide. A cell may hold a table, also one in a text box.
#[derive(Default)]
pub(crate) struct OfficeRows {
	open: Vec<OfficeRow>,
}

impl OfficeRows {
	/// A row (`w:tr`, `a:tr`) or a cell (`w:tc`, `a:tc`) starts. `out` is the text so far.
	pub(crate) fn start(&mut self, element: &str, out: &mut RunText) {
		if element.ends_with("tr") {
			if let Some(outer) = self.open.last_mut() {
				outer.row.holds_table();
			}
			self.open.push(OfficeRow { before: std::mem::take(out), ..OfficeRow::default() });
		} else if let Some(open) = self.open.last_mut() {
			open.lines.push_str(&out.finish());
			open.row.cell = Some(Cell::default());
		}
	}

	/// How a Word row or cell is set: its `w:trPr` or `w:tcPr`. A slide needs none, because it holds
	/// a cell of its own for each place that a wide or tall one covers. So does Word below a tall one.
	pub(crate) fn look(&mut self, xml: &str) {
		let Some(open) = self.open.last_mut() else { return };
		let now = without_old_look(xml);
		open.is_deleted |= tags(now, "w:del").next().is_some();
		if let Some(columns) = number_in(now, "w:gridBefore").filter(|columns| *columns > 0) {
			open.row.cells.push(Cell { columns: columns as usize, ..Cell::default() });
		}
		if let (Some(cell), Some(columns)) = (&mut open.row.cell, number_in(now, "w:gridSpan")) {
			cell.columns = columns as usize;
		}
	}

	pub(crate) fn words(&mut self) {
		if let Some(open) = self.open.last_mut() {
			open.row.words();
		}
	}

	pub(crate) fn end_paragraph(&mut self) {
		if let Some(open) = self.open.last_mut() {
			open.row.end_paragraph();
		}
	}

	/// A row or a cell ends. A row takes its place in `out`.
	pub(crate) fn end(&mut self, element: &str, out: &mut RunText) {
		let Some(mut open) = self.open.pop() else { return };
		let text = out.finish();
		open.row.end_cell(&text);
		open.lines.push_str(&text);
		if !element.ends_with("tr") {
			self.open.push(open);
			return;
		}
		*out = open.before;
		let text = match open.row.line(&mut Table::default()) {
			_ if open.is_deleted => String::new(),
			Some(line) if line.is_empty() => line,
			Some(line) => line + "\n",
			None => open.lines,
		};
		if !text.is_empty() && out.last().is_some_and(|c| c != '\n') {
			out.push(None, "\n");
		}
		out.push(None, &text);
	}

	/// Ends the rows that a damaged file left open.
	pub(crate) fn finish(&mut self, out: &mut RunText) {
		while !self.open.is_empty() {
			self.end("tr", out);
		}
	}
}

/// A row of a book's table, whose text is already lines of the section.
struct BookRow {
	row: OpenRow,
	/// Where in the section's lines the row and its last cell start.
	from: usize,
	cell_from: usize,
}

/// The open tables of a book's section, the innermost last, each with its open row.
#[derive(Default)]
pub(crate) struct BookTables {
	open: Vec<(Table, Option<BookRow>)>,
}

impl BookTables {
	fn row(&mut self) -> Option<&mut BookRow> {
		self.open.last_mut()?.1.as_mut()
	}

	/// A tag that starts and ends a line, without its angle brackets. `lines` holds the text before it.
	pub(crate) fn tag(&mut self, name: &str, tag: &str, lines: &mut Vec<String>) {
		let (closes, is_empty) = (tag.starts_with('/'), tag.ends_with('/'));
		match name {
			"table" if closes => {
				self.end_row(lines);
				self.open.pop();
			}
			"table" if !is_empty => {
				if let Some(outer) = self.row() {
					outer.row.holds_table();
				}
				self.open.push(Default::default());
			}
			"tr" => {
				self.end_row(lines);
				if let Some((_, row)) = self.open.last_mut().filter(|_| !closes && !is_empty) {
					*row = Some(BookRow { row: OpenRow::default(), from: lines.len(), cell_from: lines.len() });
				}
			}
			"td" | "th" => {
				self.end_cell(lines);
				if let Some(open) = self.row().filter(|_| !closes) {
					let covers = |name: &str| attr(tag, name).and_then(|count| count.trim().parse().ok()).unwrap_or(1);
					open.row.cell = Some(Cell { columns: covers("colspan"), rows: covers("rowspan"), ..Cell::default() });
					open.cell_from = lines.len();
				}
				if is_empty {
					self.end_cell(lines);
				}
			}
			_ => {}
		}
	}

	pub(crate) fn words(&mut self) {
		if let Some(open) = self.row() {
			open.row.words();
		}
	}

	pub(crate) fn end_paragraph(&mut self) {
		if let Some(open) = self.row() {
			open.row.end_paragraph();
		}
	}

	fn end_cell(&mut self, lines: &[String]) {
		if let Some(open) = self.row() {
			open.row.end_cell(&lines[open.cell_from..].join("\n"));
		}
	}

	fn end_row(&mut self, lines: &mut Vec<String>) {
		self.end_cell(lines);
		let Some((table, row)) = self.open.last_mut() else { return };
		let Some(open) = row.take() else { return };
		if let Some(line) = open.row.line(table) {
			lines.truncate(open.from);
			lines.extend(Some(line).filter(|line| !line.is_empty()));
		}
	}
}
