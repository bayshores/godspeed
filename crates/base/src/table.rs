//! The one rule for writing a table on plain lines, for Word, slides, EPUB and web pages: a row is
//! one line, its cells joined by " | ", and an empty cell keeps its place, so a value never reads as
//! the one of another column. A row that holds more than a value in a cell, as in a table that only
//! lays a page out, stays a line for each paragraph.

/// The most columns a table is read with. Only a damaged or hostile file has more.
const MOST_COLUMNS: usize = 200;

/// A cell as its file holds it.
#[derive(Default)]
pub struct Cell {
	pub text: String,
	/// It holds more than one paragraph with text, or a table of its own.
	pub holds_more: bool,
	/// How many columns and rows it covers. 0 counts as 1.
	pub columns: usize,
	pub rows: usize,
}

/// A table whose rows are read from the top.
#[derive(Default)]
pub struct Table {
	/// How many rows were read.
	row: usize,
	/// For each column, the first row that no cell from above covers.
	free_from: Vec<usize>,
}

impl Table {
	/// The next row on one line, "" when it holds no text. None for a row that stays as it is: one
	/// with a single cell, or with a cell that holds more than a line.
	pub fn row(&mut self, cells: &[Cell]) -> Option<String> {
		let row = self.row;
		self.row += 1;
		let mut places: Vec<String> = Vec::new();
		let mut column = 0;
		for cell in cells {
			while self.free_from.get(column).is_some_and(|free| *free > row) {
				column += 1;
			}
			if column >= MOST_COLUMNS {
				return None;
			}
			// The places that a cell from above or a wide cell before this one covers are empty.
			places.resize(column, String::new());
			places.push(cell.text.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" "));
			let end = column + cell.columns.clamp(1, MOST_COLUMNS);
			if cell.rows > 1 {
				self.free_from.resize(self.free_from.len().max(end), 0);
				self.free_from[column..end].fill(row.saturating_add(cell.rows));
			}
			column = end;
		}
		if places.len() < 2 || cells.iter().any(|cell| cell.holds_more) {
			return None;
		}
		if places.iter().all(String::is_empty) {
			return Some(String::new());
		}
		let line = |(at, text): (usize, &String)| match (at, text.as_str()) {
			(0, first) => first.to_owned(),
			(_, "") => " |".to_owned(),
			(_, text) => format!(" | {text}"),
		};
		Some(places.iter().enumerate().map(line).collect::<String>().trim_start().to_owned())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn cell(text: &str) -> Cell {
		Cell { text: text.to_owned(), ..Cell::default() }
	}

	fn wide(text: &str, columns: usize, rows: usize) -> Cell {
		Cell { text: text.to_owned(), columns, rows, ..Cell::default() }
	}

	fn row(cells: &[Cell]) -> Option<String> {
		Table::default().row(cells)
	}

	#[test]
	fn a_row_is_one_line_and_an_empty_cell_keeps_its_place() {
		assert_eq!(row(&[cell("Week"), cell("Quiz"), cell("Homework due")]).as_deref(), Some("Week | Quiz | Homework due"));
		assert_eq!(row(&[cell("3"), cell(" Quiz 1\n"), cell("")]).as_deref(), Some("3 | Quiz 1 |"));
		assert_eq!(row(&[cell("4"), cell("\n"), cell("HW 2\n\n and 3")]).as_deref(), Some("4 | | HW 2 and 3"));
		assert_eq!(row(&[cell("5"), cell(""), cell("")]).as_deref(), Some("5 | |"));
		assert_eq!(row(&[cell(""), cell(""), cell("x")]).as_deref(), Some("| | x"));
		assert_eq!(row(&[cell(""), cell(" ")]).as_deref(), Some(""));
	}

	#[test]
	fn a_row_of_one_cell_or_with_more_than_a_line_in_a_cell_stays_as_it_is() {
		assert_eq!(row(&[]), None);
		assert_eq!(row(&[wide("Title", 3, 1)]), None);
		assert_eq!(row(&[cell("a"), Cell { text: "b\nc".to_owned(), holds_more: true, ..Cell::default() }]), None);
	}

	#[test]
	fn a_wide_or_tall_cell_keeps_the_next_ones_in_their_column() {
		assert_eq!(row(&[wide("Exam", 2, 1), cell("HW 2")]).as_deref(), Some("Exam | | HW 2"));
		let mut table = Table::default();
		assert_eq!(table.row(&[wide("Week 1", 1, 3), cell("Mon"), wide("Lab", 2, 2)]).as_deref(), Some("Week 1 | Mon | Lab"));
		assert_eq!(table.row(&[cell("Tue"), cell("Quiz")]).as_deref(), Some("| Tue | | | Quiz"));
		assert_eq!(table.row(&[cell("Wed")]).as_deref(), Some("| Wed"));
		assert_eq!(table.row(&[cell("Week 2"), cell("Mon")]).as_deref(), Some("Week 2 | Mon"));
	}

	#[test]
	fn a_table_wider_than_any_real_one_stays_as_it_is() {
		assert_eq!(row(&[wide("a", usize::MAX, usize::MAX), cell("b")]), None);
	}
}
