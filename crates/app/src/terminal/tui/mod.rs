//! The chat drawn by the command itself in the learner's terminal. The chat goes into the terminal's
//! own scrollback, and the input stays under it, so nothing the app prints lands in the words being
//! typed. The terminal hands over each key, and a paste whole. Each call returns what to write, so it
//! is tested without a terminal.

mod dock;
mod editor;
mod keys;
mod screen;

use std::process::ExitCode;

use crossterm::event::Event;
use gs_base::text::trim_message;
use tokio::signal::unix::SignalKind;

use super::out::stopped_by;
use super::wire::{FromTerminal, PROMPT, printed};
use dock::{input_area, layout_input, line_rows, sent_rows};
use editor::{Edit, Editor, Key};
use keys::editor_key;
use screen::{Screen, rewraps};

/// What the chat does after an event of the terminal's.
#[derive(Debug)]
pub(super) enum Then {
	Stay,
	Send(FromTerminal),
	Leave(ExitCode),
}

/// The rows drawn under the chat, and the cursor's place in them.
type Frame = (Vec<String>, (usize, usize));

/// The smallest window, columns and rows, that the input's rows fit in, so a smaller one prints only
/// the chat. Under 5 columns the rows can no longer stop a column short of the edge, so the cursor
/// after a full row has no column left, and under 4 they wrap and leave copies behind on every key.
/// Under 3 rows the rules and a row of words do not fit, and each key scrolls a rule away.
const SMALLEST: (usize, usize) = (5, 3);

pub(super) struct Tui {
	editor: Editor,
	screen: Screen,
	/// The screen's columns and rows.
	size: (usize, usize),
	/// Whole lines of the chat, printed with the next drawing.
	ready: String,
	/// The chat's last line until its line ends: it shows above the input.
	unfinished: String,
	/// How many of the app's prints are on screen; each sent line says so.
	shown: u64,
	/// A Ctrl+C the app has not answered yet: a second one leaves at once. The plain lines keep the
	/// same rule (`plain::talk`).
	unanswered: bool,
}

impl Tui {
	pub(super) fn new(size: (u16, u16)) -> Tui {
		Tui::in_terminal(size, rewraps(std::env::var_os))
	}

	/// The chat in a terminal that wraps its old rows again in a narrower window, or one that does not.
	fn in_terminal((columns, rows): (u16, u16), rewraps: bool) -> Tui {
		Tui { editor: Editor::default(), screen: Screen::new(rewraps), size: (usize::from(columns), usize::from(rows)), ready: String::new(), unfinished: String::new(), shown: 0, unanswered: false }
	}

	pub(super) fn event(&mut self, event: Event) -> Then {
		match event {
			Event::Key(key) => editor_key(&key).map_or(Then::Stay, |key| self.key(key)),
			Event::Paste(text) => {
				self.editor.paste(&text);
				Then::Stay
			}
			Event::Resize(columns, rows) => {
				self.size = (usize::from(columns), usize::from(rows));
				Then::Stay
			}
			_ => Then::Stay,
		}
	}

	fn key(&mut self, key: Key) -> Then {
		match self.editor.apply_key(key) {
			Edit::None => Then::Stay,
			Edit::Submit => self.submit(),
			Edit::Interrupt => self.ctrl_c(),
			Edit::Eof => Then::Leave(ExitCode::SUCCESS),
		}
	}

	/// Sends the words, which stay in the chat. An empty line is sent too: the app gives it meaning.
	fn submit(&mut self) -> Then {
		// Every Enter ends the teacher's line still coming, an empty one too, as Enter does in a plain
		// terminal and as the app counts it. The teacher's words go on under the learner's.
		if !self.unfinished.is_empty() {
			self.add("\n");
		}
		let text = self.editor.take_submit();
		let words = trim_message(&text);
		if !words.is_empty() {
			for row in sent_rows(words, self.size.0) {
				self.ready.push_str(&row);
				self.ready.push('\n');
			}
		}
		Then::Send(FromTerminal::Line { text, shown: self.shown })
	}

	/// Ctrl+C clears the words typed first, so clearing a typo never stops the teacher or leaves.
	fn ctrl_c(&mut self) -> Then {
		if !self.editor.chars.is_empty() {
			self.editor.clear();
			return Then::Stay;
		}
		if std::mem::replace(&mut self.unanswered, true) {
			return Then::Leave(stopped_by(SignalKind::interrupt()));
		}
		Then::Send(FromTerminal::Interrupt)
	}

	/// A line from the app.
	pub(super) fn app(&mut self, line: &str) {
		self.unanswered = false;
		let Some(text) = printed(line) else { return };
		self.shown += 1;
		// The app's prompt says the line is the learner's again, which the input under the chat shows.
		self.add(text.strip_suffix(PROMPT).unwrap_or(&text));
	}

	fn add(&mut self, text: &str) {
		self.unfinished.push_str(text);
		if let Some(cut) = self.unfinished.rfind('\n') {
			self.ready.extend(self.unfinished.drain(..=cut));
		}
	}

	/// What to write to show what changed: new lines of the chat, then the rows under it.
	pub(super) fn draw(&mut self) -> String {
		let (width, height) = self.size;
		let frame = if width < SMALLEST.0 || height < SMALLEST.1 { Frame::default() } else { self.frame() };
		self.screen.update(&std::mem::take(&mut self.ready), frame, width)
	}

	/// The line still coming and the input under it. Every row fits the window: the input's rows are
	/// a column short of its width and take at most half its height, and the line still coming shows
	/// only its last rows that fit above them.
	fn frame(&self) -> Frame {
		let (width, height) = self.size;
		let area = input_area(&self.editor.chars, self.editor.cursor, self.size);
		let room = height.saturating_sub(area.lines.len() + 1);
		let coming = line_rows(&self.unfinished, width);
		let kept = &coming[coming.len().saturating_sub(room)..];
		(kept.iter().chain(&area.lines).cloned().collect(), (kept.len() + area.row, area.col))
	}

	/// What to write as the chat leaves the terminal: the rows under it go, and the rest of the chat
	/// prints. Words typed and not sent stay on the screen under it, as a plain terminal leaves a line
	/// typed and not sent.
	pub(super) fn close(&mut self) -> String {
		let mut text = std::mem::take(&mut self.ready);
		if !self.unfinished.is_empty() {
			text.push_str(&std::mem::take(&mut self.unfinished));
			text.push('\n');
		}
		if !self.editor.chars.is_empty() {
			for row in layout_input(&self.editor.chars, self.size.0).0 {
				text.push_str(&row);
				text.push('\n');
			}
		}
		self.screen.update(&text, Frame::default(), self.size.0)
	}
}

#[cfg(test)]
mod tests;
