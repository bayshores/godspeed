//! Drawing under the terminal's own scrollback: the chat scrolls in the terminal's history, and a
//! few rows kept under it are erased and drawn again around every write. It returns what to write,
//! so it is tested without a terminal.

use std::ffi::OsString;
use std::ops::RangeInclusive;

use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};

use super::Frame;
use super::dock::{EMOJI_LOOK, line_rows};
use crate::terminal::out::ansi;

/// What makes one sign of the emoji on both its sides, such as a family.
const JOINER: char = '\u{200d}';
/// The marks that give the emoji before them a skin color.
const SKIN_TONES: RangeInclusive<char> = '\u{1f3fb}'..='\u{1f3ff}';

/// The rows kept under the chat.
#[derive(Debug)]
pub(super) struct Screen {
	/// The last drawing, with no rows before the first one.
	pub(super) drawn: Frame,
	/// Whether the terminal wraps its old rows again when the window gets narrower.
	rewraps: bool,
}

/// Whether this terminal wraps its old rows again when the window gets narrower, from its
/// environment `variable`s. GNU screen, xterm and the Linux console cut the rows off instead.
pub(super) fn rewraps(variable: impl Fn(&'static str) -> Option<OsString>) -> bool {
	variable("STY").is_none() && variable("XTERM_VERSION").is_none() && variable("TERM").is_none_or(|term| term != "linux")
}

/// A raw terminal does not go back to the first column at a line feed, so it is told to.
fn raw(text: &str) -> String {
	text.replace("\r\n", "\n").replace('\n', "\r\n")
}

impl Screen {
	pub(super) fn new(rewraps: bool) -> Screen {
		Screen { drawn: Frame::default(), rewraps }
	}

	/// Prints `text`, whole lines, into the scrollback and draws `frame` under it, in a window now
	/// `width` columns wide. Nothing new writes nothing. It is one synchronized update: a terminal
	/// that knows the two codes shows it only once it is all drawn, and one that does not ignores them.
	pub(super) fn update(&mut self, text: &str, frame: Frame, width: usize) -> String {
		if text.is_empty() && frame == self.drawn {
			return String::new();
		}
		let erase = self.erase(width);
		self.drawn = frame;
		let out = raw(&format!("{erase}{text}{}", self.paint()));
		format!("{}{out}{}", ansi(BeginSynchronizedUpdate), ansi(EndSynchronizedUpdate))
	}

	/// The drawn rows above the cursor's.
	fn above(&self) -> &[String] {
		let (lines, (row, _)) = &self.drawn;
		&lines[..(*row).min(lines.len().saturating_sub(1))]
	}

	/// Moves to the first drawn row and clears from there down. The cursor's own row counts as one:
	/// VS Code's terminal never wraps it again, and going up too far would erase the chat.
	fn erase(&self, width: usize) -> String {
		if self.drawn.0.is_empty() {
			return String::new();
		}
		let rows: usize = self.above().iter().map(|row| self.rows_now(row, width)).sum();
		let up = if rows > 0 { format!("\u{1b}[{rows}A") } else { String::new() };
		format!("\r{up}\u{1b}[J")
	}

	/// How many rows a drawn row takes in a window now `width` columns wide. Some terminals wrap no
	/// row for the spaces at its end, some draw an emoji such as ⚠️ one column wide, and some draw
	/// signs joined into one, or a skin tone, in the room of the first sign, so each is counted that
	/// way. A width of 0 is one not known.
	fn rows_now(&self, row: &str, width: usize) -> usize {
		if !self.rewraps || width == 0 {
			return 1;
		}
		let mut joined = false;
		let narrowest = row.trim_end_matches(' ').chars().filter(|&sign| {
			let takes_no_room = sign == EMOJI_LOOK || SKIN_TONES.contains(&sign) || (joined && !sign.is_alphabetic());
			joined = sign == JOINER;
			!takes_no_room
		});
		line_rows(&narrowest.collect::<String>(), width).len().max(1)
	}

	/// Draws the rows and leaves the cursor in them.
	fn paint(&self) -> String {
		let (lines, (_, col)) = &self.drawn;
		if lines.is_empty() {
			return String::new();
		}
		let back = lines.len() - 1 - self.above().len();
		let up = if back > 0 { format!("\u{1b}[{back}A") } else { String::new() };
		let right = if *col > 0 { format!("\u{1b}[{col}C") } else { String::new() };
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
		let mut screen = Screen::new(true);
		assert_eq!(screen.update("", (lines(&["rule", "> hi", "rule"]), (1, 4)), 20), synced("rule\r\n> hi\r\nrule\r\u{1b}[1A\u{1b}[4C"));
	}

	#[test]
	fn new_lines_of_the_chat_go_above_the_rows_and_fewer_rows_leave_nothing_behind() {
		let mut screen = Screen::new(true);
		screen.update("", (lines(&["rule", "> ", "rule"]), (1, 2)), 20);
		assert_eq!(screen.update("hello\n", (lines(&["rule", "> ", "rule"]), (1, 2)), 20), synced("\r\u{1b}[1A\u{1b}[Jhello\r\nrule\r\n> \r\nrule\r\u{1b}[1A\u{1b}[2C"), "up to the first row, cleared down, the line, the rows again");
		assert_eq!(screen.update("", (lines(&["> "]), (0, 2)), 20), synced("\r\u{1b}[1A\u{1b}[J> \r\u{1b}[2C"));
		assert_eq!(screen.update("", (lines(&["> a"]), (0, 3)), 20), synced("\r\u{1b}[J> a\r\u{1b}[3C"));
	}

	#[test]
	fn no_rows_only_erases_and_leaves_the_text() {
		let mut screen = Screen::new(true);
		screen.update("", (lines(&["a", "b"]), (1, 0)), 20);
		assert_eq!(screen.update("last\n", Frame::default(), 20), synced("\r\u{1b}[1A\u{1b}[Jlast\r\n"));
		assert_eq!(screen.update("", Frame::default(), 20), "", "nothing is drawn, so nothing is erased");
	}

	#[test]
	fn a_cursor_row_past_the_rows_does_not_erase_above_them() {
		let mut screen = Screen::new(true);
		screen.update("", (lines(&["top", "bottom"]), (9, 0)), 20);
		assert_eq!(screen.update("", (lines(&["only"]), (0, 0)), 20), synced("\r\u{1b}[1A\u{1b}[Jonly\r"));
	}

	/// The rows gone up to erase `rows`, drawn with the cursor in the last one, at `width` columns.
	fn gone_up(rewraps: bool, rows: &[&str], width: usize) -> usize {
		let mut screen = Screen::new(rewraps);
		screen.update("", (lines(rows), (rows.len() - 1, 0)), 20);
		let out = screen.update("", Frame::default(), width);
		out.split_once('A').map_or(0, |(before, _)| before.rsplit_once('[').unwrap().1.parse().unwrap())
	}

	#[test]
	fn a_row_wider_than_the_window_counts_as_the_rows_it_wraps_into() {
		assert_eq!(gone_up(true, &["abcdefghijkl", "abc", "", "end"], 5), 5, "three rows, one, and one for an empty row");
		assert_eq!(gone_up(true, &["abcd日本", "end"], 5), 2, "a wide character that does not fit goes down whole");
		assert_eq!(gone_up(true, &["abcde ", "end"], 5), 1, "a space past the edge may take no row, and too far up erases the chat");
		assert_eq!(gone_up(true, &["abcd\u{26a0}\u{fe0f}", "end"], 5), 1, "a sign some terminals draw one column wide may still fit");
		assert_eq!(gone_up(true, &["\u{26a0}\u{fe0f}abcdefghi", "end"], 5), 2, "and no row too many is erased where it is");
		assert_eq!(gone_up(true, &["ab\u{1f469}\u{200d}\u{1f4bb}", "end"], 5), 1, "joined signs may be drawn as one");
		assert_eq!(gone_up(true, &["ab\u{1f44d}\u{1f3fd}", "end"], 5), 1, "a skin color may take no room of its own");
		assert_eq!(gone_up(true, &["top", "abcdefghijkl"], 5), 1, "the cursor's own row counts as one");
		assert_eq!(gone_up(true, &["abcdefghijkl", "end"], 40), 1, "a wider window joins no rows drawn apart");
		assert_eq!(gone_up(true, &["abcdefghijkl", "end"], 0), 1, "a width not known wraps nothing");
		assert_eq!(gone_up(false, &["abcdefghijkl", "end"], 5), 1, "a terminal that cuts its rows off wraps nothing");
	}

	#[test]
	fn screen_xterm_and_the_linux_console_do_not_wrap_their_rows_again() {
		let with = |set: &'static str, value: &'static str| rewraps(move |name| (name == set).then(|| OsString::from(value)));
		assert!(!with("STY", "4242.pts-0.host"));
		assert!(!with("XTERM_VERSION", "XTerm(390)"));
		assert!(!with("TERM", "linux"));
		assert!(with("TERM", "xterm-256color"), "most terminals call themselves this");
		assert!(rewraps(|_| None));
	}
}
