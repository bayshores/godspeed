//! Drawing under the terminal's own scrollback: the chat scrolls in the terminal's history, and a
//! few rows kept under it are erased and drawn again around every write. It returns what to write,
//! so it is tested without a terminal.

use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};

use crate::terminal::out::ansi;

/// The rows kept under the chat, as last drawn.
#[derive(Debug, Default)]
pub(super) struct Screen {
	/// How many rows are drawn, 0 before the first drawing.
	drawn_rows: usize,
	/// The row the cursor was left on, counted from the first drawn row.
	cursor_row: usize,
}

/// A raw terminal does not go back to the first column at a line feed, so it is told to.
fn raw(text: &str) -> String {
	text.replace("\r\n", "\n").replace('\n', "\r\n")
}

impl Screen {
	/// Prints `text`, whole lines, into the scrollback and draws `lines` under it, with the cursor at
	/// `row`, `col` within them. It is one synchronized update: a terminal that knows the two codes
	/// shows it only once it is all drawn, and one that does not ignores them.
	pub(super) fn update(&mut self, text: &str, lines: &[String], (row, col): (usize, usize)) -> String {
		let erase = self.erase();
		let out = raw(&format!("{erase}{text}{}", self.paint(lines, row, col)));
		if out.is_empty() {
			return out;
		}
		format!("{}{out}{}", ansi(BeginSynchronizedUpdate), ansi(EndSynchronizedUpdate))
	}

	/// Moves to the first drawn row and clears from there down.
	fn erase(&mut self) -> String {
		if std::mem::take(&mut self.drawn_rows) == 0 {
			return String::new();
		}
		let up = if self.cursor_row > 0 { format!("\u{1b}[{}A", self.cursor_row) } else { String::new() };
		format!("\r{up}\u{1b}[J")
	}

	/// Draws the rows and leaves the cursor in them.
	fn paint(&mut self, lines: &[String], row: usize, col: usize) -> String {
		if lines.is_empty() {
			return String::new();
		}
		let row = row.min(lines.len() - 1);
		(self.drawn_rows, self.cursor_row) = (lines.len(), row);
		let back = lines.len() - 1 - row;
		let up = if back > 0 { format!("\u{1b}[{back}A") } else { String::new() };
		let right = if col > 0 { format!("\u{1b}[{col}C") } else { String::new() };
		format!("{}\r{up}{right}", lines.join("\n"))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn lines(rows: &[&str]) -> Vec<String> {
		rows.iter().map(|row| (*row).to_owned()).collect()
	}

	/// One synchronized update holding `out`.
	fn synced(out: &str) -> String {
		format!("\u{1b}[?2026h{out}\u{1b}[?2026l")
	}

	#[test]
	fn the_rows_are_drawn_under_the_chat_and_the_cursor_sits_in_the_input() {
		let mut screen = Screen::default();
		assert_eq!(screen.update("", &lines(&["rule", "> hi", "rule"]), (1, 4)), synced("rule\r\n> hi\r\nrule\r\u{1b}[1A\u{1b}[4C"));
	}

	#[test]
	fn new_lines_of_the_chat_go_above_the_rows_and_fewer_rows_leave_nothing_behind() {
		let mut screen = Screen::default();
		screen.update("", &lines(&["rule", "> ", "rule"]), (1, 2));
		assert_eq!(screen.update("hello\n", &lines(&["rule", "> ", "rule"]), (1, 2)), synced("\r\u{1b}[1A\u{1b}[Jhello\r\nrule\r\n> \r\nrule\r\u{1b}[1A\u{1b}[2C"), "up to the first row, cleared down, the line, the rows again");
		assert_eq!(screen.update("", &lines(&["> "]), (0, 2)), synced("\r\u{1b}[1A\u{1b}[J> \r\u{1b}[2C"));
		assert_eq!(screen.update("", &lines(&["> a"]), (0, 3)), synced("\r\u{1b}[J> a\r\u{1b}[3C"));
	}

	#[test]
	fn no_rows_only_erases_and_leaves_the_text() {
		let mut screen = Screen::default();
		screen.update("", &lines(&["a", "b"]), (1, 0));
		assert_eq!(screen.update("last\n", &[], (0, 0)), synced("\r\u{1b}[1A\u{1b}[Jlast\r\n"));
		assert_eq!(screen.update("", &[], (0, 0)), "", "nothing is drawn, so nothing is erased");
	}

	#[test]
	fn a_cursor_row_past_the_rows_does_not_erase_above_them() {
		let mut screen = Screen::default();
		screen.update("", &lines(&["top", "bottom"]), (9, 0));
		assert_eq!(screen.update("", &lines(&["only"]), (0, 0)), synced("\r\u{1b}[1A\u{1b}[Jonly\r"));
	}
}
